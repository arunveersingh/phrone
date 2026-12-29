//! The single writer thread and its job channel (specs/D1 R1, R3, R12,
//! R13, R15, R17; design §3, §6).
//!
//! The writer owns every open store (`global.db`, `turns.db`, the project
//! dbs) and the registry. Connection threads send it jobs and wait for the
//! reply, so every write to every store happens on this one thread, in one
//! order. Over `POST /v0/turns` it writes only `turns.db` (and the
//! registry head of `turns.db` after its own writes). `global.db` and the
//! project dbs are written only by the extract job, with rule proposals
//! (`decision.proposed`, provenance `engine`; specs/E1a R10, R12).

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex};

use phrone_core::extract;
use phrone_core::keys::{KeyError, KeyRing, MasterKey};
use phrone_core::ledger::{Ledger, Write};
use phrone_core::registry::{Registry, StoreCheck};
use phrone_core::review;
use phrone_core::store::{Clock, Store, SystemClock, UuidV7Ids};
use phrone_core::turnlog::{NewTurn, Standing, StoredTurn, TurnLog, TurnLogError};

use crate::caller::hex;
use crate::health::{ExtractHealth, StoreHealth, TurnCounts};
use crate::limits::standing_for;

/// The master key, loaded once and shared by every key ring (design §2).
#[derive(Clone)]
pub struct SharedMaster(pub Arc<Mutex<Box<dyn MasterKey>>>);

impl MasterKey for SharedMaster {
    fn wrap(&self, key_id: &str, key: &[u8; 32]) -> Result<Vec<u8>, KeyError> {
        self.0
            .lock()
            .map_err(|_| KeyError::Crypto("master key lock poisoned".into()))?
            .wrap(key_id, key)
    }

    fn unwrap(&self, key_id: &str, wrapped: &[u8]) -> Result<[u8; 32], KeyError> {
        self.0
            .lock()
            .map_err(|_| KeyError::Crypto("master key lock poisoned".into()))?
            .unwrap(key_id, wrapped)
    }
}

/// A turn as the connection thread hands it over: the standing is decided
/// here, on the writer, against the counts in store order.
pub struct TurnJob {
    pub turn: NewTurn,
    pub occurred_at: Option<String>,
    pub verified: bool,
}

/// What the writer did with a turn.
pub enum TurnReply {
    Stored {
        event_id: String,
        standing: Standing,
        head: String,
    },
    Duplicate {
        event_id: String,
    },
    /// `turns.db` is closed (R3): nothing written.
    Closed(String),
    Failed(String),
}

/// The writer's part of the health report.
pub struct WriterHealth {
    pub stores: Vec<StoreHealth>,
    pub turns: TurnCounts,
    pub sessions_at_cap: Vec<(String, String)>,
    pub unregistered_project_turns: u64,
    pub registry_error: Option<String>,
    /// specs/D3 R16: every host with a stored turn.
    pub hosts: Vec<String>,
    /// specs/E1a R16.
    pub extract: ExtractHealth,
    /// specs/R1a R18: Proposed decisions in the open stores (a count only).
    pub review_waiting: u64,
}

/// Which sessions an extract job reads (specs/E1a R11).
#[derive(Clone, Debug, Default)]
pub struct ExtractFilter {
    pub host: Option<String>,
    pub session_id: Option<String>,
}

/// The answer to an extract job (R11).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExtractCounts {
    pub sessions: u64,
    pub proposals: u64,
    pub approved: u64,
    pub assistant_only: u64,
    pub already: u64,
    pub waiting: u64,
    /// specs/E1b R12: the model part of a local run; `None` in mode none.
    pub model: Option<ModelCounts>,
}

/// specs/E1b R12: what the model part of a local run did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModelCounts {
    /// Model candidates written.
    pub candidates: u64,
    /// Items dropped by R9.1 (and past R9's 20 per window).
    pub dropped: u64,
    /// Items on a turn the rules treat as a proposal (R9.2).
    pub left_to_rules: u64,
    /// Sessions whose call failed or timed out, or whose answer did not
    /// parse (R8, R14).
    pub failed: u64,
    /// Sessions not asked because the run's last start time passed (R8).
    pub not_reached: u64,
}

/// specs/E1b R1: a local run's settings.
#[derive(Clone, Debug)]
pub struct LocalSpec {
    pub model: String,
    pub port: u16,
}

/// specs/E1b R11: one ended session's checked model candidates, from the
/// model thread to the writer. The store it goes to is the writer's.
pub struct ModelSession {
    target: Target,
    host: String,
    session_id: String,
}

/// One ended session for the model thread: where its candidates go, and
/// its turns.
type ModelWork = (ModelSession, Vec<extract::Turn>);

/// What the writer did with one session's model candidates.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModelAck {
    pub written: u64,
    pub approved: u64,
    pub assistant_only: u64,
    pub already: u64,
}

pub enum ExtractReply {
    Done(ExtractCounts),
    /// specs/E1b R3: a local run is going.
    Busy,
    /// `turns.db` is closed: nothing read or written.
    Closed(String),
    /// `turns.db` could not be read: nothing written.
    Failed(String),
}

pub enum Job {
    Turn(TurnJob, Sender<TurnReply>),
    Health(Sender<WriterHealth>),
    Extract {
        filter: ExtractFilter,
        reply: Sender<ExtractReply>,
    },
    /// specs/E1b: a local run. The rules run on the writer; the model
    /// calls run on a model thread that sends its results back through
    /// `jobs` (R4).
    ExtractLocal {
        filter: ExtractFilter,
        local: LocalSpec,
        jobs: Sender<Job>,
        reply: Sender<ExtractReply>,
    },
    /// From the model thread: write one session's model candidates (R11).
    ExtractModel {
        session: ModelSession,
        candidates: Vec<extract::Candidate>,
        model: String,
        ack: Sender<ModelAck>,
    },
    /// From the model thread: the local run is over (R12).
    ExtractEnd {
        counts: ExtractCounts,
        calls: u64,
        reply: Sender<ExtractReply>,
    },
    /// From the model thread: it ended without `ExtractEnd` (unwinding);
    /// the run is no longer going (R3).
    ExtractAborted,
    /// Test seam (feature `testing`): R8's per-call limit and last start
    /// time for the runs that follow.
    #[cfg(feature = "testing")]
    ModelLimits {
        call: std::time::Duration,
        last_start: std::time::Duration,
    },
    /// specs/V1 R4-R7: read the candidates; nothing is written.
    Decisions {
        query: crate::decisions::Query,
        reply: Sender<DecisionsReply>,
    },
    /// specs/R1a R15, R16: one owner-route request; the reply is the R15
    /// answer (`{"ok": ..}` or `{"error": ..}`).
    Owner {
        op: OwnerOp,
        reply: Sender<serde_json::Value>,
    },
    /// specs/D2a R10, R11, decision 074 §2: every open store's head.
    AnchorHeads(Sender<Vec<crate::anchor::StoreHead>>),
    /// decision 074 §2: the hash of one event of an open store.
    AnchorAt {
        store: String,
        seq: u64,
        reply: Sender<crate::anchor::HeadAt>,
    },
    /// specs/D2a R13–R15: check one slice of anchor log entries against
    /// the open stores (one `hash_at` per entry).
    AnchorCheck {
        entries: Vec<phrone_core::anchor::Entry>,
        reply: Sender<phrone_core::anchor::Report>,
    },
    Stop,
}

/// An owner-route operation (specs/R1a R3–R7, R15) run on the writer.
#[derive(Clone, Debug)]
pub enum OwnerOp {
    Queue,
    Questions {
        store: String,
    },
    Confirm {
        id: String,
        question: review::QuestionChoice,
    },
    Resolve {
        id: String,
        choice: review::Choice,
        against: String,
        question: review::QuestionChoice,
    },
    Reject {
        ids: Vec<String>,
    },
    Edit {
        id: String,
        statement: String,
        question: review::QuestionChoice,
    },
    /// Read-only: the decision's statement, for the forget reason (R12).
    Statement {
        id: String,
    },
    Preview {
        id: String,
    },
    Forget {
        id: String,
    },
}

impl OwnerOp {
    /// R16: whether the operation writes (then it waits for an open read).
    pub fn writes(&self) -> bool {
        !matches!(
            self,
            OwnerOp::Queue
                | OwnerOp::Questions { .. }
                | OwnerOp::Statement { .. }
                | OwnerOp::Preview { .. }
        )
    }
}

/// The answer to a decisions job (specs/V1 R5).
pub enum DecisionsReply {
    /// The `200` body.
    Done(serde_json::Value),
    /// An open store could not be listed.
    Failed(String),
}

/// Which store a session's candidates go to (R12).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    Global,
    Project(usize),
}

/// One store the daemon knows of.
struct Slot {
    path: PathBuf,
    ledger: Option<Ledger>,
    error: Option<String>,
    /// The class found at start; kept for a store that is not open.
    start_check: Option<StoreCheck>,
    store_id: Option<String>,
    /// R13: the once-fingerprint (specs/R1a R8) of every rules candidate
    /// in the store, built from the store at the first extraction.
    proposed: Option<BTreeSet<String>>,
    /// specs/E1b R11: the proposal turns that have a model candidate in
    /// the store, built at the first local run.
    model_proposed: Option<BTreeSet<String>>,
}

/// specs/V1b R1 (decision 070): a decisions read examines at most this
/// many events between two looks at the job queue.
pub const DECISIONS_SLICE: usize = 500;

/// specs/V1b R2: at most this many waiting jobs are served between two
/// slices of a read, so a flood of turns cannot stop it.
pub const BETWEEN_SLICES: usize = 32;

/// A decisions read in progress (specs/V1b design). It owns its data, so
/// the jobs served between its slices may change the writer.
struct Reading {
    query: crate::decisions::Query,
    reply: Sender<DecisionsReply>,
    from: Option<i64>,
    /// Fixed at the start (R3).
    stores: Vec<ReadStore>,
    /// Index into `stores` of the store being read.
    at: usize,
    /// (recorded_at in ms, store rank, seq, item)
    found: Vec<(i64, usize, u64, serde_json::Value)>,
    forgotten: u64,
    unreadable: u64,
    not_open: Vec<serde_json::Value>,
    failed: Option<String>,
}

/// One open store of a read: examined up to `next`, pinned at `pin` (R3).
struct ReadStore {
    label: String,
    which: Target,
    rank: usize,
    next: u64,
    pin: u64,
}

/// What the run loop does after a job.
#[derive(PartialEq, Eq)]
enum Flow {
    Go,
    Stop,
}

/// specs/D3d design §3: a start check reads at most 2 files per project.
pub const HOOK_CHECK_PROJECTS: usize = 200;

/// Everything the writer owns.
pub struct Writer {
    keys_path: PathBuf,
    master: SharedMaster,
    cap: u64,
    turns_path: PathBuf,
    turns: Option<TurnLog>,
    turns_error: Option<String>,
    turns_start_check: Option<StoreCheck>,
    global: Slot,
    projects: Vec<Slot>,
    registry: Option<Registry>,
    /// A lasting registry problem: unreadable, or missing while the stores
    /// exist (review M1). Nothing is saved while it holds.
    registry_problem: Option<String>,
    /// The last registry save failed; cleared by the next good one (L4).
    save_error: Option<String>,
    unregistered: u64,
    /// Test seam (feature `testing`): stop right after the next append.
    stop_after_append: bool,
    halted: bool,
    /// R16, since the daemon started.
    extract_health: ExtractHealth,
    /// specs/E1b R3: a local run is going.
    busy: bool,
    /// specs/E1b R8: the per-call limit and the run's last start time.
    model_limits: (std::time::Duration, std::time::Duration),
    /// specs/E1b R5: set when the writer ends; the model thread checks it
    /// before every step.
    stopped: Arc<AtomicBool>,
    /// specs/V1b R1: events per slice of a decisions read.
    slice_size: usize,
    /// Test seam (feature `testing`): the order of the work done.
    #[cfg(feature = "testing")]
    trace: Option<Arc<Mutex<Vec<String>>>>,
}

fn log(msg: &str) {
    eprintln!("phroned: {msg}");
}

impl Writer {
    /// specs/D3d R4: the known projects for the start hook check: absolute
    /// paths of existing directories, newest first, at most
    /// `HOOK_CHECK_PROJECTS` (design §3).
    pub fn hook_check_projects(&self) -> Vec<PathBuf> {
        let Some(t) = self.turns.as_ref() else {
            return Vec::new();
        };
        t.recent_projects()
            .into_iter()
            .map(PathBuf::from)
            .filter(|p| p.is_absolute() && p.is_dir())
            .take(HOOK_CHECK_PROJECTS)
            .collect()
    }

    /// Open and check every store (R3, R17). A store that fails to open or
    /// verify stays closed and is reported; the daemon still starts. The
    /// caller has already checked the master key against `keys.db`.
    pub fn open(home: &Path, master: SharedMaster, cap: u64) -> Writer {
        let registry_path = home.join("projects.toml");
        let first_start = !home.join("global.db").exists() && !home.join("turns.db").exists();
        let (mut registry, registry_problem) = if registry_path.exists() {
            match Registry::load(&registry_path) {
                Ok(r) => (Some(r), None),
                Err(e) => {
                    let msg = format!(
                        "registry-unreadable: {}: {e:?}; nothing is registered and the file is never overwritten",
                        registry_path.display()
                    );
                    log(&msg);
                    (None, Some(msg))
                }
            }
        } else if first_start {
            (Some(Registry::empty(&registry_path)), None)
        } else {
            // Review M1: the stores exist, so this is not a first start.
            // Re-creating the file would baseline whatever the stores hold
            // now; that is the owner's to accept (Q7).
            let msg = format!(
                "registry-missing: {} is missing while global.db or turns.db exist; no store is checked, nothing is re-baselined and no new projects.toml is written",
                registry_path.display()
            );
            log(&msg);
            (None, Some(msg))
        };
        let mut w = Writer {
            keys_path: home.join("keys.db"),
            master,
            cap,
            turns_path: home.join("turns.db"),
            turns: None,
            turns_error: None,
            turns_start_check: None,
            global: Slot {
                path: home.join("global.db"),
                ledger: None,
                error: None,
                start_check: None,
                store_id: None,
                proposed: None,
                model_proposed: None,
            },
            projects: Vec::new(),
            registry: None,
            registry_problem,
            save_error: None,
            unregistered: 0,
            stop_after_append: false,
            halted: false,
            extract_health: ExtractHealth::default(),
            busy: false,
            model_limits: (crate::local::CALL_LIMIT, crate::local::LAST_START),
            stopped: Arc::new(AtomicBool::new(false)),
            slice_size: DECISIONS_SLICE,
            #[cfg(feature = "testing")]
            trace: None,
        };
        let mut added = false;

        // global.db: a Ledger, registered at its first open.
        let global_path = w.global.path.clone();
        w.global = w.open_ledger(&global_path, registry.as_ref(), true);
        if let (Some(r), Some(l)) = (registry.as_mut(), &w.global.ledger)
            && r.entry(&global_path).is_none()
        {
            added |= register(r, &global_path, l.store());
        }
        // Decision 063: global.db as turns.db below (review L2, re-review
        // N2a): `Ok` past the recorded head is the daemon's own candidate
        // write before a kill, so the head moves on; a stale `pending` with
        // the store at its recorded count is cleared.
        if w.global.start_check == Some(StoreCheck::Ok)
            && let (Some(r), Some(l)) = (registry.as_mut(), w.global.ledger.as_ref())
            && r.entry(&global_path).is_some_and(|e| {
                r.pending(&global_path) > 0 || l.store().last_seq().is_ok_and(|n| n != e.count)
            })
        {
            match r.record_head(&global_path, l.store()) {
                Ok(()) => added = true,
                Err(e) => log(&format!("cannot move the head of global.db: {e:?}")),
            }
        }

        // turns.db: the turn log.
        match w.open_store(&w.turns_path.clone(), true) {
            Ok(store) => {
                w.turns_start_check = check_of(registry.as_ref(), &w.turns_path, Some(&store));
                match TurnLog::open(store) {
                    Ok(tl) => {
                        if let Some(r) = registry.as_mut()
                            && r.entry(&w.turns_path).is_none()
                        {
                            added |= register(r, &w.turns_path, tl.store());
                        }
                        w.turns = Some(tl);
                    }
                    Err(e) => w.turns_error = Some(format!("{e:?}")),
                }
            }
            Err(e) => w.turns_error = Some(e),
        }
        if let Some(e) = &w.turns_error {
            log(&format!(
                "{} is closed, no turn can be stored: {e}",
                w.turns_path.display()
            ));
        }
        report(&w.turns_path, w.turns_start_check.as_ref());
        // Review L2: `Ok` past the recorded head means the daemon's own
        // write recorded as pending before a kill; the head moves on. A
        // pending write that never happened (the store is at the recorded
        // count) is cleared (re-review N2a). Only an `Ok` store is touched.
        if w.turns_start_check == Some(StoreCheck::Ok)
            && let (Some(r), Some(tl)) = (registry.as_mut(), w.turns.as_ref())
            && r.entry(&w.turns_path).is_some_and(|e| {
                r.pending(&w.turns_path) > 0 || tl.store().last_seq().is_ok_and(|n| n != e.count)
            })
        {
            match r.record_head(&w.turns_path, tl.store()) {
                Ok(()) => added = true,
                Err(e) => log(&format!("cannot move the head of turns.db: {e:?}")),
            }
        }

        // Project dbs from the registry (never created: Q8).
        if let Some(r) = registry.as_ref() {
            let own = [abs(&global_path), abs(&w.turns_path)];
            // Review M2: any other name for a file the daemon owns (`..`,
            // symlinks, hard aliases resolve to the same canonical path).
            let own_paths = [&global_path, &w.turns_path, &w.keys_path, &registry_path];
            let own_files: Vec<PathBuf> = own_paths
                .iter()
                .filter_map(|p| std::fs::canonicalize(p).ok())
                .collect();
            // Re-review M2(a): hard links share (device, inode), not a path.
            let own_inodes: Vec<(u64, u64)> = own_paths
                .iter()
                .filter_map(|p| std::fs::metadata(p).ok())
                .map(|m| (m.dev(), m.ino()))
                .collect();
            let paths: Vec<PathBuf> = r
                .entries()
                .iter()
                .map(|e| e.path.clone())
                .filter(|p| !own.contains(&abs(p)))
                .collect();
            for p in paths {
                let alias = std::fs::canonicalize(&p).is_ok_and(|c| own_files.contains(&c))
                    || std::fs::metadata(&p)
                        .is_ok_and(|m| own_inodes.contains(&(m.dev(), m.ino())));
                let slot = if alias {
                    let msg =
                        "names one of the daemon's own files; never opened as a project store";
                    log(&format!("{}: {msg}", p.display()));
                    Slot {
                        path: p.clone(),
                        ledger: None,
                        error: Some(msg.into()),
                        start_check: None,
                        store_id: None,
                        proposed: None,
                        model_proposed: None,
                    }
                } else {
                    w.open_ledger(&p, Some(r), false)
                };
                w.projects.push(slot);
            }
        }
        w.registry = registry;
        if added {
            w.save();
        }
        w
    }

    /// Save the registry; a failure is reported until the next good save
    /// (review L4).
    fn save(&mut self) {
        let Some(r) = self.registry.as_ref() else {
            return;
        };
        match r.save() {
            Ok(()) => self.save_error = None,
            Err(e) => self.note_save_error(&format!("cannot save projects.toml: {e:?}")),
        }
    }

    fn note_save_error(&mut self, msg: &str) {
        log(msg);
        self.save_error = Some(msg.to_string());
    }

    fn key_ring(&self) -> Result<KeyRing, String> {
        KeyRing::open(&self.keys_path, Box::new(self.master.clone())).map_err(|e| format!("{e:?}"))
    }

    /// Open a store with keys. `create` only for the daemon's own files;
    /// otherwise only a regular file that already holds a Phrone store is
    /// opened, and nothing is written to anything else (review M2).
    fn open_store(&self, path: &Path, create: bool) -> Result<Store, String> {
        if create {
            let keys = self.key_ring()?;
            return Store::open_with_keys(path, Box::new(SystemClock), Box::new(UuidV7Ids), keys)
                .map_err(|e| format!("{e:?}"));
        }
        match std::fs::metadata(path) {
            Ok(m) if m.is_file() => {}
            Ok(_) => return Err("not a regular file".into()),
            Err(_) => return Err("no file at the path".into()),
        }
        let keys = self.key_ring()?;
        Store::open_existing_with_keys(path, Box::new(SystemClock), Box::new(UuidV7Ids), keys)
            .map_err(|e| format!("{e:?}"))
    }

    fn open_ledger(&self, path: &Path, registry: Option<&Registry>, create: bool) -> Slot {
        let mut slot = Slot {
            path: path.to_path_buf(),
            ledger: None,
            error: None,
            start_check: None,
            store_id: None,
            proposed: None,
            model_proposed: None,
        };
        if !create && !path.exists() {
            slot.start_check = check_of(registry, path, None);
            slot.error = Some("no file at the path".into());
            report(path, slot.start_check.as_ref());
            return slot;
        }
        match self.open_store(path, create) {
            Ok(store) => {
                slot.store_id = store.store_id().ok();
                slot.start_check = check_of(registry, path, Some(&store));
                match Ledger::open(store) {
                    Ok(l) => slot.ledger = Some(l),
                    Err(e) => slot.error = Some(format!("{e:?}")),
                }
            }
            Err(e) => slot.error = Some(e),
        }
        if let Some(e) = &slot.error {
            log(&format!(
                "{} is closed and never written: {e}",
                path.display()
            ));
        }
        report(path, slot.start_check.as_ref());
        slot
    }

    /// Test seam (re-review L2 wiring): the next turn is appended to
    /// `turns.db`, or the next candidate to its ledger (E1a mutation run
    /// 2), and the writer then stops at once, before the registry
    /// head is updated or saved, as a kill at that point would. Only with
    /// the `testing` feature, which a release build of phroned never has.
    #[cfg(feature = "testing")]
    pub fn stop_after_next_append(&mut self) {
        self.stop_after_append = true;
    }

    /// specs/V1b R1: events per slice. Only with the `testing` feature.
    #[cfg(feature = "testing")]
    pub fn set_decisions_slice(&mut self, n: usize) {
        self.slice_size = n;
    }

    /// From now on, record the work done, in order: `slice`, `decisions`,
    /// `turn`, `health`, `extract`. Only with the `testing` feature.
    #[cfg(feature = "testing")]
    pub fn trace(&mut self) -> Arc<Mutex<Vec<String>>> {
        let t = Arc::new(Mutex::new(Vec::new()));
        self.trace = Some(t.clone());
        t
    }

    #[cfg(feature = "testing")]
    fn note(&self, what: &str) {
        if let Some(t) = &self.trace
            && let Ok(mut v) = t.lock()
        {
            v.push(what.to_string());
        }
    }

    #[cfg(not(feature = "testing"))]
    fn note(&self, _what: &str) {}

    /// Serve jobs until `Stop` (or every sender is gone and every read has
    /// answered). A decisions read runs in slices; between two slices the
    /// waiting jobs are served (specs/V1b R1-R3).
    pub fn run(mut self, jobs: Receiver<Job>) {
        // E1b R5: however the writer ends (Stop, a halt, every sender gone),
        // a model thread sees it at its next step.
        let _stopped = SetOnDrop(Arc::clone(&self.stopped));
        let mut current: Option<Reading> = None;
        let mut waiting: VecDeque<(crate::decisions::Query, Sender<DecisionsReply>)> =
            VecDeque::new();
        let mut open = true;
        // specs/R1a R16: owner writes that came during a read.
        let mut deferred: VecDeque<(OwnerOp, Sender<serde_json::Value>)> = VecDeque::new();
        loop {
            if current.is_none() {
                while let Some((op, reply)) = deferred.pop_front() {
                    self.owner_job(op, &reply);
                    if self.halted {
                        return;
                    }
                }
                if let Some((query, reply)) = waiting.pop_front() {
                    current = Some(self.start_read(query, reply));
                } else if !open {
                    return;
                } else {
                    let Ok(job) = jobs.recv() else {
                        return;
                    };
                    if self.serve(job, &mut waiting, &mut deferred, false) == Flow::Stop {
                        return;
                    }
                    continue;
                }
            }
            if let Some(r) = current.as_mut() {
                let done = self.slice(r, self.slice_size);
                self.note("slice");
                if done && let Some(r) = current.take() {
                    let reply = r.reply.clone();
                    let _ = reply.send(finish(r));
                    self.note("decisions");
                }
            }
            if open {
                for _ in 0..BETWEEN_SLICES {
                    match jobs.try_recv() {
                        Ok(job) => {
                            let reading = current.is_some();
                            if self.serve(job, &mut waiting, &mut deferred, reading) == Flow::Stop {
                                return;
                            }
                        }
                        Err(TryRecvError::Empty) => break,
                        Err(TryRecvError::Disconnected) => {
                            open = false;
                            break;
                        }
                    }
                }
            }
        }
    }

    /// One job other than a running read's slice (R2): a decisions job
    /// waits its turn; `Stop` and a halt end the writer.
    fn serve(
        &mut self,
        job: Job,
        waiting: &mut VecDeque<(crate::decisions::Query, Sender<DecisionsReply>)>,
        deferred: &mut VecDeque<(OwnerOp, Sender<serde_json::Value>)>,
        reading: bool,
    ) -> Flow {
        match job {
            Job::Turn(t, reply) => {
                let _ = reply.send(self.turn(t));
                self.note("turn");
            }
            Job::Health(reply) => {
                let _ = reply.send(self.health());
                self.note("health");
            }
            Job::Extract { filter, reply } => {
                let _ = reply.send(self.extract(&filter));
                self.note("extract");
            }
            Job::ExtractLocal {
                filter,
                local,
                jobs,
                reply,
            } => {
                self.extract_local(&filter, local, jobs, reply);
                self.note("extract");
            }
            Job::ExtractModel {
                session,
                candidates,
                model,
                ack,
            } => {
                let _ = ack.send(self.model_write(&session, candidates, &model));
            }
            Job::ExtractEnd {
                counts,
                calls,
                reply,
            } => {
                self.extract_health.model_calls += calls;
                if let Some(m) = &counts.model {
                    self.extract_health.model_failed += m.failed;
                }
                self.busy = false;
                let _ = reply.send(ExtractReply::Done(counts));
            }
            Job::ExtractAborted => self.busy = false,
            #[cfg(feature = "testing")]
            Job::ModelLimits { call, last_start } => self.model_limits = (call, last_start),
            Job::Decisions { query, reply } => waiting.push_back((query, reply)),
            // R16: an owner write waits until the open read has answered.
            // With a read only waiting, it waits too, and runs before that
            // read starts (deferred writes are drained first).
            Job::Owner { op, reply } => {
                if op.writes() && (reading || !waiting.is_empty()) {
                    deferred.push_back((op, reply));
                } else {
                    self.owner_job(op, &reply);
                }
            }
            Job::AnchorHeads(reply) => {
                let _ = reply.send(self.anchor_heads());
                self.note("anchor-heads");
            }
            Job::AnchorAt { store, seq, reply } => {
                let _ = reply.send(self.anchor_at(&store, seq));
            }
            Job::AnchorCheck { entries, reply } => {
                let stores = self.open_stores();
                let refs: Vec<(&str, &Store)> =
                    stores.iter().map(|(id, st)| (id.as_str(), *st)).collect();
                let _ = reply.send(phrone_core::anchor::check(&entries, &refs));
                self.note("anchor-check");
            }
            Job::Stop => return Flow::Stop,
        }
        if self.halted { Flow::Stop } else { Flow::Go }
    }

    fn turn(&mut self, job: TurnJob) -> TurnReply {
        let Some(tl) = self.turns.as_mut() else {
            return TurnReply::Closed(
                self.turns_error
                    .clone()
                    .unwrap_or_else(|| "turns.db is closed".into()),
            );
        };
        if let Some(event_id) = tl.event_of(&job.turn.turn_id) {
            return TurnReply::Duplicate { event_id };
        }
        let mut turn = job.turn;
        turn.standing = standing_for(
            turn.role,
            job.verified,
            tl.owner_turns(&turn.host, &turn.session_id),
            self.cap,
        );
        let standing = turn.standing;
        let project = turn.project.clone();
        // R17: the recorded head moves only over the daemon's own write, and
        // only when the store matched its entry just before it.
        let before = check_of(self.registry.as_ref(), &self.turns_path, Some(tl.store()));
        let before_count = tl.store().last_seq().unwrap_or(0);
        // Review L2: the write is recorded as pending before it is made, so
        // a kill before the head update is not reported as unrecorded.
        if before == Some(StoreCheck::Ok)
            && let Some(r) = self.registry.as_mut()
        {
            match r.record_pending(&self.turns_path, 1) {
                Ok(()) => self.save_error = None,
                Err(e) => {
                    let msg = format!("cannot record a pending write to turns.db: {e:?}");
                    log(&msg);
                    self.save_error = Some(msg);
                }
            }
        }
        let Some(tl) = self.turns.as_mut() else {
            return TurnReply::Closed("turns.db is closed".into());
        };
        let appended = tl.append_at(turn, job.occurred_at);
        let a = match appended {
            Ok(a) => a,
            Err(e) => {
                // Re-review N2a: the pending write did not happen; a stale
                // pending must not cover someone else's event later.
                if before == Some(StoreCheck::Ok)
                    && let Some(r) = self.registry.as_mut()
                    && let Err(e) = r.record_pending(&self.turns_path, 0)
                {
                    self.note_save_error(&format!("cannot clear the pending write: {e:?}"));
                }
                return match e {
                    TurnLogError::Duplicate { event_id } => TurnReply::Duplicate { event_id },
                    e => TurnReply::Failed(format!("{e:?}")),
                };
            }
        };
        if self.stop_after_append {
            // Test seam: as if killed here.
            self.halted = true;
            return TurnReply::Failed("stopped after the append (test seam)".into());
        }
        // Re-review N2b: the head moves over exactly this append, never over
        // an event that slipped in; otherwise the store stays `Ahead`.
        if before == Some(StoreCheck::Ok)
            && let Some(r) = self.registry.as_mut()
        {
            let tl = self.turns.as_ref().map(|t| t.store());
            let moved = match tl {
                Some(s) => r.record_own_append(&self.turns_path, s, before_count, &a.hash),
                None => Ok(()),
            };
            match moved {
                Ok(()) => self.save(),
                Err(e) => {
                    self.note_save_error(&format!("cannot record the head of turns.db: {e:?}"))
                }
            }
        }
        if !self.is_registered_project(&project) {
            self.unregistered += 1;
        }
        TurnReply::Stored {
            event_id: a.event_id,
            standing,
            head: hex(&a.hash),
        }
    }

    /// specs/V1 R4-R7, V1b R3: start a read. The stores it reads, whether
    /// each is open, and each open store's last sequence number are fixed
    /// here; nothing is examined yet.
    fn start_read(&self, query: crate::decisions::Query, reply: Sender<DecisionsReply>) -> Reading {
        use crate::decisions::ProjectSel;
        let from = query.from.as_deref().and_then(extract::utc_millis);
        // Review L3: compared resolved (symlinks, `..`), else as given.
        let resolved = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| abs(p));
        let want_dir = match &query.project {
            Some(ProjectSel::Dir(d)) => Some(resolved(d)),
            _ => None,
        };
        let mut slots: Vec<(String, Target)> = Vec::new();
        if matches!(query.project, None | Some(ProjectSel::Global)) {
            slots.push(("global".into(), Target::Global));
        }
        if !matches!(query.project, Some(ProjectSel::Global)) {
            for (i, s) in self.projects.iter().enumerate() {
                let Some(dir) = project_dir(&s.path) else {
                    continue;
                };
                if want_dir.as_ref().is_none_or(|w| resolved(dir) == *w) {
                    slots.push((dir.display().to_string(), Target::Project(i)));
                }
            }
        }
        let mut r = Reading {
            query,
            reply,
            from,
            stores: Vec::new(),
            at: 0,
            found: Vec::new(),
            forgotten: 0,
            unreadable: 0,
            not_open: Vec::new(),
            failed: None,
        };
        for (rank, (label, which)) in slots.into_iter().enumerate() {
            let Some(ledger) = &self.slot(which).ledger else {
                r.not_open.push(serde_json::Value::String(label));
                continue;
            };
            match ledger.store().last_seq() {
                Ok(pin) => r.stores.push(ReadStore {
                    label,
                    which,
                    rank,
                    next: 0,
                    pin,
                }),
                Err(e) => {
                    r.failed = Some(format!("{label}: {e:?}"));
                    break;
                }
            }
        }
        r
    }

    /// specs/V1b R1, R3: examine at most `budget` events of the read, up to
    /// each store's pin. True when the read is done (every store examined
    /// to its pin, or a store could not be read). A budget of 0 counts as
    /// 1, so a read always ends (review L1).
    fn slice(&self, r: &mut Reading, budget: usize) -> bool {
        let mut left = budget.max(1);
        loop {
            while r.stores.get(r.at).is_some_and(|s| s.next >= s.pin) {
                r.at += 1;
            }
            if r.failed.is_some() || r.at >= r.stores.len() {
                return true;
            }
            if left == 0 {
                return false;
            }
            let (which, next, pin) = {
                let s = &r.stores[r.at];
                (s.which, s.next, s.pin)
            };
            let Some(ledger) = &self.slot(which).ledger else {
                r.failed = Some(format!("{}: closed during the read", r.stores[r.at].label));
                return true;
            };
            let rows = match ledger.store().stored_range(next, pin, left) {
                Ok(rows) => rows,
                Err(e) => {
                    r.failed = Some(format!("{}: {e:?}", r.stores[r.at].label));
                    return true;
                }
            };
            if rows.is_empty() {
                // No event left below the pin: this store is done.
                r.stores[r.at].next = pin;
                continue;
            }
            left = left.saturating_sub(rows.len());
            for (seq, bytes) in rows {
                examine(ledger, r, seq, &bytes);
                r.stores[r.at].next = seq;
            }
        }
    }

    /// The extract job (specs/E1a R9–R14, design §2–§6): read the chosen
    /// sessions from `turns.db`, run the rules, and write each new
    /// candidate to its session's store. Mode none (specs/E1b R1).
    fn extract(&mut self, filter: &ExtractFilter) -> ExtractReply {
        let now = SystemClock.now();
        match self.run_rules(filter, &now, false) {
            Ok((n, _)) => {
                self.extract_health.last_run_at = Some(now);
                self.extract_health.last_mode = Some("none");
                ExtractReply::Done(n)
            }
            Err(r) => r,
        }
    }

    /// specs/E1b R3, R4, R10: a local run. The rules run here, as in mode
    /// none; the ended sessions then go to a model thread, which holds no
    /// store and sends its results back as `ExtractModel` and
    /// `ExtractEnd` jobs. The reply is sent at `ExtractEnd`.
    fn extract_local(
        &mut self,
        filter: &ExtractFilter,
        local: LocalSpec,
        jobs: Sender<Job>,
        reply: Sender<ExtractReply>,
    ) {
        if self.busy {
            let _ = reply.send(ExtractReply::Busy);
            return;
        }
        // R8: the run's clock starts here, before the rules.
        let started = std::time::Instant::now();
        let now = SystemClock.now();
        let (mut n, work) = match self.run_rules(filter, &now, true) {
            Ok(x) => x,
            Err(r) => {
                let _ = reply.send(r);
                return;
            }
        };
        self.extract_health.last_run_at = Some(now.clone());
        self.extract_health.last_mode = Some("local");
        n.model = Some(ModelCounts::default());
        if work.is_empty() {
            let _ = reply.send(ExtractReply::Done(n));
            return;
        }
        let (call, last_start) = self.model_limits;
        let run = ModelRun {
            work,
            counts: n,
            local,
            call,
            last_start,
            started,
            stopped: Arc::clone(&self.stopped),
            now,
        };
        self.busy = true;
        let spawned = std::thread::Builder::new()
            .name("phroned-model".into())
            .spawn(move || run.go(&jobs, reply));
        if let Err(e) = spawned {
            // The reply went with the closure: the request gets 503.
            log(&format!("extract: model thread not started: {e}"));
            self.busy = false;
        }
    }

    /// The rules part of a run (specs/E1a R9–R14), shared by both modes.
    /// With `model`, also the ended sessions (E1b R10) whose store is open
    /// and indexed, for the model thread.
    fn run_rules(
        &mut self,
        filter: &ExtractFilter,
        now: &str,
        model: bool,
    ) -> Result<(ExtractCounts, Vec<ModelWork>), ExtractReply> {
        let Some(tl) = self.turns.as_ref() else {
            return Err(ExtractReply::Closed(
                self.turns_error
                    .clone()
                    .unwrap_or_else(|| "turns.db is closed".into()),
            ));
        };
        // One pass over the log (review finding 3); R14: forgotten text is
        // left out, so a forgotten session does not exist.
        let live = match tl.live_turns() {
            Ok(t) => t,
            Err(e) => {
                log(&format!("extract: turns.db not read: {e:?}"));
                return Err(ExtractReply::Failed(format!("{e:?}")));
            }
        };
        // R14b (decision 064): an unreadable turn is left out and counted.
        if !live.unreadable.is_empty() {
            log(&format!(
                "extract: {} turn events of turns.db not read, left out (seq {:?})",
                live.unreadable.len(),
                live.unreadable
            ));
        }
        self.extract_health.unreadable_turns = live.unreadable.len() as u64;
        let mut sessions: BTreeMap<(String, String), Vec<StoredTurn>> = BTreeMap::new();
        for t in live.turns {
            if filter.host.as_ref().is_some_and(|f| *f != t.host)
                || filter
                    .session_id
                    .as_ref()
                    .is_some_and(|f| *f != t.session_id)
            {
                continue;
            }
            sessions
                .entry((t.host.clone(), t.session_id.clone()))
                .or_default()
                .push(t);
        }
        let mut n = ExtractCounts::default();
        let mut work = Vec::new();
        for ((host, sid), turns) in sessions {
            let target = self.target_of(&turns[0].project);
            if self.slot(target).ledger.is_none() || self.index(target).is_none() {
                // R12: never another store; counted, retried on a later run.
                self.extract_health.skipped_sessions += 1;
                continue;
            }
            let input: Vec<extract::Turn> = turns.into_iter().map(rule_turn).collect();
            let x = extract::rules(&input, now);
            n.sessions += 1;
            n.proposals += x.proposals as u64;
            n.waiting += x.waiting as u64;
            if model && extract::session_ended(&input, now) && self.model_index(target).is_some() {
                work.push((
                    ModelSession {
                        target,
                        host: host.clone(),
                        session_id: sid.clone(),
                    },
                    input,
                ));
            }
            for c in x.candidates {
                // specs/R1a R8: the item's keyed fingerprint, kept in clear.
                let Some(key) = self.once_of(target, &c.proposal_turn, c.item as u64) else {
                    log(&format!(
                        "extract: session {host}/{sid}: no once-fingerprint; left for a later run"
                    ));
                    break;
                };
                if self.index(target).is_some_and(|i| i.contains(&key)) {
                    n.already += 1;
                    continue;
                }
                let mut content = c.content;
                if let Some(src) = content["source"].as_object_mut() {
                    src.insert("host".into(), host.clone().into());
                    src.insert("session_id".into(), sid.clone().into());
                }
                let w = Write::DecisionProposedOnce {
                    content,
                    origin: c.origin.as_str().to_string(),
                    once: key.clone(),
                };
                if let Err(e) = self.write_ledger(target, w) {
                    if self.halted {
                        // Test seam: as if killed after the append.
                        return Err(ExtractReply::Failed(e));
                    }
                    // Design §6: the rest of this session waits for a
                    // later run (R13 fills it).
                    log(&format!("extract: session {host}/{sid}: {e}"));
                    break;
                }
                if let Some(i) = self.index(target) {
                    i.insert(key);
                }
                self.extract_health.candidates += 1;
                match c.origin {
                    extract::Origin::OwnerApprovedProposal => n.approved += 1,
                    extract::Origin::AssistantOnly => n.assistant_only += 1,
                }
            }
        }
        Ok((n, work))
    }

    /// specs/E1b R11, R13: write one session's model candidates to its
    /// store. A proposal turn that had a model candidate before this batch
    /// gets none (`already`); several items of one new proposal turn are
    /// all written.
    fn model_write(
        &mut self,
        s: &ModelSession,
        candidates: Vec<extract::Candidate>,
        model: &str,
    ) -> ModelAck {
        let mut a = ModelAck::default();
        let t = s.target;
        let Some(before) = self.model_index(t).cloned() else {
            // E1a R12: the store closed since the rules ran; retried later.
            self.extract_health.skipped_sessions += 1;
            return a;
        };
        for c in candidates {
            // specs/R1a R8: keyed, so a forgotten candidate keeps it.
            let Some(key) = self.model_once_of(t, &c.proposal_turn) else {
                log(&format!(
                    "extract: model candidates of {}/{}: no once-fingerprint; left for a later run",
                    s.host, s.session_id
                ));
                break;
            };
            if before.contains(&key) {
                a.already += 1;
                continue;
            }
            let mut content = c.content;
            if let Some(src) = content["source"].as_object_mut() {
                src.insert("host".into(), s.host.clone().into());
                src.insert("session_id".into(), s.session_id.clone().into());
            }
            if let Some(o) = content.as_object_mut() {
                o.insert("model".into(), model.into());
            }
            let w = Write::DecisionProposedOnce {
                content,
                origin: c.origin.as_str().to_string(),
                once: key.clone(),
            };
            if let Err(e) = self.write_ledger(t, w) {
                log(&format!(
                    "extract: model candidates of {}/{}: {e}",
                    s.host, s.session_id
                ));
                break;
            }
            if let Some(i) = self.model_index(t) {
                i.insert(key);
            }
            self.extract_health.candidates += 1;
            a.written += 1;
            match c.origin {
                extract::Origin::OwnerApprovedProposal => a.approved += 1,
                extract::Origin::AssistantOnly => a.assistant_only += 1,
            }
        }
        a
    }

    /// R12: the store of a registered project, else `global.db`.
    fn target_of(&self, project: &str) -> Target {
        if !self.is_registered_project(project) {
            return Target::Global;
        }
        let want = abs(Path::new(project));
        self.projects
            .iter()
            .position(|s| project_dir(&s.path).is_some_and(|d| abs(d) == want))
            .map_or(Target::Global, Target::Project)
    }

    fn slot(&self, t: Target) -> &Slot {
        match t {
            Target::Global => &self.global,
            Target::Project(i) => &self.projects[i],
        }
    }

    fn slot_mut(&mut self, t: Target) -> &mut Slot {
        match t {
            Target::Global => &mut self.global,
            Target::Project(i) => &mut self.projects[i],
        }
    }

    /// specs/R1a R8: the once-fingerprint of `(proposal_turn, item)` in the
    /// store of `t`; `None` when the store is closed or has no keys.
    fn once_of(&mut self, t: Target, proposal_turn: &str, item: u64) -> Option<String> {
        once(self.slot_mut(t).ledger.as_mut()?, proposal_turn, item)
    }

    /// specs/R1a R8 for E1b R11: the once-fingerprint of a model
    /// candidate's `proposal_turn` in the store of `t`; `None` when the
    /// store is closed or has no keys.
    fn model_once_of(&mut self, t: Target, proposal_turn: &str) -> Option<String> {
        model_once(self.slot_mut(t).ledger.as_mut()?, proposal_turn)
    }

    /// R13's index of an open store, built from it on first use (design
    /// §3): the turn ids sit inside encrypted content. `None` when the
    /// store is closed or cannot be read: then nothing is written to it
    /// (review finding 2: an empty index would write every item again).
    fn index(&mut self, t: Target) -> Option<&mut BTreeSet<String>> {
        let slot = self.slot_mut(t);
        if slot.proposed.is_none() {
            let built = rules_index(slot.ledger.as_mut()?);
            if built.is_none() {
                log(&format!(
                    "extract: {} not read; its sessions are skipped",
                    slot.path.display()
                ));
            }
            slot.proposed = built;
        }
        slot.proposed.as_mut()
    }

    /// specs/E1b R11's index of an open store (the once-fingerprints of
    /// proposal turns with a model candidate, specs/R1a R8), built from it
    /// on first use. `None` when the store is closed or cannot be read.
    fn model_index(&mut self, t: Target) -> Option<&mut BTreeSet<String>> {
        let slot = self.slot_mut(t);
        if slot.model_proposed.is_none() {
            let built = model_index_of(slot.ledger.as_mut()?);
            if built.is_none() {
                log(&format!(
                    "extract: {} not read; its sessions are skipped",
                    slot.path.display()
                ));
            }
            slot.model_proposed = built;
        }
        slot.model_proposed.as_mut()
    }

    /// One ledger write as actor Phrone, provenance `engine` (R10), with
    /// the registry head moved over exactly this append, as for `turns.db`
    /// (D1 R17).
    fn write_ledger(&mut self, t: Target, w: Write) -> Result<(), String> {
        let actor = phrone_actor();
        self.write_ledger_as(t, w, actor, "engine").map(|_| ())
    }

    /// One ledger write with the registry head moved over exactly this
    /// append (D1 R17); the owner route writes through it too (R1a R17).
    fn write_ledger_as(
        &mut self,
        t: Target,
        w: Write,
        actor: serde_json::Value,
        provenance: &str,
    ) -> Result<phrone_core::ledger::Written, String> {
        let path = self.slot(t).path.clone();
        let Some(store) = self.slot(t).ledger.as_ref().map(Ledger::store) else {
            return Err("the store is closed".into());
        };
        let before = check_of(self.registry.as_ref(), &path, Some(store));
        let before_count = store.last_seq().unwrap_or(0);
        if before == Some(StoreCheck::Ok)
            && let Some(r) = self.registry.as_mut()
        {
            match r.record_pending(&path, 1) {
                Ok(()) => self.save_error = None,
                Err(e) => self.note_save_error(&format!(
                    "cannot record a pending write to {}: {e:?}",
                    path.display()
                )),
            }
        }
        let written = match self.slot_mut(t).ledger.as_mut() {
            Some(l) => l.write(w, actor, provenance).map_err(|e| match e {
                phrone_core::ledger::LedgerError::Refused(r) => r,
                other => format!("{other:?}"),
            }),
            None => Err("the store is closed".into()),
        };
        let written = match written {
            Ok(x) => x,
            Err(e) => {
                if before == Some(StoreCheck::Ok)
                    && let Some(r) = self.registry.as_mut()
                    && let Err(e) = r.record_pending(&path, 0)
                {
                    self.note_save_error(&format!("cannot clear the pending write: {e:?}"));
                }
                return Err(e);
            }
        };
        if self.stop_after_append {
            // Test seam: as if killed here.
            self.halted = true;
            return Err("stopped after the append (test seam)".into());
        }
        if before == Some(StoreCheck::Ok) {
            // Field borrows, so the registry can be borrowed mutably.
            let slot = match t {
                Target::Global => &self.global,
                Target::Project(i) => &self.projects[i],
            };
            let store = slot.ledger.as_ref().map(Ledger::store);
            let hash = store.and_then(|s| s.hash_at(written.seq).ok().flatten());
            let moved = match (self.registry.as_mut(), store, hash) {
                (Some(r), Some(s), Some(h)) => r.record_own_append(&path, s, before_count, &h),
                _ => Ok(()),
            };
            match moved {
                Ok(()) => self.save(),
                Err(e) => self.note_save_error(&format!(
                    "cannot record the head of {}: {e:?}",
                    path.display()
                )),
            }
        }
        Ok(written)
    }

    /// A project is registered when the turn's `project` is the directory
    /// that holds a registered `.phrone/phrone.db` (Q8 A; the test author's
    /// reading, kept).
    fn is_registered_project(&self, project: &str) -> bool {
        let Some(r) = self.registry.as_ref() else {
            return false;
        };
        let want = abs(Path::new(project));
        r.entries()
            .iter()
            .any(|e| project_dir(&e.path).is_some_and(|dir| abs(dir) == want))
    }

    /// Every open store with its id: `global.db`, `turns.db`, the open
    /// project dbs (specs/D2a R13). A store whose id cannot be read is left
    /// out.
    fn open_stores(&self) -> Vec<(String, &Store)> {
        let mut all: Vec<&Store> = Vec::new();
        if let Some(l) = &self.global.ledger {
            all.push(l.store());
        }
        if let Some(t) = &self.turns {
            all.push(t.store());
        }
        all.extend(
            self.projects
                .iter()
                .filter_map(|p| p.ledger.as_ref().map(Ledger::store)),
        );
        all.into_iter()
            .filter_map(|s| s.store_id().ok().map(|id| (id, s)))
            .collect()
    }

    /// specs/D2a R10, R11, specs/D2d R1: `(role, store, last seq, its
    /// hash)` of every open store; an empty store has seq 0 and no head.
    fn anchor_heads(&self) -> Vec<crate::anchor::StoreHead> {
        let mut all: Vec<(String, &Store)> = Vec::new();
        if let Some(l) = &self.global.ledger {
            all.push(("global".into(), l.store()));
        }
        if let Some(t) = &self.turns {
            all.push(("turns".into(), t.store()));
        }
        for p in &self.projects {
            if let Some(l) = &p.ledger {
                // Review H2: another spelling of the same path keeps the role.
                let role = phrone_core::anchor::project_role(&p.path);
                all.push((role, l.store()));
            }
        }
        all.into_iter()
            .filter_map(|(role, s)| {
                let store = s.store_id().ok()?;
                let seq = s.last_seq().unwrap_or(0);
                let head = if seq == 0 {
                    None
                } else {
                    s.hash_at(seq).ok().flatten()
                };
                Some(crate::anchor::StoreHead {
                    role,
                    store,
                    seq: if head.is_some() { seq } else { 0 },
                    head,
                })
            })
            .collect()
    }

    /// decision 074 §2: the hash at `seq` of the open store `store`.
    fn anchor_at(&self, store: &str, seq: u64) -> crate::anchor::HeadAt {
        use crate::anchor::HeadAt;
        match self.open_stores().into_iter().find(|(id, _)| id == store) {
            None => HeadAt::UnknownStore,
            Some((_, s)) => match s.hash_at(seq) {
                Ok(Some(h)) => HeadAt::Hash(h),
                Ok(None) | Err(_) => HeadAt::NoEvent,
            },
        }
    }

    fn health(&self) -> WriterHealth {
        let mut stores = Vec::new();
        let slot_health = |s: &Slot| {
            let store = s.ledger.as_ref().map(|l| l.store());
            StoreHealth {
                path: s.path.clone(),
                store_id: store
                    .and_then(|st| st.store_id().ok())
                    .or_else(|| s.store_id.clone()),
                count: store.and_then(|st| st.last_seq().ok()).unwrap_or(0),
                open: store.is_some(),
                error: s.error.clone(),
                check: match store {
                    Some(st) => check_of(self.registry.as_ref(), &s.path, Some(st)),
                    None => s.start_check.clone(),
                },
            }
        };
        stores.push(slot_health(&self.global));
        let turns_store = self.turns.as_ref().map(|t| t.store());
        stores.push(StoreHealth {
            path: self.turns_path.clone(),
            store_id: turns_store.and_then(|st| st.store_id().ok()),
            count: turns_store.and_then(|st| st.last_seq().ok()).unwrap_or(0),
            open: turns_store.is_some(),
            error: self.turns_error.clone(),
            check: match turns_store {
                Some(st) => check_of(self.registry.as_ref(), &self.turns_path, Some(st)),
                None => self.turns_start_check.clone(),
            },
        });
        for p in &self.projects {
            stores.push(slot_health(p));
        }
        let (turns, sessions_at_cap) = match &self.turns {
            Some(tl) => (
                TurnCounts {
                    human_observed: tl.count_of(Standing::HumanObserved),
                    unverified: tl.count_of(Standing::Unverified),
                    over_cap: tl.count_of(Standing::OverCap),
                    agent: tl.count_of(Standing::Agent),
                },
                tl.owner_sessions()
                    .filter(|(_, _, n)| *n >= self.cap)
                    .map(|(h, s, _)| (h.to_string(), s.to_string()))
                    .collect(),
            ),
            None => (TurnCounts::default(), Vec::new()),
        };
        WriterHealth {
            stores,
            turns,
            sessions_at_cap,
            hosts: self
                .turns
                .as_ref()
                .map(|tl| tl.hosts().map(str::to_string).collect())
                .unwrap_or_default(),
            unregistered_project_turns: self.unregistered,
            extract: self.extract_health.clone(),
            review_waiting: self.review_waiting(),
            registry_error: match (&self.registry_problem, &self.save_error) {
                (Some(p), Some(s)) => Some(format!("{p}; {s}")),
                (p, s) => p.clone().or_else(|| s.clone()),
            },
        }
    }
}

/// The project directory of a store at `<dir>/.phrone/<file>`.
/// specs/V1 R4, R6, C1, C2: one examined event of the read's current
/// store; a listed candidate goes to `found`, a forgotten or unreadable one
/// is counted.
fn examine(ledger: &Ledger, r: &mut Reading, seq: u64, bytes: &[u8]) {
    let (label, rank) = {
        let s = &r.stores[r.at];
        (s.label.clone(), s.rank)
    };
    let q = &r.query;
    let Ok(v) = serde_json::from_slice::<serde_json::Value>(bytes) else {
        return;
    };
    let p = &v["predicate"];
    if p["header"]["kind"] != "decision.proposed" {
        return;
    }
    let origin = p["body"]["origin"].as_str().unwrap_or("");
    if !q.all && origin != "owner_approved_proposal" {
        return;
    }
    let at = p["header"]["recorded_at"].as_str().unwrap_or("");
    let ms = extract::utc_millis(at);
    if let Some(f) = r.from
        && ms.is_none_or(|m| m < f)
    {
        return;
    }
    // Review L5, C1: no content at all is not a candidate; content whose
    // key was destroyed is forgotten.
    let c = match ledger.store().content(seq) {
        Ok(None) if p["body"]["content"]["key_id"].is_string() => {
            r.forgotten += 1;
            return;
        }
        Ok(None) => return,
        Ok(Some(c)) if c.is_object() => c,
        _ => {
            r.unreadable += 1;
            log(&format!("decisions: {label}: event {seq} cannot be read"));
            return;
        }
    };
    if c["extractor"] != extract::EXTRACTOR {
        return;
    }
    if !c["statement"].is_string() {
        r.unreadable += 1;
        log(&format!("decisions: {label}: event {seq} has no statement"));
        return;
    }
    if q.host
        .as_ref()
        .is_some_and(|h| c["source"]["host"] != h.as_str())
    {
        return;
    }
    let id = p["body"]["object_id"].as_str().unwrap_or("");
    let state = ledger.object(id).map_or("unknown", |o| o.state);
    r.found.push((
        ms.unwrap_or(i64::MIN),
        rank,
        seq,
        serde_json::json!({
            "id": id,
            "store": label,
            "recorded_at": at,
            "origin": origin,
            "state": state,
            "statement": c["statement"],
            "approval": c["approval"],
            "source": c["source"],
        }),
    ));
}

/// specs/V1 R5: the answer of a finished read, newest first, at most
/// `limit`.
fn finish(r: Reading) -> DecisionsReply {
    if let Some(e) = r.failed {
        return DecisionsReply::Failed(e);
    }
    let mut found = r.found;
    found.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)).then(b.2.cmp(&a.2)));
    let more = found.len() > r.query.limit;
    found.truncate(r.query.limit);
    DecisionsReply::Done(serde_json::json!({
        "decisions": found.into_iter().map(|f| f.3).collect::<Vec<_>>(),
        "more": more,
        "left_out": {"forgotten": r.forgotten, "unreadable": r.unreadable},
        "stores_not_open": r.not_open,
    }))
}

fn project_dir(db: &Path) -> Option<&Path> {
    let dot = db.parent()?;
    if dot.file_name()? != ".phrone" {
        return None;
    }
    dot.parent()
}

/// A stored turn as the rules see it. An agent turn the verified shim
/// did not send is passed as `Unverified` (specs/E1a R8b, review finding
/// 1): its proposal is approved only uncertainly.
fn rule_turn(t: StoredTurn) -> extract::Turn {
    let standing = match t.standing {
        Standing::Agent if t.caller["verified"] != true => Standing::Unverified,
        s => s,
    };
    extract::Turn {
        turn_id: t.turn_id,
        role: t.role,
        standing,
        text: t.text,
        recorded_at: t.recorded_at,
    }
}

/// R13: `(proposal_turn, item)` of every `decision.proposed` whose content
/// says `extractor: rules-v1` (forgotten content is skipped). `None` when
/// the store cannot be read.
/// specs/R1a R8: `HMAC(store secret, "extract-once" 0x00 proposal_turn 0x00 item)`.
fn once(l: &mut Ledger, proposal_turn: &str, item: u64) -> Option<String> {
    let mut v = proposal_turn.as_bytes().to_vec();
    v.push(0);
    v.extend_from_slice(item.to_string().as_bytes());
    l.fingerprint("extract-once", &v).ok()
}

/// R13's index (specs/R1a R8): the `once` of each rules candidate, read in
/// clear; for a candidate written before R1a (no `once`), computed from its
/// decrypted source. A forgotten candidate keeps its `once`.
fn rules_index(l: &mut Ledger) -> Option<BTreeSet<String>> {
    let mut set = BTreeSet::new();
    let rows = l.store().stored().ok()?;
    let mut older = Vec::new();
    for (seq, bytes) in rows {
        let Ok(v) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
            continue;
        };
        if v["predicate"]["header"]["kind"] != "decision.proposed" {
            continue;
        }
        if let Some(o) = v["predicate"]["body"]["once"].as_str() {
            set.insert(o.to_string());
            continue;
        }
        let Ok(Some(c)) = l.store().content(seq) else {
            continue;
        };
        if c["extractor"] != extract::EXTRACTOR {
            continue;
        }
        if let (Some(t), Some(i)) = (
            c["source"]["proposal_turn"].as_str(),
            c["source"]["item"].as_u64(),
        ) {
            older.push((t.to_string(), i));
        }
    }
    for (t, i) in older {
        set.insert(once(l, &t, i)?);
    }
    Some(set)
}

/// specs/R1a R8 for E1b R11: `HMAC(store secret, "extract-once-model"
/// 0x00 proposal_turn)`. Its own field, so it never equals a rules
/// candidate's `once`.
fn model_once(l: &mut Ledger, proposal_turn: &str) -> Option<String> {
    l.fingerprint("extract-once-model", proposal_turn.as_bytes())
        .ok()
}

/// E1b R11's index (specs/R1a R8): every `once` in clear (the rules' keys
/// cannot collide with the model's, so they may share the set); for a
/// model candidate written before R1a (no `once`), computed from its
/// decrypted source. A forgotten candidate keeps its `once`.
fn model_index_of(l: &mut Ledger) -> Option<BTreeSet<String>> {
    let mut set = BTreeSet::new();
    let rows = l.store().stored().ok()?;
    let mut older = Vec::new();
    for (seq, bytes) in rows {
        let Ok(v) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
            continue;
        };
        if v["predicate"]["header"]["kind"] != "decision.proposed" {
            continue;
        }
        if let Some(o) = v["predicate"]["body"]["once"].as_str() {
            set.insert(o.to_string());
            continue;
        }
        let Ok(Some(c)) = l.store().content(seq) else {
            continue;
        };
        if c["extractor"] != phrone_core::model::EXTRACTOR {
            continue;
        }
        if let Some(t) = c["source"]["proposal_turn"].as_str() {
            older.push(t.to_string());
        }
    }
    for t in older {
        set.insert(model_once(l, &t)?);
    }
    Some(set)
}

/// specs/E1b R4, R5, R8: the model part of a local run, on its own thread.
/// It holds no store and writes nothing: each session's checked candidates
/// go to the writer as `ExtractModel`, and the end as `ExtractEnd`. When
/// the writer is gone it ends at once (R5); the reply is then dropped and
/// the request gets 503.
struct ModelRun {
    work: Vec<ModelWork>,
    counts: ExtractCounts,
    local: LocalSpec,
    call: std::time::Duration,
    last_start: std::time::Duration,
    /// When the run began (before the rules), for `last_start` (R8).
    started: std::time::Instant,
    /// Set when the writer has ended (R5).
    stopped: Arc<AtomicBool>,
    now: String,
}

/// Sets its flag when dropped.
struct SetOnDrop(Arc<AtomicBool>);

impl Drop for SetOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

/// Until disarmed, sends `ExtractAborted` when dropped, so a model thread
/// that unwinds still clears `busy` (R3).
struct AbortOnDrop<'a> {
    jobs: &'a Sender<Job>,
    armed: bool,
}

impl Drop for AbortOnDrop<'_> {
    fn drop(&mut self) {
        if self.armed {
            let _ = self.jobs.send(Job::ExtractAborted);
        }
    }
}

impl ModelRun {
    fn go(self, jobs: &Sender<Job>, reply: Sender<ExtractReply>) {
        use phrone_core::model;
        use phrone_core::provider::Provider;
        let mut guard = AbortOnDrop { jobs, armed: true };
        let started = self.started;
        let provider = crate::local::LocalProvider {
            addr: "127.0.0.1".into(),
            port: self.local.port,
            model: self.local.model.clone(),
            limit: self.call,
        };
        let mut n = self.counts;
        let mut m = n.model.take().unwrap_or_default();
        let mut calls = 0u64;
        for (session, turns) in self.work {
            let mut candidates = Vec::new();
            let (mut dropped, mut left) = (0u64, 0u64);
            let mut outcome = Ok(());
            for w in model::windows(&turns) {
                // R5: the writer ended: stop here, writing nothing; the
                // reply is dropped and the request gets 503.
                if self.stopped.load(Ordering::SeqCst) {
                    return;
                }
                if started.elapsed() >= self.last_start {
                    outcome = Err(false);
                    break;
                }
                calls += 1;
                let answer = provider
                    .complete(&model::prompt(&w))
                    .map_err(|e| e.to_string())
                    .and_then(|text| model::parse_answer(&text));
                let items = match answer {
                    Ok(items) => items,
                    Err(e) => {
                        log(&format!(
                            "extract: model call for {}/{}: {e}",
                            session.host, session.session_id
                        ));
                        outcome = Err(true);
                        break;
                    }
                };
                let c = model::check(&turns, &w, &items, &self.now);
                dropped += c.dropped as u64;
                left += c.left_to_rules as u64;
                candidates.extend(c.candidates);
            }
            match outcome {
                Err(true) => {
                    m.failed += 1;
                    continue;
                }
                Err(false) => {
                    m.not_reached += 1;
                    continue;
                }
                Ok(()) => {}
            }
            m.dropped += dropped;
            m.left_to_rules += left;
            if candidates.is_empty() {
                continue;
            }
            let (ack, acked) = std::sync::mpsc::channel();
            let sent = jobs.send(Job::ExtractModel {
                session,
                candidates,
                model: self.local.model.clone(),
                ack,
            });
            let Some(a) = sent.ok().and_then(|()| acked.recv().ok()) else {
                return;
            };
            m.candidates += a.written;
            n.approved += a.approved;
            n.assistant_only += a.assistant_only;
            n.already += a.already;
        }
        n.model = Some(m);
        if self.stopped.load(Ordering::SeqCst) {
            return;
        }
        guard.armed = false;
        let _ = jobs.send(Job::ExtractEnd {
            counts: n,
            calls,
            reply,
        });
    }
}

fn abs(p: &Path) -> PathBuf {
    std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf())
}

/// The R17 class of the store at `path`, `None` when it is not registered
/// (or the registry is unreadable).
fn check_of(registry: Option<&Registry>, path: &Path, store: Option<&Store>) -> Option<StoreCheck> {
    let r = registry?;
    let e = r.entry(path)?;
    Some(r.check(e, store))
}

fn register(r: &mut Registry, path: &Path, store: &Store) -> bool {
    match r.add(path, store) {
        Ok(()) => true,
        Err(e) => {
            log(&format!("cannot register {}: {e:?}", path.display()));
            false
        }
    }
}

/// Anything but `Ok` goes to the daemon log, with the path and both values
/// (R17).
fn report(path: &Path, check: Option<&StoreCheck>) {
    match check {
        None | Some(StoreCheck::Ok) => {}
        Some(c) => log(&format!(
            "store check {}: {c:?} (reported in health; nothing is blocked)",
            path.display()
        )),
    }
}

/// Actor Phrone for the daemon's own writes (E1a R10, R1a §1 Terms).
fn phrone_actor() -> serde_json::Value {
    serde_json::json!({
        "type": "service",
        "id": format!("phroned@{}", phrone_core::version()),
    })
}

/// Actor owner for the owner route's writes of yours (R1a §1 Terms).
fn owner_actor() -> serde_json::Value {
    serde_json::json!({"type": "human", "id": "owner"})
}

/// R1a R17: review writes into one store, each moving the registry head as
/// the daemon's other writes do (D1 R17).
struct Booked<'a> {
    w: &'a mut Writer,
    t: Target,
}

impl review::Sink for Booked<'_> {
    fn ledger(&self) -> &Ledger {
        // `with_store` builds a `Booked` only for an open store, and the
        // writer thread is the only one that closes stores.
        #[allow(clippy::expect_used)]
        self.w
            .slot(self.t)
            .ledger
            .as_ref()
            .expect("owner jobs run on open stores only")
    }

    fn put(
        &mut self,
        w: Write,
        actor: serde_json::Value,
        provenance: &str,
    ) -> Result<phrone_core::ledger::Written, phrone_core::ledger::LedgerError> {
        self.w
            .write_ledger_as(self.t, w, actor, provenance)
            .map_err(phrone_core::ledger::LedgerError::Refused)
    }
}

fn ok(v: serde_json::Value) -> serde_json::Value {
    serde_json::json!({"ok": v})
}

fn err(kind: &str, detail: &str) -> serde_json::Value {
    serde_json::json!({"error": {"type": kind, "detail": detail}})
}

impl Writer {
    /// The open stores with their labels (`global`, or the project
    /// directory), as the decisions read names them.
    fn open_targets(&self) -> Vec<(String, Target)> {
        let mut out = Vec::new();
        if self.global.ledger.is_some() {
            out.push(("global".to_string(), Target::Global));
        }
        for (i, s) in self.projects.iter().enumerate() {
            if s.ledger.is_some()
                && let Some(dir) = project_dir(&s.path)
            {
                out.push((dir.display().to_string(), Target::Project(i)));
            }
        }
        out
    }

    /// R18: Proposed decisions in the open stores, as the queue counts them.
    fn review_waiting(&self) -> u64 {
        self.open_targets()
            .iter()
            .filter_map(|(_, t)| self.slot(*t).ledger.as_ref())
            .map(|l| {
                l.objects()
                    .iter()
                    .filter(|o| {
                        o.kind == phrone_core::objects::ObjectKind::Decision
                            && o.state == "Proposed"
                    })
                    .count() as u64
            })
            .sum()
    }

    /// The open store that holds decision `id` (review finding 5: only a
    /// decision; a question or link id is not found).
    fn target_of_object(&self, id: &str) -> Option<(String, Target)> {
        self.open_targets().into_iter().find(|(_, t)| {
            self.slot(*t).ledger.as_ref().is_some_and(|l| {
                l.object(id)
                    .is_some_and(|o| o.kind == phrone_core::objects::ObjectKind::Decision)
            })
        })
    }

    /// specs/R1a R15, R16: run one owner operation and answer it.
    fn owner_job(&mut self, op: OwnerOp, reply: &Sender<serde_json::Value>) {
        let answer = self.owner_answer(op);
        let _ = reply.send(answer);
        self.note("owner");
    }

    fn owner_answer(&mut self, op: OwnerOp) -> serde_json::Value {
        use serde_json::json;
        let actors = review::Actors {
            owner: owner_actor(),
            phrone: phrone_actor(),
        };
        match op {
            OwnerOp::Queue => {
                let mut all = Vec::new();
                for (label, t) in self.open_targets() {
                    if let Some(l) = self.slot(t).ledger.as_ref() {
                        for i in review::queue(l, &label) {
                            all.push(json!({
                                "id": i.id,
                                "store": i.store,
                                "origin": i.origin,
                                "statement": i.statement,
                                "content": match i.content {
                                    review::ItemContent::Readable => "readable",
                                    review::ItemContent::Forgotten => "forgotten",
                                    review::ItemContent::Unreadable => "unreadable",
                                },
                                "approval": i.approval,
                                "source": i.source,
                                "recorded_at": i.recorded_at,
                            }));
                        }
                    }
                }
                ok(json!(all))
            }
            OwnerOp::Questions { store } => {
                let Some((_, t)) = self.open_targets().into_iter().find(|(l, _)| *l == store)
                else {
                    return err("unknown-store", &format!("no open store {store:?}"));
                };
                let Some(l) = self.slot(t).ledger.as_ref() else {
                    return err("unknown-store", &format!("no open store {store:?}"));
                };
                let qs: Vec<serde_json::Value> = review::questions(l)
                    .into_iter()
                    .map(|q| {
                        json!({
                            "id": q.id,
                            "state": q.state,
                            "text": q.text,
                            "answer": q.answer.map(|a| json!({"id": a.id, "statement": a.statement})),
                        })
                    })
                    .collect();
                ok(json!(qs))
            }
            OwnerOp::Statement { id } => match self.decision_store(&id) {
                Ok((_, t)) => {
                    let l = self.slot(t).ledger.as_ref();
                    let st = l
                        .and_then(|l| review::forget_preview(l, &id).ok())
                        .and_then(|p| p.statement);
                    ok(json!({"statement": st}))
                }
                Err(e) => e,
            },
            OwnerOp::Preview { id } => match self.decision_store(&id) {
                Ok((_, t)) => {
                    let Some(l) = self.slot(t).ledger.as_ref() else {
                        return err("store-closed", "the store is closed");
                    };
                    match review::forget_preview(l, &id) {
                        Ok(p) => ok(json!({
                            "id": p.id,
                            "kind": format!("{:?}", p.kind),
                            "state": p.state,
                            "statement": p.statement,
                            "links": p.links,
                            "question_reopens": p.question_reopens,
                        })),
                        Err(e) => review_err(&e, "", None),
                    }
                }
                Err(e) => e,
            },
            OwnerOp::Confirm { id, question } => self.with_store(&id, |b, label| {
                match review::confirm(b, &id, question, &actors) {
                    Ok(c) => ok(json!({"question": c.question, "seqs": c.seqs})),
                    Err(e) => review_err(&e, label, None),
                }
            }),
            OwnerOp::Resolve {
                id,
                choice,
                against,
                question,
            } => self.with_store(&id, |b, label| {
                match review::resolve(b, &id, choice, &against, question, &actors) {
                    Ok(seqs) => ok(json!({"seqs": seqs})),
                    Err(e) => review_err(&e, label, None),
                }
            }),
            OwnerOp::Edit {
                id,
                statement,
                question,
            } => self.with_store(&id, |b, label| {
                let known: BTreeSet<String> = review::Sink::ledger(b)
                    .objects()
                    .into_iter()
                    .map(|o| o.id)
                    .collect();
                match review::edit(b, &id, &statement, question, &actors) {
                    Ok(e) => ok(json!({"id": e.id, "question": e.question, "seqs": e.seqs})),
                    Err(e) => {
                        // R6: on a conflict the edited proposal exists; name it
                        // so the client can resolve on it.
                        let edited = review::Sink::ledger(b)
                            .objects()
                            .into_iter()
                            .map(|o| o.id)
                            .find(|o| !known.contains(o));
                        review_err(&e, label, edited)
                    }
                }
            }),
            OwnerOp::Reject { ids } => {
                let mut out = Vec::new();
                for id in ids {
                    let one = self.with_store(&id, |b, label| {
                        match review::reject(b, std::slice::from_ref(&id), &actors).pop() {
                            Some(Ok(seq)) => ok(json!(seq)),
                            Some(Err(e)) => review_err(&e, label, None),
                            None => err("refused", "nothing rejected"),
                        }
                    });
                    out.push(json!({"id": id, "result": one}));
                }
                ok(json!(out))
            }
            OwnerOp::Forget { id } => {
                self.with_store(&id, |b, label| match review::forget(b, &id, &actors) {
                    Ok(seq) => ok(json!({"seq": seq})),
                    Err(e) => review_err(&e, label, None),
                })
            }
        }
    }

    /// The open store of decision `id`, or the error answer.
    fn decision_store(&self, id: &str) -> Result<(String, Target), serde_json::Value> {
        self.target_of_object(id)
            .ok_or_else(|| err("not-found", &format!("no decision {id} in an open store")))
    }

    /// Run `f` with a booked sink on the store of `id`.
    fn with_store(
        &mut self,
        id: &str,
        f: impl FnOnce(&mut Booked<'_>, &str) -> serde_json::Value,
    ) -> serde_json::Value {
        let (label, t) = match self.decision_store(id) {
            Ok(x) => x,
            Err(e) => return e,
        };
        let mut b = Booked { w: self, t };
        f(&mut b, &label)
    }
}

/// An R15 error answer for a review error; a conflict names the active
/// answer (R4) with its store label, and an edit's proposal when known.
fn review_err(e: &review::ReviewError, label: &str, edited: Option<String>) -> serde_json::Value {
    use serde_json::json;
    match e {
        review::ReviewError::Conflict { active } => json!({"error": {
            "type": "conflict",
            "detail": format!(
                "the question already has an active answer: {} ({})",
                active.statement.as_deref().unwrap_or("[no text]"),
                active.id
            ),
            "active": {
                "id": active.id,
                "statement": active.statement,
                "store": label,
                "host": active.host,
            },
            "edited": edited,
        }}),
        review::ReviewError::NotProposed => err("not-proposed", "the decision is not proposed"),
        review::ReviewError::OtherStore => err(
            "other-store",
            "the question is not in this decision's store",
        ),
        review::ReviewError::Refused { written, reason } => json!({"error": {
            "type": "refused",
            "detail": reason,
            "written": written,
        }}),
        review::ReviewError::Invalid(why) => err("invalid", why),
    }
}

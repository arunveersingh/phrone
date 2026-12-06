//! The single writer thread and its job channel (specs/D1 R1, R3, R12,
//! R13, R15, R17; design §3, §6).
//!
//! The writer owns every open store (`global.db`, `turns.db`, the project
//! dbs) and the registry. Connection threads send it jobs and wait for the
//! reply, so every write to every store happens on this one thread, in one
//! order. It writes only `turns.db` (and the registry head of `turns.db`
//! after its own writes); `global.db` and project dbs are opened and
//! checked, never written over the socket (R7).

use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};

use phrone_core::keys::{KeyError, KeyRing, MasterKey};
use phrone_core::ledger::Ledger;
use phrone_core::registry::{Registry, StoreCheck};
use phrone_core::store::{Store, SystemClock, UuidV7Ids};
use phrone_core::turnlog::{NewTurn, Standing, TurnLog, TurnLogError};

use crate::caller::hex;
use crate::health::{StoreHealth, TurnCounts};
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
}

pub enum Job {
    Turn(TurnJob, Sender<TurnReply>),
    Health(Sender<WriterHealth>),
    Stop,
}

/// One store the daemon knows of.
struct Slot {
    path: PathBuf,
    ledger: Option<Ledger>,
    error: Option<String>,
    /// The class found at start; kept for a store that is not open.
    start_check: Option<StoreCheck>,
    store_id: Option<String>,
}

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
}

fn log(msg: &str) {
    eprintln!("phroned: {msg}");
}

impl Writer {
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
            },
            projects: Vec::new(),
            registry: None,
            registry_problem,
            save_error: None,
            unregistered: 0,
            stop_after_append: false,
            halted: false,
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
    /// `turns.db` and the writer then stops at once, before the registry
    /// head is updated or saved, as a kill at that point would. Only with
    /// the `testing` feature, which a release build of phroned never has.
    #[cfg(feature = "testing")]
    pub fn stop_after_next_append(&mut self) {
        self.stop_after_append = true;
    }

    /// Serve jobs until `Stop` (or every sender is gone).
    pub fn run(mut self, jobs: Receiver<Job>) {
        while let Ok(job) = jobs.recv() {
            match job {
                Job::Turn(t, reply) => {
                    let _ = reply.send(self.turn(t));
                    if self.halted {
                        break;
                    }
                }
                Job::Health(reply) => {
                    let _ = reply.send(self.health());
                }
                Job::Stop => break,
            }
        }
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

    /// A project is registered when the turn's `project` is the directory
    /// that holds a registered `.phrone/phrone.db` (Q8 A; the test author's
    /// reading, kept).
    fn is_registered_project(&self, project: &str) -> bool {
        let Some(r) = self.registry.as_ref() else {
            return false;
        };
        let want = abs(Path::new(project));
        r.entries().iter().any(|e| {
            e.path.parent().is_some_and(|dot| {
                dot.file_name().is_some_and(|n| n == ".phrone")
                    && dot.parent().is_some_and(|dir| abs(dir) == want)
            })
        })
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
            registry_error: match (&self.registry_problem, &self.save_error) {
                (Some(p), Some(s)) => Some(format!("{p}; {s}")),
                (p, s) => p.clone().or_else(|| s.clone()),
            },
        }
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

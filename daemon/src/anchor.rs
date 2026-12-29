//! Anchoring (specs/D2a R10–R15, R18; decisions 069, 074): the daemon sends
//! each store's head to the root-owned helper `phrone-anchord` on start and
//! whenever it moved, and checks the helper's log against its stores.
//!
//! The anchor thread holds no store. It asks the writer for the heads
//! (`Job::AnchorHeads`) and has the writer check the log in slices of at
//! most [`CHECK_SLICE`] entries (`Job::AnchorCheck`), so a turn waits at
//! most one slice (R15, decision 070). The helper is reached through an
//! [`AnchorLink`] with a 2-second limit; nothing here blocks the writer
//! while the helper is down or slow.

use std::collections::BTreeMap;
use std::io::{ErrorKind, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use phrone_core::anchor::{Entry, Replaced, Report, parse_log, replaced, request_line};
use phrone_core::store::Clock;

use crate::writer::Job;

/// Entries checked per writer job (R15).
pub const CHECK_SLICE: usize = 500;

/// The helper connection limit (R15).
pub const LINK_TIMEOUT: Duration = Duration::from_secs(2);

/// How many problems health lists (R13).
pub const PROBLEMS_SHOWN: usize = 3;

/// Why a request did not reach an acknowledged anchor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkError {
    /// No socket, or nothing listening: the helper is not installed or not
    /// running.
    Missing,
    /// The helper answered `error <reason>`.
    Refused(String),
    /// No answer within the limit.
    Timeout,
    Io(String),
}

/// The way to the helper: send one request line, get `ok` or a reason.
pub trait AnchorLink: Send {
    fn send(&self, line: &str) -> Result<(), LinkError>;

    /// Whether the log this helper writes is protected, so its entries can
    /// be trusted (review M1). The real helper's log must be root-owned
    /// with the system append-only flag; a test link has no such log.
    fn log_protected(&self, _log: &Path) -> Result<(), String> {
        Ok(())
    }
}

/// Review M1: the log is a regular file (not a symlink) with one link,
/// owned by root, with the system append-only flag, and every directory
/// above it is root-owned and not writable by group or others. Otherwise
/// anyone with the owner's uid could have put a fake log in its place.
pub fn log_protection(log: &Path) -> Result<(), String> {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let m = std::fs::symlink_metadata(log).map_err(|e| format!("{}: {e}", log.display()))?;
    if !m.file_type().is_file() {
        return Err(format!("{} is not a regular file", log.display()));
    }
    if m.uid() != 0 {
        return Err(format!("{} is not owned by root", log.display()));
    }
    if m.nlink() != 1 {
        return Err(format!("{} has more than one link", log.display()));
    }
    if !phrone_sys::has_system_append_only(log).unwrap_or(false) {
        return Err(format!("{} has no system append-only flag", log.display()));
    }
    let mut dir = log.parent();
    while let Some(d) = dir {
        let m = std::fs::symlink_metadata(d).map_err(|e| format!("{}: {e}", d.display()))?;
        if m.file_type().is_symlink()
            || !m.is_dir()
            || m.uid() != 0
            || m.permissions().mode() & 0o022 != 0
        {
            return Err(format!(
                "{} is not a root-owned directory closed to others",
                d.display()
            ));
        }
        dir = d.parent();
    }
    Ok(())
}

/// The helper's Unix socket (R1, R8).
pub struct SocketLink {
    pub path: PathBuf,
}

impl AnchorLink for SocketLink {
    fn log_protected(&self, log: &Path) -> Result<(), String> {
        log_protection(log)
    }

    fn send(&self, line: &str) -> Result<(), LinkError> {
        let s = match UnixStream::connect(&self.path) {
            Ok(s) => s,
            Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::ConnectionRefused) => {
                return Err(LinkError::Missing);
            }
            Err(e) => return Err(link_io(e)),
        };
        exchange(s, line)
    }
}

fn link_io(e: std::io::Error) -> LinkError {
    match e.kind() {
        ErrorKind::WouldBlock | ErrorKind::TimedOut => LinkError::Timeout,
        _ => LinkError::Io(e.to_string()),
    }
}

/// One request on a connected helper socket (R10, R12): write `line`, read
/// one answer line within [`LINK_TIMEOUT`] (at most 256 bytes), and map
/// `ok` / `error <reason>` / anything else. Split from [`SocketLink::send`]
/// so it can be tested over a socket pair (a test cannot bind a socket in
/// the sandbox).
pub fn exchange(mut s: UnixStream, line: &str) -> Result<(), LinkError> {
    s.set_read_timeout(Some(LINK_TIMEOUT)).map_err(link_io)?;
    s.set_write_timeout(Some(LINK_TIMEOUT)).map_err(link_io)?;
    s.write_all(line.as_bytes()).map_err(link_io)?;
    let started = std::time::Instant::now();
    let mut reply = Vec::new();
    let mut buf = [0u8; 128];
    while !reply.contains(&b'\n') {
        if reply.len() > 256 || started.elapsed() > LINK_TIMEOUT {
            return Err(LinkError::Timeout);
        }
        match s.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => reply.extend_from_slice(&buf[..n]),
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(e) => return Err(link_io(e)),
        }
    }
    let text = String::from_utf8_lossy(&reply);
    let first = text.split('\n').next().unwrap_or("");
    if first == "ok" {
        Ok(())
    } else if let Some(r) = first.strip_prefix("error ") {
        Err(LinkError::Refused(r.chars().take(200).collect()))
    } else if reply.is_empty() {
        Err(LinkError::Io("the helper closed without an answer".into()))
    } else {
        Err(LinkError::Io(
            "the helper's answer is not ok or error".into(),
        ))
    }
}

/// Anchor settings (design §1.4). `Config.anchor = None` turns anchoring
/// off: tests and embedded use never reach the owner's real helper or log.
pub struct AnchorConfig {
    pub link: Box<dyn AnchorLink>,
    pub log: PathBuf,
    pub interval: Duration,
}

/// The system socket, log and interval (`phroned`'s main, macOS).
pub const SYSTEM_SOCKET: &str = "/var/run/phrone-anchor.sock";
pub const SYSTEM_LOG: &str = "/Library/Application Support/Phrone/anchors/anchors.log";
pub const SYSTEM_INTERVAL: Duration = Duration::from_secs(15 * 60);

impl AnchorConfig {
    pub fn system() -> AnchorConfig {
        AnchorConfig {
            link: Box::new(SocketLink {
                path: PathBuf::from(SYSTEM_SOCKET),
            }),
            log: PathBuf::from(SYSTEM_LOG),
            interval: SYSTEM_INTERVAL,
        }
    }
}

/// One problem shown in health (R13).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub store: String,
    pub seq: u64,
    pub time: u64,
    /// `mismatch` or `missing-event`.
    pub kind: &'static str,
}

/// The anchor part of health (R12–R14).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AnchorHealth {
    /// `off`, `unsupported`, `missing`, `error <reason>`, `mismatch`, `ok`.
    pub state: String,
    /// RFC 3339; the last acknowledged anchor since the daemon started.
    pub last_ack_at: Option<String>,
    pub checked: u64,
    pub good: u64,
    pub mismatches: u64,
    pub missing: u64,
    pub other_stores: u64,
    pub bad_lines: u64,
    /// The first [`PROBLEMS_SHOWN`] mismatches and missing events, oldest
    /// entry first.
    pub problems: Vec<Problem>,
    /// specs/D2d R5, R8: the replaced roles (latched), by role.
    pub replaced: Vec<Replaced>,
    /// specs/D2d design clarification 2: `(role, store)` accepted by the
    /// owner, waiting for the helper's acknowledgement.
    pub accepted_pending: Vec<(String, String)>,
    /// specs/D2d R11: `(store, role, newest time)` of stores in the log
    /// that are not open, newest first, at most [`NOT_OPEN_SHOWN`].
    pub not_open: Vec<(String, Option<String>, u64)>,
    pub not_open_total: u64,
}

/// specs/D2d R11: how many not-open stores health lists.
pub const NOT_OPEN_SHOWN: usize = 50;

/// specs/D2d R9, R10: the owner's acceptances of replaced roles (role ->
/// the open store id accepted), shared by the owner route and the anchor
/// thread. Memory only.
#[derive(Default)]
pub struct Accepts {
    map: Mutex<BTreeMap<String, String>>,
    wake: Mutex<Option<Sender<()>>>,
}

impl Accepts {
    /// Record the acceptance and wake the anchor thread for a round now.
    pub fn accept(&self, role: &str, store: &str) {
        if let Ok(mut m) = self.map.lock() {
            m.insert(role.to_string(), store.to_string());
        }
        if let Ok(w) = self.wake.lock()
            && let Some(w) = w.as_ref()
        {
            let _ = w.send(());
        }
    }

    fn snapshot(&self) -> BTreeMap<String, String> {
        self.map.lock().map(|m| m.clone()).unwrap_or_default()
    }

    fn remove(&self, role: &str) {
        if let Ok(mut m) = self.map.lock() {
            m.remove(role);
        }
    }
}

impl AnchorHealth {
    pub fn with_state(state: &str) -> AnchorHealth {
        AnchorHealth {
            state: state.to_string(),
            last_ack_at: None,
            checked: 0,
            good: 0,
            mismatches: 0,
            missing: 0,
            other_stores: 0,
            bad_lines: 0,
            problems: Vec::new(),
            replaced: Vec::new(),
            accepted_pending: Vec::new(),
            not_open: Vec::new(),
            not_open_total: 0,
        }
    }

    /// Before the anchor thread runs: `unsupported` off macOS whatever the
    /// config (R18), `off` without settings, else `missing` until the first
    /// round finishes.
    pub fn initial(configured: bool) -> AnchorHealth {
        if !cfg!(target_os = "macos") {
            AnchorHealth::with_state("unsupported")
        } else if configured {
            AnchorHealth::with_state("missing")
        } else {
            AnchorHealth::with_state("off")
        }
    }
}

/// One store's head, from the writer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoreHead {
    /// specs/D2d R1.
    pub role: String,
    pub store: String,
    /// 0 for an empty store.
    pub seq: u64,
    /// `None` for an empty store.
    pub head: Option<[u8; 32]>,
}

/// The writer's answer about one `(store, seq)` (decision 074 §2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HeadAt {
    UnknownStore,
    NoEvent,
    Hash([u8; 32]),
}

/// What the log read gave.
enum LogRead {
    Text(String),
    NotThere,
    Failed(String),
}

fn read_log(path: &Path) -> LogRead {
    match std::fs::read(path) {
        Ok(b) => LogRead::Text(String::from_utf8_lossy(&b).into_owned()),
        Err(e) if e.kind() == ErrorKind::NotFound => LogRead::NotThere,
        Err(e) => LogRead::Failed(e.to_string()),
    }
}

/// The state from what the last round found (design §3): a problem in the
/// log first, then a bad log, then the helper link, then a log that is not
/// there yet.
fn state_of(
    latched: bool,
    replaced_any: bool,
    protection: &Result<(), String>,
    link: &Option<Result<(), LinkError>>,
    log: &LogRead,
    report: &Report,
    bad: u64,
) -> String {
    if latched || !report.mismatches.is_empty() || !report.missing.is_empty() {
        return "mismatch".into();
    }
    // specs/D2d R8: below mismatch, above every D2a error.
    if replaced_any {
        return "replaced".into();
    }
    if let Err(why) = protection {
        return format!(
            "error anchor log not protected: {}",
            why.chars().take(160).collect::<String>()
        );
    }
    if !report.unreadable.is_empty() {
        return format!(
            "error {} anchored event(s) could not be read",
            report.unreadable.len()
        );
    }
    if bad > 0 {
        return format!("error {bad} malformed line(s) in the anchor log");
    }
    if let LogRead::Failed(e) = log {
        return format!(
            "error anchor log unreadable: {}",
            e.chars().take(120).collect::<String>()
        );
    }
    match link {
        None => return "missing".into(),
        Some(Err(LinkError::Missing)) => return "missing".into(),
        Some(Err(LinkError::Refused(r))) => return format!("error {r}"),
        Some(Err(LinkError::Timeout)) => return "error timeout".into(),
        Some(Err(LinkError::Io(e))) => return format!("error {e}"),
        Some(Ok(())) => {}
    }
    if matches!(log, LogRead::NotThere) {
        return "missing".into();
    }
    "ok".into()
}

/// The running anchor thread.
pub struct Anchorer {
    stop: Arc<AtomicBool>,
    wake: Sender<()>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Anchorer {
    /// Start the thread (macOS with settings only; the caller checks).
    pub fn start(
        cfg: AnchorConfig,
        jobs: Sender<Job>,
        health: Arc<Mutex<AnchorHealth>>,
        accepts: Arc<Accepts>,
    ) -> std::io::Result<Anchorer> {
        let stop = Arc::new(AtomicBool::new(false));
        let (wake, wait) = mpsc::channel();
        if let Ok(mut w) = accepts.wake.lock() {
            *w = Some(wake.clone());
        }
        let st = Arc::clone(&stop);
        let thread = std::thread::Builder::new()
            .name("phroned-anchor".into())
            .spawn(move || run(&cfg, &jobs, &health, &accepts, &st, &wait))?;
        Ok(Anchorer {
            stop,
            wake,
            thread: Some(thread),
        })
    }

    /// Stop before the writer: nothing more is sent or published.
    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = self.wake.send(());
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for Anchorer {
    fn drop(&mut self) {
        self.stop();
    }
}

fn run(
    cfg: &AnchorConfig,
    jobs: &Sender<Job>,
    health: &Mutex<AnchorHealth>,
    accepts: &Accepts,
    stop: &AtomicBool,
    wait: &Receiver<()>,
) {
    // The last acknowledged head per store, since the daemon started.
    let mut acked: BTreeMap<String, (u64, [u8; 32])> = BTreeMap::new();
    let mut link: Option<Result<(), LinkError>> = None;
    let mut last_ack_at: Option<String> = None;
    // R13 (review L1): the first problems found; the state stays
    // `mismatch` until the daemon restarts.
    let mut latched: Option<Vec<Problem>> = None;
    // specs/D2d R6: the replaced roles, latched until accepted (R9).
    let mut replaced_roles: BTreeMap<String, Replaced> = BTreeMap::new();
    loop {
        let mut st = RoundState {
            acked: &mut acked,
            link: &mut link,
            last_ack_at: &mut last_ack_at,
            latched: &mut latched,
            replaced: &mut replaced_roles,
            accepts,
        };
        if round(cfg, jobs, health, stop, &mut st).is_none() {
            return;
        }
        // specs/D2d R9: a wake is a stop or an acceptance (a round now).
        match wait.recv_timeout(cfg.interval) {
            Err(RecvTimeoutError::Timeout) | Ok(()) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        if stop.load(Ordering::SeqCst) {
            return;
        }
    }
}

/// Ask the writer; `None` when it is gone.
fn ask<T>(jobs: &Sender<Job>, make: impl FnOnce(Sender<T>) -> Job) -> Option<T> {
    let (tx, rx) = mpsc::channel();
    jobs.send(make(tx)).ok()?;
    rx.recv().ok()
}

/// What one round reads and updates, kept for the daemon's lifetime.
struct RoundState<'a> {
    /// The last acknowledged head per store.
    acked: &'a mut BTreeMap<String, (u64, [u8; 32])>,
    /// The last round's helper result (`None` before the first round).
    link: &'a mut Option<Result<(), LinkError>>,
    last_ack_at: &'a mut Option<String>,
    latched: &'a mut Option<Vec<Problem>>,
    replaced: &'a mut BTreeMap<String, Replaced>,
    accepts: &'a Accepts,
}

/// One round: anchor the moved heads (R10, R11), then check the log (R13,
/// R14) and publish. `None` when the daemon is stopping.
fn round(
    cfg: &AnchorConfig,
    jobs: &Sender<Job>,
    health: &Mutex<AnchorHealth>,
    stop: &AtomicBool,
    st: &mut RoundState<'_>,
) -> Option<()> {
    let heads = ask(jobs, Job::AnchorHeads)?;
    // specs/D2d R5–R7 (design clarification 1): before anything is sent,
    // the newest entry per role, from the log text alone; a replaced role
    // is latched and not anchored, so its old entry stays the newest.
    if let LogRead::Text(t) = read_log(&cfg.log) {
        let (entries, _) = parse_log(&t);
        let mut newest = BTreeMap::new();
        for e in entries {
            if let Some(role) = e.role {
                newest.insert(role, (e.store, e.time));
            }
        }
        let open: Vec<(&str, &str)> = heads
            .iter()
            .map(|h| (h.role.as_str(), h.store.as_str()))
            .collect();
        for r in replaced(&newest, &open) {
            st.replaced.entry(r.role.clone()).or_insert(r);
        }
    }
    let accepted = st.accepts.snapshot();
    // An acceptance counts only for the store that is open now (R9).
    let is_accepted = |role: &str, store: &str| accepted.get(role).is_some_and(|s| s == store);
    let mut sent_any = false;
    // Review L2: the first failure of the round wins over later acks.
    let mut round_err: Option<LinkError> = None;
    for h in &heads {
        let forced = st.replaced.contains_key(&h.role) && is_accepted(&h.role, &h.store);
        if st.replaced.contains_key(&h.role) && !forced {
            continue; // R7
        }
        let Some(head) = h.head else { continue };
        if !forced && st.acked.get(&h.store) == Some(&(h.seq, head)) {
            continue;
        }
        if stop.load(Ordering::SeqCst) {
            return None;
        }
        sent_any = true;
        let r = cfg
            .link
            .send(&request_line(&h.role, &h.store, h.seq, &head));
        let give_up = matches!(
            r,
            Err(LinkError::Missing | LinkError::Timeout | LinkError::Io(_))
        );
        match r {
            Ok(()) => {
                st.acked.insert(h.store.clone(), (h.seq, head));
                *st.last_ack_at = Some(phrone_core::store::SystemClock.now());
                if forced {
                    // R9: the accepted store's entry is now the newest.
                    st.replaced.remove(&h.role);
                    st.accepts.remove(&h.role);
                }
            }
            Err(e) => {
                if round_err.is_none() {
                    round_err = Some(e);
                }
            }
        }
        if give_up {
            break; // the helper is down: retry next interval (R12)
        }
    }
    if sent_any {
        *st.link = Some(round_err.map_or(Ok(()), Err));
    } else if st.link.is_none() {
        *st.link = Some(Ok(()));
    }
    let protection = cfg.link.log_protected(&cfg.log);
    if stop.load(Ordering::SeqCst) {
        return None;
    }

    let log = read_log(&cfg.log);
    let (entries, bad) = match &log {
        LogRead::Text(t) => parse_log(t),
        _ => (Vec::new(), 0),
    };
    let mut report = Report::default();
    for slice in entries.chunks(CHECK_SLICE) {
        if stop.load(Ordering::SeqCst) {
            return None;
        }
        let part: Vec<Entry> = slice.to_vec();
        let r = ask(jobs, |reply| Job::AnchorCheck {
            entries: part,
            reply,
        })?;
        report.merge(r);
    }

    let mut problems: Vec<Problem> = report
        .mismatches
        .iter()
        .map(|m| (m, "mismatch"))
        .chain(report.missing.iter().map(|m| (m, "missing-event")))
        .map(|(m, kind)| Problem {
            store: m.store.clone(),
            seq: m.seq,
            time: m.time,
            kind,
        })
        .collect();
    problems.sort_by_key(|p| p.time);
    problems.truncate(PROBLEMS_SHOWN);
    if !problems.is_empty() && st.latched.is_none() {
        *st.latched = Some(problems.clone());
    }
    if problems.is_empty()
        && let Some(first) = st.latched.as_ref()
    {
        problems.clone_from(first);
    }
    // R8 and clarification 2: an accepted role whose open store is empty
    // (it cannot be anchored yet) is listed apart and does not raise
    // `replaced`; any other role stays replaced until the ack (R9).
    let empty: Vec<&str> = heads
        .iter()
        .filter(|h| h.head.is_none())
        .map(|h| h.store.as_str())
        .collect();
    let (pending, shown): (Vec<&Replaced>, Vec<&Replaced>) = st.replaced.values().partition(|r| {
        is_accepted(&r.role, &r.open_store) && empty.contains(&r.open_store.as_str())
    });
    let mut not_open: Vec<(String, Option<String>, u64)> = report
        .not_open
        .iter()
        .map(|(s, (r, t))| (s.clone(), r.clone(), *t))
        .collect();
    not_open.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.0.cmp(&b.0)));
    let not_open_total = not_open.len() as u64;
    not_open.truncate(NOT_OPEN_SHOWN);
    let next = AnchorHealth {
        state: state_of(
            st.latched.is_some(),
            !shown.is_empty(),
            &protection,
            st.link,
            &log,
            &report,
            bad,
        ),
        last_ack_at: st.last_ack_at.clone(),
        checked: report.checked,
        good: report.good,
        mismatches: report.mismatches.len() as u64,
        missing: report.missing.len() as u64,
        other_stores: report.other_stores,
        bad_lines: bad,
        problems,
        replaced: shown.into_iter().cloned().collect(),
        accepted_pending: pending
            .into_iter()
            .map(|r| (r.role.clone(), r.open_store.clone()))
            .collect(),
        not_open,
        not_open_total,
    };
    if stop.load(Ordering::SeqCst) {
        return None;
    }
    if let Ok(mut h) = health.lock() {
        *h = next;
    }
    Some(())
}

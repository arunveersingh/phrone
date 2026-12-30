//! phroned: one daemon per user, the single writer of every store, serving a
//! small API subset on a Unix socket (specs/D1; decisions 034, 036, 051, 052).
//!
//! No TCP or UDP anywhere (R5). Every connection is identified by its peer
//! credentials before any request is read (R8), every write goes through the
//! one writer thread (R1), and the socket can only append turns to
//! `turns.db` (R6, R7).
#![forbid(unsafe_code)]

pub mod anchor;
pub mod api;
pub mod caller;
pub mod decisions;
pub mod health;
pub mod http;
pub mod limits;
pub mod local;
pub mod owner;
pub mod peer;
pub mod signals;
mod spool;
pub mod writer;

use std::collections::BTreeMap;
use std::fs::File;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use phrone_core::keys::{KeyError, KeyRing, MasterKey};
use phrone_core::store::Clock;
use phrone_core::turnlog::{NewTurn, Role, Standing};
use serde_json::{Map, Value, json};

pub use caller::{Caller, same_caller};
pub use health::{ExtractHealth, Health, HookEntry, SpoolHealth, StoreHealth, TurnCounts};
pub use peer::{Peer, PeerSource};

use api::Group;
use http::{ReadError, Reader, Refusal, Request};
use limits::{IDLE, MAX_CONNECTIONS, SeqCheck};
use peer::ExeHasher;
use writer::{
    DecisionsReply, ExtractFilter, ExtractReply, Job, LocalSpec, SharedMaster, TurnJob, TurnReply,
    Writer,
};

/// Everything the daemon needs; injected so tests use a fixed master key and
/// a fake peer source.
pub struct Config {
    /// `$PHRONE_HOME` (R2).
    pub home: PathBuf,
    pub master: Box<dyn MasterKey>,
    pub peers: Box<dyn PeerSource>,
    /// SHA-256 of the `phrone` shim next to the running `phroned` (Q2).
    pub expected_shim: Option<[u8; 32]>,
    /// Owner turns per `(host, session_id)` standing `human_observed` (R13).
    pub cap: u64,
    /// specs/D2a design §1.4: `None` turns anchoring off (tests, embedded
    /// use); `phroned`'s main sets the system helper on macOS.
    pub anchor: Option<anchor::AnchorConfig>,
}

/// Why the daemon did not start.
#[derive(Debug)]
pub enum StartError {
    /// `run/phroned.lock` is held by another daemon (R1).
    AlreadyRunning,
    /// `run/` exists with a mode wider than 0700 (R2).
    UnsafePermissions {
        path: PathBuf,
    },
    /// The socket path is longer than the platform allows (R2).
    SocketPathTooLong {
        path: PathBuf,
    },
    /// The master key cannot open `keys.db` (R3, C2b R3).
    WrongMaster,
    Io(String),
    Other(String),
}

impl std::fmt::Display for StartError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StartError::AlreadyRunning => {
                write!(f, "already-running: another phroned holds the lock")
            }
            StartError::UnsafePermissions { path } => write!(
                f,
                "unsafe-permissions: {} must be a directory of this user with mode 0700",
                path.display()
            ),
            StartError::SocketPathTooLong { path } => write!(
                f,
                "socket-path-too-long: {} ({} bytes)",
                path.display(),
                path.as_os_str().len()
            ),
            StartError::WrongMaster => {
                write!(f, "wrong-master: the master key cannot open keys.db")
            }
            StartError::Io(e) => write!(f, "io: {e}"),
            StartError::Other(e) => write!(f, "{e}"),
        }
    }
}

/// Starts the daemon.
pub struct Daemon;

/// The presence check of a real start (R9): LocalAuthentication. A
/// `testing` build has none unless a test passes a fake (R22: no test
/// touches LocalAuthentication; a release build has no `testing`, R20).
fn default_check() -> Arc<dyn owner::Check> {
    #[cfg(feature = "testing")]
    {
        Arc::new(owner::NoCheck("testing build: no presence check"))
    }
    #[cfg(not(feature = "testing"))]
    {
        Arc::new(owner::RealCheck)
    }
}

/// What every connection thread shares.
struct Shared {
    jobs: Sender<Job>,
    peers: Box<dyn PeerSource>,
    hasher: Mutex<ExeHasher>,
    expected_shim: Option<[u8; 32]>,
    own_uid: u32,
    next_conn: AtomicU64,
    open_conns: AtomicUsize,
    refused: Mutex<BTreeMap<String, u64>>,
    started_at: String,
    /// `$PHRONE_HOME`: the spool is `<home>/spool` (specs/D2).
    home: PathBuf,
    /// One spool scan at a time (start, timer, `replay_now`).
    replay_lock: Mutex<()>,
    /// The spool part of health: replayed since start, and the last scan's
    /// waiting count and folder problem (R12).
    spool: Mutex<SpoolHealth>,
    /// specs/D3 R15: the hook check, run once at start (051 §5: warn only).
    hooks: Vec<HookEntry>,
    /// specs/D3d review M1: why the managed settings file was not checked.
    hooks_managed: Option<String>,
    /// specs/R1a R11-R15: the owner route.
    owner: owner::Route,
    /// specs/D2a R12–R14: published by the anchor thread.
    anchor: Arc<Mutex<anchor::AnchorHealth>>,
    /// specs/D2d R9: acceptances from the owner route for the anchor thread.
    accepts: Arc<anchor::Accepts>,
}

/// How often the running daemon scans the spool (R9).
const REPLAY_EVERY: std::time::Duration = std::time::Duration::from_secs(5);

/// The bound socket and its accept thread.
struct Listening {
    path: PathBuf,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

/// How often `run_until` looks at the writer (specs/D1s R5: a waiting
/// signal is seen within one interval).
const RUN_POLL: std::time::Duration = std::time::Duration::from_millis(100);

/// Why `Running::run_until` returned (specs/D1s R4).
#[derive(Debug, PartialEq, Eq)]
pub enum Ended {
    /// A stop signal arrived; the daemon stopped cleanly.
    Signal(signals::StopSignal),
    /// The writer thread ended on its own (design §6: it panicked).
    WriterStopped,
}

/// Test seam (feature `testing`): see `Running::writer_stop`.
#[cfg(feature = "testing")]
pub struct WriterStop(Sender<Job>);

#[cfg(feature = "testing")]
impl WriterStop {
    /// Send the writer its `Stop` job, as `Running::stop_writer` does.
    pub fn stop(&self) {
        let _ = self.0.send(Job::Stop);
    }
}

/// A started daemon.
pub struct Running {
    shared: Arc<Shared>,
    writer: Option<JoinHandle<()>>,
    listening: Option<Listening>,
    /// specs/R1a R11: the owner socket, when the route is on.
    owner_listening: Option<Listening>,
    /// The `phroned-spool` timer thread and its stop channel (R9).
    replayer: Option<(Sender<()>, JoinHandle<()>)>,
    /// specs/D2a: the anchor thread (macOS with settings only).
    anchorer: Option<anchor::Anchorer>,
    /// Held until the writer has finished (R1).
    lock: Option<File>,
}

/// Longest socket path, in bytes without the NUL (`sun_path` is 104 bytes
/// on macOS, 108 on Linux).
#[cfg(target_os = "macos")]
const SUN_PATH_MAX: usize = 103;
#[cfg(not(target_os = "macos"))]
const SUN_PATH_MAX: usize = 107;

fn io_err(what: &str, path: &Path, e: std::io::Error) -> StartError {
    StartError::Io(format!("{what} {}: {e}", path.display()))
}

impl Daemon {
    /// Lock, open and check the stores, bind the socket, run the accept loop.
    pub fn start(cfg: Config) -> Result<Running, StartError> {
        Daemon::start_with_check(cfg, default_check())
    }

    /// specs/R1a R22: `start` with a fake presence check (no test touches
    /// LocalAuthentication).
    #[cfg(feature = "testing")]
    pub fn start_with_presence(
        cfg: Config,
        p: owner::testing::FakePresence,
    ) -> Result<Running, StartError> {
        Daemon::start_with_check(cfg, Arc::new(p))
    }

    /// specs/R1a R22: `start_unbound` with a fake presence check.
    #[cfg(feature = "testing")]
    pub fn start_unbound_with_presence(
        cfg: Config,
        p: owner::testing::FakePresence,
    ) -> Result<Running, StartError> {
        Daemon::start_unbound_with_check(cfg, Arc::new(p))
    }

    fn start_with_check(cfg: Config, check: Arc<dyn owner::Check>) -> Result<Running, StartError> {
        let sock = cfg.home.join("run").join("phrone.sock");
        let owner_sock = cfg.home.join("run").join("owner.sock");
        let mut running = Daemon::start_unbound_with_check(cfg, check)?;
        // R1: under the lock, a socket file left by a dead daemon is stale.
        match std::fs::symlink_metadata(&sock) {
            Ok(_) => std::fs::remove_file(&sock).map_err(|e| io_err("remove stale", &sock, e))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(io_err("stat", &sock, e)),
        }
        let listener = UnixListener::bind(&sock).map_err(|e| io_err("bind", &sock, e))?;
        std::fs::set_permissions(&sock, std::fs::Permissions::from_mode(0o600))
            .map_err(|e| io_err("chmod", &sock, e))?;
        let stop = Arc::new(AtomicBool::new(false));
        let shared = Arc::clone(&running.shared);
        let stop_flag = Arc::clone(&stop);
        let thread = std::thread::Builder::new()
            .name("phroned-accept".into())
            .spawn(move || {
                for conn in listener.incoming() {
                    if stop_flag.load(Ordering::SeqCst) {
                        break;
                    }
                    let Ok(s) = conn else { continue };
                    let sh = Arc::clone(&shared);
                    let _ = std::thread::Builder::new()
                        .name("phroned-conn".into())
                        .spawn(move || serve(&sh, s));
                }
            })
            .map_err(|e| StartError::Io(format!("accept thread: {e}")))?;
        running.listening = Some(Listening {
            path: sock,
            stop,
            thread: Some(thread),
        });
        // specs/R1a R11: the owner socket exists only while the route is on.
        match std::fs::symlink_metadata(&owner_sock) {
            Ok(_) => std::fs::remove_file(&owner_sock)
                .map_err(|e| io_err("remove stale", &owner_sock, e))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(io_err("stat", &owner_sock, e)),
        }
        if running.shared.owner.is_on() {
            let listener =
                UnixListener::bind(&owner_sock).map_err(|e| io_err("bind", &owner_sock, e))?;
            std::fs::set_permissions(&owner_sock, std::fs::Permissions::from_mode(0o600))
                .map_err(|e| io_err("chmod", &owner_sock, e))?;
            let stop = Arc::new(AtomicBool::new(false));
            let shared = Arc::clone(&running.shared);
            let stop_flag = Arc::clone(&stop);
            let thread = std::thread::Builder::new()
                .name("phroned-owner-accept".into())
                .spawn(move || {
                    for conn in listener.incoming() {
                        if stop_flag.load(Ordering::SeqCst) {
                            break;
                        }
                        let Ok(s) = conn else { continue };
                        let sh = Arc::clone(&shared);
                        let _ = std::thread::Builder::new()
                            .name("phroned-owner".into())
                            .spawn(move || serve_owner(&sh, s));
                    }
                })
                .map_err(|e| StartError::Io(format!("owner accept thread: {e}")))?;
            running.owner_listening = Some(Listening {
                path: owner_sock,
                stop,
                thread: Some(thread),
            });
        }
        Ok(running)
    }

    /// Everything `start` does, with every start-up refusal, except binding
    /// the socket and running the accept loop: connections come only through
    /// `Running::serve_stream`. For tests in a sandbox that refuses
    /// `UnixListener::bind` (design §10, Q11).
    pub fn start_unbound(cfg: Config) -> Result<Running, StartError> {
        Daemon::start_unbound_with_check(cfg, default_check())
    }

    fn start_unbound_with_check(
        cfg: Config,
        check: Arc<dyn owner::Check>,
    ) -> Result<Running, StartError> {
        let home = cfg.home.clone();
        let run = home.join("run");
        let sock = run.join("phrone.sock");
        // R2, checked before anything is created.
        if sock.as_os_str().len() > SUN_PATH_MAX {
            return Err(StartError::SocketPathTooLong { path: sock });
        }
        let own_uid = nix::unistd::geteuid().as_raw();
        std::fs::create_dir_all(&home).map_err(|e| io_err("create", &home, e))?;
        check_or_create_run(&run, own_uid)?;

        // R1: one daemon per home.
        let lock_path = run.join("phroned.lock");
        let lock = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .open(&lock_path)
            .map_err(|e| io_err("open", &lock_path, e))?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(std::fs::TryLockError::WouldBlock) => return Err(StartError::AlreadyRunning),
            Err(std::fs::TryLockError::Error(e)) => return Err(io_err("lock", &lock_path, e)),
        }

        // R3: the master must open keys.db before any store is touched.
        let master = SharedMaster(Arc::new(Mutex::new(cfg.master)));
        match KeyRing::open(&home.join("keys.db"), Box::new(master.clone())) {
            Ok(_) => {}
            Err(KeyError::WrongMaster) => return Err(StartError::WrongMaster),
            Err(e) => return Err(StartError::Other(format!("keys.db: {e:?}"))),
        }

        let writer = Writer::open(&home, master, cfg.cap);
        let hook_projects = writer.hook_check_projects();
        let (tx, rx) = mpsc::channel();
        let writer_thread = std::thread::Builder::new()
            .name("phroned-writer".into())
            .spawn(move || writer.run(rx))
            .map_err(|e| StartError::Io(format!("writer thread: {e}")))?;
        let shared = Arc::new(Shared {
            jobs: tx,
            peers: cfg.peers,
            hasher: Mutex::new(ExeHasher::new()),
            expected_shim: cfg.expected_shim,
            own_uid,
            next_conn: AtomicU64::new(0),
            open_conns: AtomicUsize::new(0),
            refused: Mutex::new(BTreeMap::new()),
            started_at: phrone_core::store::SystemClock.now(),
            hooks: phrone_core::hookcfg::check_all_with(
                &home,
                cfg.expected_shim,
                phrone_core::hookcfg::managed_path().as_deref(),
                &hook_projects,
            )
            .into_iter()
            .map(|(r, event, state, project)| HookEntry {
                host: r.host,
                settings: r.settings,
                event,
                state: state.as_str(),
                project,
            })
            .collect(),
            hooks_managed: phrone_core::hookcfg::managed_problem(
                phrone_core::hookcfg::managed_path().as_deref(),
            ),
            owner: owner::Route::new(check),
            home,
            replay_lock: Mutex::new(()),
            spool: Mutex::new(SpoolHealth::default()),
            anchor: Arc::new(Mutex::new(anchor::AnchorHealth::initial(
                cfg.anchor.is_some(),
            ))),
            accepts: Arc::new(anchor::Accepts::default()),
        });
        let mut running = Running {
            shared,
            writer: Some(writer_thread),
            listening: None,
            owner_listening: None,
            replayer: None,
            anchorer: None,
            lock: Some(lock),
        };
        // R9: once now, before any connection is served, then every 5 s.
        replay_spool(&running.shared, true);
        let (stop_tx, stop_rx) = mpsc::channel::<()>();
        let sh = Arc::clone(&running.shared);
        let replayer = std::thread::Builder::new()
            .name("phroned-spool".into())
            .spawn(move || {
                while let Err(RecvTimeoutError::Timeout) = stop_rx.recv_timeout(REPLAY_EVERY) {
                    replay_spool(&sh, false);
                }
            })
            .map_err(|e| StartError::Io(format!("spool thread: {e}")))?;
        running.replayer = Some((stop_tx, replayer));
        // specs/D2a R10, R18: anchoring runs on macOS with settings only.
        if let Some(a) = cfg.anchor
            && cfg!(target_os = "macos")
        {
            let t = anchor::Anchorer::start(
                a,
                running.shared.jobs.clone(),
                Arc::clone(&running.shared.anchor),
                Arc::clone(&running.shared.accepts),
            )
            .map_err(|e| StartError::Io(format!("anchor thread: {e}")))?;
            running.anchorer = Some(t);
        }
        Ok(running)
    }
}

/// `run/` must be a directory of this user with no group or other bits
/// (R2); created 0700 when absent. The daemon never fixes a wider mode.
fn check_or_create_run(run: &Path, own_uid: u32) -> Result<(), StartError> {
    match std::fs::symlink_metadata(run) {
        Ok(m) => {
            let unsafe_dir = !m.is_dir() || m.mode() & 0o077 != 0 || m.uid() != own_uid;
            if unsafe_dir {
                return Err(StartError::UnsafePermissions {
                    path: run.to_path_buf(),
                });
            }
            Ok(())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            std::fs::DirBuilder::new()
                .mode(0o700)
                .create(run)
                .map_err(|e| io_err("create", run, e))?;
            std::fs::set_permissions(run, std::fs::Permissions::from_mode(0o700))
                .map_err(|e| io_err("chmod", run, e))
        }
        Err(e) => Err(io_err("stat", run, e)),
    }
}

impl Running {
    /// Serve one connection until it closes (accept loop and tests).
    pub fn serve_stream(&self, s: UnixStream) {
        serve(&self.shared, s);
    }

    /// specs/R1a R12-R15: serve one owner-route connection until it
    /// closes. When the route is off it closes `s` without reading.
    pub fn serve_owner_stream(&self, s: UnixStream) {
        serve_owner(&self.shared, s);
    }

    /// specs/R1a R14 test seam: limits for sessions opened afterwards.
    #[cfg(feature = "testing")]
    pub fn set_owner_limits(&self, l: owner::Limits) {
        self.shared.owner.set_limits(l);
    }

    /// specs/R1a test seam (gap-test review finding 3): connections now
    /// counted open, on both sockets.
    #[cfg(feature = "testing")]
    pub fn open_connections(&self) -> usize {
        self.shared.open_conns.load(Ordering::SeqCst)
    }

    /// The health report (R19).
    pub fn health(&self) -> Health {
        health_of(&self.shared)
    }

    /// Test seam (feature `testing`; specs/E1b R8): R8's per-call limit and
    /// last start time for the runs that follow.
    #[cfg(feature = "testing")]
    pub fn set_model_limits(&self, call: std::time::Duration, last_start: std::time::Duration) {
        let _ = self.shared.jobs.send(Job::ModelLimits { call, last_start });
    }

    /// Test seam (feature `testing`; specs/E1b R5): send the writer its
    /// `Stop` job, as `stop` does, without consuming the `Running`.
    #[cfg(feature = "testing")]
    pub fn stop_writer(&self) {
        let _ = self.shared.jobs.send(Job::Stop);
    }

    /// specs/D2 design §1.3: one spool scan now (as the 5 s timer does).
    pub fn replay_now(&self) {
        replay_spool(&self.shared, false);
    }

    /// Test seam (feature `testing`; specs/D1s design §4): a handle that
    /// sends the writer its `Stop` job later, usable while `run_until` owns
    /// the `Running`.
    #[cfg(feature = "testing")]
    pub fn writer_stop(&self) -> WriterStop {
        WriterStop(self.shared.jobs.clone())
    }

    /// specs/D1s R4-R6: block until a signal arrives on `stop` or the
    /// writer has ended on its own, then stop cleanly (as `stop` does).
    /// A closed `stop` channel leaves only the writer watched.
    pub fn run_until(mut self, stop: &mpsc::Receiver<signals::StopSignal>) -> Ended {
        let mut listening = true;
        loop {
            if listening {
                match stop.recv_timeout(RUN_POLL) {
                    // Review finding 2: a writer that has already ended
                    // outranks the signal (exit 1, never a hidden panic).
                    Ok(_) if self.writer_ended() => {
                        self.shutdown();
                        return Ended::WriterStopped;
                    }
                    Ok(s) => {
                        self.shutdown();
                        return Ended::Signal(s);
                    }
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => listening = false,
                }
            } else {
                std::thread::sleep(RUN_POLL);
            }
            if self.writer_ended() {
                self.shutdown();
                return Ended::WriterStopped;
            }
        }
    }

    fn writer_ended(&self) -> bool {
        self.writer.as_ref().is_none_or(|w| w.is_finished())
    }

    /// Stop: no new connections, finish the writer, release the lock.
    pub fn stop(mut self) {
        self.shutdown();
    }

    /// Block until the writer thread ends (the binary: it ends only if it
    /// panics, design §6).
    pub fn wait(mut self) {
        if let Some(w) = self.writer.take() {
            let _ = w.join();
        }
        self.shutdown();
    }

    fn shutdown(&mut self) {
        for l in [self.owner_listening.take(), self.listening.take()]
            .into_iter()
            .flatten()
        {
            stop_listening(l);
        }
        // The timer stops before the writer, so no scan waits on a writer
        // that is gone.
        if let Some((stop, t)) = self.replayer.take() {
            let _ = stop.send(());
            let _ = t.join();
        }
        // The anchor thread too: it asks the writer for heads and checks.
        if let Some(mut a) = self.anchorer.take() {
            a.stop();
        }
        if let Some(w) = self.writer.take() {
            let _ = self.shared.jobs.send(Job::Stop);
            let _ = w.join();
        }
        // The lock goes last: no second daemon while this writer runs.
        self.lock.take();
    }
}

/// Stop one accept loop and remove its socket file.
fn stop_listening(mut l: Listening) {
    l.stop.store(true, Ordering::SeqCst);
    // Wake the blocking accept so it sees the flag. Review L6: if the
    // socket file is gone, nothing can reach the listener to wake it; the
    // accept thread is then left behind (detached), no new connection can
    // arrive, and stop still returns.
    let woke = UnixStream::connect(&l.path).is_ok();
    if let Some(t) = l.thread.take() {
        if woke {
            let _ = t.join();
        } else {
            eprintln!(
                "phroned: {} is gone; the accept thread is left behind",
                l.path.display()
            );
        }
    }
    if woke {
        let _ = std::fs::remove_file(&l.path);
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.shutdown();
    }
}

// ---------------------------------------------------------------- one connection

/// Counts an open connection for its lifetime.
struct ConnSlot<'a>(&'a AtomicUsize);

impl Drop for ConnSlot<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// One response.
struct Resp {
    status: u16,
    content_type: &'static str,
    body: Vec<u8>,
    close: bool,
}

fn json_resp(status: u16, v: &Value) -> Resp {
    Resp {
        status,
        content_type: "application/json",
        body: serde_json::to_vec(v).unwrap_or_default(),
        close: false,
    }
}

/// An `application/problem+json` response (RFC 9457) whose `type` is the
/// stable error name; counted in `health` by that name.
fn problem(
    sh: &Shared,
    status: u16,
    kind: &str,
    detail: &str,
    extra: Option<(&str, Value)>,
) -> Resp {
    if let Ok(mut m) = sh.refused.lock() {
        *m.entry(kind.to_string()).or_default() += 1;
    }
    // Review L8: a relative URI reference (RFC 9457 §3.1.1), stable per
    // error; `health` counts by the bare name.
    let mut v = json!({
        "type": format!("/problems/{kind}"),
        "title": kind,
        "status": status,
        "detail": detail,
    });
    if let (Some((k, x)), Some(o)) = (extra, v.as_object_mut()) {
        o.insert(k.to_string(), x);
    }
    Resp {
        status,
        content_type: "application/problem+json",
        body: serde_json::to_vec(&v).unwrap_or_default(),
        close: false,
    }
}

fn refusal(sh: &Shared, r: &Refusal) -> Resp {
    let mut p = problem(sh, r.status, r.kind, &r.detail, None);
    p.close = true;
    p
}

fn send(s: &UnixStream, r: &Resp) -> bool {
    let mut w = s;
    http::write_response(&mut w, r.status, r.content_type, &r.body, r.close).is_ok()
}

/// A close the daemon starts (after a refusal): end our sending side, then
/// read and drop what the client still sends until it closes, for at most
/// `LINGER` and `LINGER_BYTES`. The client reads the whole response and an
/// end of stream instead of a reset; a client still writing a refused body
/// is not cut off mid-write. (On macOS a socket whose both directions are
/// closed also refuses socket options, so a client could not even set a
/// read timeout to wait for the end.)
fn linger(s: &UnixStream) {
    use std::io::Read as _;
    use std::net::Shutdown;
    const LINGER: std::time::Duration = std::time::Duration::from_secs(2);
    const LINGER_BYTES: usize = 2 * http::MAX_BODY;
    let _ = s.shutdown(Shutdown::Write);
    let _ = s.set_read_timeout(Some(LINGER));
    let t0 = std::time::Instant::now();
    let mut buf = [0u8; 8192];
    let mut total = 0usize;
    let mut r = s;
    while t0.elapsed() < LINGER && total < LINGER_BYTES {
        match r.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => total += n,
        }
    }
}

/// specs/R1a R11 (review finding 2): the API socket's checks first: the
/// caller's uid must be this user's, and open connections are capped (one
/// count shared with the API socket). A refused connection is closed
/// without reading or answering.
fn serve_owner(sh: &Shared, s: UnixStream) {
    let peer = sh.peers.peer(&s);
    let open = sh.open_conns.fetch_add(1, Ordering::SeqCst) + 1;
    let _slot = ConnSlot(&sh.open_conns);
    let allowed = open <= MAX_CONNECTIONS && matches!(peer, Ok(p) if p.uid == sh.own_uid);
    if !allowed {
        let _ = s.shutdown(std::net::Shutdown::Both);
        return;
    }
    owner::serve(&sh.owner, &sh.jobs, &sh.anchor, &sh.accepts, s);
}

fn serve(sh: &Shared, s: UnixStream) {
    if converse(sh, &s) {
        linger(&s);
    }
}

/// Serve the requests of one connection. `true` when the daemon ends the
/// connection after a response it sent; `false` when the client ended it
/// (end of stream, idle, broken).
fn converse(sh: &Shared, s: &UnixStream) -> bool {
    let conn_id = sh.next_conn.fetch_add(1, Ordering::SeqCst) + 1;
    // R8: who is calling, before any byte of a request is read.
    let peer = sh.peers.peer(s);
    let _ = s.set_read_timeout(Some(IDLE));
    let _ = s.set_write_timeout(Some(IDLE));
    let open = sh.open_conns.fetch_add(1, Ordering::SeqCst) + 1;
    let _slot = ConnSlot(&sh.open_conns);
    let mut reader = Reader::new(s);
    if open > MAX_CONNECTIONS {
        let mut r = problem(sh, 503, "busy", "too many open connections", None);
        r.close = true;
        send(s, &r);
        return true;
    }
    let peer = match peer {
        Ok(p) => p,
        Err(_) => {
            // One 403, then close (R8). The request is read first so the
            // client sees the answer rather than a closed socket.
            let _ = reader.read_request();
            let mut r = problem(
                sh,
                403,
                "no-peer-credentials",
                "the peer credentials of this connection cannot be read",
                None,
            );
            r.close = true;
            send(s, &r);
            return true;
        }
    };
    if peer.uid != sh.own_uid {
        // R8: every request on this connection, reads included.
        loop {
            match reader.read_request() {
                Ok(req) => {
                    let mut r = problem(sh, 403, "wrong-user", "the caller is another user", None);
                    r.close = req.wants_close();
                    if !send(s, &r) {
                        return false;
                    }
                    if r.close {
                        return true;
                    }
                }
                Err(ReadError::Refused(x)) => {
                    send(s, &refusal(sh, &x));
                    return true;
                }
                Err(_) => return false,
            }
        }
    }
    let caller = identify(sh, peer, conn_id);
    let mut seq = SeqCheck::new();
    loop {
        let req = match reader.read_request() {
            Ok(req) => req,
            Err(ReadError::Refused(x)) => {
                send(s, &refusal(sh, &x));
                return true;
            }
            Err(_) => return false,
        };
        let mut r = handle(sh, &caller, &mut seq, &req);
        r.close |= req.wants_close();
        if !send(s, &r) {
            return false;
        }
        if r.close {
            return true;
        }
    }
}

/// R9: the caller's binary and whether it is the expected shim.
fn identify(sh: &Shared, p: Peer, conn_id: u64) -> Caller {
    // Review H1: opened without blocking, regular files only, hashed
    // outside the shared cache's lock.
    let (exe, exe_sha256) = match sh.peers.open_exe(p.pid) {
        Ok(o) => {
            let display = o.display.clone();
            (Some(display), peer::hash_shared(&sh.hasher, o).ok())
        }
        Err(_) => (sh.peers.exe(p.pid).ok(), None),
    };
    let verified = matches!((exe_sha256, sh.expected_shim), (Some(h), Some(want)) if h == want);
    Caller {
        uid: p.uid,
        pid: p.pid,
        exe,
        exe_sha256,
        verified,
        conn_id,
    }
}

fn handle(sh: &Shared, caller: &Caller, seq: &mut SeqCheck, req: &Request) -> Resp {
    let path = req.path();
    match api::classify(&req.method, path) {
        Group::OwnerOnly => problem(
            sh,
            403,
            "owner-only",
            "this operation is the owner's, from the Phrone app only",
            None,
        ),
        Group::NotInSubset => problem(sh, 404, "not-in-subset", "not served by this daemon", None),
        Group::Ships if req.method == "GET" && path == "/v0/health" => {
            json_resp(200, &health_json(&health_of(sh)))
        }
        Group::Ships if req.method == "POST" && path == "/v0/extract" => extract(sh, caller, req),
        Group::Ships if req.method == "GET" && path == "/v0/decisions" => {
            decisions(sh, caller, req)
        }
        Group::Ships if req.method == "GET" && path == "/v0/anchor" => {
            anchor_route(sh, caller, req)
        }
        Group::Ships => turn(sh, caller, seq, req),
    }
}

/// The health report: the writer's part, asked on its own thread so it is
/// consistent with the writes, plus the refusal counters.
fn health_of(sh: &Shared) -> Health {
    let (tx, rx) = mpsc::channel();
    let w = sh
        .jobs
        .send(Job::Health(tx))
        .ok()
        .and_then(|()| rx.recv().ok());
    let refused = sh.refused.lock().map(|m| m.clone()).unwrap_or_default();
    let mut h =
        Health {
            version: env!("CARGO_PKG_VERSION").to_string(),
            started_at: sh.started_at.clone(),
            stores: Vec::new(),
            turns: TurnCounts::default(),
            sessions_at_cap: Vec::new(),
            refused,
            lost_turns: 0,
            lost_by_reason: BTreeMap::new(),
            last_loss_at: None,
            spool: sh.spool.lock().map(|s| s.clone()).unwrap_or_default(),
            unregistered_project_turns: 0,
            registry_error: Some("the writer is not running".into()),
            hooks: sh.hooks.clone(),
            hooks_managed: sh.hooks_managed.clone(),
            capture: BTreeMap::new(),
            extract: ExtractHealth::default(),
            anchor: sh.anchor.lock().map(|a| a.clone()).unwrap_or_else(|_| {
                anchor::AnchorHealth::with_state("error anchor state unavailable")
            }),
            owner_route: sh.owner.health(),
            review_waiting: 0,
        };
    if let Some(w) = w {
        h.stores = w.stores;
        h.turns = w.turns;
        h.sessions_at_cap = w.sessions_at_cap;
        h.unregistered_project_turns = w.unregistered_project_turns;
        h.review_waiting = w.review_waiting;
        h.registry_error = w.registry_error;
        h.extract = w.extract;
        // specs/D3 R16, decision 049: computed from the hosts, never stored.
        h.capture = w
            .hosts
            .into_iter()
            .map(|host| {
                let mode = phrone_core::adapter::capture_mode_of(&host).as_str();
                (host, mode)
            })
            .collect();
    }
    // R12: every file in damaged/ and lost/, read only from a safe spool.
    let dir = sh.home.join("spool");
    if spool::spool_is_safe(&dir, sh.own_uid) == Ok(true) {
        let l = phrone_core::spool::losses(&dir);
        h.lost_turns = l.total;
        h.lost_by_reason = l.by_reason;
        h.last_loss_at = l.newest;
    }
    h
}

/// One spool scan, its stats folded into health (R9–R12).
fn replay_spool(sh: &Shared, at_start: bool) {
    let Ok(_one) = sh.replay_lock.lock() else {
        return;
    };
    let st = spool::replay(&sh.home, &sh.jobs, sh.own_uid, at_start);
    if let Some(e) = &st.unsafe_spool {
        eprintln!("phroned: {e}");
    }
    if let Ok(mut h) = sh.spool.lock() {
        h.replayed += st.replayed;
        h.waiting = st.waiting;
        h.unsafe_spool = st.unsafe_spool;
    }
}

/// Fields a turn body may carry (design §4); `occurred_at` is optional.
const TURN_FIELDS: [&str; 6] = ["turn_id", "host", "session_id", "project", "role", "text"];
/// Fields only the core sets (R7).
const CORE_OWNED: [&str; 5] = ["provenance", "standing", "actor", "observer", "caller"];

/// `POST /v0/turns` (design §3 steps 5–7).
fn turn(sh: &Shared, caller: &Caller, seq: &mut SeqCheck, req: &Request) -> Resp {
    let body: Map<String, Value> = match serde_json::from_slice::<Value>(&req.body) {
        Ok(Value::Object(m)) => m,
        Ok(_) => {
            return problem(
                sh,
                400,
                "bad-request",
                "the body must be a JSON object",
                None,
            );
        }
        Err(_) => return problem(sh, 400, "bad-request", "the body is not JSON", None),
    };
    if let Some(k) = CORE_OWNED.iter().find(|k| body.contains_key(**k)) {
        return problem(
            sh,
            422,
            "core-owned-field",
            &format!("{k} is set by the daemon, never by a client"),
            None,
        );
    }
    if let Some(k) = body
        .keys()
        .find(|k| !TURN_FIELDS.contains(&k.as_str()) && k.as_str() != "occurred_at")
    {
        return problem(
            sh,
            422,
            "unknown-field",
            &format!("unknown field {k:?}"),
            None,
        );
    }
    let mut f: BTreeMap<&str, String> = BTreeMap::new();
    for k in TURN_FIELDS {
        match body.get(k) {
            None => {
                return problem(sh, 422, "missing-field", &format!("{k} is required"), None);
            }
            Some(Value::String(s)) => {
                f.insert(k, s.clone());
            }
            Some(_) => {
                return problem(
                    sh,
                    422,
                    "invalid-field",
                    &format!("{k} must be a string"),
                    None,
                );
            }
        }
    }
    for k in ["turn_id", "host", "session_id"] {
        if f[k].is_empty() {
            return problem(sh, 422, "invalid-field", &format!("{k} is empty"), None);
        }
    }
    if f["host"].contains(':') {
        return problem(sh, 422, "invalid-field", "host may not contain ':'", None);
    }
    let Some(role) = Role::parse(&f["role"]) else {
        return problem(
            sh,
            422,
            "invalid-field",
            "role must be owner or agent",
            None,
        );
    };
    let occurred_at = match body.get("occurred_at") {
        None => None,
        Some(Value::String(s)) if is_rfc3339(s) => Some(s.clone()),
        Some(_) => {
            return problem(
                sh,
                422,
                "invalid-field",
                "occurred_at must be an RFC 3339 date-time",
                None,
            );
        }
    };
    // R11: checked after the body, before the write; a refusal leaves the
    // expected number where it was.
    if !seq.accepts(&req.values("phrone-seq")) {
        return problem(
            sh,
            409,
            "bad-sequence",
            &format!("Phrone-Seq must be {}", seq.expected()),
            Some(("expected", json!(seq.expected()))),
        );
    }
    let text = f.remove("text").unwrap_or_default();
    let new = NewTurn {
        turn_id: f["turn_id"].clone(),
        host: f["host"].clone(),
        session_id: f["session_id"].clone(),
        project: f["project"].clone(),
        role,
        text,
        // Set by the writer (R9, R13).
        standing: Standing::Unverified,
        caller: caller.record(seq.expected()),
    };
    let (tx, rx) = mpsc::channel();
    let job = TurnJob {
        turn: new,
        occurred_at,
        verified: caller.verified,
    };
    let reply = sh
        .jobs
        .send(Job::Turn(job, tx))
        .ok()
        .and_then(|()| rx.recv().ok());
    match reply {
        Some(TurnReply::Stored {
            event_id,
            standing,
            head,
        }) => {
            seq.advance();
            json_resp(
                201,
                &json!({"event_id": event_id, "standing": standing.as_str(), "head": head}),
            )
        }
        Some(TurnReply::Duplicate { event_id }) => problem(
            sh,
            409,
            "duplicate-turn",
            &format!("this turn_id is already stored as {event_id}"),
            Some(("event_id", json!(event_id))),
        ),
        Some(TurnReply::Closed(e)) => problem(
            sh,
            503,
            "store-closed",
            &format!("turns.db is closed: {}", short(&e)),
            None,
        ),
        Some(TurnReply::Failed(e)) => problem(
            sh,
            500,
            "store-error",
            &format!("the turn was not stored: {}", short(&e)),
            None,
        ),
        None => problem(sh, 503, "unavailable", "the writer is not running", None),
    }
}

/// `POST /v0/extract` (specs/E1a R11; decision 061 §1, design §4): only
/// the verified `phrone` binary may ask; the job runs on the writer.
fn extract(sh: &Shared, caller: &Caller, req: &Request) -> Resp {
    // `verified` means the exe hash equals a known expected shim.
    if !caller.verified {
        return problem(
            sh,
            403,
            "forbidden",
            "only the verified phrone binary may run extraction",
            None,
        );
    }
    let body: Map<String, Value> = match serde_json::from_slice::<Value>(&req.body) {
        Ok(Value::Object(m)) => m,
        Ok(_) => {
            return problem(
                sh,
                400,
                "bad-request",
                "the body must be a JSON object",
                None,
            );
        }
        Err(_) => return problem(sh, 400, "bad-request", "the body is not JSON", None),
    };
    let invalid = |d: &str| problem(sh, 400, "invalid-field", d, None);
    if let Some(k) = body
        .keys()
        .find(|k| !["host", "session_id", "mode", "model", "port"].contains(&k.as_str()))
    {
        return invalid(&format!("unknown field {k:?}"));
    }
    let local = match local_fields(&body) {
        Ok(l) => l,
        Err(d) => return invalid(d),
    };
    let mut filter = ExtractFilter::default();
    for (k, slot) in [
        ("host", &mut filter.host),
        ("session_id", &mut filter.session_id),
    ] {
        match body.get(k) {
            None => {}
            Some(Value::String(s)) => *slot = Some(s.clone()),
            Some(_) => return invalid(&format!("{k} must be a string")),
        }
    }
    if filter.session_id.is_some() && filter.host.is_none() {
        return invalid("session_id needs host");
    }
    let (tx, rx) = mpsc::channel();
    let job = match local {
        None => Job::Extract { filter, reply: tx },
        Some(local) => Job::ExtractLocal {
            filter,
            local,
            jobs: sh.jobs.clone(),
            reply: tx,
        },
    };
    let reply = sh.jobs.send(job).ok().and_then(|()| rx.recv().ok());
    match reply {
        Some(ExtractReply::Done(n)) => {
            let mut a = json!({
                "sessions": n.sessions,
                "proposals": n.proposals,
                "approved": n.approved,
                "assistant_only": n.assistant_only,
                "already": n.already,
                "waiting": n.waiting,
            });
            // specs/E1b R12: the model fields, in a local run only.
            if let (Some(m), Some(o)) = (n.model, a.as_object_mut()) {
                o.insert("model_candidates".into(), m.candidates.into());
                o.insert("model_dropped".into(), m.dropped.into());
                o.insert("left_to_rules".into(), m.left_to_rules.into());
                o.insert("model_failed".into(), m.failed.into());
                o.insert("not_reached".into(), m.not_reached.into());
            }
            json_resp(200, &a)
        }
        Some(ExtractReply::Busy) => problem(
            sh,
            409,
            "busy",
            "a local extraction is already running",
            None,
        ),
        Some(ExtractReply::Closed(e)) => problem(
            sh,
            503,
            "store-closed",
            &format!("turns.db is closed: {}", short(&e)),
            None,
        ),
        Some(ExtractReply::Failed(e)) => problem(
            sh,
            500,
            "store-error",
            &format!("turns.db was not read: {}", short(&e)),
            None,
        ),
        None => problem(sh, 503, "unavailable", "the writer is not running", None),
    }
}

/// specs/E1b R1: the default port of a local runtime (Ollama's).
const DEFAULT_PORT: u16 = 11434;

/// specs/E1b R1: `mode`, `model` and `port` of an extract body. `None` is
/// mode none; an error is the `invalid-field` detail.
fn local_fields(body: &Map<String, Value>) -> Result<Option<LocalSpec>, &'static str> {
    let local = match body.get("mode") {
        None => false,
        Some(Value::String(m)) if m == "none" => false,
        Some(Value::String(m)) if m == "local" => true,
        Some(_) => return Err("mode must be \"none\" or \"local\""),
    };
    if !local {
        if body.contains_key("model") || body.contains_key("port") {
            return Err("model and port are only for mode local");
        }
        return Ok(None);
    }
    let model = match body.get("model") {
        Some(Value::String(m))
            if (1..=200).contains(&m.chars().count())
                && m.chars()
                    .all(|c| c.is_ascii_alphanumeric() || "._:/-".contains(c)) =>
        {
            m.clone()
        }
        Some(_) => return Err("model must be 1 to 200 characters of [A-Za-z0-9._:/-]"),
        None => return Err("mode local needs a model"),
    };
    let port = match body.get("port") {
        None => DEFAULT_PORT,
        Some(v) => v
            .as_u64()
            .filter(|p| (1..=65535).contains(p))
            .and_then(|p| u16::try_from(p).ok())
            .ok_or("port must be an integer from 1 to 65535")?,
    };
    Ok(Some(LocalSpec { model, port }))
}

/// `GET /v0/decisions` (specs/V1 R1-R7; decision 067): read-only, only
/// for the verified `phrone` binary (R2, before the query is read); the
/// read runs on the writer (R7).
fn decisions(sh: &Shared, caller: &Caller, req: &Request) -> Resp {
    if !caller.verified {
        return problem(
            sh,
            403,
            "forbidden",
            "only the verified phrone binary may list decisions",
            None,
        );
    }
    let query = match decisions::parse_query(&req.target) {
        Ok(q) => q,
        Err(e) => return problem(sh, 400, "invalid-field", &short(&e), None),
    };
    let (tx, rx) = mpsc::channel();
    let reply = sh
        .jobs
        .send(Job::Decisions { query, reply: tx })
        .ok()
        .and_then(|()| rx.recv().ok());
    match reply {
        Some(DecisionsReply::Done(v)) => json_resp(200, &v),
        Some(DecisionsReply::Failed(e)) => problem(
            sh,
            500,
            "store-error",
            &format!("a store was not read: {}", short(&e)),
            None,
        ),
        None => problem(sh, 503, "unavailable", "the writer is not running", None),
    }
}

/// An error message cut to a length that cannot carry much.
fn short(e: &str) -> String {
    e.chars().take(200).collect()
}

/// `YYYY-MM-DDTHH:MM:SS[.fraction](Z|±HH:MM)` with fields in range.
pub(crate) fn is_rfc3339(s: &str) -> bool {
    let b = s.as_bytes();
    let num = |r: std::ops::Range<usize>, max: u32| {
        b.get(r.clone())
            .is_some_and(|d| d.iter().all(u8::is_ascii_digit))
            && s[r].parse::<u32>().is_ok_and(|n| n <= max)
    };
    let at = |i: usize, c: u8| b.get(i) == Some(&c);
    if b.len() < 20
        || !(num(0..4, 9999)
            && at(4, b'-')
            && num(5..7, 12)
            && at(7, b'-')
            && num(8..10, 31)
            && (at(10, b'T') || at(10, b't'))
            && num(11..13, 23)
            && at(13, b':')
            && num(14..16, 59)
            && at(16, b':')
            && num(17..19, 60))
        || s[5..7] == *"00"
        || s[8..10] == *"00"
    {
        return false;
    }
    let mut i = 19;
    if at(i, b'.') {
        let start = i + 1;
        i = start;
        while b.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
        }
        if i == start {
            return false;
        }
    }
    match b.get(i) {
        Some(b'Z' | b'z') => i + 1 == b.len(),
        Some(b'+' | b'-') => {
            i + 6 == b.len() && num(i + 1..i + 3, 23) && at(i + 3, b':') && num(i + 4..i + 6, 59)
        }
        _ => false,
    }
}

/// The health report as JSON (R19): no turn text, no secret.
fn health_json(h: &Health) -> Value {
    let check = |c: &Option<phrone_core::registry::StoreCheck>| -> Value {
        use phrone_core::registry::StoreCheck as C;
        match c {
            None => Value::Null,
            Some(C::Ok) => json!({"class": "ok"}),
            Some(C::Ahead { unrecorded }) => json!({"class": "ahead", "unrecorded": unrecorded}),
            Some(C::HistoryDiffers { at }) => json!({"class": "history-differs", "at": at}),
            Some(C::IdDiffers { recorded, found }) => {
                json!({"class": "id-differs", "recorded": recorded, "found": found})
            }
            Some(C::Missing) => json!({"class": "missing"}),
        }
    };
    json!({
        "version": h.version,
        "started_at": h.started_at,
        "stores": h.stores.iter().map(|s| json!({
            "path": s.path.to_string_lossy(),
            "store_id": s.store_id,
            "count": s.count,
            "open": s.open,
            "error": s.error.as_deref().map(short),
            "check": check(&s.check),
        })).collect::<Vec<_>>(),
        "turns": {
            "human_observed": h.turns.human_observed,
            "unverified": h.turns.unverified,
            "over_cap": h.turns.over_cap,
            "agent": h.turns.agent,
        },
        "sessions_at_cap": h.sessions_at_cap.iter()
            .map(|(host, s)| json!({"host": host, "session_id": s}))
            .collect::<Vec<_>>(),
        "refused": h.refused,
        "lost_turns": h.lost_turns,
        "lost_by_reason": h.lost_by_reason,
        "last_loss_at": h.last_loss_at,
        "spool": {
            "waiting": h.spool.waiting,
            "replayed": h.spool.replayed,
            "unsafe_spool": h.spool.unsafe_spool.as_deref().map(short),
        },
        "unregistered_project_turns": h.unregistered_project_turns,
        "registry_error": h.registry_error.as_deref().map(short),
        "hooks_managed": h.hooks_managed,
        "hooks": h.hooks.iter().map(|e| {
            let mut j = json!({
                "host": e.host,
                "settings": e.settings.to_string_lossy(),
                "event": e.event,
                "state": e.state,
            });
            // specs/D3d R5: only a project entry carries `project`.
            if let (Some(p), Some(o)) = (&e.project, j.as_object_mut()) {
                o.insert("project".into(), json!(p.to_string_lossy()));
            }
            j
        }).collect::<Vec<_>>(),
        "capture": h.capture,
        "extract": {
            "last_run_at": h.extract.last_run_at,
            "candidates": h.extract.candidates,
            "skipped_sessions": h.extract.skipped_sessions,
            "unreadable_turns": h.extract.unreadable_turns,
            "model_calls": h.extract.model_calls,
            "model_failed": h.extract.model_failed,
            "last_mode": h.extract.last_mode,
        },
        "owner_route": h.owner_route,
        "review_waiting": h.review_waiting,
        "anchor": anchor_json(&h.anchor),
    })
}

/// specs/D2a R12–R14: the anchor object of health and `GET /v0/anchor`.
fn anchor_json(a: &anchor::AnchorHealth) -> Value {
    json!({
        "state": short(&a.state),
        "last_ack_at": a.last_ack_at,
        "checked": a.checked,
        "good": a.good,
        "mismatches": a.mismatches,
        "missing": a.missing,
        "other_stores": a.other_stores,
        "bad_lines": a.bad_lines,
        "problems": a.problems.iter().map(|p| json!({
            "store": p.store,
            "seq": p.seq,
            "time": p.time,
            "kind": p.kind,
        })).collect::<Vec<_>>(),
        // specs/D2d R8, R11, design clarification 2.
        "replaced": a.replaced.iter().map(|r| json!({
            "role": r.role,
            "anchored_store": r.anchored_store,
            "open_store": r.open_store,
            "anchored_at": phrone_core::anchor::time_rfc3339(r.anchored_at),
        })).collect::<Vec<_>>(),
        "accepted_pending": a.accepted_pending.iter().map(|(role, store)| json!({
            "role": role,
            "store": store,
        })).collect::<Vec<_>>(),
        "not_open": a.not_open.iter().map(|(store, role, t)| json!({
            "store": store,
            "role": role,
            "last_at": phrone_core::anchor::time_rfc3339(*t),
        })).collect::<Vec<_>>(),
        "not_open_total": a.not_open_total,
    })
}

/// `GET /v0/anchor` (decision 074 §2): read-only, verified `phrone` only.
/// Without a query: the anchor state and every open store's head
/// fingerprint. With `?store=<id>&seq=<n>`: the fingerprint at that seq,
/// or `no-event`; an unknown store is 404.
fn anchor_route(sh: &Shared, caller: &Caller, req: &Request) -> Resp {
    if !caller.verified {
        return problem(
            sh,
            403,
            "forbidden",
            "only the verified phrone binary may read the anchor state",
            None,
        );
    }
    let query = req.target.split_once('?').map_or("", |(_, q)| q);
    let mut store: Option<&str> = None;
    let mut seq: Option<&str> = None;
    for pair in query.split('&').filter(|p| !p.is_empty()) {
        match pair.split_once('=') {
            Some(("store", v)) if store.is_none() => store = Some(v),
            Some(("seq", v)) if seq.is_none() => seq = Some(v),
            _ => {
                return problem(
                    sh,
                    400,
                    "invalid-field",
                    "query takes store and seq once each",
                    None,
                );
            }
        }
    }
    let ask = |job: Job| sh.jobs.send(job).is_ok();
    match (store, seq) {
        (None, None) => {
            let (tx, rx) = mpsc::channel();
            let heads = if ask(Job::AnchorHeads(tx)) {
                rx.recv().ok()
            } else {
                None
            };
            let Some(heads) = heads else {
                return problem(sh, 503, "unavailable", "the writer is not running", None);
            };
            let a = sh.anchor.lock().map(|a| a.clone()).unwrap_or_else(|_| {
                anchor::AnchorHealth::with_state("error anchor state unavailable")
            });
            json_resp(
                200,
                &json!({
                    "anchor": anchor_json(&a),
                    "stores": heads.iter().map(|h| json!({
                        "store": h.store,
                        "seq": h.seq,
                        "fingerprint": h.head.as_ref().map(phrone_core::anchor::fingerprint),
                    })).collect::<Vec<_>>(),
                }),
            )
        }
        (Some(store), Some(seq)) => {
            let Some(seq) = seq
                .parse::<u64>()
                .ok()
                .filter(|_| seq.bytes().all(|c| c.is_ascii_digit()))
            else {
                return problem(
                    sh,
                    400,
                    "invalid-field",
                    "seq must be a decimal number",
                    None,
                );
            };
            let (tx, rx) = mpsc::channel();
            let at = if ask(Job::AnchorAt {
                store: store.to_string(),
                seq,
                reply: tx,
            }) {
                rx.recv().ok()
            } else {
                None
            };
            match at {
                None => problem(sh, 503, "unavailable", "the writer is not running", None),
                Some(anchor::HeadAt::UnknownStore) => {
                    problem(sh, 404, "not-found", "no open store with that id", None)
                }
                Some(anchor::HeadAt::NoEvent) => json_resp(
                    200,
                    &json!({"store": store, "seq": seq, "fingerprint": null, "result": "no-event"}),
                ),
                Some(anchor::HeadAt::Hash(h)) => json_resp(
                    200,
                    &json!({
                        "store": store,
                        "seq": seq,
                        "fingerprint": phrone_core::anchor::fingerprint(&h),
                    }),
                ),
            }
        }
        _ => problem(
            sh,
            400,
            "invalid-field",
            "give both store and seq, or neither",
            None,
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::is_rfc3339;

    #[test]
    fn rfc3339_forms() {
        for ok in [
            "2026-11-23T10:15:30Z",
            "2026-11-23T10:15:30.123Z",
            "2026-11-23T10:15:30+01:00",
            "2026-11-23T10:15:30.5-08:30",
        ] {
            assert!(is_rfc3339(ok), "{ok}");
        }
        for bad in [
            "",
            "2026-11-23",
            "2026-11-23 10:15:30Z",
            "2026-13-23T10:15:30Z",
            "2026-00-23T10:15:30Z",
            "2026-11-23T24:15:30Z",
            "2026-11-23T10:15:30",
            "2026-11-23T10:15:30.Z",
            "2026-11-23T10:15:30+0100",
            "2026-11-23T10:15:30Zjunk",
            "2026-11-23T10:15:30\u{e9}Z",
        ] {
            assert!(!is_rfc3339(bad), "{bad}");
        }
    }
}

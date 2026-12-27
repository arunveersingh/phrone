//! Shared helpers for the D1 daemon tests (specs/D1 design §7).
//!
//! Every test that does not need a bound socket starts the daemon with
//! `Daemon::start_unbound` and drives `Running::serve_stream` over
//! `UnixStream::pair()` (design §10, Q11). The peer source is a fake, so a
//! test chooses each connection's uid, pid and executable.

#![allow(dead_code)]

use std::collections::{HashMap, VecDeque};
use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::Duration;

/// Held by every child-process spawn in these tests until the child has
/// exited, and by every daemon start on a home that had a daemon before
/// (`Fx::try_start`, `Fx::start`, and direct restarts). A spawn that forks
/// gives the child a copy of every open file, the daemon's lock included,
/// until the child execs; a daemon restarted in that window finds its home
/// still locked (`AlreadyRunning` right after a clean stop: once in CI-in-CI,
/// 2026-12-07; then 4 of 5 runs when only `Fx::start` held this guard, which
/// lined the forks up right after each start). A first start on a fresh
/// home needs no guard: no earlier lock file is open there. The lock tests
/// still see `AlreadyRunning`: their first daemon really holds the lock.
static SPAWN: Mutex<()> = Mutex::new(());

pub fn spawn_guard() -> MutexGuard<'static, ()> {
    SPAWN.lock().unwrap_or_else(|e| e.into_inner())
}

use phrone_core::keys::KeyRing;
use phrone_core::keys::testing::FixedMasterKey;
use phrone_core::store::Store;
use phrone_core::turnlog::{StoredTurn, TurnLog};
use phroned::{Config, Daemon, Peer, PeerSource, Running, StartError};
use proptest::test_runner::{Config as ProptestConfig, RngSeed};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

/// Master key bytes used by every test daemon.
pub const MASTER: u8 = 7;
/// The decided cap (decision 052 Q4).
pub const CAP: u64 = 200;
/// The pid the fake peer source gives a verified shim.
pub const SHIM_PID: u32 = 4242;
/// A pid running some other binary.
pub const OTHER_PID: u32 = 5555;
/// A pid whose executable cannot be read.
pub const GONE_PID: u32 = 6666;

pub fn master() -> Box<FixedMasterKey> {
    Box::new(FixedMasterKey([MASTER; 32]))
}

pub fn sha256(b: &[u8]) -> [u8; 32] {
    let mut out = [0u8; 32];
    out.copy_from_slice(&Sha256::digest(b));
    out
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// This process's uid, from a file it creates (std only).
pub fn own_uid() -> u32 {
    use std::os::unix::fs::MetadataExt;
    let f = tempfile::NamedTempFile::new().expect("temp file");
    f.as_file().metadata().expect("metadata").uid()
}

// ---------------------------------------------------------------- fake peers

struct PeersInner {
    /// Per connection, in order: `None` = credentials cannot be read.
    queue: Mutex<VecDeque<Option<Peer>>>,
    default: Peer,
    exes: Mutex<HashMap<u32, PathBuf>>,
    peer_calls: std::sync::atomic::AtomicU64,
}

/// A `PeerSource` whose answers the test chooses. Clones share state.
#[derive(Clone)]
pub struct FakePeers(Arc<PeersInner>);

impl FakePeers {
    pub fn new(default: Peer) -> FakePeers {
        FakePeers(Arc::new(PeersInner {
            queue: Mutex::new(VecDeque::new()),
            default,
            exes: Mutex::new(HashMap::new()),
            peer_calls: std::sync::atomic::AtomicU64::new(0),
        }))
    }
    pub fn set_exe(&self, pid: u32, exe: &Path) {
        self.0
            .exes
            .lock()
            .expect("lock")
            .insert(pid, exe.to_path_buf());
    }
    /// How many times `peer` was called.
    pub fn peer_calls(&self) -> u64 {
        self.0.peer_calls.load(std::sync::atomic::Ordering::SeqCst)
    }
    /// The next connection's peer (`None`: unreadable credentials).
    pub fn push(&self, p: Option<Peer>) {
        self.0.queue.lock().expect("lock").push_back(p);
    }
}

impl PeerSource for FakePeers {
    fn peer(&self, _s: &UnixStream) -> io::Result<Peer> {
        self.0
            .peer_calls
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        match self.0.queue.lock().expect("lock").pop_front() {
            Some(Some(p)) => Ok(p),
            Some(None) => Err(io::Error::other("fake: no peer credentials")),
            None => Ok(self.0.default),
        }
    }
    fn exe(&self, pid: u32) -> io::Result<PathBuf> {
        self.0
            .exes
            .lock()
            .expect("lock")
            .get(&pid)
            .cloned()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "fake: no such pid"))
    }
}

// ---------------------------------------------------------------- HTTP client

/// One parsed response.
#[derive(Clone, Debug)]
pub struct Resp {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    /// The raw bytes, head and body (for leak scans).
    pub raw: Vec<u8>,
}

impl Resp {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or_else(|e| {
            panic!(
                "body is not JSON ({e}): {}",
                String::from_utf8_lossy(&self.body)
            )
        })
    }
    /// The problem `type` (RFC 9457).
    pub fn problem_type(&self) -> String {
        self.json()["type"]
            .as_str()
            .unwrap_or_else(|| panic!("no problem type in {}", self.text()))
            .to_string()
    }
    pub fn text(&self) -> String {
        format!(
            "{} {}",
            self.status,
            String::from_utf8_lossy(&self.body).into_owned()
        )
    }
    /// Asserts an `application/problem+json` error of `status` and `kind`.
    // spec question: R4 says a "stable `type` per error"; RFC 9457 types are
    // URIs. Accepted here: the bare name (`owner-only`) or any URI whose
    // last path segment is the name.
    pub fn assert_problem(&self, status: u16, kind: &str) {
        assert_eq!(self.status, status, "status of {}", self.text());
        let ct = self.header("content-type").unwrap_or("");
        assert!(
            ct.starts_with("application/problem+json"),
            "content-type {ct:?} for {}",
            self.text()
        );
        let t = self.problem_type();
        assert!(
            t == kind || t.ends_with(&format!("/{kind}")),
            "problem type {t:?}, want {kind:?}"
        );
    }
}

/// Read one response from `s` (head, then `Content-Length` bytes).
pub fn read_response(s: &mut UnixStream) -> io::Result<Resp> {
    let mut raw = Vec::new();
    let mut buf = [0u8; 1];
    while !raw.ends_with(b"\r\n\r\n") {
        match s.read(&mut buf)? {
            0 => {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    format!(
                        "closed after {} bytes: {:?}",
                        raw.len(),
                        String::from_utf8_lossy(&raw)
                    ),
                ));
            }
            _ => raw.push(buf[0]),
        }
    }
    let head = String::from_utf8_lossy(&raw).into_owned();
    let mut lines = head.split("\r\n");
    let status_line = lines.next().unwrap_or("");
    let status: u16 = status_line
        .split(' ')
        .nth(1)
        .and_then(|c| c.parse().ok())
        .unwrap_or_else(|| panic!("bad status line {status_line:?}"));
    assert!(
        status_line.starts_with("HTTP/1.1 "),
        "status line {status_line:?}"
    );
    let headers: Vec<(String, String)> = lines
        .filter(|l| !l.is_empty())
        .filter_map(|l| {
            l.split_once(':')
                .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
        })
        .collect();
    let len: usize = headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("content-length"))
        .and_then(|(_, v)| v.parse().ok())
        .unwrap_or(0);
    let mut body = vec![0u8; len];
    s.read_exact(&mut body)?;
    raw.extend_from_slice(&body);
    Ok(Resp {
        status,
        headers,
        body,
        raw,
    })
}

/// A request with a JSON body (or none) and extra headers.
pub fn request(
    method: &str,
    path: &str,
    headers: &[(&str, String)],
    body: Option<&Value>,
) -> Vec<u8> {
    let body_bytes = body.map(|b| serde_json::to_vec(b).expect("json"));
    let mut out = format!("{method} {path} HTTP/1.1\r\nHost: phrone\r\n");
    for (k, v) in headers {
        out.push_str(&format!("{k}: {v}\r\n"));
    }
    if let Some(b) = &body_bytes {
        out.push_str("Content-Type: application/json\r\n");
        out.push_str(&format!("Content-Length: {}\r\n", b.len()));
    } else if method != "GET" {
        out.push_str("Content-Length: 0\r\n");
    }
    out.push_str("\r\n");
    let mut bytes = out.into_bytes();
    if let Some(b) = body_bytes {
        bytes.extend_from_slice(&b);
    }
    bytes
}

/// The body of a `POST /v0/turns` (design §4).
pub fn turn_body(turn_id: &str, host: &str, session: &str, role: &str, text: &str) -> Value {
    json!({
        "turn_id": turn_id,
        "host": host,
        "session_id": session,
        "project": "/work/p1",
        "role": role,
        "text": text,
    })
}

/// One client connection, served by the daemon on its own thread.
pub struct Conn {
    pub s: UnixStream,
    pub next_seq: u64,
    handle: Option<JoinHandle<()>>,
}

impl Conn {
    /// Send raw bytes, read one response.
    pub fn send(&mut self, bytes: &[u8]) -> Resp {
        self.s.write_all(bytes).expect("write request");
        read_response(&mut self.s).unwrap_or_else(|e| panic!("reading response: {e}"))
    }
    pub fn get(&mut self, path: &str) -> Resp {
        self.send(&request("GET", path, &[], None))
    }
    /// `POST /v0/turns` with an explicit `Phrone-Seq` (or none).
    pub fn turn_seq(&mut self, seq: Option<u64>, body: &Value) -> Resp {
        let h: Vec<(&str, String)> = seq
            .map(|n| vec![("Phrone-Seq", n.to_string())])
            .unwrap_or_default();
        self.send(&request("POST", "/v0/turns", &h, Some(body)))
    }
    /// `POST /v0/turns` with the next sequence number; it moves on only on 201.
    pub fn turn(&mut self, body: &Value) -> Resp {
        let r = self.turn_seq(Some(self.next_seq), body);
        if r.status == 201 {
            self.next_seq += 1;
        }
        r
    }
    /// A turn that must be stored; returns the 201 body.
    pub fn stored(&mut self, body: &Value) -> Value {
        let r = self.turn(body);
        assert_eq!(r.status, 201, "turn refused: {}", r.text());
        r.json()
    }
    /// Close the client end and wait for the server thread.
    pub fn close(mut self) {
        self.hang_up();
        if let Some(h) = self.handle.take() {
            h.join().expect("server thread panicked");
        }
    }
    /// Shut down and drop the client fd, so a daemon lingering after a
    /// response it ended sees end of stream at once instead of waiting out
    /// its 2 s linger (shutdown alone does not end the linger's read here).
    fn hang_up(&mut self) {
        let _ = self.s.shutdown(std::net::Shutdown::Both);
        if let Ok((dummy, _)) = UnixStream::pair() {
            drop(std::mem::replace(&mut self.s, dummy));
        }
    }
    /// Read until EOF (or timeout): whether the server closed.
    pub fn closed_within(&mut self, d: Duration) -> bool {
        self.s.set_read_timeout(Some(d)).expect("timeout");
        let mut sink = Vec::new();
        self.s.read_to_end(&mut sink).is_ok()
    }
}

impl Drop for Conn {
    fn drop(&mut self) {
        self.hang_up();
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

// ---------------------------------------------------------------- fixture

/// A `$PHRONE_HOME` in a temp dir, a fake shim, fake peers, a daemon.
pub struct Fx {
    pub dir: tempfile::TempDir,
    pub home: PathBuf,
    /// The genuine shim and its hash (`expected_shim`).
    pub shim: PathBuf,
    pub shim_hash: [u8; 32],
    /// Another binary.
    pub other: PathBuf,
    pub peers: FakePeers,
    pub cap: u64,
    pub running: Option<Arc<Running>>,
}

impl Fx {
    /// Home and binaries, no daemon yet.
    pub fn bare() -> Fx {
        let dir = tempfile::Builder::new()
            .prefix("phd1-")
            .tempdir()
            .expect("temp dir");
        let home = dir.path().join("home");
        std::fs::create_dir_all(&home).expect("home");
        let bin = dir.path().join("bin");
        std::fs::create_dir_all(&bin).expect("bin");
        let shim = bin.join("phrone");
        std::fs::write(&shim, b"#!genuine phrone shim v0\n").expect("shim");
        let other = bin.join("agent-tool");
        std::fs::write(&other, b"#!some other program\n").expect("other");
        let shim_hash = sha256(&std::fs::read(&shim).expect("read shim"));
        let peers = FakePeers::new(Peer {
            uid: own_uid(),
            pid: SHIM_PID,
        });
        peers.set_exe(SHIM_PID, &shim);
        peers.set_exe(OTHER_PID, &other);
        Fx {
            dir,
            home,
            shim,
            shim_hash,
            other,
            peers,
            cap: CAP,
            running: None,
        }
    }

    pub fn config(&self) -> Config {
        Config {
            home: self.home.clone(),
            master: master(),
            peers: Box::new(self.peers.clone()),
            expected_shim: Some(self.shim_hash),
            cap: self.cap,
            anchor: None,
        }
    }

    pub fn try_start(&self) -> Result<Running, StartError> {
        let _spawn = spawn_guard();
        Daemon::start_unbound(self.config())
    }

    /// Start (unbound); panics on a refusal.
    pub fn start(&mut self) -> &mut Fx {
        let r = self
            .try_start()
            .unwrap_or_else(|e| panic!("start_unbound: {e:?}"));
        self.running = Some(Arc::new(r));
        self
    }

    pub fn new() -> Fx {
        let mut fx = Fx::bare();
        fx.start();
        fx
    }

    pub fn with_cap(cap: u64) -> Fx {
        let mut fx = Fx::bare();
        fx.cap = cap;
        fx.start();
        fx
    }

    pub fn running(&self) -> &Running {
        self.running.as_deref().expect("daemon is running")
    }

    /// A connection from the default peer (the verified shim).
    pub fn conn(&self) -> Conn {
        let (client, server) = UnixStream::pair().expect("socket pair");
        client
            .set_read_timeout(Some(Duration::from_secs(20)))
            .expect("timeout");
        let r = Arc::clone(self.running.as_ref().expect("daemon is running"));
        let handle = std::thread::spawn(move || r.serve_stream(server));
        Conn {
            s: client,
            next_seq: 1,
            handle: Some(handle),
        }
    }

    /// A connection whose peer is `p` (`None`: unreadable credentials).
    pub fn conn_as(&self, p: Option<Peer>) -> Conn {
        self.peers.push(p);
        self.conn()
    }

    /// A connection from a binary that is not the shim.
    pub fn conn_other(&self) -> Conn {
        self.conn_as(Some(Peer {
            uid: own_uid(),
            pid: OTHER_PID,
        }))
    }

    /// A connection whose executable cannot be read.
    pub fn conn_gone(&self) -> Conn {
        self.conn_as(Some(Peer {
            uid: own_uid(),
            pid: GONE_PID,
        }))
    }

    pub fn health(&self) -> phroned::Health {
        self.running().health()
    }

    /// Stop the daemon (every `Conn` must be closed or dropped first).
    pub fn stop(&mut self) {
        if let Some(r) = self.running.take() {
            let r = Arc::try_unwrap(r)
                .unwrap_or_else(|_| panic!("a connection thread still holds the daemon"));
            r.stop();
        }
    }

    pub fn restart(&mut self) {
        self.stop();
        self.start();
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.home.join(name)
    }

    /// Every stored turn, read from `turns.db` with the master key (daemon
    /// stopped first).
    pub fn stored_turns(&mut self) -> Vec<StoredTurn> {
        self.stop();
        open_turnlog(&self.home)
            .turns()
            .unwrap_or_else(|e| panic!("turns: {e:?}"))
    }

    /// Statements of `turns.db` (daemon stopped first).
    pub fn turn_statements(&mut self) -> Vec<Value> {
        self.stop();
        statements(&self.path("turns.db"))
    }
}

impl Drop for Fx {
    fn drop(&mut self) {
        if let Some(r) = self.running.take()
            && let Ok(r) = Arc::try_unwrap(r)
        {
            r.stop();
        }
    }
}

/// `turns.db` as a `TurnLog`, keys from `keys.db` with the test master.
pub fn open_turnlog(home: &Path) -> TurnLog {
    let keys = KeyRing::open(&home.join("keys.db"), master()).expect("KeyRing::open");
    let store = Store::open_with_keys(
        &home.join("turns.db"),
        Box::new(phrone_core::store::SystemClock),
        Box::new(phrone_core::store::UuidV7Ids),
        keys,
    )
    .expect("open turns.db");
    TurnLog::open(store).unwrap_or_else(|e| panic!("TurnLog::open: {e:?}"))
}

/// `(seq, bytes)` rows of a store.
pub type Rows = Vec<(i64, Vec<u8>)>;

/// `(seq, bytes)` rows of a store file, read raw; empty when the file or
/// table does not exist.
pub fn rows(path: &Path) -> Rows {
    if !path.exists() {
        return Vec::new();
    }
    let c = rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .expect("open read-only");
    let Ok(mut st) = c.prepare("SELECT seq, bytes FROM events ORDER BY seq") else {
        return Vec::new();
    };
    st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .expect("query")
        .map(|r| r.expect("row"))
        .collect()
}

pub fn statements(path: &Path) -> Vec<Value> {
    rows(path)
        .into_iter()
        .map(|(_, b)| serde_json::from_slice(&b).expect("json"))
        .collect()
}

/// A project db at `<dir>/<name>/.phrone/phrone.db`, created as a `Ledger`
/// with `n` proposed decisions, keys in `home/keys.db`, and registered in
/// `home/projects.toml` (the library call of Q8).
pub fn project_db(fx: &Fx, name: &str, n: usize) -> PathBuf {
    use phrone_core::ledger::{Ledger, Write as LWrite};
    use phrone_core::registry::Registry;
    let db = fx.dir.path().join(name).join(".phrone").join("phrone.db");
    std::fs::create_dir_all(db.parent().expect("parent")).expect("mkdir");
    {
        let keys = KeyRing::open(&fx.home.join("keys.db"), master()).expect("keys");
        let store = Store::open_with_keys(
            &db,
            Box::new(phrone_core::store::SystemClock),
            Box::new(phrone_core::store::UuidV7Ids),
            keys,
        )
        .expect("project store");
        let mut l = Ledger::open(store).expect("ledger");
        for i in 0..n {
            l.write(
                LWrite::DecisionProposed {
                    content: json!({"text": format!("{name} decision {i}")}),
                    origin: "test".into(),
                },
                json!({"type": "cli", "id": "phroned-tests@0.0.0"}),
                "engine",
            )
            .expect("write");
        }
    }
    let toml = fx.home.join("projects.toml");
    if !toml.exists() {
        std::fs::write(&toml, "").expect("projects.toml");
    }
    let mut r = Registry::load(&toml).expect("load registry");
    r.add(&db, &Store::open(&db).expect("open")).expect("add");
    r.save().expect("save");
    db
}

/// Append one proposed decision to a project db, as a `Ledger` with the
/// test master, with phroned's actor (outside the daemon).
pub fn ledger_propose(fx: &Fx, db: &Path, text: &str) {
    use phrone_core::ledger::{Ledger, Write as LWrite};
    let keys = KeyRing::open(&fx.home.join("keys.db"), master()).expect("keys");
    let store = Store::open_with_keys(
        db,
        Box::new(phrone_core::store::SystemClock),
        Box::new(phrone_core::store::UuidV7Ids),
        keys,
    )
    .expect("project store");
    let mut l = Ledger::open(store).expect("ledger");
    l.write(
        LWrite::DecisionProposed {
            content: json!({"text": text}),
            origin: "test".into(),
        },
        json!({"type": "service", "id": "phroned@0.0.0"}),
        "engine",
    )
    .expect("write");
}

/// Proptest config (harness convention: fixed seed by default,
/// `PHRONE_PROPTEST_RANDOM=1` for a random one, `PHRONE_PROPTEST_SEED`).
pub fn proptest_config(default_cases: u32) -> ProptestConfig {
    const FIXED_SEED: u64 = 0x5048_524F_4E45;
    let seed = if let Some(s) = std::env::var("PHRONE_PROPTEST_SEED")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
    {
        s
    } else if std::env::var("PHRONE_PROPTEST_RANDOM").as_deref() == Ok("1") {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(FIXED_SEED)
    } else {
        FIXED_SEED
    };
    eprintln!("proptest seed: PHRONE_PROPTEST_SEED={seed}");
    let cases = std::env::var("PROPTEST_CASES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default_cases);
    ProptestConfig {
        cases,
        rng_seed: RngSeed::Fixed(seed),
        failure_persistence: None,
        ..ProptestConfig::default()
    }
}

/// Sum of every refusal counter in health.
pub fn refused_total(h: &phroned::Health) -> u64 {
    h.refused.values().sum()
}

/// Count of a refusal type in health.
pub fn refused(h: &phroned::Health, kind: &str) -> u64 {
    h.refused.get(kind).copied().unwrap_or(0)
}

/// The health entry of the store at `path`.
pub fn store_health<'a>(h: &'a phroned::Health, path: &Path) -> &'a phroned::StoreHealth {
    let want = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    h.stores
        .iter()
        .find(|s| std::fs::canonicalize(&s.path).unwrap_or_else(|_| s.path.clone()) == want)
        .unwrap_or_else(|| panic!("no store {} in health: {:?}", path.display(), h.stores))
}

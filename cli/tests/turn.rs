//! specs/D2 design §1.2, §4 (`cli/tests/turn.rs`): the shim library.
//! R1 (arguments, verbatim text), R3 (new id and time; a spooled copy keeps
//! them), R4 (local checks), R5 (delivery and its answers), R6 (spool),
//! R7 (a loss is never silent: reason, loss mark). Decisions 033, 034 §3,
//! 040, 053; api-v0 §4.10.
//!
//! Written by the test author from the spec only. Daemons here are the real
//! `phroned` started with `Daemon::start_unbound` and served over
//! `UnixStream::pair()` (no bound socket), or small fake servers.

use std::collections::BTreeSet;
use std::io::{self, Read, Write};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use phrone_cli::{
    DEADLINE, Delivery, Outcome, TurnArgs, capture, deliver, parse_args, report_line,
};
use phrone_core::spool;
use phrone_core::turnlog::{Role, StoredTurn};
use serde_json::{Value, json};

// ---------------------------------------------------------------- helpers

fn own_uid() -> u32 {
    let f = tempfile::NamedTempFile::new().expect("temp file");
    f.as_file().metadata().expect("metadata").uid()
}

/// A temp `$PHRONE_HOME` (short prefix: the socket path must fit).
fn home() -> tempfile::TempDir {
    tempfile::Builder::new()
        .prefix("phc-")
        .tempdir()
        .expect("temp dir")
}

fn args(home: &Path, role: Role) -> TurnArgs {
    TurnArgs {
        role,
        host: "cc".into(),
        session_id: "s1".into(),
        project: "/work/p1".into(),
        home: home.to_path_buf(),
    }
}

const TEXT: &str = "  keep the spaces \n\t\"quotes\" — ünïcödé ✓\r\n\n";

fn names(dir: &Path) -> BTreeSet<String> {
    match std::fs::read_dir(dir) {
        Ok(rd) => rd
            .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
            .collect(),
        Err(_) => BTreeSet::new(),
    }
}

/// Final entries in `<home>/spool` (no sub-folders, no `.tmp-`).
fn entries(home: &Path) -> Vec<PathBuf> {
    let s = home.join("spool");
    names(&s)
        .into_iter()
        .filter(|n| n.ends_with(".json") && !n.starts_with('.'))
        .map(|n| s.join(n))
        .collect()
}

fn marks(home: &Path) -> Vec<Value> {
    let l = home.join("spool").join("lost");
    names(&l)
        .into_iter()
        .map(|n| {
            let b = std::fs::read(l.join(&n)).expect("read mark");
            serde_json::from_slice(&b).unwrap_or_else(|e| panic!("mark {n} is not JSON: {e}"))
        })
        .collect()
}

fn mode(p: &Path) -> u32 {
    std::fs::symlink_metadata(p).expect("stat").mode() & 0o777
}

fn is_hex32(s: &str) -> bool {
    s.len() == 32
        && s.bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

fn is_rfc3339_millis_utc(s: &str) -> bool {
    let b = s.as_bytes();
    let d = |r: std::ops::Range<usize>| b[r].iter().all(u8::is_ascii_digit);
    b.len() == 24
        && d(0..4)
        && b[4] == b'-'
        && d(5..7)
        && b[7] == b'-'
        && d(8..10)
        && b[10] == b'T'
        && d(11..13)
        && b[13] == b':'
        && d(14..16)
        && b[16] == b':'
        && d(17..19)
        && b[19] == b'.'
        && d(20..23)
        && b[23] == b'Z'
}

fn assert_lost(o: &Outcome, want: &str) {
    match o {
        Outcome::Lost { reason } => assert!(
            reason == want || reason.starts_with(&format!("{want}:")),
            "reason {reason:?}, want {want:?}"
        ),
        other => panic!("want Lost({want}), got {other:?}"),
    }
    let line = report_line(o).expect("a lost turn is never silent (R2, R7)");
    assert!(line.starts_with("phrone:"), "{line:?}");
    assert!(!line.contains('\n'), "one line only: {line:?}");
    assert!(line.contains(want), "{line:?} does not name {want:?}");
}

fn assert_spooled(o: &Outcome, home: &Path) -> Value {
    let Outcome::Spooled(p) = o else {
        panic!("want Spooled, got {o:?}")
    };
    assert_eq!(report_line(o), None, "a spooled turn prints nothing (R2)");
    assert_eq!(entries(home), vec![p.clone()], "exactly one entry");
    assert_eq!(mode(p), 0o600);
    assert_eq!(mode(&home.join("spool")), 0o700);
    assert!(
        !names(&home.join("spool"))
            .iter()
            .any(|n| n.starts_with(".tmp-")),
        "a temp file was left"
    );
    let bytes = std::fs::read(p).expect("read entry");
    serde_json::from_slice(&bytes).expect("entry is JSON")
}

// ---------------------------------------------------------------- fake servers

/// What a fake daemon does after reading the request.
#[derive(Clone)]
enum Answer {
    /// Write these bytes, then close.
    Bytes(Vec<u8>),
    /// Say nothing, keep the connection open this long, then close.
    Silence(Duration),
    /// Close at once.
    Close,
}

fn http(status: u16, reason: &str, body: &Value) -> Vec<u8> {
    let b = serde_json::to_vec(body).expect("json");
    let ct = if status >= 400 {
        "application/problem+json"
    } else {
        "application/json"
    };
    let mut out = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {ct}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        b.len()
    )
    .into_bytes();
    out.extend_from_slice(&b);
    out
}

fn problem(status: u16, reason: &str, kind: &str) -> Vec<u8> {
    http(
        status,
        reason,
        &json!({"type": kind, "title": kind, "status": status}),
    )
}

/// One request as the fake saw it.
#[derive(Clone, Debug)]
struct Seen {
    head: String,
    body: Vec<u8>,
}

impl Seen {
    fn header(&self, name: &str) -> Vec<String> {
        self.head
            .split("\r\n")
            .skip(1)
            .filter_map(|l| l.split_once(':'))
            .filter(|(k, _)| k.trim().eq_ignore_ascii_case(name))
            .map(|(_, v)| v.trim().to_string())
            .collect()
    }
    fn json(&self) -> Value {
        serde_json::from_slice(&self.body).expect("request body is JSON")
    }
}

/// Read one request: head to the blank line, then `Content-Length` bytes.
fn read_request(s: &mut UnixStream) -> io::Result<Seen> {
    let mut raw = Vec::new();
    let mut b = [0u8; 1];
    while !raw.ends_with(b"\r\n\r\n") {
        if s.read(&mut b)? == 0 {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "closed"));
        }
        raw.push(b[0]);
    }
    let head = String::from_utf8_lossy(&raw).into_owned();
    let len: usize = head
        .split("\r\n")
        .filter_map(|l| l.split_once(':'))
        .find(|(k, _)| k.trim().eq_ignore_ascii_case("content-length"))
        .and_then(|(_, v)| v.trim().parse().ok())
        .unwrap_or(0);
    let mut body = vec![0u8; len];
    s.read_exact(&mut body)?;
    Ok(Seen { head, body })
}

/// A fake daemon on socket pairs: each connection reads one request and
/// answers as told. Records every request and counts connections.
struct Fake {
    answer: Answer,
    seen: Arc<Mutex<Vec<Seen>>>,
    connects: Arc<Mutex<u32>>,
    threads: Arc<Mutex<Vec<JoinHandle<()>>>>,
}

impl Fake {
    fn new(answer: Answer) -> Fake {
        Fake {
            answer,
            seen: Arc::new(Mutex::new(Vec::new())),
            connects: Arc::new(Mutex::new(0)),
            threads: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn connect(&self) -> io::Result<UnixStream> {
        *self.connects.lock().expect("lock") += 1;
        let (client, mut server) = UnixStream::pair()?;
        let answer = self.answer.clone();
        let seen = Arc::clone(&self.seen);
        let h = std::thread::spawn(move || {
            server
                .set_read_timeout(Some(Duration::from_secs(5)))
                .expect("timeout");
            if let Ok(req) = read_request(&mut server) {
                seen.lock().expect("lock").push(req);
            }
            match answer {
                Answer::Bytes(b) => {
                    let _ = server.write_all(&b);
                }
                Answer::Silence(d) => std::thread::sleep(d),
                Answer::Close => {}
            }
            let _ = server.shutdown(std::net::Shutdown::Both);
        });
        self.threads.lock().expect("lock").push(h);
        Ok(client)
    }

    fn capture(&self, a: &TurnArgs, text: &[u8]) -> Outcome {
        let mut c = || self.connect();
        capture(a, text, Some(&mut c))
    }

    fn seen(&self) -> Vec<Seen> {
        self.seen.lock().expect("lock").clone()
    }

    fn connects(&self) -> u32 {
        *self.connects.lock().expect("lock")
    }

    fn join(&self) {
        let hs: Vec<_> = self.threads.lock().expect("lock").drain(..).collect();
        for h in hs {
            h.join().expect("fake server thread");
        }
    }
}

// ---------------------------------------------------------------- real daemon

/// A peer source for socket pairs: this user, a fixed pid, no executable.
struct ThisUser(u32);

impl phroned::PeerSource for ThisUser {
    fn peer(&self, _s: &UnixStream) -> io::Result<phroned::Peer> {
        Ok(phroned::Peer {
            uid: self.0,
            pid: 4242,
        })
    }
    fn exe(&self, _pid: u32) -> io::Result<PathBuf> {
        Err(io::Error::new(io::ErrorKind::NotFound, "test: no exe"))
    }
}

const MASTER: [u8; 32] = [7; 32];

fn start_daemon(home: &Path) -> Arc<phroned::Running> {
    let cfg = phroned::Config {
        home: home.to_path_buf(),
        master: Box::new(phrone_core::keys::testing::FixedMasterKey(MASTER)),
        peers: Box::new(ThisUser(own_uid())),
        expected_shim: None,
        cap: 200,
        anchor: None,
    };
    Arc::new(phroned::Daemon::start_unbound(cfg).unwrap_or_else(|e| panic!("start_unbound: {e}")))
}

fn stored_turns(home: &Path) -> Vec<StoredTurn> {
    let keys = phrone_core::keys::KeyRing::open(
        &home.join("keys.db"),
        Box::new(phrone_core::keys::testing::FixedMasterKey(MASTER)),
    )
    .expect("keys.db");
    let store = phrone_core::store::Store::open_with_keys(
        &home.join("turns.db"),
        Box::new(phrone_core::store::SystemClock),
        Box::new(phrone_core::store::UuidV7Ids),
        keys,
    )
    .expect("turns.db");
    phrone_core::turnlog::TurnLog::open(store)
        .expect("turn log")
        .turns()
        .expect("turns")
}

// ---------------------------------------------------------------- R1: parse_args

fn sv(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

#[test]
fn parse_args_in_and_out_set_the_role() {
    let a = parse_args(
        &sv(&[
            "turn",
            "--in",
            "--host",
            "cc",
            "--session",
            "s1",
            "--project",
            "/p",
        ]),
        Some("/ph"),
        Some("/u"),
    )
    .expect("parse --in");
    assert_eq!(a.role, Role::Owner);
    assert_eq!(a.host, "cc");
    assert_eq!(a.session_id, "s1");
    assert_eq!(a.project, "/p");
    let a = parse_args(
        &sv(&[
            "turn",
            "--out",
            "--host",
            "kiro",
            "--session",
            "x",
            "--project",
            "/q",
        ]),
        Some("/ph"),
        Some("/u"),
    )
    .expect("parse --out");
    assert_eq!(a.role, Role::Agent);
    assert_eq!(a.host, "kiro");
}

#[test]
fn parse_args_flags_in_any_order_values_verbatim() {
    let a = parse_args(
        &sv(&[
            "turn",
            "--project",
            "/my work/p 1",
            "--session",
            "sess with space",
            "--out",
            "--host",
            "ag",
        ]),
        Some("/ph"),
        None,
    )
    .expect("parse");
    assert_eq!(a.role, Role::Agent);
    assert_eq!(a.host, "ag");
    assert_eq!(a.session_id, "sess with space");
    assert_eq!(a.project, "/my work/p 1");
}

#[test]
fn parse_args_home_resolution() {
    let base = [
        "turn",
        "--in",
        "--host",
        "cc",
        "--session",
        "s1",
        "--project",
        "/p",
    ];
    let a = parse_args(&sv(&base), Some("/ph"), Some("/u")).expect("env");
    assert_eq!(a.home, PathBuf::from("/ph"), "PHRONE_HOME before HOME");
    let a = parse_args(&sv(&base), None, Some("/u")).expect("HOME");
    assert_eq!(a.home, PathBuf::from("/u/.phrone"));
    let mut with = base.to_vec();
    with.extend(["--home", "/flag"]);
    let a = parse_args(&sv(&with), Some("/ph"), Some("/u")).expect("flag");
    assert_eq!(a.home, PathBuf::from("/flag"), "--home first");
    assert!(
        parse_args(&sv(&base), None, None).is_err(),
        "no home can be found"
    );
}

#[test]
fn parse_args_refuses_wrong_command_lines() {
    let bad: Vec<Vec<&str>> = vec![
        vec![],
        vec![
            "turns",
            "--in",
            "--host",
            "cc",
            "--session",
            "s1",
            "--project",
            "/p",
        ],
        vec!["--in", "--host", "cc", "--session", "s1", "--project", "/p"],
        // neither --in nor --out, or both
        vec!["turn", "--host", "cc", "--session", "s1", "--project", "/p"],
        vec![
            "turn",
            "--in",
            "--out",
            "--host",
            "cc",
            "--session",
            "s1",
            "--project",
            "/p",
        ],
        // a required flag missing
        vec!["turn", "--in", "--session", "s1", "--project", "/p"],
        vec!["turn", "--in", "--host", "cc", "--project", "/p"],
        vec!["turn", "--in", "--host", "cc", "--session", "s1"],
        // a flag without its value
        vec![
            "turn",
            "--in",
            "--host",
            "cc",
            "--session",
            "s1",
            "--project",
        ],
        vec![
            "turn",
            "--in",
            "--host",
            "cc",
            "--session",
            "s1",
            "--project",
            "/p",
            "--home",
        ],
        // an unknown flag or a stray word
        vec![
            "turn",
            "--in",
            "--host",
            "cc",
            "--session",
            "s1",
            "--project",
            "/p",
            "--verbose",
        ],
        vec![
            "turn",
            "--in",
            "--host",
            "cc",
            "--session",
            "s1",
            "--project",
            "/p",
            "extra",
        ],
    ];
    for b in bad {
        let r = parse_args(&sv(&b), Some("/ph"), Some("/u"));
        match r {
            Err(e) => assert!(!e.is_empty(), "{b:?}: empty usage message"),
            Ok(_) => panic!("{b:?} was accepted"),
        }
    }
}

#[test]
fn deadline_is_35_ms() {
    assert_eq!(DEADLINE, Duration::from_millis(35));
}

// ---------------------------------------------------------------- R5: deliver

#[test]
fn deliver_maps_each_answer() {
    let body = br#"{"turn_id":"x"}"#;
    let cases: Vec<(&str, Answer, &str)> = vec![
        (
            "201",
            Answer::Bytes(http(201, "Created", &json!({"event_id": "evt_1"}))),
            "stored",
        ),
        (
            "409 duplicate-turn",
            Answer::Bytes(problem(409, "Conflict", "duplicate-turn")),
            "stored",
        ),
        (
            "422",
            Answer::Bytes(problem(422, "Unprocessable Content", "invalid-field")),
            "refused:invalid-field",
        ),
        (
            "409 bad-sequence",
            Answer::Bytes(problem(409, "Conflict", "bad-sequence")),
            "refused:bad-sequence",
        ),
        (
            "503",
            Answer::Bytes(problem(503, "Service Unavailable", "store-closed")),
            "unreachable",
        ),
        (
            "500",
            Answer::Bytes(problem(500, "Internal Server Error", "store-error")),
            "unreachable",
        ),
        (
            "garbage",
            Answer::Bytes(b"NOT HTTP AT ALL\r\n\r\nzzz".to_vec()),
            "unreachable",
        ),
        ("closed", Answer::Close, "unreachable"),
    ];
    for (what, answer, want) in cases {
        let f = Fake::new(answer);
        let mut s = f.connect().expect("pair");
        s.set_read_timeout(Some(Duration::from_secs(5)))
            .expect("timeout");
        let d = deliver(&mut s, body);
        drop(s);
        f.join();
        let got = match &d {
            Delivery::Stored => "stored".to_string(),
            Delivery::Refused(t) => format!("refused:{t}"),
            Delivery::Unreachable(_) => "unreachable".to_string(),
        };
        assert_eq!(got, want, "{what}: {d:?}");
    }
}

#[test]
fn deliver_sends_one_post_with_phrone_seq_1_and_the_body() {
    let f = Fake::new(Answer::Bytes(http(201, "Created", &json!({}))));
    let mut s = f.connect().expect("pair");
    let body = br#"{"turn_id":"abc","text":"x"}"#;
    let d = deliver(&mut s, body);
    drop(s);
    f.join();
    assert!(matches!(d, Delivery::Stored), "{d:?}");
    let seen = f.seen();
    assert_eq!(seen.len(), 1);
    let r = &seen[0];
    assert!(
        r.head.starts_with("POST /v0/turns HTTP/1.1\r\n"),
        "{:?}",
        r.head
    );
    assert_eq!(r.header("phrone-seq"), vec!["1".to_string()]);
    assert_eq!(r.header("content-length"), vec![body.len().to_string()]);
    assert_eq!(r.body, body.to_vec());
}

// ---------------------------------------------------------------- R5, R6: capture

#[test]
fn capture_with_no_daemon_spools_one_entry_with_the_right_fields() {
    let h = home();
    for (role, name) in [(Role::Owner, "owner"), (Role::Agent, "agent")] {
        let _ = std::fs::remove_dir_all(h.path().join("spool"));
        let o = capture(&args(h.path(), role), TEXT.as_bytes(), None);
        let v = assert_spooled(&o, h.path());
        assert_eq!(v["host"], json!("cc"));
        assert_eq!(v["session_id"], json!("s1"));
        assert_eq!(v["project"], json!("/work/p1"));
        assert_eq!(v["role"], json!(name));
        assert_eq!(v["text"], json!(TEXT), "text verbatim (R1)");
        assert_eq!(v["v"], json!(1));
        let id = v["turn_id"].as_str().expect("turn_id");
        assert!(is_hex32(id), "{id:?}");
        let at = v["occurred_at"].as_str().expect("occurred_at");
        assert!(is_rfc3339_millis_utc(at), "{at:?}");
        assert!(v["spooled_at"].is_string(), "{v}");
        // The file name is <20 digits>-<turn_id>.json (R6).
        let Outcome::Spooled(p) = &o else {
            unreachable!()
        };
        let n = p.file_name().expect("name").to_string_lossy().into_owned();
        assert_eq!(n.len(), 20 + 1 + 32 + 5, "{n:?}");
        assert!(n[..20].bytes().all(|c| c.is_ascii_digit()), "{n:?}");
        assert_eq!(&n[20..21], "-");
        assert_eq!(&n[21..53], id);
        assert!(n.ends_with(".json"));
        // The entry is what the daemon will read (core parser).
        let t = spool::parse_entry(&std::fs::read(p).expect("read")).expect("parses");
        assert_eq!(t.text, TEXT);
        assert_eq!(t.role, role);
    }
}

#[test]
fn capture_when_connect_fails_spools() {
    let h = home();
    let mut refused = || -> io::Result<UnixStream> {
        Err(io::Error::new(io::ErrorKind::ConnectionRefused, "refused"))
    };
    let o = capture(&args(h.path(), Role::Owner), b"hello", Some(&mut refused));
    assert_spooled(&o, h.path());
    let mut absent =
        || -> io::Result<UnixStream> { Err(io::Error::new(io::ErrorKind::NotFound, "no socket")) };
    let h2 = home();
    let o = capture(&args(h2.path(), Role::Owner), b"hello", Some(&mut absent));
    assert_spooled(&o, h2.path());
}

#[test]
fn each_capture_has_a_new_turn_id_and_time() {
    let h = home();
    let f = Fake::new(Answer::Bytes(http(201, "Created", &json!({}))));
    for _ in 0..3 {
        assert_eq!(
            f.capture(&args(h.path(), Role::Owner), b"x"),
            Outcome::Stored
        );
    }
    f.join();
    let ids: BTreeSet<String> = f
        .seen()
        .iter()
        .map(|s| s.json()["turn_id"].as_str().expect("id").to_string())
        .collect();
    assert_eq!(ids.len(), 3, "turn ids repeat: {ids:?}");
}

#[test]
fn capture_sends_the_api_body_once_with_phrone_seq_1() {
    let h = home();
    let f = Fake::new(Answer::Bytes(http(201, "Created", &json!({}))));
    let o = f.capture(&args(h.path(), Role::Agent), TEXT.as_bytes());
    f.join();
    assert_eq!(o, Outcome::Stored);
    assert_eq!(report_line(&o), None, "a stored turn prints nothing (R2)");
    assert_eq!(f.connects(), 1, "one connection, no retry");
    let seen = f.seen();
    assert_eq!(seen.len(), 1);
    let r = &seen[0];
    assert!(
        r.head.starts_with("POST /v0/turns HTTP/1.1\r\n"),
        "{:?}",
        r.head
    );
    assert_eq!(r.header("phrone-seq"), vec!["1".to_string()]);
    let v = r.json();
    let keys: BTreeSet<&str> = v
        .as_object()
        .expect("object")
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        keys,
        BTreeSet::from([
            "turn_id",
            "host",
            "session_id",
            "project",
            "role",
            "text",
            "occurred_at"
        ]),
        "the api-v0 §4.10 body"
    );
    assert_eq!(v["text"], json!(TEXT));
    assert_eq!(v["role"], json!("agent"));
    assert_eq!(v["host"], json!("cc"));
    assert!(is_hex32(v["turn_id"].as_str().expect("id")));
    assert!(is_rfc3339_millis_utc(
        v["occurred_at"].as_str().expect("at")
    ));
    assert!(entries(h.path()).is_empty(), "a stored turn is not spooled");
    assert!(marks(h.path()).is_empty());
}

#[test]
fn capture_through_the_real_daemon_is_stored_and_not_spooled() {
    let h = home();
    let running = start_daemon(h.path());
    let threads: Arc<Mutex<Vec<JoinHandle<()>>>> = Arc::new(Mutex::new(Vec::new()));
    let mut connect = || -> io::Result<UnixStream> {
        let (client, server) = UnixStream::pair()?;
        let r = Arc::clone(&running);
        threads
            .lock()
            .expect("lock")
            .push(std::thread::spawn(move || r.serve_stream(server)));
        Ok(client)
    };
    // Warm up the session's content key so the measured answer is a normal one.
    let warm = capture(&args(h.path(), Role::Owner), b"warm-up", Some(&mut connect));
    for e in entries(h.path()) {
        std::fs::remove_file(e).expect("remove warm-up entry");
    }
    let o = capture(
        &args(h.path(), Role::Owner),
        TEXT.as_bytes(),
        Some(&mut connect),
    );
    assert_eq!(o, Outcome::Stored, "(warm-up gave {warm:?})");
    assert_eq!(report_line(&o), None);
    assert!(entries(h.path()).is_empty(), "stored and also spooled");
    for t in threads.lock().expect("lock").drain(..) {
        t.join().expect("serve thread");
    }
    Arc::try_unwrap(running)
        .unwrap_or_else(|_| panic!("daemon still shared"))
        .stop();
    let turns = stored_turns(h.path());
    let mine: Vec<&StoredTurn> = turns.iter().filter(|t| t.text == TEXT).collect();
    assert_eq!(mine.len(), 1, "stored once: {turns:?}");
    let t = mine[0];
    assert_eq!(t.host, "cc");
    assert_eq!(t.session_id, "s1");
    assert_eq!(t.project, "/work/p1");
    assert_eq!(t.role, Role::Owner);
    assert!(is_hex32(&t.turn_id));
}

#[test]
fn a_duplicate_turn_answer_counts_as_stored() {
    let h = home();
    let f = Fake::new(Answer::Bytes(problem(409, "Conflict", "duplicate-turn")));
    let o = f.capture(&args(h.path(), Role::Owner), b"x");
    f.join();
    assert_eq!(o, Outcome::Stored);
    assert_eq!(report_line(&o), None);
    assert!(entries(h.path()).is_empty());
    assert!(marks(h.path()).is_empty());
}

#[test]
fn a_4xx_refusal_is_lost_naming_the_type_with_a_loss_mark() {
    for (status, reason, kind) in [
        (422, "Unprocessable Content", "invalid-field"),
        (409, "Conflict", "bad-sequence"),
        (400, "Bad Request", "bad-request"),
        (403, "Forbidden", "wrong-user"),
    ] {
        let h = home();
        let f = Fake::new(Answer::Bytes(problem(status, reason, kind)));
        let text = "phrone-d2-refused-secret-text";
        let o = f.capture(&args(h.path(), Role::Owner), text.as_bytes());
        f.join();
        assert_eq!(
            o,
            Outcome::Lost {
                reason: format!("refused:{kind}")
            }
        );
        assert_lost(&o, "refused");
        // R5: the stderr line names the daemon's problem type.
        let line = report_line(&o).expect("reported");
        assert!(line.contains(kind), "{line:?} does not name {kind:?}");
        assert_eq!(f.connects(), 1, "{kind}: no retry");
        assert!(
            entries(h.path()).is_empty(),
            "{kind}: a refused turn is not spooled"
        );
        let m = marks(h.path());
        assert_eq!(m.len(), 1, "{kind}: one loss mark");
        assert_eq!(m[0]["reason"], json!(format!("refused:{kind}")));
        assert_eq!(m[0]["host"], json!("cc"));
        assert_eq!(m[0]["session_id"], json!("s1"));
        assert_eq!(m[0]["project"], json!("/work/p1"));
        assert_eq!(m[0]["role"], json!("owner"));
        assert!(m[0]["occurred_at"].is_string());
        assert!(!m[0].to_string().contains(text), "the mark holds the text");
    }
}

#[test]
fn a_5xx_garbage_or_closed_answer_spools_the_same_turn() {
    let cases: Vec<(&str, Answer)> = vec![
        (
            "503",
            Answer::Bytes(problem(503, "Service Unavailable", "store-closed")),
        ),
        (
            "500",
            Answer::Bytes(problem(500, "Internal Server Error", "store-error")),
        ),
        (
            "garbage",
            Answer::Bytes(b"\x00\x01garbage\r\n\r\n".to_vec()),
        ),
        (
            "half an answer",
            Answer::Bytes(b"HTTP/1.1 201 Created\r\nContent-Le".to_vec()),
        ),
        ("closed", Answer::Close),
    ];
    for (what, answer) in cases {
        let h = home();
        let f = Fake::new(answer);
        let o = f.capture(&args(h.path(), Role::Owner), TEXT.as_bytes());
        f.join();
        let v = assert_spooled(&o, h.path());
        assert_eq!(f.connects(), 1, "{what}: retried over the socket");
        // R3: the spooled copy keeps the id and time that were sent.
        let seen = f.seen();
        assert_eq!(seen.len(), 1, "{what}");
        let sent = seen[0].json();
        assert_eq!(v["turn_id"], sent["turn_id"], "{what}");
        assert_eq!(v["occurred_at"], sent["occurred_at"], "{what}");
        assert_eq!(v["text"], json!(TEXT), "{what}");
        assert!(marks(h.path()).is_empty(), "{what}: spooled is not lost");
    }
}

#[test]
fn silence_spools_within_the_deadline_plus_15_ms() {
    let h = home();
    let f = Fake::new(Answer::Silence(Duration::from_secs(2)));
    let a = args(h.path(), Role::Owner);
    let t0 = Instant::now();
    let o = f.capture(&a, b"nobody answers");
    let took = t0.elapsed();
    assert_spooled(&o, h.path());
    assert!(
        took <= DEADLINE + Duration::from_millis(15),
        "capture took {took:?} against a silent daemon"
    );
    f.join();
}

// ---------------------------------------------------------------- R4: local checks

#[test]
fn failed_checks_are_lost_with_a_mark_and_never_sent() {
    let base = |h: &Path| args(h, Role::Owner);
    type Case = (&'static str, fn(&mut TurnArgs), Vec<u8>);
    let cases: Vec<Case> = vec![
        ("not-utf8", |_| {}, vec![b'o', b'k', 0xff, 0xfe]),
        ("host-colon", |a| a.host = "c:c".into(), b"x".to_vec()),
        ("empty-host", |a| a.host = String::new(), b"x".to_vec()),
        (
            "empty-session",
            |a| a.session_id = String::new(),
            b"x".to_vec(),
        ),
        ("too-large", |_| {}, vec![b'a'; spool::MAX_BODY]),
    ];
    for (want, f, text) in cases {
        let h = home();
        let mut a = base(h.path());
        f(&mut a);
        let fake = Fake::new(Answer::Bytes(http(201, "Created", &json!({}))));
        let o = fake.capture(&a, &text);
        fake.join();
        assert_lost(&o, want);
        assert_eq!(fake.connects(), 0, "{want}: sent to the daemon");
        assert!(entries(h.path()).is_empty(), "{want}: spooled");
        let m = marks(h.path());
        assert_eq!(m.len(), 1, "{want}: one loss mark");
        assert_eq!(m[0]["reason"], json!(want));
        assert!(m[0].get("text").is_none());
        // And with no daemon at all: still lost, not spooled.
        let h2 = home();
        let mut a2 = base(h2.path());
        f(&mut a2);
        let o = capture(&a2, &text, None);
        assert_lost(&o, want);
        assert!(entries(h2.path()).is_empty(), "{want}: spooled (no daemon)");
    }
}

#[test]
fn text_just_under_the_body_limit_is_spooled_not_lost() {
    let h = home();
    // 1 MiB minus room for the other fields: still a valid body.
    let text = vec![b'a'; spool::MAX_BODY - 4096];
    let o = capture(&args(h.path(), Role::Owner), &text, None);
    assert_spooled(&o, h.path());
}

// ---------------------------------------------------------------- R6, R7: unsafe or failing spool

fn make_dir(p: &Path, m: u32) {
    std::fs::create_dir_all(p).expect("mkdir");
    std::fs::set_permissions(p, std::fs::Permissions::from_mode(m)).expect("chmod");
}

#[test]
fn an_unsafe_spool_folder_loses_the_turn_and_writes_nothing() {
    // 0755 folder
    let h = home();
    let s = h.path().join("spool");
    make_dir(&s, 0o755);
    let o = capture(&args(h.path(), Role::Owner), b"x", None);
    assert_lost(&o, "unsafe-spool");
    assert!(names(&s).is_empty(), "wrote {:?}", names(&s));
    assert_eq!(mode(&s), 0o755, "the shim must not fix the mode");

    // a symlink to a 0700 folder
    let h = home();
    let real = h.path().join("real");
    make_dir(&real, 0o700);
    std::os::unix::fs::symlink(&real, h.path().join("spool")).expect("symlink");
    let o = capture(&args(h.path(), Role::Owner), b"x", None);
    assert_lost(&o, "unsafe-spool");
    assert!(names(&real).is_empty(), "wrote through the symlink");

    // a file
    let h = home();
    std::fs::write(h.path().join("spool"), b"not a folder").expect("file");
    let o = capture(&args(h.path(), Role::Owner), b"x", None);
    assert_lost(&o, "unsafe-spool");
    assert_eq!(
        std::fs::read(h.path().join("spool")).expect("read"),
        b"not a folder"
    );
}

#[test]
fn an_unsafe_spool_after_a_5xx_also_loses_the_turn() {
    let h = home();
    let s = h.path().join("spool");
    make_dir(&s, 0o777);
    let f = Fake::new(Answer::Bytes(problem(
        503,
        "Service Unavailable",
        "store-closed",
    )));
    let o = f.capture(&args(h.path(), Role::Owner), b"x");
    f.join();
    assert_lost(&o, "unsafe-spool");
    assert!(names(&s).is_empty());
}

#[test]
fn a_read_only_spool_folder_is_spool_write_failed() {
    let h = home();
    let s = h.path().join("spool");
    make_dir(&s, 0o500);
    let o = capture(&args(h.path(), Role::Owner), b"x", None);
    std::fs::set_permissions(&s, std::fs::Permissions::from_mode(0o700)).expect("chmod back");
    assert_lost(&o, "spool-write-failed");
    assert!(names(&s).is_empty(), "left {:?}", names(&s));
}

#[test]
fn a_failed_spool_write_leaves_a_mark_when_lost_is_writable() {
    let h = home();
    let s = h.path().join("spool");
    make_dir(&s.join("lost"), 0o700);
    std::fs::set_permissions(&s, std::fs::Permissions::from_mode(0o500)).expect("chmod");
    let o = capture(
        &args(h.path(), Role::Agent),
        b"phrone-d2-failed-write",
        None,
    );
    std::fs::set_permissions(&s, std::fs::Permissions::from_mode(0o700)).expect("chmod back");
    assert_lost(&o, "spool-write-failed");
    let m = marks(h.path());
    assert_eq!(m.len(), 1, "one loss mark");
    let r = m[0]["reason"].as_str().expect("reason");
    assert!(r.starts_with("spool-write-failed:"), "{r:?}");
    assert_eq!(m[0]["role"], json!("agent"));
    assert!(!m[0].to_string().contains("phrone-d2-failed-write"));
    assert!(entries(h.path()).is_empty());
}

/// Design §1.2 clarification "Missing home": a home that does not exist
/// yet (its parent does) is created 0700 and the turn is spooled in it.
#[test]
fn a_missing_home_is_created_0700_and_the_turn_spooled() {
    let parent = home();
    let h = parent.path().join("fresh-home");
    assert!(!h.exists());
    let o = capture(&args(&h, Role::Owner), TEXT.as_bytes(), None);
    let v = assert_spooled(&o, &h);
    assert_eq!(v["text"], json!(TEXT));
    let Outcome::Spooled(p) = &o else {
        unreachable!()
    };
    assert_eq!(p.parent(), Some(h.join("spool").as_path()));
    assert!(std::fs::symlink_metadata(&h).expect("home").is_dir());
    assert_eq!(mode(&h), 0o700, "the new home is 0700");
}

#[test]
fn the_spool_folder_is_created_0700() {
    let h = home();
    assert!(!h.path().join("spool").exists());
    let o = capture(&args(h.path(), Role::Owner), b"x", None);
    assert_spooled(&o, h.path());
    assert_eq!(mode(&h.path().join("spool")), 0o700);
}

// ---------------------------------------------------------------- R2: report_line

#[test]
fn report_line_is_none_for_stored_and_spooled_and_one_line_for_lost() {
    assert_eq!(report_line(&Outcome::Stored), None);
    assert_eq!(
        report_line(&Outcome::Spooled(PathBuf::from("/x/spool/1-a.json"))),
        None
    );
    for reason in [
        "usage",
        "too-large",
        "refused:invalid-field",
        "spool-write-failed:StorageFull",
    ] {
        let o = Outcome::Lost {
            reason: reason.into(),
        };
        let l = report_line(&o).expect("lost is reported");
        assert!(l.starts_with("phrone:"), "{l:?}");
        assert!(l.contains(reason), "{l:?}");
        assert!(!l.contains('\n') && !l.contains('\r'), "{l:?}");
    }
}

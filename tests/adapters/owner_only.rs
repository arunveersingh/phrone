//! specs/D3 R18 (scenario S15, a host that does not pass the agent's reply),
//! with R4 and R16. The S15 steps belong in `harness/src/steps.rs` (the
//! implementer's); this test checks what R18 states through the library
//! APIs the design names, so it runs before those steps exist:
//! the test-only mapping `test-owner-only` (`phrone-core/testing`, design
//! §1.1) has no agent event; a session's owner turns, the words of an
//! approval among them, go through the hook's path (design §2:
//! `adapter::read`, then D2's `phrone_cli::capture` unchanged) into the
//! real daemon (`start_unbound`, socket pairs, no bound socket); every owner
//! turn is stored with its text, the session's capture mode is `owner_only`
//! (computed, never an event: decision 049), and the chain verifies (I1).
//!
//! Written by the test author from the spec only.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use phrone_cli::{Outcome, TurnArgs, capture};
use phrone_core::adapter::{self, CaptureMode, Source};
use phrone_core::turnlog::Role;
use serde_json::{Value, json};

const MASTER: [u8; 32] = [0x15; 32];
const HOST: &str = "test-owner-only";

fn home(tag: &str) -> PathBuf {
    let n = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let p = std::env::temp_dir().join(format!(
        "phd3-{tag}-{}-{}",
        std::process::id(),
        n % 1_000_000
    ));
    std::fs::create_dir_all(&p).expect("home");
    p
}

struct ThisUser(u32);

impl phroned::PeerSource for ThisUser {
    fn peer(&self, _s: &UnixStream) -> std::io::Result<phroned::Peer> {
        Ok(phroned::Peer {
            uid: self.0,
            pid: 4242,
        })
    }
    fn exe(&self, _pid: u32) -> std::io::Result<PathBuf> {
        Err(std::io::Error::new(std::io::ErrorKind::NotFound, "no exe"))
    }
}

fn start(home: &Path) -> Arc<phroned::Running> {
    let uid = std::fs::metadata(home).expect("stat").uid();
    let cfg = phroned::Config {
        home: home.to_path_buf(),
        master: Box::new(phrone_core::keys::testing::FixedMasterKey(MASTER)),
        peers: Box::new(ThisUser(uid)),
        expected_shim: None,
        cap: phroned::limits::DEFAULT_CAP,
        anchor: None,
    };
    Arc::new(phroned::Daemon::start_unbound(cfg).unwrap_or_else(|e| panic!("start_unbound: {e}")))
}

fn pair(r: &Arc<phroned::Running>) -> UnixStream {
    let (client, server) = UnixStream::pair().expect("pair");
    client
        .set_read_timeout(Some(std::time::Duration::from_secs(20)))
        .expect("timeout");
    let r = Arc::clone(r);
    std::thread::spawn(move || r.serve_stream(server));
    client
}

/// `GET /v0/health` over a socket pair, as JSON.
fn health(r: &Arc<phroned::Running>) -> Value {
    let mut s = pair(r);
    s.write_all(b"GET /v0/health HTTP/1.1\r\nHost: phrone\r\n\r\n")
        .expect("send");
    let mut raw = Vec::new();
    let mut b = [0u8; 1];
    while !raw.ends_with(b"\r\n\r\n") {
        assert_ne!(s.read(&mut b).expect("read"), 0, "closed before the head");
        raw.push(b[0]);
    }
    let head = String::from_utf8_lossy(&raw).into_owned();
    let len: usize = head
        .split("\r\n")
        .filter_map(|l| l.split_once(':'))
        .find(|(k, _)| k.trim().eq_ignore_ascii_case("content-length"))
        .and_then(|(_, v)| v.trim().parse().ok())
        .expect("content-length");
    let mut body = vec![0u8; len];
    s.read_exact(&mut body).expect("body");
    serde_json::from_slice(&body).expect("health JSON")
}

/// Put `val` at the RFC 6901 pointer `ptr` of `doc`, making objects on the way.
fn put(doc: &mut Value, ptr: &str, val: &str) {
    let mut cur = doc;
    let parts: Vec<String> = ptr
        .split('/')
        .skip(1)
        .map(|p| p.replace("~1", "/").replace("~0", "~"))
        .collect();
    for (i, p) in parts.iter().enumerate() {
        let o = cur.as_object_mut().expect("object on the way");
        if i + 1 == parts.len() {
            o.insert(p.clone(), json!(val));
            return;
        }
        cur = o.entry(p.clone()).or_insert_with(|| json!({}));
    }
}

/// Fill a source list with `val`: a pointer in the payload, or an env var.
fn fill(sources: &[Source], val: &str, doc: &mut Value, env: &mut BTreeMap<String, String>) {
    match sources.first().expect("non-empty list (R1)") {
        Source::Pointer(p) => put(doc, p, val),
        Source::Env(n) => {
            env.insert(n.clone(), val.to_string());
        }
    }
}

/// R18, R4, R16 (S15): owner turns of an owner-only host, an approval among
/// them, are each stored with their text; the session is `owner_only`; the
/// chain verifies.
// covers: I1
#[test]
fn r18_s15_owner_only_host_turns_are_stored_and_labelled_owner_only() {
    let m = adapter::builtin(HOST).expect("test-owner-only mapping (testing feature)");
    assert_eq!(m.host, HOST);
    assert!(
        m.events.values().all(|e| e.role == Role::Owner),
        "S15 needs a host with no agent event"
    );
    assert!(matches!(m.capture_mode(), CaptureMode::OwnerOnly));
    assert!(matches!(
        adapter::capture_mode_of(HOST),
        CaptureMode::OwnerOnly
    ));
    let (event_name, ev) = m.events.iter().next().expect("one owner event");

    let h = home("s15");
    let r = start(&h);
    let words = [
        "Let's plan the migration of the billing tables.",
        "Show me the proposal again.",
        "Yes, I approve the proposal: go with option B.",
    ];
    for w in words {
        let mut doc = json!({});
        let mut env = BTreeMap::new();
        put(&mut doc, &m.event, event_name);
        fill(&m.session, "s15-session", &mut doc, &mut env);
        fill(&m.project, "/work/s15", &mut doc, &mut env);
        fill(&ev.text, w, &mut doc, &mut env);
        doc["unknown_extra"] = json!({"ignored": true});
        let get = |n: &str| env.get(n).cloned();
        let mapped = match adapter::read(m, doc.to_string().as_bytes(), &get) {
            Ok(t) => t,
            Err((u, _)) => panic!("{w:?}: lost {}", u.reason()),
        };
        assert_eq!(mapped.role, Role::Owner);
        assert_eq!(mapped.text, w);
        let args = TurnArgs {
            role: mapped.role,
            host: m.host.clone(),
            session_id: mapped.session_id.clone(),
            project: mapped.project.clone(),
            home: h.clone(),
        };
        let rr = Arc::clone(&r);
        let mut connect = move || -> std::io::Result<UnixStream> { Ok(pair(&rr)) };
        let o = capture(&args, mapped.text.as_bytes(), Some(&mut connect));
        assert_eq!(o, Outcome::Stored, "{w:?}");
    }

    // R16: health shows the session's host as owner_only.
    let hv = health(&r);
    assert_eq!(
        hv["capture"],
        json!({HOST: "owner_only"}),
        "health capture: {hv}"
    );
    assert_eq!(hv["lost_turns"], json!(0), "{hv}");

    // Each socket pair's serving thread holds the daemon until it has
    // finished its connection (linger included); they are not joined, so
    // wait for them (up to 10 s) before taking the daemon back. Under load
    // (CI inside CI) taking it at once raced them.
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while Arc::strong_count(&r) > 1 && std::time::Instant::now() < until {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let r = Arc::try_unwrap(r).unwrap_or_else(|_| panic!("a connection still holds the daemon"));
    r.stop();

    // Every owner turn stored with its text, host, session, project.
    let keys = phrone_core::keys::KeyRing::open(
        &h.join("keys.db"),
        Box::new(phrone_core::keys::testing::FixedMasterKey(MASTER)),
    )
    .expect("keys.db");
    let store = phrone_core::store::Store::open_with_keys(
        &h.join("turns.db"),
        Box::new(phrone_core::store::SystemClock),
        Box::new(phrone_core::store::UuidV7Ids),
        keys,
    )
    .expect("turns.db");
    let turns = phrone_core::turnlog::TurnLog::open(store)
        .expect("turn log")
        .turns()
        .expect("turns");
    let texts: Vec<&str> = turns.iter().map(|t| t.text.as_str()).collect();
    assert_eq!(texts, words, "every owner turn stored, in order, verbatim");
    for t in &turns {
        assert_eq!(t.host, HOST);
        assert_eq!(t.session_id, "s15-session");
        assert_eq!(t.project, "/work/s15");
        assert_eq!(t.role, Role::Owner);
    }

    // I1: the chain verifies.
    let store = phrone_core::store::Store::open(&h.join("turns.db")).expect("turns.db");
    if let Err(e) = store.verify() {
        panic!("I1: turns.db event {}: {}", e.seq, e.reason);
    }
    let _ = std::fs::remove_dir_all(&h);
}

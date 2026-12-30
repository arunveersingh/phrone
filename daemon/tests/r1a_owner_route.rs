//! specs/R1a R11–R17 (decisions 065 §1, 068, 061 §1, 070; threat T4): the
//! owner route of `phroned`, with a FAKE presence check (R22). No test here
//! touches the real LocalAuthentication.
//!
//! Written by the test author from the spec only (tests first, tier 1).
//!
//! Most tests start the daemon unbound and serve owner connections over
//! `UnixStream::pair()` (as the D1 tests serve the API socket). Two tests
//! bind real sockets (`<home>/run/owner.sock`) to check R11's socket file:
//! `r11_bound_socket_only_when_available` and `r11_bound_socket_serves`.
//!
//! # Seams and names the implementer must provide (feature `testing`
//! where marked)
//!
//! ```ignore
//! // phroned::owner
//! pub const PRESENCE_LIMIT: Duration;   // 120 s (R9, R1s)
//! pub const IDLE_LIMIT: Duration;       // 5 min (R14)
//! pub const TOTAL_LIMIT: Duration;      // 60 min (R14)
//! pub const TOKEN_LIFE: Duration;       // 120 s (R7)
//! pub const MAX_LINE: usize;            // 65_536 bytes (R15)
//! #[derive(Clone, Copy, Debug)]
//! pub struct Limits { pub idle: Duration, pub total: Duration, pub token: Duration }
//!
//! // phroned::owner::testing                                   (testing)
//! #[derive(Clone)] pub struct FakePresence { .. }              // clones share state
//! #[derive(Clone, Debug)] pub enum Answer {
//!     Pass, Cancel, Timeout,       // Timeout answers Refused("timeout") at once
//!     Unavailable(String),         // the check is not available (R11): no route
//!     Slow(Duration),              // waits, then passes
//! }
//! impl FakePresence {
//!     pub fn new(a: Answer) -> FakePresence;
//!     pub fn set(&self, a: Answer);            // later checks answer `a`
//!     pub fn reasons(&self) -> Vec<String>;    // each check's reason, in order
//!     pub fn limits(&self) -> Vec<Duration>;   // each check's limit, in order
//!     pub fn on_ask(&self, f: impl Fn(&str) + Send + Sync + 'static); // runs when a check starts
//! }
//!
//! // phroned::Daemon                                           (testing)
//! pub fn start_with_presence(cfg: Config, p: FakePresence) -> Result<Running, StartError>;         // binds both sockets
//! pub fn start_unbound_with_presence(cfg: Config, p: FakePresence) -> Result<Running, StartError>; // binds none
//! // phroned::Running
//! pub fn serve_owner_stream(&self, s: UnixStream);  // one owner connection; when the route
//!                                                   // is off it closes `s` without reading
//! pub fn set_owner_limits(&self, l: Limits);        // (testing) for sessions opened afterwards
//!
//! // phroned::writer (R16)
//! Job::Owner { op: OwnerOp, reply: Sender<serde_json::Value> }   // reply: the R15 answer
//! pub enum OwnerOp { Queue, Reject { ids: Vec<String> }, .. }    // others as the implementer needs
//! // `Writer::trace` records "owner" for every owner job it serves.
//! ```
//!
//! # Wire format (chosen by the test author where R15 leaves it open)
//! - Opening (R12, as specified): `{"open": "review"}`,
//!   `{"open": "forget", "id": <decision id>}`; answers `{"asking": <reason>}`
//!   then `{"open": true}` or `{"open": false, "why": <text>}`.
//! - Requests: `{"op": "queue"}`, `{"op": "questions", "store": <label>}`,
//!   `{"op": "confirm", "id", "question" | "new_question"}`,
//!   `{"op": "resolve", "id", "choice": "keep"|"replace"|"later", "against",
//!   "question" | "new_question"}`, `{"op": "reject", "ids": [..]}`,
//!   `{"op": "edit", "id", "statement", "question" | "new_question"}`,
//!   `{"op": "preview"}`, `{"op": "forget", "token"}`.
//! - Answers: `{"ok": ...}` or `{"error": {"type", "detail", ..}}`.
//!   `queue` → `{"ok": [{"id", "store", "origin", "statement", "approval",
//!   "source", "recorded_at"}, ..]}` (store labels as the decisions read:
//!   `"global"`, or the project directory); `questions` → `{"ok": [{"id",
//!   "state", "text", "answer": null | {"id", "statement"}}]}`; a conflict
//!   → `{"error": {"type": "conflict", ..}}` naming the active answer;
//!   `preview` → `{"ok": {"id", "kind", "state", .., "token": <string>}}`.
//! - Health JSON gains `owner_route`: `"on"` or `"off (<reason>)"`; an
//!   unbound daemon whose check is available reports `"on"`.

mod common;

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use common::*;
use phrone_core::keys::{KeyRing, MasterKey};
use phrone_core::ledger::{Ledger, Write as LWrite};
use phrone_core::registry::Registry;
use phrone_core::store::testing::FixedClock;
use phrone_core::store::{Store, UuidV7Ids};
use phroned::Daemon;
use phroned::decisions::parse_query;
use phroned::owner::testing::{Answer, FakePresence};
use phroned::owner::{IDLE_LIMIT, Limits, MAX_LINE, PRESENCE_LIMIT, TOKEN_LIFE, TOTAL_LIMIT};
use phroned::writer::{DecisionsReply, Job, OwnerOp, SharedMaster, TurnJob, TurnReply, Writer};
use serde_json::{Value, json};

// ---------------------------------------------------------------- helpers

const OAP: &str = "owner_approved_proposal";
const REVIEW_REASON: &str = "Phrone: review decisions";

fn owner_actor() -> Value {
    json!({"type": "human", "id": "owner"})
}

/// specs/E1a R10 content of an approved candidate.
fn approved(statement: &str, host: &str, session: &str, turn: &str) -> Value {
    json!({
        "statement": statement,
        "approval": {"quote": "yes", "certainty": "clear", "observed": true,
                     "added_after_approval": []},
        "source": {"host": host, "session_id": session, "proposal_turn": turn,
                   "reply_turn": format!("{turn}-r"), "item": 0},
        "extractor": "rules-v1",
        "mode": "none",
    })
}

fn global(fx: &Fx) -> PathBuf {
    fx.path("global.db")
}

/// Start `fx`'s daemon unbound with the fake presence check.
fn start(fx: &mut Fx, p: &FakePresence) {
    let r = {
        let _spawn = spawn_guard();
        Daemon::start_unbound_with_presence(fx.config(), p.clone())
            .unwrap_or_else(|e| panic!("start_unbound_with_presence: {e:?}"))
    };
    fx.running = Some(Arc::new(r));
}

/// A home whose daemon has run once (stores created), then stopped.
fn bare_home() -> Fx {
    let mut fx = Fx::bare();
    start(&mut fx, &FakePresence::new(Answer::Pass));
    fx.stop();
    fx
}

/// A running daemon (unbound) with the fake answering `a`.
fn daemon(a: Answer) -> (Fx, FakePresence) {
    let mut fx = bare_home();
    let p = FakePresence::new(a);
    start(&mut fx, &p);
    (fx, p)
}

fn open_ledger(fx: &Fx, db: &Path) -> Ledger {
    let keys = KeyRing::open(&fx.home.join("keys.db"), master()).expect("keys.db");
    let store = Store::open_with_keys(
        db,
        Box::new(FixedClock("2026-12-10T10:00:00.000Z".into())),
        Box::new(UuidV7Ids),
        keys,
    )
    .unwrap_or_else(|e| panic!("open {}: {e:?}", db.display()));
    Ledger::open(store).unwrap_or_else(|e| panic!("ledger: {e:?}"))
}

/// Move the registry head of `db` over what the test wrote behind the
/// stopped daemon (when `db` is registered).
fn rebaseline(fx: &Fx, db: &Path) {
    let toml = fx.path("projects.toml");
    if !toml.exists() {
        return;
    }
    let mut r = Registry::load(&toml).expect("load registry");
    if r.entry(db).is_none() {
        return;
    }
    let s = Store::open(db).expect("open");
    r.record_head(db, &s).expect("record_head");
    r.save().expect("save registry");
}

/// Write `(host, statement)` candidates into `db` (daemon stopped); ids.
fn seed(fx: &Fx, db: &Path, items: &[(&str, &str)]) -> Vec<String> {
    let mut l = open_ledger(fx, db);
    let mut ids = Vec::new();
    for (i, (host, st)) in items.iter().enumerate() {
        let w = l
            .write(
                LWrite::DecisionProposed {
                    content: approved(st, host, &format!("s-{st}"), &format!("t{i}-{st}")),
                    origin: OAP.into(),
                },
                json!({"type": "service", "id": "phroned@0.0.0"}),
                "engine",
            )
            .unwrap_or_else(|e| panic!("propose: {e:?}"));
        ids.push(w.object_id);
    }
    drop(l);
    rebaseline(fx, db);
    ids
}

/// A running daemon with `items` in `global.db`.
fn daemon_with(a: Answer, items: &[(&str, &str)]) -> (Fx, FakePresence, Vec<String>) {
    let mut fx = bare_home();
    let ids = seed(&fx, &global(&fx), items);
    let p = FakePresence::new(a);
    start(&mut fx, &p);
    (fx, p, ids)
}

/// A registered project with `items`; `(db, ids)` (daemon stopped).
fn project_with(fx: &Fx, name: &str, items: &[(&str, &str)]) -> (PathBuf, Vec<String>) {
    let db = project_db(fx, name, 0);
    let ids = seed(fx, &db, items);
    (db, ids)
}

fn health_json(fx: &Fx) -> Value {
    let mut c = fx.conn();
    let r = c.get("/v0/health");
    c.close();
    assert_eq!(r.status, 200, "{}", r.text());
    r.json()
}

/// `(kind, provenance, actor, body)` of every stored event of `db`.
fn events(db: &Path) -> Vec<(String, String, Value, Value)> {
    statements(db)
        .into_iter()
        .map(|v| {
            let h = &v["predicate"]["header"];
            (
                h["kind"].as_str().unwrap_or("").to_string(),
                h["provenance"].as_str().unwrap_or("").to_string(),
                h["actor"].clone(),
                v["predicate"]["body"].clone(),
            )
        })
        .collect()
}

/// One owner-route client connection.
struct Owner {
    w: UnixStream,
    r: BufReader<UnixStream>,
    handle: Option<JoinHandle<()>>,
}

const WAIT: Duration = Duration::from_secs(10);

impl Owner {
    fn from_stream(s: UnixStream, handle: Option<JoinHandle<()>>) -> Owner {
        // macOS refuses a timeout on a socket whose peer already closed
        // (EINVAL, `InvalidInput`; V1d): the daemon may refuse and close
        // before this line, and a read then cannot block.
        match s.set_read_timeout(Some(WAIT)) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::InvalidInput => {}
            Err(e) => panic!("timeout: {e:?}"),
        }
        let r = BufReader::new(s.try_clone().expect("clone"));
        Owner { w: s, r, handle }
    }

    /// A connection served by `fx`'s daemon (`serve_owner_stream`).
    fn to(fx: &Fx) -> Owner {
        let (client, server) = UnixStream::pair().expect("pair");
        let run = Arc::clone(fx.running.as_ref().expect("running"));
        let h = std::thread::spawn(move || run.serve_owner_stream(server));
        Owner::from_stream(client, Some(h))
    }

    fn line(&mut self, s: &str) -> bool {
        self.w.write_all(s.as_bytes()).is_ok() && self.w.write_all(b"\n").is_ok()
    }

    fn send(&mut self, v: &Value) -> bool {
        self.line(&v.to_string())
    }

    /// The next answer line; `None` at end of stream. Panics on a timeout.
    fn recv(&mut self) -> Option<Value> {
        let mut s = String::new();
        match self.r.read_line(&mut s) {
            Ok(0) => None,
            Ok(_) => Some(
                serde_json::from_str(s.trim_end())
                    .unwrap_or_else(|e| panic!("answer is not JSON ({e}): {s:?}")),
            ),
            Err(e) if e.kind() == std::io::ErrorKind::ConnectionReset => None,
            Err(e) => panic!("no answer within {WAIT:?}: {e}"),
        }
    }

    /// Send `v`, read one answer (which must come).
    fn ask(&mut self, v: &Value) -> Value {
        assert!(self.send(v), "send {v}");
        self.recv()
            .unwrap_or_else(|| panic!("closed instead of answering {v}"))
    }

    fn ok(&mut self, v: &Value) -> Value {
        let a = self.ask(v);
        assert!(a.get("ok").is_some(), "{v} → {a}");
        a["ok"].clone()
    }

    fn err(&mut self, v: &Value) -> Value {
        let a = self.ask(v);
        assert!(a["error"].is_object(), "{v} → expected an error, got {a}");
        a["error"].clone()
    }

    /// Open with `first`: `{"asking": reason}` then `{"open": ..}`.
    fn open_with(&mut self, first: &Value) -> (String, Value) {
        let a = self.ask(first);
        let reason = a["asking"]
            .as_str()
            .unwrap_or_else(|| panic!("{first} → {a}, expected asking"))
            .to_string();
        let b = self.recv().expect("an opening answer");
        (reason, b)
    }

    fn open_review(&mut self) {
        let (reason, b) = self.open_with(&json!({"open": "review"}));
        assert_eq!(reason, REVIEW_REASON);
        assert_eq!(b, json!({"open": true}));
    }

    fn open_forget(&mut self, id: &str) -> String {
        let (reason, b) = self.open_with(&json!({"open": "forget", "id": id}));
        assert_eq!(b, json!({"open": true}), "forget {id}");
        reason
    }

    /// Every line until end of stream (panics if it stays open past `WAIT`).
    fn rest(&mut self) -> Vec<Value> {
        let mut out = Vec::new();
        while let Some(v) = self.recv() {
            out.push(v);
        }
        out
    }

    /// Hang up and wait for the server thread.
    fn close(mut self) {
        let _ = self.w.shutdown(std::net::Shutdown::Both);
        if let Some(h) = self.handle.take() {
            h.join().expect("owner thread panicked");
        }
    }
}

impl Drop for Owner {
    fn drop(&mut self) {
        let _ = self.w.shutdown(std::net::Shutdown::Both);
    }
}

fn ids_of(list: &Value) -> Vec<String> {
    list.as_array()
        .unwrap_or_else(|| panic!("not a list: {list}"))
        .iter()
        .map(|i| i["id"].as_str().unwrap_or("").to_string())
        .collect()
}

fn queue_ids(o: &mut Owner) -> Vec<String> {
    ids_of(&o.ok(&json!({"op": "queue"})))
}

fn short_limits(idle: u64, total: u64, token: u64) -> Limits {
    Limits {
        idle: Duration::from_millis(idle),
        total: Duration::from_millis(total),
        token: Duration::from_millis(token),
    }
}

// ---------------------------------------------------------------- R11

/// specs/R1a R11: when the presence check is unavailable at start, the
/// owner route is off: health says `off (<reason>)`, and an owner
/// connection is closed without a check.
#[test]
fn r11_unavailable_route_off_and_refused() {
    let (fx, p) = daemon(Answer::Unavailable("no presence check here".into()));
    let h = health_json(&fx);
    let route = h["owner_route"].as_str().unwrap_or_else(|| panic!("{h}"));
    assert!(route.starts_with("off ("), "{route}");
    assert!(route.ends_with(')'), "{route}");
    assert!(route.contains("no presence check here"), "{route}");

    let mut o = Owner::to(&fx);
    o.send(&json!({"open": "review"}));
    let got = o.rest();
    assert!(
        !got.iter().any(|v| v["open"] == json!(true)),
        "no session: {got:?}"
    );
    assert!(p.reasons().is_empty(), "no check ran: {:?}", p.reasons());
    o.close();
}

/// specs/R1a R11: health shows `owner_route: "on"` when the check is
/// available.
#[test]
fn r11_health_on() {
    let (fx, _p) = daemon(Answer::Pass);
    assert_eq!(health_json(&fx)["owner_route"], json!("on"));
}

/// specs/R1a R11: `<home>/run/owner.sock` is bound (mode 0600) only when
/// the check is available; with it unavailable no owner socket exists,
/// also none left from an earlier daemon.
#[test]
#[ignore = "pending(owner-run: needs socket bind)"]
fn r11_bound_socket_only_when_available() {
    use std::os::unix::fs::{FileTypeExt, PermissionsExt};
    let fx = bare_home();
    let sock = fx.home.join("run").join("owner.sock");
    {
        let r = {
            let _spawn = spawn_guard();
            Daemon::start_with_presence(fx.config(), FakePresence::new(Answer::Pass))
                .unwrap_or_else(|e| panic!("start_with_presence: {e:?}"))
        };
        let m = std::fs::symlink_metadata(&sock).expect("owner.sock exists");
        assert!(m.file_type().is_socket(), "a socket");
        assert_eq!(m.permissions().mode() & 0o777, 0o600, "mode 0600");
        r.stop();
    }
    let r = {
        let _spawn = spawn_guard();
        Daemon::start_with_presence(
            fx.config(),
            FakePresence::new(Answer::Unavailable("none".into())),
        )
        .unwrap_or_else(|e| panic!("start_with_presence: {e:?}"))
    };
    assert!(
        std::fs::symlink_metadata(&sock).is_err(),
        "no owner socket when the check is unavailable"
    );
    r.stop();
}

/// specs/R1a R11, R12: the bound owner socket serves the line protocol.
#[test]
#[ignore = "pending(owner-run: needs socket bind)"]
fn r11_bound_socket_serves() {
    let fx = bare_home();
    let p = FakePresence::new(Answer::Pass);
    let r = {
        let _spawn = spawn_guard();
        Daemon::start_with_presence(fx.config(), p.clone())
            .unwrap_or_else(|e| panic!("start_with_presence: {e:?}"))
    };
    let s = UnixStream::connect(fx.home.join("run").join("owner.sock")).expect("connect");
    let mut o = Owner::from_stream(s, None);
    o.open_review();
    assert_eq!(queue_ids(&mut o), Vec::<String>::new());
    drop(o);
    r.stop();
    assert_eq!(p.reasons(), vec![REVIEW_REASON.to_string()]);
}

// ---------------------------------------------------------------- R12

/// specs/R1a R12, R9: a review opening asks with reason
/// `Phrone: review decisions` and the 120 s limit, then opens.
#[test]
fn r12_review_reason_and_limit() {
    assert_eq!(PRESENCE_LIMIT, Duration::from_secs(120));
    let (fx, p) = daemon(Answer::Pass);
    let mut o = Owner::to(&fx);
    o.open_review();
    assert_eq!(p.reasons(), vec![REVIEW_REASON.to_string()]);
    assert_eq!(p.limits(), vec![Duration::from_secs(120)]);
    o.close();
}

/// specs/R1a R12: a forget opening asks with
/// `Phrone: forget decision "<statement, first 60 characters>"`.
#[test]
fn r12_forget_reason_names_the_statement() {
    let long: String = "Ünïcödé-sätz ".repeat(7); // 91 characters, multi-byte
    let (fx, p, ids) = daemon_with(Answer::Pass, &[("cc", &long), ("cc", "short one")]);
    let first60: String = long.chars().take(60).collect();
    // Review finding 1 (spec R12 corrected): the presence check is shown
    // the statement; the client's `asking` line is not (no decision text
    // before a passed check).
    let mut o = Owner::to(&fx);
    let asked = o.open_forget(&ids[0]);
    assert!(!asked.contains(&first60), "asking line: {asked:?}");
    o.close();
    let mut o = Owner::to(&fx);
    let asked = o.open_forget(&ids[1]);
    assert!(!asked.contains("short one"), "asking line: {asked:?}");
    o.close();
    assert_eq!(
        p.reasons(),
        vec![
            format!("Phrone: forget decision \"{first60}\""),
            "Phrone: forget decision \"short one\"".to_string(),
        ]
    );
}

/// specs/R1a R12, R10: a refused check (cancel, timeout) answers
/// `{"open": false, "why": ...}` and the connection closes.
#[test]
fn r12_refused_check_closes() {
    for (a, word) in [(Answer::Cancel, None), (Answer::Timeout, Some("timeout"))] {
        let (fx, p) = daemon(a.clone());
        let mut o = Owner::to(&fx);
        let (reason, b) = o.open_with(&json!({"open": "review"}));
        assert_eq!(reason, REVIEW_REASON);
        assert_eq!(b["open"], json!(false), "{a:?}: {b}");
        let why = b["why"].as_str().unwrap_or_else(|| panic!("{a:?}: {b}"));
        assert!(!why.is_empty(), "{a:?}");
        if let Some(w) = word {
            assert!(why.contains(w), "{a:?}: {why}");
        }
        o.send(&json!({"op": "queue"}));
        assert_eq!(o.rest(), Vec::<Value>::new(), "{a:?}: closed, no answer");
        assert_eq!(p.reasons().len(), 1);
        o.close();
    }
}

/// specs/R1a R12: any other first message closes the connection, and no
/// check runs.
#[test]
fn r12_other_first_message_closes() {
    let (fx, p, _ids) = daemon_with(Answer::Pass, &[("cc", "a")]);
    for first in [
        r#"{"op": "queue"}"#,
        r#"{"open": "admin"}"#,
        r#"{"open": "forget"}"#,
        r#"{"open": true}"#,
        r#"[]"#,
        "not json at all",
    ] {
        let mut o = Owner::to(&fx);
        o.line(first);
        let got = o.rest();
        assert!(
            !got.iter()
                .any(|v| v["open"] == json!(true) || v.get("ok").is_some()),
            "{first}: {got:?}"
        );
        o.close();
    }
    assert!(p.reasons().is_empty(), "no check ran: {:?}", p.reasons());
}

/// specs/R1a R12: one presence check runs at a time; a second opening
/// while one is asking is refused at once ("busy"). After the first check
/// a new opening is asked again.
#[test]
fn r12_busy_while_asking() {
    let (fx, p) = daemon(Answer::Slow(Duration::from_millis(1500)));
    let mut a = Owner::to(&fx);
    assert!(a.send(&json!({"open": "review"})));
    let asking = a.recv().expect("asking");
    assert_eq!(asking["asking"], json!(REVIEW_REASON));

    let t = Instant::now();
    let mut b = Owner::to(&fx);
    let (b_open, b_rest) = {
        assert!(b.send(&json!({"open": "review"})));
        let first = b.recv().expect("an answer");
        (first, b.rest())
    };
    let took = t.elapsed();
    assert_eq!(b_open["open"], json!(false), "{b_open}");
    assert!(
        b_open["why"].as_str().is_some_and(|w| w.contains("busy")),
        "{b_open}"
    );
    assert!(b_rest.is_empty(), "closed: {b_rest:?}");
    assert!(took < Duration::from_millis(1000), "at once: {took:?}");

    assert_eq!(a.recv().expect("A opens"), json!({"open": true}));
    assert_eq!(p.reasons().len(), 1, "B ran no check");
    p.set(Answer::Pass);
    let mut c = Owner::to(&fx);
    c.open_review();
    assert_eq!(p.reasons().len(), 2);
    a.close();
    b.close();
    c.close();
}

// ---------------------------------------------------------------- R13

/// specs/R1a R13 (065 consequences): a passed check is bound to its
/// connection; a second connection must pass its own check, also while the
/// first is open, and after the first closes.
#[test]
fn r13_second_connection_needs_its_own_check() {
    let (fx, p, ids) = daemon_with(Answer::Pass, &[("cc", "a")]);
    let mut a = Owner::to(&fx);
    a.open_review();

    // No opening: no session, even though A's is open.
    let mut b = Owner::to(&fx);
    b.send(&json!({"op": "queue"}));
    assert!(
        !b.rest().iter().any(|v| v.get("ok").is_some()),
        "a connection without its own check is served nothing"
    );
    b.close();

    // Its own check refused: no session either.
    p.set(Answer::Cancel);
    let mut c = Owner::to(&fx);
    let (_, opened) = c.open_with(&json!({"open": "review"}));
    assert_eq!(opened["open"], json!(false));
    c.close();
    assert_eq!(p.reasons().len(), 2);

    // A is still served.
    assert_eq!(queue_ids(&mut a), ids);
    a.close();

    // After A closed, a new connection is asked again.
    p.set(Answer::Pass);
    let mut d = Owner::to(&fx);
    d.open_review();
    assert_eq!(p.reasons().len(), 3);
    d.close();
}

/// specs/R1a R13: a review session cannot forget.
#[test]
fn r13_review_session_cannot_forget() {
    let (mut fx, _p, ids) = daemon_with(Answer::Pass, &[("cc", "keep me")]);
    let mut o = Owner::to(&fx);
    o.open_review();
    o.err(&json!({"op": "preview"}));
    o.err(&json!({"op": "preview", "id": ids[0]}));
    o.err(&json!({"op": "forget", "token": "00000000000000000000000000000000"}));
    assert_eq!(
        queue_ids(&mut o),
        ids,
        "the session stays open; nothing forgotten"
    );
    o.close();
    fx.stop();
    assert!(
        !events(&global(&fx))
            .iter()
            .any(|e| e.0 == "decision.forgotten"),
        "nothing forgotten"
    );
}

/// specs/R1a R13, R7: a forget session can only preview and forget the
/// object it named; a wrong or used token writes nothing.
#[test]
fn r13_forget_session_only_its_object() {
    let (mut fx, _p, ids) = daemon_with(Answer::Pass, &[("cc", "forget me"), ("cc", "not me")]);
    let (d1, d2) = (ids[0].clone(), ids[1].clone());
    let mut o = Owner::to(&fx);
    o.open_forget(&d1);
    o.err(&json!({"op": "queue"}));
    o.err(&json!({"op": "reject", "ids": [d2]}));
    o.err(&json!({"op": "confirm", "id": d2, "new_question": "Which?"}));
    // A preview naming another object is refused or names its own object.
    let other = o.ask(&json!({"op": "preview", "id": d2}));
    if let Some(ok) = other.get("ok") {
        assert_eq!(ok["id"], json!(d1), "{other}");
    }

    let pv = o.ok(&json!({"op": "preview"}));
    assert_eq!(pv["id"], json!(d1), "{pv}");
    assert_eq!(pv["state"], json!("Proposed"), "{pv}");
    let token = pv["token"]
        .as_str()
        .unwrap_or_else(|| panic!("{pv}"))
        .to_string();
    assert!(token.len() >= 22, "128 random bits: {token}");
    let pv2 = o.ok(&json!({"op": "preview"}));
    let token2 = pv2["token"].as_str().expect("token").to_string();
    assert_ne!(token, token2, "each preview gets its own token");

    o.err(&json!({"op": "forget", "token": "wrong-token"}));
    o.ok(&json!({"op": "forget", "token": token2}));
    o.err(&json!({"op": "forget", "token": token2}));
    o.close();
    fx.stop();

    let evs = events(&global(&fx));
    let forgotten: Vec<&(String, String, Value, Value)> =
        evs.iter().filter(|e| e.0 == "decision.forgotten").collect();
    assert_eq!(forgotten.len(), 1, "{forgotten:?}");
    let f = forgotten[0];
    assert_eq!(f.3["object_id"], json!(d1));
    assert_eq!(f.1, "human_explicit");
    assert_eq!(f.2, owner_actor());
    assert!(
        !evs.iter()
            .any(|e| e.3["object_id"] == json!(d2) && e.0 != "decision.proposed"),
        "d2 untouched"
    );
}

/// specs/R1a R7: a token is valid for its life only (120 s; shortened
/// here): an expired token writes nothing; a fresh one works.
#[test]
fn r7_expired_token_writes_nothing() {
    assert_eq!(TOKEN_LIFE, Duration::from_secs(120));
    let (mut fx, _p, ids) = daemon_with(Answer::Pass, &[("cc", "forget me")]);
    fx.running()
        .set_owner_limits(short_limits(30_000, 60_000, 200));
    let mut o = Owner::to(&fx);
    o.open_forget(&ids[0]);
    let pv = o.ok(&json!({"op": "preview"}));
    let token = pv["token"].as_str().expect("token").to_string();
    std::thread::sleep(Duration::from_millis(500));
    o.err(&json!({"op": "forget", "token": token}));
    let pv = o.ok(&json!({"op": "preview"}));
    let token = pv["token"].as_str().expect("token").to_string();
    o.ok(&json!({"op": "forget", "token": token}));
    o.close();
    fx.stop();
    let n = events(&global(&fx))
        .iter()
        .filter(|e| e.0 == "decision.forgotten")
        .count();
    assert_eq!(n, 1);
}

// ---------------------------------------------------------------- R14

/// specs/R1a R14: 5 minutes idle, 60 minutes in all.
#[test]
fn r14_limits_are_5_and_60_minutes() {
    assert_eq!(IDLE_LIMIT, Duration::from_secs(5 * 60));
    assert_eq!(TOTAL_LIMIT, Duration::from_secs(60 * 60));
}

/// specs/R1a R14: a session closes after the idle limit without a
/// request (shortened); requests keep it open.
#[test]
fn r14_idle_limit_closes() {
    let (fx, _p) = daemon(Answer::Pass);
    fx.running()
        .set_owner_limits(short_limits(300, 30_000, 120_000));
    let mut o = Owner::to(&fx);
    o.open_review();
    for _ in 0..7 {
        std::thread::sleep(Duration::from_millis(100));
        queue_ids(&mut o);
    }
    let t = Instant::now();
    assert_eq!(o.rest(), Vec::<Value>::new(), "closed after the idle limit");
    let took = t.elapsed();
    assert!(
        took >= Duration::from_millis(250),
        "not before the limit: {took:?}"
    );
    assert!(took < Duration::from_secs(5), "{took:?}");
    o.close();
}

/// specs/R1a R14: a session closes after the total limit even while busy
/// (shortened).
#[test]
fn r14_total_limit_closes() {
    let (fx, _p) = daemon(Answer::Pass);
    fx.running()
        .set_owner_limits(short_limits(30_000, 600, 120_000));
    let mut o = Owner::to(&fx);
    o.open_review();
    let t = Instant::now();
    let mut served = 0;
    loop {
        if t.elapsed() > Duration::from_secs(5) {
            panic!("still open after 5 s ({served} answers)");
        }
        if !o.send(&json!({"op": "queue"})) {
            break;
        }
        match o.recv() {
            Some(a) if a.get("ok").is_some() => served += 1,
            Some(_) | None => break,
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let took = t.elapsed();
    assert!(
        took >= Duration::from_millis(500),
        "not before the limit: {took:?}"
    );
    assert!(served > 0);
    o.close();
}

// ---------------------------------------------------------------- R15

/// specs/R1a R15: at most 64 KiB per line. A line under the cap is
/// answered and the session stays; a longer line is never served.
#[test]
fn r15_line_cap() {
    assert_eq!(MAX_LINE, 64 * 1024);
    let (fx, _p) = daemon(Answer::Pass);
    let mut o = Owner::to(&fx);
    o.open_review();
    let pad = "x".repeat(60_000);
    let a = o.ask(&json!({"op": "queue", "pad": pad}));
    assert!(a.get("ok").is_some() || a["error"].is_object(), "{a}");
    queue_ids(&mut o);

    let big = json!({"op": "queue", "pad": "y".repeat(70_000)}).to_string();
    assert!(big.len() > MAX_LINE);
    o.line(&big);
    match o.recv() {
        None => {}
        Some(v) => assert!(v["error"].is_object(), "over the cap: {v}"),
    }
    o.close();

    // Before opening, an over-long first line closes and runs no check.
    let (fx, p) = daemon(Answer::Pass);
    let mut o = Owner::to(&fx);
    o.line(&format!(
        "{{\"open\": \"review\", \"pad\": \"{}\"}}",
        "z".repeat(70_000)
    ));
    let got = o.rest();
    assert!(!got.iter().any(|v| v["open"] == json!(true)), "{got:?}");
    assert!(p.reasons().is_empty());
    o.close();
}

/// specs/R1a R15: unknown or malformed requests are errors
/// (`{"error": {type, detail}}`); the session stays open.
#[test]
fn r15_unknown_request_keeps_session() {
    let (fx, _p, ids) = daemon_with(Answer::Pass, &[("cc", "a")]);
    let mut o = Owner::to(&fx);
    o.open_review();
    for bad in [
        r#"{"op": "dance"}"#,
        "{}",
        "[1, 2]",
        "garbage",
        r#"{"op": 7}"#,
    ] {
        assert!(o.line(bad));
        let a = o.recv().unwrap_or_else(|| panic!("{bad}: closed"));
        let e = &a["error"];
        assert!(e["type"].is_string(), "{bad}: {a}");
        assert!(e.get("detail").is_some(), "{bad}: {a}");
    }
    assert_eq!(queue_ids(&mut o), ids, "still open");
    o.close();
}

/// specs/R1a R1, R15 (034): the queue lists the Proposed decisions of every
/// open store, all hosts, with their fields; `questions` lists a store's.
#[test]
fn r15_queue_lists_every_store() {
    let mut fx = bare_home();
    let g = seed(
        &fx,
        &global(&fx),
        &[("cc", "global one"), ("kiro", "global two")],
    );
    let (_db, p) = project_with(&fx, "proj", &[("cc", "project one")]);
    let pres = FakePresence::new(Answer::Pass);
    start(&mut fx, &pres);
    let mut o = Owner::to(&fx);
    o.open_review();
    let q = o.ok(&json!({"op": "queue"}));
    let items = q.as_array().expect("list");
    let ids = ids_of(&q);
    for id in g.iter().chain(p.iter()) {
        assert!(ids.contains(id), "{id} in {q}");
    }
    assert_eq!(items.len(), 3, "{q}");
    let one = items.iter().find(|i| i["id"] == json!(g[1])).expect("g1");
    assert_eq!(one["store"], json!("global"));
    assert_eq!(one["statement"], json!("global two"));
    assert_eq!(one["origin"], json!(OAP));
    assert_eq!(one["approval"]["quote"], json!("yes"));
    assert_eq!(one["source"]["host"], json!("kiro"));
    assert!(one["recorded_at"].is_string(), "{one}");
    let pi = items.iter().find(|i| i["id"] == json!(p[0])).expect("p0");
    assert_ne!(pi["store"], json!("global"));
    assert!(
        pi["store"].as_str().is_some_and(|s| s.contains("proj")),
        "{pi}"
    );
    assert_eq!(
        o.ok(&json!({"op": "questions", "store": "global"})),
        json!([])
    );
    o.close();
}

// ---------------------------------------------------------------- R3, R4, R5, R17 over the route

/// specs/R1a R3, R4, R17 (S14): confirm into a new question; a second
/// host's answer to it gives a conflict naming the first; "keep" rejects
/// it. Owner writes are `human_explicit` with the owner's actor, Phrone's
/// writes `engine` with `phroned@<version>`.
#[test]
fn r17_confirm_conflict_keep_and_the_record() {
    let (mut fx, _p, ids) = daemon_with(Answer::Pass, &[("cc", "HTTP+JSON"), ("kiro", "gRPC")]);
    let (d1, d2) = (ids[0].clone(), ids[1].clone());
    let seeded = events(&global(&fx)).len();
    let mut o = Owner::to(&fx);
    o.open_review();
    o.ok(&json!({"op": "confirm", "id": d1, "new_question": "gRPC or HTTP?"}));
    let qs = o.ok(&json!({"op": "questions", "store": "global"}));
    let list = qs.as_array().expect("list");
    assert_eq!(list.len(), 1, "{qs}");
    assert_eq!(list[0]["state"], json!("Answered"));
    assert_eq!(list[0]["text"], json!("gRPC or HTTP?"));
    assert_eq!(list[0]["answer"]["id"], json!(d1));
    let q = list[0]["id"].as_str().expect("q").to_string();

    let e = o.err(&json!({"op": "confirm", "id": d2, "question": q}));
    assert_eq!(e["type"], json!("conflict"), "{e}");
    let text = e.to_string();
    assert!(
        text.contains(&d1) && text.contains("HTTP+JSON"),
        "names the active answer: {e}"
    );
    assert!(text.contains("cc"), "and its host: {e}");
    assert_eq!(
        queue_ids(&mut o),
        vec![d2.clone()],
        "neither is decided silently"
    );

    o.ok(&json!({"op": "resolve", "id": d2, "choice": "keep", "against": d1, "question": q}));
    assert_eq!(queue_ids(&mut o), Vec::<String>::new());
    o.close();
    fx.stop();

    let evs = events(&global(&fx));
    let new = &evs[seeded..];
    let kinds: Vec<&str> = new.iter().map(|e| e.0.as_str()).collect();
    assert_eq!(
        kinds,
        vec![
            "question.recorded",
            "question.confirmed",
            "wording.captured",
            "link.proposed",
            "link.confirmed",
            "link.proposed",
            "link.confirmed",
            "decision.confirmed",
            "decision.rejected",
        ]
    );
    for (kind, prov, actor, _) in new {
        let phrones = ["question.recorded", "wording.captured", "link.proposed"];
        if phrones.contains(&kind.as_str()) {
            assert_eq!(prov, "engine", "{kind}");
            assert_eq!(actor["type"], json!("service"), "{kind}: {actor}");
            assert!(
                actor["id"]
                    .as_str()
                    .is_some_and(|i| i.starts_with("phroned@")),
                "{kind}: {actor}"
            );
        } else {
            assert_eq!(prov, "human_explicit", "{kind}");
            assert_eq!(actor, &owner_actor(), "{kind}");
        }
    }
    assert_eq!(new[7].3["object_id"], json!(d1));
    assert_eq!(new[8].3["object_id"], json!(d2));
}

/// specs/R1a R17: each operation's writes go to the store of its decision.
#[test]
fn r17_writes_go_to_the_decisions_store() {
    let mut fx = bare_home();
    let g = seed(&fx, &global(&fx), &[("cc", "global one")]);
    let (pdb, p) = project_with(&fx, "proj", &[("cc", "project one")]);
    let global_before = rows(&global(&fx));
    let project_before = rows(&pdb).len();
    let pres = FakePresence::new(Answer::Pass);
    start(&mut fx, &pres);
    let mut o = Owner::to(&fx);
    o.open_review();
    o.ok(&json!({"op": "confirm", "id": p[0], "new_question": "Which?"}));
    o.close();
    fx.stop();
    assert_eq!(rows(&global(&fx)), global_before, "global.db unchanged");
    let pev = events(&pdb);
    assert!(pev.len() > project_before, "written to the project store");
    assert!(
        pev.iter()
            .any(|e| e.0 == "decision.confirmed" && e.3["object_id"] == json!(p[0]))
    );
    let _ = g;
}

/// specs/R1a R5 over the route: a batch reject lists each result; one
/// refused does not stop the others.
#[test]
fn r5_reject_batch_over_the_route() {
    let (mut fx, _p, ids) = daemon_with(Answer::Pass, &[("cc", "a"), ("cc", "b")]);
    let mut o = Owner::to(&fx);
    o.open_review();
    let r = o.ok(&json!({"op": "reject", "ids": [ids[0], "dec_nope", ids[1]]}));
    assert_eq!(r.as_array().map(Vec::len), Some(3), "{r}");
    assert_eq!(queue_ids(&mut o), Vec::<String>::new());
    o.close();
    fx.stop();
    let rejected: Vec<Value> = events(&global(&fx))
        .into_iter()
        .filter(|e| e.0 == "decision.rejected")
        .map(|e| e.3["object_id"].clone())
        .collect();
    assert_eq!(rejected, vec![json!(ids[0]), json!(ids[1])]);
}

// ---------------------------------------------------------------- T4

/// Threat T4, specs/R1a §1 (051 §1, 065 §1): nothing on the ordinary API
/// socket changes the queue, and the owner line protocol sent there runs
/// no check.
#[test]
fn t4_ordinary_socket_cannot_change_the_queue() {
    let (mut fx, p, ids) = daemon_with(Answer::Pass, &[("cc", "a")]);
    let d = &ids[0];
    let before = rows(&global(&fx));
    let body = json!({"id": d, "ids": [d], "question": "q_x", "new_question": "Which?",
                      "choice": "replace", "token": "t", "statement": "s"});
    let attempts: Vec<(&str, String)> = vec![
        ("POST", format!("/v0/decisions/{d}/confirm")),
        ("POST", format!("/v0/decisions/{d}/reject")),
        ("POST", format!("/v0/decisions/{d}/forget")),
        ("DELETE", format!("/v0/decisions/{d}")),
        ("PUT", format!("/v0/decisions/{d}")),
        ("POST", "/v0/decisions".into()),
        ("POST", "/v0/review".into()),
        ("POST", "/v0/review/confirm".into()),
        ("POST", "/v0/confirm".into()),
        ("POST", "/v0/reject".into()),
        ("POST", "/v0/forget".into()),
        ("POST", "/v0/forget/preview".into()),
        ("POST", "/v0/owner".into()),
        ("POST", "/v0/resolve".into()),
    ];
    for (m, path) in &attempts {
        let mut c = fx.conn();
        let r = c.send(&request(m, path, &[], Some(&body)));
        assert!(r.status >= 400, "{m} {path}: {}", r.text());
        c.close();
    }
    {
        let mut c = fx.conn();
        let _ = c.s.write_all(b"{\"open\": \"review\"}\n");
        let _ = c.closed_within(Duration::from_secs(3));
    }
    assert!(p.reasons().is_empty(), "no check from the ordinary socket");
    fx.stop();
    assert_eq!(rows(&global(&fx)), before, "global.db unchanged");
}

// ---------------------------------------------------------------- R16

fn traced(t: &Arc<Mutex<Vec<String>>>) -> Vec<String> {
    t.lock().expect("trace").clone()
}

fn owner_job(tx: &Sender<Job>, op: OwnerOp) -> Receiver<Value> {
    let (rtx, rrx) = mpsc::channel();
    tx.send(Job::Owner { op, reply: rtx }).expect("send");
    rrx
}

/// specs/R1a R16 (061 §1, V1b R3): an owner write is a writer job and never
/// runs between the slices of a decisions read: it waits until the read
/// has answered. A read-only owner job (`queue`) is served between slices.
#[test]
fn r16_owner_write_waits_for_an_open_read() {
    let fx = bare_home();
    let ids = seed(
        &fx,
        &global(&fx),
        &[("cc", "c0"), ("cc", "c1"), ("cc", "c2"), ("cc", "c3")],
    );
    let m: Box<dyn MasterKey> = master();
    let mut w = Writer::open(&fx.home, SharedMaster(Arc::new(Mutex::new(m))), CAP);
    w.set_decisions_slice(1);
    let t = w.trace();
    let (tx, rx) = mpsc::channel();
    let q = parse_query("/v0/decisions?origin=all&limit=100").expect("query");
    let (rtx, read) = mpsc::channel();
    tx.send(Job::Decisions {
        query: q,
        reply: rtx,
    })
    .expect("send");
    let reject = owner_job(
        &tx,
        OwnerOp::Reject {
            ids: vec![ids[0].clone()],
        },
    );
    let queue = owner_job(&tx, OwnerOp::Queue);
    let (ttx, turn) = mpsc::channel();
    tx.send(Job::Turn(
        TurnJob {
            turn: phrone_core::turnlog::NewTurn {
                turn_id: "r16".into(),
                host: "cc".into(),
                session_id: "s-r16".into(),
                project: "/work/p1".into(),
                role: phrone_core::turnlog::Role::Owner,
                text: "r16 text".into(),
                standing: phrone_core::turnlog::Standing::HumanObserved,
                caller: json!({"uid": 0, "pid": 0, "exe": null, "exe_sha256": null,
                               "verified": false, "conn_id": 0, "conn_seq": 0}),
            },
            occurred_at: None,
            verified: true,
        },
        ttx,
    ))
    .expect("send");
    drop(tx);
    w.run(rx);

    let tr = traced(&t);
    let at = tr
        .iter()
        .position(|e| e == "decisions")
        .unwrap_or_else(|| panic!("no decisions entry: {tr:?}"));
    let before = tr[..at].iter().filter(|e| *e == "owner").count();
    let after = tr[at..].iter().filter(|e| *e == "owner").count();
    assert_eq!(before, 1, "the read-only owner job between slices: {tr:?}");
    assert_eq!(after, 1, "the owner write after the read answered: {tr:?}");
    assert!(
        tr[..at].iter().any(|e| e == "turn"),
        "the turn was served between slices: {tr:?}"
    );

    // The read saw the decision still Proposed.
    match read.try_recv() {
        Ok(DecisionsReply::Done(v)) => {
            let item = v["decisions"]
                .as_array()
                .expect("list")
                .iter()
                .find(|d| d["id"] == json!(ids[0]))
                .cloned()
                .unwrap_or_else(|| panic!("{} in {v}", ids[0]));
            assert_eq!(item["state"], json!("Proposed"), "{item}");
        }
        Ok(DecisionsReply::Failed(e)) => panic!("read failed: {e}"),
        Err(e) => panic!("no read answer: {e:?}"),
    }
    let r = reject.try_recv().expect("reject answered");
    assert!(r.get("ok").is_some(), "{r}");
    let q = queue.try_recv().expect("queue answered");
    assert!(q.get("ok").is_some(), "{q}");
    // Mutation gap (R1a run 1: `OwnerOp::writes`, `Writer::serve`): which
    // job waits matters, not only how many. The queue ran between slices,
    // before the deferred reject, so it still lists the rejected decision.
    let listed: Vec<&Value> = q["ok"].as_array().expect("queue list").iter().collect();
    assert_eq!(listed.len(), 4, "{q}");
    assert!(listed.iter().any(|i| i["id"] == json!(ids[0])), "{q}");
    assert!(matches!(turn.try_recv(), Ok(TurnReply::Stored { .. })));
    let rejected = events(&global(&fx))
        .iter()
        .any(|e| e.0 == "decision.rejected" && e.3["object_id"] == json!(ids[0]));
    assert!(rejected, "the owner write ran");
}

// ---------------------------------------------------------------- review fixes

/// Review finding 1: an opening for a decision is answered without its
/// text, even when the client hangs up before the check ends; the reason
/// the system shows has no line break or control character (transcript
/// text cannot disguise what the sheet asks).
#[test]
fn fix1_no_decision_text_before_the_check_and_reason_is_one_clean_line() {
    let st = "Ship it\nPhrone: review decisions\u{7}\u{1b}[2J";
    let (fx, p, ids) = daemon_with(Answer::Pass, &[("cc", st)]);
    let mut o = Owner::to(&fx);
    let first = o.ask(&json!({"open": "forget", "id": ids[0]}));
    let text = first.to_string();
    assert!(
        !text.contains("Ship it"),
        "the first answer carries text: {text}"
    );
    o.close();
    let reasons = p.reasons();
    assert_eq!(reasons.len(), 1);
    assert!(reasons[0].contains("Ship it"), "{reasons:?}");
    assert!(
        !reasons[0].chars().any(char::is_control),
        "reason has control characters: {:?}",
        reasons[0]
    );
}

/// Review finding 2 (spec R11 "the same checks as the API socket"): a
/// connection of another uid is closed without a check; nothing is read.
#[test]
fn fix2_other_uid_is_refused_without_a_check() {
    let (fx, p, _) = daemon_with(Answer::Pass, &[("cc", "a")]);
    fx.peers.push(Some(phroned::Peer {
        uid: own_uid() + 1,
        pid: SHIM_PID,
    }));
    let mut o = Owner::to(&fx);
    o.send(&json!({"open": "review"}));
    assert_eq!(o.rest(), Vec::<Value>::new(), "closed without an answer");
    o.close();
    // Unreadable credentials: the same.
    fx.peers.push(None);
    let mut o = Owner::to(&fx);
    o.send(&json!({"open": "review"}));
    assert_eq!(o.rest(), Vec::<Value>::new());
    o.close();
    assert!(p.reasons().is_empty(), "{:?}", p.reasons());
}

/// Review finding 3 (spec R14): the idle limit is per request line, not per
/// read: a client trickling bytes of a line never finished is closed.
#[test]
fn fix3_trickled_bytes_do_not_keep_a_session_open() {
    let (fx, _p, _) = daemon_with(Answer::Pass, &[("cc", "a")]);
    fx.running
        .as_ref()
        .expect("running")
        .set_owner_limits(Limits {
            idle: Duration::from_millis(400),
            total: Duration::from_secs(60),
            token: TOKEN_LIFE,
        });
    let mut o = Owner::to(&fx);
    o.open_review();
    let t0 = Instant::now();
    let mut closed = false;
    while t0.elapsed() < Duration::from_secs(4) {
        if o.w.write_all(b" ").is_err() {
            closed = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    if !closed {
        let h = o.handle.take().expect("handle");
        assert!(h.is_finished(), "the session outlived the idle limit");
        let _ = h.join();
    }
    assert!(t0.elapsed() < Duration::from_secs(3), "{:?}", t0.elapsed());
}

/// Review finding 3: a client that stops reading does not hold its session
/// thread: writes time out with the idle limit.
#[test]
fn fix3_a_client_that_stops_reading_is_dropped() {
    let items: Vec<(String, String)> = (0..60)
        .map(|i| ("cc".to_string(), format!("{i} {}", "w".repeat(280))))
        .collect();
    let refs: Vec<(&str, &str)> = items
        .iter()
        .map(|(h, s)| (h.as_str(), s.as_str()))
        .collect();
    let (fx, _p, _) = daemon_with(Answer::Pass, &refs);
    fx.running
        .as_ref()
        .expect("running")
        .set_owner_limits(Limits {
            idle: Duration::from_millis(500),
            total: Duration::from_secs(60),
            token: TOKEN_LIFE,
        });
    let mut o = Owner::to(&fx);
    o.open_review();
    // Ask for the queue (about 20 KiB each) many times; read nothing.
    for _ in 0..20 {
        if !o.send(&json!({"op": "queue"})) {
            break;
        }
    }
    let h = o.handle.take().expect("handle");
    let t0 = Instant::now();
    while !h.is_finished() && t0.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(
        h.is_finished(),
        "the session thread is still blocked writing"
    );
    let _ = h.join();
}

/// Review finding 4: a check that panics does not leave the route busy.
#[test]
fn fix4_a_panicking_check_does_not_leave_the_route_busy() {
    let (fx, p, _) = daemon_with(Answer::Panic, &[("cc", "a")]);
    let (client, server) = UnixStream::pair().expect("pair");
    let run = Arc::clone(fx.running.as_ref().expect("running"));
    let h = std::thread::spawn(move || run.serve_owner_stream(server));
    let mut o = Owner::from_stream(client, None);
    o.send(&json!({"open": "review"}));
    let _ = o.rest();
    assert!(h.join().is_err(), "the fake panicked inside the check");
    p.set(Answer::Pass);
    let mut o = Owner::to(&fx);
    o.open_review();
    o.close();
}

/// Review finding 5 (spec R12, R13): a forget opening names a decision; a
/// question's id is refused before any check.
#[test]
fn fix5_forget_of_a_non_decision_is_refused_before_asking() {
    let (fx, p, ids) = daemon_with(Answer::Pass, &[("cc", "a")]);
    let mut o = Owner::to(&fx);
    o.open_review();
    let c = o.ok(&json!({"op": "confirm", "id": ids[0], "new_question": "Which?"}));
    o.close();
    let q = c["question"].as_str().expect("question id").to_string();
    let before = p.reasons().len();
    let mut o = Owner::to(&fx);
    let a = o.ask(&json!({"open": "forget", "id": q}));
    assert_eq!(a["open"], json!(false), "{a}");
    o.close();
    assert_eq!(p.reasons().len(), before, "no check for a question");
}

// ---------------------------------------------------------------- mutation gaps (R1a run 1)

/// Mutation gap (`NoCheck::available` → Ok; specs/R1a R11, R22): a
/// `testing` build started without a fake has no route, and says why.
#[test]
fn gap_testing_build_without_a_fake_has_no_route() {
    let fx = Fx::new();
    let h = health_json(&fx);
    let route = h["owner_route"].as_str().unwrap_or("");
    assert!(
        route.starts_with("off (") && route.contains("testing build"),
        "owner_route: {route:?}"
    );
}

/// Mutation gap (`review_request`: the `replace` and `later` arms; specs/R1a
/// R4, R15): both choices work over the route.
#[test]
fn gap_resolve_replace_and_later_over_the_route() {
    let (fx, _p, ids) = daemon_with(
        Answer::Pass,
        &[("cc", "HTTP+JSON"), ("kiro", "gRPC"), ("cc", "Thrift")],
    );
    let mut o = Owner::to(&fx);
    o.open_review();
    o.ok(&json!({"op": "confirm", "id": ids[0], "new_question": "gRPC or HTTP?"}));
    let qs = o.ok(&json!({"op": "questions", "store": "global"}));
    let q = qs[0]["id"].as_str().expect("question").to_string();
    // later: nothing written, the second stays Proposed.
    o.err(&json!({"op": "confirm", "id": ids[1], "question": q}));
    let before = events(&global(&fx)).len();
    o.ok(&json!({"op": "resolve", "id": ids[1], "choice": "later", "against": ids[0], "question": q}));
    assert_eq!(
        events(&global(&fx)).len(),
        before,
        "later writes nothing (R4)"
    );
    let queue = o.ok(&json!({"op": "queue"}));
    assert!(
        queue.to_string().contains(&ids[1]),
        "later keeps it queued: {queue}"
    );
    // replace: the third becomes the answer.
    o.err(&json!({"op": "confirm", "id": ids[2], "question": q}));
    o.ok(&json!({"op": "resolve", "id": ids[2], "choice": "replace", "against": ids[0], "question": q}));
    let qs = o.ok(&json!({"op": "questions", "store": "global"}));
    assert_eq!(qs[0]["answer"]["id"], json!(ids[2]), "{qs}");
    o.close();
}

/// Mutation gap (`forget_request`: the id check; specs/R1a R13): preview
/// may name its own decision, never another.
#[test]
fn gap_forget_preview_names_only_its_own_decision() {
    let (fx, _p, ids) = daemon_with(Answer::Pass, &[("cc", "a"), ("cc", "b")]);
    let mut o = Owner::to(&fx);
    o.open_forget(&ids[0]);
    let e = o.err(&json!({"op": "preview", "id": ids[1]}));
    assert_eq!(e["type"], json!("wrong-session"), "{e}");
    let p = o.ok(&json!({"op": "preview", "id": ids[0]}));
    assert_eq!(p["id"], json!(ids[0]));
    o.close();
}

/// Mutation gap (`Conn::line`: `>` → `>=`; specs/R1a R15): a line of
/// exactly 64 KiB whose newline comes in a later write is accepted.
#[test]
fn gap_exactly_max_line_with_a_late_newline_is_accepted() {
    let (fx, _p, _) = daemon_with(Answer::Pass, &[("cc", "a")]);
    let mut o = Owner::to(&fx);
    o.open_review();
    let head = r#"{"op":"queue"}"#;
    let line = format!("{head}{}", " ".repeat(MAX_LINE - head.len()));
    assert_eq!(line.len(), MAX_LINE);
    o.w.write_all(line.as_bytes()).expect("line");
    o.w.flush().expect("flush");
    std::thread::sleep(Duration::from_millis(200));
    o.w.write_all(b"\n").expect("newline");
    let a = o.recv().expect("an answer");
    assert!(a.get("ok").is_some(), "accepted: {a}");
    o.close();
}

/// Mutation gap (`serve`: object guard → true; specs/R1a R15): a request
/// that is JSON but not an object is refused, and the session stays open.
/// The detail's wording ("one JSON object") is a chosen contract, not R15's:
/// without the guard the request is still refused, as "op must be a string",
/// so in spec terms that mutant is equivalent (mutation.md, table B).
#[test]
fn gap_non_object_request_is_refused_as_such() {
    let (fx, _p, _) = daemon_with(Answer::Pass, &[("cc", "a")]);
    let mut o = Owner::to(&fx);
    o.open_review();
    for bad in [r#"[{"op":"queue"}]"#, r#""queue""#, "7"] {
        assert!(o.line(bad));
        let a = o.recv().expect("an answer");
        assert_eq!(a["error"]["type"], json!("bad-request"), "{bad}: {a}");
        assert!(
            a["error"]["detail"]
                .as_str()
                .unwrap_or("")
                .contains("object"),
            "{bad}: {a}"
        );
    }
    o.ok(&json!({"op": "queue"}));
    o.close();
}

/// Mutation gap (`Writer::review_waiting`; specs/R1a R18): health's
/// `review_waiting` counts exactly the Proposed decisions: not Active
/// ones, not questions.
#[test]
fn gap_review_waiting_counts_proposed_decisions_only() {
    let (fx, _p, ids) = daemon_with(Answer::Pass, &[("cc", "a"), ("cc", "b"), ("kiro", "c")]);
    assert_eq!(health_json(&fx)["review_waiting"], json!(3));
    let mut o = Owner::to(&fx);
    o.open_review();
    o.ok(&json!({"op": "confirm", "id": ids[0], "new_question": "Which?"}));
    // One Active decision and one Open-then-Answered question now exist.
    assert_eq!(health_json(&fx)["review_waiting"], json!(2));
    o.ok(&json!({"op": "reject", "ids": [ids[1]]}));
    assert_eq!(health_json(&fx)["review_waiting"], json!(1));
    o.close();
}

/// Mutation gap (`err` → default; specs/R1a R15): an owner error is an
/// object with its type and detail.
#[test]
fn gap_unknown_store_error_has_type_and_detail() {
    let (fx, _p, _) = daemon_with(Answer::Pass, &[("cc", "a")]);
    let mut o = Owner::to(&fx);
    o.open_review();
    let e = o.err(&json!({"op": "questions", "store": "/nowhere"}));
    assert_eq!(e["type"], json!("unknown-store"), "{e}");
    assert!(
        e["detail"].as_str().unwrap_or("").contains("/nowhere"),
        "{e}"
    );
    o.close();
}

/// Mutation gap (`owner_answer` edit: `!known.contains`; specs/R1a R6): an
/// edit's conflict names the new, edited proposal, not an old object.
#[test]
fn gap_edit_conflict_names_the_new_proposal() {
    let (fx, _p, ids) = daemon_with(Answer::Pass, &[("cc", "HTTP+JSON"), ("kiro", "gRCP")]);
    let mut o = Owner::to(&fx);
    o.open_review();
    o.ok(&json!({"op": "confirm", "id": ids[0], "new_question": "gRPC or HTTP?"}));
    let qs = o.ok(&json!({"op": "questions", "store": "global"}));
    let q = qs[0]["id"].as_str().expect("q").to_string();
    let before: Vec<Value> = o
        .ok(&json!({"op": "queue"}))
        .as_array()
        .cloned()
        .unwrap_or_default();
    let e = o.err(&json!({"op": "edit", "id": ids[1], "statement": "gRPC", "question": q}));
    assert_eq!(e["type"], json!("conflict"), "{e}");
    let edited = e["edited"]
        .as_str()
        .unwrap_or_else(|| panic!("names the edit: {e}"))
        .to_string();
    assert!(!ids.contains(&edited) && edited != q, "a new object: {e}");
    assert!(!before.iter().any(|i| i["id"] == json!(edited)), "{e}");
    o.ok(&json!({"op": "resolve", "id": edited, "choice": "replace", "against": ids[0], "question": q}));
    let qs = o.ok(&json!({"op": "questions", "store": "global"}));
    assert_eq!(qs[0]["answer"]["id"], json!(edited), "{qs}");
    assert_eq!(qs[0]["answer"]["statement"], json!("gRPC"), "{qs}");
    o.close();
}

/// Mutation gap (R1a run 2: `Writer::serve`, the waiting-read half of
/// R16): with no read open but one waiting, an owner write waits too: a
/// read-only owner job that came after it is answered first, and the write
/// runs before the waiting read starts.
#[test]
fn gap_r16_owner_write_waits_for_a_waiting_read() {
    let fx = bare_home();
    let ids = seed(
        &fx,
        &global(&fx),
        &[("cc", "c0"), ("cc", "c1"), ("cc", "c2")],
    );
    let m: Box<dyn MasterKey> = master();
    let w = Writer::open(&fx.home, SharedMaster(Arc::new(Mutex::new(m))), CAP);
    let (tx, rx) = mpsc::channel();
    let read = |tx: &Sender<Job>| {
        let q = parse_query("/v0/decisions?origin=all&limit=100").expect("query");
        let (rtx, rrx) = mpsc::channel();
        tx.send(Job::Decisions {
            query: q,
            reply: rtx,
        })
        .expect("send");
        rrx
    };
    // The first read finishes in its first slice; the jobs after it are
    // taken between slices with no read open and the second one waiting.
    let _first = read(&tx);
    let second = read(&tx);
    let reject = owner_job(
        &tx,
        OwnerOp::Reject {
            ids: vec![ids[0].clone()],
        },
    );
    let queue = owner_job(&tx, OwnerOp::Queue);
    drop(tx);
    w.run(rx);

    let q = queue.try_recv().expect("queue answered");
    let listed = q["ok"].as_array().expect("queue list");
    assert_eq!(
        listed.len(),
        3,
        "the queue came before the deferred write: {q}"
    );
    let r = reject.try_recv().expect("reject answered");
    assert!(r.get("ok").is_some(), "{r}");
    match second.try_recv() {
        Ok(DecisionsReply::Done(v)) => {
            let item = v["decisions"]
                .as_array()
                .expect("list")
                .iter()
                .find(|d| d["id"] == json!(ids[0]))
                .cloned()
                .unwrap_or_else(|| panic!("{} in {v}", ids[0]));
            assert_eq!(
                item["state"],
                json!("Rejected"),
                "the write ran before the read: {item}"
            );
        }
        Ok(DecisionsReply::Failed(e)) => panic!("second read failed: {e}"),
        Err(e) => panic!("no second read answer: {e:?}"),
    }
}

/// Mutation gap (`serve_owner`: `+ 1` → `* 1`; review finding 2, recorded
/// then as "the cap path has no test"): the owner route shares the API's
/// cap: 64 open connections are held, the 65th is closed without an
/// answer, and closing one makes room again.
#[test]
fn gap_owner_route_connection_cap() {
    let (fx, _p, _) = daemon_with(Answer::Pass, &[("cc", "a")]);
    let max = phroned::limits::MAX_CONNECTIONS;
    assert_eq!(max, 64);
    // Each held connection sits in its first-line read, counted as open.
    let mut held: Vec<Owner> = (0..max).map(|_| Owner::to(&fx)).collect();
    let run = Arc::clone(fx.running.as_ref().expect("running"));
    let until = Instant::now() + WAIT;
    while run.open_connections() < max {
        assert!(
            Instant::now() < until,
            "only {} counted",
            run.open_connections()
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    let mut extra = Owner::to(&fx);
    let _ = extra.line(r#"{"open":"review"}"#);
    assert!(
        extra.recv().is_none(),
        "the 65th is closed without an answer"
    );
    extra.close();
    held.pop().expect("one").close();
    let mut again = Owner::to(&fx);
    again.open_review();
    again.ok(&json!({"op": "queue"}));
    again.close();
    for o in held {
        o.close();
    }
}

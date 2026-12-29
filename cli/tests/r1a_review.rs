//! specs/R1a R18–R20 (decision 065 §1, §3 and consequences): `phrone
//! review` and `phrone forget`, driven with scripted input against an
//! in-process daemon whose presence check is the FAKE of
//! `phroned::owner::testing` (R22).
//!
//! Written by the test author from the spec only (tests first, tier 1).
//!
//! # Names the implementer must provide (`phrone_cli::review`)
//!
//! ```ignore
//! /// One answer typed by the owner, without the line end; `None` at end of input.
//! pub trait Input { fn line(&mut self) -> Option<String>; }
//! /// Which socket of `phroned` to reach.
//! pub enum Route { Owner, Api }
//! /// `phrone review`, reaching the daemon through `connect` (the binary
//! /// connects to `<home>/run/owner.sock` and `<home>/run/phrone.sock`).
//! /// Returns the exit code: 0 done, 1 refused or failed (R18).
//! pub fn review_via(
//!     connect: &mut dyn FnMut(Route) -> std::io::Result<std::os::unix::net::UnixStream>,
//!     input: &mut dyn Input,
//!     out: &mut dyn std::io::Write,
//! ) -> i32;
//! /// `phrone forget <id>` (R19), same conventions.
//! pub fn forget_via(
//!     connect: &mut dyn FnMut(Route) -> std::io::Result<std::os::unix::net::UnixStream>,
//!     id: &str,
//!     input: &mut dyn Input,
//!     out: &mut dyn std::io::Write,
//! ) -> i32;
//! ```
//! The daemon seams are those listed in `daemon/tests/r1a_owner_route.rs`
//! (`Daemon::start_unbound_with_presence`, `Running::serve_owner_stream`,
//! `FakePresence` with `on_ask`).
//!
//! # Script conventions (chosen by the test author; R18 names the choices)
//! - Per item the CLI reads one of `confirm`, `reject`, `edit`, `skip`,
//!   `quit`.
//! - `confirm` then reads one line: a number from the listed questions, or
//!   the text of a new question.
//! - On a conflict it reads `keep`, `replace` or `later`.
//! - `edit` reads the new statement, then the question line as `confirm`.
//! - `phrone forget` reads one line; only `forget` sends the token.
//! - Items come oldest first (R1); input left over is ignored.
//!
//! Assertions on the printed text are substrings only (the spec names the
//! content, not the layout).

use std::collections::VecDeque;
use std::io::{self, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use phrone_cli::review::{Input, Route, forget_via, review_via};
use phrone_core::keys::KeyRing;
use phrone_core::keys::testing::FixedMasterKey;
use phrone_core::ledger::{Ledger, Write as LWrite};
use phrone_core::store::{Store, SystemClock, UuidV7Ids};
use phroned::owner::testing::{Answer, FakePresence};
use phroned::{Config, Daemon, Peer, PeerSource, Running};
use serde_json::{Value, json};

const EXE: &str = env!("CARGO_BIN_EXE_phrone");
const MASTER: [u8; 32] = [7; 32];

// ---------------------------------------------------------------- daemon

/// Every connection is this user's, from a pid with no readable binary.
struct AnyPeer;

impl PeerSource for AnyPeer {
    fn peer(&self, _s: &UnixStream) -> io::Result<Peer> {
        Ok(Peer {
            uid: own_uid(),
            pid: 4242,
        })
    }
    fn exe(&self, _pid: u32) -> io::Result<PathBuf> {
        Err(io::Error::new(io::ErrorKind::NotFound, "fake: no exe"))
    }
}

fn own_uid() -> u32 {
    use std::os::unix::fs::MetadataExt;
    let f = tempfile::NamedTempFile::new().expect("temp file");
    f.as_file().metadata().expect("metadata").uid()
}

fn config(home: &Path) -> Config {
    Config {
        home: home.to_path_buf(),
        master: Box::new(FixedMasterKey(MASTER)),
        peers: Box::new(AnyPeer),
        expected_shim: None,
        cap: 200,
        anchor: None,
    }
}

/// One daemon start at a time (a child spawn could hold the lock).
static ONE: Mutex<()> = Mutex::new(());

fn one() -> std::sync::MutexGuard<'static, ()> {
    ONE.lock().unwrap_or_else(|e| e.into_inner())
}

fn start(home: &Path, p: &FakePresence) -> Arc<Running> {
    let _one = one();
    Arc::new(
        Daemon::start_unbound_with_presence(config(home), p.clone())
            .unwrap_or_else(|e| panic!("start_unbound_with_presence: {e:?}")),
    )
}

fn stop(r: Arc<Running>) {
    Arc::try_unwrap(r)
        .unwrap_or_else(|_| panic!("a connection thread still holds the daemon"))
        .stop();
}

fn home() -> tempfile::TempDir {
    tempfile::Builder::new()
        .prefix("pxr-")
        .tempdir()
        .expect("temp dir")
}

fn approved(statement: &str, host: &str, turn: &str) -> Value {
    json!({
        "statement": statement,
        "approval": {"quote": "yes please", "certainty": "clear", "observed": true,
                     "added_after_approval": []},
        "source": {"host": host, "session_id": format!("s-{turn}"), "proposal_turn": turn,
                   "reply_turn": format!("{turn}-r"), "item": 0},
        "extractor": "rules-v1",
        "mode": "none",
    })
}

/// A home whose daemon ran once, then `(host, statement)` candidates in
/// `global.db`; their ids.
fn seeded(h: &Path, items: &[(&str, &str)]) -> Vec<String> {
    stop(start(h, &FakePresence::new(Answer::Pass)));
    let keys = KeyRing::open(&h.join("keys.db"), Box::new(FixedMasterKey(MASTER))).expect("keys");
    let store = Store::open_with_keys(
        &h.join("global.db"),
        Box::new(SystemClock),
        Box::new(UuidV7Ids),
        keys,
    )
    .expect("global.db");
    let mut l = Ledger::open(store).expect("ledger");
    items
        .iter()
        .enumerate()
        .map(|(i, (host, st))| {
            l.write(
                LWrite::DecisionProposed {
                    content: approved(st, host, &format!("t{i}")),
                    origin: "owner_approved_proposal".into(),
                },
                json!({"type": "service", "id": "phroned@0.0.0"}),
                "engine",
            )
            .unwrap_or_else(|e| panic!("propose: {e:?}"))
            .object_id
        })
        .collect()
}

/// `(kind, object_id, body)` of every stored event of `global.db`.
fn events(h: &Path) -> Vec<(String, String, Value)> {
    let c = stored_statements(&h.join("global.db"));
    c.into_iter()
        .map(|v| {
            (
                v["predicate"]["header"]["kind"]
                    .as_str()
                    .unwrap_or("")
                    .to_string(),
                v["predicate"]["body"]["object_id"]
                    .as_str()
                    .unwrap_or("")
                    .to_string(),
                v["predicate"]["body"].clone(),
            )
        })
        .collect()
}

/// The stored statements of a store, read through `Store::stored`.
fn stored_statements(db: &Path) -> Vec<Value> {
    let s = Store::open(db).expect("open");
    s.stored()
        .expect("stored")
        .into_iter()
        .map(|(_, b)| serde_json::from_slice(&b).expect("json"))
        .collect()
}

fn kinds_of(evs: &[(String, String, Value)], id: &str) -> Vec<String> {
    evs.iter()
        .filter(|e| e.1 == id)
        .map(|e| e.0.clone())
        .collect()
}

// ---------------------------------------------------------------- client side

/// What the CLI printed, shared with the fake's `on_ask`.
#[derive(Clone, Default)]
struct Out(Arc<Mutex<Vec<u8>>>);

impl Out {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().expect("out")).into_owned()
    }
}

impl Write for Out {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.0.lock().expect("out").extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Scripted answers; records what was printed before each was read.
struct Script {
    lines: VecDeque<String>,
    out: Out,
    seen: Vec<String>,
}

impl Script {
    fn new(lines: &[&str], out: &Out) -> Script {
        Script {
            lines: lines.iter().map(|s| s.to_string()).collect(),
            out: out.clone(),
            seen: Vec::new(),
        }
    }
}

impl Input for Script {
    fn line(&mut self) -> Option<String> {
        self.seen.push(self.out.text());
        self.lines.pop_front()
    }
}

/// Connections to `run`: owner and API routes over socket pairs. With
/// `owner_off`, the owner socket does not exist (R11).
struct Wire {
    run: Arc<Running>,
    owner_off: bool,
    threads: Vec<JoinHandle<()>>,
    owner_opens: usize,
}

impl Wire {
    fn new(run: &Arc<Running>) -> Wire {
        Wire {
            run: Arc::clone(run),
            owner_off: false,
            threads: Vec::new(),
            owner_opens: 0,
        }
    }

    fn connect(&mut self, r: Route) -> io::Result<UnixStream> {
        if matches!(r, Route::Owner) && self.owner_off {
            return Err(io::Error::new(io::ErrorKind::NotFound, "no owner.sock"));
        }
        let (client, server) = UnixStream::pair()?;
        let run = Arc::clone(&self.run);
        let h = match r {
            Route::Owner => {
                self.owner_opens += 1;
                std::thread::spawn(move || run.serve_owner_stream(server))
            }
            Route::Api => std::thread::spawn(move || run.serve_stream(server)),
        };
        self.threads.push(h);
        Ok(client)
    }

    fn join(self) {
        for t in self.threads {
            t.join().expect("server thread panicked");
        }
    }
}

fn review(run: &Arc<Running>, lines: &[&str]) -> (i32, String, Vec<String>) {
    let out = Out::default();
    let mut input = Script::new(lines, &out);
    let mut wire = Wire::new(run);
    let mut o = out.clone();
    let code = review_via(&mut |r| wire.connect(r), &mut input, &mut o);
    wire.join();
    (code, out.text(), input.seen)
}

fn forget(run: &Arc<Running>, id: &str, lines: &[&str]) -> (i32, String, Vec<String>) {
    let out = Out::default();
    let mut input = Script::new(lines, &out);
    let mut wire = Wire::new(run);
    let mut o = out.clone();
    let code = forget_via(&mut |r| wire.connect(r), id, &mut input, &mut o);
    wire.join();
    (code, out.text(), input.seen)
}

// ---------------------------------------------------------------- R18

/// specs/R1a R18, R10 (065 consequences): before the presence check the
/// CLI prints the queue's size and what is asked ("Touch ID: Phrone:
/// review decisions").
#[test]
fn r18_says_what_is_asked_before_the_check() {
    let h = home();
    seeded(h.path(), &[("cc", "first"), ("kiro", "second")]);
    let p = FakePresence::new(Answer::Pass);
    let run = start(h.path(), &p);
    let out = Out::default();
    let at_ask: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    {
        let out = out.clone();
        let at = Arc::clone(&at_ask);
        p.on_ask(move |_| {
            *at.lock().expect("at") = Some(out.text());
        });
    }
    let mut input = Script::new(&["quit"], &out);
    let mut wire = Wire::new(&run);
    let mut o = out.clone();
    let code = review_via(&mut |r| wire.connect(r), &mut input, &mut o);
    wire.join();
    assert_eq!(code, 0, "{}", out.text());
    let before = at_ask
        .lock()
        .expect("at")
        .clone()
        .expect("the check was asked");
    assert!(
        before.contains("Touch ID: Phrone: review decisions"),
        "printed before the check: {before:?}"
    );
    assert!(
        before.contains('2'),
        "the queue's size before the check: {before:?}"
    );
    assert!(
        !before.contains("first") && !before.contains("second"),
        "no item is shown before the session opens: {before:?}"
    );
    stop(run);
}

/// specs/R1a R18: a scripted session: confirm into a new question; the
/// second host's answer gives the conflict, both decisions are shown and
/// "keep" is chosen; reject; edit; skip. Each item shows its statement,
/// origin, approval quote and certainty, host and store.
#[test]
fn r18_scripted_session() {
    let h = home();
    let ids = seeded(
        h.path(),
        &[
            ("cc", "HTTP+JSON"),
            ("kiro", "gRPC"),
            ("cc", "Cache the index"),
            ("cc", "Shard by tenatn"),
            ("cc", "Skip me for now"),
        ],
    );
    let p = FakePresence::new(Answer::Pass);
    let run = start(h.path(), &p);
    let (code, text, seen) = review(
        &run,
        &[
            "confirm",
            "gRPC or HTTP?",
            "confirm",
            "1",
            "keep",
            "reject",
            "edit",
            "Shard by tenant",
            "Which sharding?",
            "skip",
            "quit",
        ],
    );
    assert_eq!(code, 0, "{text}");
    assert_eq!(p.reasons().len(), 1, "one check for the whole session");

    // What the first item showed before its choice was read.
    let first = seen
        .iter()
        .find(|s| s.contains("HTTP+JSON"))
        .unwrap_or_else(|| panic!("the first item was shown: {text}"));
    for part in [
        "HTTP+JSON",
        "owner_approved_proposal",
        "yes please",
        "clear",
        "cc",
        "global",
    ] {
        assert!(first.contains(part), "the item shows {part:?}: {first}");
    }
    // Before the second confirm's question line: the store's questions, numbered.
    let listed = &seen[3];
    assert!(
        listed.contains("1") && listed.contains("gRPC or HTTP?"),
        "{listed}"
    );
    // Before keep/replace/later: both decisions.
    let conflict = &seen[4];
    assert!(
        conflict.contains("HTTP+JSON") && conflict.contains("gRPC"),
        "{conflict}"
    );
    assert!(conflict.contains("kiro"), "{conflict}");

    stop(run);
    let evs = events(h.path());
    assert!(kinds_of(&evs, &ids[0]).contains(&"decision.confirmed".to_string()));
    assert!(
        kinds_of(&evs, &ids[1]).contains(&"decision.rejected".to_string()),
        "keep"
    );
    assert!(!kinds_of(&evs, &ids[1]).contains(&"decision.confirmed".to_string()));
    assert!(kinds_of(&evs, &ids[2]).contains(&"decision.rejected".to_string()));
    assert!(
        kinds_of(&evs, &ids[3]).contains(&"decision.rejected".to_string()),
        "edited"
    );
    assert_eq!(
        kinds_of(&evs, &ids[4]),
        vec!["decision.proposed"],
        "skipped"
    );
    let edited: Vec<&(String, String, Value)> = evs
        .iter()
        .filter(|e| e.0 == "decision.proposed" && e.2["origin"] == json!("owner_edited"))
        .collect();
    assert_eq!(edited.len(), 1, "one edited proposal");
    assert!(kinds_of(&evs, &edited[0].1).contains(&"decision.confirmed".to_string()));
}

/// specs/R1a R18: quit at once writes nothing and exits 0.
#[test]
fn r18_quit_writes_nothing() {
    let h = home();
    seeded(h.path(), &[("cc", "a")]);
    let before = events(h.path()).len();
    let run = start(h.path(), &FakePresence::new(Answer::Pass));
    let (code, text, _) = review(&run, &["quit"]);
    assert_eq!(code, 0, "{text}");
    stop(run);
    assert_eq!(events(h.path()).len(), before);
}

/// specs/R1a R18: a refused check exits 1 and writes nothing.
#[test]
fn r18_refused_check_exits_1() {
    let h = home();
    seeded(h.path(), &[("cc", "a")]);
    let before = events(h.path()).len();
    let run = start(h.path(), &FakePresence::new(Answer::Cancel));
    let (code, text, _) = review(&run, &["confirm", "Which?"]);
    assert_eq!(code, 1, "{text}");
    stop(run);
    assert_eq!(events(h.path()).len(), before);
}

/// specs/R1a R18 (065 consequences): the CLI never caches a passed check:
/// a second run is asked again.
#[test]
fn r18_never_caches_a_passed_check() {
    let h = home();
    seeded(h.path(), &[("cc", "a")]);
    let p = FakePresence::new(Answer::Pass);
    let run = start(h.path(), &p);
    assert_eq!(review(&run, &["quit"]).0, 0);
    assert_eq!(review(&run, &["quit"]).0, 0);
    assert_eq!(p.reasons().len(), 2, "each run passes its own check");
    stop(run);
}

// ---------------------------------------------------------------- R19

/// specs/R1a R19: `phrone forget <id>` prints the preview, asks the owner
/// to type `forget`, and only then sends the token.
#[test]
fn r19_forget_needs_the_typed_word() {
    let h = home();
    let ids = seeded(
        h.path(),
        &[("cc", "Forget this one"), ("cc", "Keep this one")],
    );
    let p = FakePresence::new(Answer::Pass);
    let run = start(h.path(), &p);

    let (code, text, seen) = forget(&run, &ids[0], &["no"]);
    assert_ne!(code, 2, "{text}");
    assert!(
        seen.first().is_some_and(|s| s.contains("Forget this one")),
        "{text}"
    );
    let (code, text, seen) = forget(&run, &ids[0], &["forget"]);
    assert_eq!(code, 0, "{text}");
    let before_word = seen.first().expect("asked for the word");
    assert!(
        before_word.contains("Forget this one"),
        "the preview first: {before_word}"
    );
    assert!(
        before_word.contains("forget"),
        "asks to type forget: {before_word}"
    );
    assert_eq!(
        p.reasons().last().map(String::as_str),
        Some("Phrone: forget decision \"Forget this one\"")
    );
    stop(run);
    let evs = events(h.path());
    let forgotten: Vec<&String> = evs
        .iter()
        .filter(|e| e.0 == "decision.forgotten")
        .map(|e| &e.1)
        .collect();
    assert_eq!(forgotten, vec![&ids[0]], "once, after the typed word only");
}

// ---------------------------------------------------------------- R20

/// specs/R1a R20: with no owner socket, `phrone review` and `phrone
/// forget` print why (health's `owner_route`) and exit 1.
#[test]
fn r20_no_owner_route_prints_why() {
    let h = home();
    let ids = seeded(h.path(), &[("cc", "a")]);
    let p = FakePresence::new(Answer::Unavailable("no presence check here".into()));
    let run = start(h.path(), &p);
    for which in ["review", "forget"] {
        let out = Out::default();
        let mut input = Script::new(&["quit"], &out);
        let mut wire = Wire::new(&run);
        wire.owner_off = true;
        let mut o = out.clone();
        let code = if which == "review" {
            review_via(&mut |r| wire.connect(r), &mut input, &mut o)
        } else {
            forget_via(&mut |r| wire.connect(r), &ids[0], &mut input, &mut o)
        };
        assert_eq!(wire.owner_opens, 0);
        wire.join();
        assert_eq!(code, 1, "{which}: {}", out.text());
        assert!(
            out.text().contains("no presence check here"),
            "{which}: prints health's owner_route: {}",
            out.text()
        );
    }
    assert!(p.reasons().is_empty());
    stop(run);
}

// ---------------------------------------------------------------- binary

/// `phrone <args>`, stdin closed, HOME a throwaway folder.
fn phrone(args: &[&str]) -> Output {
    let scratch = home();
    let _one = one();
    Command::new(EXE)
        .args(args)
        .env_remove("PHRONE_HOME")
        .env("HOME", scratch.path())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .expect("run phrone")
}

/// specs/R1a R18, R19: usage errors exit 2.
#[test]
fn r18_r19_usage_exits_2() {
    let h = home();
    let hs = h.path().to_string_lossy().into_owned();
    for args in [
        vec!["review", "--bogus"],
        vec!["review", "--home"],
        vec!["review", "extra", "--home", &hs],
        vec!["forget", "--home", &hs],
        vec!["forget"],
        vec!["forget", "dec_a", "dec_b", "--home", &hs],
    ] {
        let o = phrone(&args);
        assert_eq!(
            o.status.code(),
            Some(2),
            "{args:?}: {}",
            String::from_utf8_lossy(&o.stderr)
        );
    }
}

/// specs/R1a R18–R20: with no daemon (so no owner socket) both commands
/// say why and exit 1.
#[test]
fn r20_binary_daemon_down_exits_1() {
    let h = home();
    let hs = h.path().to_string_lossy().into_owned();
    for args in [
        vec!["review", "--home", &hs],
        vec!["forget", "dec_a", "--home", &hs],
    ] {
        let o = phrone(&args);
        assert_eq!(o.status.code(), Some(1), "{args:?}");
        let all = format!(
            "{}{}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        );
        assert!(!all.trim().is_empty(), "{args:?}: says why");
    }
}

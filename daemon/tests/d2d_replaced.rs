//! specs/D2d R4–R11 (decision 075 §2; threat T2): role tags on anchor
//! requests, the `replaced` state, its latch, withholding anchors for a
//! replaced role, accepting a replacement over the owner route (FAKE
//! presence check, R1a R22), and the `not_open` list.
//!
//! Written by the test author from the spec only (tests first, tier 1).
//! Fixtures from `d2a_support` (`AFx`, `Mode`, `append_log`, ...) are reused
//! unchanged; the D2a `FakeHelper` reads only v1 lines, so this file has
//! its own fake link, `V2Link`, which reads v2 lines and, in `Mode::Ok`,
//! appends `<unix-seconds> <role> <store> <seq> <head>\n` as the helper
//! does (R2).
//!
//! # Test seams the implementer must provide
//! - Names from the design: `phrone_core::anchor::role_of_project` (ASSUMED
//!   `fn(&str) -> String`, the path as `projects.toml` holds it, i.e. the
//!   registry entry's `path` as a string).
//! - Existing seams, unchanged: `AnchorConfig { link, log, interval }`,
//!   `AnchorLink::send`, `Daemon::start_unbound_with_presence(Config,
//!   FakePresence)` with `Config.anchor` set, `Running::serve_owner_stream`.
//!
//! # JSON (chosen here where the spec leaves it open)
//! - `replaced`, `not_open` and `not_open_total` are fields of the `anchor`
//!   object (in `GET /v0/health` and in `GET /v0/anchor`'s `anchor`), as the
//!   design says "health/JSON gain replaced, not_open, not_open_total".
//!   `replaced` is always a list (empty when nothing is replaced).
//! - `replaced` items: `{role, anchored_store, open_store, anchored_at}`,
//!   `anchored_at` RFC 3339 (R8). `not_open` items `{store, role, last_at}`;
//!   `last_at` is ASSUMED RFC 3339 too (R11 says only "that entry's time").
//! - While `mismatch` outranks it, the `replaced` list is still shown
//!   (ASSUMED: R8 orders the state, not the list).
//! - Owner route: opening `{"open": "anchor-accept", "role": <role>}`; the
//!   client is told `{"asking": <reason>}` with the full reason (it names
//!   no private text); then `{"op": "accept"}` answers
//!   `{"ok": {"role", "store"}}`. A role that is not replaced answers
//!   `{"open": false, "why": "not replaced: <role>"}` as the first line.
//!   An opening whose role is not a role (or missing) gets no check; only
//!   that is asserted, not how it is refused.
//!
//! # Order assumed for R7 at start (see the report)
//! A store swapped in while the daemon was stopped must not be anchored by
//! the start round: the test `d2d_r5_r7_swapped_project_is_replaced_not_anchored`
//! requires that no request for the new id is ever sent. With D2a's round
//! order (send heads, then check) the start round would anchor the new id
//! before the check sees the swap, hiding it; the check (or at least the
//! per-role newest entries) must come before the start round's sends.
//!
//! Timing (decision 072): waits poll with a 60 s ceiling; negative checks
//! wait a fixed 12 intervals (FAST) or 400 ms after the round finished
//! (HOUR, where only the start round and owner-triggered rounds run).

#![cfg(target_os = "macos")]

mod common;
mod d2a_support;

use std::io::{BufRead, BufReader, Write as _};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use common::*;
use d2a_support::*;
use phrone_core::anchor::role_of_project;
use phrone_core::keys::KeyRing;
use phrone_core::registry::Registry;
use phrone_core::store::Store;
use phroned::Daemon;
use phroned::anchor::{AnchorConfig, AnchorLink, LinkError};
use phroned::owner::testing::{Answer, FakePresence};
use serde_json::{Value, json};

const HOUR: Duration = Duration::from_secs(3600);
const FAST: Duration = Duration::from_millis(50);
const OTHER: &str = "st_0193f2a4-7b1c-7d2e-8f3a-0123456789ab";
const OTHER2: &str = "st_0193f2a5-0000-7000-8000-000000000001";
/// 2025-12-17T19:33:20Z.
const T0: u64 = 1_766_000_000;
const T0_RFC: &str = "2025-12-17T19:33:20";

// ---------------------------------------------------------------- fake v2 link

struct LinkInner {
    mode: Mutex<Mode>,
    lines: Mutex<Vec<String>>,
    log: PathBuf,
}

/// A fake helper that speaks v2. Clones share state.
#[derive(Clone)]
struct V2Link(Arc<LinkInner>);

/// `anchor v2 <role> <store> <seq> <head>\n` → its fields.
fn parse_v2(line: &str) -> Option<(String, String, u64, String)> {
    let body = line.strip_suffix('\n')?;
    let f: Vec<&str> = body.split(' ').collect();
    if f.len() != 6 || f[0] != "anchor" || f[1] != "v2" {
        return None;
    }
    Some((
        f[2].to_string(),
        f[3].to_string(),
        f[4].parse().ok()?,
        f[5].to_string(),
    ))
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

impl V2Link {
    fn new(log: &Path, mode: Mode) -> V2Link {
        V2Link(Arc::new(LinkInner {
            mode: Mutex::new(mode),
            lines: Mutex::new(Vec::new()),
            log: log.to_path_buf(),
        }))
    }
    fn set_mode(&self, m: Mode) {
        *self.0.mode.lock().expect("lock") = m;
    }
    fn lines(&self) -> Vec<String> {
        self.0.lines.lock().expect("lock").clone()
    }
    /// `(role, seq, head)` of every request sent for `store`.
    fn sent_for(&self, store: &str) -> Vec<(String, u64, String)> {
        self.lines()
            .iter()
            .filter_map(|l| parse_v2(l))
            .filter(|(_, s, _, _)| s == store)
            .map(|(r, _, q, h)| (r, q, h))
            .collect()
    }
}

impl AnchorLink for V2Link {
    fn send(&self, line: &str) -> Result<(), LinkError> {
        self.0.lines.lock().expect("lock").push(line.to_string());
        let mode = self.0.mode.lock().expect("lock").clone();
        match mode {
            Mode::Ok => {
                let Some((role, store, seq, head)) = parse_v2(line) else {
                    return Err(LinkError::Refused("malformed".into()));
                };
                append_log(&self.0.log, &[v2(now_secs(), &role, &store, seq, &head)]);
                Ok(())
            }
            Mode::OkNoLog => Ok(()),
            Mode::Missing => Err(LinkError::Missing),
            Mode::Refused(r) => Err(LinkError::Refused(r)),
            Mode::Timeout => Err(LinkError::Timeout),
            Mode::Io(e) => Err(LinkError::Io(e)),
        }
    }
}

/// One v2 log line (R2).
fn v2(time: u64, role: &str, store: &str, seq: u64, head_hex: &str) -> String {
    format!("{time} {role} {store} {seq} {head_hex}\n")
}

fn wrong() -> String {
    hex(&sha256(b"some other head"))
}

// ---------------------------------------------------------------- fixture

/// A home that has run once (stores exist), with a v2 link on its log.
fn home(interval: Duration, mode: Mode) -> (AFx, V2Link) {
    let a = AFx::bare(interval);
    let link = V2Link::new(&a.log, mode);
    (a, link)
}

/// Start with anchoring through `link` and the fake presence check `p`.
fn start(a: &mut AFx, link: &V2Link, p: &FakePresence) {
    let cfg = a.config(Some(AnchorConfig {
        link: Box::new(link.clone()),
        log: a.log.clone(),
        interval: a.interval,
    }));
    let r = {
        let _spawn = spawn_guard();
        Daemon::start_unbound_with_presence(cfg, p.clone())
            .unwrap_or_else(|e| panic!("start_unbound_with_presence: {e:?}"))
    };
    a.fx.running = Some(Arc::new(r));
}

fn pass() -> FakePresence {
    FakePresence::new(Answer::Pass)
}

/// Owner turns into `turns.db` with anchoring off (daemon stopped after).
fn turns_offline(a: &mut AFx, tag: &str, n: usize) {
    a.start_with(None);
    a.turns(tag, n);
    a.stop();
}

/// The id of the store at `path`, with anchoring off (daemon stopped after).
fn id_offline(a: &mut AFx, path: &Path) -> String {
    a.start_with(None);
    let id = a.store_id(path);
    a.stop();
    id
}

/// The role of a registered project db: R1 over the path as
/// `projects.toml` holds it.
fn project_role(a: &AFx, db: &Path) -> String {
    let r = Registry::load(&a.fx.path("projects.toml")).expect("registry");
    let e = r
        .entry(db)
        .unwrap_or_else(|| panic!("{} not registered", db.display()));
    role_of_project(e.path.to_str().expect("utf-8 path"))
}

/// Put a fresh store with a NEW id and `n` events in place of the project
/// db at `db`, and record it in `projects.toml` (the swap of T2/075).
fn swap_new_id(a: &AFx, db: &Path, n: usize) {
    use phrone_core::ledger::{Ledger, Write as LWrite};
    let old = Store::open(db).expect("open").store_id().expect("id");
    let tmp = a.fx.dir.path().join("swapped-in.db");
    let _ = std::fs::remove_file(&tmp);
    {
        let keys = KeyRing::open(&a.fx.home.join("keys.db"), master()).expect("keys");
        let store = Store::open_with_keys(
            &tmp,
            Box::new(phrone_core::store::SystemClock),
            Box::new(phrone_core::store::UuidV7Ids),
            keys,
        )
        .expect("new store");
        let mut l = Ledger::open(store).expect("ledger");
        for i in 0..n {
            l.write(
                LWrite::DecisionProposed {
                    content: json!({"text": format!("swapped-in history {i}")}),
                    origin: "test".into(),
                },
                json!({"type": "service", "id": "phroned@0.0.0"}),
                "engine",
            )
            .expect("write");
        }
    }
    std::fs::rename(&tmp, db).expect("swap in");
    let new = Store::open(db).expect("open").store_id().expect("id");
    assert_ne!(old, new, "the swapped-in store has a new id");
    let toml = a.fx.path("projects.toml");
    let mut r = Registry::load(&toml).expect("load registry");
    r.accept(db, &Store::open(db).expect("open"))
        .expect("accept");
    r.save().expect("save registry");
}

/// `GET /v0/anchor` answer.
fn route(a: &AFx) -> Value {
    let r = a.get("/v0/anchor");
    assert_eq!(r.status, 200, "{}", r.text());
    r.json()
}

fn replaced_list(anchor: &Value) -> Vec<Value> {
    anchor["replaced"]
        .as_array()
        .unwrap_or_else(|| panic!("no replaced list in anchor {anchor}"))
        .clone()
}

fn replaced_roles(anchor: &Value) -> Vec<String> {
    let mut v: Vec<String> = replaced_list(anchor)
        .iter()
        .map(|x| x["role"].as_str().unwrap_or("").to_string())
        .collect();
    v.sort();
    v
}

fn item<'a>(list: &'a [Value], key: &str, val: &str) -> &'a Value {
    list.iter()
        .find(|x| x[key] == val)
        .unwrap_or_else(|| panic!("no item with {key} = {val} in {list:?}"))
}

fn is_replaced(v: &Value) -> bool {
    state(v) == "replaced"
}

// ---------------------------------------------------------------- owner client

const WAIT: Duration = Duration::from_secs(10);

struct Owner {
    w: UnixStream,
    r: BufReader<UnixStream>,
    handle: Option<JoinHandle<()>>,
}

impl Owner {
    fn to(a: &AFx) -> Owner {
        let (client, server) = UnixStream::pair().expect("pair");
        let run = Arc::clone(a.fx.running.as_ref().expect("running"));
        let h = std::thread::spawn(move || run.serve_owner_stream(server));
        client.set_read_timeout(Some(WAIT)).expect("timeout");
        let r = BufReader::new(client.try_clone().expect("clone"));
        Owner {
            w: client,
            r,
            handle: Some(h),
        }
    }

    fn send(&mut self, v: &Value) -> bool {
        let s = v.to_string();
        self.w.write_all(s.as_bytes()).is_ok() && self.w.write_all(b"\n").is_ok()
    }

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

    fn ask(&mut self, v: &Value) -> Value {
        assert!(self.send(v), "send {v}");
        self.recv()
            .unwrap_or_else(|| panic!("closed instead of answering {v}"))
    }

    /// Every line until end of stream.
    fn rest(&mut self) -> Vec<Value> {
        let mut out = Vec::new();
        while let Some(v) = self.recv() {
            out.push(v);
        }
        out
    }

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

fn accept_opening(role: &str) -> Value {
    json!({"open": "anchor-accept", "role": role})
}

/// Open an anchor-accept session that must pass; returns the reason told.
fn open_accept(o: &mut Owner, role: &str) -> String {
    let a = o.ask(&accept_opening(role));
    let told = a["asking"]
        .as_str()
        .unwrap_or_else(|| panic!("expected asking, got {a}"))
        .to_string();
    let b = o.recv().expect("an opening answer");
    assert_eq!(b, json!({"open": true}), "accept {role}");
    told
}

/// A daemon (HOUR) whose `turns` role is replaced: turns.db has 2 events
/// and the log's newest `turns` entry names `OTHER`.
fn turns_replaced(mode: Mode, p: &FakePresence) -> (AFx, V2Link, String) {
    let (mut a, link) = home(HOUR, mode);
    turns_offline(&mut a, "tr", 2);
    let tid = {
        let p = a.turns_db();
        id_offline(&mut a, &p)
    };
    append_log(&a.log, &[v2(T0, "turns", OTHER, 1, &wrong())]);
    start(&mut a, &link, p);
    a.wait_anchor("replaced", is_replaced);
    (a, link, tid)
}

// ---------------------------------------------------------------- R4

/// specs/D2d R4, R1: the daemon sends only v2 requests, each with the role
/// of the store it anchors (global, turns, p-<hash of the project path>).
#[test]
fn d2d_r4_requests_are_v2_with_each_stores_role() {
    let (mut a, link) = home(HOUR, Mode::Ok);
    turns_offline(&mut a, "r4", 2);
    ledger_propose(&a.fx, &a.global_db(), "a global decision");
    let proj = project_db(&a.fx, "p1", 3);
    let prole = project_role(&a, &proj);
    assert!(prole.starts_with("p-") && prole.len() == 18, "{prole}");
    start(&mut a, &link, &pass());
    let gid = a.store_id(&a.global_db());
    let tid = a.store_id(&a.turns_db());
    let pid = a.store_id(&proj);
    wait_for("three anchors", || link.lines().len() >= 3);
    let an = a.wait_anchor("ok", |v| state(v) == "ok");
    for l in link.lines() {
        assert!(l.starts_with("anchor v2 "), "R4: only v2 is sent: {l:?}");
    }
    let (ts, th) = last_head(&a.turns_db());
    assert!(
        link.sent_for(&tid)
            .contains(&("turns".into(), ts, hex(&th))),
        "{:?}",
        link.lines()
    );
    let (ps, ph) = last_head(&proj);
    assert!(
        link.sent_for(&pid).contains(&(prole.clone(), ps, hex(&ph))),
        "{:?}",
        link.lines()
    );
    let g = link.sent_for(&gid);
    assert!(!g.is_empty(), "{:?}", link.lines());
    assert!(g.iter().all(|(r, _, _)| r == "global"), "{g:?}");
    assert!(replaced_list(&an).is_empty(), "{an}");
}

// ---------------------------------------------------------------- R5, R7, R8

/// specs/D2d R5, R7, R8, R11: a project db swapped in under a new id while
/// the daemon was stopped reads `replaced`, names both ids, is never
/// anchored, and the old id is listed as not open with the project role.
#[test]
fn d2d_r5_r7_swapped_project_is_replaced_not_anchored() {
    let (mut a, link) = home(HOUR, Mode::Ok);
    let proj = project_db(&a.fx, "p1", 3);
    let prole = project_role(&a, &proj);
    start(&mut a, &link, &pass());
    let old = a.store_id(&proj);
    a.wait_anchor("anchored and ok", |v| state(v) == "ok");
    wait_for("the project's v2 entry is in the log", || {
        std::fs::read_to_string(&a.log)
            .map(|l| l.contains(&format!(" {prole} {old} 3 ")))
            .unwrap_or(false)
    });
    a.stop();

    swap_new_id(&a, &proj, 2);
    let before = link.lines().len();
    start(&mut a, &link, &pass());
    let new = a.store_id(&proj);
    assert_ne!(old, new);
    let an = a.wait_anchor("replaced", is_replaced);
    let list = replaced_list(&an);
    assert_eq!(list.len(), 1, "{an}");
    let x = &list[0];
    assert_eq!(x["role"], prole.as_str(), "{an}");
    assert_eq!(x["anchored_store"], old.as_str(), "{an}");
    assert_eq!(x["open_store"], new.as_str(), "{an}");
    assert!(
        x["anchored_at"].as_str().is_some_and(|t| t.contains('T')),
        "RFC 3339: {an}"
    );
    std::thread::sleep(Duration::from_millis(400));
    assert!(
        link.sent_for(&new).is_empty(),
        "R7: the swapped-in store is never anchored: {:?}",
        &link.lines()[before..]
    );

    // The same in GET /v0/anchor, with the old id not open (R11).
    let v = route(&a);
    assert_eq!(state(&v["anchor"]), "replaced", "{v}");
    assert_eq!(replaced_list(&v["anchor"]), list, "{v}");
    let not_open = v["anchor"]["not_open"]
        .as_array()
        .unwrap_or_else(|| panic!("no not_open in {v}"))
        .clone();
    let o = item(&not_open, "store", &old);
    assert_eq!(o["role"], prole.as_str(), "{v}");
    assert!(!o["last_at"].is_null(), "{v}");
    assert!(
        !not_open.iter().any(|i| i["store"] == new.as_str()),
        "the open store is not listed: {v}"
    );
}

/// specs/D2d R8: `anchored_at` is the newest entry's time, RFC 3339; the
/// `global` role is checked too (even with an empty global.db).
#[test]
fn d2d_r8_replaced_global_names_ids_and_time() {
    let (mut a, link) = home(HOUR, Mode::Ok);
    let gid = {
        let p = a.global_db();
        id_offline(&mut a, &p)
    };
    append_log(
        &a.log,
        &[
            v2(T0 - 100, "global", OTHER2, 1, &wrong()),
            v2(T0, "global", OTHER, 4, &wrong()),
        ],
    );
    start(&mut a, &link, &pass());
    let an = a.wait_anchor("replaced", is_replaced);
    let list = replaced_list(&an);
    assert_eq!(list.len(), 1, "{an}");
    assert_eq!(list[0]["role"], "global");
    assert_eq!(list[0]["anchored_store"], OTHER, "newest entry: {an}");
    assert_eq!(list[0]["open_store"], gid.as_str());
    let at = list[0]["anchored_at"]
        .as_str()
        .unwrap_or_else(|| panic!("{an}"));
    assert!(at.starts_with(T0_RFC), "{at} is not {T0_RFC}…");
}

/// specs/D2d R5: v1 entries naming other stores never make a role
/// replaced; neither does a role with no entry.
#[test]
fn d2d_r5_v1_entries_and_no_entry_never_replace() {
    let (mut a, link) = home(HOUR, Mode::Ok);
    turns_offline(&mut a, "v1", 2);
    append_log(
        &a.log,
        &[
            entry(T0, OTHER, 1, &wrong()),
            entry(T0 + 1, OTHER2, 3, &wrong()),
        ],
    );
    start(&mut a, &link, &pass());
    let tid = a.store_id(&a.turns_db());
    wait_for("turns anchored", || !link.sent_for(&tid).is_empty());
    let an = a.wait_anchor("ok", |v| state(v) == "ok" && count(v, "other_stores") >= 2);
    assert!(replaced_list(&an).is_empty(), "{an}");
}

/// specs/D2d R6: a replaced role stays replaced after the log changes
/// (here a newer entry for the open store is appended by hand).
#[test]
fn d2d_r6_replaced_is_latched_after_the_log_changes() {
    let (mut a, link) = home(FAST, Mode::OkNoLog);
    turns_offline(&mut a, "latch", 2);
    let tid = {
        let p = a.turns_db();
        id_offline(&mut a, &p)
    };
    append_log(&a.log, &[v2(T0, "turns", OTHER, 1, &wrong())]);
    start(&mut a, &link, &pass());
    a.wait_anchor("replaced", is_replaced);
    let (seq, head) = last_head(&a.turns_db());
    append_log(&a.log, &[v2(T0 + 50, "turns", &tid, seq, &hex(&head))]);
    // Later checks read the changed log; the latch holds.
    std::thread::sleep(FAST * 12);
    let an = a.wait_anchor("a check that read the new line", |v| count(v, "good") >= 1);
    assert_eq!(state(&an), "replaced", "R6: latched: {an}");
    let list = replaced_list(&an);
    assert_eq!(replaced_roles(&an), vec!["turns".to_string()], "{an}");
    assert_eq!(
        list[0]["anchored_store"], OTHER,
        "the latched finding: {an}"
    );
}

/// specs/D2d R7: while `turns` is replaced no anchor is sent for turns.db,
/// also when its head moves; the other roles are anchored as before.
#[test]
fn d2d_r7_no_anchor_for_a_replaced_role_others_still_sent() {
    let (mut a, link) = home(FAST, Mode::Ok);
    turns_offline(&mut a, "r7", 2);
    let proj = project_db(&a.fx, "p1", 3);
    let tid = {
        let p = a.turns_db();
        id_offline(&mut a, &p)
    };
    append_log(&a.log, &[v2(T0, "turns", OTHER, 1, &wrong())]);
    start(&mut a, &link, &pass());
    let pid = a.store_id(&proj);
    a.wait_anchor("replaced", is_replaced);
    wait_for("the project is anchored", || {
        !link.sent_for(&pid).is_empty()
    });
    a.turns("r7-more", 2);
    std::thread::sleep(FAST * 12);
    assert!(
        link.sent_for(&tid).is_empty(),
        "R7: nothing sent for the replaced role: {:?}",
        link.lines()
    );
    assert_eq!(state(&a.anchor()), "replaced");
}

/// specs/D2d R8: `mismatch` outranks `replaced`; the replaced list is still
/// shown.
#[test]
fn d2d_r8_mismatch_outranks_replaced() {
    let (mut a, link) = home(HOUR, Mode::OkNoLog);
    turns_offline(&mut a, "mm", 3);
    let tid = {
        let p = a.turns_db();
        id_offline(&mut a, &p)
    };
    append_log(
        &a.log,
        &[
            v2(T0, "global", OTHER, 1, &wrong()),
            v2(T0 + 1, "turns", &tid, 2, &wrong()), // a mismatch at seq 2
        ],
    );
    start(&mut a, &link, &pass());
    let an = a.wait_anchor("mismatch", |v| state(v) == "mismatch");
    assert_eq!(count(&an, "mismatches"), 1, "{an}");
    assert_eq!(replaced_roles(&an), vec!["global".to_string()], "{an}");
}

/// specs/D2d R8: `replaced` outranks every D2a error state (a malformed
/// line, a refusing helper, a timeout) and `missing`.
#[test]
fn d2d_r8_replaced_outranks_error_and_missing() {
    let cases: Vec<(&str, Mode, bool)> = vec![
        ("malformed line", Mode::OkNoLog, true),
        (
            "helper refuses",
            Mode::Refused("store-not-allowed".into()),
            false,
        ),
        ("helper timeout", Mode::Timeout, false),
        ("helper missing", Mode::Missing, false),
    ];
    for (what, mode, bad_line) in cases {
        let (mut a, link) = home(HOUR, mode);
        turns_offline(&mut a, "rank", 1);
        let mut lines = vec![v2(T0, "global", OTHER, 1, &wrong())];
        if bad_line {
            lines.push("not an anchor line\n".to_string());
        }
        append_log(&a.log, &lines);
        start(&mut a, &link, &pass());
        wait_for("a send", || !link.lines().is_empty());
        // The state before the first round is `missing` (D2a); the round's
        // result must read `replaced`, and stay so (HOUR: no later round).
        a.wait_anchor(what, is_replaced);
        std::thread::sleep(Duration::from_millis(400));
        let an = a.anchor();
        assert_eq!(state(&an), "replaced", "{what}: {an}");
        if bad_line {
            assert_eq!(count(&an, "bad_lines"), 1, "{what}: {an}");
        }
        a.stop();
    }
}

// ---------------------------------------------------------------- R9

/// specs/D2d R9: a role that is not replaced is refused before any
/// presence check, with `not replaced: <role>`.
#[test]
fn d2d_r9_accept_refused_before_check_when_not_replaced() {
    let p = pass();
    let (a, _link, _tid) = turns_replaced(Mode::OkNoLog, &p);
    for role in ["global", "p-0123456789abcdef"] {
        let mut o = Owner::to(&a);
        let first = o.ask(&accept_opening(role));
        assert_eq!(
            first,
            json!({"open": false, "why": format!("not replaced: {role}")}),
            "{role}"
        );
        assert!(o.rest().is_empty(), "closed after the refusal");
        o.close();
    }
    assert!(p.reasons().is_empty(), "no check ran: {:?}", p.reasons());
}

/// specs/D2d R9: an opening whose role is not a role, or that has none,
/// gets no presence check and no session.
#[test]
fn d2d_r9_accept_bad_role_gets_no_check() {
    let p = pass();
    let (a, _link, _tid) = turns_replaced(Mode::OkNoLog, &p);
    for first in [
        json!({"open": "anchor-accept", "role": "TURNS"}),
        json!({"open": "anchor-accept", "role": "p-0123"}),
        json!({"open": "anchor-accept", "role": 7}),
        json!({"open": "anchor-accept"}),
    ] {
        let mut o = Owner::to(&a);
        o.send(&first);
        let got = o.rest();
        assert!(
            !got.iter()
                .any(|v| v["open"] == json!(true) || v.get("asking").is_some()),
            "{first} → {got:?}"
        );
        o.close();
    }
    assert!(p.reasons().is_empty(), "no check ran: {:?}", p.reasons());
    assert_eq!(state(&a.anchor()), "replaced");
}

/// specs/D2d R9: after a passed check and `accept`, the store's anchor is
/// sent at once (the interval is an hour), and once the helper acknowledges
/// it the role is no longer replaced and the state returns to `ok`.
#[test]
fn d2d_r9_accept_sends_at_once_and_clears_on_ack() {
    let p = pass();
    let (a, link, tid) = turns_replaced(Mode::Ok, &p);
    assert!(link.sent_for(&tid).is_empty(), "withheld before accepting");
    let mut o = Owner::to(&a);
    let told = open_accept(&mut o, "turns");
    let reason = "Phrone: accept the replaced turns store";
    assert_eq!(told, reason);
    assert_eq!(p.reasons(), vec![reason.to_string()]);
    let ok = o.ask(&json!({"op": "accept"}));
    assert_eq!(ok, json!({"ok": {"role": "turns", "store": tid}}), "{ok}");
    o.close();

    wait_for("the accepted store's anchor is sent", || {
        !link.sent_for(&tid).is_empty()
    });
    let (seq, head) = last_head(&a.turns_db());
    assert_eq!(
        link.sent_for(&tid)[0],
        ("turns".to_string(), seq, hex(&head))
    );
    let an = a.wait_anchor("ok after the ack", |v| state(v) == "ok");
    assert!(replaced_list(&an).is_empty(), "{an}");
}

/// specs/D2d R9: accepting one role leaves another replaced role as it is.
#[test]
fn d2d_r9_accept_clears_only_its_role() {
    let (mut a, link) = home(HOUR, Mode::Ok);
    turns_offline(&mut a, "two", 2);
    let tid = {
        let p = a.turns_db();
        id_offline(&mut a, &p)
    };
    append_log(
        &a.log,
        &[
            v2(T0, "turns", OTHER, 1, &wrong()),
            v2(T0, "global", OTHER2, 1, &wrong()),
        ],
    );
    let p = pass();
    start(&mut a, &link, &p);
    let an = a.wait_anchor("both replaced", |v| replaced_list(v).len() == 2);
    assert_eq!(
        replaced_roles(&an),
        vec!["global".to_string(), "turns".to_string()]
    );
    let mut o = Owner::to(&a);
    open_accept(&mut o, "turns");
    o.ask(&json!({"op": "accept"}));
    o.close();
    wait_for("turns anchored", || !link.sent_for(&tid).is_empty());
    let an = a.wait_anchor("turns cleared", |v| replaced_list(v).len() == 1);
    assert_eq!(replaced_roles(&an), vec!["global".to_string()], "{an}");
    assert_eq!(state(&an), "replaced");
}

/// specs/D2d R9: a cancelled check answers as R1a's do and changes nothing:
/// still replaced, still nothing sent for the role.
#[test]
fn d2d_r9_cancelled_check_changes_nothing() {
    let p = FakePresence::new(Answer::Cancel);
    let (mut a, link) = home(FAST, Mode::Ok);
    turns_offline(&mut a, "cancel", 2);
    let tid = {
        let p = a.turns_db();
        id_offline(&mut a, &p)
    };
    append_log(&a.log, &[v2(T0, "turns", OTHER, 1, &wrong())]);
    start(&mut a, &link, &p);
    a.wait_anchor("replaced", is_replaced);
    let mut o = Owner::to(&a);
    let first = o.ask(&accept_opening("turns"));
    assert_eq!(
        first["asking"], "Phrone: accept the replaced turns store",
        "{first}"
    );
    let b = o.recv().expect("an opening answer");
    assert_eq!(b["open"], json!(false), "{b}");
    assert!(b["why"].as_str().is_some_and(|w| !w.is_empty()), "{b}");
    o.send(&json!({"op": "accept"}));
    assert!(o.rest().is_empty(), "closed, no answer");
    o.close();
    std::thread::sleep(FAST * 12);
    assert!(link.sent_for(&tid).is_empty(), "{:?}", link.lines());
    assert_eq!(state(&a.anchor()), "replaced");
    assert_eq!(p.reasons().len(), 1);
}

// ---------------------------------------------------------------- R10

/// specs/D2d R10: an acceptance the helper has not acknowledged is lost on
/// a restart: the role reads replaced again and nothing is sent for it.
#[test]
fn d2d_r10_unacknowledged_acceptance_is_lost_on_restart() {
    let p = pass();
    let (mut a, link, tid) = turns_replaced(Mode::Missing, &p);
    let mut o = Owner::to(&a);
    open_accept(&mut o, "turns");
    let ok = o.ask(&json!({"op": "accept"}));
    assert_eq!(ok["ok"]["store"], tid.as_str(), "{ok}");
    o.close();
    wait_for("the accepted anchor was tried", || {
        !link.sent_for(&tid).is_empty()
    });
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(
        state(&a.anchor()),
        "replaced",
        "not acknowledged: still replaced"
    );
    a.stop();

    link.set_mode(Mode::Ok);
    let tried = link.sent_for(&tid).len();
    start(&mut a, &link, &p);
    let an = a.wait_anchor("replaced again after the restart", is_replaced);
    assert_eq!(replaced_roles(&an), vec!["turns".to_string()]);
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(
        link.sent_for(&tid).len(),
        tried,
        "R10: nothing sent for the role after the restart: {:?}",
        link.lines()
    );
}

// ---------------------------------------------------------------- R11

/// specs/D2d R11: `not_open` lists at most 50 stores that are not open,
/// newest first, with the role of their newest v2 entry (null for v1 only);
/// `not_open_total` counts them all.
#[test]
fn d2d_r11_not_open_capped_at_50_newest_first() {
    let (mut a, link) = home(HOUR, Mode::OkNoLog);
    turns_offline(&mut a, "no", 1);
    let tid = {
        let p = a.turns_db();
        id_offline(&mut a, &p)
    };
    let (ts, th) = last_head(&a.turns_db());
    let id = |i: u64| format!("st_0193f2a4-7b1c-7d2e-8f3a-{i:012x}");
    let role = |i: u64| format!("p-{:016x}", 0xabc0_0000_0000_0000u64 + i);
    let mut lines = vec![v2(T0 - 10, "turns", &tid, ts, &hex(&th))];
    for i in 0..60u64 {
        if i % 3 == 0 {
            lines.push(entry(T0 + i, &id(i), 1, &wrong()));
        } else {
            lines.push(v2(T0 + i, &role(i), &id(i), 1, &wrong()));
        }
    }
    append_log(&a.log, &lines);
    start(&mut a, &link, &pass());
    a.wait_anchor("check done", |v| count(v, "other_stores") == 60);
    let v = route(&a);
    let an = &v["anchor"];
    assert_eq!(an["not_open_total"], 60, "{v}");
    let list = an["not_open"]
        .as_array()
        .unwrap_or_else(|| panic!("no not_open in {v}"));
    assert_eq!(list.len(), 50, "{v}");
    let stores: Vec<String> = list
        .iter()
        .map(|x| x["store"].as_str().unwrap_or("").to_string())
        .collect();
    let want: Vec<String> = (10..60u64).rev().map(id).collect();
    assert_eq!(stores, want, "newest first, the 50 newest");
    for x in list {
        let s = x["store"].as_str().unwrap_or("");
        let i = u64::from_str_radix(&s[s.len() - 12..], 16).expect("index");
        if i % 3 == 0 {
            assert!(x["role"].is_null(), "v1 only: {x}");
        } else {
            assert_eq!(x["role"], role(i).as_str(), "{x}");
        }
        let at = x["last_at"].as_str().unwrap_or_else(|| panic!("{x}"));
        assert!(at.starts_with("2025-12-17T19:3"), "{at}");
    }
    assert!(
        !list.iter().any(|x| x["store"] == tid.as_str()),
        "an open store is not listed"
    );
    assert_eq!(state(an), "ok", "not-open stores are not flagged: {v}");
}

/// Mutation gap (D2d run, `Accepts::remove`): an acceptance ends with its
/// ack. If a later entry flags the same role again within the run, the role
/// is replaced and withheld again: the old acceptance does not clear it
/// without a new presence check.
#[test]
fn d2d_r9_acceptance_is_spent_by_its_ack() {
    let (mut a, link) = home(Duration::from_millis(300), Mode::Ok);
    turns_offline(&mut a, "sp", 2);
    let tid = {
        let p = a.turns_db();
        id_offline(&mut a, &p)
    };
    append_log(&a.log, &[v2(T0, "turns", OTHER, 1, &wrong())]);
    let p = pass();
    start(&mut a, &link, &p);
    a.wait_anchor("replaced", is_replaced);
    let mut o = Owner::to(&a);
    open_accept(&mut o, "turns");
    o.ask(&json!({"op": "accept"}));
    o.close();
    a.wait_anchor("ok after the ack", |v| state(v) == "ok");
    let sent = link.sent_for(&tid).len();
    assert!(sent >= 1, "anchored once accepted");

    append_log(&a.log, &[v2(T0 + 1, "turns", OTHER, 1, &wrong())]);
    a.wait_anchor("flagged again", is_replaced);
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(
        link.sent_for(&tid).len(),
        sent,
        "withheld again, not re-accepted"
    );
    assert!(is_replaced(&a.anchor()), "{}", a.anchor());
}

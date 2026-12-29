//! Shared helpers for the D2a daemon tests (specs/D2a design §1.4).
//!
//! A daemon started unbound (`Daemon::start_unbound`, as every daemon test
//! in this sandbox) with `Config.anchor` set to a fake `AnchorLink` and a
//! temp log file. The fake plays the helper: in `Mode::Ok` it appends
//! `<unix-seconds> <store> <seq> <head>\n` to the temp log, as R1 says the
//! helper does; the other modes answer as an absent, refusing or hung
//! helper would (design §1.4 `LinkError`).
//!
//! The config is built here, not with `common::Fx::config`, so these tests
//! set `anchor` themselves (design §1.4: `None` everywhere else).
//!
//! JSON read from `GET /v0/health` / `GET /v0/anchor` (the `anchor`
//! object). The spec names `state` and the time of the last acknowledged
//! anchor; the other names are the test author's choice, read leniently:
//! - `last_ack_at`: null before any acknowledged anchor, non-null after.
//! - counts `checked`, `good`, `mismatches`, `missing`, `other_stores`,
//!   `bad_lines`: on the `anchor` object itself or under `anchor.report`;
//!   a count given as a list counts its length.
//! - the first three problems: a list `problems` (on `anchor` or under
//!   `anchor.report`) of objects with `store`, `seq`, `time`.

#![allow(dead_code)]

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use phrone_core::keys::KeyRing;
use phrone_core::registry::Registry;
use phrone_core::store::Store;
use phroned::anchor::{AnchorConfig, AnchorLink, LinkError};
use phroned::{Config, Daemon};
use serde_json::{Value, json};

use crate::common::*;

/// How the fake helper answers.
#[derive(Clone, Debug)]
pub enum Mode {
    /// Append the entry to the log, then acknowledge (`ok`).
    Ok,
    /// Acknowledge without appending (so a test controls the log alone).
    OkNoLog,
    /// No socket / not installed.
    Missing,
    /// The helper replied `error <reason>`.
    Refused(String),
    /// No answer within the 2-second limit.
    Timeout,
    /// Any other I/O failure.
    Io(String),
}

struct HelperInner {
    mode: Mutex<Mode>,
    /// Slept inside `send` before answering (a slow helper).
    delay: Mutex<Duration>,
    /// Every line sent, in order, whatever the answer.
    lines: Mutex<Vec<String>>,
    calls: AtomicU64,
    log: PathBuf,
}

/// A fake `AnchorLink`. Clones share state.
#[derive(Clone)]
pub struct FakeHelper(Arc<HelperInner>);

impl FakeHelper {
    pub fn new(log: &Path, mode: Mode) -> FakeHelper {
        FakeHelper(Arc::new(HelperInner {
            mode: Mutex::new(mode),
            delay: Mutex::new(Duration::ZERO),
            lines: Mutex::new(Vec::new()),
            calls: AtomicU64::new(0),
            log: log.to_path_buf(),
        }))
    }
    pub fn set_mode(&self, m: Mode) {
        *self.0.mode.lock().expect("lock") = m;
    }
    pub fn set_delay(&self, d: Duration) {
        *self.0.delay.lock().expect("lock") = d;
    }
    pub fn lines(&self) -> Vec<String> {
        self.0.lines.lock().expect("lock").clone()
    }
    pub fn calls(&self) -> u64 {
        self.0.calls.load(Ordering::SeqCst)
    }
    /// Lines sent for `store`, as `(seq, head-hex)`.
    pub fn sent_for(&self, store: &str) -> Vec<(u64, String)> {
        self.lines()
            .iter()
            .filter_map(|l| parse_request(l))
            .filter(|(s, _, _)| s == store)
            .map(|(_, q, h)| (q, h))
            .collect()
    }
}

/// `anchor v1 <store> <seq> <head>\n` → its fields (the R1 form); also
/// `anchor v2 <role> <store> <seq> <head>\n` (specs/D2d R2, R4), the role
/// left out.
pub fn parse_request(line: &str) -> Option<(String, u64, String)> {
    parse_request_role(line).map(|(_, s, q, h)| (s, q, h))
}

/// specs/D2d R2: the request's role (`None` for v1) and fields.
pub fn parse_request_role(line: &str) -> Option<(Option<String>, String, u64, String)> {
    let body = line.strip_suffix('\n')?;
    let f: Vec<&str> = body.split(' ').collect();
    match (f.first(), f.get(1), f.len()) {
        (Some(&"anchor"), Some(&"v1"), 5) => {
            Some((None, f[2].to_string(), f[3].parse().ok()?, f[4].to_string()))
        }
        (Some(&"anchor"), Some(&"v2"), 6) => Some((
            Some(f[2].to_string()),
            f[3].to_string(),
            f[4].parse().ok()?,
            f[5].to_string(),
        )),
        _ => None,
    }
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

impl AnchorLink for FakeHelper {
    fn send(&self, line: &str) -> Result<(), LinkError> {
        self.0.calls.fetch_add(1, Ordering::SeqCst);
        self.0.lines.lock().expect("lock").push(line.to_string());
        let delay = *self.0.delay.lock().expect("lock");
        if !delay.is_zero() {
            std::thread::sleep(delay);
        }
        let mode = self.0.mode.lock().expect("lock").clone();
        match mode {
            Mode::Ok => {
                let Some((role, store, seq, head)) = parse_request_role(line) else {
                    return Err(LinkError::Refused("malformed".into()));
                };
                // As the helper writes it (specs/D2d R2).
                let line = match role {
                    Some(r) => format!("{} {r} {store} {seq} {head}\n", now_secs()),
                    None => entry(now_secs(), &store, seq, &head),
                };
                append_log(&self.0.log, &[line]);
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

/// One log line (R1 form).
pub fn entry(time: u64, store: &str, seq: u64, head_hex: &str) -> String {
    format!("{time} {store} {seq} {head_hex}\n")
}

pub fn append_log(log: &Path, lines: &[String]) {
    if let Some(d) = log.parent() {
        std::fs::create_dir_all(d).expect("log dir");
    }
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log)
        .expect("open log");
    for l in lines {
        f.write_all(l.as_bytes()).expect("append log");
    }
}

/// `xxxx-xxxx-xxxx-xxxx` from the first 8 bytes (R16), computed here.
pub fn fp(h: &[u8; 32]) -> String {
    let x = hex(&h[..8]);
    format!("{}-{}-{}-{}", &x[0..4], &x[4..8], &x[8..12], &x[12..16])
}

/// `(seq, SHA-256 of the stored bytes)` of every event of a store file.
pub fn heads(path: &Path) -> Vec<(u64, [u8; 32])> {
    rows(path)
        .into_iter()
        .map(|(s, b)| (u64::try_from(s).expect("seq"), sha256(&b)))
        .collect()
}

/// `(seq, head)` of the last event.
pub fn last_head(path: &Path) -> (u64, [u8; 32]) {
    *heads(path).last().expect("a non-empty store")
}

/// A count from the anchor object (see the file header).
pub fn count(anchor: &Value, key: &str) -> u64 {
    let pick = |v: &Value| match v {
        Value::Number(n) => n.as_u64(),
        Value::Array(a) => Some(a.len() as u64),
        _ => None,
    };
    pick(&anchor[key])
        .or_else(|| pick(&anchor["report"][key]))
        .unwrap_or_else(|| panic!("no count {key:?} in anchor {anchor}"))
}

/// The listed problems (at most three) from the anchor object.
pub fn problems(anchor: &Value) -> Vec<Value> {
    anchor["problems"]
        .as_array()
        .or_else(|| anchor["report"]["problems"].as_array())
        .cloned()
        .unwrap_or_else(|| panic!("no problems list in anchor {anchor}"))
}

pub fn state(anchor: &Value) -> String {
    anchor["state"]
        .as_str()
        .unwrap_or_else(|| panic!("no anchor.state in {anchor}"))
        .to_string()
}

/// A daemon home with an anchor config of the test's choosing.
pub struct AFx {
    pub fx: Fx,
    pub helper: FakeHelper,
    pub log: PathBuf,
    pub interval: Duration,
}

impl AFx {
    /// A home whose daemon has run once with anchoring off (so `keys.db`,
    /// `global.db`, `turns.db` and `projects.toml` exist); not running.
    pub fn bare(interval: Duration) -> AFx {
        let fx = Fx::bare();
        let log = fx.dir.path().join("anchors").join("anchors.log");
        let helper = FakeHelper::new(&log, Mode::Ok);
        let mut a = AFx {
            fx,
            helper,
            log,
            interval,
        };
        a.start_with(None);
        a.fx.stop();
        a
    }

    pub fn config(&self, anchor: Option<AnchorConfig>) -> Config {
        Config {
            home: self.fx.home.clone(),
            master: master(),
            peers: Box::new(self.fx.peers.clone()),
            expected_shim: Some(self.fx.shim_hash),
            cap: self.fx.cap,
            anchor,
        }
    }

    pub fn anchor_config(&self) -> AnchorConfig {
        AnchorConfig {
            link: Box::new(self.helper.clone()),
            log: self.log.clone(),
            interval: self.interval,
        }
    }

    pub fn start_with(&mut self, anchor: Option<AnchorConfig>) {
        let cfg = self.config(anchor);
        let r = {
            let _spawn = spawn_guard();
            Daemon::start_unbound(cfg).unwrap_or_else(|e| panic!("start_unbound: {e:?}"))
        };
        self.fx.running = Some(Arc::new(r));
    }

    /// Start with anchoring on (the fake helper and the temp log).
    pub fn start(&mut self) {
        let a = self.anchor_config();
        self.start_with(Some(a));
    }

    pub fn stop(&mut self) {
        self.fx.stop();
    }

    pub fn restart(&mut self) {
        self.stop();
        self.start();
    }

    /// `n` owner turns on one connection (daemon running).
    pub fn turns(&self, tag: &str, n: usize) {
        let mut c = self.fx.conn();
        for i in 0..n {
            c.stored(&turn_body(&format!("{tag}-{i}"), "cc", tag, "owner", "x"));
        }
        c.close();
    }

    pub fn get(&self, path: &str) -> Resp {
        let mut c = self.fx.conn();
        let r = c.get(path);
        c.close();
        r
    }

    /// `anchor` of `GET /v0/health`.
    pub fn anchor(&self) -> Value {
        let r = self.get("/v0/health");
        assert_eq!(r.status, 200, "{}", r.text());
        let h = r.json();
        assert!(h.get("anchor").is_some(), "health has no anchor: {h}");
        h["anchor"].clone()
    }

    /// Poll the anchor object until `pred` holds (60 s at most).
    pub fn wait_anchor(&self, what: &str, pred: impl Fn(&Value) -> bool) -> Value {
        let until = Instant::now() + Duration::from_secs(60);
        loop {
            let a = self.anchor();
            if pred(&a) {
                return a;
            }
            assert!(Instant::now() < until, "timed out waiting for {what}: {a}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// The store id of the store file at `path`, from health.
    pub fn store_id(&self, path: &Path) -> String {
        let r = self.get("/v0/health");
        let want = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        for s in r.json()["stores"].as_array().expect("stores") {
            let p = PathBuf::from(s["path"].as_str().expect("path"));
            if std::fs::canonicalize(&p).unwrap_or(p) == want {
                return s["store_id"].as_str().expect("store_id").to_string();
            }
        }
        panic!("no store {} in health", path.display());
    }

    pub fn turns_db(&self) -> PathBuf {
        self.fx.path("turns.db")
    }

    pub fn global_db(&self) -> PathBuf {
        self.fx.path("global.db")
    }
}

/// Poll `cond` until true (60 s at most).
pub fn wait_for(what: &str, cond: impl Fn() -> bool) {
    let until = Instant::now() + Duration::from_secs(60);
    while !cond() {
        assert!(Instant::now() < until, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Move the registry head of `db` to what is in the file now, so only the
/// anchor can tell that it changed (the attacker of T2 recomputes all).
/// Implementer's fix: `record_head` refuses a store whose history differs
/// (registry R17), so this uses `accept`, the call that takes the current
/// id and head as recorded (what an attacker editing projects.toml does).
pub fn rebaseline(fx: &Fx, db: &Path) {
    let toml = fx.path("projects.toml");
    let mut r = Registry::load(&toml).expect("load registry");
    let s = Store::open(db).expect("open");
    r.accept(db, &s).expect("accept");
    r.save().expect("save registry");
}

/// Replace the project db at `db` with another chain of `n` events under
/// the same store id: a rewrite that recomputes the whole chain (T2).
pub fn rewrite_same_id(fx: &Fx, db: &Path, n: usize) {
    use phrone_core::ledger::{Ledger, Write as LWrite};
    let id = Store::open(db).expect("open").store_id().expect("store id");
    let tmp = fx.dir.path().join("rewritten.db");
    let _ = std::fs::remove_file(&tmp);
    {
        let keys = KeyRing::open(&fx.home.join("keys.db"), master()).expect("keys");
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
                    content: json!({"text": format!("rewritten history {i}")}),
                    origin: "test".into(),
                },
                json!({"type": "service", "id": "phroned@0.0.0"}),
                "engine",
            )
            .expect("write");
        }
    }
    {
        let c = rusqlite::Connection::open(&tmp).expect("raw");
        let n = c
            .execute(
                "UPDATE meta SET value = ?1 WHERE key = 'store_id'",
                rusqlite::params![id],
            )
            .expect("set store id");
        assert_eq!(n, 1);
    }
    std::fs::rename(&tmp, db).expect("swap in the rewrite");
    assert_eq!(
        Store::open(db).expect("open").store_id().expect("id"),
        id,
        "the rewrite keeps the store id"
    );
}

/// Drop the event triggers and delete every event above `keep`.
pub fn truncate_store(db: &Path, keep: u64) {
    let c = rusqlite::Connection::open(db).expect("raw");
    let names: Vec<String> = {
        let mut st = c
            .prepare(
                "SELECT name FROM sqlite_master WHERE type = 'trigger' AND tbl_name = 'events'",
            )
            .expect("prepare");
        st.query_map([], |r| r.get(0))
            .expect("query")
            .map(|r| r.expect("row"))
            .collect()
    };
    for n in names {
        c.execute_batch(&format!("DROP TRIGGER \"{n}\";"))
            .expect("drop");
    }
    c.execute(
        "DELETE FROM events WHERE seq > ?1",
        rusqlite::params![i64::try_from(keep).expect("seq")],
    )
    .expect("truncate");
}

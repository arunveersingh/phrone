//! `phrone anchor` and `phrone anchor verify` (specs/D2a R16, R17; decision
//! 074 §2): the anchor state and each store's head fingerprint, over the
//! read-only `GET /v0/anchor` on the daemon's Unix socket.

use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Instant;

use serde_json::Value;

use crate::decisions::{DEADLINE, call_on};
use crate::fixtures::Report;

/// specs/D2d R9.
pub use crate::review::accept_via;

/// Where the helper keeps the log (decision 069 §1).
pub const LOG_PATH: &str = "/Library/Application Support/Phrone/anchors/anchors.log";

/// What to ask.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// R16: the state and every store's head fingerprint.
    Show,
    /// R17: does `fingerprint` match the event at `seq` of `store`?
    Verify {
        store: String,
        seq: u64,
        fingerprint: String,
    },
}

/// `xxxx-xxxx-xxxx-xxxx`, lowercase hex (R16). Upper case is accepted and
/// lowered: the owner may have written it down either way.
pub fn normal_fingerprint(f: &str) -> Option<String> {
    let f = f.to_ascii_lowercase();
    let b = f.as_bytes();
    let ok = b.len() == 19
        && b.iter().enumerate().all(|(i, &c)| match i {
            4 | 9 | 14 => c == b'-',
            _ => c.is_ascii_digit() || (b'a'..=b'f').contains(&c),
        });
    ok.then_some(f)
}

/// Every control character becomes `?` (text from the daemon).
fn safe(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_control() { '?' } else { c })
        .collect()
}

fn text(v: &Value) -> String {
    match v {
        Value::String(s) => safe(s),
        Value::Null => "-".into(),
        other => safe(&other.to_string()),
    }
}

fn failed(why: &str) -> Report {
    Report {
        code: 1,
        out: Vec::new(),
        err: vec![format!("phrone: anchor: {}", safe(why))],
    }
}

/// One call through `<home>/run/phrone.sock`.
pub fn run(home: &Path, cmd: &Command) -> Report {
    let sock = home.join("run").join("phrone.sock");
    match UnixStream::connect(&sock) {
        Ok(s) => run_on(s, cmd),
        Err(e) => failed(&format!(
            "the daemon is not reachable at {}: {e}",
            sock.display()
        )),
    }
}

/// The call over a connected stream (tests use a socket pair).
pub fn run_on(s: UnixStream, cmd: &Command) -> Report {
    let target = match cmd {
        Command::Show => "/v0/anchor".to_string(),
        Command::Verify { store, seq, .. } => format!("/v0/anchor?store={store}&seq={seq}"),
    };
    let body = match call_on(s, &target, Instant::now() + DEADLINE) {
        Ok(b) => b,
        Err(why) => return failed(&why),
    };
    let Ok(v) = serde_json::from_slice::<Value>(&body) else {
        return failed("the answer is not JSON");
    };
    match cmd {
        Command::Show => show(&v),
        Command::Verify { fingerprint, .. } => verify(&v, fingerprint),
    }
}

/// R16: exit 0 only when the state is `ok`.
fn show(v: &Value) -> Report {
    let a = &v["anchor"];
    let state = text(&a["state"]);
    let mut out = vec![format!("anchor state: {state}")];
    out.push(format!(
        "last anchored: {}",
        match &a["last_ack_at"] {
            Value::Null => "not since the daemon started".to_string(),
            t => text(t),
        }
    ));
    out.push(format!(
        "log checked: {} entries, {} good, {} mismatched, {} missing events, {} for other stores, {} malformed lines",
        text(&a["checked"]),
        text(&a["good"]),
        text(&a["mismatches"]),
        text(&a["missing"]),
        text(&a["other_stores"]),
        text(&a["bad_lines"]),
    ));
    for p in a["problems"].as_array().into_iter().flatten() {
        out.push(format!(
            "problem: {} at seq {}, anchored at {} ({})",
            text(&p["store"]),
            text(&p["seq"]),
            text(&p["time"]),
            text(&p["kind"]),
        ));
    }
    // specs/D2d R12.
    for r in a["replaced"].as_array().into_iter().flatten() {
        out.push(format!(
            "replaced: role {} was anchored as {} (at {}), but {} is open; if you replaced it yourself: phrone anchor accept {}",
            text(&r["role"]),
            text(&r["anchored_store"]),
            text(&r["anchored_at"]),
            text(&r["open_store"]),
            text(&r["role"]),
        ));
    }
    for p in a["accepted_pending"].as_array().into_iter().flatten() {
        out.push(format!(
            "accepted: role {} store {}, waiting for its first event",
            text(&p["role"]),
            text(&p["store"]),
        ));
    }
    let not_open = a["not_open"].as_array().map_or(0, Vec::len);
    if not_open > 0 {
        out.push(format!(
            "anchored stores that are not open ({} of {}):",
            not_open,
            text(&a["not_open_total"])
        ));
        for n in a["not_open"].as_array().into_iter().flatten() {
            let role = match &n["role"] {
                Value::Null => "no role".to_string(),
                r => format!("role {}", text(r)),
            };
            out.push(format!(
                "  {}  {role}  last anchored {}",
                text(&n["store"]),
                text(&n["last_at"]),
            ));
        }
    }
    out.push("store  seq  fingerprint".into());
    for s in v["stores"].as_array().into_iter().flatten() {
        out.push(format!(
            "{}  {}  {}",
            text(&s["store"]),
            text(&s["seq"]),
            text(&s["fingerprint"])
        ));
    }
    out.push(format!("anchor log: {LOG_PATH}"));
    Report {
        code: i32::from(state != "ok"),
        out,
        err: Vec::new(),
    }
}

/// R17: `match` exits 0; `no match` and `no event` exit 1.
fn verify(v: &Value, want: &str) -> Report {
    let (line, code) = match &v["fingerprint"] {
        Value::String(f)
            if normal_fingerprint(f).as_deref() == normal_fingerprint(want).as_deref() =>
        {
            ("match", 0)
        }
        Value::String(_) => ("no match", 1),
        _ if v["result"] == "no-event" => ("no event", 1),
        _ => return failed("the answer has no fingerprint"),
    };
    Report {
        code,
        out: vec![line.to_string()],
        err: Vec::new(),
    }
}

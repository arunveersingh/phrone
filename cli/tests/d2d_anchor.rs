//! specs/D2d R12 (`phrone anchor` prints replaced roles and not-open
//! stores) and R9 (`phrone anchor accept <role>` over the owner route).
//!
//! Written by the test author from the spec only (tests first, tier 1).
//!
//! Layers, as cli/tests/d2a_anchor.rs and cli/tests/r1a_review.rs:
//! - a fake API on one end of `UnixStream::pair()` answering
//!   `GET /v0/anchor` for `phrone_cli::anchor::run_on`;
//! - a fake owner route on a pair for the accept command (the daemon side
//!   of R9 is tested in daemon/tests/d2d_replaced.rs);
//! - the binary, for usage errors.
//!
//! # Test seams the implementer must provide
//! ```ignore
//! // phrone_cli::anchor (ASSUMED name and shape, as `review::forget_via`)
//! /// `phrone anchor accept <role>`: 0 accepted, 1 refused or failed.
//! pub fn accept_via(
//!     connect: &mut dyn FnMut(phrone_cli::review::Route)
//!         -> std::io::Result<std::os::unix::net::UnixStream>,
//!     role: &str,
//!     out: &mut dyn std::io::Write,
//! ) -> i32;
//! ```
//! `Command::Show` and `run_on` are D2a's, unchanged.
//!
//! # Assumed (the spec leaves these open)
//! - JSON: `replaced`, `not_open`, `not_open_total` are fields of the
//!   `anchor` object of `GET /v0/anchor` (as in the daemon tests).
//! - `phrone anchor` exits non-zero while the state is `replaced` (D2a R16:
//!   "exit 0 only when the state is ok").
//! - Printed text is asserted by substrings: each replaced role appears
//!   with the hint `phrone anchor accept <role>`; each not-open store is on
//!   one line with its role (when not null) and its last anchored time.
//! - `accept` sends exactly `{"open": "anchor-accept", "role": <role>}`,
//!   then `{"op": "accept"}` after `{"open": true}`; on success it prints
//!   the store id from the answer; on a refusal it prints the `why`.
//! - Usage errors (no role, not a role, an extra argument) exit 2 with a
//!   reason on stderr, before any connection.

use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::process::{Command as Proc, Output, Stdio};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use phrone_cli::anchor::{Command, accept_via, run_on};
use phrone_cli::fixtures::Report;
use phrone_cli::review::Route;
use serde_json::{Value, json};

const EXE: &str = env!("CARGO_BIN_EXE_phrone");
const SA: &str = "st_0193f2a4-7b1c-7d2e-8f3a-0123456789ab";
const SB: &str = "st_0193f2a5-0000-7000-8000-000000000001";
const SC: &str = "st_0193f2a6-1111-7111-8111-111111111111";
const SD: &str = "st_0193f2a7-2222-7222-8222-222222222222";
const PROLE: &str = "p-0123456789abcdef";

// ---------------------------------------------------------------- fake API

fn fake_api(s: UnixStream, body: Value) -> JoinHandle<Option<String>> {
    std::thread::spawn(move || {
        let mut s = s;
        s.set_read_timeout(Some(Duration::from_secs(10)))
            .expect("timeout");
        let mut head = Vec::new();
        let mut b = [0u8; 1];
        while !head.ends_with(b"\r\n\r\n") {
            match s.read(&mut b) {
                Ok(1) => head.push(b[0]),
                _ => return None,
            }
        }
        let text = String::from_utf8_lossy(&head).into_owned();
        let target = text.lines().next()?.split(' ').nth(1)?.to_string();
        let bytes = serde_json::to_vec(&body).expect("json");
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            bytes.len()
        );
        let _ = s.write_all(resp.as_bytes());
        let _ = s.write_all(&bytes);
        Some(target)
    })
}

fn show_call(body: Value) -> (Report, Option<String>) {
    let (c, s) = UnixStream::pair().expect("pair");
    let h = fake_api(s, body);
    let r = run_on(c, &Command::Show);
    (r, h.join().expect("fake api"))
}

fn lines(r: &Report) -> Vec<String> {
    r.out
        .iter()
        .flat_map(|l| l.lines().map(str::to_string).collect::<Vec<_>>())
        .collect()
}

fn dump(r: &Report) -> String {
    format!("code {} out {:?} err {:?}", r.code, r.out, r.err)
}

fn answer(state: &str, replaced: Value, not_open: Value, total: u64) -> Value {
    json!({
        "anchor": {
            "state": state,
            "last_ack_at": "2026-12-29T09:00:00Z",
            "checked": 3, "good": 3, "mismatches": 0, "missing": 0,
            "other_stores": 4, "bad_lines": 0, "problems": [],
            "replaced": replaced,
            "not_open": not_open,
            "not_open_total": total,
        },
        "stores": [
            {"store": SA, "seq": 12, "fingerprint": "3f2a-91bc-0d44-e7a1"},
        ],
    })
}

/// specs/D2d R12: `phrone anchor` prints each replaced role with the
/// `phrone anchor accept <role>` hint, and exits non-zero.
#[test]
fn d2d_r12_anchor_prints_replaced_roles_with_hint() {
    let body = answer(
        "replaced",
        json!([
            {"role": "turns", "anchored_store": SB, "open_store": SA,
             "anchored_at": "2026-12-20T10:00:00Z"},
            {"role": PROLE, "anchored_store": SC, "open_store": SD,
             "anchored_at": "2026-12-21T11:00:00Z"},
        ]),
        json!([]),
        0,
    );
    let (r, target) = show_call(body);
    assert_eq!(target.as_deref(), Some("/v0/anchor"));
    assert_ne!(r.code, 0, "replaced is not ok: {}", dump(&r));
    let all = lines(&r).join("\n");
    assert!(all.contains("replaced"), "state shown: {all}");
    for role in ["turns", PROLE] {
        assert!(
            all.contains(&format!("phrone anchor accept {role}")),
            "hint for {role}: {all}"
        );
    }
}

/// specs/D2d R12: each not-open store is printed with its role and when it
/// was last anchored; a null role still prints the store.
#[test]
fn d2d_r12_anchor_prints_not_open_stores() {
    let body = answer(
        "ok",
        json!([]),
        json!([
            {"store": SB, "role": "global", "last_at": "2026-12-28T08:00:00Z"},
            {"store": SC, "role": null, "last_at": "2026-12-27T07:00:00Z"},
            {"store": SD, "role": PROLE, "last_at": "2026-12-26T06:00:00Z"},
        ]),
        3,
    );
    let (r, _) = show_call(body);
    assert_eq!(r.code, 0, "state ok exits 0: {}", dump(&r));
    let ls = lines(&r);
    for (store, role, at) in [
        (SB, Some("global"), "2026-12-28T08:00:00Z"),
        (SC, None, "2026-12-27T07:00:00Z"),
        (SD, Some(PROLE), "2026-12-26T06:00:00Z"),
    ] {
        let l = ls
            .iter()
            .find(|l| l.contains(store))
            .unwrap_or_else(|| panic!("no line for {store}: {ls:?}"));
        if let Some(role) = role {
            assert!(l.contains(role), "role on the line: {l:?}");
        }
        assert!(l.contains(at), "last anchored on the line: {l:?}");
    }
    assert!(
        !ls.iter().any(|l| l.contains("phrone anchor accept")),
        "no hint when nothing is replaced: {ls:?}"
    );
}

/// specs/D2d R12: text from the daemon is printed without control
/// characters (as D2a's output).
#[test]
fn d2d_r12_anchor_output_has_no_control_characters() {
    let body = answer(
        "replaced",
        json!([{"role": "turns\u{1b}[2J", "anchored_store": SB, "open_store": SA,
                "anchored_at": "2026-12-20T10:00:00Z"}]),
        json!([{"store": SC, "role": "global\r\n", "last_at": "x\u{7}"}]),
        1,
    );
    let (r, _) = show_call(body);
    for l in lines(&r) {
        assert!(!l.chars().any(char::is_control), "{l:?}");
    }
}

// ---------------------------------------------------------------- R9: accept

/// What the fake owner route saw.
#[derive(Default, Clone)]
struct Seen(Arc<Mutex<Vec<Value>>>);

impl Seen {
    fn all(&self) -> Vec<Value> {
        self.0.lock().expect("lock").clone()
    }
}

/// A fake owner route: records each line, answers from `script` in order
/// (each entry is the list of lines sent after reading one line).
fn fake_owner(s: UnixStream, script: Vec<Vec<Value>>, seen: Seen) -> JoinHandle<()> {
    std::thread::spawn(move || {
        s.set_read_timeout(Some(Duration::from_secs(10)))
            .expect("timeout");
        let mut w = s.try_clone().expect("clone");
        let mut r = BufReader::new(s);
        for answers in script {
            let mut line = String::new();
            match r.read_line(&mut line) {
                Ok(0) | Err(_) => return,
                Ok(_) => {}
            }
            let v: Value = serde_json::from_str(line.trim_end()).unwrap_or(Value::Null);
            seen.0.lock().expect("lock").push(v);
            for a in answers {
                let _ = w.write_all(format!("{a}\n").as_bytes());
            }
        }
    })
}

fn accept_with(role: &str, script: Vec<Vec<Value>>) -> (i32, String, Vec<Value>, Vec<Route>) {
    let seen = Seen::default();
    let routes = Arc::new(Mutex::new(Vec::new()));
    let mut threads = Vec::new();
    let mut script = Some(script);
    let mut out: Vec<u8> = Vec::new();
    let code = {
        let routes = Arc::clone(&routes);
        let seen = seen.clone();
        let mut connect = |r: Route| -> std::io::Result<UnixStream> {
            routes.lock().expect("lock").push(r);
            let (c, s) = UnixStream::pair()?;
            match (r, script.take()) {
                (Route::Owner, Some(sc)) => threads.push(fake_owner(s, sc, seen.clone())),
                _ => drop(s),
            }
            Ok(c)
        };
        accept_via(&mut connect, role, &mut out)
    };
    for t in threads {
        t.join().expect("fake owner");
    }
    let routes = routes.lock().expect("lock").clone();
    (
        code,
        String::from_utf8_lossy(&out).into_owned(),
        seen.all(),
        routes,
    )
}

/// specs/D2d R9: `phrone anchor accept turns` opens the owner route with
/// purpose anchor-accept, sends `accept` after the check passes, prints the
/// accepted store and exits 0.
#[test]
fn d2d_r9_accept_cli_opens_owner_route_and_accepts() {
    let (code, out, seen, routes) = accept_with(
        "turns",
        vec![
            vec![
                json!({"asking": "Phrone: accept the replaced turns store"}),
                json!({"open": true}),
            ],
            vec![json!({"ok": {"role": "turns", "store": SA}})],
        ],
    );
    assert_eq!(code, 0, "{out}");
    assert!(routes.contains(&Route::Owner), "{routes:?}");
    assert_eq!(seen.len(), 2, "{seen:?}");
    assert_eq!(seen[0], json!({"open": "anchor-accept", "role": "turns"}));
    assert_eq!(seen[1], json!({"op": "accept"}));
    assert!(out.contains(SA), "the accepted store is printed: {out}");
}

/// specs/D2d R9: a role that is not replaced is refused; the CLI says why
/// and exits 1 without sending `accept`.
#[test]
fn d2d_r9_accept_cli_not_replaced_exits_1() {
    let (code, out, seen, _) = accept_with(
        "global",
        vec![vec![json!({"open": false, "why": "not replaced: global"})]],
    );
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("not replaced: global"), "{out}");
    assert_eq!(seen.len(), 1, "no accept sent: {seen:?}");
}

/// specs/D2d R9: a refused presence check exits 1 and sends nothing more.
#[test]
fn d2d_r9_accept_cli_refused_check_exits_1() {
    let (code, out, seen, _) = accept_with(
        PROLE,
        vec![vec![
            json!({"asking": format!("Phrone: accept the replaced {PROLE} store")}),
            json!({"open": false, "why": "timeout"}),
        ]],
    );
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("timeout"), "{out}");
    assert_eq!(seen, vec![json!({"open": "anchor-accept", "role": PROLE})]);
}

// ---------------------------------------------------------------- binary

static SPAWN: Mutex<()> = Mutex::new(());

fn temp_home() -> tempfile::TempDir {
    tempfile::Builder::new()
        .prefix("pxd-")
        .tempdir()
        .expect("temp dir")
}

fn phrone(args: &[&str]) -> Output {
    let _one = SPAWN.lock().unwrap_or_else(|e| e.into_inner());
    let scratch = temp_home();
    Proc::new(EXE)
        .args(args)
        .env_remove("PHRONE_HOME")
        .env("HOME", scratch.path())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .expect("run phrone")
}

/// specs/D2d R9: `phrone anchor accept` without a role, with a string that
/// is not a role, or with an extra argument, is a usage error (exit 2).
#[test]
fn d2d_r9_accept_usage_errors_exit_2() {
    let h = temp_home();
    let hs = h.path().to_str().expect("utf-8");
    for args in [
        vec!["anchor", "accept", "--home", hs],
        vec!["anchor", "accept", "GLOBAL", "--home", hs],
        vec!["anchor", "accept", "project", "--home", hs],
        vec!["anchor", "accept", "p-0123", "--home", hs],
        vec!["anchor", "accept", "p-0123456789ABCDEF", "--home", hs],
        vec!["anchor", "accept", "p-0123456789abcdef0", "--home", hs],
        vec!["anchor", "accept", SA, "--home", hs],
        vec!["anchor", "accept", "turns", "global", "--home", hs],
    ] {
        let o = phrone(&args);
        assert_eq!(
            o.status.code(),
            Some(2),
            "{args:?}: stdout {:?} stderr {:?}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        );
        assert!(!o.stderr.is_empty(), "{args:?}: a reason on stderr");
    }
}

/// specs/D2d R9: a valid role with no daemon (no owner socket) fails
/// non-zero, and is not a usage error.
#[test]
fn d2d_r9_accept_daemon_down_fails() {
    let h = temp_home();
    let hs = h.path().to_str().expect("utf-8");
    for role in ["global", "turns", PROLE] {
        let o = phrone(&["anchor", "accept", role, "--home", hs]);
        let code = o.status.code();
        assert!(
            !matches!(code, Some(0) | Some(2)),
            "{role}: {code:?} stdout {:?} stderr {:?}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        );
    }
}

/// Mutation gap (D2d run): with no store missing from the open set, no
/// "not open" heading is printed.
#[test]
fn d2d_r12_no_not_open_heading_when_none() {
    let (r, _) = show_call(answer("ok", json!([]), json!([]), 0));
    assert!(
        !lines(&r).iter().any(|l| l.contains("not open")),
        "{}",
        dump(&r)
    );
}

/// Mutation gap (D2d run): plain `phrone anchor` is not routed to `accept`,
/// and `accept` with only a flag says it needs a role.
#[test]
fn d2d_r9_accept_routing_and_missing_role_reason() {
    let h = temp_home();
    let hs = h.path().to_str().expect("utf-8");
    let o = phrone(&["anchor", "--home", hs]);
    let err = String::from_utf8_lossy(&o.stderr).to_string();
    assert!(!err.contains("needs a role"), "{err}");
    assert!(!err.contains("is not a role"), "{err}");
    let o = phrone(&["anchor", "accept", "--home", hs]);
    let err = String::from_utf8_lossy(&o.stderr).to_string();
    assert!(err.contains("needs a role"), "{err}");
}

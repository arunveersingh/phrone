//! specs/R1a R18–R20: CLI paths the R1a mutation run found untested
//! (specs/R1a/mutation.md, run 1). The owner route and the API are played
//! by scripted fakes on socket pairs, so each branch is driven exactly;
//! the end-to-end paths against a real daemon are in `r1a_review.rs`.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use phrone_cli::review::{Input, Route, forget_via, review_via};
use serde_json::{Value, json};

const EXE: &str = env!("CARGO_BIN_EXE_phrone");

/// Scripted owner input.
struct Lines(VecDeque<String>);

impl Lines {
    fn new(v: &[&str]) -> Lines {
        Lines(v.iter().map(|s| s.to_string()).collect())
    }
}

impl Input for Lines {
    fn line(&mut self) -> Option<String> {
        self.0.pop_front()
    }
}

/// A fake owner route: answers the opening, then each request with the
/// next scripted answer; records every request.
fn fake_owner(answers: Vec<Value>, seen: Arc<Mutex<Vec<Value>>>) -> (UnixStream, JoinHandle<()>) {
    let (client, server) = UnixStream::pair().expect("pair");
    let h = std::thread::spawn(move || {
        let mut r = BufReader::new(server.try_clone().expect("clone"));
        let mut w = server;
        let mut send = |v: &Value| {
            let mut s = v.to_string();
            s.push('\n');
            let _ = w.write_all(s.as_bytes());
        };
        let mut line = String::new();
        if r.read_line(&mut line).unwrap_or(0) == 0 {
            return;
        }
        send(&json!({"asking": "Phrone: review decisions"}));
        send(&json!({"open": true}));
        let mut answers = answers.into_iter();
        loop {
            line.clear();
            if r.read_line(&mut line).unwrap_or(0) == 0 {
                return;
            }
            let v: Value = serde_json::from_str(line.trim()).unwrap_or(Value::Null);
            seen.lock().expect("seen").push(v);
            match answers.next() {
                Some(a) => send(&a),
                None => return,
            }
        }
    });
    (client, h)
}

/// A fake API socket answering one GET with `body`.
fn fake_api(body: Value) -> UnixStream {
    let (client, server) = UnixStream::pair().expect("pair");
    std::thread::spawn(move || {
        let mut s = server;
        let mut buf = Vec::new();
        let mut b = [0u8; 1024];
        while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
            match s.read(&mut b) {
                Ok(0) | Err(_) => return,
                Ok(n) => buf.extend_from_slice(&b[..n]),
            }
        }
        let text = body.to_string();
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            text.len()
        );
        let _ = s.write_all(head.as_bytes());
        let _ = s.write_all(text.as_bytes());
    });
    client
}

fn item(id: &str, statement: Value, content: &str, at: &str) -> Value {
    json!({
        "id": id, "store": "global", "origin": "owner_approved_proposal",
        "statement": statement, "content": content,
        "approval": {"quote": "yes", "certainty": "clear"},
        "source": {"host": "cc"}, "recorded_at": at,
    })
}

/// Run `phrone review` against the fakes; (exit code, output, requests).
fn review(answers: Vec<Value>, input: &[&str]) -> (i32, String, Vec<Value>) {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let (owner, h) = fake_owner(answers, Arc::clone(&seen));
    let mut owner = Some(owner);
    let mut connect = |r: Route| -> std::io::Result<UnixStream> {
        match r {
            Route::Owner => owner
                .take()
                .ok_or_else(|| std::io::Error::other("one owner connection")),
            Route::Api => Ok(fake_api(json!({"review_waiting": 3, "owner_route": "on"}))),
        }
    };
    let mut out = Vec::new();
    let code = review_via(&mut connect, &mut Lines::new(input), &mut out);
    let _ = h.join();
    let seen = seen.lock().expect("seen").clone();
    (code, String::from_utf8_lossy(&out).into_owned(), seen)
}

/// Gaps: `session` numbering (`i + 1`), `prompt`, `safe`, `show`'s
/// forgotten and unreadable arms (R18, R1, C8). The spec-level check is
/// that no control character is printed (C8); the item numbers, the prompt
/// text and `?` as the replacement are wording checks of this CLI.
#[test]
fn gap_items_numbered_prompted_cleaned_and_marked() {
    let queue = json!({"ok": [
        item("d1", json!("Ship\u{1b}[2J it\u{7}"), "readable", "2026-12-01T00:00:00Z"),
        item("d2", Value::Null, "forgotten", "2026-12-02T00:00:00Z"),
        item("d3", Value::Null, "unreadable", "2026-12-03T00:00:00Z"),
    ]});
    let (code, out, _) = review(vec![queue], &["skip", "skip", "skip"]);
    assert_eq!(code, 0, "{out}");
    for part in ["[1/3]", "[2/3]", "[3/3]", "[forgotten]", "[unreadable]"] {
        assert!(out.contains(part), "{part:?} in {out}");
    }
    assert_eq!(
        out.matches("confirm, reject, edit, skip or quit? ").count(),
        3,
        "one prompt per item: {out}"
    );
    assert!(
        !out.chars().any(|c| c.is_control() && c != '\n'),
        "no control character printed: {out:?}"
    );
    assert!(out.contains("Ship?[2J it?"), "{out:?}");
}

/// Gap: `confirm`'s edited arm (R6, R4): after an edit's conflict, the
/// owner's choice is made on the edited proposal, not the original.
#[test]
fn gap_edit_conflict_resolves_on_the_edited_proposal() {
    let answers = vec![
        json!({"ok": [item("orig", json!("Shard by tenatn"), "readable", "2026-12-01T00:00:00Z")]}),
        json!({"ok": [{"id": "q1", "state": "Answered", "text": "Which sharding?",
                       "answer": {"id": "act", "statement": "By region"}}]}),
        json!({"error": {"type": "conflict", "detail": "answered",
                         "active": {"id": "act", "statement": "By region", "store": "global", "host": "kiro"},
                         "edited": "edited1"}}),
        json!({"ok": {"seqs": []}}),
    ];
    let (code, out, seen) = review(answers, &["edit", "Shard by tenant", "1", "keep", "quit"]);
    assert_eq!(code, 0, "{out}");
    let resolve = seen
        .iter()
        .find(|v| v["op"] == "resolve")
        .unwrap_or_else(|| panic!("a resolve was sent: {seen:?}"));
    assert_eq!(resolve["id"], json!("edited1"), "{resolve}");
    assert_eq!(resolve["against"], json!("act"));
    assert_eq!(resolve["choice"], json!("keep"));
}

/// Run `phrone forget` against the fakes.
fn forget(answers: Vec<Value>, input: &[&str]) -> (i32, String) {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let (owner, h) = fake_owner(answers, Arc::clone(&seen));
    let mut owner = Some(owner);
    let mut connect = |r: Route| -> std::io::Result<UnixStream> {
        match r {
            Route::Owner => owner
                .take()
                .ok_or_else(|| std::io::Error::other("one owner connection")),
            Route::Api => Ok(fake_api(json!({"owner_route": "on"}))),
        }
    };
    let mut out = Vec::new();
    let code = forget_via(&mut connect, "d1", &mut Lines::new(input), &mut out);
    let _ = h.join();
    (code, String::from_utf8_lossy(&out).into_owned())
}

fn preview(links: Value) -> Value {
    json!({"ok": {"id": "d1", "state": "Active", "statement": "Use SQLite",
                  "links": links, "question_reopens": null, "token": "t0k3n"}})
}

/// Gaps: the links line of the preview (`!links.is_empty()`) and a forget
/// the daemon refuses at the last step (`ok` guard) (R19).
#[test]
fn gap_forget_preview_links_and_a_refused_forget() {
    let (code, out) = forget(
        vec![
            preview(json!(["l1", "l2"])),
            json!({"error": {"type": "bad-token", "detail": "expired"}}),
        ],
        &["forget"],
    );
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("Links:    2"), "{out}");
    assert!(out.contains("bad-token"), "{out}");
    assert!(!out.contains("Forgotten."), "{out}");

    let (code, out) = forget(
        vec![preview(json!([])), json!({"ok": {"seq": 9}})],
        &["forget"],
    );
    assert_eq!(code, 0, "{out}");
    assert!(
        !out.contains("Links:"),
        "no links line when there are none: {out}"
    );
    assert!(out.contains("Forgotten."), "{out}");
}

/// Gap: `owner_cmd`'s id guard (R19): `forget --home` with no id is a
/// usage error, not an id named `--home`.
#[test]
fn gap_forget_flag_in_place_of_the_id_is_usage() {
    let scratch = tempfile::tempdir().expect("tmp");
    let o = Command::new(EXE)
        .args(["forget", "--home"])
        .env_remove("PHRONE_HOME")
        .env("HOME", scratch.path())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .expect("run phrone");
    assert_eq!(
        o.status.code(),
        Some(2),
        "{}",
        String::from_utf8_lossy(&o.stderr)
    );
}

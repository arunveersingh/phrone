//! specs/V1c R1-R4: one deadline for the whole call of `phrone decisions`
//! and `phrone extract` (`decisions::call_on`, `extract::call_on`), over a
//! `UnixStream::pair()` (the sandbox refuses a bind, decision Q11) with a
//! fake daemon on a spawned thread at the other end.
//!
//! Written by the test author from the spec only.
//!
//! Covered, for both commands:
//! - R1, R2, R4: a daemon that drips a valid answer one byte every 100 ms,
//!   `until` = now + 1 s: an error naming a timeout within 3 s.
//! - R1, R2: a daemon that reads the request and never answers, `until` =
//!   now + 300 ms: an error naming a timeout within 2.5 s.
//! - R3: a prompt 200 answer is returned unchanged (decisions: the body
//!   bytes; extract: the parsed JSON); a 403 is still refused.
//! - R1: `DEADLINE` is 30 s in both modules.
//!
//! Assumed (the spec leaves these open):
//! - "The reason naming a timeout" (R2): the error text contains, case
//!   ignored, one of "timed out", "timeout" or "deadline" (the io
//!   `TimedOut` kind prints as "timed out"). On macOS an expired socket
//!   timeout surfaces as `WouldBlock` ("Resource temporarily unavailable"),
//!   so that text and "would block" are also accepted: the design says
//!   `Deadlined` returns `TimedOut`, but the OS error text may leak.
//! - The refusal error contains "403" (the status code), nothing more.
//! - The fake daemon reads the request head up to "\r\n\r\n" (and, for a
//!   POST, the body by `Content-Length`), and after a full answer closes
//!   its write half, so a client that reads to EOF or by `Content-Length`
//!   both work.
//! - The margins (1 s + 2 s, 300 ms + 2.2 s) are generous for a loaded CI
//!   box; the elapsed bound is asserted before the result is inspected.

use std::io::{Read, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

const DECISIONS_BODY: &str = r#"{"decisions":[],"more":false,"left_out":{"forgotten":0,"unreadable":0},"stores_not_open":[]}"#;
const EXTRACT_BODY: &str = r#"{"extracted":0,"sessions":1,"skipped":0}"#;
const PROBLEM_403: &str =
    r#"{"type":"https://phrone.dev/problems/forbidden","title":"forbidden","status":403}"#;

/// The request as the fake daemon saw it: head up to the blank line, then
/// the body by `Content-Length` if any. Bounded by a 5 s read timeout.
fn read_request(s: &mut UnixStream) -> Vec<u8> {
    let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
    let mut buf = Vec::new();
    let mut byte = [0u8; 1];
    while !buf.ends_with(b"\r\n\r\n") {
        match s.read(&mut byte) {
            Ok(1) => buf.push(byte[0]),
            _ => return buf,
        }
    }
    let head = String::from_utf8_lossy(&buf).to_ascii_lowercase();
    let len = head
        .lines()
        .find_map(|l| l.strip_prefix("content-length:"))
        .and_then(|v| v.trim().parse::<usize>().ok())
        .unwrap_or(0);
    let mut body = vec![0u8; len];
    let _ = s.read_exact(&mut body);
    buf.extend_from_slice(&body);
    buf
}

fn answer(status: &str, content_type: &str, body: &str) -> Vec<u8> {
    format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .into_bytes()
}

/// How the fake daemon behaves after reading the request.
#[derive(Clone, Copy)]
enum Mode {
    /// The whole answer at once, then close the write half.
    Prompt,
    /// One byte every 100 ms; stops when the client is gone or `stop` fires.
    Drip,
    /// Nothing, until `stop` fires or 10 s pass.
    Silent,
}

/// The fake daemon on its own thread. Dropping the returned sender stops
/// it (Drip and Silent watch the channel); the thread is detached, every
/// wait in it is bounded, write errors are ignored.
fn daemon(mut s: UnixStream, mode: Mode, reply: Vec<u8>) -> mpsc::Sender<()> {
    let (tx, rx) = mpsc::channel::<()>();
    thread::spawn(move || {
        let _ = read_request(&mut s);
        match mode {
            Mode::Prompt => {
                let _ = s.write_all(&reply);
                let _ = s.flush();
                let _ = s.shutdown(Shutdown::Write);
                // Keep the stream until the client is done (bounded).
                let _ = rx.recv_timeout(Duration::from_secs(10));
            }
            Mode::Drip => {
                for b in &reply {
                    if s.write_all(std::slice::from_ref(b)).is_err() {
                        return;
                    }
                    match rx.recv_timeout(Duration::from_millis(100)) {
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                        _ => return,
                    }
                }
                let _ = s.shutdown(Shutdown::Write);
                let _ = rx.recv_timeout(Duration::from_secs(10));
            }
            Mode::Silent => {
                let _ = rx.recv_timeout(Duration::from_secs(10));
            }
        }
    });
    tx
}

fn names_timeout(e: &str) -> bool {
    let l = e.to_ascii_lowercase();
    l.contains("timed out")
        || l.contains("timeout")
        || l.contains("deadline")
        || l.contains("temporarily unavailable")
        || l.contains("would block")
}

/// A drip answer that takes far more than 1 s at 100 ms a byte.
fn drip_reply(body: &str) -> Vec<u8> {
    let r = answer("200 OK", "application/json", body);
    assert!(r.len() > 40, "the answer must outlast 1 s at 100 ms a byte");
    r
}

// ---------- phrone decisions ----------

#[test]
fn decisions_slow_drip_ends_by_the_deadline() {
    let (client, server) = UnixStream::pair().unwrap();
    let stop = daemon(server, Mode::Drip, drip_reply(DECISIONS_BODY));
    let start = Instant::now();
    let r = phrone_cli::decisions::call_on(client, "/v0/decisions", start + Duration::from_secs(1));
    let took = start.elapsed();
    drop(stop);
    assert!(
        took < Duration::from_secs(3),
        "R1/R4: a dripping daemon held the call {took:?} past a 1 s deadline (result: {r:?})"
    );
    let e = r.expect_err("R2: the deadline passed before the whole answer was read");
    assert!(
        names_timeout(&e),
        "R2: the reason must name a timeout: {e:?}"
    );
}

#[test]
fn decisions_silent_daemon_ends_by_the_deadline() {
    let (client, server) = UnixStream::pair().unwrap();
    let stop = daemon(server, Mode::Silent, Vec::new());
    let start = Instant::now();
    let r =
        phrone_cli::decisions::call_on(client, "/v0/decisions", start + Duration::from_millis(300));
    let took = start.elapsed();
    drop(stop);
    assert!(
        took < Duration::from_millis(2500),
        "R1: a silent daemon held the call {took:?} past a 300 ms deadline (result: {r:?})"
    );
    let e = r.expect_err("R2: no answer within the deadline");
    assert!(
        names_timeout(&e),
        "R2: the reason must name a timeout: {e:?}"
    );
}

#[test]
fn decisions_prompt_answer_is_returned_unchanged() {
    let (client, server) = UnixStream::pair().unwrap();
    let stop = daemon(
        server,
        Mode::Prompt,
        answer("200 OK", "application/json", DECISIONS_BODY),
    );
    let r = phrone_cli::decisions::call_on(
        client,
        "/v0/decisions",
        Instant::now() + Duration::from_secs(5),
    );
    drop(stop);
    let body = r.expect("R3: a prompt 200 answer is accepted");
    assert_eq!(body, DECISIONS_BODY.as_bytes(), "R3: the body unchanged");
}

#[test]
fn decisions_refusal_is_still_refused() {
    let (client, server) = UnixStream::pair().unwrap();
    let stop = daemon(
        server,
        Mode::Prompt,
        answer("403 Forbidden", "application/problem+json", PROBLEM_403),
    );
    let r = phrone_cli::decisions::call_on(
        client,
        "/v0/decisions",
        Instant::now() + Duration::from_secs(5),
    );
    drop(stop);
    let e = r.expect_err("R3: a 403 is refused as before");
    assert!(e.contains("403"), "R3: the refusal names the status: {e:?}");
}

#[test]
fn decisions_deadline_is_30_s() {
    assert_eq!(phrone_cli::decisions::DEADLINE, Duration::from_secs(30));
}

// ---------- phrone extract ----------

fn extract_request_body() -> Vec<u8> {
    serde_json::to_vec(&json!({})).unwrap()
}

#[test]
fn extract_slow_drip_ends_by_the_deadline() {
    let (client, server) = UnixStream::pair().unwrap();
    let stop = daemon(server, Mode::Drip, drip_reply(EXTRACT_BODY));
    let start = Instant::now();
    let r = phrone_cli::extract::call_on(
        client,
        &extract_request_body(),
        start + Duration::from_secs(1),
    );
    let took = start.elapsed();
    drop(stop);
    assert!(
        took < Duration::from_secs(3),
        "R1/R4: a dripping daemon held the call {took:?} past a 1 s deadline (result: {r:?})"
    );
    let e = r.expect_err("R2: the deadline passed before the whole answer was read");
    assert!(
        names_timeout(&e),
        "R2: the reason must name a timeout: {e:?}"
    );
}

#[test]
fn extract_silent_daemon_ends_by_the_deadline() {
    let (client, server) = UnixStream::pair().unwrap();
    let stop = daemon(server, Mode::Silent, Vec::new());
    let start = Instant::now();
    let r = phrone_cli::extract::call_on(
        client,
        &extract_request_body(),
        start + Duration::from_millis(300),
    );
    let took = start.elapsed();
    drop(stop);
    assert!(
        took < Duration::from_millis(2500),
        "R1: a silent daemon held the call {took:?} past a 300 ms deadline (result: {r:?})"
    );
    let e = r.expect_err("R2: no answer within the deadline");
    assert!(
        names_timeout(&e),
        "R2: the reason must name a timeout: {e:?}"
    );
}

#[test]
fn extract_prompt_answer_is_returned_unchanged() {
    let (client, server) = UnixStream::pair().unwrap();
    let stop = daemon(
        server,
        Mode::Prompt,
        answer("200 OK", "application/json", EXTRACT_BODY),
    );
    let r = phrone_cli::extract::call_on(
        client,
        &extract_request_body(),
        Instant::now() + Duration::from_secs(5),
    );
    drop(stop);
    let v = r.expect("R3: a prompt 200 answer is accepted");
    let sent: Value = serde_json::from_str(EXTRACT_BODY).unwrap();
    assert_eq!(v, sent, "R3: the JSON unchanged");
}

#[test]
fn extract_refusal_is_still_refused() {
    let (client, server) = UnixStream::pair().unwrap();
    let stop = daemon(
        server,
        Mode::Prompt,
        answer("403 Forbidden", "application/problem+json", PROBLEM_403),
    );
    let r = phrone_cli::extract::call_on(
        client,
        &extract_request_body(),
        Instant::now() + Duration::from_secs(5),
    );
    drop(stop);
    let e = r.expect_err("R3: a 403 is refused as before");
    assert!(e.contains("403"), "R3: the refusal names the status: {e:?}");
}

#[test]
fn extract_deadline_is_30_s() {
    assert_eq!(phrone_cli::extract::DEADLINE, Duration::from_secs(30));
}

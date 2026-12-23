//! specs/E1b R6, R7, R8 (decision 071 §1–§3, §6; threat model T8): the
//! loopback client of `daemon/src/local.rs`, against a fake runtime on
//! loopback (`e1b_fake`, R17).
//!
//! Written by the test author from the spec only, before the
//! implementation.
//!
//! Names the implementer must follow (design "Modules", made concrete):
//! - `phroned::local::loopback(addr: &str) -> Option<std::net::IpAddr>`
//!   (R6).
//! - `pub struct LocalProvider { pub addr: String, pub port: u16, pub
//!   model: String, pub limit: std::time::Duration }` implementing
//!   `phrone_core::provider::Provider` (R7, R8). `limit` is the whole
//!   call's time (connect, send, receive together); production uses
//!   `CALL_LIMIT`.
//! - `phroned::local::CALL_LIMIT` (120 s), `phroned::local::LAST_START`
//!   (12 min 30 s: no call starts later in a run), `phroned::local::
//!   MAX_ANSWER` (1 MiB, the answer body cap) (R7, R8).
//! - `ProviderError::kind(&self) -> phrone_core::provider::ErrorKind`, with
//!   `ErrorKind::{Timeout, Refused, Http, TooLarge, Other}` (design:
//!   `ProviderError` gains a kind), `Copy + PartialEq + Debug`. `Refused`
//!   means R6's address check refused the call (no socket was opened); a
//!   TCP connection refused by the peer is not asserted to be any kind.
//!   `Http` is a status other than 200; `TooLarge` an answer over 1 MiB;
//!   `Timeout` the call's limit passed.

mod e1b_fake;

use std::net::IpAddr;
use std::time::{Duration, Instant};

use e1b_fake::{Fake, Reply, completion};
use phrone_core::provider::{ErrorKind, Provider};
use phroned::local::{CALL_LIMIT, LAST_START, LocalProvider, MAX_ANSWER, loopback};
use serde_json::json;

const MODEL: &str = "qwen2.5:7b-instruct";

fn provider(addr: &str, port: u16, limit: Duration) -> LocalProvider {
    LocalProvider {
        addr: addr.to_string(),
        port,
        model: MODEL.to_string(),
        limit,
    }
}

fn on(fake: &Fake) -> LocalProvider {
    provider(fake.host, fake.port, Duration::from_secs(10))
}

// ---------------------------------------------------------------- R6

/// specs/E1b R6: only the literal `127.0.0.1` and `::1` are accepted.
#[test]
fn e1b_r6_loopback_accepts_only_the_two_literals() {
    assert_eq!(
        loopback("127.0.0.1"),
        Some("127.0.0.1".parse::<IpAddr>().unwrap())
    );
    assert_eq!(loopback("::1"), Some("::1".parse::<IpAddr>().unwrap()));
    for bad in [
        "localhost",
        "LOCALHOST",
        "0.0.0.0",
        "127.0.0.2",
        "127.1.0.1",
        "::ffff:127.0.0.1",
        "::",
        "[::1]",
        "127.0.0.1:11434",
        " 127.0.0.1",
        "127.0.0.1 ",
        "127.1",
        "2130706433",
        "10.0.0.1",
        "192.168.1.10",
        "8.8.8.8",
        "example.com",
        "",
    ] {
        assert_eq!(loopback(bad), None, "{bad:?} must be refused");
    }
}

/// specs/E1b R6: a refused address fails before a socket is opened: the
/// fake on 127.0.0.1 at that port sees no connection (a resolver or a
/// connect to `0.0.0.0` / `localhost` would reach it), and the error is
/// `Refused`.
#[test]
fn e1b_r6_refused_address_opens_no_socket() {
    let fake = Fake::start(|_| Reply::content("{\"decisions\": []}"));
    for bad in [
        "localhost",
        "0.0.0.0",
        "127.0.0.2",
        "::ffff:127.0.0.1",
        "example.invalid",
    ] {
        let p = provider(bad, fake.port, Duration::from_secs(2));
        let e = p
            .complete("hello")
            .expect_err(&format!("{bad:?} must be refused"));
        assert_eq!(e.kind(), ErrorKind::Refused, "{bad:?}: {e}");
    }
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(fake.connections(), 0, "no socket was opened");
    assert!(fake.seen().is_empty());
}

/// specs/E1b R6: the control: `127.0.0.1` with the fake's port reaches it.
#[test]
fn e1b_r6_ipv4_loopback_reaches_the_runtime() {
    let fake = Fake::start(|_| Reply::content("hi there"));
    assert_eq!(on(&fake).complete("p").expect("answer"), "hi there");
    assert_eq!(fake.connections(), 1);
}

/// specs/E1b R6: `::1` is accepted and used (skipped, visibly, where the
/// machine has no IPv6 loopback).
#[test]
fn e1b_r6_ipv6_loopback_reaches_the_runtime() {
    // Skipped only where the machine has no IPv6 loopback address; any
    // other bind error (a sandbox's EPERM) fails as `Fake::start` does.
    let fake = match Fake::start_on("::1", |_| Reply::content("over v6")) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::AddrNotAvailable => {
            eprintln!("SKIP: no IPv6 loopback here: {e}");
            return;
        }
        Err(e) => panic!(
            "the fake runtime cannot bind [::1]:0: {e} (kind {:?})",
            e.kind()
        ),
    };
    assert_eq!(on(&fake).complete("p").expect("answer"), "over v6");
}

// ---------------------------------------------------------------- R7 request

/// specs/E1b R7: one `POST /v1/chat/completions`, HTTP/1.1, a
/// `Content-Length` body, `Connection: close`, and the body of R7.
#[test]
fn e1b_r7_request_shape() {
    let fake = Fake::start(|_| Reply::content("ok"));
    let prompt = "line one\nline \"two\" with ünïcode";
    on(&fake).complete(prompt).expect("answer");
    let seen = fake.seen();
    assert_eq!(seen.len(), 1, "one request per call");
    assert_eq!(fake.connections(), 1, "one connection per call");
    let r = &seen[0];
    assert_eq!(r.request_line(), "POST /v1/chat/completions HTTP/1.1");
    assert_eq!(
        r.header("content-length")
            .and_then(|v| v.parse::<usize>().ok()),
        Some(r.body.len()),
        "Content-Length body: {}",
        r.head
    );
    assert!(
        r.header("transfer-encoding").is_none(),
        "the request is not chunked"
    );
    assert_eq!(
        r.header("connection").map(|v| v.to_ascii_lowercase()),
        Some("close".into())
    );
    let b = r.json();
    assert_eq!(b["model"], json!(MODEL));
    assert_eq!(b["messages"], json!([{"role": "user", "content": prompt}]));
    assert_eq!(b["temperature"].as_f64(), Some(0.0), "{b}");
    assert_eq!(b["stream"], json!(false));
    let mut keys: Vec<&String> = b.as_object().expect("object").keys().collect();
    keys.sort();
    assert_eq!(keys, vec!["messages", "model", "stream", "temperature"]);
}

// ---------------------------------------------------------------- R7 answer

/// specs/E1b R7: the answer text is `choices[0].message.content` of a
/// `Content-Length` body, also when it arrives in small pieces.
#[test]
fn e1b_r7_content_length_answer() {
    let text = "{\"decisions\": [{\"statement\": \"x\"}]}";
    let fake = Fake::start(move |_| Reply::content(text));
    assert_eq!(on(&fake).complete("p").expect("answer"), text);
    let fake = Fake::start(move |_| Reply::content(text).drip(Duration::from_millis(1)));
    assert_eq!(on(&fake).complete("p").expect("dripped answer"), text);
}

/// specs/E1b R7, design reading 2: a chunked answer (Ollama chunks long
/// bodies) is read too.
#[test]
fn e1b_r7_chunked_answer() {
    let text = format!("start {} end", "word ".repeat(3000));
    let t2 = text.clone();
    let fake = Fake::start(move |_| Reply::content(&t2).chunked(1000));
    assert_eq!(on(&fake).complete("p").expect("chunked answer"), text);
    let t3 = text.clone();
    let fake = Fake::start(move |_| Reply::content(&t3).chunked(7));
    assert_eq!(on(&fake).complete("p").expect("small chunks"), text);
}

/// specs/E1b R7: an answer body just under 1 MiB is read whole.
#[test]
fn e1b_r7_answer_under_1_mib_is_read() {
    assert_eq!(MAX_ANSWER, 1024 * 1024);
    let text = "a".repeat(1024 * 1024 - 4096);
    let t2 = text.clone();
    let fake = Fake::start(move |_| Reply::content(&t2));
    assert_eq!(on(&fake).complete("p").expect("answer").len(), text.len());
    let t3 = text.clone();
    let fake = Fake::start(move |_| Reply::content(&t3).chunked(64 * 1024));
    assert_eq!(on(&fake).complete("p").expect("chunked").len(), text.len());
}

/// specs/E1b R7: an answer body over 1 MiB is an error (`TooLarge`), with
/// `Content-Length` or chunked framing.
#[test]
fn e1b_r7_answer_over_1_mib_is_too_large() {
    let text = "b".repeat(1024 * 1024 + 10);
    let t2 = text.clone();
    let fake = Fake::start(move |_| Reply::content(&t2));
    let e = on(&fake).complete("p").expect_err("over 1 MiB");
    assert_eq!(e.kind(), ErrorKind::TooLarge, "{e}");
    let fake = Fake::start(move |_| Reply::content(&text).chunked(64 * 1024));
    let e = on(&fake).complete("p").expect_err("chunked over 1 MiB");
    assert_eq!(e.kind(), ErrorKind::TooLarge, "{e}");
}

/// specs/E1b R7 (review 2026-12-23, L7): a body with neither
/// `Content-Length` nor chunked framing runs to the close: under 1 MiB it
/// is read whole, over 1 MiB it is `TooLarge`.
#[test]
fn e1b_r7_body_to_the_close_is_capped() {
    let text = "c".repeat(1024 * 1024 - 4096);
    let t2 = text.clone();
    let fake = Fake::start(move |_| Reply::content(&t2).until_close());
    assert_eq!(
        on(&fake).complete("p").expect("to the close").len(),
        text.len()
    );
    let big = "d".repeat(1024 * 1024 + 10);
    let fake = Fake::start(move |_| Reply::content(&big).until_close());
    let e = on(&fake)
        .complete("p")
        .expect_err("to the close, over 1 MiB");
    assert_eq!(e.kind(), ErrorKind::TooLarge, "{e}");
}

/// specs/E1b R7: a status other than 200 is an error (`Http`); a redirect
/// is not followed.
#[test]
fn e1b_r7_non_200_is_an_error_and_no_redirect() {
    for status in [500u16, 404, 503] {
        let fake = Fake::start(move |_| Reply::raw(status, completion("ignored")));
        let e = on(&fake).complete("p").expect_err("non-200");
        assert_eq!(e.kind(), ErrorKind::Http, "{status}: {e}");
    }
    let fake = Fake::start(|_| {
        Reply::raw(301, Vec::new()).header("Location: http://127.0.0.1:1/v1/chat/completions")
    });
    let e = on(&fake)
        .complete("p")
        .expect_err("a redirect is not followed");
    assert_eq!(e.kind(), ErrorKind::Http, "{e}");
    assert_eq!(fake.connections(), 1, "no second request");
}

/// specs/E1b R7: a 200 whose body is not a completion is an error.
#[test]
fn e1b_r7_malformed_answer_is_an_error() {
    for body in [
        b"not json".to_vec(),
        b"{}".to_vec(),
        br#"{"choices": []}"#.to_vec(),
        br#"{"choices": [{"message": {"content": 7}}]}"#.to_vec(),
    ] {
        let b2 = body.clone();
        let fake = Fake::start(move |_| Reply::raw(200, b2.clone()));
        assert!(
            on(&fake).complete("p").is_err(),
            "{} must be an error",
            String::from_utf8_lossy(&body)
        );
    }
}

/// specs/E1b R7: nobody listening on the port is an error, at once.
#[test]
fn e1b_r7_nobody_listening_is_an_error() {
    let port = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        l.local_addr().expect("addr").port()
    };
    let start = Instant::now();
    assert!(
        provider("127.0.0.1", port, Duration::from_secs(5))
            .complete("p")
            .is_err()
    );
    assert!(start.elapsed() < Duration::from_secs(3));
}

// ---------------------------------------------------------------- R8 time

/// specs/E1b R8, decision 071 §6: the spec's numbers.
#[test]
fn e1b_r8_limits_are_the_spec_numbers() {
    assert_eq!(CALL_LIMIT, Duration::from_secs(120));
    assert_eq!(LAST_START, Duration::from_secs(12 * 60 + 30));
}

/// specs/E1b R8: a runtime that holds the answer past the limit ends the
/// call by the limit, as `Timeout`.
#[test]
fn e1b_r8_silent_runtime_times_out_by_the_limit() {
    let fake = Fake::start(|_| Reply::content("late").delay(Duration::from_secs(5)));
    let start = Instant::now();
    let e = provider("127.0.0.1", fake.port, Duration::from_millis(300))
        .complete("p")
        .expect_err("held past the limit");
    let took = start.elapsed();
    assert_eq!(e.kind(), ErrorKind::Timeout, "{e}");
    assert!(
        took < Duration::from_secs(2),
        "took {took:?} for a 300 ms limit"
    );
}

/// specs/E1b R8: the limit covers the whole call: a runtime that drips its
/// answer a byte at a time (each read is quick) still ends by the limit.
#[test]
fn e1b_r8_dripping_runtime_times_out_by_the_limit() {
    let fake = Fake::start(|_| Reply::content("slow answer").drip(Duration::from_millis(40)));
    let start = Instant::now();
    let e = provider("127.0.0.1", fake.port, Duration::from_millis(600))
        .complete("p")
        .expect_err("dripped past the limit");
    let took = start.elapsed();
    assert_eq!(e.kind(), ErrorKind::Timeout, "{e}");
    assert!(
        took < Duration::from_millis(2500),
        "took {took:?} for a 600 ms limit"
    );
}

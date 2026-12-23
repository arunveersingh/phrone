//! specs/E1b R7 (decision 071 §1–§2; threat model T8): limits of the
//! loopback client (`daemon/src/local.rs`) a mutation run found unpinned
//! by `e1b_local_client.rs`. Each limit is hit exactly: at the limit
//! accepted, one over refused. Against the fake runtime (`e1b_fake`, R17).
//!
//! Limits (spec facts given to the test author): the answer body is at
//! most 1 MiB (R7, `MAX_ANSWER`); the status line and headers together at
//! most 16 KiB = 16,384 bytes, counted as the status line's length plus
//! each header line's length + 2 (its CRLF); a chunk-size line at most
//! 1,024 characters.

mod e1b_fake;

use std::time::Duration;

use e1b_fake::{Fake, Reply, completion};
use phrone_core::provider::{ErrorKind, Provider};
use phroned::local::{LocalProvider, MAX_ANSWER};

const MAX_HEAD: usize = 16 * 1024;
const MAX_CHUNK_LINE: usize = 1024;
/// Long enough that the bytes after the pause arrive in a later read.
const PAUSE: Duration = Duration::from_millis(300);

fn on(fake: &Fake) -> LocalProvider {
    LocalProvider {
        addr: fake.host.to_string(),
        port: fake.port,
        model: "qwen2.5:7b-instruct".to_string(),
        limit: Duration::from_secs(10),
    }
}

/// One call against a fake that answers every request with `reply`.
fn call(reply: Reply) -> Result<String, phrone_core::provider::ProviderError> {
    let fake = Fake::start(move |_| reply.clone());
    on(&fake).complete("prompt")
}

/// A completion body of exactly `len` bytes whose message is a run of `x`.
fn body_of(len: usize) -> (Vec<u8>, String) {
    let base = completion("").len();
    assert!(len >= base);
    let content = "x".repeat(len - base);
    let body = completion(&content);
    assert_eq!(body.len(), len);
    (body, content)
}

/// A whole answer: status line `HTTP/1.1 200 OK`, `Content-Type`,
/// `Content-Length`, then padding headers so that the status line plus
/// every header line with its CRLF totals exactly `head_total`; then the
/// body.
fn answer_with_head(head_total: usize, body: &[u8]) -> Vec<u8> {
    let status = "HTTP/1.1 200 OK";
    let mut lines = vec![
        "Content-Type: application/json".to_string(),
        format!("Content-Length: {}", body.len()),
    ];
    let size = |lines: &[String]| status.len() + lines.iter().map(|l| l.len() + 2).sum::<usize>();
    let mut k = 0;
    // Pad with 1,000-byte lines, then one line for the rest.
    while head_total - size(&lines) > 1_002 + 40 {
        lines.push(format!("X-Pad-{k:03}: {}", "a".repeat(1_000 - 12)));
        k += 1;
    }
    let rest = head_total - size(&lines) - 2;
    let name = format!("X-Pad-{k:03}: ");
    assert!(rest >= name.len());
    lines.push(format!("{name}{}", "b".repeat(rest - name.len())));
    assert_eq!(size(&lines), head_total);
    let mut out = format!("{status}\r\n").into_bytes();
    for l in &lines {
        out.extend_from_slice(l.as_bytes());
        out.extend_from_slice(b"\r\n");
    }
    out.extend_from_slice(b"\r\n");
    out.extend_from_slice(body);
    out
}

// ---------------------------------------------------------------- status line

/// specs/E1b R7 (HTTP/1.1): a status line whose version is not `HTTP/1.x`
/// is not an HTTP/1.1 answer, even with a 3-digit `200`; nor is a `200`
/// answer with a 2- or 4-digit code. Kills `local.rs:196:40` `||` -> `&&`.
#[test]
fn e1b_r7_status_line_needs_http1_and_a_three_digit_code() {
    let body = completion("hello");
    let with = |status: &str| {
        let mut b = format!("{status}\r\nContent-Length: {}\r\n\r\n", body.len()).into_bytes();
        b.extend_from_slice(&body);
        b
    };
    assert_eq!(
        call(Reply::bytes(with("HTTP/1.1 200 OK"))).expect("a good status line"),
        "hello"
    );
    for bad in [
        "HTTP/2 200 OK",
        "HTTP/2.0 200 OK",
        "XTTP/1.1 200 OK",
        "ICY 200 OK",
        "HTTP/1.1 2000 OK",
        "HTTP/1.1 20 OK",
    ] {
        assert!(
            call(Reply::bytes(with(bad))).is_err(),
            "{bad:?} must be refused"
        );
    }
}

// ---------------------------------------------------------------- head size

/// specs/E1b R7 with `MAX_HEAD`: a status line plus headers totalling
/// exactly 16,384 bytes is accepted. Kills `local.rs:26:28` `*` -> `+`
/// (cap 1,040), `local.rs:212:28` `+` -> `*`, and `local.rs:213:17` `>` ->
/// `==` and `>` -> `>=`.
#[test]
fn e1b_r7_head_of_exactly_16_kib_is_accepted() {
    let (body, content) = body_of(completion("").len() + 5);
    let got = call(Reply::bytes(answer_with_head(MAX_HEAD, &body)));
    assert_eq!(got.expect("16,384 bytes of head"), content);
    // About 8 KiB of head, well under the cap, is accepted too.
    let got = call(Reply::bytes(answer_with_head(8 * 1024, &body)));
    assert_eq!(got.expect("8 KiB of head"), content);
}

/// specs/E1b R7 with `MAX_HEAD`: one byte more than 16,384 is refused.
/// Kills `local.rs:212:28` `+` -> `-` (each line would count 4 bytes less).
#[test]
fn e1b_r7_head_one_byte_over_16_kib_is_refused() {
    let (body, _) = body_of(completion("").len() + 5);
    let got = call(Reply::bytes(answer_with_head(MAX_HEAD + 1, &body)));
    assert!(got.is_err(), "16,385 bytes of head: {got:?}");
}

// ---------------------------------------------------------------- line length

/// A chunked answer whose single chunk-size line is `width` hex digits (the
/// body's length, zero-padded), with a pause right after the digits so the
/// client sees the whole line before its CRLF.
fn chunk_line_answer(width: usize) -> (Reply, String) {
    let (body, content) = body_of(completion("").len() + 3);
    let head = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n".to_vec();
    let digits = format!("{:0width$x}", body.len());
    assert_eq!(digits.len(), width);
    let mut all = head.clone();
    all.extend_from_slice(digits.as_bytes());
    let pause_at = all.len();
    all.extend_from_slice(b"\r\n");
    all.extend_from_slice(&body);
    all.extend_from_slice(b"\r\n0\r\n\r\n");
    (Reply::bytes(all).pause_after(pause_at, PAUSE), content)
}

/// specs/E1b R7 (chunked framing), the chunk-size line's 1,024-character
/// bound: a line of exactly 1,024 characters, seen whole before its CRLF
/// arrives, is accepted. Kills `local.rs:160:31` `>` -> `==` and `>` ->
/// `>=` (Reader::line's `max`).
#[test]
fn e1b_r7_chunk_size_line_of_exactly_1024_is_accepted() {
    let (reply, content) = chunk_line_answer(MAX_CHUNK_LINE);
    assert_eq!(call(reply).expect("a 1,024-character line"), content);
}

/// The same bound: 1,025 characters without a CRLF yet is refused.
#[test]
fn e1b_r7_chunk_size_line_of_1025_is_refused() {
    let (reply, _) = chunk_line_answer(MAX_CHUNK_LINE + 1);
    let got = call(reply);
    assert!(got.is_err(), "a 1,025-character line: {got:?}");
}

// ---------------------------------------------------------------- body size

fn assert_too_large(got: Result<String, phrone_core::provider::ProviderError>, what: &str) {
    match got {
        Ok(s) => panic!("{what}: accepted {} bytes of content", s.len()),
        Err(e) => assert_eq!(e.kind(), ErrorKind::TooLarge, "{what}: {e}"),
    }
}

/// specs/E1b R7: a chunked body of exactly 1 MiB is read. Kills
/// `local.rs:251:45` `>` -> `==` and `>` -> `>=`.
#[test]
fn e1b_r7_chunked_body_of_exactly_1_mib_is_accepted() {
    assert_eq!(MAX_ANSWER, 1_048_576);
    let (body, content) = body_of(MAX_ANSWER);
    for chunk in [65_536, 1_000] {
        let got = call(Reply::raw(200, body.clone()).chunked(chunk));
        assert_eq!(
            got.unwrap_or_else(|e| panic!("chunks of {chunk}: {e}"))
                .len(),
            content.len()
        );
    }
}

/// specs/E1b R7: a chunked body one byte over 1 MiB is refused, also when
/// one chunk crosses the cap without landing on it.
#[test]
fn e1b_r7_chunked_body_one_byte_over_1_mib_is_refused() {
    let (body, _) = body_of(MAX_ANSWER + 1);
    for chunk in [65_536, 1_000, 700_000] {
        assert_too_large(
            call(Reply::raw(200, body.clone()).chunked(chunk)),
            &format!("chunks of {chunk}"),
        );
    }
}

/// specs/E1b R7: a `Content-Length` body of exactly 1 MiB is read, one
/// byte more is refused. Kills `local.rs:264:14` `>` -> `>=`.
#[test]
fn e1b_r7_content_length_of_exactly_1_mib_is_accepted() {
    let (body, content) = body_of(MAX_ANSWER);
    let got = call(Reply::raw(200, body));
    assert_eq!(got.expect("1 MiB by Content-Length").len(), content.len());
    let (body, _) = body_of(MAX_ANSWER + 1);
    assert_too_large(call(Reply::raw(200, body)), "1 MiB + 1 by Content-Length");
}

/// specs/E1b R7: a body that runs to the close, exactly 1 MiB, is read; one
/// byte more is refused. Kills `local.rs:271:24` `>` -> `>=`.
#[test]
fn e1b_r7_body_to_the_close_of_exactly_1_mib_is_accepted() {
    let (body, content) = body_of(MAX_ANSWER);
    let got = call(Reply::raw(200, body).until_close());
    assert_eq!(got.expect("1 MiB to the close").len(), content.len());
    let (body, _) = body_of(MAX_ANSWER + 1);
    assert_too_large(
        call(Reply::raw(200, body).until_close()),
        "1 MiB + 1 to the close",
    );
}

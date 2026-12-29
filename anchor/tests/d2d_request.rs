//! specs/D2d R2 (helper side): the request grows a version. v2 is
//! `anchor v2 <role> <store> <seq> <head-hex>\n`; v1 is still accepted; the
//! log line written for v2 is `<unix-seconds> <role> <store> <seq>
//! <head-hex>\n` and for v1 stays 4 fields.
//!
//! Written by the test author from the spec only (tests first, tier 1).
//!
//! Test seams the implementer must provide:
//! - `anchor::request::Request.role: Option<String>` (design: `None` for a
//!   v1 request, `Some(role)` for v2).
//! - `anchor::log::entry_line(now, &Request)` writes the v1 or v2 line to
//!   match the request (design), signature unchanged.
//! - `phrone_core::anchor::request_line(role, store, seq, head)` (design)
//!   and `phrone_core::anchor::parse_log` reading `Entry.role` (cross-crate
//!   checks; phrone-core is a dev-dependency here already).
//!
//! Assumed: a v2 request whose role is refused is answered `error
//! <reason>` and appends nothing, exactly like any malformed request (D2a
//! R2); only that shape is asserted, not the reason text.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;

use anchor::log::entry_line;
use anchor::request::{Request, parse};
use anchor::serve::handle;

const STORE: &str = "st_0193f2a4-7b1c-7d2e-8f3a-0123456789ab";
const HEAD_HEX: &str = "3f2a91bc0d44e7a100112233445566778899aabbccddeeff0123456789abcdef";
const PROLE: &str = "p-0123456789abcdef";
const OWNER: u32 = 501;
const NOW: u64 = 1_766_123_456;

fn head_bytes() -> [u8; 32] {
    let mut out = [0u8; 32];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(&HEAD_HEX[2 * i..2 * i + 2], 16).expect("hex");
    }
    out
}

fn v2(role: &str) -> String {
    format!("anchor v2 {role} {STORE} 7 {HEAD_HEX}\n")
}

fn v1() -> String {
    format!("anchor v1 {STORE} 7 {HEAD_HEX}\n")
}

fn ok(line: &str) -> Request {
    parse(line.as_bytes()).unwrap_or_else(|r| panic!("{line:?} refused: {r:?}"))
}

/// specs/D2d R2: v2 requests with each kind of role are accepted, with the
/// role kept.
#[test]
fn d2d_r2_v2_accepted_with_each_role() {
    for role in [
        "global",
        "turns",
        PROLE,
        "p-0000000000000000",
        "p-ffffffffffffffff",
    ] {
        let r = ok(&v2(role));
        assert_eq!(r.role.as_deref(), Some(role));
        assert_eq!(r.store, STORE);
        assert_eq!(r.seq, 7);
        assert_eq!(r.head, head_bytes());
    }
}

/// specs/D2d R2: v1 is still accepted, unchanged, with no role.
#[test]
fn d2d_r2_v1_still_accepted_without_role() {
    let r = ok(&v1());
    assert_eq!(r.role, None);
    assert_eq!(r.store, STORE);
    assert_eq!(r.seq, 7);
    assert_eq!(r.head, head_bytes());
}

/// specs/D2d R2: the role grammar is strict; anything else is refused like
/// any malformed request.
#[test]
fn d2d_r2_role_grammar_is_strict() {
    let cases: Vec<(&str, String)> = vec![
        ("upper-case global", v2("GLOBAL")),
        ("capitalised", v2("Global")),
        ("upper-case turns", v2("TURNS")),
        ("other word", v2("project")),
        ("other word 2", v2("keys")),
        ("singular", v2("turn")),
        ("p- 15 hex", v2("p-0123456789abcde")),
        ("p- 17 hex", v2("p-0123456789abcdef0")),
        ("p- upper-case hex", v2("p-0123456789ABCDEF")),
        ("p- non-hex", v2("p-0123456789abcdeg")),
        ("P- prefix", v2("P-0123456789abcdef")),
        ("p_ prefix", v2("p_0123456789abcdef")),
        ("bare p-", v2("p-")),
        ("store as role", v2(STORE)),
        ("empty role", format!("anchor v2  {STORE} 7 {HEAD_HEX}\n")),
        // A v2 request without its role (the v1 field count).
        (
            "v2 without role",
            format!("anchor v2 {STORE} 7 {HEAD_HEX}\n"),
        ),
        // A role on a v1 request.
        (
            "v1 with role",
            format!("anchor v1 global {STORE} 7 {HEAD_HEX}\n"),
        ),
        (
            "v2 extra field",
            format!("anchor v2 global {STORE} 7 {HEAD_HEX} x\n"),
        ),
        ("v3", format!("anchor v3 global {STORE} 7 {HEAD_HEX}\n")),
        ("V2", format!("anchor V2 global {STORE} 7 {HEAD_HEX}\n")),
        // D2a R2's other rules still hold under v2.
        (
            "v2 seq 0",
            format!("anchor v2 global {STORE} 0 {HEAD_HEX}\n"),
        ),
        (
            "v2 bad store",
            format!("anchor v2 global st_nope 7 {HEAD_HEX}\n"),
        ),
        (
            "v2 upper-case head",
            format!("anchor v2 global {STORE} 7 {}\n", HEAD_HEX.to_uppercase()),
        ),
        (
            "v2 no newline",
            format!("anchor v2 global {STORE} 7 {HEAD_HEX}"),
        ),
    ];
    for (what, l) in &cases {
        assert!(
            parse(l.as_bytes()).is_err(),
            "{what}: {l:?} was accepted, R2 says it is malformed"
        );
    }
}

/// specs/D2d R2: the longest v2 request (project role, seq u64::MAX) fits
/// within D2a's 160-byte limit and is accepted.
#[test]
fn d2d_r2_longest_v2_request_fits() {
    let l = format!("anchor v2 {PROLE} {STORE} {} {HEAD_HEX}\n", u64::MAX);
    assert!(l.len() <= 160, "{} bytes", l.len());
    let r = ok(&l);
    assert_eq!(r.seq, u64::MAX);
    assert_eq!(r.role.as_deref(), Some(PROLE));
}

/// specs/D2d R2: the v2 log line has the role as its 2nd field; the v1
/// line stays 4 fields.
#[test]
fn d2d_r2_entry_line_v2_has_role_v1_unchanged() {
    assert_eq!(
        entry_line(NOW, &ok(&v2("turns"))),
        format!("{NOW} turns {STORE} 7 {HEAD_HEX}\n")
    );
    assert_eq!(
        entry_line(5, &ok(&v2(PROLE))),
        format!("5 {PROLE} {STORE} 7 {HEAD_HEX}\n")
    );
    let l1 = entry_line(NOW, &ok(&v1()));
    assert_eq!(l1, format!("{NOW} {STORE} 7 {HEAD_HEX}\n"));
    assert_eq!(l1.trim_end().split(' ').count(), 4);
}

/// specs/D2d R2: served end to end, a v2 request appends the v2 line and
/// answers `ok`.
#[test]
fn d2d_r2_serve_appends_the_v2_line() {
    let (reply, log) = serve(&v2("global"));
    assert_eq!(reply, "ok\n");
    assert_eq!(
        String::from_utf8(log).expect("utf-8"),
        format!("{NOW} global {STORE} 7 {HEAD_HEX}\n")
    );
}

/// specs/D2d R2: served end to end, a bad role appends nothing and answers
/// `error <reason>`.
#[test]
fn d2d_r2_serve_refuses_a_bad_role() {
    let (reply, log) = serve(&v2("Global"));
    assert!(reply.starts_with("error "), "{reply:?}");
    assert!(reply.len() > "error \n".len(), "a reason: {reply:?}");
    assert!(log.is_empty(), "nothing appended: {log:?}");
}

/// specs/D2d R2, R4 (cross-crate): the daemon's v2 line parses in the
/// helper, and the helper's v2 log line parses in core with its role.
#[test]
fn d2d_r2_core_request_line_round_trips_through_the_helper() {
    use phrone_core::anchor::{parse_log, request_line};
    for role in ["global", "turns", PROLE] {
        for seq in [1u64, 500, u64::MAX] {
            let line = request_line(role, STORE, seq, &head_bytes());
            let r = parse(line.as_bytes())
                .unwrap_or_else(|_| panic!("helper refused core's line {line:?}"));
            assert_eq!(r.role.as_deref(), Some(role));
            assert_eq!(
                (r.store.as_str(), r.seq, r.head),
                (STORE, seq, head_bytes())
            );
            let written = entry_line(NOW, &r);
            let (entries, bad) = parse_log(&written);
            assert_eq!(bad, 0, "{written:?}");
            assert_eq!(entries.len(), 1);
            assert_eq!(entries[0].role.as_deref(), Some(role));
            assert_eq!(entries[0].store, STORE);
            assert_eq!(entries[0].seq, seq);
            assert_eq!(entries[0].time, NOW);
        }
    }
}

/// `handle` on one end of a pair, the request written from the other.
fn serve(req: &str) -> (String, Vec<u8>) {
    let (mut c, s) = UnixStream::pair().expect("pair");
    s.set_read_timeout(Some(Duration::from_secs(2)))
        .expect("server timeout");
    c.set_read_timeout(Some(Duration::from_secs(10)))
        .expect("client timeout");
    c.write_all(req.as_bytes()).expect("write request");
    let server = std::thread::spawn(move || {
        let mut log: Vec<u8> = Vec::new();
        handle(s, OWNER, OWNER, &mut log, || NOW);
        log
    });
    let log = server.join().expect("handle panicked");
    let mut reply = Vec::new();
    let _ = c.read_to_end(&mut reply);
    (String::from_utf8_lossy(&reply).into_owned(), log)
}

/// Mutation gap (D2d run): a v1 or v2 request with the wrong number of
/// fields is refused with that reason, not as an unknown verb.
#[test]
fn d2d_r2_wrong_field_count_names_the_reason() {
    for line in [
        format!("anchor v2 {STORE} 7 {HEAD_HEX}\n"),
        format!("anchor v1 global {STORE} 7 {HEAD_HEX}\n"),
    ] {
        assert_eq!(
            parse(line.as_bytes()).err(),
            Some(anchor::request::Refusal("wrong number of fields".into())),
            "{line:?}"
        );
    }
}

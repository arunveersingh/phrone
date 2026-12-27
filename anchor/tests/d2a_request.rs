//! specs/D2a R1, R2, R4, R5 (helper side, no root): the strict request
//! parser, the log line, and the append-only opener.
//!
//! Written by the test author from the spec only (tests first).
//!
//! Assumed (the spec leaves these open):
//! - `parse` takes the whole line including its `\n` (the wire form R1
//!   shows); every accepted example here ends in exactly one `\n`.
//! - "36 lowercase UUID characters" is the 8-4-4-4-12 text form with
//!   dashes. A 36-character string with the dashes moved is not tested.
//! - "Strict": a trailing space (an empty extra field) and a doubled space
//!   are refused.
//! - Leading zeros in seq (`01`) are not tested: the spec says "not
//!   decimal", and `01` is decimal.
//! - `open_append` sets mode 0644 itself (not left to the umask), and the
//!   file it returns is opened for writing only (R4: never reads the log).

use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;

use anchor::log::{entry_line, open_append};
use anchor::request::{Request, parse};

const STORE: &str = "st_0193f2a4-7b1c-7d2e-8f3a-0123456789ab";
const HEAD_HEX: &str = "3f2a91bc0d44e7a100112233445566778899aabbccddeeff0123456789abcdef";

fn head_bytes() -> [u8; 32] {
    let mut out = [0u8; 32];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(&HEAD_HEX[2 * i..2 * i + 2], 16).expect("hex");
    }
    out
}

fn line(store: &str, seq: &str, head: &str) -> String {
    format!("anchor v1 {store} {seq} {head}\n")
}

#[test]
fn d2a_r1_request_accepts_the_exact_form() {
    let r: Request = parse(line(STORE, "7", HEAD_HEX).as_bytes())
        .unwrap_or_else(|_| panic!("the exact R1 form was refused"));
    assert_eq!(r.store, STORE);
    assert_eq!(r.seq, 7);
    assert_eq!(r.head, head_bytes());
}

#[test]
fn d2a_r1_request_accepts_seq_1_and_u64_max() {
    let r =
        parse(line(STORE, "1", HEAD_HEX).as_bytes()).unwrap_or_else(|_| panic!("seq 1 refused"));
    assert_eq!(r.seq, 1);
    let r = parse(line(STORE, &u64::MAX.to_string(), HEAD_HEX).as_bytes())
        .unwrap_or_else(|_| panic!("seq u64::MAX refused"));
    assert_eq!(r.seq, u64::MAX);
}

#[test]
fn d2a_r2_request_refusals_table() {
    let ok = line(STORE, "7", HEAD_HEX);
    assert!(parse(ok.as_bytes()).is_ok(), "control case refused");
    let long_store_tail = format!("{STORE}0");
    let short_store = &STORE[..STORE.len() - 1];
    let upper_store = STORE.to_uppercase().replacen("ST_", "st_", 1);
    let bad_char_store = STORE.replacen('a', "g", 1);
    let wrong_prefix = STORE.replacen("st_", "sx_", 1);
    let no_prefix = &STORE[3..];
    let upper_head = HEAD_HEX.to_uppercase();
    let short_head = &HEAD_HEX[..63];
    let long_head = format!("{HEAD_HEX}0");
    let bad_char_head = HEAD_HEX.replacen('a', "g", 1);
    let over_u64 = "18446744073709551616".to_string();
    let over_160 = format!("anchor v1 {STORE} 7 {HEAD_HEX} {}\n", "x".repeat(80));
    assert!(over_160.len() > 160);
    let cases: Vec<(&str, String)> = vec![
        // wrong verb or version
        ("wrong verb", format!("anchr v1 {STORE} 7 {HEAD_HEX}\n")),
        (
            "upper-case verb",
            format!("ANCHOR v1 {STORE} 7 {HEAD_HEX}\n"),
        ),
        ("version v2", format!("anchor v2 {STORE} 7 {HEAD_HEX}\n")),
        ("version v0", format!("anchor v0 {STORE} 7 {HEAD_HEX}\n")),
        ("no version", format!("anchor {STORE} 7 {HEAD_HEX}\n")),
        // store
        ("store too long", line(&long_store_tail, "7", HEAD_HEX)),
        ("store too short", line(short_store, "7", HEAD_HEX)),
        ("store upper-case", line(&upper_store, "7", HEAD_HEX)),
        ("store non-hex", line(&bad_char_store, "7", HEAD_HEX)),
        ("store wrong prefix", line(&wrong_prefix, "7", HEAD_HEX)),
        ("store no prefix", line(no_prefix, "7", HEAD_HEX)),
        // seq
        ("seq 0", line(STORE, "0", HEAD_HEX)),
        ("seq negative", line(STORE, "-1", HEAD_HEX)),
        ("seq plus sign", line(STORE, "+1", HEAD_HEX)),
        ("seq decimal point", line(STORE, "1.0", HEAD_HEX)),
        ("seq hex", line(STORE, "0x10", HEAD_HEX)),
        ("seq letters", line(STORE, "seven", HEAD_HEX)),
        ("seq above u64", line(STORE, &over_u64, HEAD_HEX)),
        // head
        ("head upper-case", line(STORE, "7", &upper_head)),
        ("head 63 chars", line(STORE, "7", short_head)),
        ("head 65 chars", line(STORE, "7", &long_head)),
        ("head non-hex", line(STORE, "7", &bad_char_head)),
        // fields
        (
            "extra field",
            format!("anchor v1 {STORE} 7 {HEAD_HEX} extra\n"),
        ),
        ("missing head", format!("anchor v1 {STORE} 7\n")),
        (
            "trailing space",
            format!("anchor v1 {STORE} 7 {HEAD_HEX} \n"),
        ),
        ("double space", format!("anchor v1  {STORE} 7 {HEAD_HEX}\n")),
        ("empty line", "\n".to_string()),
        // length
        ("longer than 160 bytes", over_160),
        ("text before the verb", {
            let mut s = line(STORE, "7", HEAD_HEX);
            s.insert(0, 'x');
            s
        }),
    ];
    for (what, l) in &cases {
        assert!(
            parse(l.as_bytes()).is_err(),
            "{what}: {l:?} was accepted, R2 says it is malformed"
        );
    }
    // Raw bytes that are not UTF-8.
    let mut bytes = line(STORE, "7", HEAD_HEX).into_bytes();
    bytes[0] = 0xff;
    assert!(parse(&bytes).is_err(), "a non-UTF-8 line was accepted");
}

#[test]
fn d2a_r1_entry_line_uses_helper_time_not_request() {
    let r = parse(line(STORE, "42", HEAD_HEX).as_bytes()).unwrap_or_else(|_| panic!("refused"));
    assert_eq!(
        entry_line(1_766_000_000, &r),
        format!("1766000000 {STORE} 42 {HEAD_HEX}\n")
    );
    // Only `now_unix` sets the time.
    assert_eq!(entry_line(5, &r), format!("5 {STORE} 42 {HEAD_HEX}\n"));
}

#[test]
fn d2a_r5_open_append_creates_0644_and_never_truncates() {
    let dir = tempfile_dir();
    let p = dir.join("anchors.log");
    {
        let mut f = open_append(&p).expect("open_append creates the log");
        f.write_all(b"one\n").expect("write");
    }
    let mode = std::fs::metadata(&p).expect("meta").permissions().mode() & 0o777;
    assert_eq!(mode, 0o644, "log mode {mode:o}");
    {
        let mut f = open_append(&p).expect("open_append on an existing log");
        f.write_all(b"two\n").expect("write");
    }
    assert_eq!(
        std::fs::read_to_string(&p).expect("read"),
        "one\ntwo\n",
        "R4: reopening must append, never truncate"
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn d2a_r4_open_append_cannot_read_the_log() {
    let dir = tempfile_dir();
    let p = dir.join("anchors.log");
    std::fs::write(&p, b"existing\n").expect("seed");
    let mut f = open_append(&p).expect("open_append");
    let mut buf = [0u8; 4];
    assert!(
        f.read(&mut buf).is_err(),
        "R4: the helper's log handle must be write-only"
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn d2a_r5_ensure_flag_fails_without_root() {
    if nix::unistd::geteuid().is_root() {
        eprintln!("skipped: running as root (owner-run covers the root case)");
        return;
    }
    let dir = tempfile_dir();
    let p = dir.join("anchors.log");
    std::fs::write(&p, b"").expect("seed");
    assert!(
        anchor::log::ensure_flag(&p).is_err(),
        "R5: the system append-only flag cannot be set without root"
    );
    std::fs::remove_dir_all(&dir).ok();
}

/// A fresh directory under `$TMPDIR` (no tempfile dependency in this crate).
fn tempfile_dir() -> std::path::PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    let d = std::env::temp_dir().join(format!(
        "pha-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    std::fs::create_dir_all(&d).expect("temp dir");
    d
}

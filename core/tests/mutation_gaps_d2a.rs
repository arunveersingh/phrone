//! D2a mutation gaps in `core/src/anchor.rs` (cargo-mutants survivors).
//! Each test names the mutant(s) it kills.

use phrone_core::anchor::{Mismatch, Report, is_store_id, parse_log};

const STORE: &str = "st_0193f2a4-7b1c-7d2e-8f3a-0123456789ab";
const HEAD: &str = "3f2a91bc0d44e7a100112233445566778899aabbccddeeff0123456789abcdef";

fn mm(seq: u64) -> Mismatch {
    Mismatch {
        store: STORE.into(),
        seq,
        time: seq * 10,
    }
}

// Kills core/src/anchor.rs:49:9 (merge -> ()), 49:22 / 50:19 / 54:27
// (`+=` -> `-=` and `*=` on checked, good, other_stores).
#[test]
fn mg_anchor_49_merge_adds_every_count() {
    let mut a = Report {
        checked: 3,
        good: 3,
        mismatches: vec![mm(1)],
        missing: vec![],
        unreadable: vec![],
        other_stores: 3,
        last_anchor_time: Some(10),
        ..Default::default()
    };
    let b = Report {
        checked: 2,
        good: 2,
        mismatches: vec![mm(2)],
        missing: vec![mm(3)],
        unreadable: vec![mm(4)],
        other_stores: 2,
        last_anchor_time: Some(40),
        ..Default::default()
    };
    a.merge(b);
    assert_eq!(a.checked, 5);
    assert_eq!(a.good, 5);
    assert_eq!(a.other_stores, 5);
    assert_eq!(a.mismatches, vec![mm(1), mm(2)]);
    assert_eq!(a.missing, vec![mm(3)]);
    assert_eq!(a.unreadable, vec![mm(4)]);
    assert_eq!(a.last_anchor_time, Some(40));
}

// Kills core/src/anchor.rs:69:9 (`&&` -> `||` in is_store_id): a wrong
// length with valid characters, and the right length with a bad one.
#[test]
fn mg_anchor_69_store_id_needs_length_and_characters() {
    assert!(is_store_id(STORE));
    assert!(!is_store_id("st_0193f2a4"), "too short");
    assert!(
        !is_store_id("st_0193F2A4-7B1C-7D2E-8F3A-0123456789AB"),
        "upper case"
    );
}

// Kills core/src/anchor.rs:77:21 (`||` -> `&&` in parse_seq): `+5` parses
// as a u64 but is not digits only.
#[test]
fn mg_anchor_77_seq_with_a_sign_is_a_bad_line() {
    let (entries, bad) = parse_log(&format!("10 {STORE} +5 {HEAD}\n"));
    assert!(entries.is_empty(), "{entries:?}");
    assert_eq!(bad, 1);
    // Control: the same line with a plain seq is good.
    let (entries, bad) = parse_log(&format!("10 {STORE} 5 {HEAD}\n"));
    assert_eq!((entries.len(), bad), (1, 0));
}

// Kills core/src/anchor.rs:107:47 (second `||` -> `&&` in parse_line):
// a time `+10` parses as a u64 but is not digits only.
#[test]
fn mg_anchor_107_time_with_a_sign_is_a_bad_line() {
    let (entries, bad) = parse_log(&format!("+10 {STORE} 5 {HEAD}\n"));
    assert!(entries.is_empty(), "{entries:?}");
    assert_eq!(bad, 1);
}

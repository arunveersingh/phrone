//! specs/D2a R1, R13, R14, R16 (design §1.3): `phrone_core::anchor`, pure
//! functions over the log text and open stores.
//!
//! Written by the test author from the spec only (tests first).
//!
//! Assumed (the spec gives the names, not every type):
//! - `check(&[Entry], &[(&str, &Store)]) -> Report`.
//! - `Report.checked` counts the entries whose store is open (the ones
//!   R13 checks): `checked == good + mismatches.len() + missing.len()`;
//!   entries for other stores are only in `other_stores`.
//! - `Report.last_anchor_time: Option<u64>`, the time of the newest entry
//!   for an open store (`None` when there is none). Only cases where the
//!   newest entry is also the last line are asserted.
//! - `Mismatch { store: String, seq: u64, time: u64 }`, in log order.
//! - `parse_log` ignores the empty string after a final `\n`; every other
//!   line that is not exactly `<unix-seconds> <store> <seq> <head-hex>`
//!   (store, seq and head as strict as R2) counts as a bad line.

mod common;

use common::{det_store, event, hex, sha256, temp_db};
use phrone_core::anchor::{Entry, Mismatch, Report, check, fingerprint, parse_log, request_line};
use phrone_core::store::Store;

const OTHER: &str = "st_0193f2a4-7b1c-7d2e-8f3a-0123456789ab";

fn store_n(path: &std::path::Path, n: u64) -> Store {
    let mut s = det_store(path);
    for i in 1..=n {
        s.append(event(i)).expect("append");
    }
    s
}

fn head(s: &Store, seq: u64) -> [u8; 32] {
    s.hash_at(seq).expect("hash_at").expect("event at seq")
}

fn line(time: u64, store: &str, seq: u64, h: &[u8; 32]) -> String {
    format!("{time} {store} {seq} {}\n", hex(h))
}

// ---------------------------------------------------------------- parse_log

#[test]
fn d2a_r13_parse_log_reads_every_well_formed_line() {
    let a = sha256(b"a");
    let b = sha256(b"b");
    let text = format!(
        "{}{}",
        line(1_766_000_000, OTHER, 1, &a),
        line(1_766_000_900, OTHER, 12, &b)
    );
    let (entries, bad) = parse_log(&text);
    assert_eq!(bad, 0);
    assert_eq!(entries.len(), 2);
    let e: &Entry = &entries[0];
    assert_eq!(e.time, 1_766_000_000);
    assert_eq!(e.store, OTHER);
    assert_eq!(e.seq, 1);
    assert_eq!(e.head, a);
    assert_eq!(entries[1].time, 1_766_000_900);
    assert_eq!(entries[1].seq, 12);
    assert_eq!(entries[1].head, b);
}

#[test]
fn d2a_r13_parse_log_empty_is_nothing() {
    let (entries, bad) = parse_log("");
    assert!(entries.is_empty());
    assert_eq!(bad, 0);
}

#[test]
fn d2a_r14_parse_log_counts_bad_lines_and_keeps_good_ones() {
    let h = sha256(b"x");
    let hx = hex(&h);
    let good1 = line(10, OTHER, 1, &h);
    let good2 = line(20, OTHER, 2, &h);
    let bad = [
        "garbage\n".to_string(),
        format!("10 st_nope 1 {hx}\n"),
        format!("10 {OTHER} 0 {hx}\n"),
        format!("ten {OTHER} 1 {hx}\n"),
        format!("-1 {OTHER} 1 {hx}\n"),
        format!("10 {OTHER} 1 {}\n", hx.to_uppercase()),
        format!("10 {OTHER} 1 {}\n", &hx[..63]),
        format!("10 {OTHER} 1 {hx} extra\n"),
        format!("10 {OTHER} 1\n"),
        format!("10 {OTHER} 18446744073709551616 {hx}\n"),
    ];
    let mut text = good1.clone();
    for b in &bad {
        text.push_str(b);
    }
    text.push_str(&good2);
    let (entries, n_bad) = parse_log(&text);
    assert_eq!(n_bad, bad.len() as u64, "every malformed line counts");
    assert_eq!(entries.len(), 2, "good lines around bad ones are kept");
    assert_eq!(entries[0].time, 10);
    assert_eq!(entries[1].time, 20);
}

// ---------------------------------------------------------------- check

#[test]
fn d2a_r13_check_good_mismatch_missing_other() {
    let (_d1, p1) = temp_db();
    let (_d2, p2) = temp_db();
    let a = store_n(&p1, 3);
    let b = store_n(&p2, 2);
    let ida = a.store_id().expect("id");
    let idb = b.store_id().expect("id");
    assert_ne!(ida, idb);
    let wrong = sha256(b"not the event");
    let text = [
        line(100, &ida, 1, &head(&a, 1)), // good
        line(101, &ida, 3, &head(&a, 3)), // good
        line(102, &ida, 2, &wrong),       // mismatch
        line(103, &idb, 2, &head(&b, 2)), // good
        line(104, &idb, 5, &wrong),       // missing event
        line(105, OTHER, 1, &wrong),      // other store
        line(106, &idb, 1, &head(&b, 1)), // good
    ]
    .concat();
    let (entries, bad) = parse_log(&text);
    assert_eq!(bad, 0);
    let r: Report = check(&entries, &[(ida.as_str(), &a), (idb.as_str(), &b)]);
    assert_eq!(r.good, 4);
    assert_eq!(r.checked, 6);
    assert_eq!(r.other_stores, 1);
    let m: &Mismatch = &r.mismatches[0];
    assert_eq!(r.mismatches.len(), 1);
    assert_eq!((m.store.as_str(), m.seq, m.time), (ida.as_str(), 2, 102));
    assert_eq!(r.missing.len(), 1);
    let x = &r.missing[0];
    assert_eq!((x.store.as_str(), x.seq, x.time), (idb.as_str(), 5, 104));
    assert_eq!(r.last_anchor_time, Some(106));
}

#[test]
fn d2a_r13_check_all_good_is_clean() {
    let (_d, p) = temp_db();
    let s = store_n(&p, 4);
    let id = s.store_id().expect("id");
    let text: String = (1..=4)
        .map(|q| line(200 + q, &id, q, &head(&s, q)))
        .collect();
    let (entries, _) = parse_log(&text);
    let r = check(&entries, &[(id.as_str(), &s)]);
    assert_eq!(r.checked, 4);
    assert_eq!(r.good, 4);
    assert!(r.mismatches.is_empty());
    assert!(r.missing.is_empty());
    assert_eq!(r.other_stores, 0);
    assert_eq!(r.last_anchor_time, Some(204));
}

#[test]
fn d2a_r14_check_only_other_stores_flags_nothing() {
    let (_d, p) = temp_db();
    let s = store_n(&p, 1);
    let id = s.store_id().expect("id");
    let text = [
        line(1, OTHER, 1, &sha256(b"q")),
        line(2, OTHER, 9, &sha256(b"r")),
    ]
    .concat();
    let (entries, _) = parse_log(&text);
    let r = check(&entries, &[(id.as_str(), &s)]);
    assert_eq!(r.other_stores, 2);
    assert_eq!(r.checked, 0);
    assert_eq!(r.good, 0);
    assert!(r.mismatches.is_empty() && r.missing.is_empty());
    assert_eq!(r.last_anchor_time, None);
}

#[test]
fn d2a_r13_check_rewritten_event_is_mismatch() {
    // Event 2 rewritten in place (bytes, digest and hash column made to
    // match): the anchored head no longer equals hash_at(2).
    let (_d, p) = temp_db();
    let s = store_n(&p, 2);
    let id = s.store_id().expect("id");
    let h2 = head(&s, 2);
    drop(s);
    {
        let c = common::raw(&p);
        common::drop_triggers(&c);
        let mut v = common::statement(&c, 2);
        v["predicate"]["body"]["text"] = serde_json::json!("rewritten");
        common::put_statement_with_fresh_digest(&c, 2, v);
    }
    let s = Store::open_with(&p, common::fixed_clock(), common::seq_ids("z", 1)).expect("reopen");
    let (entries, _) = parse_log(&line(7, &id, 2, &h2));
    let r = check(&entries, &[(id.as_str(), &s)]);
    assert_eq!(r.mismatches.len(), 1, "bytes changed at seq 2");
    assert_eq!(r.good, 0);
}

#[test]
fn d2a_r13_check_truncated_chain_is_missing_event() {
    let (_d, p) = temp_db();
    let s = store_n(&p, 3);
    let id = s.store_id().expect("id");
    let h3 = head(&s, 3);
    drop(s);
    {
        let c = common::raw(&p);
        common::drop_triggers(&c);
        c.execute("DELETE FROM events WHERE seq = 3", [])
            .expect("truncate");
    }
    let s = Store::open_with(&p, common::fixed_clock(), common::seq_ids("z", 1)).expect("reopen");
    let (entries, _) = parse_log(&line(9, &id, 3, &h3));
    let r = check(&entries, &[(id.as_str(), &s)]);
    assert_eq!(r.missing.len(), 1);
    assert_eq!(r.missing[0].seq, 3);
    assert!(r.mismatches.is_empty());
}

// ---------------------------------------------------------------- fingerprint

#[test]
fn d2a_r16_fingerprint_format() {
    let mut h = [0u8; 32];
    h[..8].copy_from_slice(&[0x3f, 0x2a, 0x91, 0xbc, 0x0d, 0x44, 0xe7, 0xa1]);
    for (i, b) in h.iter_mut().enumerate().skip(8) {
        *b = i as u8;
    }
    assert_eq!(fingerprint(&h), "3f2a-91bc-0d44-e7a1");
    assert_eq!(fingerprint(&[0u8; 32]), "0000-0000-0000-0000");
    assert_eq!(fingerprint(&[0xffu8; 32]), "ffff-ffff-ffff-ffff");
}

#[test]
fn d2a_r16_fingerprint_uses_only_the_first_8_bytes() {
    let mut a = [0x11u8; 32];
    let mut b = a;
    b[8] = 0x99;
    b[31] = 0x00;
    assert_eq!(fingerprint(&a), fingerprint(&b));
    a[7] = 0x12;
    assert_eq!(fingerprint(&a), "1111-1111-1111-1112");
    let f = fingerprint(&sha256(b"phrone"));
    assert_eq!(f.len(), 19);
    let groups: Vec<&str> = f.split('-').collect();
    assert_eq!(groups.len(), 4);
    for g in groups {
        assert_eq!(g.len(), 4);
        assert!(
            g.bytes()
                .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
        );
    }
}

// ---------------------------------------------------------------- request_line

#[test]
fn d2a_r1_request_line_exact_form() {
    let h = sha256(b"head");
    assert_eq!(
        // specs/D2d R2, R4: the daemon's request is v2 and names a role.
        request_line("global", OTHER, 42, &h),
        format!("anchor v2 global {OTHER} 42 {}\n", hex(&h))
    );
}

// ---------------------------------------------------------------- review L1

/// Review L1: an event that cannot be read is not a missing event (a
/// transient read error must not raise a mismatch, which would latch).
#[test]
fn d2a_l1_check_unreadable_event_is_not_missing() {
    let (_d, p) = temp_db();
    let s = store_n(&p, 2);
    let id = s.store_id().expect("id");
    let h2 = head(&s, 2);
    drop(s);
    {
        let c = common::raw(&p);
        common::drop_triggers(&c);
        c.execute("UPDATE events SET bytes = 5 WHERE seq = 2", [])
            .expect("make unreadable");
    }
    let s = Store::open_with(&p, common::fixed_clock(), common::seq_ids("z", 1)).expect("reopen");
    let (entries, _) = parse_log(&line(9, &id, 2, &h2));
    let r = check(&entries, &[(id.as_str(), &s)]);
    assert!(r.missing.is_empty(), "{r:?}");
    assert!(r.mismatches.is_empty(), "{r:?}");
    assert_eq!(r.unreadable.len(), 1, "{r:?}");
    assert_eq!(r.unreadable[0].seq, 2);
    assert_eq!(r.checked, 1);
}

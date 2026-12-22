//! specs/V1b R5 (decision 070): `Store::stored_range(after, upto, max)`
//! gives the `(seq, stored bytes)` of the events with `after < seq <= upto`,
//! in sequence order, at most `max` of them. `max = 0` gives none; a range
//! past the last event gives the events that exist.
//!
//! Written by the test author from the spec only (tests first).
//!
//! Not tested: "it reads only those rows" (R5). No interface shows which
//! rows a query touched; the results below are what can be observed.

mod common;

use common::*;
use phrone_core::store::Store;

/// What `stored_range` must give, computed from `stored()` (R5: "equals the
/// matching part of `stored()`").
fn expected(all: &[(u64, Vec<u8>)], after: u64, upto: u64, max: usize) -> Vec<(u64, Vec<u8>)> {
    all.iter()
        .filter(|(s, _)| after < *s && *s <= upto)
        .take(max)
        .cloned()
        .collect()
}

fn store_of(n: u64) -> (tempfile::TempDir, Store) {
    let (d, p) = temp_db();
    store_with(&p, n);
    let s = Store::open(&p).expect("open");
    (d, s)
}

fn seqs(v: &[(u64, Vec<u8>)]) -> Vec<u64> {
    v.iter().map(|(s, _)| *s).collect()
}

/// R5: the bounds: `after` is excluded, `upto` included, sequence order.
#[test]
fn store_stored_range_bounds() {
    let (_d, s) = store_of(10);
    let all = s.stored().expect("stored");
    assert_eq!(all.len(), 10, "precondition");

    let r = s.stored_range(2, 5, 100).expect("range");
    assert_eq!(seqs(&r), vec![3, 4, 5]);
    assert_eq!(r, expected(&all, 2, 5, 100), "bytes as stored");

    // From the start.
    assert_eq!(
        seqs(&s.stored_range(0, 3, 100).expect("range")),
        vec![1, 2, 3]
    );
    // One event.
    assert_eq!(seqs(&s.stored_range(6, 7, 100).expect("range")), vec![7]);
    // after == upto: nothing.
    assert!(s.stored_range(4, 4, 100).expect("range").is_empty());
    // after > upto: nothing.
    assert!(s.stored_range(7, 3, 100).expect("range").is_empty());
    // The whole store.
    assert_eq!(s.stored_range(0, 10, 100).expect("range"), all);
}

/// R5: at most `max` rows, the first ones in sequence order.
#[test]
fn store_stored_range_max_limits_from_the_low_end() {
    let (_d, s) = store_of(10);
    assert_eq!(
        seqs(&s.stored_range(2, 9, 3).expect("range")),
        vec![3, 4, 5]
    );
    assert_eq!(seqs(&s.stored_range(0, 10, 1).expect("range")), vec![1]);
    // max larger than the range.
    assert_eq!(seqs(&s.stored_range(8, 10, 5).expect("range")), vec![9, 10]);
    // The largest max (the daemon's unsliced read uses usize::MAX).
    assert_eq!(
        seqs(&s.stored_range(0, 10, usize::MAX).expect("range")),
        (1..=10).collect::<Vec<u64>>()
    );
}

/// R5: `max = 0` gives none.
#[test]
fn store_stored_range_max_zero_gives_none() {
    let (_d, s) = store_of(5);
    assert!(s.stored_range(0, 5, 0).expect("range").is_empty());
    assert!(s.stored_range(0, u64::MAX, 0).expect("range").is_empty());
    assert!(s.stored_range(2, 3, 0).expect("range").is_empty());
}

/// R5: a range past the last event gives the events that exist.
#[test]
fn store_stored_range_past_the_end() {
    let (_d, s) = store_of(5);
    assert_eq!(
        seqs(&s.stored_range(3, 50, 100).expect("range")),
        vec![4, 5]
    );
    assert_eq!(
        seqs(&s.stored_range(0, u64::MAX, 100).expect("range")),
        vec![1, 2, 3, 4, 5]
    );
    // Wholly past the end.
    assert!(s.stored_range(5, 50, 100).expect("range").is_empty());
    assert!(s.stored_range(9, 50, 100).expect("range").is_empty());
}

/// R5: an empty store gives none, whatever the range.
#[test]
fn store_stored_range_empty_store() {
    let (_d, p) = temp_db();
    let s = det_store(&p);
    assert_eq!(s.last_seq().expect("last_seq"), 0, "precondition: empty");
    assert!(s.stored_range(0, 0, 100).expect("range").is_empty());
    assert!(s.stored_range(0, 10, 100).expect("range").is_empty());
    assert!(
        s.stored_range(0, u64::MAX, usize::MAX)
            .expect("range")
            .is_empty()
    );
}

/// R5: for every small `after`, `upto`, `max`, the answer equals the
/// matching part of `stored()`, bytes included.
#[test]
fn store_stored_range_equals_matching_part_of_stored() {
    let n = 7u64;
    let (_d, s) = store_of(n);
    let all = s.stored().expect("stored");
    assert_eq!(all.len() as u64, n, "precondition");
    for after in 0..=n + 2 {
        for upto in 0..=n + 2 {
            for max in 0..=(n as usize) + 2 {
                let got = s.stored_range(after, upto, max).expect("range");
                assert_eq!(
                    got,
                    expected(&all, after, upto, max),
                    "after={after} upto={upto} max={max}"
                );
            }
        }
    }
}

/// R5: read in consecutive ranges of `max` (as the sliced decisions read
/// does: `after` = the last seq returned), the pieces join up to the whole
/// store, each once, in order.
#[test]
fn store_stored_range_consecutive_pieces_cover_the_store() {
    let (_d, s) = store_of(11);
    let all = s.stored().expect("stored");
    let pin = s.last_seq().expect("last_seq");
    for max in 1..=12usize {
        let mut next = 0u64;
        let mut joined = Vec::new();
        loop {
            let piece = s.stored_range(next, pin, max).expect("range");
            assert!(piece.len() <= max, "max={max}: {} rows", piece.len());
            let Some((last, _)) = piece.last() else {
                break;
            };
            next = *last;
            joined.extend(piece);
        }
        assert_eq!(joined, all, "max={max}");
    }
}

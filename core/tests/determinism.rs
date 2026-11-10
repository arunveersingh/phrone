//! specs/C2 R2b (deterministic in tests, I8): keys, key ids and content
//! nonces come from the key ring's `RandomSource`.

mod common;

use common::*;
use phrone_core::keys::testing::SeqRandom;
use phrone_core::keys::{KeyRing, OsRandom, RandomSource};
use phrone_core::store::{NewEvent, Store};
use serde_json::json;
use std::path::Path;

fn seeded_ring(path: &Path, seed: u64) -> KeyRing {
    KeyRing::open_with(path, master(7), Box::new(SeqRandom(seed))).expect("open_with")
}

fn store_on(db: &Path, ring: KeyRing) -> Store {
    Store::open_with_keys(db, fixed_clock(), seq_ids("d", 1), ring).expect("open_with_keys")
}

fn forget_event() -> NewEvent {
    NewEvent {
        kind: "content.forgotten".to_string(),
        actor: actor(),
        provenance: "human_explicit".to_string(),
        occurred_at: None,
        body: json!({}),
    }
}

/// The same sequence of plain appends, content appends and forgets.
/// Returns the seqs of the content events.
fn feed(s: &mut Store) -> Vec<u64> {
    let mut content_seqs = Vec::new();
    s.append(event(1)).expect("plain append");
    for (i, subj) in [(2, "dec-1"), (3, "dec-2"), (4, "dec-1")] {
        let a = s
            .append_content(event(i), subj, &json!({"text": format!("phrone-det-{i}")}))
            .expect("append_content");
        content_seqs.push(a.seq);
    }
    s.forget("dec-1", forget_event())
        .expect("forget")
        .expect("first forget appends");
    let a = s
        .append_content(event(6), "dec-3", &json!({"text": "phrone-det-6"}))
        .expect("append_content after forget");
    content_seqs.push(a.seq);
    content_seqs
}

#[test]
fn r2b_same_seed_same_clock_same_ids_gives_identical_bytes() {
    let (_d1, p1) = temp_db();
    let (_d2, p2) = temp_db();
    let mut s1 = store_on(&p1, seeded_ring(&keys_path(&p1), 1));
    let mut s2 = store_on(&p2, seeded_ring(&keys_path(&p2), 1));
    let c1 = feed(&mut s1);
    let c2 = feed(&mut s2);
    assert_eq!(c1, c2);

    let b1 = s1.stored().expect("stored 1");
    let b2 = s2.stored().expect("stored 2");
    assert_eq!(b1.len(), 6);
    assert_eq!(b1, b2, "stored bytes differ with the same seeded source");
    assert_eq!(
        s1.verify().expect("verify 1").last_hash,
        s2.verify().expect("verify 2").last_hash
    );
    // Still real encryption: the content decrypts where not forgotten.
    assert_eq!(
        s1.content(*c1.last().expect("seq")).expect("content"),
        Some(json!({"text": "phrone-det-6"}))
    );
}

#[test]
fn r2b_os_random_gives_different_content_bytes() {
    let (_d1, p1) = temp_db();
    let (_d2, p2) = temp_db();
    let mut s1 = store_on(&p1, keyring(&keys_path(&p1), 7));
    let mut s2 = store_on(&p2, keyring(&keys_path(&p2), 7));
    let c1 = feed(&mut s1);
    feed(&mut s2);
    let b1 = s1.stored().expect("stored 1");
    let b2 = s2.stored().expect("stored 2");
    assert_eq!(b1.len(), b2.len());
    // The leading plain event (no randomness) is identical...
    assert_eq!(b1[0], b2[0], "plain event should not depend on the RNG");
    // ...but every content event differs (fresh key, key id and nonce).
    for seq in &c1 {
        let i = usize::try_from(*seq - 1).expect("index");
        assert_eq!(b1[i].0, *seq);
        assert_ne!(
            b1[i].1, b2[i].1,
            "content event seq {seq} identical under OsRandom"
        );
    }
}

#[test]
fn r2b_os_random_explicit_matches_open() {
    // KeyRing::open == open_with(.., OsRandom): both produce working,
    // independent keys.
    let (_d, p) = temp_db();
    let mut kr = KeyRing::open_with(&keys_path(&p), master(7), Box::new(OsRandom)).expect("open");
    let (ia, ka) = kr.key_for("a").expect("a");
    let (ib, kb) = kr.key_for("b").expect("b");
    assert_ne!(ia, ib);
    assert_ne!(ka, kb);
    assert_ne!(ka, [0u8; 32]);
}

#[test]
fn r2b_different_seeds_give_different_keys() {
    let (_d1, p1) = temp_db();
    let (_d2, p2) = temp_db();
    let (_d3, p3) = temp_db();
    let (i1, k1) = seeded_ring(&keys_path(&p1), 1).key_for("dec-1").expect("1");
    let (i2, k2) = seeded_ring(&keys_path(&p2), 2).key_for("dec-1").expect("2");
    let (i3, k3) = seeded_ring(&keys_path(&p3), 1).key_for("dec-1").expect("3");
    assert_ne!(k1, k2, "different seeds, same key");
    assert_ne!(i1, i2, "different seeds, same key id");
    assert_eq!(k1, k3, "same seed should give the same key");
    assert_eq!(i1, i3, "same seed should give the same key id");
}

#[test]
fn r2b_seq_random_is_a_deterministic_stream() {
    let mut a = SeqRandom(42);
    let mut b = SeqRandom(42);
    let mut c = SeqRandom(43);
    let (mut x, mut y, mut z) = ([0u8; 40], [0u8; 40], [0u8; 40]);
    a.fill(&mut x);
    b.fill(&mut y);
    c.fill(&mut z);
    assert_eq!(x, y);
    assert_ne!(x, z);
    assert_ne!(x, [0u8; 40]);
    // The stream advances: the next fill differs from the first.
    let mut x2 = [0u8; 40];
    a.fill(&mut x2);
    assert_ne!(x, x2);
}

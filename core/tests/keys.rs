//! specs/C2 R1 (key ring) and R5 (key bytes gone from keys.db).
//! Decisions 005, 039 §1–2, 041; invariant I6; threats T9, T11.

mod common;

use common::*;
use phrone_core::keys::{KeyError, KeyRing, MasterKey};

fn kdir() -> (tempfile::TempDir, std::path::PathBuf) {
    let (d, db) = temp_db();
    let k = keys_path(&db);
    (d, k)
}

// ---------------------------------------------------------------------------
// R1: create once, return the same key afterwards.
// ---------------------------------------------------------------------------

#[test]
fn r1_key_for_creates_then_returns_same_key() {
    let (_d, p) = kdir();
    let mut kr = keyring(&p, 1);
    let (id1, k1) = kr.key_for("dec-1").expect("key_for");
    let (id2, k2) = kr.key_for("dec-1").expect("key_for again");
    assert_eq!(id1, id2);
    assert_eq!(k1, k2);
    assert_ne!(k1, [0u8; 32], "key must be random, not zero");
    assert!(id1.starts_with("key_"), "key_id format: {id1}");
    assert!(
        is_lower_hex(&id1["key_".len()..], 16),
        "key_id format: {id1}"
    );
}

#[test]
fn r1_key_survives_reopen_with_same_master() {
    let (_d, p) = kdir();
    let (id1, k1) = {
        let mut kr = keyring(&p, 1);
        kr.key_for("dec-1").expect("key_for")
    };
    let mut kr = keyring(&p, 1);
    let (id2, k2) = kr.key_for("dec-1").expect("key_for after reopen");
    assert_eq!(id1, id2);
    assert_eq!(k1, k2);
    assert_eq!(kr.key_by_id(&id1).expect("key_by_id"), Some(k1));
}

#[test]
fn r1_keys_differ_per_subject() {
    let (_d, p) = kdir();
    let mut kr = keyring(&p, 1);
    let (ia, ka) = kr.key_for("a").expect("a");
    let (ib, kb) = kr.key_for("b").expect("b");
    assert_ne!(ia, ib);
    assert_ne!(ka, kb);
}

#[test]
fn r1_keys_differ_across_rings_with_same_master() {
    // Random from the OS RNG: two fresh rings never derive the same key.
    let (_d1, p1) = kdir();
    let (_d2, p2) = kdir();
    let (i1, k1) = keyring(&p1, 1).key_for("same").expect("1");
    let (i2, k2) = keyring(&p2, 1).key_for("same").expect("2");
    assert_ne!(i1, i2);
    assert_ne!(k1, k2);
}

#[test]
fn r1_key_by_id_works_and_unknown_is_none() {
    let (_d, p) = kdir();
    let mut kr = keyring(&p, 1);
    let (ia, ka) = kr.key_for("a").expect("a");
    let (ib, kb) = kr.key_for("b").expect("b");
    assert_eq!(kr.key_by_id(&ia).expect("a"), Some(ka));
    assert_eq!(kr.key_by_id(&ib).expect("b"), Some(kb));
    assert_eq!(
        kr.key_by_id("key_00000000000000000000000000000000")
            .expect("unknown"),
        None
    );
}

#[test]
fn r1_is_forgotten_false_before_destroy() {
    let (_d, p) = kdir();
    let mut kr = keyring(&p, 1);
    kr.key_for("a").expect("a");
    assert!(!kr.is_forgotten("a").expect("is_forgotten"));
}

// ---------------------------------------------------------------------------
// R1: wrong master / tampered wrap fails, never yields a wrong key.
// ---------------------------------------------------------------------------

/// A wrong master never yields a key. Since C2b R3 (and review F1) it is
/// rejected at open, even for a ring created before C2b (no `check` row,
/// simulated by deleting it): the open tries to unwrap an existing key first.
#[test]
fn r1_wrong_master_fails_to_unwrap() {
    let (_d, p) = kdir();
    let (id, k) = keyring(&p, 1).key_for("a").expect("a");
    // Simulate a ring created before C2b: no `check` row.
    raw(&p)
        .execute("DELETE FROM meta WHERE key = 'check'", [])
        .expect("delete check row");
    let wrong = KeyRing::open(&p, master(2));
    assert!(
        matches!(wrong, Err(KeyError::WrongMaster)),
        "wrong master must be rejected at open"
    );
    drop(wrong);
    let kr = keyring(&p, 1);
    assert_eq!(kr.key_by_id(&id).expect("key_by_id"), Some(k));
}

#[test]
fn r1_tampered_wrapped_bytes_fail_to_unwrap() {
    let (_d, p) = kdir();
    let (id, k) = keyring(&p, 1).key_for("a").expect("a");
    let mut w = wrapped_of(&p, "a");
    // Flip a bit in the last byte (inside the AEAD tag or ciphertext).
    let last = w.len() - 1;
    w[last] ^= 0x01;
    let n = raw(&p)
        .execute(
            "UPDATE keys SET wrapped = ?1 WHERE subject = 'a'",
            rusqlite::params![w],
        )
        .expect("tamper");
    assert_eq!(n, 1);

    let mut kr = keyring(&p, 1);
    match kr.key_by_id(&id) {
        Err(_) => {}
        Ok(got) => panic!("tampered wrap: key_by_id gave Ok({got:?}), original {k:?}"),
    }
    assert!(kr.key_for("a").is_err(), "tampered wrap: key_for succeeded");
}

#[test]
fn r1_tampered_nonce_part_fails_to_unwrap() {
    let (_d, p) = kdir();
    let (id, _k) = keyring(&p, 1).key_for("a").expect("a");
    let mut w = wrapped_of(&p, "a");
    w[0] ^= 0x80; // the nonce (stored as nonce‖ct)
    raw(&p)
        .execute(
            "UPDATE keys SET wrapped = ?1 WHERE subject = 'a'",
            rusqlite::params![w],
        )
        .expect("tamper");
    assert!(keyring(&p, 1).key_by_id(&id).is_err());
}

#[test]
fn r1_wrapped_swapped_between_rows_fails() {
    // The wrap is bound to key_id (AAD), so moving b's wrapped bytes into
    // a's row must not unwrap to b's key under a's id.
    let (_d, p) = kdir();
    let (ia, _ka) = {
        let mut kr = keyring(&p, 1);
        let a = kr.key_for("a").expect("a");
        kr.key_for("b").expect("b");
        a
    };
    let wb = wrapped_of(&p, "b");
    raw(&p)
        .execute(
            "UPDATE keys SET wrapped = ?1 WHERE subject = 'a'",
            rusqlite::params![wb],
        )
        .expect("swap");
    assert!(keyring(&p, 1).key_by_id(&ia).is_err());
}

#[test]
fn r1_fixed_master_wrap_unwrap_roundtrip_and_aad() {
    let m = phrone_core::keys::testing::FixedMasterKey([3; 32]);
    let key = [0xabu8; 32];
    let w = m.wrap("key_x", &key).expect("wrap");
    assert!(!contains_bytes(&w, &key), "wrapped bytes contain the key");
    assert_eq!(m.unwrap("key_x", &w).expect("unwrap"), key);
    assert!(m.unwrap("key_y", &w).is_err(), "AAD = key_id not bound");
    let other = phrone_core::keys::testing::FixedMasterKey([4; 32]);
    assert!(other.unwrap("key_x", &w).is_err());
    // Fresh nonce per wrap.
    assert_ne!(m.wrap("key_x", &key).expect("wrap 2"), w);
}

// ---------------------------------------------------------------------------
// R4/R1: destroy.
// ---------------------------------------------------------------------------

#[test]
fn r1_destroy_returns_key_id_once() {
    let (_d, p) = kdir();
    let mut kr = keyring(&p, 1);
    let (id, _) = kr.key_for("a").expect("a");
    assert_eq!(kr.destroy("a").expect("destroy"), Some(id));
    assert_eq!(kr.destroy("a").expect("destroy again"), None);
}

#[test]
fn r1_destroy_unknown_subject_is_none() {
    let (_d, p) = kdir();
    let mut kr = keyring(&p, 1);
    assert_eq!(kr.destroy("never-seen").expect("destroy"), None);
}

#[test]
fn r1_after_destroy_key_is_gone() {
    let (_d, p) = kdir();
    let mut kr = keyring(&p, 1);
    let (ia, _) = kr.key_for("a").expect("a");
    let (ib, kb) = kr.key_for("b").expect("b");
    kr.destroy("a").expect("destroy");

    match kr.key_for("a") {
        Err(KeyError::Destroyed(_)) => {}
        other => panic!("key_for after destroy: expected Destroyed, got {other:?}"),
    }
    assert_eq!(kr.key_by_id(&ia).expect("key_by_id"), None);
    assert!(kr.is_forgotten("a").expect("is_forgotten"));

    // Other subjects untouched.
    assert!(!kr.is_forgotten("b").expect("b"));
    assert_eq!(kr.key_by_id(&ib).expect("b"), Some(kb));
}

#[test]
fn r1_destroy_persists_across_reopen() {
    let (_d, p) = kdir();
    let ia = {
        let mut kr = keyring(&p, 1);
        let (ia, _) = kr.key_for("a").expect("a");
        kr.destroy("a").expect("destroy");
        ia
    };
    let mut kr = keyring(&p, 1);
    assert!(kr.is_forgotten("a").expect("is_forgotten"));
    assert_eq!(kr.key_by_id(&ia).expect("key_by_id"), None);
    assert!(matches!(kr.key_for("a"), Err(KeyError::Destroyed(_))));
}

// ---------------------------------------------------------------------------
// R5: bytes on disk.
// ---------------------------------------------------------------------------

#[test]
fn r5_destroyed_wrapped_bytes_not_in_keys_db_files() {
    let (_d, p) = kdir();
    let mut kr = keyring(&p, 1);
    kr.key_for("a").expect("a");
    kr.key_for("b").expect("b");
    let wa = wrapped_of(&p, "a");
    assert!(wa.len() >= 24 + 32 + 16, "nonce‖ct‖tag, got {}", wa.len());
    // Sanity: the scan can see wrapped bytes on disk before destroy.
    assert!(
        file_holding(&p, &wa).is_some(),
        "positive control: wrapped bytes should be on disk before destroy"
    );

    kr.destroy("a").expect("destroy");
    if let Some(f) = file_holding(&p, &wa) {
        panic!(
            "destroyed wrapped bytes still in {} (ring open)",
            f.display()
        );
    }
    drop(kr);
    if let Some(f) = file_holding(&p, &wa) {
        panic!(
            "destroyed wrapped bytes still in {} (ring closed)",
            f.display()
        );
    }
    // The other subject's wrap is still there.
    assert!(file_holding(&p, &wrapped_of(&p, "b")).is_some());
}

#[test]
fn r5_plaintext_key_never_in_keys_db_files() {
    let (_d, p) = kdir();
    let mut kr = keyring(&p, 1);
    let mut keys: Vec<[u8; 32]> = Vec::new();
    for s in ["a", "b", "c"] {
        keys.push(kr.key_for(s).expect("key_for").1);
    }
    kr.destroy("b").expect("destroy");
    let check = |when: &str| {
        for k in &keys {
            if let Some(f) = file_holding(&p, k) {
                panic!("plaintext key in {} ({when})", f.display());
            }
        }
    };
    check("ring open");
    drop(kr);
    check("ring closed");
}

#[test]
fn r1_keyring_is_its_own_file() {
    let (_d, db) = temp_db();
    let k = keys_path(&db);
    let mut kr: KeyRing = keyring(&k, 1);
    kr.key_for("a").expect("a");
    assert!(k.exists(), "keys.db created at the given path");
    assert!(!db.exists(), "the key ring must not create the event db");
}

//! specs/C2d: keyed fingerprints.
//! R1 HMAC-SHA-256 (RFC 2104, RFC 4231 vectors), R2 keyed fingerprint,
//! R3 the wrapped per-principal secret, R4 independence from forget.
//! Decision 039 §5; threat T18; formal-model §3.

// Rust 1.97 clippy prefers `is_multiple_of`; the assertion text stays as the
// test author wrote it (changing an assertion line needs the owner trailer).
#![allow(clippy::manual_is_multiple_of)]

mod common;

use common::*;
use phrone_core::fingerprint::hmac_sha256;
use phrone_core::keys::testing::{FixedMasterKey, SeqRandom};
use phrone_core::keys::{KeyError, KeyRing, MasterKey};
use rusqlite::OptionalExtension;
use serde_json::json;
use std::path::{Path, PathBuf};

const PREFIX: &str = "hmac-sha256:";

fn kdir() -> (tempfile::TempDir, PathBuf) {
    let (d, db) = temp_db();
    let k = keys_path(&db);
    (d, k)
}

fn unhex(s: &str) -> Vec<u8> {
    assert!(s.len() % 2 == 0, "odd hex length");
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).expect("hex"))
        .collect()
}

fn fp(kr: &mut KeyRing, principal: &str, field: &str, value: &[u8]) -> String {
    kr.fingerprint(principal, field, value)
        .unwrap_or_else(|e| panic!("fingerprint({principal}, {field}): {e:?}"))
}

/// The `(secret_id, wrapped)` row of `principal` in the `secrets` table.
fn secret_row(keys_db: &Path, principal: &str) -> Option<(String, Vec<u8>)> {
    raw(keys_db)
        .query_row(
            "SELECT secret_id, wrapped FROM secrets WHERE principal = ?1",
            [principal],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, Vec<u8>>(1)?)),
        )
        .optional()
        .expect("query secrets")
}

/// Unwrap the stored secret with master `[b; 32]` (the AAD is the secret id).
fn unwrap_secret(keys_db: &Path, principal: &str, b: u8) -> [u8; 32] {
    let (id, w) = secret_row(keys_db, principal).expect("secret row");
    FixedMasterKey([b; 32])
        .unwrap(&id, &w)
        .unwrap_or_else(|e| panic!("unwrap secret {id}: {e:?}"))
}

/// The expected fingerprint, computed independently of the ring.
fn expected_fp(secret: &[u8; 32], field: &str, value: &[u8]) -> String {
    let mut msg = field.as_bytes().to_vec();
    msg.push(0);
    msg.extend_from_slice(value);
    format!("{PREFIX}{}", hex(&hmac_sha256(secret, &msg)))
}

// ---------------------------------------------------------------------------
// R1: RFC 4231 test cases 1, 2, 3, 4, 6, 7 (case 5 truncates; not applicable).
// Expected values copied from RFC 4231 §4.2–§4.8 and cross-checked with
// Python's `hmac` module.
// ---------------------------------------------------------------------------

fn check(key: &[u8], data: &[u8], expected: &str) {
    assert_eq!(hex(&hmac_sha256(key, data)), expected);
}

#[test]
fn r1_rfc4231_case_1() {
    check(
        &[0x0b; 20],
        b"Hi There",
        "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7",
    );
}

#[test]
fn r1_rfc4231_case_2() {
    check(
        b"Jefe",
        b"what do ya want for nothing?",
        "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843",
    );
}

#[test]
fn r1_rfc4231_case_3() {
    check(
        &[0xaa; 20],
        &[0xdd; 50],
        "773ea91e36800e46854db8ebd09181a72959098b3ef8c122d9635514ced565fe",
    );
}

#[test]
fn r1_rfc4231_case_4() {
    check(
        &unhex("0102030405060708090a0b0c0d0e0f10111213141516171819"),
        &[0xcd; 50],
        "82558a389a443c0ea4cc819899f2083a85f0faa3e578f8077a2e3ff46729665b",
    );
}

#[test]
fn r1_rfc4231_case_6() {
    check(
        &[0xaa; 131],
        b"Test Using Larger Than Block-Size Key - Hash Key First",
        "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54",
    );
}

#[test]
fn r1_rfc4231_case_7() {
    check(
        &[0xaa; 131],
        b"This is a test using a larger than block-size key and a larger than block-size data. The key needs to be hashed before being used by the HMAC algorithm.",
        "9b09ffa71b942fcb27635fbcd5b0e944bfdc63644f0713938a7f51535c3a35e2",
    );
}

#[test]
fn r1_key_of_exactly_block_size_is_not_hashed() {
    // RFC 2104 boundary: a key longer than the 64-byte block is hashed first
    // (so it equals the MAC under its hash); a 64-byte key is used as is.
    let k64 = [0x5a; 64];
    let k65 = [0x5a; 65];
    let hashed65 = sha256(&k65);
    assert_eq!(hmac_sha256(&k65, b"m"), hmac_sha256(&hashed65, b"m"));
    assert_ne!(hmac_sha256(&k64, b"m"), hmac_sha256(&sha256(&k64), b"m"));
}

// ---------------------------------------------------------------------------
// R2: keyed fingerprint.
// ---------------------------------------------------------------------------

#[test]
fn r2_deterministic_and_well_formed() {
    let (_d, p) = kdir();
    let mut kr = keyring(&p, 1);
    let a = fp(&mut kr, "owner", "input", b"git push --force");
    let b = fp(&mut kr, "owner", "input", b"git push --force");
    assert_eq!(a, b);
    assert!(a.starts_with(PREFIX), "format: {a}");
    assert!(is_lower_hex(&a[PREFIX.len()..], 32), "format: {a}");
}

#[test]
fn r2_matches_hmac_of_field_nul_value_under_stored_secret() {
    let (_d, p) = kdir();
    let mut kr = keyring(&p, 1);
    let got = fp(&mut kr, "owner", "path", b"/etc/passwd");
    drop(kr);
    let secret = unwrap_secret(&p, "owner", 1);
    assert_eq!(got, expected_fp(&secret, "path", b"/etc/passwd"));
}

#[test]
fn r2_differs_by_principal() {
    let (_d, p) = kdir();
    let mut kr = keyring(&p, 1);
    let a = fp(&mut kr, "owner", "input", b"ls");
    let b = fp(&mut kr, "alice", "input", b"ls");
    assert_ne!(a, b);
}

#[test]
fn r2_differs_by_field_for_identical_value_bytes() {
    let (_d, p) = kdir();
    let mut kr = keyring(&p, 1);
    let path = fp(&mut kr, "owner", "path", b"/usr/bin/rm");
    let input = fp(&mut kr, "owner", "input", b"/usr/bin/rm");
    let author = fp(&mut kr, "owner", "author", b"/usr/bin/rm");
    assert_ne!(path, input);
    assert_ne!(path, author);
    assert_ne!(input, author);
}

#[test]
fn r2_field_value_boundary_is_unambiguous() {
    // ("ab", "c") and ("a", "bc") must not collide: the NUL separator.
    let (_d, p) = kdir();
    let mut kr = keyring(&p, 1);
    assert_ne!(
        fp(&mut kr, "owner", "ab", b"c"),
        fp(&mut kr, "owner", "a", b"bc")
    );
}

#[test]
fn r2_differs_by_value() {
    let (_d, p) = kdir();
    let mut kr = keyring(&p, 1);
    let a = fp(&mut kr, "owner", "input", b"ls");
    let b = fp(&mut kr, "owner", "input", b"ls ");
    let c = fp(&mut kr, "owner", "input", b"");
    assert_ne!(a, b);
    assert_ne!(a, c);
    assert_ne!(b, c);
}

#[test]
fn r2_field_with_nul_is_refused() {
    let (_d, p) = kdir();
    let mut kr = keyring(&p, 1);
    for field in ["in\0put", "\0", "input\0"] {
        match kr.fingerprint("owner", field, b"x") {
            Err(KeyError::Crypto(_)) => {}
            other => panic!("field {field:?}: expected Err(Crypto), got {other:?}"),
        }
    }
}

#[test]
fn r2_value_with_nul_is_fine() {
    let (_d, p) = kdir();
    let mut kr = keyring(&p, 1);
    let a = fp(&mut kr, "owner", "input", b"a\0b");
    let b = fp(&mut kr, "owner", "input", b"a\0c");
    assert_ne!(a, b);
}

// ---------------------------------------------------------------------------
// R3: the secret: created once, wrapped, persistent, master-bound.
// ---------------------------------------------------------------------------

#[test]
fn r3_same_after_reopen_with_same_master() {
    let (_d, p) = kdir();
    let a = fp(&mut keyring(&p, 1), "owner", "input", b"make test");
    let b = fp(&mut keyring(&p, 1), "owner", "input", b"make test");
    assert_eq!(a, b);
}

#[test]
fn r3_secret_created_once_per_principal() {
    let (_d, p) = kdir();
    let mut kr = keyring(&p, 1);
    fp(&mut kr, "owner", "input", b"x");
    let (id1, w1) = secret_row(&p, "owner").expect("row after first use");
    fp(&mut kr, "owner", "path", b"y");
    let (id2, w2) = secret_row(&p, "owner").expect("row after second use");
    assert_eq!(id1, id2);
    assert_eq!(w1, w2, "secret must not be rewrapped on each use");
    assert!(id1.starts_with("sec_"), "secret_id format: {id1}");
    assert!(is_lower_hex(&id1["sec_".len()..], 16), "secret_id: {id1}");
    let n: i64 = raw(&p)
        .query_row("SELECT count(*) FROM secrets", [], |r| r.get(0))
        .expect("count");
    assert_eq!(n, 1);
}

/// A wrong master cannot reach the secret. Since C2b R3 it is rejected at
/// open with `Err(KeyError::WrongMaster)`, before anything is written.
#[test]
fn r3_wrong_master_fails() {
    let (_d, p) = kdir();
    let good = fp(&mut keyring(&p, 1), "owner", "input", b"x");
    match KeyRing::open(&p, Box::new(FixedMasterKey([2; 32]))) {
        Err(KeyError::WrongMaster) => {}
        Err(e) => panic!("wrong master: expected Err(WrongMaster), got Err({e:?})"),
        Ok(_) => panic!("wrong master opened the ring; original {good}"),
    }
    // And it did not replace the stored secret: the right master still works.
    assert_eq!(fp(&mut keyring(&p, 1), "owner", "input", b"x"), good);
}

/// We cannot ask the ring for its secret, but `FixedMasterKey` is public, so
/// the test unwraps the `secrets` row itself. That proves (a) the stored value
/// is a wrap, not the plain key (length 24-byte nonce + 32 + 16-byte tag, and
/// it only opens with the right master and secret id), and (b) the recovered
/// plain secret, being the real HMAC key (checked against the fingerprint),
/// never occurs as a byte run in `keys.db` or its side files.
#[test]
fn r3_plain_secret_never_in_files() {
    let (_d, p) = kdir();
    let mut kr = keyring(&p, 1);
    let got = fp(&mut kr, "owner", "input", b"secret command");
    fp(&mut kr, "alice", "input", b"other");
    drop(kr);

    let (id, w) = secret_row(&p, "owner").expect("secret row");
    assert_ne!(w.len(), 32, "wrapped value has the length of a plain key");
    assert!(w.len() > 32, "wrapped value too short: {}", w.len());
    assert!(
        FixedMasterKey([2; 32]).unwrap(&id, &w).is_err(),
        "wrap opened with the wrong master"
    );
    assert!(
        FixedMasterKey([1; 32]).unwrap("sec_other", &w).is_err(),
        "wrap is not bound to its secret id"
    );

    for principal in ["owner", "alice"] {
        let secret = unwrap_secret(&p, principal, 1);
        assert_ne!(secret, [0u8; 32], "secret must be random");
        if principal == "owner" {
            assert_eq!(got, expected_fp(&secret, "input", b"secret command"));
        }
        assert_eq!(
            file_holding(&p, &secret),
            None,
            "plain secret of {principal} found on disk"
        );
    }
    // The value fingerprinted is not stored either.
    assert_eq!(file_holding(&p, b"secret command"), None);
}

#[test]
fn r3_secrets_differ_per_principal() {
    let (_d, p) = kdir();
    let mut kr = keyring(&p, 1);
    fp(&mut kr, "owner", "input", b"x");
    fp(&mut kr, "alice", "input", b"x");
    drop(kr);
    assert_ne!(unwrap_secret(&p, "owner", 1), unwrap_secret(&p, "alice", 1));
}

#[test]
fn r3_deterministic_under_seq_random() {
    let (_d1, p1) = kdir();
    let (_d2, p2) = kdir();
    let mut a = KeyRing::open_with(&p1, master(1), Box::new(SeqRandom(42))).expect("open a");
    let mut b = KeyRing::open_with(&p2, master(1), Box::new(SeqRandom(42))).expect("open b");
    let fa = fp(&mut a, "owner", "input", b"x");
    let fb = fp(&mut b, "owner", "input", b"x");
    assert_eq!(fa, fb);
    assert_eq!(
        fp(&mut a, "alice", "path", b"/p"),
        fp(&mut b, "alice", "path", b"/p")
    );

    // A different seed gives a different secret.
    let (_d3, p3) = kdir();
    let mut c = KeyRing::open_with(&p3, master(1), Box::new(SeqRandom(43))).expect("open c");
    assert_ne!(fp(&mut c, "owner", "input", b"x"), fa);
}

#[test]
fn r3_fresh_rings_with_os_random_differ() {
    let (_d1, p1) = kdir();
    let (_d2, p2) = kdir();
    assert_ne!(
        fp(&mut keyring(&p1, 1), "owner", "input", b"x"),
        fp(&mut keyring(&p2, 1), "owner", "input", b"x")
    );
}

// ---------------------------------------------------------------------------
// R4: independent of destroy / forget.
// ---------------------------------------------------------------------------

#[test]
fn r4_fingerprint_does_not_create_a_content_key() {
    let (_d, p) = kdir();
    let mut kr = keyring(&p, 1);
    fp(&mut kr, "owner", "input", b"x");
    let n: i64 = raw(&p)
        .query_row(
            "SELECT count(*) FROM keys WHERE subject = 'owner'",
            [],
            |r| r.get(0),
        )
        .expect("count");
    assert_eq!(n, 0, "fingerprint wrote into the content-key table");
    assert!(!kr.is_forgotten("owner").expect("is_forgotten"));
    // A content key for a subject named like the principal is separate.
    let (_, k) = kr.key_for("owner").expect("key_for");
    drop(kr);
    assert_ne!(k, unwrap_secret(&p, "owner", 1));
}

#[test]
fn r4_destroy_of_same_named_subject_keeps_fingerprint() {
    let (_d, p) = kdir();
    let mut kr = keyring(&p, 1);
    let before = fp(&mut kr, "owner", "input", b"rm -rf build");
    kr.key_for("owner").expect("key_for owner");
    kr.key_for("dec-1").expect("key_for dec-1");
    assert!(kr.destroy("owner").expect("destroy owner").is_some());
    assert!(kr.destroy("dec-1").expect("destroy dec-1").is_some());
    assert!(kr.is_forgotten("owner").expect("is_forgotten"));
    assert_eq!(fp(&mut kr, "owner", "input", b"rm -rf build"), before);
    drop(kr);
    assert!(secret_row(&p, "owner").is_some(), "secret row was removed");
    assert_eq!(
        fp(&mut keyring(&p, 1), "owner", "input", b"rm -rf build"),
        before
    );
}

#[test]
fn r4_store_forget_keeps_fingerprint() {
    let (_d, db) = temp_db();
    let kp = keys_path(&db);
    // keyed_store uses master [7; 32] on keys_path(db).
    let before = fp(&mut keyring(&kp, 7), "owner", "author", b"arun");
    {
        let mut s = keyed_store(&db, "a");
        s.append_content(event(1), "owner", &json!({"x": 1}))
            .expect("append_content owner");
        s.append_content(event(2), "dec-1", &json!({"y": 2}))
            .expect("append_content dec-1");
        let forget = |n| phrone_core::store::NewEvent {
            body: json!({"n": n}),
            ..event(n)
        };
        assert!(
            s.forget("owner", forget(10))
                .expect("forget owner")
                .is_some()
        );
        assert!(
            s.forget("dec-1", forget(11))
                .expect("forget dec-1")
                .is_some()
        );
        // A subject that never had a key (tombstone path).
        assert!(
            s.forget("never-written", forget(12))
                .expect("forget never-written")
                .is_some()
        );
    }
    let mut kr = keyring(&kp, 7);
    assert!(kr.is_forgotten("owner").expect("is_forgotten"));
    assert_eq!(fp(&mut kr, "owner", "author", b"arun"), before);
}

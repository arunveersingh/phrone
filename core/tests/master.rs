//! specs/C2b: R2 passphrase mode, R3 wrong-master detection, R4 (the part an
//! integration test can show: any `MasterKey`, not just the test helpers,
//! works with `KeyRing`). Decision 039 §1, §3, §4; threats T11, T16.

mod common;

use common::*;
use phrone_core::keys::testing::{FixedMasterKey, SeqRandom};
use phrone_core::keys::{KdfParams, KeyError, KeyRing, MasterKey};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

fn kdir() -> (tempfile::TempDir, PathBuf) {
    let (d, db) = temp_db();
    let k = keys_path(&db);
    (d, k)
}

/// Cheap Argon2id parameters for tests (R2: tests may pass cheaper ones).
fn cheap() -> KdfParams {
    KdfParams {
        m_kib: 64,
        t_cost: 1,
        p_cost: 1,
    }
}

/// Different (still cheap) parameters, to show the stored ones win on reopen.
fn other_params() -> KdfParams {
    KdfParams {
        m_kib: 128,
        t_cost: 2,
        p_cost: 1,
    }
}

fn open_pass(p: &Path, pass: &[u8], params: KdfParams) -> Result<KeyRing, KeyError> {
    KeyRing::open_with_passphrase(p, pass, params, Box::new(SeqRandom(42)))
}

fn must_open_pass(p: &Path, pass: &[u8], params: KdfParams) -> KeyRing {
    match open_pass(p, pass, params) {
        Ok(kr) => kr,
        Err(e) => panic!("open_with_passphrase: {e:?}"),
    }
}

fn expect_wrong_master(r: Result<KeyRing, KeyError>, what: &str) {
    match r {
        Err(KeyError::WrongMaster) => {}
        Err(e) => panic!("{what}: expected Err(WrongMaster), got Err({e:?})"),
        Ok(_) => panic!("{what}: expected Err(WrongMaster), got Ok"),
    }
}

/// A `meta` value as raw bytes, whether stored as BLOB or TEXT.
fn meta(p: &Path, key: &str) -> Option<Vec<u8>> {
    use rusqlite::OptionalExtension;
    use rusqlite::types::Value as Sql;
    let v: Option<Sql> = raw(p)
        .query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0))
        .optional()
        .expect("query meta");
    v.map(|v| match v {
        Sql::Blob(b) => b,
        Sql::Text(t) => t.into_bytes(),
        other => panic!("meta {key}: unexpected type {other:?}"),
    })
}

/// The check constant from design.md: b"phrone-master-check-v1" padded to 32.
fn check_constant() -> [u8; 32] {
    let mut c = [0u8; 32];
    let s = b"phrone-master-check-v1";
    c[..s.len()].copy_from_slice(s);
    c
}

// ---------------------------------------------------------------------------
// R3: wrong-master detection.
// ---------------------------------------------------------------------------

#[test]
fn r3_new_ring_stores_check_row() {
    let (_d, p) = kdir();
    drop(keyring(&p, 1));
    let check = meta(&p, "check").expect("meta row 'check' after first open");
    // A wrap: 24-byte nonce + ciphertext + 16-byte tag, not the plain constant.
    assert_eq!(
        check.len(),
        24 + 32 + 16,
        "check is a wrapped 32-byte value"
    );
    assert!(
        !contains_bytes(&check, b"phrone-master-check-v1"),
        "check value must be wrapped, not plain"
    );
    // It unwraps under the master with id "check" to the documented constant.
    let plain = FixedMasterKey([1; 32])
        .unwrap("check", &check)
        .expect("check unwraps with the right master");
    assert_eq!(plain, check_constant());
    assert!(FixedMasterKey([2; 32]).unwrap("check", &check).is_err());
}

#[test]
fn r3_check_row_written_once() {
    let (_d, p) = kdir();
    drop(keyring(&p, 1));
    let c1 = meta(&p, "check").expect("check");
    drop(keyring(&p, 1));
    let c2 = meta(&p, "check").expect("check");
    assert_eq!(c1, c2, "check must not be rewritten on reopen");
}

#[test]
fn r3_wrong_master_open_fails() {
    let (_d, p) = kdir();
    drop(keyring(&p, 1));
    expect_wrong_master(KeyRing::open(&p, master(2)), "KeyRing::open");
}

#[test]
fn r3_wrong_master_open_with_fails() {
    let (_d, p) = kdir();
    drop(keyring(&p, 1));
    expect_wrong_master(
        KeyRing::open_with(&p, master(2), Box::new(SeqRandom(7))),
        "KeyRing::open_with",
    );
}

#[test]
fn r3_wrong_master_writes_nothing() {
    let (_d, p) = kdir();
    {
        let mut kr = keyring(&p, 1);
        kr.key_for("dec-1").expect("key_for");
        kr.fingerprint("owner", "input", b"x").expect("fingerprint");
    }
    let before = file_and_sidecars(&p);
    assert!(!before.is_empty());
    expect_wrong_master(KeyRing::open(&p, master(2)), "open");
    expect_wrong_master(
        KeyRing::open_with(&p, master(3), Box::new(SeqRandom(1))),
        "open_with",
    );
    let after = file_and_sidecars(&p);
    assert_eq!(
        before.iter().map(|(p, _)| p).collect::<Vec<_>>(),
        after.iter().map(|(p, _)| p).collect::<Vec<_>>(),
        "a failed open must not create or remove side files"
    );
    for ((path, b), (_, a)) in before.iter().zip(after.iter()) {
        assert!(
            b == a,
            "{} changed after a wrong-master open",
            path.display()
        );
    }
}

#[test]
fn r3_right_master_still_works_after_wrong_one() {
    let (_d, p) = kdir();
    let (id, k, fp) = {
        let mut kr = keyring(&p, 1);
        let (id, k) = kr.key_for("dec-1").expect("key_for");
        let fp = kr.fingerprint("owner", "input", b"x").expect("fp");
        (id, k, fp)
    };
    expect_wrong_master(KeyRing::open(&p, master(2)), "open");
    let mut kr = keyring(&p, 1);
    assert_eq!(kr.key_for("dec-1").expect("key_for"), (id.clone(), k));
    assert_eq!(kr.key_by_id(&id).expect("key_by_id"), Some(k));
    assert_eq!(kr.fingerprint("owner", "input", b"x").expect("fp"), fp);
}

#[test]
fn r3_wrong_master_on_empty_ring_fails() {
    // Even a ring with no content keys yet is bound to its first master.
    let (_d, p) = kdir();
    drop(keyring(&p, 1));
    expect_wrong_master(KeyRing::open(&p, master(9)), "open on empty ring");
}

// ---------------------------------------------------------------------------
// R2: passphrase mode.
// ---------------------------------------------------------------------------

#[test]
fn r2_default_params_are_production_strength() {
    let d = KdfParams::default();
    assert!(d.m_kib >= 65536, "memory >= 64 MiB, got {} KiB", d.m_kib);
    assert_eq!(d.t_cost, 3);
    assert_eq!(d.p_cost, 1);
}

#[test]
fn r2_first_open_stores_salt_and_params() {
    let (_d, p) = kdir();
    drop(must_open_pass(&p, b"correct horse", cheap()));
    let salt = meta(&p, "kdf_salt").expect("kdf_salt row");
    assert_eq!(salt.len(), 16, "salt is 16 bytes");
    assert_ne!(salt, vec![0u8; 16], "salt must be random");
    let params = meta(&p, "kdf_params").expect("kdf_params row");
    let v: serde_json::Value = serde_json::from_slice(&params).expect("kdf_params is JSON");
    assert!(v.is_object(), "kdf_params is a JSON object: {v}");
    assert!(
        meta(&p, "check").is_some(),
        "passphrase ring has a check row"
    );
}

#[test]
fn r2_same_passphrase_reopens_same_keys() {
    let (_d, p) = kdir();
    let (id, k, fp) = {
        let mut kr = must_open_pass(&p, b"correct horse", cheap());
        let (id, k) = kr.key_for("dec-1").expect("key_for");
        let fp = kr.fingerprint("owner", "input", b"x").expect("fp");
        (id, k, fp)
    };
    let salt = meta(&p, "kdf_salt").expect("salt");
    let mut kr = must_open_pass(&p, b"correct horse", cheap());
    assert_eq!(kr.key_for("dec-1").expect("key_for"), (id, k));
    assert_eq!(kr.fingerprint("owner", "input", b"x").expect("fp"), fp);
    drop(kr);
    assert_eq!(meta(&p, "kdf_salt").expect("salt"), salt, "salt reused");
}

#[test]
fn r2_wrong_passphrase_fails() {
    let (_d, p) = kdir();
    {
        let mut kr = must_open_pass(&p, b"correct horse", cheap());
        kr.key_for("dec-1").expect("key_for");
    }
    let before = file_and_sidecars(&p);
    expect_wrong_master(open_pass(&p, b"battery staple", cheap()), "wrong pass");
    expect_wrong_master(open_pass(&p, b"", cheap()), "empty pass");
    let after = file_and_sidecars(&p);
    assert!(before == after, "a failed passphrase open must not write");
    // And the right one still works.
    drop(must_open_pass(&p, b"correct horse", cheap()));
}

#[test]
fn r2_stored_params_win_on_reopen() {
    let (_d, p) = kdir();
    let (id, k) = {
        let mut kr = must_open_pass(&p, b"correct horse", cheap());
        kr.key_for("dec-1").expect("key_for")
    };
    let params = meta(&p, "kdf_params").expect("params");
    // Different params passed on reopen are ignored: the ring still opens.
    let mut kr = must_open_pass(&p, b"correct horse", other_params());
    assert_eq!(kr.key_for("dec-1").expect("key_for"), (id, k));
    drop(kr);
    assert_eq!(
        meta(&p, "kdf_params").expect("params"),
        params,
        "stored params must not be overwritten"
    );
}

#[test]
fn r2_stored_params_reflect_creation_params() {
    // Rings created with different params store different kdf_params.
    let (_d1, p1) = kdir();
    let (_d2, p2) = kdir();
    drop(must_open_pass(&p1, b"pw", cheap()));
    drop(must_open_pass(&p2, b"pw", other_params()));
    assert_ne!(meta(&p1, "kdf_params"), meta(&p2, "kdf_params"));
}

#[test]
fn r2_fresh_rings_get_fresh_salts() {
    let (_d1, p1) = kdir();
    let (_d2, p2) = kdir();
    // The salt is random (from the ring's rng, or the OS); distinct seeds
    // here, so the two rings must get different salts.
    let mut a = KeyRing::open_with_passphrase(&p1, b"same", cheap(), Box::new(SeqRandom(1)))
        .unwrap_or_else(|e| panic!("open a: {e:?}"));
    let mut b = KeyRing::open_with_passphrase(&p2, b"same", cheap(), Box::new(SeqRandom(2)))
        .unwrap_or_else(|e| panic!("open b: {e:?}"));
    let (_, ka) = a.key_for("dec-1").expect("a");
    let (_, kb) = b.key_for("dec-1").expect("b");
    assert_ne!(ka, kb, "same passphrase, different rings: different keys");
    drop((a, b));
    assert_ne!(
        meta(&p1, "kdf_salt").expect("salt 1"),
        meta(&p2, "kdf_salt").expect("salt 2"),
        "salts must differ"
    );
}

#[test]
fn r2_passphrase_never_in_files() {
    let (_d, p) = kdir();
    let pass: &[u8] = b"zz-unique-passphrase-9f3a1c";
    {
        let mut kr = must_open_pass(&p, pass, cheap());
        kr.key_for("dec-1").expect("key_for");
        kr.fingerprint("owner", "input", b"x").expect("fp");
    }
    drop(must_open_pass(&p, pass, cheap()));
    assert_eq!(file_holding(&p, pass), None, "passphrase found in keys.db");
}

#[test]
fn r2_passphrase_ring_rejects_fixed_master() {
    // A passphrase ring's check is bound to the derived key, not to some
    // arbitrary master key.
    let (_d, p) = kdir();
    drop(must_open_pass(&p, b"correct horse", cheap()));
    expect_wrong_master(KeyRing::open(&p, master(1)), "fixed master on pass ring");
}

// ---------------------------------------------------------------------------
// R3 applies to every master; R4: KeyRing works with a MasterKey that is not
// from `keys::testing` (the production surface is usable without the
// feature's helpers). That the default build *lacks* `keys::testing` cannot
// be shown from an integration test (dev-dependencies enable `testing`); it
// needs a compile_fail doctest or a `cargo check` step.
// ---------------------------------------------------------------------------

/// A toy authenticated wrap, written here without `keys::testing`:
/// `key XOR H(secret|id|"pad") || H(secret|id|key)[..16]`.
struct LocalMaster([u8; 32]);

impl LocalMaster {
    fn pad(&self, id: &str) -> [u8; 32] {
        let mut h = Sha256::new();
        h.update(self.0);
        h.update(id.as_bytes());
        h.update(b"pad");
        h.finalize().into()
    }
    fn tag(&self, id: &str, key: &[u8; 32]) -> [u8; 16] {
        let mut h = Sha256::new();
        h.update(self.0);
        h.update(id.as_bytes());
        h.update(key);
        let d: [u8; 32] = h.finalize().into();
        let mut t = [0u8; 16];
        t.copy_from_slice(&d[..16]);
        t
    }
}

impl MasterKey for LocalMaster {
    fn wrap(&self, key_id: &str, key: &[u8; 32]) -> Result<Vec<u8>, KeyError> {
        let pad = self.pad(key_id);
        let mut out: Vec<u8> = key.iter().zip(pad.iter()).map(|(a, b)| a ^ b).collect();
        out.extend_from_slice(&self.tag(key_id, key));
        Ok(out)
    }
    fn unwrap(&self, key_id: &str, wrapped: &[u8]) -> Result<[u8; 32], KeyError> {
        if wrapped.len() != 48 {
            return Err(KeyError::Crypto("bad length".into()));
        }
        let pad = self.pad(key_id);
        let mut key = [0u8; 32];
        for (i, k) in key.iter_mut().enumerate() {
            *k = wrapped[i] ^ pad[i];
        }
        if self.tag(key_id, &key)[..] != wrapped[32..] {
            return Err(KeyError::Crypto("bad tag".into()));
        }
        Ok(key)
    }
}

#[test]
fn r4_keyring_works_with_local_master() {
    let (_d, p) = kdir();
    let (id, k) = {
        let mut kr = match KeyRing::open(&p, Box::new(LocalMaster([5; 32]))) {
            Ok(kr) => kr,
            Err(e) => panic!("open with local master: {e:?}"),
        };
        kr.key_for("dec-1").expect("key_for")
    };
    assert!(meta(&p, "check").is_some(), "check stored for any master");
    let mut kr = match KeyRing::open(&p, Box::new(LocalMaster([5; 32]))) {
        Ok(kr) => kr,
        Err(e) => panic!("reopen with local master: {e:?}"),
    };
    assert_eq!(kr.key_for("dec-1").expect("key_for"), (id, k));
}

#[test]
fn r3_wrong_local_master_fails() {
    let (_d, p) = kdir();
    drop(
        KeyRing::open(&p, Box::new(LocalMaster([5; 32]))).unwrap_or_else(|e| panic!("open: {e:?}")),
    );
    let before = file_and_sidecars(&p);
    expect_wrong_master(
        KeyRing::open(&p, Box::new(LocalMaster([6; 32]))),
        "wrong local master",
    );
    assert!(
        before == file_and_sidecars(&p),
        "failed open wrote to keys.db"
    );
}

// ---------------------------------------------------------------------------
// Review F2: tampered `kdf_params` must be bounds-checked before Argon2 runs.
// Bounds: m_kib <= 4194304 (4 GiB), t_cost <= 64, p_cost <= 16.
// ---------------------------------------------------------------------------

/// Overwrite one field of the stored `kdf_params` JSON, keeping the column's
/// storage type (BLOB or TEXT).
fn tamper_kdf_param(p: &Path, field: &str, value: u64) {
    use rusqlite::types::Value as Sql;
    let conn = raw(p);
    let old: Sql = conn
        .query_row("SELECT value FROM meta WHERE key = 'kdf_params'", [], |r| {
            r.get(0)
        })
        .expect("kdf_params row");
    let bytes = match &old {
        Sql::Blob(b) => b.clone(),
        Sql::Text(t) => t.clone().into_bytes(),
        other => panic!("kdf_params: unexpected type {other:?}"),
    };
    let mut v: serde_json::Value = serde_json::from_slice(&bytes).expect("kdf_params JSON");
    v[field] = serde_json::Value::from(value);
    let new = serde_json::to_vec(&v).expect("to_vec");
    let new = match old {
        Sql::Text(_) => Sql::Text(String::from_utf8(new).expect("utf8")),
        _ => Sql::Blob(new),
    };
    let n = conn
        .execute(
            "UPDATE meta SET value = ?1 WHERE key = 'kdf_params'",
            rusqlite::params![new],
        )
        .expect("update kdf_params");
    assert_eq!(n, 1);
}

fn expect_out_of_range(r: Result<KeyRing, KeyError>, what: &str) {
    match r {
        Err(KeyError::Crypto(msg)) => assert!(
            msg.contains("out of range"),
            "{what}: Crypto error must mention 'out of range', got {msg:?}"
        ),
        Err(e) => panic!("{what}: expected Err(Crypto(\"..out of range..\")), got Err({e:?})"),
        Ok(_) => panic!("{what}: tampered kdf_params accepted"),
    }
}

/// A passphrase ring with cheap params, then one field tampered.
fn tampered_ring(field: &str, value: u64) -> (tempfile::TempDir, PathBuf) {
    let (d, p) = kdir();
    drop(must_open_pass(&p, b"correct horse", cheap()));
    tamper_kdf_param(&p, field, value);
    (d, p)
}

#[test]
fn f2_t_cost_above_bound_rejected() {
    // 65 passes over 64 KiB is still fast if the check is missing.
    let (_d, p) = tampered_ring("t_cost", 65);
    let before = file_and_sidecars(&p);
    expect_out_of_range(open_pass(&p, b"correct horse", cheap()), "t_cost = 65");
    assert!(
        before == file_and_sidecars(&p),
        "rejected open wrote to keys.db"
    );
}

#[test]
fn f2_p_cost_above_bound_rejected() {
    let (_d, p) = tampered_ring("p_cost", 17);
    expect_out_of_range(open_pass(&p, b"correct horse", cheap()), "p_cost = 17");
}

#[test]
fn f2_m_kib_above_bound_rejected() {
    let (_d, p) = tampered_ring("m_kib", 4_194_305);
    expect_out_of_range(open_pass(&p, b"correct horse", cheap()), "m_kib = 4194305");
}

#[test]
fn f2_values_beyond_u32_or_argon2_limits_rejected() {
    // Only values that are safe even before the fix (they never reach a long
    // derivation): above u32, and lanes beyond Argon2's own limit. u32::MAX
    // for t_cost / m_kib is deliberately NOT used (hang / ~4 TiB allocation).
    for (field, value) in [
        ("m_kib", u64::from(u32::MAX) + 1),
        ("t_cost", u64::from(u32::MAX) + 1),
        ("p_cost", u64::from(u32::MAX)),
    ] {
        let (_d, p) = tampered_ring(field, value);
        match open_pass(&p, b"correct horse", cheap()) {
            Err(KeyError::Crypto(_)) => {}
            Err(e) => panic!("{field} = {value}: expected Err(Crypto), got Err({e:?})"),
            Ok(_) => panic!("{field} = {value}: accepted"),
        }
    }
}

#[test]
fn f2_p_cost_at_bound_accepted() {
    // Argon2 needs m_kib >= 8 * p_cost, so 128 KiB for 16 lanes.
    let (_d, p) = kdir();
    let at_bound = KdfParams {
        m_kib: 128,
        t_cost: 1,
        p_cost: 16,
    };
    let (id, k) = {
        let mut kr = must_open_pass(&p, b"correct horse", at_bound);
        kr.key_for("dec-1").expect("key_for")
    };
    let mut kr = must_open_pass(&p, b"correct horse", cheap());
    assert_eq!(kr.key_for("dec-1").expect("key_for"), (id, k));
}

#[test]
fn f2_t_cost_at_bound_passes_the_check() {
    // t_cost = 64 is in range: the parser accepts it and Argon2 runs (64
    // passes over 64 KiB, fast). The derived key then differs from the one
    // the ring was made with, so the result is WrongMaster, not "out of range".
    let (_d, p) = tampered_ring("t_cost", 64);
    expect_wrong_master(open_pass(&p, b"correct horse", cheap()), "t_cost = 64");
}

// ---------------------------------------------------------------------------
// Review F1: a keys.db without a `check` row (made before C2b) but holding
// wrapped keys or secrets must not get locked to a wrong master. The open
// first unwraps one existing wrap; only then is `check` written.
// ---------------------------------------------------------------------------

fn delete_check(p: &Path) {
    let n = raw(p)
        .execute("DELETE FROM meta WHERE key = 'check'", [])
        .expect("delete check");
    assert_eq!(n, 1, "expected a check row to delete");
}

#[test]
fn f1_legacy_ring_with_keys_rejects_wrong_master() {
    let (_d, p) = kdir();
    let (id, k) = keyring(&p, 1).key_for("a").expect("key_for");
    delete_check(&p);
    let before = file_and_sidecars(&p);
    expect_wrong_master(KeyRing::open(&p, master(2)), "open [2;32]");
    expect_wrong_master(
        KeyRing::open_with(&p, master(3), Box::new(SeqRandom(5))),
        "open_with [3;32]",
    );
    assert!(
        before == file_and_sidecars(&p),
        "a rejected open of a legacy ring must not write"
    );
    assert_eq!(
        meta(&p, "check"),
        None,
        "no check row written by a wrong master"
    );
    // The right master opens it, writes the check row, and keeps the key.
    let mut kr = keyring(&p, 1);
    assert_eq!(kr.key_for("a").expect("key_for"), (id.clone(), k));
    assert_eq!(kr.key_by_id(&id).expect("key_by_id"), Some(k));
    drop(kr);
    let check = meta(&p, "check").expect("check row after right-master open");
    assert_eq!(
        FixedMasterKey([1; 32])
            .unwrap("check", &check)
            .expect("unwrap"),
        check_constant()
    );
    // And from now on the wrong master is rejected by the check row.
    expect_wrong_master(KeyRing::open(&p, master(2)), "open [2;32] after check");
}

#[test]
fn f1_legacy_ring_with_only_secret_rejects_wrong_master() {
    let (_d, p) = kdir();
    let fp = keyring(&p, 1)
        .fingerprint("owner", "input", b"x")
        .expect("fingerprint");
    let n: i64 = raw(&p)
        .query_row("SELECT count(*) FROM keys", [], |r| r.get(0))
        .expect("count keys");
    assert_eq!(n, 0, "setup: no content keys, only a secret");
    delete_check(&p);
    let before = file_and_sidecars(&p);
    expect_wrong_master(KeyRing::open(&p, master(2)), "open [2;32]");
    assert!(
        before == file_and_sidecars(&p),
        "a rejected open of a legacy ring must not write"
    );
    assert_eq!(
        meta(&p, "check"),
        None,
        "no check row written by a wrong master"
    );
    let mut kr = keyring(&p, 1);
    assert_eq!(kr.fingerprint("owner", "input", b"x").expect("fp"), fp);
    drop(kr);
    assert!(
        meta(&p, "check").is_some(),
        "check row after right-master open"
    );
    expect_wrong_master(KeyRing::open(&p, master(2)), "open [2;32] after check");
}

#[test]
fn f1_legacy_ring_destroyed_keys_only_then_secret_used() {
    // A destroyed key has no wrap (wrapped is NULL); the open must skip it
    // and use the secret instead.
    let (_d, p) = kdir();
    {
        let mut kr = keyring(&p, 1);
        kr.key_for("a").expect("key_for");
        kr.destroy("a").expect("destroy");
        kr.fingerprint("owner", "input", b"x").expect("fp");
    }
    delete_check(&p);
    let before = file_and_sidecars(&p);
    expect_wrong_master(KeyRing::open(&p, master(2)), "open [2;32]");
    assert!(before == file_and_sidecars(&p), "rejected open wrote");
    drop(keyring(&p, 1));
}

#[test]
fn f1_empty_ring_bound_to_first_master() {
    // No keys, no secrets, no check: the first master that opens it wins.
    let (_d, p) = kdir();
    drop(keyring(&p, 1));
    delete_check(&p);
    drop(keyring(&p, 4));
    assert!(
        meta(&p, "check").is_some(),
        "first open writes the check row"
    );
    expect_wrong_master(KeyRing::open(&p, master(1)), "open [1;32] after [4;32]");
    drop(keyring(&p, 4));
}

// ---------------------------------------------------------------------------
// Mutation-testing gaps (R3, F2).
// ---------------------------------------------------------------------------

/// Overwrite `meta.check` with `bytes`, keeping the column's storage type.
fn replace_check(p: &Path, bytes: Vec<u8>) {
    use rusqlite::types::Value as Sql;
    let conn = raw(p);
    let old: Sql = conn
        .query_row("SELECT value FROM meta WHERE key = 'check'", [], |r| {
            r.get(0)
        })
        .expect("check row");
    let new = match old {
        Sql::Blob(_) => Sql::Blob(bytes),
        other => panic!("check: expected BLOB, got {other:?}"),
    };
    let n = conn
        .execute(
            "UPDATE meta SET value = ?1 WHERE key = 'check'",
            rusqlite::params![new],
        )
        .expect("update check");
    assert_eq!(n, 1);
}

#[test]
fn r3_check_row_with_other_value_is_rejected() {
    // A check row that unwraps fine under the right master but holds a value
    // other than the documented constant must still be rejected (R3).
    let (_d, p) = kdir();
    drop(keyring(&p, 1));
    let forged = FixedMasterKey([1; 32])
        .wrap("check", &[9u8; 32])
        .expect("wrap");
    replace_check(&p, forged);
    expect_wrong_master(
        KeyRing::open(&p, master(1)),
        "check holds a valid wrap of the wrong value",
    );
}

#[test]
fn f2_large_but_valid_m_kib_is_accepted_by_the_parser() {
    // 4096 KiB is far below the 4194304 bound and costs only 4 MiB. The parser
    // must accept it; the derived key differs, so the result is WrongMaster.
    let (_d, p) = tampered_ring("m_kib", 4096);
    expect_wrong_master(open_pass(&p, b"correct horse", cheap()), "m_kib = 4096");
}

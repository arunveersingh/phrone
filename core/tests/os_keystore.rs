//! specs/C2b R1 + R6: the real OS keystore master. Owner-run only:
//! `cargo test -p phrone-core --features testing -- --ignored os_keystore`.
//! Never runs in CI (macOS may show a Keychain dialog).
//!
//! Clean-up: the test creates, reads and deletes (R6) its entries
//! `phrone-test-<random>` / `owner` and `other` with
//! `OsKeystoreMaster::delete`. If it panics before the end, remove them by
//! hand (macOS: Keychain Access, search "phrone-test-").

use phrone_core::keys::{KeyRing, MasterKey, OsKeystoreMaster};

fn unique_service() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("phrone-test-{}-{nanos:x}", std::process::id())
}

#[test]
#[ignore = "pending(owner-run: touches the real OS keystore)"]
fn os_keystore_load_or_create_returns_same_key() {
    let service = unique_service();
    let a = OsKeystoreMaster::load_or_create(&service, "owner")
        .unwrap_or_else(|e| panic!("create: {e:?}"));
    let b = OsKeystoreMaster::load_or_create(&service, "owner")
        .unwrap_or_else(|e| panic!("load: {e:?}"));
    // Review F4 (first-run race): `load_or_create` reads the entry back after
    // `set_password` and uses what the keystore holds (core/src/keys.rs), so
    // two first runs converge on one key. `b` is that read-back path; the
    // wraps must open both ways.
    let key = [0x5au8; 32];
    let wrapped = a.wrap("k1", &key).expect("wrap");
    assert_eq!(b.unwrap("k1", &wrapped).expect("unwrap with reloaded"), key);
    let wrapped_b = b.wrap("k1", &key).expect("wrap with reloaded");
    assert_eq!(a.unwrap("k1", &wrapped_b).expect("unwrap with first"), key);
    // A key ring made under `a` reopens under a fresh load (check row, R3).
    let dir = tempfile::tempdir().expect("temp dir");
    let kp = dir.path().join("keys.db");
    let (id, k) = KeyRing::open(&kp, Box::new(a))
        .unwrap_or_else(|e| panic!("open with first: {e:?}"))
        .key_for("dec-1")
        .expect("key_for");
    let again = OsKeystoreMaster::load_or_create(&service, "owner")
        .unwrap_or_else(|e| panic!("load again: {e:?}"));
    let mut kr = KeyRing::open(&kp, Box::new(again))
        .unwrap_or_else(|e| panic!("reopen with reloaded master: {e:?}"));
    assert_eq!(kr.key_for("dec-1").expect("key_for"), (id, k));
    // Bound to the key id (AAD "phrone-wrap|" + id).
    assert!(b.unwrap("k2", &wrapped).is_err());
    // A different account is a different key.
    let c = OsKeystoreMaster::load_or_create(&service, "other")
        .unwrap_or_else(|e| panic!("create other: {e:?}"));
    assert!(c.unwrap("k1", &wrapped).is_err());
    OsKeystoreMaster::delete(&service, "owner").unwrap_or_else(|e| panic!("delete owner: {e:?}"));
    OsKeystoreMaster::delete(&service, "other").unwrap_or_else(|e| panic!("delete other: {e:?}"));
}

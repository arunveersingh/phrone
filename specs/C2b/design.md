# C2b — Design

## Public API
```rust
// phrone_core::keys
#[derive(Debug)] pub enum KeyError { Sqlite(String), Crypto(String), Destroyed(String), Keystore(String), WrongMaster }
pub struct OsKeystoreMaster { /* key: [u8; 32] */ }
impl OsKeystoreMaster {
    pub fn load_or_create(service: &str, account: &str) -> Result<OsKeystoreMaster, KeyError>;
    pub fn delete(service: &str, account: &str) -> Result<(), KeyError>;   // removes the keystore entry (owner-run test clean-up)
}
impl MasterKey for OsKeystoreMaster { /* XChaCha20-Poly1305, AAD "phrone-wrap|" + id, nonce from OsRandom */ }
pub struct KdfParams { pub m_kib: u32, pub t_cost: u32, pub p_cost: u32 }
impl Default for KdfParams { /* 65536, 3, 1 */ }
impl KeyRing {
    pub fn open_with_passphrase(path: &std::path::Path, passphrase: &[u8], params: KdfParams, rng: Box<dyn RandomSource>) -> Result<KeyRing, KeyError>;
    // params apply only when the ring is created; an existing ring uses its stored params
}
#[cfg(feature = "testing")] pub mod testing { /* FixedMasterKey, SeqRandom (unchanged) */ }
// keys.db: table meta(key TEXT PRIMARY KEY, value BLOB); keys "check" (wrapped constant), "kdf_salt", "kdf_params" (JSON)
// The check constant is b"phrone-master-check-v1" padded to 32 bytes, wrapped with id "check".
```
- `KeyRing::open` and `open_with` also verify (or create) the check value, so R3 applies to every master.
- The keystore entry stores the key as 64 lowercase hex characters (password field).

## Feature wiring
- `core/Cargo.toml`: `[features] testing = []`, plus `[dev-dependencies] phrone-core = { path = ".", features = ["testing"] }`.
- `harness/Cargo.toml`: `phrone-core = { path = "../core", features = ["testing"] }`.

## After review
A read-only review found no high-severity issue. Fixes:
- **F1 (medium, owner chose to fix).** A ring without a check row was bound to whichever master opened it first. The open now tries to unwrap one existing key or secret before writing the check row.
  - The `keys.rs` wrong-master test now asserts rejection at open; the owner approved that assertion change.
  - Tests: master.rs F1 cases.
  - **Process note:** the fix was written before its tests existed, so these tests were not seen failing first.
- **F2 (low).** Stored Argon2 parameters are bounded (`m_kib` ≤ 4194304, `t_cost` 1–64, `p_cost` 1–16) when read and at creation.
  - The test author found that a `p_cost` near `u32::MAX` panics inside argon2 0.5.3; the bounds stop it.
  - Tests: `f2_*`, which failed first.
- **F3 (low).** On an OS without a native keystore, `load_or_create` returns `Keystore` instead of keyring's in-memory mock. This cannot be tested on macOS.
- **F4 (low).** `load_or_create` reads the key back after storing it, so two first runs converge on one key. Checked by the owner-run test.
- **F5 (note for D1).** A workspace build unifies the `testing` feature through the harness. Release binaries must be built with `-p` alone, or the helpers moved to a dev-only crate.

## Mutation testing (`keys.rs`, feature `testing`)
- **Run 1:** 22 missed. Gaps killed by `r3_check_row_with_other_value_is_rejected`, `f2_large_but_valid_m_kib_is_accepted_by_the_parser`, and enabling `f2_m_kib_above_bound_rejected`.
- **Run 2:** 130 mutants. 101 caught, 9 unviable, 20 missed. All explained:
  - **9** in `testing::SeqRandom::fill` (see C2).
  - **6** in `OsKeystoreMaster` wrap, unwrap and delete. These are exercised only by the owner-run real-keystore test; the AEAD helpers they call are covered through `FixedMasterKey`.
  - **1** is the platform check in `load_or_create`. It cannot run on macOS without a supported keystore missing.
  - **1** is the `":memory:"` path check (see C2).
  - **1** is `>` → `>=` on `MAX_M_KIB`. Telling these apart needs a 4 GiB allocation at the exact bound.
  - **2** are `*` → `+` in `MAX_M_KIB` (bounds become 5120 or 1048580 KiB). Killing them needs accepted values above about 5 MiB and 1 GiB, which costs that much memory in a test. The bound is a safety cap, so its exact value is not behaviour the owner relies on.

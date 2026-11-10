# C2 — Design

## Public API (tests compile against exactly this)
```rust
// phrone_core::keys
pub trait MasterKey: Send {
    fn wrap(&self, key_id: &str, key: &[u8; 32]) -> Result<Vec<u8>, KeyError>;
    fn unwrap(&self, key_id: &str, wrapped: &[u8]) -> Result<[u8; 32], KeyError>;
}
pub mod testing { pub struct FixedMasterKey(pub [u8; 32]); }   // impl MasterKey (AEAD, AAD = key_id)
#[derive(Debug)] pub enum KeyError { Sqlite(String), Crypto(String), Destroyed(String) }
pub struct KeyRing { /* conn to keys.db (PRAGMA secure_delete=ON), master */ }
impl KeyRing {
    pub fn open(path: &std::path::Path, master: Box<dyn MasterKey>) -> Result<KeyRing, KeyError>;
    pub fn key_for(&mut self, subject: &str) -> Result<(String, [u8; 32]), KeyError>; // (key_id, key); Err(Destroyed) if forgotten
    pub fn key_by_id(&self, key_id: &str) -> Result<Option<[u8; 32]>, KeyError>;        // None if destroyed/unknown
    pub fn destroy(&mut self, subject: &str) -> Result<Option<String>, KeyError>;        // Some(key_id) if a key was destroyed
    pub fn is_forgotten(&self, subject: &str) -> Result<bool, KeyError>;
}
pub trait RandomSource: Send { fn fill(&mut self, buf: &mut [u8]); }
pub struct OsRandom;                                  // getrandom; panics only if the OS has no RNG
pub mod testing { pub struct SeqRandom(pub u64); }   // splitmix64 stream from the seed (tests only)
impl KeyRing { pub fn open_with(path: &std::path::Path, master: Box<dyn MasterKey>, rng: Box<dyn RandomSource>) -> Result<KeyRing, KeyError>; }
// KeyRing::open = open_with(.., OsRandom). Content keys, key ids and content nonces use the ring's source.
// table keys(subject TEXT PRIMARY KEY, key_id TEXT UNIQUE NOT NULL, wrapped BLOB, destroyed INTEGER NOT NULL DEFAULT 0)
// destroy: UPDATE wrapped = zeroblob, destroyed = 1, then the row's wrapped bytes are gone (secure_delete; journal_mode=DELETE)

// phrone_core::store additions
impl Store {
    pub fn open_with_keys(path: &std::path::Path, clock: Box<dyn Clock>, ids: Box<dyn IdSource>, keys: KeyRing) -> Result<Store, StoreError>;
    pub fn append_content(&mut self, ev: NewEvent, subject: &str, content: &serde_json::Value) -> Result<Appended, StoreError>;
    pub fn content(&self, seq: u64) -> Result<Option<serde_json::Value>, StoreError>;
    pub fn forget(&mut self, subject: &str, ev: NewEvent) -> Result<Option<Appended>, StoreError>; // None if already forgotten; ev.kind is overridden to "content.forgotten"
    pub fn plaintext_in_files(&self, needle: &str) -> Result<bool, StoreError>;
}
// Store without keys (open / open_with): append_content / content / forget return Err(StoreError::Invalid("no key ring")).
```

## Crypto
- Content AEAD: XChaCha20-Poly1305, 24-byte random nonce, AAD = `"phrone-content|" + key_id + "|" + subject`.
- `key_id = "key_" + 32 hex chars` (random).
- Master wrap: XChaCha20-Poly1305 under the master key, AAD = `"phrone-wrap|" + key_id`, stored as nonce‖ct.

## Files
- The event db and `keys.db` are separate paths, and the caller chooses them.
- Both use `journal_mode=DELETE`; `keys.db` also uses `secure_delete=ON`.
- `plaintext_in_files` scans `<db>`, `<db>-journal`, `<db>-wal`, `keys.db`, `keys.db-journal` and `keys.db-wal` where present. For an in-memory db there are no files, so it returns false.

## Failure modes
- **A crash between the forget event and key destruction:** reconciled on open (R4).
- **The wrapped key surviving in a free page:** `secure_delete`, and the raw-bytes test.
- **A nonce reused:** a random 24-byte nonce makes this negligible.

## After review
A read-only review found seven issues, F1–F7, all fixed with regression tests written first (`core/tests/forget_review.rs`):
- **F1:** reserved `content.forgotten` kind, and reconciliation that checks the key id.
- **F2:** tombstones for subjects that never had a key.
- **F3:** pending forget when key destruction fails.
- **F4:** `content()` reads one row.
- **F5:** an unknown key id is an error.
- **F6:** absolute paths and read errors in the file scan.
- **F7:** the header and body key ids must agree.

The extra stated limits are in requirements.md.

## Mutation testing (`keys.rs`, `store.rs`)
- **Run 1:** 22 missed. The gaps were killed by `m1`–`m4` in forget_review.rs; the redundant empty-path check was removed.
- **Run 2:** 235 mutants. 203 caught, 17 unviable, 15 missed. `has_row` was then removed, because `INSERT OR IGNORE` makes it redundant; that takes 2 more.
- **The remaining 13, explained:**
  - **9 in `testing::SeqRandom::fill`** (bit mixing). It is a test-only stream, and the spec requires only that it is deterministic per seed and differs between seeds. The mutants still satisfy that.
  - **2 in `content_aad`** (constant AAD). Every subject has its own key, so the AAD is defence in depth and cannot be observed with distinct keys.
  - **2 in the `":memory:"` check before `std::path::absolute`.** They are equivalent unless the process changes directory after open, and tests do not `chdir`, because cwd is process-global.

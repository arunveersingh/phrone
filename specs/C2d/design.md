# C2d — Design

## Public API
```rust
// phrone_core::fingerprint
pub fn hmac_sha256(key: &[u8], msg: &[u8]) -> [u8; 32];   // RFC 2104 over SHA-256 (block 64)

// phrone_core::keys
impl KeyRing {
    pub fn fingerprint(&mut self, principal: &str, field: &str, value: &[u8]) -> Result<String, KeyError>;
}
// table secrets(principal TEXT PRIMARY KEY, secret_id TEXT UNIQUE NOT NULL, wrapped BLOB NOT NULL)
// the wrap AAD uses secret_id ("sec_" + 32 hex) through the same MasterKey::wrap/unwrap
```
- A `field` containing a NUL byte is refused (`KeyError::Crypto`), so the separator stays unambiguous.

## Tests
- `core/tests/fingerprint.rs`: RFC 4231 vectors; R2 properties; R3 persistence, wrong master, and no plain secret in the files; R4 forget independence.

## Results
- **Review (read-only):** the code is correct, including HMAC per RFC 2104, the vectors, domain separation and the secret lifecycle. Three documentation findings were fixed: limits stated, `context_refs[].hash` keyed, and stale record-spec wording.
- **Mutation testing** (`fingerprint.rs`, `keys.rs`): 82 mutants. 67 caught, 5 unviable, 10 missed.
  - 9 are in `testing::SeqRandom::fill` (explained in C2).
  - 1 is the `":memory:"` path check (explained in C2).
  - `fingerprint.rs`: every mutant caught.

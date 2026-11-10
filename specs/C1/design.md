# C1 — Design

## Modules (`core/src/`)
- `jcs.rs`: `canonical(&serde_json::Value) -> Vec<u8>`, a thin wrapper over the chosen crate, plus `is_canonical(bytes)`.
- `statement.rs`: builds the Statement value from header and body; computes the subject digest; parses stored bytes back.
- `store.rs`:
  - `Store { conn }`, with `open`, `append` and `verify`;
  - the `Clock` and `IdSource` traits, with `SystemClock`, `UuidV7`, and the test helpers `FixedClock` and `SeqIds`;
  - schema `meta(key,value)` holding `schema_version` = 1;
  - `events(seq INTEGER PRIMARY KEY, event_id TEXT UNIQUE NOT NULL, bytes BLOB NOT NULL, hash BLOB NOT NULL)`;
  - triggers `BEFORE UPDATE` and `BEFORE DELETE` on `events` that `RAISE(ABORT, 'append-only')`.
- `error.rs`: `ChainError { seq, reason }` and `StoreError`.

## Hashes (decision 038)
- `stored = JCS(statement)`.
- `hash(seq) = SHA-256(stored)`.
- `header.prev(seq) = hex(hash(seq-1))`; for seq 1 it is `null`.
- `subject.digest.sha256 = hex(SHA-256(JCS(predicate)))`.

The `hash` column is a cache. `verify` never trusts it: it recomputes everything from `bytes`, and also checks that the column matches.

## Harness adapter
`harness/src/core_sut.rs`:
- `CoreSut { store: Store (in a temp dir) }`;
- `apply(Event)` appends kind `harness.event`, with a body describing the generator event, using `FixedClock` and `SeqIds`, so two SUTs are byte-identical;
- `sut_or_fail("C1")` returns it.

## Failure modes
- **JCS number formatting:** caught by the R1 vectors.
- **SQLite file edits that verify does not see:** the tests edit the file directly with a second rusqlite connection after dropping the triggers.
- **Time-dependent bytes in tests:** the clock and ids are injected.

## Tests that prove it
- **R1:** JCS vectors in `core/tests/jcs.rs`.
- **R2, R3:** statement and append tests.
- **R4:** append-only triggers.
- **R5:** one test per tamper kind in `core/tests/verify.rs`.
- **R6:** two-store determinism and reopen, plus a property test (random appends, then reopen, then verify).
- **R7:** a new file, and an unknown schema version.
- **R8:** `i1`, `i8` un-ignored in `tests/properties/invariants.rs`.

## Public API (tests compile against exactly this)
```rust
// phrone_core::jcs
pub fn canonical(v: &serde_json::Value) -> Vec<u8>;
pub fn is_canonical(bytes: &[u8]) -> bool;            // parses, re-canonicalises, compares

// phrone_core::store
pub trait Clock: Send { fn now(&mut self) -> String; }        // RFC 3339 UTC, millis, "Z"
pub trait IdSource: Send { fn next_id(&mut self) -> String; } // "evt_<...>"
pub struct SystemClock;  pub struct UuidV7Ids;                // production defaults
pub mod testing {
    pub struct FixedClock(pub String);                        // always returns .0
    pub struct SeqIds { pub prefix: String, pub next: u64 }  // "evt_<prefix><next>", then next += 1
}
pub struct NewEvent {
    pub kind: String,                       // e.g. "decision_point.opened"
    pub actor: serde_json::Value,           // record spec §3 actor object
    pub provenance: String,                 // record spec §3 provenance label
    pub occurred_at: Option<String>,        // None = clock.now()
    pub body: serde_json::Value,            // event payload (object)
}
pub struct Appended { pub seq: u64, pub event_id: String, pub hash: [u8; 32] }
pub struct Head { pub count: u64, pub last_hash: Option<[u8; 32]> }
#[derive(Debug)] pub struct ChainError { pub seq: u64, pub reason: String }
#[derive(Debug)] pub enum StoreError { Sqlite(String), Schema(String), Invalid(String) }
pub struct Store { /* … */ }
impl Store {
    pub fn open(path: &std::path::Path) -> Result<Store, StoreError>;
    pub fn open_with(path: &std::path::Path, clock: Box<dyn Clock>, ids: Box<dyn IdSource>) -> Result<Store, StoreError>;
    pub fn append(&mut self, ev: NewEvent) -> Result<Appended, StoreError>;
    pub fn verify(&self) -> Result<Head, ChainError>;
    pub fn stored(&self) -> Result<Vec<(u64, Vec<u8>)>, StoreError>;   // (seq, JCS bytes) in order
}
pub const SCHEMA_VERSION: i64 = 1;  // in table meta(key TEXT PRIMARY KEY, value TEXT), key "schema_version"
// table events(seq INTEGER PRIMARY KEY, event_id TEXT UNIQUE NOT NULL, bytes BLOB NOT NULL, hash BLOB NOT NULL)
```

## Mutation testing
- **Run 1 (`phrone-core`):** 131 mutants. 121 caught, 5 unviable, 5 missed.
  - `check_statement`: the subject length guard, and the `||` in the event_id agreement check.
  - `rfc3339_millis`: three century terms.
- **Killed by new tests:**
  - verify.rs: `r5_subject_*`, `r5_statement_event_id_differs_from_column`, `r5_event_id_column_differs_from_statement`;
  - store.rs unit tests: `rfc3339_century_boundaries`, `rfc3339_era_boundaries`.
  - R5 now also states that the event ids must agree.
- **Run 2 (`store.rs`):** 123 mutants. 118 caught, 5 unviable, 0 missed.
- **JCS crate chosen:** `serde_jcs` 0.2 (MIT OR Apache-2.0). It passes all R1 vectors. The test author's check found `serde_json_canonicalizer` passes them too.

## After review
The first reviewer stalled and was stopped. A second, time-boxed review found:
- **F1, medium.** Body or actor integers above 2^53 were silently rewritten, because JCS writes numbers as doubles. Now refused with `Invalid`. Tests: `f1_*`.
- **F2, low.** The write lock is now taken first (IMMEDIATE). A true single writer is D1.
- **F3, low.** `open` wrote tables and triggers into a file with an unknown version before refusing it. Now it checks the version first, and the schema and meta writes run in one transaction. Test: `r7_unknown_schema_version_writes_nothing`.
- **F4, trivial.** Stale doc comments.
- **Stated limit (R5).** The last event can be rewritten, deleted or extended undetected without an anchor or signature.

**Mutation run 3 (`store.rs` after the fixes):** 132 mutants. 126 caught, 6 unviable, 0 missed.

**CI cost.** `tests/ci/ci_gates_test.sh` re-runs ci.sh in repo copies, and each copy now runs the I1/I8 property tests (~90 s each, fixed and random seeds). A full `scripts/ci.sh` now takes about 2 h. A follow-up is proposed to the owner, because ci.sh is protected after T8b.

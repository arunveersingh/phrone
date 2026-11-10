# C1 — Requirements

**Serves:**
- invariants I1 (chain integrity) and I8 (replay determinism), formal-model §1, §2 and §11;
- decisions 005 (append-only, CRUD via appended events), 006 (in-toto Statement v1, RFC 8785 JCS), 036 (SQLite per project, each db its own chain) and 038 (`prev` inside each event, genesis `null`, hashes over stored bytes);
- `spec/decision-record-v0.md` §2 (envelope) and §3 (common header);
- `spec/test-harness-v0.md` §2 (L1 properties against the real core);
- pending tests `i1_chain_integrity_after_every_event` and `i8_replay_is_deterministic` in `tests/properties/invariants.rs`.

## User-visible behaviour (crate `phrone-core`)

**R1, canonical JSON.**
- `canonical(value) -> Vec<u8>` produces RFC 8785 (JCS) bytes:
  - object keys sorted by UTF-16 code units;
  - no insignificant whitespace;
  - JCS string escaping;
  - numbers in ECMAScript form.
- It passes the RFC 8785 examples, including the number samples of Appendix B, and key ordering with non-ASCII keys.
- Canonicalising canonical bytes again gives the same bytes.

**R2, statement envelope.**
- An event is stored as an in-toto Statement v1:

  ```
  {"_type": "https://in-toto.io/Statement/v1",
   "subject": [{"name": <event_id>, "digest": {"sha256": <hex sha256 of JCS(predicate)>}}],
   "predicateType": "https://reasonfrom.com/decision-record/v0",
   "predicate": {"header": {...}, "body": {...}}}
  ```
- The header carries at least `event_id`, `kind`, `schema_version` (`"0.1.0"`), `occurred_at`, `recorded_at`, `prev`, `actor` and `provenance`. Field names and shapes follow record spec §3.

**R3, append.**
- `Store::append(kind, header fields, body) -> Result<AppendedEvent>` sets `prev` to the lowercase hex SHA-256 of the previous stored Statement's JCS bytes, or JSON `null` for the first event.
- It stores the JCS bytes, and returns `seq` (1, 2, 3, …), `event_id` and `hash` (SHA-256 of the stored bytes).
- Append is atomic: one transaction; a failed append leaves the store unchanged.

**R4, append-only.**
- The store offers no update or delete operation.
- The SQLite schema rejects UPDATE and DELETE on the events table (triggers), so a raw SQL change through the same connection fails.

**R5, verify.**
- `Store::verify() -> Result<Head, ChainError>` recomputes, for every stored event in `seq` order:
  - the JCS form (stored bytes must already be canonical);
  - the subject digest;
  - the `prev` link.
- On the first mismatch it returns an error naming the `seq` and the reason. It detects each of the following, made by editing the db file directly from outside the store API:
  - an edited byte in any event;
  - a deleted event (seq gap);
  - two events swapped;
  - a wrong `prev`;
  - a wrong subject digest;
  - a non-canonical stored form;
  - a genesis `prev` that is not `null`.
  - the subject name, `header.event_id` and the stored `event_id` column not agreeing, or a `subject` that does not hold exactly one entry (added after mutation testing).
- `Head` gives the event count and the last hash.

**R6, determinism (I8 at the store level).**
- The clock and the id source are injected (traits `Clock` and `IdSource`). Production defaults: the system time (RFC 3339 UTC with milliseconds), and UUIDv7 ids prefixed `evt_`.
- WHEN two stores receive the same appends with the same injected clock and ids THEN their stored bytes and head hashes are identical.
- WHEN a store is closed and reopened THEN `verify()` passes and the head is unchanged.

**R7, files.**
- `Store::open(path)` creates the file and schema if missing (decision 036: one db file, its own chain).
- Opening a file whose schema version is unknown is an error, never a silent migration.

**R8, harness seam.**
- `phrone-harness` gets an adapter implementing `SystemUnderTest` over `phrone_core::Store`:
  - `apply` appends one event describing the generator `Event`;
  - `verify_chain` calls `verify`;
  - `state_digest` = the head hash.
- `flags` and `plaintext_contains` are not implemented in C1 and fail loudly; their tests stay pending (C2, C4).
- `i1_…` and `i8_…` lose their `#[ignore]` and pass with fixed and random seeds.

**Limits found in review (stated, not hidden):**
- `verify` cannot detect a rewritten or deleted *last* event, or forged events added at the end, without an external anchor or a signature (decision 026, threat T2). Every earlier event is covered.
- `append` refuses integers outside ±(2^53 − 1) in `body` or `actor`, because JCS stores numbers as IEEE doubles (review F1).
- `append` takes the write lock first (IMMEDIATE), but a second writer process may get a busy error. One writer per db is D1's job (decision 034).

## Out of scope
- Encryption of content fields and forget (C2); content is stored as given.
- Object semantics and the real fold (C3); `state_digest` is the head hash until then.
- Signing (DSSE, Ed25519), anchoring, the daemon and the single writer (D1), and multiple dbs.

## New dependencies (CLAUDE.md DoD #6)
To `phrone-core`. Licences were checked against `deny.toml`.

| Crate | Licence | Purpose |
|---|---|---|
| `rusqlite` (feature `bundled`) | MIT; SQLite itself is public domain | the store |
| `serde`, `serde_json` | MIT OR Apache-2.0 | values |
| `sha2` | MIT OR Apache-2.0 | SHA-256 |
| `uuid` (feature `v7`) | Apache-2.0 OR MIT | ids |
| `serde_jcs` or `serde_json_canonicalizer` | MIT OR Apache-2.0 / MIT | JCS; whichever passes the R1 vectors (recorded in design.md) |

- No network calls in tests.
- `rusqlite` bundles C code. Our own code stays `#![forbid(unsafe_code)]`.

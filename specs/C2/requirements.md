# C2 — Requirements (store part of keys and forget)

**Serves:**
- invariant I6 (forgotten means gone), formal-model §3 (crypto-shredding);
- decisions 005 (forget: the per-decision key is destroyed and the chain stays intact), 038 (hashes over stored ciphertext), 039 §1–2 (per-decision keys wrapped by a master key) and 041 §5 (derived copies; store part);
- scenario S11 (the forget step: gone from every index, and the chain verifies);
- `spec/decision-record-v0.md` §3 (`payload_key_id`) and §4 (content-bearing fields);
- threats T9, T10 and T11 (`docs/security/threat-model.md`).

**Scope (owner split, 2026-11-10):** C2 covers keys and forget inside the store only. C2b adds OS keystores and passphrase mode; C2c adds key backup and recovery; C2d adds keyed fingerprints. Turn-log encryption belongs to D1.

## User-visible behaviour (crate `phrone-core`)

**R1, a key ring.**
- `KeyRing` keeps one 256-bit content key per *subject* (for example a decision id) in its own SQLite file (`keys.db`, separate from the event db, so it can be left out of backups; decision 041).
- Each key is stored only **wrapped** (encrypted) by a `MasterKey`; plaintext keys never touch disk.
- `key_for(subject)` creates the key on first use and returns the same key afterwards. Keys are random (from the OS RNG).
- WHEN the wrapped bytes are changed on disk, or the wrong master key is used, THEN unwrapping fails; it never returns a wrong key.

**R2, content is encrypted before storing.**
- `Store::append_content(ev, subject, content)` encrypts `JCS(content)` with the subject's key (an AEAD with a fresh random nonce per event, bound to `key_id` and `subject` as associated data).
- It stores `body.content = {"key_id", "nonce", "ct"}` (lowercase hex), and sets `header.payload_key_id` to `key_id`.
- Every header now has `payload_key_id`: the key id, or JSON `null` for events without content (record spec §3).
- The plaintext appears nowhere in the stored statement, so the chain and the subject digest are computed over ciphertext (decision 038, T10).
- `append` (C1) is unchanged except for the `payload_key_id: null` field.

**R2b, deterministic in tests (I8).**
- Keys and nonces come from the key ring's `RandomSource`. Production uses the OS (`OsRandom`); tests may inject a seeded source.
- WHEN two key rings with the same seeded source and two stores with the same clock and ids receive the same appends THEN their stored bytes are identical.
- With `OsRandom`, two runs differ (fresh nonces).
- This covers the event db only. `keys.db` is not byte-deterministic, because the master wrap nonce comes from the OS.

**R3, read.**
- `Store::content(seq)` returns the decrypted content of a content event.
- It returns `None` when the event has no content or its subject was forgotten.
- It returns an error if decryption fails while the key exists, for example on tampered ciphertext.

**R4, forget.**
- `Store::forget(subject, ev)`:
  1. appends an event of kind `content.forgotten` with body `{"subject", "key_id"}`;
  2. then destroys the subject's key in the key ring.
- After forget:
  - `content(seq)` returns `None` for every event of that subject;
  - `verify()` still passes (the chain is intact, G3);
  - `append_content` for that subject is refused (`StoreError::Invalid`);
  - forgetting it again is a no-op that returns `Ok(None)`.
- **Crash safety:** WHEN a `content.forgotten` event exists but its key was not yet destroyed (a crash between the two steps) THEN the next `Store::open_with_keys` destroys it before returning.

**R5, gone from the files (I6 at the store level).**
- After forget, the destroyed wrapped key bytes are not present in the raw bytes of `keys.db` or its journal/WAL files (`secure_delete`).
- At no time is any content plaintext present in the raw bytes of the event db files.
- `Store::plaintext_in_files(needle)` scans those raw files and is used by the tests.

**R6, the harness seam.**
- `CoreSut` stores the content `plaintext(id)` (`"phrone-plaintext-<id>"`) for each created Wording, Link and Decision, keyed by subject `obj-<id>`.
- It forgets the subject on Wording #3, Link #5 and Decision #8.
- `plaintext_contains(needle)` is true iff the needle is in the raw store files OR in any content still readable through `content()`.
- **Positive control:** the plaintext of a created, not-forgotten item IS found (readable). That proves the check can say yes.
- `i6_forgotten_means_gone` loses its `#[ignore]` and passes with fixed and random seeds.

**R7, review hardening.**
- `content.forgotten` is a reserved kind: `append` and `append_content` refuse it.
- On open, reconciliation destroys a key only when the forget event's `key_id` is that subject's live key.
- Forgetting a subject with no key records a tombstone, so later content for it is refused.
- If key destruction fails after the forget event was written, the subject counts as forgotten in that session too.
- `content()` reads one row. An unknown `key_id` is an error, not "forgotten", and so is a content `key_id` that differs from `header.payload_key_id`.
- `plaintext_in_files` uses absolute paths fixed at open, and reports read errors other than "not found".

## Limits (stated)
- C2 has no production `MasterKey`; it is test-only until C2b (OS keystores), so nothing ships yet.
- OS-level copies are out of reach: SSD wear-levelling, backups and snapshots made before the forget (decision 041 lists them).
- The deleted rollback journal is unlinked, not zeroed. Before destruction, the page holding the wrapped key may stay in free filesystem blocks, recoverable only together with the master key.
- Keys in process memory are not zeroized.
- `keys::testing` (`FixedMasterKey`, `SeqRandom`) is compiled into non-test builds because the harness uses it. A cargo feature gate comes with C2b.
- Content can be copied between events of the *same* subject (the AAD binds key and subject, not the event). Integrity of the event itself is the chain's job.
- I6 tests the storage mechanics. When to forget is decided by the reference model until C3.
- Indexes and derived principles do not exist yet. Their forget handling (041 §5) is built with them.
- **Content hashes in clear (record spec §4) are not stored.** Clear hashes would be reversible by guessing (T18), so keyed fingerprints come in C2d.

## New dependencies (CLAUDE.md DoD #6)

| Crate | Licence | Purpose |
|---|---|---|
| `chacha20poly1305` | Apache-2.0 OR MIT | XChaCha20-Poly1305 AEAD |
| `getrandom` | MIT OR Apache-2.0 | OS random numbers for keys and nonces |

No network.

## Out of scope
C2b, C2c, C2d, D1 turn-log encryption, exclude and retract (C3 objects), compiled-file staleness (M1).

# C2d — Requirements (keyed fingerprints)

**Serves:**
- decision 039 §5 (dedup fingerprints are HMAC-SHA-256 with a secret per principal);
- threat T18 (clear low-entropy hashes reversed by dictionary);
- formal-model §3, partly: clear hashes can no longer be reversed by guessing, but see the limits below for forgotten content;
- `spec/decision-record-v0.md` §3–§5 (`input_hash`, `path_hash`, `author_hash`).

## User-visible behaviour (crate `phrone-core`)

**R1, HMAC primitive.**
- `fingerprint::hmac_sha256(key, msg) -> [u8; 32]` is HMAC-SHA-256 per RFC 2104.
- It passes the RFC 4231 test cases 1–4, 6 and 7. Case 5 truncates the output, so it does not apply.

**R2, keyed fingerprint.**
- `KeyRing::fingerprint(principal, field, value) -> Result<String, KeyError>` returns `"hmac-sha256:" + hex(HMAC(secret_principal, field || 0x00 || value))`.
- `field` names what is fingerprinted, for example `"input"`, `"path"` or `"author"`.
- It is deterministic for the same principal, field and value.
- It differs when the principal differs, and when the field differs. Field separation means a path and a command with the same bytes never match.

**R3, the secret.**
- The principal's 256-bit secret is created on first use from the ring's random source.
- It is stored only wrapped by the `MasterKey`, in its own table in `keys.db`.
- It comes back the same after a reopen with the same master. A wrong master fails; it never silently produces a different fingerprint.
- The plain secret never appears in the `keys.db` files.

**R4, independent of forget.**
- `destroy` and `forget` of any subject never touch fingerprint secrets.
- A subject named like a principal cannot collide with a secret, because secrets live in a separate table.

**R5, documented** (also `context_refs[].hash`, after review).
- The record spec says that dedup hash fields (`input_hash`, `path_hash`, `author_hash`) are `hmac-sha256:` keyed fingerprints per principal, not plain `sha256:`.
- Content-addressed blob references (`blob:sha256:` of *encrypted* blobs) are unchanged.

## Limits (stated)
- **Fingerprints survive forget.** The secret is per principal, not per decision, so after a decision is forgotten its `input_hash` stays. Someone holding `keys.db` *and* the master key (or the unwrapped secret) can still test guesses against it offline. Without the secret, guessing is useless. Making fingerprints forgettable would need a per-decision secret, and that would break dedup across decisions.
- **Only the daemon computes fingerprints.** Adapters and hooks never hold the secret (D1).
- **`author_hash` matching works within one principal only.** The principal's known identities are fingerprinted under the same secret.
- **A wrong master key creates a new secret.** With a wrong master, the first fingerprint for a principal not yet stored creates a secret wrapped under that wrong master, the same as `key_for` for content keys. Detecting a wrong master is part of C2b.
- Losing the secret, for example when the key ring is lost, only resets repeat detection; no record is lost (decision 039).
- Backup of the secret comes with C2c.
- A fingerprint still shows *equality*: two events with the same command fingerprint ran the same command. That is the purpose of dedup.

## New dependencies
None. The HMAC is built on `sha2` (already used), verified by the RFC 4231 vectors. That avoids adding the `hmac` crate for about 20 lines.

## Out of scope
- Using fingerprints in adapters (D1/D2), and secrets for team principals beyond the per-principal id.

# 039 — Keys: OS keystore on every platform, optional passphrase; keyed fingerprints per principal

**Date:** 2026-11-09
**Origin:** threat model (S0) open questions Q7 and Q12. The assistant proposed the options; the owner chose them ("Q7: okay", "Q12: okay"). The owner pointed out that Phrone is open source and must not assume macOS.

## Context
- Decision 036 placed per-decision content keys in `global.db`. The same-user agent (A1) can read that file (threat T11).
- The turn log in `global.db` holds the owner's words before extraction (T16).
- Dedup fingerprints (input, path and author hashes) are plain SHA-256. Commands, paths and emails are easy to guess, so a fingerprint can be reversed by hashing candidates (T18).

## Decision
1. **One master key per principal, held in the system keystore on every platform, through one interface:**
   - macOS: Keychain;
   - Windows: Credential Manager / DPAPI;
   - Linux desktop: Secret Service.
2. **Per-decision content keys stay in `global.db`, wrapped (encrypted) by the master key.**
   - Forget destroys the wrapped key.
   - The turn log is encrypted under a key derived from the master key.
3. **Optional passphrase mode.**
   - The owner types a passphrase when the daemon starts, and the master key is derived from it.
   - This is the only protection on systems without a keystore, such as headless Linux.
4. **The protection is stated honestly, per platform.**
   - The threat model says which attackers each platform's keystore stops.
   - On Windows and Linux, any program running as the user can usually read the keystore, so there it stops offline readers (A5) but not the same-user agent (A1).
   - The C2 spec verifies these claims before anything relies on them.
5. **Dedup fingerprints are keyed hashes (HMAC-SHA-256) with a secret per principal.**
   - The principal is whose judgment the records are about: the owner, or one day a team (decision 016).
   - The secret lives with the master key.
   - Losing it only resets repeat detection; no record is lost.

## Consequences
- C2 builds the keystore interface, key wrapping, turn-log encryption and keyed fingerprints. These fix storage formats, so they come before any real data.
- The threat model marks T11, T16 and T18 as decided (039), with the per-platform caveat.
- A new Rust dependency for keystore access (for example the `keyring` crate) is noted in the C2 spec, as CLAUDE.md requires.
- Where per-decision keys are backed up, and how forget reaches backups, is Q5 (still open).

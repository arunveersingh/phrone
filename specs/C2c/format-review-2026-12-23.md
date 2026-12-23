# C2c format review (independent subagent, 2026-12-23, read-only)

Input to the owner's Y31 approval. Reviewed: specs/C2c requirements and design on wp/C2c (f75915a), decision 041, the threat model.

**Verdict:** the sealed-box construction is sound (ephemeral-static X25519, HKDF-SHA256 with both public keys in the salt and a versioned info string, XChaCha20-Poly1305 with the header as AAD). Header arithmetic checks: 16 + 1 + 8 + 32 + 24 = 81 bytes. One high finding, outside the cipher.

## Definite problems
- **H1. The recovery public key in keys.db is unprotected** (design §3 `backup_recovery_pub`, `backup_recovery_id` in `meta`; R3, R4). A1 can write keys.db (T11). It can swap in its own recovery key pair, and every later backup rewrite then seals all content keys and fingerprint secrets to A1. That defeats T11 and T18, silently, until a restore fails with WrongRecoveryKey. A low-order point there would hit the "bug" path of seal (a DoS if it panics). Fix: keep the recovery public key, id and folder under a MAC from a master-derived key, or in the keystore item beside the master. Check it before every seal. On a mismatch, mark the backup stale with a reason, and never seal or panic.
- **M1. Payload evolution unspecified** (R3, R7). Say that unknown payload fields are ignored, and that a payload `format` other than 1 gives UnsupportedFormat. Define the errors for a short file (< 81 + 16) and a bad magic (add BadFile).
- **M2. The only test vector is self-computed** (R2, §7). Pin external vectors too: BIP-39 Trezor (zero entropy → abandon ×23 art, plus one non-trivial vector), RFC 5869 HKDF, RFC 7748 §6.1 X25519, and one full seal/open vector with a fixed ephemeral key and nonce, written as hex in the spec.
- **M3. File size shows the key count over time** (R3; §5, about 150 bytes per key). Pad the plaintext to a bucket (for example 4 KiB), or state the leak in R9.
- **M4. Anyone with the public key can write a valid backup.** This is inherent; state it in the limits (forged or older files, fewer forgotten entries).

## Low / to confirm
- **L1.** The derivation uses BIP-39 entropy directly, not the PBKDF2 seed. Say so explicitly. Confirm that no future key derives from the master (decision 039 §2 still says the turn-log key does).
- **L2.** The plain recovery_id links files to one recovery key. This is acceptable; mention it.
- **L3.** Production seal must use OS randomness. Use `was_contributory()` for the all-zero check.
- **L4.** Confirm that x25519-dalek "3.0" is a released version. Enable zeroize, and zeroize the entropy, the ephemeral secret and the plaintext buffer.
- **L5.** Unstated details: `written_at` precision; hex case; key_id prefix; upper-case words; whether confirm positions are 1-based; how "forgotten wins" is counted in RestoreReport.
- **L6.** A restore from a stale file brings back keys forgotten after the last good write. Add this to the R9 limits.

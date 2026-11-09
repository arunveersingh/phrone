# 038 — Hash chain: `prev` inside each event; digests cover ciphertext, never plaintext

**Date:** 2026-11-09
**Origin:** build loop (C1) found that formal model §2 and record spec §2 describe different chain bytes; the owner chose option A with ciphertext ("Y9: A, ciphertext", backlog Y9).

## Context
- Formal model §2 chained events as h_i = H(h_{i-1} ‖ JCS(e_i)) with h_0 = 32 zero bytes, so the link lived outside the event.
- Record spec §2 puts `predicate.header.prev` inside each event (the hash of the previous Statement's canonical bytes), with `prev = null` for the genesis event.
- Both are tamper-evident, but the bytes differ and the on-disk format is permanent.
- Separately, the record spec said the subject digest is over the "canonical predicate" without saying whether content fields are plaintext or ciphertext. Formal model §3 and threat model T10 require the ciphertext.

## Decision
1. **The link is inside the event.**
   - Each event carries `header.prev` = hex SHA-256 of the previous Statement's JCS bytes.
   - The genesis event has `prev = null`.
   - h_i = SHA-256(JCS(Statement_i)), and Statement_i contains h_{i-1}.
2. **Every hash covers stored bytes, never plaintext.**
   - Content-bearing fields are encrypted under the decision's key before canonicalization.
   - The subject digest, `prev` and the chain are computed over the stored form (ciphertext). They are never computed over plaintext.
3. Formal model §2 and record spec §2 are updated to say exactly this.

## Consequences
- A signature on an event also binds its position in history.
- One event can be checked against its predecessor alone.
- G2 (an undetected edit needs a collision) still holds: changing e_j changes h_j, which is inside e_{j+1}, and so on to the head.
- G3 holds: forgetting destroys the key, and the chain still verifies over the ciphertext. A short forgotten answer cannot be recovered by guessing and hashing (T10).
- Other clear hashes (input, path, author) remain a separate open risk (T18, Q12).
- C1 builds this format; C2 builds the encryption under it.

# 041 — Forget: Phrone's own key backup with a recovery key; system backups never hold keys; forgets reapplied on restore

**Date:** 2026-11-09
**Origin:** threat model (S0) open question Q5. The assistant compared three options, then checked common industry practice: "put beyond use" for backups, crypto-shredding, and user-held recovery keys. The owner chose option C with the additions ("agree with you").

## Context
- Forget destroys a decision's key (decision 005), but copies can survive in four places:
  - search indexes;
  - principles and summaries derived from the decision;
  - SQLite leftovers;
  - backups.
- If a backup holds the key, restoring it brings the forgotten content back.
- If keys are never backed up, losing the machine makes everything unreadable.

## Decision
1. **System backups never hold keys.**
   - The key store (decision 039: the wrapped per-decision keys and the master key material) is excluded from system backups such as Time Machine.
2. **Phrone keeps its own key backup** in a location the owner chooses (a USB drive or a synced folder).
   - It is encrypted with a **recovery key the owner keeps**, for example in a password manager.
   - Losing both the machine and the recovery key means the data cannot be read. Phrone says so when it creates the recovery key.
3. **Forget reaches Phrone's key backup.** Forget deletes the key on the machine and in Phrone's key backup.
4. **Forgets are reapplied on restore.**
   - The key backup also keeps the list of forgotten items.
   - After any restore, Phrone reapplies those forgets, including purging indexes, before showing anything.
5. **Derived copies are handled.**
   - Indexes are rebuilt without the forgotten item. Derived indexes must not keep plaintext that stays readable from a backup made before the forget; the C2 spec designs how, for example by keeping the index under its own key and rotating that key on each forget.
   - Principles whose basis included the item go to Needs review.
   - Summaries quoting it are re-derived, and the old ones are forgotten.
   - SQLite leftovers (WAL, free pages) are cleaned after each forget.
6. **Honest limits.** "Forget locally" lists what it cannot reach:
   - copies of the key backup the owner made;
   - older file versions kept by a sync service (iCloud Drive, Dropbox);
   - compiled files already pushed;
   - cloud LLM providers that saw excerpts;
   - exports made before the forget.

## Consequences
- C2 builds the key backup, the recovery key, forget-reapply on restore, and the index handling of point 5. The index mechanism is a C2 spec decision, and it is checked against S11 and I6.
- The threat model marks T9 as decided (041), and §5 lists the remaining limits.
- Industry practice informed this, but GDPR obligations bind organisations. Phrone follows the practice for the owner's own privacy, not for compliance.

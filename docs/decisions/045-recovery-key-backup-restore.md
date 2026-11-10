# 045 — Key backup: 24-word recovery key, one chosen folder, restore reapplies forgets

**Date:** 2026-11-11
**Origin:** backlog Y16 (C2c, building decision 041). The owner accepted the recommendations.

## Decision
1. **Recovery key.**
   - 24 words from a standard word list (BIP-39 English, 256 bits).
   - Shown once at setup; the owner confirms two words back.
2. **Backup location.**
   - The owner picks a folder once (a USB drive, or a synced folder such as iCloud Drive).
   - Phrone keeps one encrypted backup file there and updates it on every new key and every forget.
3. **Restore.**
   - The owner points Phrone at the backup file and types the recovery key.
   - Phrone restores the keys, then reapplies the forget list before showing anything (decision 041).

## Consequences
- C2c builds this at library level. The UI flow comes with the app.
- **Limit (from 041):** older versions of the backup file kept by a sync service, or copies the owner made, may still hold forgotten keys.

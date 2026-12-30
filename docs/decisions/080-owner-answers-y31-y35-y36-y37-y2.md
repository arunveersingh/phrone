# 080 — Owner answers: key-backup format approved; cloud spend, Kiro and Antigravity deferred; daily use first

**Date:** 2026-12-30
**Origin:** the owner: "for 1-5 - I am okay with your recommendations"; on Y2: "we can wait for this".
**Serves:** C2c (decisions 041, Y21), E1c and T6d (decisions 060, 071; spend cap), D3c/D3k/D3g (decision 058), D2b (decision 053), the v1 order (decision 028).

## Context
Five owner questions were open (Y31, Y35, Y36, Y37, Y2), plus the root install of the anchor helper (D2a, D2d). Phase 1 is behind the 2026-12-07 estimate for daily use (12-28 to 01-03).

## Decision
1. **Y31, C2c:** the permanent key-backup format and the recovery-key derivation (specs/C2c R2, R3, design §2 on wp/C2c) are approved as designed. The BIP-39 `english.txt` SHA-256 `2f5eed53…24dbda` was checked against upstream on 2026-12-30 (raw.githubusercontent.com). C2c is ready.
2. **Y37, E1c:** no cloud spend for now. Local extraction (E1b) is used first; a monthly cap is set only if local proves too weak. E1c is deferred, and T6d with it (it needs a second, cloud model).
3. **Y36:** D3c goes ahead once the owner copies one Claude Code session file into `.private/eval-inputs/`. D3k (Kiro) and D3g (Antigravity) are deferred until the owner uses those hosts.
4. **Y35, D2b:** yes, after K1; the loop asks for the approval file then.
5. **Y2:** registering the names waits.
6. **Order:** daily use first. The loop takes E1d (linker) and K1 (recall) before D1s, E1e, C2c and D2c.

## Consequences
- Open with the owner: Y36 (D3c file), Y35 (after K1), Y2; the anchor helper's root install (specs/D2a/owner-run.md, then specs/D2d/owner-run.md step 1).
- Daily use needs two items: E1d and K1.

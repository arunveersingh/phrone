# 069 — Ledger anchor: a root-owned append-only log, with an owner-checked fingerprint alongside

**Date:** 2026-12-21
**Origin:** the owner, answering Y43: "I agree with your recommendations" (A with C alongside; B later).
**Serves:** threat T2; decisions 026, 051 §4 (where the anchor lives was left to the owner).

## Context
A same-user agent can rewrite the ledger and recompute the hash chain (T2). Any file the owner can write, the agent can write too (decision 026), so a plain local file proves nothing. Three places were put to the owner: (A) a root-owned, append-only log written by a small privileged helper; (B) an opt-in remote; (C) the owner as the anchor, through a short head fingerprint, also written into the key-backup folder.

## Decision
1. **Anchor (A).** A small privileged helper, installed once by the owner with the admin password, writes the head hash to a root-owned, append-only anchor log. On macOS that is a launchd daemon writing to `/Library/Application Support/Phrone/anchors` with the system append-only flag. Local only, no network. The agent cannot change it without the admin password.
2. **Alongside (C).** Phrone shows a short head fingerprint (CLI now, UI later) and writes it into the key-backup folder when that folder is mounted (C2c). It needs no new parts and is there from the start.
3. **Later (B).** An opt-in remote may be added later as an option. It is not built in D2a.
4. **How often.** On every daemon start, and every 15 minutes while the head has moved.
5. **Platforms.** macOS first; Linux through systemd later; Windows with D1w.

## Consequences
- D2a can be specified: a second binary (the helper), an install step with admin rights, and its own tests. Tests that need root are owner-run.
- Without the helper installed, C still works, and Phrone says plainly that the anchor is missing.
- The helper is new privileged code. Its spec keeps it minimal (append a hash, nothing else) and states its threat-model entry.

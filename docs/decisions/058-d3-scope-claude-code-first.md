# 058 — D3 scope: Claude Code first; cross-check, Kiro and Antigravity as follow-ups; redacted fixtures; CLI hook install

**Date:** 2026-12-04
**Origin:** the owner, at the D3 spec step, choosing the recommended option on six questions the assistant put (session 7), after reading the host hook research (`docs/sources/host-hooks-2026-12-04.md`).
**Serves:** D3; decisions 026, 033, 040, 049, 051 §5 and §6, 053 §1; scenario S15.

## Context
- Only Claude Code documents both the prompt (`prompt` on `UserPromptSubmit`) and the reply (`last_assistant_message` on `Stop`). Kiro's docs disagree on how the prompt arrives and do not document the reply. Antigravity has no prompt-submit event and passes the reply only in an undocumented transcript file.
- Decision 053 moved four parts to D3: the hook-settings check, the transcript cross-check, hook install and `owner_only` detection.
- Recorded hook payloads hold the owner's words.

## Decision
1. **Hosts.** D3 builds the Claude Code mapping fully. Kiro (D3k) and Antigravity (D3g) become follow-up items, written from real payloads recorded with D3's `--record-fixtures`, not from the docs alone.
2. **Transcript cross-check** moves to its own item, D3c. Until then a spooled turn stays `unverified` (051 §6 holds). Stated plainly: the same-user agent can write a transcript as easily as a spool file, so the check raises the cost of forging a turn; it is not proof.
3. **Fixtures.** `--record-fixtures` is off by default. Raw payloads go to `<home>/fixtures/<host>/` (0600 files in a 0700 folder). `phrone fixtures redact` copies them for `tests/adapters/fixtures/`, replacing every text value with a marker string and keeping the structure. The owner reviews before anything is committed.
4. **Hook install** is a CLI command for now: `phrone hooks install --host claude-code` adds the two hook entries to the user-level `~/.claude/settings.json` after a backup, and changes nothing when they are already there. `phrone hooks check` and a check at daemon start report missing or changed entries in health; nothing is blocked (051 §5).
5. **Permission decisions** (api-v0 §6, `decide` / `resolve`) are not in D3. They come with the decision-point API, with R1 and K1.
6. **S15** becomes active in D3; its `Status:` line changes with the owner's unlock near the merge.

## Consequences
- New backlog items D3k, D3g and D3c. R1 and K1 carry the permission flow.
- `owner_only` is derived, not an event (as decision 049): a session is `owner_only` when its host's mapping has no reply.
- Installing into the owner's real settings is the owner's step; tests use a temporary home.

# 033 — Capture only through documented host hooks; Phrone keeps its own turn log

**Date:** 2026-11-08
**Origin:** owner-initiated. The owner rejected manual chat export ("not a real world solution") and reading host-internal storage ("do not overcomplicate… tomorrow if something new comes up you will recommend something new"). The assistant proposed the hook-only rule, and the owner approved it ("go ahead").

## Context
- The owner tests in Kiro, builds with Claude Code, and will also use Antigravity and Phrone's own UI.
- Reading each host's transcript storage ties Phrone to formats nobody promised to keep. Kiro IDE storage is undocumented and has changed between releases. Manual export depends on the owner remembering to do it.
- Hooks that pass JSON on stdin are a public contract that each vendor documents (Claude Code hooks; Kiro Prompt Submit / Agent Stop with shell-command actions).

## Decision
1. **One capture path for every host:**
   - On prompt submit: `phrone turn --in` receives the owner's words verbatim.
   - On agent stop: `phrone turn --out` receives the agent's reply verbatim, where the host passes it.
2. **Phrone keeps its own turn log**, and extraction reads only that log. This applies to Claude Code too: Phrone no longer scans its transcript folder. An adapter may read a reply from a path **the hook itself passes** (for example Claude Code's `transcript_path` on Stop), but never by searching a host's storage.
3. **Never** read a host's internal storage. **Never** require a manual export.
4. **A host adapter is a mapping file:** which hook to use, and which JSON field carries the text, the session and the project. A new IDE means a new mapping, not a new design.
5. **Degraded mode is accepted and shown.** If a host doesn't pass the agent's reply, Phrone captures the owner's side only and marks those sessions `capture: owner_only`. No workaround is built.
6. **The same hook carries recall:** prompt in, "decided before" context out, where the host lets hook output reach the agent. Otherwise recall goes through the MCP tool (decision 034).

## Consequences
- The transcript reader is replaced by a turn logger (`ARCHITECTURE-v1.html` §03).
- ~~Exp K1~~ dropped by the owner (2026-11-09): every host the owner uses can call the Phrone CLI or MCP. Adapters record their first real payloads as test fixtures (`--record-fixtures`), and `owner_only` mode is detected automatically.
- Bulk backfill of old conversations (as in Exp 2 / 2b) stays a one-off developer import, not a product capture path.

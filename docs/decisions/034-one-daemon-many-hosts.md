# 034 — One local daemon per user serves every host, the UI and the CLI

**Date:** 2026-11-08
**Origin:** owner-initiated requirement ("same instance of phrone talking to my claude code, kiro ide, antigravity and its UI too"). The assistant withdrew its own "no daemon in v1" proposal, and the owner approved the design ("go ahead"). Confirms the shape of decisions 004 and 010.

## Context
- With several hosts and a UI running at once, a CLI-per-hook design fails in three ways:
  - Concurrent appends to one hash chain.
  - Recall starts cold on every call.
  - The UI has nothing live to watch.

## Decision
1. **`phroned`, one daemon per user.** It is the **single writer** for the personal ledger and the hash chain, and the only process that writes the project ledger files. It keeps indexes warm, owns the review queue, learning state and flags, and pushes live updates to the UI.
2. **All clients use the API from decision 010** over the local socket:
   - Hook adapters (Claude Code, Kiro, Antigravity).
   - The MCP server, for hosts where hook output can't reach the agent.
   - The Phrone UI.
   - The CLI.
3. **Hooks never block or fail a session.** `phrone turn` writes to a spool file when the daemon is down, and the daemon picks it up at start. Hooks have a hard timeout.
4. **Decisions are scoped by project, not host.** Every turn carries `{host, session_id, project}`. A decision made in one host is recalled in every other host working on the same project.
5. **One review queue.** Confirming in any client clears the item everywhere.
6. **Cross-host conflicts:** two active answers to one question break invariant I4. The owner is asked to choose; neither silently wins.

## Consequences
- Proposal 3 is revised: hook adapters for Claude Code, Kiro and Antigravity, plus a minimal MCP server (recall and propose) and the Phrone UI, all talking to `phroned`. The Kiro steering compiler moves into v1. This is a scope change to 028, approved here.
- The schema's `correlation` gains `host`. `observer` identifies the adapter.
- Multi-machine sync is out of scope for v1. Project ledgers sync through git.
- Phase 1 adds the daemon, the spool and the socket API (the subset of `spec/api-v0.md` that v1 needs).

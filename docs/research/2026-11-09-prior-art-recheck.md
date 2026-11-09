# Prior-art recheck — 2026-11-09

**Why:** the owner asked "are we reinventing the wheel?" before core work (C1, D1, D2) starts. The 2026-11-02 survey covered general memory layers. This recheck covers tools built specifically for **decision memory for coding agents**, and the **capture layer**.

**Method:**
- Three web-only research subagents, which read no local files.
- I then spot-checked the claims that drive the conclusions against the original pages: the claude-mem LICENSE and GitHub API, the projectmem README, and the RoBrain README.
- Feature absence ("not found") means not found in the README, docs or paper. Nobody read the full source code.

## What exists

| Project | Licence · size · activity | What it is | Closest overlap with Phrone |
|---|---|---|---|
| **claude-mem** | Apache-2.0 (verified) · ~115k stars · pushed 2026-11-09 · ~1 main maintainer | Hooks capture sessions from Claude Code, Codex, Cursor, Antigravity, …; a local worker (HTTP on localhost); a disk spool; SQLite + Chroma; AI-compressed observations injected into later sessions | **Capture layer**: hooks, local worker, spool with exactly-once handoff, SQLite |
| **projectmem** | MIT (verified) · ~880 stars · active · Python | A local event-sourced log (`events.jsonl`) of issues, attempts, fixes and decisions, fed by git hooks and MCP; flags stale memories by file churn; "never deletes a memory"; "a human decides" (verified) | Local append-only log; decisions; supersede; churn-based staleness |
| **RoBrain** | Apache-2.0 (verified) · ~90 stars · active · company-backed (cloud tier) | Team decision memory; hook/MCP capture across 5 tools; Postgres + pgvector; LLM-classified turns | Provenance (session, turn, excerpt); `rejected[]` alternatives; graph `conflicts_with / extends / related_to`; lifecycle `active / superseded / invalidated`; `robrain review`; "who decided" = git `user.email` (all verified) |
| DecisionNode | MIT · 82 stars · dormant since 2026-04 | An MCP decision store; JSON + vectors via the Gemini API | Shallow: decisions + semantic search |
| Memory Trail | CC BY 4.0 · 3 stars | A Markdown convention (DECISION_MEMORY.md), not software | Proposed → Active by convention |
| Lode → Tracework | No LICENSE file · 2 stars | Work reports from sessions; its decision-query feature appears removed | Little |
| Waypath, Lore, Archiva | Small or new | Waypath: SQLite + MCP with a `promote → review` gate. Lore: Claude Code hooks into a daemon. Archiva: staleness by code fingerprint | Pieces of the gate and of staleness |
| GitHub Copilot Memory | Built-in, cloud, preview | Fact memory with citations, validated against the branch, auto-expiry after 28 days | Staleness checking for facts |

## What is common (Phrone would duplicate it)
- Capture through hooks or MCP into a local store, with a spool when the worker is down.
- Decisions with rationale and rejected alternatives.
- A supersede / deprecate lifecycle.
- Some review or promote step.
- Deleting memories.

## What we found nowhere
1. **Origin as a field:** did the owner decide, or did the assistant propose it? Plus the verbatim approval quote. RoBrain records the git author, not owner-vs-assistant.
2. **Canonical scoped questions**, with "Decided on …, because …. Still true?" recall when a question repeats.
3. **Typed `assumes / answers / raises / reverses` links with transitive needs-review flags.** Others flag by file churn (projectmem), code fingerprint (Archiva) or similarity (DecisionNode).
4. **Principles drawn from confirmed decisions with evidence and confidence**, inactive until accepted, and compiled into CLAUDE.md / AGENTS.md.
5. **A hard gate:** nothing counts until the owner confirms it. Waypath comes closest.
6. **Integrity:** a hash-chained, signed ledger; crypto-shredding forget; a capture design that assumes the same-user agent may forge turns. claude-mem removed authentication from its worker in v12.3.7 ("no real security benefit for single-user local deployments"; from the research report, not spot-checked), and lets any local process read or inject memory.

## Capture layer: build or reuse?
claude-mem's spool design solves the same mechanical problem well:
- one atomic file per event;
- idempotency keys;
- consumed markers for exactly-once handoff;
- `expired/` and `corrupt/` folders;
- nudge + watch + sweep draining.

Under Apache-2.0 we may reuse the design, and code with attribution.

Building Phrone **on** claude-mem is blocked by:
- **Prompts bypass its spool.** They go over HTTP and are lost when the worker is down, which conflicts with decision 040.
- **Summaries are its primary record.** Phrone needs verbatim turns as evidence.
- **It uses a cloud LLM, with telemetry on by default.**
- **It has no authentication, integrity or forget.** Upstream closed "delete observations" as not planned.
- **It has no Kiro adapter.**
- **Its schema churns:** 15 major versions in about 14 months.
- **It runs on Node/Bun,** not in a Rust daemon.

## Conclusion
- **Not reinventing the product.** The judgment model (origin, questions, `assumes` flags, principles, hard gate) and the integrity layer were not found elsewhere.
- **Partly reinventing capture.** The mechanics are solved; the difference is the trust model (verbatim, authenticated, no silent loss, encrypted, forgettable).
- **Risk:** RoBrain is active, funded and moving in this direction (provenance, review, a decision graph).

## Proposed changes (owner decides)
1. **D2 (hook + spool) spec borrows claude-mem's spool mechanics, with attribution** (Apache-2.0 NOTICE). Every turn kind goes through the spool.
2. **Later: importers** for projectmem `events.jsonl`, claude-mem's database and RoBrain exports, as unconfirmed proposals in the review queue. This positions Phrone as the judgment layer on top of capture tools people already run.
3. **Keep the differentiators first.** The questions, `assumes` propagation and principles are the reason Phrone exists. Consider moving E1 (extractor) and C4 (propagator) earlier relative to polish items.
4. **Watch RoBrain.** Recheck before M1.

## Owner decision
Continue the original plan (decision 042). The proposed changes above are not adopted for now.

## Not checked
- Full source code of any project.
- Whether claude-mem validates Host/Origin headers (DNS rebinding).
- Kiro's built-in memory docs (page redirected).
- Nauro, commitlore, agentmemory (seen in passing).

## Sources
- claude-mem: https://github.com/thedotmack/claude-mem · https://raw.githubusercontent.com/thedotmack/claude-mem/main/LICENSE · https://docs.claude-mem.ai/hooks-architecture · https://raw.githubusercontent.com/thedotmack/claude-mem/main/src/cli/spool-hook-event.ts · https://intel.aikido.dev/cve/AIKIDO-2026-10620
- claude-mem-lite: https://github.com/sdsrss/claude-mem-lite
- projectmem: https://arxiv.org/html/2606.12329v1 · https://github.com/riponcm/projectmem
- RoBrain: https://github.com/adelinamart/robrain
- DecisionNode: https://github.com/decisionnode/decisionnode
- Memory Trail: https://github.com/frmoretto/memory-trail
- Lode / Tracework: https://github.com/KKenny0/Lode
- Waypath: https://github.com/TheStack-ai/waypath · Lore: https://github.com/amarlearning/lore · Archiva: https://github.com/Jalkarna/archiva
- Copilot Memory: https://docs.github.com/en/copilot/concepts/agents/copilot-memory

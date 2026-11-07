# 027 — Prove it first: pause the contract freeze until experiments decide the scope

**Date:** 2026-11-08 · **Source:** red-team review (`docs/reviews/2026-11-08-red-team.md`)
**Origin:** owner-approved proposal (option "a")

## Decision
- The JSON Schema / operation catalog freeze is paused.
- Run the cheapest experiments first: (1) transcript replay — done, failed for permission prompts; (2) conversation decision extraction against session-2 ground truth; (3) one weekend of principle extraction; (4) miner + AGENTS.md script shown to 5 developers; (5) 5 embedder conversations.
- After (2), choose the v1 scope: the full act/ask engine, or the smaller **judgment ledger** (capture decisions from conversations and docs → principles → AGENTS.md / CLAUDE.md) first.

## Consequences
Roadmap gains Phase 0.5 "Prove it first". Embedder, training, compiler-breadth and index work wait for the scope decision.

# 028 — v1 scope: judgment ledger first; act/ask engine deferred

**Date:** 2026-11-08
**Origin:** owner-approved proposal ("1. I agree"), based on experiments 1, 2 and 2b

## Context
- Exp 1: permission prompts carry almost no judgment (6 human decisions out of 1,118 tool calls in about a week).
- Exp 2 / 2b: decisions can be recovered from conversations, including unlabelled ones, with evidence and origin, and without crediting the owner for the assistant's judgment.
- The red team found Phase 1 was five products for one person.

## Decision
**In v1:**
- Opt-in capture from Claude Code conversations, per project.
- Miner for decision docs and ADRs.
- Extraction with an `origin` tag (owner_initiated / owner_approved_proposal) and an evidence quote.
- Review queue: confirm / edit / reject.
- Principles the owner accepts.
- Compile to AGENTS.md and the user-level CLAUDE.md.
- Local hash-chained record, forget, threat model.

**Deferred** until the ledger proves useful:
- Act/ask engine (`decide()`, autonomy levels).
- SDKs, embedders and business use.
- Training datasets and model registry.
- MCP proxy; Cursor / Kiro / Copilot / skills compilers.
- Vector and graph indexes.
- Most of the 11 screens.

Nothing deferred is deleted. The specs remain the long-term direction.

## Consequences
- PLAN.md roadmap is re-cut around the ledger.
- Schema gains `origin` and an approval reference on every decision.
- Pass criteria for v1 come from the red team's "prove it first" list (Exp 3 and 4).

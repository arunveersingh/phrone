# 013 — Mine codebases for candidate decisions; compile principles to each tool's artifacts

**Date:** 2026-11-07
**Origin:** feature owner-initiated ("scans the code base, builds the decisions… converted into skills, steering, rules"); design owner-approved proposal

## Context
Cold start is the weakest point: a new install knows nothing. Meanwhile, codebases already hold years of decisions (ADRs, reviews, reverts, rules files). Separately, every AI tool reads its own artifact format (skills, steering, rules, instructions), so principles are only useful if they reach those formats.

## Decision
- **Miners** (input adapters) scan a codebase and its history locally and write candidates with provenance `mined`, which has **zero weight** until the owner confirms each one in a review queue. Confirmation appends a `human_explicit` resolution; rejection appends `decision.excluded`.
- Author ≠ principal: for a personal principal, only material the principal authored counts as their judgment by default.
- **Compilers** (output adapters) turn **active** principles into tool artifacts by principle `kind` (constraint, preference, procedure, approval, context): CLAUDE.md, Skills, permissions and hooks for Claude Code; Cursor rules; Kiro steering; Copilot instructions; AGENTS.md; a live MCP server; training datasets (decision 012).
- Generated files carry a provenance header; every compile appends `artifacts.compiled`; hand edits to generated files return to the review queue. Writes happen only after the owner applies a diff.
- Live enforcement (hooks, MCP) is preferred over static files where the tool supports it.

## Consequences
- Schema: provenance `mined`; principle `status`, `kind`, path-glob `scope`; new surfaces for repo sources; `source.author_hash`; events `source.scanned`, `artifacts.compiled`.
- Engine worker needs a batch job queue in Phase 1; a candidates review screen joins Phase 1.
- Phase 1: docs/ADR + agent-file miner only. Phase 2: git/PR miners and the first compilers. Phase 3: skills and permissions compilers. Phase 5: live MCP server.
- Details: `spec/miners-and-compilers-v0.md`. Tool formats must be re-verified before each compiler is built.

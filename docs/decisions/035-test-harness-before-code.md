# 035 — Test harness before code; tests are the spec for AI-written code

**Date:** 2026-11-09
**Origin:** owner-initiated ("we are building this whole solution using AI, and it will be impossible to test it manually; we need to build a test harness first"). The assistant proposed the layers and guardrails, and the owner approved them ("go ahead").

## Context
- Almost all code will be written by AI. Manual testing across Claude Code, Kiro, Antigravity and the UI doesn't scale.
- The main failure of AI-built systems is code that passes tests the same AI quietly weakened.

## Decision
1. **The harness comes first** (work package WP-T, next to the threat model WP0). Both gate the first core code (WP1).
2. **Six layers** (`spec/test-harness-v0.md`):
   - **L1 Core properties:** invariants I1–I9 and the lifecycle models.
   - **L2 Adapter contracts:** recorded hook fixtures from Exp K1.
   - **L3 Multi-host simulator with chaos.**
   - **L4 Extraction evals** on golden sets.
   - **L5 Simulated owner** over simulated weeks.
   - **L6 Scenarios:** plain language, approved by the owner.
   - Plus performance budgets.
3. **Tests first.** Every work package starts with failing tests, and the AI writes code until they pass.
4. **Separate authors.** Tests and implementation are written in different sessions.
5. **Protected tests.** Any change to `tests/`, `evals/golden/`, scenarios or thresholds needs a commit trailer `Test-change-approved-by: owner`. A check fails the build without it. Only the owner approves.
6. **The owner reviews scenarios and golden labels, not code.**
7. **Manual host testing is limited to Exp K1:** one run per host, whose logs become the L2 fixtures.

## Consequences
- The evaluation spec becomes L4 and L5 of the harness.
- The build order gains WP-T. The critical path is WP0 + WP-T → WP1 / WP2 → …
- LLM calls in CI are recorded and replayed (cassettes), so CI is deterministic and free. Live evals run nightly with a cost cap.

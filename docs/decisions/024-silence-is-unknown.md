# 024 — Silence is unknown, not a weak deny

**Date:** 2026-11-08 · **Source:** red-team F8
**Origin:** red-team finding; owner-approved proposal (option "a")

## Decision
A missing `PostToolUse` (interrupts, plan changes, other hooks, classifier denials, crashes, slow tools) resolves the point as `unknown`, outside the evidence set. Only explicit denials (user reject or abort, recorded in the transcript or by the surface) count as deny. `human_inferred` is kept only for inferences with a positive signal.

## Consequences
Replaces the "no tool ran → deny" rule in the schema and API walk-through.

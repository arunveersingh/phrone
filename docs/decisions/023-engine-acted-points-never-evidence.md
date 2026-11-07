# 023 — A point the engine acted on is never evidence

**Date:** 2026-11-08 · **Source:** red-team F1
**Origin:** red-team finding; owner-approved proposal (option "a"); 5% random-ask rate assistant-added detail

## Context
After `decide` returned `act`, `PostToolUse` was resolved as "human_observed allow" at full weight. The engine would learn from its own actions and ratchet its autonomy up.

## Decision
- If a point has an `action.taken`, its effective decider is `engine` and it is not admissible evidence, regardless of later events.
- `PostToolUse` after an engine act may only emit `outcome.observed`.
- The validator rejects a human-provenance resolution on such a point unless it comes from `owner_ui` as an explicit override (which is strong evidence).
- To keep calibration honest after acting starts, the engine asks instead of acting on a random sample of would-act cases (rate set in Settings, default 5%).

## Consequences
Replay rules and API validator updated.

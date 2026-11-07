# 022 — Open decision points only where a human is actually asked

**Date:** 2026-11-08 · **Source:** red-team F2
**Origin:** red-team finding; owner-approved proposal (option "a")

## Context
The API walk-through opened a decision point on every `PreToolUse`, which fires on every tool call, including ones allowed by config, permission modes and read-only tools. Experiment 1: 98.7% of tool calls never reach a human. Recording them as human choices would fill the evidence set with non-decisions.

## Decision
- Decision points open only on surfaces where a human is asked: `PermissionRequest`, `AskUserQuestion`, `ExitPlanMode` (and, later, conversation decisions — see experiment 2).
- `PreToolUse` is used only as the **act** surface (to return a verdict), never to open a point.
- Calls allowed by config or auto mode are not decisions; at most they are counted as context in Health.

## Consequences
`spec/api-v0.md` §6 rewritten. Hook adapter keys on `PermissionRequest`.

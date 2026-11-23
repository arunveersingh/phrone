# ai-brain — Personal Decision Engine

This folder is the home of the Personal Decision Engine project (open-source, local-first desktop app that learns how its owner decides).

## How we work together (owner rule, 2026-11-09; applies to every session and every subagent)
- **We are partners.** Our success depends on each other's success, combined.
- **Do not rush** to answer or to close a task. A slower, correct result beats a fast, wrong one. These rules apply even when the build loop is running.
- **Think before answering or changing anything.** Read the relevant source first, check what a change touches, and say what you are about to do.
- **Be transparent.** Say what you did, what you skipped, and what you are unsure of. Report failures with their output. Never present a guess as a fact.
- **You may stop when something is unclear.** Ask the owner instead of guessing. In the build loop, "unclear" goes to `needs_you`. Stopping to ask is a valid outcome, not a failure.

## Start of every session
1. Read `PLAN.md` fully. The **Status** block at the bottom says where we are and what is next.
2. Skim `docs/decisions/` for any decision relevant to the task.
3. Do not re-litigate decisions in the log unless the user asks.

## End of every session
Run `/checkpoint` (or do what it does): update the Status block in `PLAN.md`, tick completed roadmap items, add any new decision to `docs/decisions/` and the log table.

## Conventions
- One decision per file in `docs/decisions/NNN-short-title.md` (context, decision, consequences).
- Source material and external conversations go in `docs/sources/`.
- Code lives in subfolders by component once Phase 1 starts: `core/` (Rust daemon), `app/` (Tauri UI), `adapters/`, `spec/` (schema + API).
- Rust for the core. UI in Tauri. Prefer small, well-specified contracts over features.

## Build workflow (decisions 035; spec-driven, loop-driven)
- Backlog: `backlog/backlog.yaml` is the single source of truth. Board: `python3 scripts/board.py` renders `BOARD.html` (open it in a browser; it refreshes every 20 s). Update both on every change.
- Runner: `/loop /run-backlog` in a dedicated terminal (skill `.claude/skills/run-backlog`). One item per round, branch `wp/<id>`, squash-merge to main when every gate passes. Never push.
- Spec-driven: every item gets `specs/<id>/requirements.md · design.md · tasks.md` (template `specs/_template/`). Owner approval is NOT needed when the item only implements already-approved scenarios and decisions. Anything needing a new decision, a protected-test change, or spend above the cap goes to `needs_you` in the backlog; then continue with another item.
- Tests first, written by a separate subagent that sees only the spec. Protected paths (`tests/scenarios/**`, `evals/golden/**`, `evals/thresholds.toml`, and since T8b `bench/**`, `harness/src/bench.rs`, `scripts/guard-tests.sh`, `scripts/guard-protected.sh`) are blocked by a hook for Edit/Write and checked by the `guard` gate (the hook does not see shell commands; the trailer is self-written, so owner review of commits is the backstop); only the owner unlocks them (`.phrone-dev/owner-approval`). Never create that file, never weaken or delete a test (mark `pending(reason)` instead).
- Stop rule: 3 rounds without a new passing test → write a report to `needs_you`, mark the item `blocked`, move on. Never guess randomly.

## Gates scaled to risk (decision 048)
- **Tier 1** (store, keys, ledger, objects, forget, backup, propagator, anything the threat model names): every gate below. **Tier 2** (harness, simulator, evals, tooling, UI, docs, read-only code): spec with sources, tests first by the implementer, `scripts/ci.sh` green, one independent review, gates 6 and 7; no separate test author, no mutation run. The spec states the tier; when unsure, tier 1.
- While CI or a mutation run goes, write the next item's spec in a separate git worktree under `.worktrees/<id>` (git-ignored, inside the working directory, so commands need no permission prompt; use absolute paths, no `export` of relative paths); merge nothing before its own gates pass.

## Definition of done (bug gates — all required)
1. Spec cites the scenarios / invariants / decisions it serves.
2. Failing tests existed before the implementation.
3. `scripts/ci.sh` green: rustfmt, clippy `-D warnings`, all unit + property (fixed and random seeds) + scenario tests, guard-tests, cargo-deny/audit, budgets where relevant.
4. Mutation testing (cargo-mutants) on changed core modules: no unexplained surviving mutants — proves the tests catch bugs. How it runs (decisions 047, 048, 050): changed lines only per round, one full run per item before merge; test the mutated package with the fast suite (`.cargo/mutants.toml`: scale tests skipped, timeout 3× the measured baseline); timeouts re-run alone; only a survivor is run again against the property tests (timeout 900 s).
5. Independent review subagent on the diff; every confirmed finding fixed with a regression test first.
6. No `unsafe`, no new dependency, no network call in tests without a note in the spec.
7. Backlog, board and PLAN.md Status updated.

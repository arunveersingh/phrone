# T5 — Requirements

**Serves:** `spec/test-harness-v0.md` §8.5 ("every invariant and every lifecycle transition has at least one test; a script checks this mapping"), §8.4 (pending is visible, never silent); `docs/foundations/formal-model.md` §5 (lifecycles), §11 (I1–I9); decision 035 (DoD gate 3). Builds on T3 (scenarios) and T4 (`tests/models/`, property tests).

## User-visible behaviour

### The map
- R1 **Universe.** The items to cover are:
  - every invariant `I<n>` in the table of formal-model §11 (I1–I9 today), read from that file;
  - every numbered lifecycle transition `<Kind>#<n>` in `tests/models/mod.rs` (one item per kind and number, e.g. `Decision#6`, even when the number has several source states), read from that file.
  Nothing is hard-coded: a new invariant row or transition becomes a new item.
- R2 **Tags.** A test declares what it covers with a line comment `// covers: <id>, <id> …` placed above it. Ids are `I<n>`, `<Kind>#<n>`, or a range `<Kind>#<a>-<b>` (inclusive). Ids are separated by commas and/or spaces.
- R3 **A tag counts only on a test:** a `#[test]` attribute must appear after the tag and before the next `fn` line. A tag anywhere else is an error, with file and line.
- R4 **Unknown ids are errors:** an id not in the universe (typo, wrong kind, number out of range, bad range) is an error, with file and line.
- R5 **Pending is visible:** if every test covering an item is `#[ignore …]` (an `#[ignore` line between the tag and the next `fn`), the item is reported `PENDING`, not `COVERED`. Pending items do not fail the check (they are visible, §8.4).
- R6 **Sources scanned:** every `*.rs` file under `tests/` and `harness/` (recursively). Nothing else.
- R7 **Output:** one line per item in universe order — `COVERED <id> <n> test(s)`, `PENDING <id> <n> test(s)` or `UNCOVERED <id>` — then errors as `ERROR <file>:<line>: <message>`, then the summary `coverage: <covered>/<total> covered, <pending> pending, <uncovered> uncovered, <errors> errors`.
- R8 **Exit code:** 0 when there are no `UNCOVERED` items and no errors; 1 otherwise; 2 when the universe cannot be read (missing file or zero items).
- R9 **Script:** `scripts/coverage-map.py`, Python 3 standard library only (python3 is already required by `scripts/board.py`; no new dependency). `--root <dir>` (default: the repository root) so tests can run it on fixture trees.

### CI
- R10 `scripts/ci.sh` gets a gate `coverage` (after `guard`, before `harness`) that runs the script; `PASS coverage` / `FAIL coverage` like the other gates.

### Coverage today (this item makes the gate green honestly)
- R11 The existing tests are tagged: lifecycle (R1–R3) tests, generator properties (I2, I3, I4, I5, I7) and the pending invariant tests (I1, I6, I7, I8, I9 → PENDING where only ignored tests cover them).
- R12 A new property test proves that the generator, at the fixed seed, exercises **every** lifecycle transition in `tests/models/` (except creation transitions of `Link`, which are made by link events) under the I2–I5 checks; it carries the `<Kind>#<n>` tags. If a future transition is unreachable for the generator, this test fails, naming it.

## Out of scope
- Scenario files as coverage sources (protected; can be added with owner approval later).
- Line or branch coverage (cargo-llvm-cov).

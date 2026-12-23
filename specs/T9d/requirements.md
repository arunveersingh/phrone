# T9d — Requirements (load-sensitive tests skipped by name in nested and mutation runs)

**Serves:** decision 072 (this item; owner answer Y34, option A), decisions 047, 048, 050 (gates, mutation runs), Y12 (nested runs skip the random-seed pass, visibly), D2 R5 (a late turn is spooled, not lost); specs/D3/mutation.md "Load flakes".

**Tier 2** (tooling: CI script, harness tests, mutation settings, the scenario runner's skip): tests by the implementer, `scripts/ci.sh` green, one review, gates 6 and 7.

## The tests (decision 072 §1, and what CI showed since)
| unit | kind | where | seen failing |
|---|---|---|---|
| `r18_s15_owner_only_host_turns_are_stored_and_labelled_owner_only` | cargo test | `tests/adapters/owner_only.rs` (harness `adapters_owner_only`) | nested run, E1a CI run 3 |
| `replay_never_blocks_when_an_entry_is_swapped_for_a_fifo` | cargo test | `daemon/tests/spool_limits.rs` | beside CI, E1a CI run 1 |
| `health_never_blocks_when_a_loss_mark_is_swapped_for_a_fifo` | cargo test | `daemon/tests/spool_limits.rs` | beside CI, E1a CI run 1 |
| `silence_spools_within_the_deadline_plus_15_ms` | cargo test | `cli/tests/turn.rs` | nested run, T6c CI run 2 |
| S13 | scenario | `tests/scenarios/` via `harness/tests/scenarios.rs` | nested runs (V1b CI run 4, harness case 11) |
| S15 | scenario | same | nested runs (V1b CI run 4, harness case 11) |

## Behaviour
**R1, one list.** `scripts/load-sensitive.txt` lists each unit, one per line: `test <name> <reason>` or `scenario S<n> <reason>`. Blank lines and `#` comments are allowed.

**R2, when they are skipped.** `scripts/ci.sh`'s test gate skips the listed units when the run is nested (`PHRONE_CI_NESTED=1` passed in, as today) or when `PHRONE_SKIP_LOAD_SENSITIVE=1` is set. Otherwise (a top-level CI run, the main test gate of every CI) nothing is skipped and the gate is exactly as before.

**R3, visible.** When it skips, the test gate prints, before running the tests, one line per unit: `SKIP <name> (load-sensitive, decision 072)`. The scenario runner prints `SKIP S<n> (load-sensitive, decision 072)` in place of `PASS`/`FAIL` for a skipped scenario, and its summary counts them: `scenarios: P passed, N pending, K skipped, F failed`. Never silent.

**R4, how.** A listed cargo test is left out with `cargo test ... -- --skip <name>` (a substring skip of its full name; every listed name is unique in the workspace). Listed scenarios are passed to the runner in `PHRONE_SKIP_SCENARIOS` (space-separated ids, e.g. `S13 S15`); the runner skips only the ids given there, and only when that variable is set. Scenario ids are still checked (exactly S1..S22).

**R5, the harness.** The harness cases (`tests/ci/ci_gates_test.sh`) run `ci.sh` with `PHRONE_SKIP_LOAD_SENSITIVE=1`, including case 11 (the non-nested `--gate test` run, Y12), whose S13/S15 failures were load alone (decision 072 §4: case 11 is not itself skipped).

**R6, mutation runs.** `.cargo/mutants.toml` skips the listed cargo tests by name, each with its reason in a comment, as the scale tests are. A check fails when a listed `test` entry is missing there. Scenarios are not skipped in mutation runs (the scenario runner runs only when the harness package is mutated; noted).

**R7, the list stays true.** A check fails when a `test` entry names no test function in the workspace, or a `scenario` entry names no scenario file.

**R8, unchanged.** No assertion, deadline or budget changes; no test in `tests/` is changed (decision 072 §3).

## Out of scope
- Making those tests robust under load (they keep their deadlines).
- Other flakes not seen failing for load (none known).

# T3 — Design

## Modules and interfaces
- New workspace member `harness/` → crate `phrone-harness` (lib + integration test `tests/scenarios.rs`), no external dependencies.
- `phrone_harness::scenario`:
  - `parse(file_name: &str, text: &str) -> Result<Scenario, ParseError>`; `Scenario { id: u8, title, serves, status: Status, steps: Vec<Step> }`, `Status::{Active, Pending(String)}`, `Step { keyword: Keyword, text, line }`, `Keyword::{Given, When, Then, And}`; `ParseError { line, message }`.
  - `Registry` with `register(prefix, fn(&mut World, &str) -> Result<(), String>)` and `run(&Scenario) -> Outcome::{Pass, Pending(reason), Fail(String)}`.
  - `load_dir(path) -> Vec<(file_name, Result<Scenario, ParseError>)>` sorted by name; only `*.scenario` regular files.
- `harness/tests/scenarios.rs`: loads `<workspace>/tests/scenarios`, prints one line per scenario + the summary, asserts: no FAIL, no parse error, exactly ids 1..=22 present.

## Data
Scenario text files only.

## Failure modes
- Unreadable dir → test fails. Tracked-only: the runner doesn't consult git; guard (T2) stops untracked/unapproved changes reaching main.

## Tests that prove it
- Unit tests in `harness/src/scenario.rs` (or `harness/tests/parser.rs`): R2 header parsing, R4 pending, R5 unbound step fails, R6 each malformed case, R8 prefix registry; R7 count check on a temp dir with 21 files.
- The 22 files themselves (R1) + `scenarios.rs` (R3, R4, R7).

## Review fixes
Code A1, A2, A4, A5 and B3 fixed with tests first (`harness/tests/parser_review.rs`); mutation follow-ups in the same file (50/50 caught). Scenario wording B1 (S06, S07 confirmed links on active decisions) and B4 (S11 map reference) fixed by the test author. A6 (misnamed files ignored) is accepted: the id-count check still fails closed.

# T5 — Design

## Script `scripts/coverage-map.py`
1. Universe:
   - invariants: lines of `docs/foundations/formal-model.md` matching `^\| *I(\d+) *\|`, in file order;
   - transitions: in `tests/models/mod.rs`, each `static <NAME>: Machine = Machine {` block, its `kind: ObjectKind::<Kind>`, and every `t(<n>, …)` call in its `transitions` list; items `<Kind>#<n>`, deduplicated, in file order (machines in the order they are declared, numbers in table order).
2. Scan `tests/**/*.rs` and `harness/**/*.rs` (sorted paths). For each line whose comment part matches `//\s*covers:\s*(.*)`: parse ids; look ahead to the next line that starts (after whitespace and `pub `/`async `) with `fn `; require a `#[test]` between; note `#[ignore` between.
3. Report as R7; exit as R8.

`Link#1` (∅→Proposed): the generator creates links with `Event::Link` (Link #1); R12 counts those.

## CI
`gate_coverage() { need python3 && python3 scripts/coverage-map.py; }` and `ALL_GATES="fmt clippy test deny guard coverage harness"`.

## Generator test (R12)
In `tests/properties/generator.rs`: fold N sequences from the fixed-seed strategy, recording `(kind, n)` of every `Create`/`Step` event (and `(Link, 1)` for every `Link` event); assert the set equals every transition in `models::machine(kind)` for all kinds; failure lists the missing ones. `max_events` and the number of sequences are chosen so the test runs in well under a few seconds.

## Tests that prove it
`tests/ci/coverage_map_test.sh`: TAP, fixture trees under `$TMPDIR` with a tiny formal-model table and models file: all covered → 0; one uncovered → 1 with `UNCOVERED`; tag not on a test → ERROR; unknown id / bad range → ERROR; only-ignored → PENDING and exit 0; range expands; multiple ids per tag; tag in a non-`.rs` file ignored; missing models file → 2; real repo → 0 (after R11/R12). Plus `ci_gates_test.sh` keeps passing with the new gate.

## After review
- Source is lexed first: comments removed, string and char contents blanked. Tags count only as whole-line `//` comments; braces, attributes and `t(...)` inside strings or comments are ignored.
- Only blank lines, comments and attributes may sit between a tag and its `fn`; any other item (struct, `const fn`, `mod`) is an error. `ignore` anywhere in those attributes (`#[test] #[ignore]`, `#[cfg_attr(..., ignore)]`) makes the test pending.
- Fail closed on the universe: every `t(<n>, …)` call in the models file must lie in a readable `Machine` block, and every row of the §11 table must be an `I<n>` row (backticks allowed, `I01` = `I1`); otherwise exit 2. Rows outside §11 are ignored. A non-UTF-8 universe file is exit 2.
- **Known limit (follow-up, not T5):** R6 scans every `.rs` file under `tests/` and `harness/`, including files no Cargo target compiles. A tag in such a file counts. Checking against Cargo targets needs `cargo metadata` and a spec change; until then the guard (R1–R4) and review catch stray test files.

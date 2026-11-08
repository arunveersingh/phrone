# T1 — Design

## Modules and interfaces
- `Cargo.toml` (workspace, resolver 3, edition 2024, shared `[workspace.lints]`: `unsafe_code = "forbid"`, clippy `all = deny`).
- `core/` → crate `phrone-core` (lib). Only a placeholder `version()` fn for now; real modules arrive in WP1.
- `rust-toolchain` is not pinned (Homebrew rust 1.97, no rustup).
- `deny.toml`: licenses allow Apache-2.0, MIT, BSD-2/3, ISC, Unicode-3.0, Zlib; bans multiple-versions = warn; advisories default; sources: crates.io only.
- `scripts/ci.sh [--gate NAME]`: POSIX sh, `set -u`; each gate is a function; prints `PASS name` / `FAIL name[: reason]`; runs all selected gates, exits non-zero if any failed (so one run shows every failure).

## Data
None.

## Failure modes and how they are handled
- Tool missing → `FAIL <gate>: tool missing`, non-zero (R7).
- Run from another cwd → script `cd`s to repo root.

## Tests that prove it (test name → requirement)
- `tests/ci/ci_gates_test.sh` copies the repo (without `target/`) to a temp dir and mutates it:
  - clean → exit 0, all four PASS lines (R1, R2)
  - badly formatted file → FAIL fmt (R3)
  - `let x = 1; let _ = x == x;`-style clippy lint → FAIL clippy (R4)
  - `#[test] fn f(){ panic!() }` → FAIL test (R5)
  - workspace crate depends on a path crate with `license = "GPL-3.0-only"` → FAIL deny (R6, R9)
  - PATH without cargo-deny → FAIL deny: tool missing (R7)
  - `--gate fmt` only prints the fmt line (R8)

## Review fixes (independent review, 2026-11-09)
1. Nesting: only `PHRONE_CI_NESTED=1` skips harness, and it prints `SKIP harness (nested run)` → case_nested_env.
2. FAIL label always names the gate; a reason (`tool missing`) comes from a side file written by `need`, never from gate output → case_fail_label.
3. The harness test sets `PHRONE_CI_NESTED=1` when it runs ci.sh, so it never recurses → case_clean checks `SKIP harness`.
4. case_deny asserts `licenses FAILED`, so an offline advisory-DB fetch error can't fake a pass. The deny gate needs the network (noted in ci.sh).
Also: harness with no test files fails; missing `cargo` reports `tool missing`.

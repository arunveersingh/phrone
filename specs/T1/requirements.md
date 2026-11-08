# T1 — Requirements

**Serves:** decision 035 (test harness before code; CI gates), CLAUDE.md "Definition of done" gate 3; `spec/test-harness-v0.md` §1 (layout), §8 (guardrails). No scenario or invariant directly — T1 is the substrate every later scenario/invariant test runs on.

## User-visible behaviour
- R1: WHEN `cargo build --workspace` runs at the repo root THEN a Cargo workspace builds, containing at least the `core/` crate (`phrone-core`, Rust, `#![forbid(unsafe_code)]`).
- R2: WHEN `scripts/ci.sh` runs on a clean tree THEN it runs the gates in order fmt → clippy → test → deny, prints one `PASS <gate>` line per gate, and exits 0.
- R3: WHEN any Rust file is not rustfmt-formatted THEN `scripts/ci.sh` prints `FAIL fmt` and exits non-zero.
- R4: WHEN code triggers any clippy warning THEN `scripts/ci.sh` prints `FAIL clippy` and exits non-zero (clippy runs with `-D warnings` on all targets).
- R5: WHEN any workspace test fails THEN `scripts/ci.sh` prints `FAIL test` and exits non-zero.
- R6: WHEN a dependency violates `deny.toml` (license not in the allow list, banned crate, known advisory) THEN `scripts/ci.sh` prints `FAIL deny` and exits non-zero.
- R7: WHEN a required tool (cargo-deny) is missing THEN `scripts/ci.sh` prints `FAIL <gate>: tool missing` and exits non-zero — a gate is never silently skipped.
- R8: WHEN `scripts/ci.sh --gate <name>` is given THEN only that gate runs (for fast local loops). Later gates (guard-tests T2, mutants, budgets T8) plug in as named gates.
- R9: The crate license allow-list in `deny.toml` is compatible with Apache-2.0 (decision 007).

## Out of scope
- guard-tests (T2), scenario runner (T3), property tests (T4), budgets (T8), mutation gate wiring (added when core modules exist; run per-item by the runner).
- Remote CI (GitHub Actions) — nothing is pushed.

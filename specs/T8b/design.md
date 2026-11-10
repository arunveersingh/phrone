# T8b — Design

## Changes
- `scripts/guard-tests.sh` `is_protected()`: add `bench|bench/*|harness/src/bench.rs|scripts/guard-tests.sh|scripts/guard-protected.sh` to the case-insensitive pattern list. Update the header comment for R1.
- `scripts/guard-protected.sh`: add the same paths to the `case`. After review F2, the hook normalises the path with python3 (`os.path.realpath`; python3 is already required by the coverage gate, so this is no new dependency) and matches case-insensitively, failing closed.
- Tests:
  - `tests/ci/guard_tests_test.sh`: new cases only, never edit existing ones. For each new path: a commit without the trailer is a violation; a commit with the trailer passes. Plus case-insensitive `BENCH/x` and the bare `bench`.
  - New `tests/ci/guard_protected_test.sh` for the hook. It feeds JSON (`{"tool_input":{"file_path":...}}`) on stdin, with and without an approval file. It runs against a temporary copy of the script inside a temporary root, so it never touches the real `.phrone-dev/`.
- `scripts/ci.sh`: no change needed if `gate_test` already runs every `tests/ci/*_test.sh`. Check and wire in if not.
- Docs per R4.

## Known limits (R5)
1. **The hook only covers Edit and Write.** Bash can write a protected file (for example `cat >`), and the hook never sees it.
2. **The trailer is self-asserted.** The runner writes commit messages, so the guard trusts whoever commits.
3. **On `main` the guard range is empty.** It protects a change only while CI runs on the branch, which the runner does.
4. **The runner runs `scripts/ci.sh` from its own branch.** A branch that edits ci.sh (now protected) could still skip the gate in that same run. The base guard catches the ci.sh change only if it runs. Only the owner's review, or CI run from a place the runner does not control, closes this.
5. **The budget test can be switched off without touching a protected path,** for example by removing its `[[test]]` entry in `harness/Cargo.toml` or by redirecting `pub mod bench` in `harness/src/lib.rs`. Protecting those files is the owner's call: every harness change would then need the trailer.

Mitigations available to the owner, not built here:
- review `git log --grep 'Test-change-approved-by'` after each session;
- sign owner-approved commits with the owner's own key;
- extend the hook to Bash commands that name protected paths, which is heuristic.

## Failure modes
- Over-matching (for example `harness/src/bench.rs.bak`). Exact file names are used for the two files and a prefix for `bench/`.
- The new hook test touching the real approval file. It uses a temporary root only.

## After review
- **F1 (High):** the guard ran from the branch, so it was circular. Fixed: ci.sh runs `main:scripts/guard-tests.sh`, and ci.sh is protected. Tests: guard cases 59–63.
- **F2 (Medium):** path spellings bypassed the hook (`./`, `..`, `//`, symlink, case). After T8b this could also rewrite the hook itself. Fixed by normalising and matching case-insensitively, failing closed. Tests: hook cases 24–36.
- **F3 (Low):** the hook missed bare paths. Fixed with one list, equal to the guard's. Tests: hook cases 37–42.
- **Unsure (budgets disabled via Cargo.toml / lib.rs):** recorded as known limit 5, a question for the owner.
- **Mutation testing:** cargo-mutants does not apply to shell scripts. The case tables are the mutation proxy: every protected-path pattern has a "without trailer → violation" and a "with trailer → pass" case, plus over-match controls.

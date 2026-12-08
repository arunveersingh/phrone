# D3d mutation testing

Run 1: `cargo mutants --in-diff .worktrees/D3d-src.diff -j 2` (the diff of `core/`, `cli/`, `daemon/` sources against main, after the review fixes), fast suite (`.cargo/mutants.toml`), each mutant tested against its own package.

**66 mutants in 12 min: 43 caught, 17 unviable, 6 missed, 0 timeouts.**

The six missed, settled:
- `turnlog.rs` `seen_project` (→ `()`, `+=` → `*=`) and `recent_projects` (→ `vec![]`, `vec![String::new()]`, `vec!["xyzzy"]`): only the daemon's tests use them (the start check's project list), and a core mutant is tested with core's tests only. Re-run of every `turnlog.rs` mutant in the diff against the whole workspace (`--test-workspace=true -j 1 --timeout 600`): **8 mutants, 6 caught, 2 unviable**. The failures read: `daemon/tests/health_hooks_projects.rs` project-entry tests (`r2_project_restore_shows_handler_states`, `r5_fifo_project_file_does_not_block_start`), the right reason.
- `hookcfg.rs` `managed_problem`: match guard `NotFound` → `true` (any metadata error taken as "no managed file"). A real gap: no test had a managed path that cannot be stat'ed for another reason. New test `m1_managed_problem_names_an_unreadable_parent` (a folder with mode 000 over the file); it passes on the code and kills the mutant (single-mutant run: 1 caught).

No unexplained survivor.

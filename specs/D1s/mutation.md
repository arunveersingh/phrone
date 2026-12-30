# D1s — mutation testing (decisions 047, 048, 050)

## Run 1 (after the decision 079 fix, at 1c1e058)
`cargo mutants --in-diff .worktrees/mut-d1s/d1s.diff -j 2` over `daemon/src` and `sys/src` (diff from the merge-base with main), settings from `.cargo/mutants.toml`. Baseline 10 s build + 128 s test. 25 mutants: 12 caught, 9 unviable (no `Default` for `StopSignal`, `Receiver`, `WriterStop`, `Ended`, `SigSet`, `sigset_t`, `ExitCode` paths that do not build), 4 missed, 0 timeouts.

| Missed mutant | Verdict |
|---|---|
| `sys/src/signals.rs:27` `StopSignal::name` → `""` | **Gap**: the names were tested only in phroned's `d1s_signals`; a phrone-sys mutant runs phrone-sys's tests. Fixed: check `names` in `sys/tests/d1s_sigwait.rs`. |
| `sys/src/signals.rs:27` `StopSignal::name` → `"xyzzy"` | Same gap, same fix. |
| `sys/src/signals.rs:73` guard `sig == libc::SIGINT` → `true` | **Explained (equivalent for any test).** Differs only when `sigwait` returns 0 with a number that is neither SIGTERM nor SIGINT (left at 0, or foreign), which a test cannot cause (R15; design §7 leaves it to review, done: no findings). |
| `sys/src/signals.rs:90` fallback `imp::wait_stop_signal` → `Ok(Default::default())` | **Explained (not compiled).** The fallback is for targets other than macOS and Linux; on macOS the mutated code is never built (and `StopSignal` has no `Default`, so it would not build where it is). |

`daemon/src/main.rs` produced only an unviable mutant; its behaviour (exit codes, sockets removed) is covered by the owner-run `d1s_binary` tests (owner-run.md).

## Run 2 (the gap)
`cargo mutants --in-diff … -f sys/src/signals.rs -F name`: 2 mutants, 2 caught.

No unexplained survivor.

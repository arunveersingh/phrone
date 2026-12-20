# V1c mutation testing

`cargo mutants --in-diff .worktrees/V1c-src.diff -j 1` (the diff of `cli/src/` against main, after the review fixes, d344ac0), fast suite. Log: `.worktrees/logs/V1c-mut-1.log`.

**27 mutants in 4 min: 19 caught, 6 unviable, 2 missed, 0 timeouts.**

The two missed, settled:
- `decisions.rs` `call`, `Instant::now() + DEADLINE` → `-`, and the same in `extract.rs` `call`: owner-run only. `call` runs only after `UnixStream::connect` to the daemon's socket, which needs a bound socket (the sandbox refuses the bind, decision Q11); every in-sandbox test drives `call_on` over a socket pair, or meets a daemon that is down before the deadline is taken. With the mutant the deadline is already past, so every call fails `timed out`; the owner-run end-to-end tests (`cli/tests/decisions.rs` `r8_end_to_end_json_and_text`, and the owner-run tests of `cli/tests/extract.rs`) fail on it.

No unexplained survivor.

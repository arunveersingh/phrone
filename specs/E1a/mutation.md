# E1a: mutation runs (2026-12-08)

All runs: `cargo mutants --in-diff <main...wp/E1a over cli/src core/src daemon/src>`, settings from `.cargo/mutants.toml` (decision 050: fast suite, scale tests skipped). Baseline: 12 s build + 92 s test. The harness (tier 2) is not mutated. Lists: `.worktrees/mut-e1a/mutants.out/`.

Kinds: **G** real gap (a test now catches it), **E** equivalent or not observable (reason given), **O** caught only by an owner-run (bound-socket) test.

## Run 1: `-j 2`, auto timeout

341 mutants: 228 caught, 28 unviable, **70 missed, 15 timeouts**, about 3 h.

- **G, `millis` (63 missed):** times across month, year, leap-year and century boundaries; fractions; second 60; unparsable forms. Covered by `core/tests/mutation_gaps_e1a.rs` (separate test author, e12cf74). The design also states the limits now: impossible days are read by day count; second 60 is the next minute.
- **G, rules:** a list prefix of 3 or more digits; the non-letter guard of `(x)`; a sentence keeps its end mark; reply `c` with letter lines; `ProviderError` Display. Covered by the same file.
- **E, `core/src/extract.rs` `i + 1` → `i * 1` in `rules`:** `turns[i]` is the proposal, an agent turn, so `turns[i..]` and `turns[i + 1..]` hold the same owner turns.
- **O, `cli/src/extract.rs` `status != 200` → `==`:** only the two owner-run CLI tests (`cli/tests/extract.rs`, bound socket) see the answer of a real daemon. The owner ran them on 2026-12-08: pass. The in-sandbox CLI tests cannot bind.
- **Timeouts (15):** turnlog `collect`, `sessions` and `count`; `find_marker`; `statement`; `write_ledger`. Re-run in run 2 with `--timeout 300`.

## Run 2: `--iterate -j 2 --timeout 300`

272 mutants (256 caught or unviable in run 1 excluded; lines moved by the review fixes run again): 233 caught, 22 unviable, **14 missed, 3 timeouts**, about 2 h.

| Where | Kind | Reason or test |
|---|---|---|
| `cli/src/extract.rs:68` `!=` → `==` | O | As in run 1. |
| `core/src/extract.rs:194` `+` → `*` in `rules` | E | As run 1's `i + 1` → `i * 1`. |
| `core/src/extract.rs:334` `\|\|` → `&&` (field is digits) | G | A sign parses as an `i64` (`+1`, `-1`). `r9_signs_and_single_wrong_separators_are_unparsable`. |
| `core/src/extract.rs:341, 344` `\|\|` → `&&` (separators) | G | Only the separator at index 7, or only the one at 16, wrong. Same test. |
| `core/src/extract.rs:377` `- 1` → `+ 1`, `/ 1`; `:379` `- 719_468` → `+` | E | Each adds a constant to every date. Only differences (`now - last`) are used, so no result changes. |
| `core/src/extract.rs:394` guard `o == f` → `true` | G | A fence of the other kind inside a block must not close it. `r22_other_fence_inside_a_block_does_not_close_it`. |
| `core/src/turnlog.rs:293` `live_turns` → `Ok(vec![])` | G | Only the daemon tests read it; the core suite did not. `live_turns_skip_forgotten_and_turns_still_fails`. |
| `core/src/turnlog.rs:325` guard → `true` | G | `turns()` must still fail on a forgotten text. Same test. |
| `daemon/src/writer.rs:566` `\|\|` → `&&` | G | An open store whose index cannot be read is skipped. `unreadable_index_of_an_open_store_skips_the_session` (another connection holds `global.db` exclusively). |
| `daemon/src/writer.rs:666` `==` → `!=` | G | Pending recorded before the candidate append. `candidate_write_pending_before_append_head_after`, through the `stop_after_next_append` seam, which now covers `write_ledger` too. |
| `daemon/src/writer.rs:688` `==` → `!=` | G | A failed candidate write clears pending. `failed_candidate_write_clears_pending` (another connection holds the write lock). |
| Timeouts: `find_marker` → `Some((0, 0))`, `Some((1, 0))`; `statement` `at + len` → `at * len` | E (hang) | Each makes `statement`'s `while let Some(..) = find_marker(..)` loop never end: the replaced range is empty, so the marker is never removed. Every input with a marker hangs, so the tests catch it by timeout. |

**Found while closing `writer.rs:666` (Y28, owner):** the registry honours `pending` only on `turns.db` (D1 design, re-review N1). So if the daemon is killed between a candidate append and the head save, the next start reports `global.db` as `Ahead { unrecorded: 1 }`, and the warning stays. The test `candidate_write_killed_before_head_is_own_at_next_start` holds the expectation as `pending(Y28)`.

## Run 3: `--iterate -j 2 --timeout 300` after the run 2 gap tests

274 mutants (the new reject words and the seam moved most lines, so nearly all of `extract.rs` and the end of `writer.rs` ran again): 251 caught, 15 unviable, **5 missed, 3 timeouts**, about 2 h. Every G of run 2 is caught. What is left is run 2's explained set, at new line numbers:
- O: `cli/src/extract.rs:68`;
- E: `core/src/extract.rs:197` (`rules`), `:380` (two), `:382` (`millis` constant offsets);
- timeouts, the `statement` hangs: `find_marker` → `Some((0, 0))`, `Some((1, 0))`, `statement` `at + len` → `at * len`. Re-run alone below.

## Run 4: decision 063, and the timeouts alone

- `--in-diff` of 268f26f (decision 063): 13 mutants, 7 caught, 4 unviable, **2 missed**, both **E**, at `daemon/src/writer.rs:244`, the start-up test `pending > 0 || last_seq != count`:
  - `>` → `>=`: always true;
  - `!=` → `==`.

  At that point the start check is `Ok`. A store past its recorded count is `Ok` only with `pending = 1`, so the original test is true exactly when `pending > 0`. Each mutant also calls `record_head` when the store sits at its recorded count with no pending write. That records the same head again: nothing observable changes.
- The 3 timeouts re-run alone (`-j 1`, `--timeout 300`): each timed out again. They are the `statement` hangs explained in run 2: caught by timeout.

## Run 5: review round 2 fixes

`--in-diff` of b4bb7bb: 39 mutants, 29 caught, 9 unviable, **1 missed**, **E**: `daemon/src/writer.rs:568` delete `!` in `if !live.unreadable.is_empty()`. It only decides whether a line goes to the daemon's stderr log; the health count is set either way.

**Result: no unexplained surviving mutant.** O: 1 (owner-run CLI tests). E: 8 (constant date offsets, the proposal turn, the start-up test, the log line). Timeouts: 3 hangs, confirmed alone.

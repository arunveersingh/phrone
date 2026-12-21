# V1 mutation testing

Fast suite (`.cargo/mutants.toml`), each mutant tested against its own package. Logs: `.worktrees/logs/V1-mut-*.log`.

## Run 1 — full, on c3fce3c (19 Dec)

`cargo mutants` over the V1 diff, `-j 2`, timeout 409 s (3 × the 136 s baseline). Cut off after 2,995 s (the session ended): **218 of 244 tested: 179 caught, 8 unviable, 29 missed, 2 timeouts.**

The 26 not reached (25 in `Writer::decisions`, 1 in `decode`) ran on their own (`V1-mut-2.log`): **26 in 5 min: 25 caught, 1 unviable.**

## The 29 missed, settled

- **`cli/src/decisions.rs` `utc_string`, 14 mutants (lines 70–75): a real gap.** `r8_since_days_and_hours` read the CLI's string back with the test's own inverse of the civil-date algorithm, and that inverse also accepted a wrong encoding (a month of `-1` parses as `-1` and maps back to the same day). New test `v1_mut_since_gives_the_exact_utc_string` (`cli/tests/mutation_gaps_v1.rs`) compares the exact strings at the algorithm's edges: January and February, 2000-02-29 (the last day of a 400-year cycle, the only day where `doe / 146_096` is not 0), 2000-03-01, 1999-12-31 (more than a century into a cycle), 2100-03-01, the epoch and one hour before it. Also `v1_mut_since_days_cross_month_and_year`.
- **`render` lines 127 and 194, 4 mutants: a real gap.** The tests checked the lines they looked for but not the absence of a blank first line, or the blank line before the footer. Kept as the code had it (R8: a blank line between decisions; C7: the footer is one line), now pinned exactly: `v1_mut_render_one_decision_exact_lines`, `..._two_decisions_...`, `..._empty_is_the_footer_alone` (an empty list prints only `0 decisions`).
- **`pct`, 3 mutants, and the query it builds: only the owner-run end-to-end tests saw it.** The query building moved from `run` into a pure `pub fn target(&Args, now)` (behaviour unchanged, e57866c); `v1_mut_target_*` tests check the bare route, every filter in order, percent-encoding of `&`, `=`, `%`, a space and non-ASCII, and `--since` sent as its instant.
- **`core/src/extract.rs` `utc_millis`, 4 mutants:** only the CLI and the daemon call it, and a core mutant runs core's tests. New `core/tests/mutation_gaps_v1.rs` (exact values and refused forms).
- **`since_to_from` line 47 (`||` → `&&`): equivalent.** For `digits` empty, `"".bytes().all(..)` is true, so `&&` still refuses; for a non-digit, the `parse` just below refuses. Same result for every input.
- **`daemon/src/lib.rs` line 624 (`req.method == "GET" && path == "/v0/decisions"` → `||`): equivalent with today's `SHIPS`.** The arms before it take `GET /v0/health` and `POST /v0/extract`; the only other route in `Ships` is `POST /v0/turns`, where both sides are false. A new `GET` route in `SHIPS` would make it live: its own arm and tests come with it.
- **`cli/src/main.rs` lines 269, 274 (`--all`, `--json` switches) and `call` line 298/304 (`status != 200`): owner-run only.** Reaching them needs a bound socket (the sandbox refuses the bind, decision Q11). `r8_end_to_end_json_and_text` (`--json` parsed as JSON; `--all` gives 2 decisions, not 1) and `r8_refused_call_exits_1` kill them; they are `pending(owner-run)`:
  `cargo test -p phrone --test decisions -- --ignored --test-threads=1`

## Timeouts

`daemon/src/decisions.rs:109:15` `i += 3` → `-=` / `*=` in `decode`: at a `%` at index 0, `*=` leaves `i` at 0 (an endless loop); `-=` underflows. Re-run alone: see below.

## Run 2 — on e57866c (after the gap tests)

- `cli/src/decisions.rs` whole file, `-j 2` (`V1-mut-3-cli.log`): **129 in 18 min: 123 caught, 1 unviable, 2 missed, 3 timeouts.** Missed: line 47 (equivalent, above) and `call` 304 (owner-run, above). The 3 timeouts are the `pct` mutants: the run hung in `cli/tests/hooks.rs` `r14_check_changed` (over 60 s under two parallel jobs), before `mutation_gaps_v1` ran; re-run alone, see below.
- `utc_millis` (`V1-mut-3-core.log`): **4 caught.**
- The 3 `pct` mutants alone (`-j 1`, timeout 240 s, `V1-mut-4-pct.log`): **3 caught in 55 s.**
- The 2 `decode` timeouts alone (`-j 1`, baseline skipped: the unmutated baseline failed on the known `spool_limits` FIFO pair, T9d / Y34; `V1-mut-4-timeouts.log`): **2 timeouts again.** The tests that hang are the daemon's `decisions` tests that send a percent-encoded query (`r3_from`; `r1_no_write`, `r3_bad_query_is_400_naming_the_parameter`, …): the endless loop is seen, not a slow suite. Counted as caught.

**No unexplained survivor.** Left standing: 2 equivalent (`since_to_from` 47, `lib.rs` 624) and 3 owner-run only (`main.rs` 269, 274; `call` 304), each explained above.

**Owner run (2026-12-21):** `cargo test -p phrone --test decisions -- --ignored --test-threads=1`: 3 passed (`r8_end_to_end_json_and_text`, `r8_project_made_absolute`, `r8_refused_call_exits_1`), 0 failed. These are the tests that kill the 3 owner-run-only mutants above, but the mutants themselves were not run against them.

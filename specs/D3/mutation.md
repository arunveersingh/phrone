# D3 — Mutation results

**Verdict:** no unexplained surviving mutant. Of the 38 missed:
- 11 are caught by other packages' tests (checked against the whole workspace);
- 23 were real gaps, now caught by 23 tests from the separate test author;
- 4 are equivalent (explained below).

The 2 timeouts are endless loops, confirmed alone.

## Run of D3's changed lines (2026-12-05)
`cargo mutants --in-diff .worktrees/D3-src.diff -j 2` (the diff of `core/`, `cli/`, `daemon/` sources against main), fast suite (`.cargo/mutants.toml`), each mutant tested against its own package.
Baseline checked first: it ran (14 s build, 97 s test); auto timeout 293 s.

**259 mutants in 56 min: 167 caught, 52 unviable, 2 timeouts, 38 missed.**

## Triage of the 38 missed

### Caught by another package's tests (11)
The run tests a core mutant only with core's tests. These core functions are held by tests in `cli` and the harness (S15's test reads health's `capture`), so they were re-run against the whole workspace (`--test-workspace=true`), and each failure was read to make sure it failed for the mutant, not for load:

| Mutant | Caught by |
|---|---|
| adapter 53 ×2 (`CaptureMode::as_str` → `""`, `"xyzzy"`) | S15 test: health `capture` shows the wrong label |
| adapter 371, 373 ×2 (`shipped`) | cli `r11_absent_env_is_left_out`, `r6_host_without_mapping_is_one_line_no_mark`, `r11_non_utf8_payload_is_recorded_with_replacement` |
| hookcfg 227 ×2 (`EntryState::as_str`) | cli `r14_check_unreadable` |
| turnlog 265 ×3 (`TurnLog::hosts`), turnlog 316 (delete `!` in `count`) | S15 test: health `capture` empty or wrong host |

How they were run is told below, because the first attempt misled:
- The first workspace re-run (`-j 2`) computed its baseline with core's tests only: 28 s of tests, 543 tests passed, against 1,795 in CI. So its timeout (86 s) was too short for the workspace, and its 5 timeouts said nothing.
- Two of its "caught" were not real. S15's test failed with `Spooled` instead of `Stored` under the load of two parallel workspace runs, for `as_str → "xyzzy"` and `split + → *`.
- A second re-run, alone (`-j 1`, `--timeout 600`, no baseline), settled them: `as_str → "xyzzy"` and `hosts` ×3 caught for the right reason.
- `Refusal::fmt → Ok` "failed" only through S13: "no turn was stored live", the same load flake, on a D2 scenario. So it is counted as a gap, not as caught. Both flakes are listed at the end.

### Real test gaps (23): behaviour no test held
These were implementer limits, not written in the spec. They are now stated in design §6 ("Limits set by the implementer"). A separate test author held them with 23 new tests: `core/tests/mutation_gaps_d3.rs` (6) and `cli/tests/mutation_gaps_d3.rs` (17).

| Mutants | Behaviour now held |
|---|---|
| cli main 125 ×3 (`clean`) | usage lines name the reason (hook and admin) |
| cli main 249 | no `--settings` and an empty `HOME` → usage error, nothing written |
| cli fixtures 32 | `redact` reads only `*.json` files not starting with `.` |
| cli fixtures 170 | a fixture folder that cannot be listed is exit 1, not "no fixtures" |
| cli fixtures 211 ×3 | "exists, left as it is" only for an existing copy; other write errors name the error |
| cli hook 84 | R9b's bound is inclusive (exactly 2 × `MAX_BODY` is a normal turn) |
| cli hooks 86 | install refuses a settings file it cannot read (mode 0000, FIFO, over 4 MiB) and never overwrites it. With this mutant, such a file was treated as missing and replaced: the most serious gap |
| core hookcfg 239 ×2, 257 ×2, 258 ×2 | the 4 MiB bound is inclusive, in `read_config` and through `phrone hooks check` |
| core adapter 73 ×2, 76 (`*=`) | every `~` in a pointer must be `~0` or `~1` (`/abc~0~x` refused) |
| core hookcfg 70 ×2 (`split`) | an older hook with a quoted program path is reported as `changed` (R13 last point) |
| core hookcfg 95 (`Refusal` display) | install's refusal names its reason on stderr |

### Equivalent or not observable (4)

| Mutant | Why no test can tell |
|---|---|
| cli hook 47 ×2 (`starts_with("--")` guard) | changes only the wording of a usage error ("unknown flag" / "unexpected word"); same as D2's `cli lib 68` |
| cli hooks 72 (`is_symlink` guard → true) | `canonicalize` of an existing file that is not a link names the same file: the same file is read, backed up next to itself and written; the record keeps the path as given either way |
| core hookcfg 366 (`64 * 1024` → `64 + 1024`) | only the read buffer's size; the hash is the same |

### Timeouts (2)
`adapter 76` (`+=` → `-=`) and `adapter 80` (`+=` → `*=`, `i` stays 0) in `is_pointer`: the index never reaches the end, an endless loop, which the tests catch by not finishing. Re-run alone below.

## Re-run against the new tests (2026-12-06)
Three runs, one after another, nothing else running:
1. **cli mutants, cli tests** (`-j 2`). Baseline ok (18 s test). 25 mutants in 3 min: 21 caught, 1 unviable, 3 missed: `hook 47` ×2 and `hooks 72`, the equivalents above.
2. **core mutants, core tests** (`-j 1`, so the timeouts run alone). Baseline ok (26 s test), timeout 79 s. 22 mutants in 9 min: 18 caught, 1 unviable, 1 missed (`hookcfg 366`, equivalent), and 2 timeouts (`adapter 76 -=`, `adapter 80 *=`, the endless loops: caught by not finishing).
3. **`hookcfg 70` ×2 and `95`, whole workspace** (`-j 1`, `--timeout 600`). All 3 caught, each by the right new test: `install_reports_quoted_older_command_as_changed` and `install_refusal_names_its_reason`.

## Load flakes seen (not caused by D3's code)
Under a mutation run's load, two harness tests that assert a turn is stored live failed because delivery missed its deadline and the turn was spooled:
- the S15 test (`tests/adapters/owner_only.rs:182`), with `-j 2`;
- S13 (`d2_r14_s13_passes_on_the_shim_and_daemon`), even with `-j 1`.

D3's fifth CI run (2026-12-06) then failed the test and harness gates on S13 alone ("no turn was stored live"), with nothing else running; alone it passed 10 of 10. The owner chose to isolate first: the 7 tests of `harness/tests/steps.rs` (S6, S7, S12, S13 and others starting daemons) now hold one lock and run one at a time (2.4 s in all). No assertion and no deadline changed. The S15 test is alone in its binary already, so only another process's load (a mutation run) can slow it. The proper fix for runs under load (a test deadline, or accepting a spooled-then-replayed turn) stays backlog item T9d, a decision for the owner.

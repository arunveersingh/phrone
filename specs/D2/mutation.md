# D2 — Mutation results

**Verdict:** no unexplained surviving mutant. Of 239 + 9 mutants:
- 32 real gaps were found; all 32 are now caught by tests from the separate test author (26 new tests: core 9, cli 12, daemon 5);
- 4 timeouts are endless loops, confirmed alone;
- 29 survivors are explained below: 28 from table B, plus `shutdown` (equivalent except for a race).

## Full run of the new files (2026-11-24)
`cargo mutants -f core/src/spool.rs -f cli/src/lib.rs -f cli/src/main.rs -f daemon/src/spool.rs -j 2`, fast suite (`.cargo/mutants.toml`).
Baseline checked first: 60 test binaries, 643 passed, 0 failed, 5 ignored (owner-run), 2 filtered (the two scale tests the config skips); auto timeout 226 s.

**239 mutants in 84 min: 155 caught, 15 unviable, 4 timeouts, 65 missed.**

## Triage of the 65 missed

### A. Real test gaps (32): behaviour the tests did not hold
The limits behind them were implementer choices not written in the design; they are now stated in design §6 ("Limits set by the implementer") and held by new tests from the test author (`core/tests/spool_limits.rs`, `cli/tests/turn_limits.rs`, `daemon/tests/spool_limits.rs`).

| Mutants | Behaviour now held |
|---|---|
| cli lib 83, 84 | empty `PHRONE_HOME` / `HOME` count as unset |
| cli lib 104 ×2, 146 | the shim reads a long head in many reads, and stops early on an endless head |
| cli lib 106, 180 ×2 | answer body limit 64 KiB, boundary both sides |
| cli lib 152 (false), 188 ×2 | an `Interrupted` read is retried, in the head and in the body |
| cli lib 162 | a status line not starting `HTTP/1.` is unreachable |
| cli lib 173 | two different `Content-Length` values are unreachable |
| cli lib 184 | the body may arrive after the head (409 `duplicate-turn` → stored) |
| cli main 34 | the usage line names the reason (R2) |
| core spool 151, 152, 154 ×3 | a turn id with path characters (or empty) never names an entry; a mark is then `-no-id` |
| core spool 170 (false), 170 `!=` | several callers creating the same folder at once all succeed |
| core spool 31, 439 ×3, 450 ×2 | which loss marks are read for their reason (size, symlink, reason length, control characters) |
| daemon spool 89 | `waiting` counts an entry whose set-aside failed |
| daemon spool 125 | `waiting` when the store is closed after an earlier entry was set aside |
| daemon spool 162 (true) | an entry the daemon cannot open (mode 0000) is damaged, not skipped |
| daemon spool 157 `\|\|`→`&&` | a FIFO entry is set aside and the scan never blocks on it |

The test author found one mismatch: §6 first said a mark's reason is "1 to 200 characters", the code counts 200 bytes. The slip was in the implementer's wording; §6 now says bytes (a byte bound caps what health reads and shows), and the test author's pending test was restated to hold both sides of the byte limit (`losses_count_reason_length_in_bytes`). The new tests: core 9, cli 10, daemon 4, all passing.

### B. Equivalent or not observable (33), with the reason

| Mutant | Why no test can tell |
|---|---|
| cli lib 68 ×2 (`starts_with("--")` guard) | changes only the wording of a usage error ("unknown flag" / "unexpected word"); both are the same usage outcome, and the binary test holds that the word is named |
| cli lib 134 ×2 (`kind` → fixed text) | the text goes only into `Delivery::Unreachable(_)`, which `capture` discards (the turn is spooled whatever the reason) |
| cli lib 251 (`Deadlined::flush` → `Ok`) | `UnixStream::flush` does nothing; there is no buffer |
| cli lib 285 ×2 (`>` → `==`, `>=` in the early size check) | the early raw-bytes check is a shortcut: `turn.check()` refuses the same texts as `too-large` because the JSON body adds ~150 bytes. The only visible change is which of two broken rules names a text that is both over 1 MiB and not UTF-8; the spec does not order the R4 checks |
| cli lib 334 (`NotFound` guard → true in `ensure_home`) | for any other error (permission, not a directory) `create` fails the same way, so the result is the same `Err` |
| cli main 43 ×2 (`MAX_BODY + 1` → `- 1`, `* 1`) | stdin is cut only above ~1 MiB, and every text that long is already `too-large` after the JSON overhead, so the outcome is the same |
| core spool 162 (`NotFound` guard → true in `ensure_dir`) | as cli 334: `create` fails with the same error, the result is `Err` |
| core spool 170 (`AlreadyExists` guard → true) | any create error is then ignored, but the next `symlink_metadata` fails (the folder does not exist), so the result is still `Err` |
| core spool 335 (`flush` → `Ok`) | durability against an OS crash cannot be seen in a test; the same class as D1's sync mutants (design §6 Flush) |
| core spool 342 (`NotFound` guard → true in `taken`) | another error on `symlink_metadata` inside our own 0700 `damaged/` folder cannot happen in a test without root |
| core spool 403 (`>` → `>=` in `losses` newest) | two equal times give the same newest time |
| daemon spool 44 (`NotFound` guard → true) | another error on `home/spool` needs a home the daemon cannot read, and then the daemon cannot open its stores either; unreachable from a test |
| daemon spool 143 ×3 (`remove`) | change only whether a stderr log line is printed for a missing file; the entry is gone either way |
| daemon spool 154 ×3 (`NotFound` → `Gone` on `symlink_metadata`) | the file vanishing between scan and read needs two scans at once; scans are serialised (start, then the timer and `replay_now` on one lock), and another error on our own folder needs root |
| daemon spool 157 (`>` → `==`, `>=`), 171 ×5 | the size limit is checked twice on purpose (on the metadata, and again on the bytes read, in case the file grows in between); each check alone refuses every oversize file, so mutating one is caught by the other. The 2 MiB boundary itself cannot be seen: any entry over ~1 MiB is refused by `check()` as `too-large` and set aside the same way |
| daemon spool 162 (false) | as 154: NotFound between scan and open needs a concurrent scan |
| daemon spool 167 ×3 (same file opened as checked) | guards a swap between `symlink_metadata` and `open` (a race); a static symlink is already refused by the `is_file` check before it |

### Timeouts (4)
`cli lib 152` ×2 (the `Interrupted` guard → true, `==` → `!=`: every read error is retried forever), `core spool 324` (`+=` → `*=`: the suffix never grows), `core spool 340` (`taken` → always true): each makes an endless loop, which the tests catch by not finishing. Re-run alone below to confirm.

## Re-run after the new tests (2026-11-25, `--iterate`, -j 2)
Baseline ok (72 s test); timeout 217 s. **69 mutants in 26 min: 36 caught, 29 missed, 4 timeouts.**
- 36 caught = 31 of table A's 32, plus 5 of table B. The one A mutant not caught is `cli lib 188` (guard → true): it retries any body read error, not only `Interrupted`, and no test gives another error part-way through the answer. Sent back to the test author.
- Correction to table B (whose first counts, 36/29, were also wrong; now 32/33): five mutants I had explained as unobservable were caught by the new FIFO and mode-0000 tests: `daemon spool 157 >=`, `162 false`, `167:18`, `167:38`, `171:59`. My reasons for them were wrong: a FIFO or an unreadable file is a static case, not only a race. The remaining 28 missed are the rest of table B, unchanged.
- The 4 timeouts timed out again: re-run alone below.

## Timeouts alone, and `cli lib 188` (2026-11-25, -j 1)
Baseline 28 s, timeout 85 s. 8 mutants matched: 4 caught (among them `cli lib 188` guard → true, caught by the test author's two read-error tests), 4 timeouts. The four timeouts are the endless loops named above (`cli lib 152` ×2: every read error retried forever; `core spool 324` `*=`: the suffix stays 0; `core spool 340` → `Ok(true)`: every name taken). Alone, with 3× the baseline, they still never finish: caught by not finishing.

## Changed lines of `daemon/src/lib.rs` and `health.rs` (`--in-diff` against main, -j 2)
9 mutants in 4 min: 6 caught, 2 unviable, 1 missed: `lib.rs:337 Running::shutdown → ()`. D1 explained this mutant as mostly invisible (D1 mutation.md: dropping `Running` still drops the lock and the writer's channel). D2 changes that: the replay timer thread holds the shared state, so a no-op shutdown leaves a stopped daemon scanning the spool every 5 s, against R9 ("while it runs"). Sent to the test author: after `stop`, an entry written to the spool stays past one timer period.

The test (`a_stopped_or_dropped_daemon_replays_nothing`, waits 7 s) passes, but the mutant is still missed (re-run alone: MISSED). My reason above was wrong: the timer loop (`lib.rs:271`) ends on `Disconnected`, and dropping `Running`'s fields drops the stop `Sender`, so even a no-op `shutdown` stops the timer at once. What `shutdown` adds is the `join`, so that a scan in progress has finished when `stop` returns. A test sees that only if a scan is running at the moment of `stop`, a race. **Equivalent except for that race**, like D1's verdict. The test stays: it holds R9 ("while it runs") whatever the mechanism.

## Changed lines of the review fixes (2026-11-25, `--in-diff` 526b187..8b8a26b, -j 2)
Baseline 88 s; timeout 265 s. **29 mutants in 8 min: 18 caught, 6 unviable, 5 missed, all equivalent:**
- `cli main 31` `+` → `-`, `*` (the stdin cap, moved into the reader thread): same as `cli main 43` in table B; every text the cap could cut is `too-large` anyway.
- `core spool 446` `|` → `^` (`O_NOFOLLOW | O_NONBLOCK`): two distinct bits, so XOR equals OR. Strictly equivalent.
- `daemon spool 164` guard → true, `&&` → `||` (the opened file is regular and at most `MAX_ENTRY`): defence in depth. A FIFO that gets past it reads as empty (non-blocking, no writer) or fails with `WouldBlock`; both are damaged. An oversize file fails the byte check on the bounded read. Symlinks never open (`O_NOFOLLOW`), and a device node in the spool needs root. Same family as table B's double size check.

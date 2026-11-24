# D1 — mutation run 1 triage (2026-11-24)

Run: `cargo mutants --in-diff <main...wp/D1 over core/src sys/src daemon/src> --all-features -j 3`, settings from `.cargo/mutants.toml` (decision 050). Baseline: 516 tests passed, one skip, auto timeout 248 s.

Result: 594 mutants, 383 caught, 61 unviable, **117 missed, 33 timeouts**, 224 min. Full lists: `.worktrees/mut-D1/mutants.out/{missed,timeout}.txt`.

Each missed mutant below is sorted into one of four kinds:
- **G**: a real test gap; a test must catch it.
- **E**: explained (cannot be reached or observed in a test); the reason is given.
- **O**: reached only through a bound socket or the `phroned` binary. An in-sandbox test is added where one is possible.
- **C**: check whether it is equivalent; if not, it becomes a G.

## G — real gaps (tests to write)

| Where | Mutants | What no test checks |
|---|---|---|
| `core/src/store.rs:194-197, 205` | 8 | `open_existing_with_keys`: a valid existing store opens (deleting `!` refuses every valid store and survives); header bytes 18/19; the open flags. Confirms review low L-A: the header test is vacuous. |
| `core/src/turnlog.rs:74, 255, 262, 307` | 15 | `count_of` per standing, `owner_sessions` contents and counts, `by_standing` increments. |
| `core/src/turnlog.rs:351` | 1 | `check_new`: empty `turn_id`, `host`, `session_id`; a host containing `:`. |
| `core/src/registry.rs:83, 85, 459` | 4 | The line number in a parse error (non-UTF-8 at line N; an error on line N of a multi-entry file). |
| `core/src/registry.rs:242` | 2 | `check`: `Ahead` only when `last > count`; `last == count` with no pending is `Ok`, not `Ahead`. |
| `core/src/registry.rs:281, 296` | 3 | `record_pending(path, 2)` refused; `pending()` returns the recorded 0 or 1. |
| `core/src/registry.rs:344` | 3 | `record_own_append`: refused when `last != before + 1` (two events appended, or none). |
| `core/src/registry.rs:420, 577` | 2 | A control character in a quoted path or string is refused when writing and when parsing. |
| `core/src/registry.rs:513, 541, 542, 591` | 5 | `parse`/`finish`: the field combinations refused (`count = 0` with a head, `count >= 1` without one), the integer rules (leading zero, sign). |
| `sys/src/lib.rs:43` | 1 | `exe_path` of a pid that no longer exists is `NotFound`. |
| `daemon/src/lib.rs:193` | 1 | The socket path exactly at `SUN_PATH_MAX` is accepted; one byte over is refused. |
| `daemon/src/lib.rs:443, 448, 451` | 4 | `MAX_CONNECTIONS`: exactly the limit is served and one more is refused with 503 `busy`. |
| `daemon/src/lib.rs:509`, `http.rs:39` | 2 | `Connection: close` from the client: the daemon closes after the response. |
| `daemon/src/lib.rs:552` | 1 | `POST /v0/health` and `GET /v0/turns` are not health (method and path both checked). |
| `daemon/src/lib.rs:670, 797, 805` | 6 | `occurred_at` accepted and refused cases (RFC 3339 fields, offset form, fraction); the health JSON body over the socket. |
| `daemon/src/lib.rs:77` | 1 | `StartError` Display is not empty. |
| `daemon/src/http.rs:181, 184, 199, 203` | 4 | `parse_head`: an empty method or a lower-case method alone; a target that is not origin-form alone; an empty header name; a control character in a header value. |
| `daemon/src/http.rs:252-263` | 5 missed + 9 timeouts | The status line's reason phrase for each status sent. |
| `daemon/src/main.rs` | 9 | The binary: `--help`, an unknown argument, `--home` without a value, `--keystore-account` with an empty value (no socket needed). |
| `daemon/src/lib.rs:418, 425, 428` | 6 | `linger`: a client still writing a refused body of 1.5 × `MAX_BODY` gets no reset before the end of stream. |

## E — explained

| Where | Mutants | Why no test catches it |
|---|---|---|
| `sys/src/lib.rs:64, 74` | 2 | Linux and other-OS `imp` modules; not compiled on macOS, where the run was done. |
| `core/src/registry.rs:146-147` | 11 | Retry after a temp-name collision: the name has 64 random bits plus the pid, so a collision cannot be produced without a fault-injection seam. Not worth a seam. |
| `core/src/registry.rs:121, 307` | 4 | A registry path with an empty parent (a bare relative file name). The daemon always passes an absolute path; a test would have to change the process's working directory, which is shared by parallel tests. |
| `core/src/registry.rs:101` | 3 | The blank line between entries. The output parses the same either way; the file's exact text is not specified. |
| `daemon/src/peer.rs:192`, `http.rs:98` | 4 | `EINTR` on a read: cannot be produced on demand in a test. |

## O — owner-run or binary only

| Where | Mutants | Note |
|---|---|---|
| `daemon/src/lib.rs:152` | 3 | Stale socket file removed by `Daemon::start` (owner-run R1). |
| `daemon/src/lib.rs:288, 294, 301, 333` | 4 | `stop`, `wait`, `shutdown`, `Drop`: with `start_unbound`, dropping `Running` still drops the lock and the writer's channel, so a no-op shutdown is mostly invisible. The listening half is owner-run (L6). |

## C — to check

| Where | Mutants | Question |
|---|---|---|
| `daemon/src/lib.rs:263` | 1 | A `stat` error other than `NotFound` on the run directory: does the mutant (create anyway) differ observably? |
| `daemon/src/http.rs:100` | 2 | Idle (`WouldBlock`/`TimedOut`) versus any other read error: both end the connection; is the difference visible (health counters)? |
| `daemon/src/lib.rs:754` | 2 | `short()`: is a long error message observable in a response or in health? |
| `daemon/src/writer.rs:574` | 1 | `report` only logs to stderr (R17 says the mismatch goes to the daemon log); the health report also carries it. Is the log line itself tested anywhere? |

## Timeouts (33)

Per decision 050 a timeout is re-run alone. Most are expected to be "caught slowly": the client waits out its 20 s read timeout (or the 5 s idle timeout) several times, and under `-j 3` the suite takes about 190 s against a 248 s limit. They are re-run after the gap tests, with `--iterate`.

## Run 2 (`--iterate`, after commit 0ae2e36)

The 150 mutants run 1 did not catch were run again, with 31 new tests. Baseline: 547 tests passed, timeout 217 s. Run 2 took 44 min: 92 caught, **54 missed**, **4 timeouts**.

**21 of the 54 were timeouts in run 1 and now show as missed.** They were never caught; they only looked slow. They are in `peer.rs`, `writer.rs` and `http.rs`.

Triage of the 54:

| Where | Kind | Note |
|---|---|---|
| registry.rs 101, 121, 146-147, 307 (19) | E | As in run 1. |
| registry.rs 242 (2), 344 `>=` (1), store.rs 205 `^` (1), lib.rs 552 (1), 443 (1), 425 (2) | E (equivalent) | Test author's reasoning confirmed by the run; see the commit 0ae2e36 report. 443: connection ids start at 0 instead of 1 and stay unique; the start value is not specified. |
| lib.rs 263 (1) | E | A `stat` error other than `NotFound` makes `mkdir` fail too; only the message differs. |
| sys lib.rs 64, 74; peer.rs 74, 85 (4) | E | Linux and other-OS code, not compiled on macOS. |
| peer.rs 100, 124 ×2 (3) | O | `open_exe_of_pid` and `exe_identity` run only with real peer credentials, which in-sandbox tests replace with `FakePeers`. Owner-run S13 and R10 use them. |
| peer.rs 168 `^` (1) | E (equivalent) | `O_NONBLOCK` and `O_NOCTTY` share no bits. |
| peer.rs 192 (3), 201 (1) | E | `EINTR` during a hash; a file changing while it is hashed (a race). |
| lib.rs 152 (3), 288, 333 (2), main.rs 85 (1) | O | Bound socket, listening shutdown, keystore. |
| writer.rs 118, 574 (2) | E | Log lines to stderr only; libtest does not capture the writer thread's stderr. What they report is also in health, and that is tested. |
| writer.rs 219 `!=`→`==` and `>`→`>=` (2) | E (equivalent) | The condition runs only when the start check is `Ok`. With nothing pending, `Ok` means `last == count`, so `n != e.count` can be true only when `pending > 0`, which the first half already covers. `>= 0` only adds a `record_head` that changes nothing (one extra save). |
| peer.rs 248 (1) | G | Cache full: hash A, hash B, hash A again → 2 reads, not 3. |
| writer.rs 127 (1) | G | `registry-missing` when only one of `global.db` and `turns.db` exists. |
| writer.rs 196 (1) | G | A new `turns.db` is registered and saved when `global.db` was already registered. |
| writer.rs 291 (1) | G | `projects.toml` cannot be saved → the save error appears in health. |
| writer.rs 309 (1) | G | A registered project path replaced by a FIFO or directory: start does not hang or read it; reported "not a regular file" (review M2). |
| writer.rs 482 (1) | G | `unregistered_project_turns`: a turn for a registered project does not count, an unregistered one does. |
| http.rs 233 (1) | G | `Content-Length: 12a` and an empty `Content-Length` are 400, not 413. |

**The four timeouts are real infinite loops, not load.** Checked by reading the code; they are not re-run alone, because each would take 217 s to show the same thing.

| Mutant | Why it never ends |
|---|---|
| lib.rs:788 `+=`→`*=` | The fraction index stays at 20. |
| api.rs:148 `+=`→`*=` | `j` stays at 0. |
| http.rs:91 `fill` → `Ok(1)` | Reads forever without adding a byte. |
| http.rs:141 `==`→`!=` | At end of stream it reads 0 bytes forever. |

## Runs 3 and 4 (targeted)

- **Run 3**, after the round-2 tests (6a2ff37), on the seven gap functions (`-F`; the sys package not needed, so its 4 tests were not in the baseline: 551 passed): 33 mutants in 4 min, 27 caught, 5 unviable, **1 missed**: `writer.rs:184` `|=`→`&=` (a new `global.db` registered while `turns.db` already was). Run 2 had caught it, apparently through another save; no test was aimed at it.
- **Run 4**, after the test `new_global_db_is_registered_when_turns_already_is` (2e38d71): the three `|=` mutants in `Writer::open`, all caught.

## Result

Every mutant is caught or explained above (E, O, or a real infinite loop). No surviving mutant is unexplained. 39 tests were added in all (core 16, daemon 22, sys 1); none found a bug in the implementation.

## Cost note

Missed mutants were the largest cost: each runs the whole three-package suite (about 190 s under `-j 3`), so 117 of them took about two of the four hours, and the 33 timeouts about 45 minutes. Closing the gaps also shortens the next run.

## Writer test out of the mutation suite (2026-11-24, after merge, owner's go-ahead)

`concurrent_writes_one_order_chain_verifies` (`daemon/tests/writer.rs`, 16 connections × 50 turns, about 15 s) was the largest fixed cost in every daemon mutation run. Check before skipping it: all 60 `writer.rs` mutants, with the test skipped (temporary copy of `.cargo/mutants.toml` plus `--skip concurrent_writes_one_order_chain_verifies`, `-j 3`, nothing else running). Baseline checked: phroned only, 107 passed, 4 ignored (owner-run), the writer binary 1 filtered out; 12 s build + 38 s test, auto timeout 116 s.

Result in 9 min: 41 caught, 15 unviable, 4 missed. The 4 missed are `writer.rs` 118 and 574 (log lines to stderr) and 219 `>`→`>=` and `!=`→`==`, all explained as E above. So the test catches no mutant the other tests miss. It is now skipped in `.cargo/mutants.toml`; CI still runs it.

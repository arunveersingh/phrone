# D1s — Design

## 1. Modules and interfaces

| Where | What |
|---|---|
| `daemon/Cargo.toml` | `nix` features `["socket", "user", "signal"]` (`signal` enables `process`; neither adds a crate: `Cargo.lock` is unchanged, checked with `cargo tree`). A `[[test]] name = "d1s_signals", harness = false` entry (§4). |
| `daemon/src/signals.rs` (new) | `StopSignal`, `install` |
| `daemon/src/lib.rs` | `pub mod signals;` `Ended`; `Running::run_until` |
| `daemon/src/main.rs` | install first; `run_until` in place of `wait`; messages and exit codes (R8–R12) |

```rust
// signals.rs
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StopSignal { Term, Int }
impl StopSignal { pub fn name(self) -> &'static str } // "SIGTERM" | "SIGINT"

/// R1-R3. Call before any other thread starts.
pub fn install(on_later: Box<dyn Fn(StopSignal) + Send>) -> Result<Receiver<StopSignal>, String>;

// lib.rs
#[derive(Debug, PartialEq, Eq)]
pub enum Ended { Signal(StopSignal), WriterStopped }
impl Running { pub fn run_until(self, stop: &Receiver<StopSignal>) -> Ended }
```

**`install`.** `let set = {SIGTERM, SIGINT}`; `let old = set.thread_swap_mask(SIG_BLOCK)?` (error → `Err("block SIGTERM and SIGINT: <errno>")`). Spawn `phroned-signals` (a spawn error → `old.thread_set_mask()`, then `Err("start the signal thread: <e>")`). The thread loops: `set.wait()`; map to `StopSignal` (any other value cannot be returned, since only the two are in the set; it is ignored); the first is sent on the channel (a closed receiver is ignored), every later one calls `on_later`. A `wait` error (not expected; POSIX lists only `EINVAL` for a bad set) ends the thread with a message on stderr; `run_until` then sees a closed channel (R6).

**`run_until`.** Loop: `stop.recv_timeout(POLL)` with `POLL = 100 ms`.
- `Ok(s)` → `self.shutdown()`, return `Ended::Signal(s)`.
- `Timeout` → if the writer handle `is_finished()`, `self.shutdown()` (it joins the finished writer), return `Ended::WriterStopped`; else loop.
- `Disconnected` → from now on only the writer is watched: sleep `POLL`, check `is_finished()` (R6).

The check order (signal first, then the writer) means a signal and a writer that ended at the same moment report the signal; both end in the same shutdown.

Why poll rather than block: `JoinHandle` has no timed join, and moving the writer's handle into a watcher thread would take it away from `shutdown`, which must join it before the lock is released. 100 ms of wake-ups is negligible for a daemon, and the stop is seen within one interval (R5 allows 200 ms).

**`main.rs`.** First statement after argument parsing: `install(Box::new(|s| { eprintln!("phroned: second {} while stopping: exiting now", s.name()); std::process::exit(1) }))`. Argument parsing starts no thread, and usage errors should not depend on the signal thread; `--help` and usage errors return before `install`. Then keystore, config and `Daemon::start` as today; `Ok(running)` → `serving` → `match running.run_until(&rx)`: `Signal(s)` → `phroned: stopped on {s.name()}`, exit 0; `WriterStopped` → `phroned: the writer stopped`, exit 1.

`on_later` runs on the signal thread while the main thread may be in `shutdown`. `process::exit` from another thread is safe in Rust (no destructors of other threads run; the OS releases the lock and closes the stores' files; SQLite's journal makes a half transaction absent, D1 design §6).

## 2. Data
No table, event, route or file format changes. `run/phrone.sock`, `run/owner.sock` and `run/phroned.lock` behave as `Running::stop` already makes them (removed, removed, unlocked).

## 3. Failure modes and how they are handled

| Failure | Handling |
|---|---|
| Signal during start, before `serving` | Blocked, so pending; `run_until`'s first poll gets it (R9). If start fails, the process exits with the start error code; the pending signal dies with it. |
| Signal while a turn is in flight | The connection thread's job is already queued or not. `shutdown` stops the accept loops first, then sends `Job::Stop` after any queued jobs (one channel, FIFO), so queued turns are written and answered; a connection whose job is not yet queued sees a closed channel and answers `503 unavailable` (D1 §6 "Writer thread panics" row: same path), and the shim spools it (D2). |
| A clean stop that hangs (a stuck accept-loop wake, a writer job that does not end) | Second signal ends the process (R10). `stop_listening` already leaves an accept thread behind when its socket file is gone (review L6), so the accept wake does not hang. |
| Signal thread fails | `run_until` keeps waiting for the writer (R6); the next SIGTERM is then still blocked, so it is ignored, and only SIGKILL stops the process. Stated: this needs `sigwait` to fail with a valid set, which POSIX does not list. |
| A library starts a thread before `install` | That thread has the signals unblocked and could take the default action. `install` runs first in `main` (R8); no static initialiser in our crates starts a thread. |
| Tests in one process with the default test harness | Never call `install` there: the harness threads leave SIGTERM unblocked, so a process-directed SIGTERM would kill the test binary. The signal tests run in their own `harness = false` binary (§4). |

## 4. Tests that prove it (test name → requirement)

**`daemon/tests/d1s_run_until.rs`** (default harness, in-process, `Daemon::start_unbound`, no bind, no signal: a plain `mpsc` channel stands in for the signal thread).
- `d1s_r4_signal_on_channel_ends_with_signal` → R4
- `d1s_r4_int_is_reported_as_int` → R4
- `d1s_r5_signal_already_waiting_is_seen_at_once` (sent before the call; returns within 1 s) → R5
- `d1s_r4_writer_ending_ends_with_writer_stopped` (feature `testing` seam `stop_writer`) → R4
- `d1s_r6_closed_sender_waits_for_the_writer` (take a `WriterStop` handle, drop the sender, start `run_until` on a thread; it has not returned after 300 ms; then `WriterStop::stop()`; `WriterStopped` within the limit) → R6. *Amended after the test author's report:* `run_until(self)` consumes the `Running`, so `stop_writer(&self)` cannot be called during it. New `testing` seam: `Running::writer_stop() -> WriterStop` (a clone of the writer's job sender; `WriterStop::stop()` sends `Job::Stop`, as `stop_writer` does), taken before `run_until`.
- `d1s_r7_lock_free_after_run_until` (a second `start_unbound` on the same home succeeds; before `run_until` returns it fails with `AlreadyRunning`) → R7
- `d1s_r7_answered_turns_are_in_turns_db` (two turns through `serve_stream` over `UnixStream::pair`, both `201`; after `Ended`, `turns.db` opened with the same master holds both and verifies) → R7

**`daemon/tests/d1s_signals.rs`** (`harness = false`: `main` is the only thread when it calls `install`; it runs its checks in order and exits non-zero with a message on the first failure; it ignores its arguments, so cargo's filters and `--skip` do not apply to it).
- `install` returns; a thread started afterwards has SIGTERM and SIGINT in its mask (`SigSet::thread_get_mask`) → R1
- `kill(getpid(), SIGTERM)`: the receiver gets `Term` within 2 s; the process is alive → R1, R2
- a second `kill(getpid(), SIGTERM)` and then `SIGINT`: `on_later` is called with `Term` then `Int` (recorded through a channel), nothing more arrives on the receiver → R2
- R3 (the error paths) cannot be forced without failing `pthread_sigmask` or `thread::spawn`; covered by review, stated in mutation.md if a mutant survives there.

**`daemon/tests/d1s_binary.rs`** (`#[ignore = "owner-run: needs socket bind and the OS keystore"]`; runs `env!("CARGO_BIN_EXE_phroned")` with `--home <tempdir> --keystore-account d1s-owner-run`, waits for `run/phrone.sock` to answer, as the simulator does).
- `d1s_r9_sigterm_stops_cleanly` (send SIGTERM with `nix::sys::signal::kill`; exit status 0 within 10 s; stderr has `phroned: stopped on SIGTERM`; no `*.sock` left in `run/`; `run/phroned.lock` can be locked) → R9
- `d1s_r9_sigint_stops_cleanly` → R9
- `d1s_r7_restart_after_sigterm_serves` (start again on the same home: `serving`, no stale-socket removal needed) → R7, R9

R10 (second signal mid-stop) is covered at the library level by the `on_later` check above; the binary's `exit(1)` closure is two lines and is checked by review (making a stop hang on purpose would need a test seam in the binary).

## 5. Notes
- Gate 6: no `unsafe` in our code (`forbid(unsafe_code)` stays on `phroned`), no new crate (a feature of an existing direct dependency, `Cargo.lock` unchanged), no network.
- Children: a process spawned by `phroned` would inherit the blocked mask unless the spawner resets it. `phroned` spawns none. Whoever adds a spawn checks this (I believe Rust's `std::process::Command` resets the child's signal mask on Unix, but I have not verified it from source here; treat it as unverified).
- `run_until` is the binary's only way to wait; `wait()` stays for existing callers (none in the binary after this change; tests may use it).

## 6. Review (independent subagent, 2026-12-29) and CI
CI on d0c4de2 (before the fixes below): all 7 gates PASS (2545 passed, 0 failed, 37 ignored; the run paused overnight while the Mac slept).

| # | Severity | Finding | Outcome |
|---|---|---|---|
| 1 | medium | `nix` 0.29 `SigSet::wait` (src/sys/signal.rs:574-583) treats only -1 as an error, but `sigwait` returns the error number itself; on a non-zero return (or a macOS EINTR path) it reads an uninitialised signal number: undefined behaviour, in practice a panic (the signal thread ends, SIGTERM stays blocked, only SIGKILL stops `phroned`) or a stop nobody sent. Linux glibc retries EINTR itself. | Confirmed in the source. The fix needs `unsafe` beyond decision 052's scope or another `nix` version: owner question **Y52**. D1s waits. |
| 2 | low | A signal arriving when the writer has already ended reported `Signal` (exit 0), hiding the panic. | Fixed test-first: `d1s_review2_ended_writer_outranks_a_waiting_signal`; R4 amended. |
| 3 | low | A second signal during start said "while stopping". | Message now `phroned: second SIGTERM: exiting now`; R10 amended (binary only; reviewed, no test). |
| 4 | low | A thread-directed SIGTERM aimed at another thread stays pending there. | Stated: `kill`, Ctrl-C, launchd and systemd send process-directed signals. |
| 5 | low | `process::exit` from the signal thread racing `main`'s return. | Stated: only the exit code (0 or 1) can differ. |
| 6 | note | Children inherit the mask. | As §5: no spawn today; unverified for std's `Command`. |

## 7. Decision 079: the wait in `phrone-sys`
- `sys/src/signals.rs` (new): `StopSignal` (moved here from `phroned`, re-exported as `phroned::signals::StopSignal`, so callers do not change) and `wait_stop_signal()`. Unix only: macOS and Linux (`libc` for Linux is added as a target dependency of `phrone-sys`; `libc` is already in the lock, so no new crate).
- The fixed set is built with `sigemptyset` / `sigaddset` on a zeroed `sigset_t`; `sig` starts at 0; `sigwait(&set, &mut sig)`; `0` with `sig` SIGTERM / SIGINT → `Ok`; `0` with any other `sig` → loop; `EINTR` → loop; any other value → `Err(io::Error::from_raw_os_error(r))`. Each `unsafe` block has its `// SAFETY:` comment (crate lints).
- `phroned::signals::install`'s thread calls `phrone_sys::signals::wait_stop_signal()` in place of `set.wait()`; on `Err` it prints `phroned: the signal thread stopped: sigwait: <e>` and ends, as before.
- Tests (test author, from this section): `sys/tests/d1s_sigwait.rs`, `harness = false` (the only thread blocks SIGTERM and SIGINT with `libc::pthread_sigmask` in an `unsafe` block with a SAFETY comment, allowed in `phrone-sys`'s tests), then: SIGTERM to the process → `Ok(Term)`; SIGINT → `Ok(Int)`; two signals sent before one call → both returned by two calls, in either order, nothing lost; returns only after a signal (a thread sends SIGTERM after 300 ms; the call has not returned before). R15/R16 cannot be forced from a test (no portable way to make `sigwait` return EINTR or not write `sig`): covered by review and the mutation run, stated if a mutant survives there. The existing `daemon/tests/d1s_signals.rs` checks keep covering R17 through `install`. A grep check (in the test author's daemon test or a CI-free unit test) that `SigSet::wait` / `.wait()` on a `SigSet` does not appear in `daemon/src` is not needed: review checks R17.

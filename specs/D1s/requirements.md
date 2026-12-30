# D1s — Requirements: phroned stops cleanly on SIGTERM and SIGINT

**Serves:** specs/D1 design §6 (failure modes: "Daemon killed mid-write", "Writer thread panics") and R1 (one daemon per home, the lock); specs/R1a/owner-run.md step 7 and specs/R1a/design.md "Owner-run results" (step 7 passed with a corrected expectation: `phroned` has no signal handler, so `kill` leaves both socket files; follow-up D1s); decision 052 §1 (`nix` 0.29 is a direct dependency of `phroned`; every crate but `phrone-sys` keeps `forbid(unsafe_code)`); decision 026 (local-first daemon).
**Tier:** 1 (the daemon's lock, its writer and the stores it writes; when unsure, tier 1).

## Background
Today `phroned` ends only when its writer thread panics (`Running::wait`, D1 design §6). `kill` (SIGTERM) or Ctrl-C (SIGINT) take the default action: the process dies at once, the socket files stay, the lock is released by the OS, and a turn whose `201` was not yet sent is lost to the client (D2's shim spools and retries it). Nothing is corrupted (each turn is one SQLite transaction), but a stop is not clean: the next start must remove stale sockets, and an owner or a service manager cannot tell a clean stop from a crash. `Running::shutdown` already does a clean stop (accept loops off and socket files removed, spool timer and anchor thread stopped, the writer finishes its queue, the lock goes last); it is reached only from `stop()` in tests.

The backlog note said D1s would need `unsafe` in `phrone-sys` or a new dependency. It needs neither: `nix` 0.29, already a dependency (decision 052), has a `signal` feature that adds no crate to the lock (it enables `process`, which also adds none), and its `SigSet::thread_block` and `SigSet::wait` (`pthread_sigmask`, `sigwait`) are safe functions. No signal handler runs; a dedicated thread waits for the signal synchronously.

## User-visible behaviour

**Signals (daemon library, `daemon/src/signals.rs`)**
- R1. `signals::install(on_later)` blocks SIGTERM and SIGINT on the calling thread, so every thread started after it inherits the block, and starts one thread, `phroned-signals`, that waits for either signal with `sigwait`. It returns a `Receiver<StopSignal>` (`StopSignal::Term` or `StopSignal::Int`). It must be called before any other thread of the process starts; the binary calls it first.
- R2. The first SIGTERM or SIGINT is sent on the receiver. Every later one calls `on_later(signal)` and is not sent. The process is never ended by the signal's default action while the block holds.
- R3. If blocking the signals or starting the thread fails, `install` returns an error naming what failed; nothing is left blocked by a partial install that returned an error (the mask is restored).

**Running until a stop (daemon library, `Running::run_until`)**
- R4. `Running::run_until(self, stop: &Receiver<StopSignal>) -> Ended` blocks until either a signal arrives on `stop` (→ `Ended::Signal(s)`) or the writer thread has ended on its own (→ `Ended::WriterStopped`). Either way it then does the clean stop that `stop()` does (`shutdown`): socket files removed, spool timer and anchor thread stopped, the writer's queued jobs finished, the lock released last. It returns only after all of that. *Amended after review finding 2:* when a signal arrives and the writer has already ended, the writer wins (`Ended::WriterStopped`, exit 1), so a writer panic is never reported as a clean stop.
- R5. A signal already waiting on `stop` when `run_until` is called is seen at once (within one poll interval, at most 200 ms), not after the next one.
- R6. If the sender side of `stop` is gone (the signal thread ended), `run_until` does not return `Ended::Signal`; it keeps waiting for the writer and returns `Ended::WriterStopped` when the writer ends.
- R7. After `run_until` returns, a second daemon can start on the same home (the lock is free) and every turn answered `201` before the stop is in `turns.db` with its chain intact.

**The binary (`daemon/src/main.rs`)**
- R8. `phroned` calls `signals::install` before anything else that may start a thread (before the keystore is read). If it fails: `phroned: cannot install the signal thread: <reason>` on stderr, exit 1.
- R9. On the first SIGTERM or SIGINT, `phroned` stops cleanly (R4) and exits **0**, after printing `phroned: stopped on SIGTERM` (or `SIGINT`) on stderr. A signal that arrives during start (after R8, before `serving`) is held and handled the same way once the daemon has started.
- R10. A second SIGTERM or SIGINT while the clean stop runs ends the process at once: `phroned: second SIGTERM: exiting now` (or `SIGINT`) on stderr, exit **1**. *Amended after review finding 3:* the same holds for a second signal during start (before `serving`), so the message does not say "while stopping". The OS releases the lock; socket files may be left, and the next start removes them under the lock, as today.
- R11. When the writer ends on its own the behaviour is unchanged: `phroned: the writer stopped`, exit 1.
- R12. Exit codes otherwise unchanged: usage 2, already running 3, other start errors 1.

**The wait in `phrone-sys` (decision 079; review finding 1)**
- R14. `phrone_sys::signals::wait_stop_signal() -> io::Result<StopSignal>` waits with `sigwait` for SIGTERM or SIGINT, which the caller has blocked, and returns which one came (`StopSignal::Term` or `StopSignal::Int`, defined in `phrone-sys` and re-exported by `phroned::signals`).
- R15. The signal number is initialised before each call. A return of EINTR, or a signal number outside {SIGTERM, SIGINT} (including one `sigwait` did not write), means "wait again": it never returns a signal that did not come, never panics, and never reads memory it did not initialise.
- R16. Any other non-zero return (POSIX lists only EINVAL, for a bad set, which cannot happen with the fixed set) is returned as `Err` naming the error; the signal thread then ends with a message (R6 applies). *Refines decision 079 §1, which said "a non-zero return means wait again": waiting again on a lasting error would spin at full speed; only EINTR is retried.*
- R17. `phroned`'s signal thread uses only R14 for the wait; `nix` still sets the mask (079 §2). `nix::sys::signal::SigSet::wait` is no longer called anywhere in the workspace.

**Records**
- R13. specs/D1 design §6 gains the row "Stopped by SIGTERM or SIGINT"; specs/R1a/owner-run.md step 7's expectation is updated (sockets removed, exit 0); the owner-run steps for D1s are in `specs/D1s/owner-run.md`.

## Out of scope
- SIGHUP (reload) and SIGQUIT keep their default actions; SIGKILL cannot be caught (the D1 §6 "killed mid-write" row still holds).
- A service manager file (launchd plist, systemd unit): later packaging work.
- Windows (D1w).
- Child processes: `phroned` starts none today. A child inherits the signal mask; whoever adds a spawn must check that the child does not start with SIGTERM blocked (noted in design §5; not verified here, because there is no spawn to test).

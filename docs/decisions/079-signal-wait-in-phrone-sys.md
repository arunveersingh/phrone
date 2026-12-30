# 079 — D1s: the signal wait goes into phrone-sys (a second unsafe call)

**Date:** 2026-12-30
**Origin:** the owner, answering Y52: "A".
**Serves:** D1s (clean stop on SIGTERM and SIGINT); amends decision 052 §1 (the scope of `phrone-sys`).

## Context
D1s waits for SIGTERM and SIGINT on one thread with `sigwait`. `nix` 0.29's safe `SigSet::wait` (src/sys/signal.rs:574-583) treats only -1 as an error, but `sigwait` returns the error number itself (POSIX). On a non-zero return, or a macOS path that returns 0 without writing the signal, it reads an uninitialised signal number: undefined behaviour, in practice a panic (the signal thread ends, the signals stay blocked, only SIGKILL stops `phroned`) or a stop nobody sent. Found by D1s's independent review (finding 1). Decision 052 allowed `unsafe` only in `phrone-sys`, for one call (`proc_pidpath`).

## Decision
1. `phrone-sys` gains a second call: a safe `wait_stop_signal()` over `libc::sigwait` for {SIGTERM, SIGINT}. The signal number is initialised before the call; a non-zero return, or a value outside the set, means "wait again". It has its own tests and its own mutation run, with the same rules as 052 (`deny(unsafe_op_in_unsafe_fn)`, a `// SAFETY:` comment on each `unsafe` block; every other crate keeps `forbid(unsafe_code)`).
2. `nix` still blocks the signals (`SigSet::thread_swap_mask` is sound); only the wait moves.

## Consequences
- Decision 052 §1's "for that one call" now reads "for two calls: `proc_pidpath` and `sigwait`".
- No new crate and no lock change (`libc` is already `phrone-sys`'s only dependency).
- Options not taken: B (a newer `nix`, not checked from the sandbox; a lock change touching the socket code), C (keep nix 0.29 and catch the panic: still undefined behaviour).
- D1s is ready again; its full CI and mutation run follow the change.

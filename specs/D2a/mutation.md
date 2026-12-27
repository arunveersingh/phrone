# D2a: mutation run (2026-12-24)

`cargo mutants --in-diff <main...wp/D2a over anchor/src core/src daemon/src sys/src> -j 2` at 9097a8e, settings from `.cargo/mutants.toml` (decision 050: fast suite; scale and load-sensitive tests skipped, including D2a's four timing tests). Baseline 13 s build + 140 s test. Lists: `.worktrees/mut-d2a/mutants.out/`.

Kinds: **G** real gap (a test now catches it), **E** equivalent or not observable here (reason given), **R** reachable only as root (owner-run).

## Run 1: 289 mutants, 2 h
179 caught, 28 unviable, **82 missed, 0 timeouts**.

Before the gap tests, `SocketLink::send` was split (no behaviour change, 33fe480) into `send` (connect), `link_io` and `pub fn exchange`, so the exchange can be tested over `UnixStream::pair()`: binding a Unix socket is refused in the sandbox.

### G, 50 mutants: separate test author; each test checked by hand against its mutant (source line edited, test seen failing, line restored)
Files `anchor/tests/mutation_gaps_d2a.rs` (12), `core/tests/mutation_gaps_d2a.rs` (4), `daemon/tests/mutation_gaps_d2a.rs` (15); test names are `mg_<file>_<line>_<what>`. Two re-checked by the loop as well (`Report::merge` `+=`→`-=`; `Anchorer::stop`→`()`): both fail with the mutant.
- anchor `lib.rs`: 61 ×2 (MAX_LINE exactly and one over), 123 and 128 ×2 (`append_only`), 167 ×3 (owner and group of a flagged log), 195, 217, 292 ×3, 293 ×2, 301 ×2, 308 (18).
- core `anchor.rs`: 49, 49/50/54 `+=` ×6 (`merge`), 69, 77, 107 (10).
- daemon `lib.rs`: 1263, 1264 (`store`/`seq` given twice) (2).
- daemon `anchor.rs`: 73, 76 (`log_protection` on /private/etc/hosts), 104, 108, 109, 114 ×2, 125, 126 ×6, 138, 163 ×2, 262, 345 (`stop`), 355 (`Drop`) (20).

### E, 16 mutants
- anchor `lib.rs:54` `|`→`^`, core `anchor.rs:96` `|`→`^`: `hi << 4` and `lo` (0..15) share no bits.
- anchor `lib.rs:128:39` `|`→`^`: UF_APPEND and SF_APPEND are different bits.
- anchor `lib.rs:284` `+`→`-`, `*`: the read buffer size (159 or 160) does not change any outcome (ok, too long, closed, timeout).
- anchor `main.rs:192`, sys `lib.rs:130` ×2, `:135`: `#[cfg(not(target_os = "macos"))]` stubs, not compiled on macOS.
- daemon `lib.rs:403` `Running::shutdown`→`()`: field drops still stop the anchorer (its Drop joins) and the replayer and release the lock; only the writer join is lost, and the writer exits once its senders drop. Not observable without a thread-liveness probe.
- daemon `lib.rs:671` `&&`→`||`: every other GET in SHIPS matches an earlier arm; for `POST /v0/turns` both sides are false.
- daemon `anchor.rs:126:55` `>`→`>=`: differs only at exactly 2 s to the nanosecond.
- daemon `anchor.rs:132` ×3 (Interrupted guard in `exchange`): `false` needs EINTR, which cannot be induced without signals or `unsafe`; `true`/`!=` retry any read error, and the only error a socket pair gives here (a timeout) still ends as Timeout through the 2 s check.
- daemon `anchor.rs:278` `||`→`&&`: a mismatch or missing entry latches in the same round before `state_of`, so `latched` is already true.

### R, 16 mutants: root only; covered by owner-run steps
- anchor `main.rs:99` ×2, `:138` ×3, `:156`, `:165` (`serve::run` after the euid-0 check and the socket bind; owner-run steps 2-8, 15).
- sys `lib.rs:115` `|`→`^`: differs only on a file that already has SF_APPEND; setting it needs root (owner-run step 3).
- daemon `anchor.rs:83-85` ×8 (`log_protection`'s directory walk): reached only after a root-owned, single-link file passes the SF_APPEND check; no such file exists without root (owner-run step 16).

No unexplained survivor in run 1. (The first version of this report said 15 E and 17 R; the lists give 16 and 16, total 32 unchanged.)

## Confirming run (with the gap tests and the `exchange` split): 291 mutants
Same command at 4bc999a. Run in two parts: 220 mutants on 2026-12-24, then paused because the Mac was in idle sleep (`pmset -g log`: 20 s wakes every 15 min, so timeouts never fired); the remaining mutants on 2026-12-28 with `--iterate -j 1` from the saved results (baseline 24 s build + 159 s test; 90 mutants in 90 min).

**230 caught, 29 unviable, 32 missed, 0 timeouts.** The 32 missed are exactly the E (16) and R (16) mutants above; the line numbers in `daemon/src/anchor.rs` moved with the split (126:55 → 139:51, 132 → 145, 278 → 290). Every G mutant is now caught.

No unexplained survivor.

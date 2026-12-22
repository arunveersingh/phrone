# V1d — Design

## Modules and interfaces
`cli/src/lib.rs`, `impl Read for Deadlined` and `impl Write for Deadlined`: the timeout is set through one helper; an `InvalidInput` from setting it is ignored (R1, R2), any other error is returned as now (R3).
```rust
/// R1, R2: a socket whose peer closed refuses a timeout (macOS EINVAL);
/// it cannot block, so the call goes on without one.
fn settle(r: io::Result<()>) -> io::Result<()> {
    match r { Err(e) if e.kind() == io::ErrorKind::InvalidInput => Ok(()), other => other }
}
```
`left()` is unchanged (it never gives a zero duration, which Rust itself refuses with `InvalidInput`).

## Data
None.

## Failure modes
- `EINVAL` for another reason than a shut-down socket: not known on Unix sockets for a valid non-zero timeout; the call then runs without a fresh timeout but with the one set before (each set is the time left, so the earlier one is longer). On the first call there is no earlier timeout. Safe either way: checked on this Mac (2026-12-22), setting the timeout fails only after the peer fully closed; it succeeds after a peer `shutdown(Write)` or `shutdown(Both)` that did not close. A fully closed peer cannot block a read or a write. Stated; the other-error branch is tested through `settle` directly.

## Tests that prove it (test name → requirement)
`Deadlined` is `pub(crate)`, so the tests are unit tests in `cli/src/lib.rs` (`#[cfg(test)]`), deterministic (the peer closes before the call, no timing):
- `v1d_r1_read_after_peer_closed_returns_the_buffered_answer` (R1): socketpair; one read with the peer open (timeout set); the peer writes an answer and closes; reads return the whole answer, then `Ok(0)`.
- `v1d_r1_read_full_answer_after_peer_closed` (R1, through `read_full_answer`): the peer writes a full `403` answer and closes before the first read; the answer is parsed (status 403).
- `v1d_r2_write_after_peer_closed_is_broken_pipe` (R2): the peer closes; a write gives `BrokenPipe`, not `InvalidInput`.
- `v1d_r3_spent_deadline_still_times_out` (R3): a past deadline still gives `TimedOut` and `timed_out` set.
- The V1c tests (`cli/tests/review_v1c.rs`, `cli/tests/decisions.rs`, extract tests) stay green unchanged.

## Review (one independent pass, read-only)
No high or medium finding.
- **Question checked:** could ignoring the error let a call block? The reviewer argued from the XNU source that EINVAL comes only for a socket shut down both ways; checked here with a socketpair: half-close and `shutdown(Both)` without close → set succeeds; closed → EINVAL. A closed peer cannot block.
- **L1** (fixed): `settle` → `Ok(())` would survive mutation; `v1d_r3_settle_returns_other_errors` added (mutation run 2: caught).
- **L2** (stated): the R1/R2 tests catch the defect only on macOS; on Linux setting a timeout on a closed peer succeeds.
- **L3** (stated, not a regression): a daemon that refuses and closes while the CLI still writes a large body now gives `send: Broken pipe` instead of `send: InvalidInput`; exit 1 as before.

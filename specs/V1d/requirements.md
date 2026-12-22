# V1d — Requirements (a closed peer does not fail a deadlined read)

**Serves:** specs/V1c R1–R4 (the whole-call deadline of `phrone decisions` and `phrone extract`; `cli/src/lib.rs` `Deadlined`), specs/V1 R8 (exit 1 only when the daemon cannot be reached or answers otherwise), decision 067. Found by CI on wp/V1b (2026-12-22): `cli/tests/review_v1c.rs` `m1_extract_refusal_is_not_a_timeout` failed with `read: InvalidInput`.

**Tier 1** (V1c is tier 1): every gate, a separate test author, a mutation run.

## The defect (confirmed)
On macOS, `setsockopt(SO_RCVTIMEO / SO_SNDTIMEO)` on a Unix socket whose peer has closed fails with `EINVAL` (Rust: `InvalidInput`), although the data the peer sent before closing is still in the buffer and readable. Checked on this Mac with a socketpair (2026-12-22): set the timeout, peer writes and closes, set the timeout again → `[Errno 22] Invalid argument`; `recv` still returns the data. `Deadlined::read` and `Deadlined::write` set the timeout before every call and return that error. So when the daemon writes its whole answer and closes (it sends `Connection: close`) before the CLI's next read, the CLI reports `read: InvalidInput` instead of the answer. It depends on timing, so it shows under load.

## Behaviour
**R1, read after the peer closed.** WHEN the timeout cannot be set because the socket was shut down (`InvalidInput`) THEN `Deadlined::read` still reads: it returns the bytes still buffered, then `Ok(0)` (end of stream). A shut-down socket cannot block, so no timeout is needed.

**R2, write after the peer closed.** WHEN the timeout cannot be set because the socket was shut down THEN `Deadlined::write` still writes, so the caller gets the write's own error (`BrokenPipe`), not `InvalidInput`.

**R3, unchanged.** The deadline (V1c R1–R4): with the peer open, each read and write still waits at most the time left; a spent budget still gives `TimedOut` and the `timed out` text; any other error of setting the timeout is still returned. No other behaviour changes.

## Out of scope
- The turn path (`capture`, hooks): it does not use `Deadlined` (checked: only `decisions::call_on` and `extract::call_on` do).
- Linux: setting a timeout on a shut-down socket succeeds there; R1/R2 are harmless.

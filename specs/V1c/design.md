# V1c — Design

## Modules and interfaces
- `cli/src/lib.rs`: `Deadlined` (today private, used by the shim's `capture`) gains `pub(crate) fn new(s: UnixStream, until: Instant) -> Deadlined`; its `Read`/`Write` already set each timeout to the time left and fail with `TimedOut` once it is zero (R4).
- `cli/src/decisions.rs`: `call(sock, target)` connects, then calls a new `pub fn call_on(s: UnixStream, target: &str, until: Instant) -> Result<Vec<u8>, String>` that writes the request and reads the answer through `Deadlined`. `call` passes `Instant::now() + DEADLINE` taken right after connect (R1).
- `cli/src/extract.rs`: the same split: `pub fn call_on(s: UnixStream, body: &[u8], until: Instant) -> Result<Value, String>`.
- `call_on` is public so the tests can drive it over `UnixStream::pair()` (the sandbox refuses a bind, decision Q11), with a short `until`.

## Data (tables / events touched)
None.

## Failure modes and how they are handled
- Deadline passes while sending or reading: `Deadlined` returns `TimedOut`; the error text names it (`read: timed out` / `send: …`), and the command exits 1 (R2).
- A `set_*_timeout` failure: an error, exit 1 (as today).

## Tests that prove it (test name → requirement)
Over a socket pair, a fake daemon thread on the other end:
- A daemon that sends a valid answer one byte every 100 ms, with `until` = now + 1 s: `call_on` returns an error naming the timeout within 1 s + a margin (R1, R2, R4); before V1c the per-read timeout never trips.
- A daemon that reads the request and never answers, `until` = now + 300 ms: error within the margin (R1, R2).
- A daemon that answers at once: the body (decisions) / the JSON (extract) is returned unchanged (R3); a non-200 is refused as before (R3).
- Each of the above for both commands.

## Review (independent, on 97aa29f)
- **M1** (test weakness): the refusal tests only checked `403`, so `name_timeout` labelling every failure "timed out" would pass. `cli/tests/review_v1c.rs` asserts a refusal starts `refused: 403` and never says `timed out`.
- **L2, L3** (labelling by the clock): a timeout whose socket fired just before `until` stayed unlabelled, and a non-timeout failure just after `until` was labelled. Fixed: `Deadlined` records that a read or write was ended by the deadline (budget spent, or `WouldBlock` / `TimedOut` from the socket), and `name_timeout` labels only then. Regression tests `v1c_review::*` in `cli/src/lib.rs` (L2, L3 failed before the fix).
- **L4** (recorded, no change): no test runs out of time while sending; the requests are small enough that the socket buffer always takes them. Writes go through `Deadlined::write`, which waits at most the time left.
- One unexplained failure of the M1 decisions test in the first full-package run after the fix (message not kept; 28 + 33 runs did not repeat it); the fake daemon was hardened (see the file header).

# V1c — Requirements: one deadline for the whole call

**Tier 1** (the CLI clients of the ledger read and of extraction; the specs they change are tier 1): every gate, mutation run included.

**Serves:** specs/V1 R8 ("30 s deadline … as `phrone extract`") and V1 review L9; specs/E1a R15 ("a 30 s deadline"); decision 061 (daemon extraction, the CLI calls it), decision 067 (read-only `phrone decisions`). Split from V1b (backlog log 2026-12-20). No new decision: R8 and R15 already say "a 30 s deadline"; today it is applied per socket read or write, so a daemon that sends one byte every few seconds holds the call without end. This item makes the code do what the two specs say.

## User-visible behaviour
- **R1.** WHEN `phrone decisions` or `phrone extract` calls the daemon THEN the whole call (connect excluded, sending the request and reading the whole answer included) ends within 30 s of the start of sending (`DEADLINE`), however the daemon spaces its bytes.
- **R2.** WHEN the deadline passes before the whole answer is read THEN the command prints `phrone: decisions: <reason>` (or `phrone: extract: <reason>`) on stderr, the reason naming a timeout, prints nothing on stdout, and exits 1, as for any other failed call (V1 R8, E1a R15).
- **R3.** WHEN the daemon answers within the deadline THEN the behaviour is unchanged: same output, same exit codes, same caps (V1 `MAX_ANSWER`, E1a `MAX_ANSWER`).
- **R4.** The deadline is one shared budget: each read and each write waits at most the time left of it, never a fresh 30 s.

## Out of scope
- The connect step (a Unix socket connect does not wait on the daemon's pace).
- The hook shim's 35 ms deadline (D2): it already uses one budget (`Deadlined` in `cli/src/lib.rs`).
- V1b (the cost of the read on the writer thread): needs_you Y40.

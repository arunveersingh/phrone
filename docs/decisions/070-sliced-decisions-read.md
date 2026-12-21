# 070 — A decisions read is sliced on the writer thread (V1b)

**Date:** 2026-12-21
**Origin:** the owner, answering Y40: "I agree with your recommendations" (option A).
**Serves:** decisions 058 (shim budget), 067 (read-only decisions view); V1 R7; V1 review L8.

## Context
Measured (`specs/V1b/measure.md` on `wp/V1b`, release build): a `GET /v0/decisions` read holds the writer about 18 ms per 1,000 candidates, most of it decrypting. Past about 1,000 candidates with `--all`, a turn sent during a read passes the 35 ms shim deadline and is spooled: not lost, but late, and the delay grows with the store. Options were (A) slice the read on the writer thread, (B) a second read-only connection, (C) decrypt only the newest `limit` candidates, (D) accept and state the cost.

## Decision
1. The read stays a job on the writer thread (V1 R7 stands). It pins the last sequence number at its start and works through about 500 events at a time; queued turn writes run between slices.
2. The answer is consistent as of the pinned sequence number. Writes that land between slices are not in it.
3. A turn waits at most one slice behind a read, whatever the store size: about 9 ms, estimated from the measured 18 ms per 1,000 candidates; V1b measures it.
4. V1 R7 is restated with the slicing. R5 (object states) and R6 (the unreadable count) are unchanged.

## Consequences
- V1b is tier 1: new tests (a turn during a large read meets the deadline; the answer matches the pinned sequence number) and a mutation run.
- Options B and C are not taken; R6 keeps its meaning.

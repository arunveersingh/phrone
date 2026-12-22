# V1b — Requirements (a decisions read no longer holds turns back)

**Serves:** decision 070 (this item: the read is sliced on the writer thread), 067 (read-only decisions view), 058 and D2 (the shim's 35 ms deadline; a late turn is spooled), D1 R1/R3 (one writer thread, one order of writes); specs/V1 R4–R7 and review L8. Measurement: `specs/V1b/measure.md`.

**Tier 1** (the writer thread and a store read API; V1 is tier 1): every gate, a separate test author, a mutation run.

## Terms
- **Read:** one `Job::Decisions` (specs/V1 R4–R7).
- **Slice:** the part of a read done between two looks at the job queue.
- **Examined event:** one stored event of an open store that the read looks at (whether or not it is a candidate).

## Behaviour
**R1, slices.** A read examines at most `DECISIONS_SLICE` events per slice. `DECISIONS_SLICE` is 500 (decision 070). Between two slices the writer serves the jobs waiting in its queue (R2), then goes on with the read.

**R2, between slices.** Between two slices the writer takes the jobs that are waiting, in arrival order, at most `BETWEEN_SLICES` (32) of them, then runs the next slice. For each job:
- `Turn`, `Health`, `Extract`: served at once, as when no read runs.
- `Decisions`: not started; it waits, in arrival order, until every earlier read has answered. One read runs at a time.
- `Stop`: the writer stops at once. The running read and every waiting read get no answer (their reply channels are closed), so their callers answer `503 unavailable` (as today when the writer is not running).
- After a served `Turn` or `Extract`, if the writer has halted (test seam `stop_after_next_append`), it stops as for `Stop`.
When no job is waiting, the next slice runs at once. With no read running, the writer waits for jobs as today.

**R3, pinned at the start.** When a read starts, it fixes, for each store it reads: whether the store is open (else it is named in `stores_not_open`, as V1 R6), and the store's last sequence number (the pin). It examines only events with a sequence number at or below the pin. Events appended later (by an `Extract` served between slices) are not in its answer, not in `more`, not in `left_out`. The answer is the one an unsliced read started at the same moment would give.

**R4, same answer.** For any stores and any query, the answer of a read (body, order, `more`, `left_out`, `stores_not_open`) is byte-for-byte the answer of the same read done in one slice. V1 R3–R6 and C1–C4 are unchanged.

**R5, store API.** The core `Store` gains `stored_range(after, upto, max)`: the `(seq, stored bytes)` of events with `after < seq <= upto`, in sequence order, at most `max` of them. `max = 0` gives none. A range past the last event gives the events that exist. It reads only those rows.

**R6, V1 R7 restated.** specs/V1/requirements.md R7 says: the read runs as a job on the writer thread, in slices of at most 500 examined events, with queued jobs served between slices (V1b R1–R3); it never sees half of a write, and its answer is as of the sequence numbers pinned at its start.

**R7, measured (not a gate).** `daemon/tests/v1b_measure.rs` (ignored, run by hand in release) is run again after the change; `specs/V1b/measure.md` records the new time a turn waits when sent during a 10,000-candidate read, next to the old one. Time is not asserted in any test (decision 072: no new timing-sensitive test).

## Out of scope
- Moving the read off the writer thread (070 option B) or decrypting fewer candidates (option C).
- How long an `Extract` holds the writer (it is not sliced here).
- The CLI's whole-call deadline (V1 L9, done in V1c).
- Owner-route writes that change object states (R1a): when R1a adds a writer job that changes a decision's state, R1a must keep R3 (for example by waiting such jobs until the running read has answered, as `Decisions` waits). Noted on R1a in the backlog.

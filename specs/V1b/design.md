# V1b — Design

## Modules and interfaces
**core/src/store.rs.** `pub fn stored_range(&self, after: u64, upto: u64, max: usize) -> Result<Vec<(u64, Vec<u8>)>, StoreError>`: `SELECT seq, bytes FROM events WHERE seq > ?1 AND seq <= ?2 ORDER BY seq LIMIT ?3` (R5). `stored()` stays (other callers).

**daemon/src/writer.rs.**
- `pub const DECISIONS_SLICE: usize = 500;` `pub const BETWEEN_SLICES: usize = 32;`
- A read in progress, owned data only (no borrow of the writer, so jobs between slices can take `&mut self`):
  ```rust
  struct Reading {
      query: Query, reply: Sender<DecisionsReply>,
      from: Option<i64>,                 // parsed once
      stores: Vec<ReadStore>,            // fixed at the start (R3)
      at: usize,                         // index into stores
      found: Vec<(i64, usize, u64, Value)>, forgotten: u64, unreadable: u64,
      not_open: Vec<Value>,
  }
  struct ReadStore { label: String, which: Target, rank: usize, next: u64 /* last seq examined */, pin: u64 }
  ```
  `Target` (Global or Project(i)) names the slot; slots are fixed after `Writer::open` (projects are only pushed there), so the index stays valid.
- `fn start_read(&self, query, reply) -> Reading`: as V1's `decisions()` up to the slot list; for each slot: not open → `not_open`; open → `pin = store.last_seq()` (an error: the read answers `Failed` at once, as `stored()` failing does today).
- `fn slice(&self, r: &mut Reading) -> bool` (true when done): examine up to `slice` events: `stored_range(next, pin, budget)` on the current store; each row goes through the same per-event code as V1 (moved into `fn examine(...)`, unchanged); when a store returns fewer rows than asked, or `next == pin`, move to the next store. When all stores are done: sort, truncate, send the V1 answer (unchanged code).
- `run()`:
  ```text
  loop {
    if no current read: if a waiting read: start it, else block on recv() and handle
    else: if slice(current) is done: reply, current = waiting.pop_front()
          then serve up to BETWEEN_SLICES jobs with try_recv (R2); Empty → go on;
          Disconnected → keep reading (finish current and waiting reads, then return)
  }
  ```
  One `fn serve(&mut self, job) -> Flow { Go, Stop }` for both the blocking and the between-slice paths, so `Turn`/`Health`/`Extract`/halt behave the same.
- Test seams (feature `testing` only, as `stop_after_next_append`):
  - `pub fn set_decisions_slice(&mut self, n: usize)` (default `DECISIONS_SLICE`). A size of 0 counts as 1, so a read always ends (review L1).
  - `pub fn trace(&mut self) -> Arc<Mutex<Vec<String>>>`: from then on the writer appends `"slice"` after each slice, `"decisions"` when a read answers, and `"turn"`, `"health"`, `"extract"` when it serves such a job. Without the feature there is no trace and no cost.

## Data
No event, table or file format changes. Reads only, as V1.

## Failure modes
- A store read error in a slice: the read answers `Failed` (500 `store-error`, as V1), the next waiting read starts.
- The reply's receiver is gone (the caller's connection ended): the send fails silently, as today.
- `Stop` or halt mid-read: reply channels dropped → `503 unavailable` (R2).
- A flood of turns cannot stop a read: at most 32 jobs between two slices (R2).

## Tests that prove it (test name → requirement)
In-process writer (`Writer::open` + `run` on a channel with jobs queued before `run`, as `rereview.rs`), so job order is fixed, not timed:
- `v1b_r1_default_slice_is_500`: 1,001 examined events, default slice → trace has 3 `"slice"` before `"decisions"`.
- `v1b_r1_turn_served_between_slices`: read (slice 1, several events) then a `Turn` queued → trace `slice, turn, slice, …, decisions`; the turn is stored.
- `v1b_r2_health_and_extract_between_slices`, `v1b_r2_second_read_waits`, `v1b_r2_at_most_32_between_slices` (40 turns → `slice, 32×turn, slice, 8×turn, …`), `v1b_r2_stop_mid_read_no_answer`, `v1b_r2_disconnected_finishes_reads`.
- `v1b_r3_extract_between_slices_not_in_answer`: global.db with M candidates, slice 1, an `Extract` that writes one more → answer lists M, a second read after lists M+1.
- Open-or-not fixed at the start (R3) has no test: no job opens a store after `Writer::open` (an `Extract` for a store that is not open skips the session, E1a R12), so a store cannot become open mid-read.
- `v1b_r4_same_answer_any_slice`: global.db and two project stores with approved, assistant-only, forgotten, unreadable, other-extractor candidates and equal `recorded_at`; queries default / all / from / project / host / limit 1 → identical JSON for slice 1, 2, 3, 7, 500 and `usize::MAX`.
- `store_stored_range_*` (core): bounds, `max = 0`, past the end, empty store, equals the matching part of `stored()`.
- V1's existing tests (`daemon/tests/decisions.rs`, `decisions_query.rs`, `cli/tests/decisions.rs`) stay green unchanged.

## Review (one independent pass, read-only)
No high or medium finding. Low findings:
- **L1** (fixed test-first, `v1b_review_l1_slice_zero_still_ends`): a slice size of 0 through the test seam never ended a read; it now counts as 1.
- **L2** (stated, not changed): the old read used `stored()`, which failed on a row with a sequence number of 0 or below; `stored_range` (`seq > 0`) skips such a row. Only a store changed behind the daemon after `Ledger::open` verified its chain can hold one.
- **L3** (stated; allowed by R3): a read that waits behind another starts after the jobs served in between, so its pin can include an `Extract` that arrived after it. Its answer is still as of its own start. R1a's note covers state-changing jobs.
- **L4** (stated): `v1b_r4_same_answer_any_slice` proves the answer does not depend on the slice size; equality with V1 rests on V1's tests, which pass unchanged. A `Failed` answer from a later slice and the "closed during the read" branch are not reachable without changing a store behind the daemon; no test.
- **L5** (fixed): `daemon/tests/v1b_measure.rs` formatted in a commit.

# T7 — Requirements

**Serves:** `spec/test-harness-v0.md` §1 (layout `tests/sim/`), §4 (L3 multi-host simulator); decision 034 (one daemon, many hosts: single writer, spool when down, `{host, session_id, project}` on every turn, cross-host conflicts ask the owner); decision 033 (capture through host hooks); scenarios S12 (daemon down for a whole session) and S13 (three hosts busy at once); invariants I1 (chain), I4 (one active answer).

## User-visible behaviour

### Fake hosts (driver, active now)
- R1 A seeded driver produces an interleaved stream of turns from N fake hosts (default 3: `cc`, `kiro`, `ag`) over M projects (default 2), several sessions per host. Every turn carries `{host, session_id, project, seq}`; `seq` increases by 1 per session starting at 1; `session_id` is unique across hosts.
- R2 Timing is jittered: each turn has a virtual timestamp `at_ms`; the stream is ordered by `at_ms` (non-decreasing); the gap between two turns of one session lies in a configured `[min_gap_ms, max_gap_ms]`. Virtual time only: the simulator never sleeps.
- R3 Same seed and config → identical stream; different seeds → (in practice) different streams. No external randomness dependency: the PRNG lives in the harness.
- R4 Every host and every project appears in a default run of ≥ 60 turns; turns of different hosts interleave (no host sends all its turns in one block).

### Chaos hooks (active now, against the reference target)
- R5 A run is the turn stream plus a chaos schedule. Chaos events: `KillDaemon` (target goes down), `StartDaemon` (target comes back; spooled turns replay), `FillDisk` / `FreeDisk`, `CorruptSpool { entry }`, `ConcurrentAnswer { question }` (two hosts answer one question in the same instant). The schedule is drawn from the seed, or given explicitly.
- R6 Seam: a trait `SimTarget` (submit a turn, apply a chaos event, read back what was stored, read the owner-question queue, verify the chain). The real `phroned` implements it later (pending).
- R7 A reference target (`RefTarget`, in-memory model of decision 034 §3: when down, `submit` appends to a spool and returns at once; on `StartDaemon` the spool is replayed in order) makes the checks below runnable today.
- R8 Checks, run after every scenario on the reference target:
  - zero lost turns and exactly-once: the multiset of stored turns equals the multiset submitted (kill/start chaos only);
  - per-session order: stored turns of one session are in `seq` order;
  - attribution: every stored turn has the host, session and project it was sent with (S13);
  - hooks never block: every `submit` returns without waiting (virtual cost 0 while down; S12 "every hook returned in 50 ms" is checked against the real target later);
  - `ConcurrentAnswer` produces exactly one owner question naming both answers; no answer silently wins (034 §6, I4).
- R9 A property test runs random seeds (fixed seed by default; random-seed run in CI like T4) over random chaos schedules (kill/start/concurrent-answer) and asserts R8.

### Pending (visible, never silent)
- R10 Against the real daemon: S12 and S13 checks, chain verification (I1) under kill chaos, hook p99 ≤ 50 ms while the daemon is down — `#[ignore = "pending(D1 phroned)"]` / `pending(D2 spool)`.
- R11 Expected outcome of `FillDisk` and `CorruptSpool` is not decided (a full disk or a corrupt spool entry can lose a turn; harness §4 says "zero lost turns"). The hooks exist and are injectable now; their checks are `#[ignore = "pending(owner Y6)"]` until the owner decides (needs_you Y6).

## Out of scope
- The daemon, the spool file format, sockets, real wall-clock timing (bench, T8), the nightly long run.

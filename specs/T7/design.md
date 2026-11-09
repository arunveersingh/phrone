# T7 — Design

## Layout
- `harness/src/sim.rs` (`phrone_harness::sim`): types, PRNG, driver, chaos schedule, `SimTarget`, `RefTarget`, `check_*`.
- `tests/sim/driver.rs`, `tests/sim/chaos.rs`, `tests/sim/daemon.rs` — `[[test]]` targets of `phrone-harness` (names `sim_driver`, `sim_chaos`, `sim_daemon`), sharing `tests/properties/support/mod.rs` for seeds via `#[path]`.

## API
- `Rng` (splitmix64): `Rng::new(seed)`, `next_u64()`, `below(n)`, `range(lo, hi)` inclusive.
- `SimConfig { hosts: Vec<String>, projects: usize, sessions_per_host: usize, turns: usize, min_gap_ms: u64, max_gap_ms: u64 }`, `Default` = hosts `cc kiro ag`, 2 projects, 2 sessions/host, 60 turns, gaps 5..=400 ms.
- `Turn { host: String, session_id: String, project: String, seq: u32, at_ms: u64, text: String }` (`Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd`).
- `fn turns(seed: u64, cfg: &SimConfig) -> Vec<Turn>`.
- `enum Chaos { KillDaemon, StartDaemon, FillDisk, FreeDisk, CorruptSpool { entry: usize }, ConcurrentAnswer { question: String } }`.
- `enum Step { Turn(Turn), Chaos(Chaos) }`; `fn schedule(seed, cfg, kinds: &[ChaosKind]) -> Vec<Step>`: turns interleaved with chaos drawn from `kinds`; always ends with the daemon up (a final `StartDaemon` if needed).
- `trait SimTarget { fn submit(&mut self, t: &Turn) -> Result<(), String>; fn chaos(&mut self, c: &Chaos) -> Result<(), String>; fn stored(&self) -> Vec<Turn>; fn owner_questions(&self) -> Vec<OwnerQuestion>; fn verify_chain(&self) -> Result<(), String>; }` with `OwnerQuestion { question: String, answers: Vec<String> }`.
- `RefTarget::default()`: `up`, `stored`, `spool`, `questions`. `ConcurrentAnswer{q}` → one `OwnerQuestion { question: q, answers: [two host-labelled answers] }`. `verify_chain` → Ok (no chain in the model).
- `fn run(target: &mut dyn SimTarget, steps: &[Step]) -> RunLog` (`RunLog { submitted: Vec<Turn>, concurrent: Vec<String>, submit_errors: usize }`).
- Checks: `check_no_loss(&RunLog, &dyn SimTarget)`, `check_session_order(&dyn SimTarget)`, `check_attribution(&RunLog, &dyn SimTarget)`, `check_conflicts(&RunLog, &dyn SimTarget)` → `Result<(), String>`.

## Failure modes
- A buggy `RefTarget` would make R8 pass vacuously: tests include broken targets (drops spool on restart; replays twice; swaps host) that each check must reject.

## Tests that prove it
R1–R4 driver tests; R5 schedule tests; R7 reference semantics; R8 each check accepts the reference and rejects a deliberately broken target; R9 property; R10/R11 pending ignored tests listed by `--ignored --list`; ci.sh random-seed run includes `sim_chaos`.

## After review
- `check_conflicts` counts owner questions per question text against the conflicts in the run (two conflicts on one question need two questions), requires two answers from two different hosts (answers are written `"<host>: <answer>"`), and rejects owner questions with no conflict behind them.
- `Chaos::ConcurrentAnswer` carries no host names, so `RefTarget` labels its two answers `cc` and `kiro` whatever the config. The real daemon's answers come from real turns.
- Edge configs (documented on `turns`): a repeated host name is one host; `projects` / `sessions_per_host` below 1 count as 1; no hosts gives no turns; `min_gap_ms > max_gap_ms` gives a constant gap; virtual time saturates.
- A schedule ends with the daemon up but may end with the disk full (FillDisk without FreeDisk). End-of-run checks for FillDisk wait on owner Y6, which decides that outcome too.

## Mutation testing (harness/src/sim.rs)
- Run on the fixed code: 96 mutants, 70 caught, 17 missed, 9 unviable. New unit tests (`closing_restart_only_when_down`, `schedule_questions_are_unique`, `run_counts_submit_errors`, `no_loss_message_counts`) killed the meaningful ones; a targeted re-run confirms them caught.
- Explained survivors:
  - `schedule` seed mixing `^` → `|` / `&`: only changes which random stream a seed gives. Determinism and every property still hold.
  - `schedule` chaos density `== 0` → `!= 0`: chaos on 3/4 of turns instead of 1/4. Same validity, only distribution.
  - `check_conflicts` arm `0 => …` deleted: the next arm still returns `Err`, only the message differs.

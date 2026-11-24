# C4d — Design

## 1. Modules and interfaces

New module `core/src/bound.rs`, declared `pub mod bound;` in `core/src/lib.rs`:

```rust
/// R1: passes `Fold::derive` may run over `objects` objects: 2n + 1.
pub fn derive_passes(objects: usize) -> usize;   // objects.saturating_mul(2).saturating_add(1)

/// R2: steps `Fold::reaches` may take over `objects` objects: n + 1.
pub fn search_steps(objects: usize) -> usize;    // objects.saturating_add(1)

/// A loop counter (R5). `spend` succeeds `limit` times; every call after
/// that returns Err(format!("{what} within {limit} (C4d bound: a fault in the fold)")).
pub struct Budget { /* what: &'static str, limit: usize, used: usize */ }
impl Budget {
    pub fn new(what: &'static str, limit: usize) -> Budget;
    pub fn spend(&mut self) -> Result<(), String>;
}
```

Changes in `core/src/objects.rs`:
- `fn derive(&mut self, had: &BTreeSet<String>) -> Result<(), String>`. Before the loop: `let mut budget = Budget::new("Fold::derive did not settle", bound::derive_passes(self.objs.len()));`. First statement of each pass: `budget.spend()?;`. The objects do not change in number during derivation, so `n` is taken once.
- `Fold::apply` returns `self.derive(&had)`.
- `fn reaches(&self, t, start, goal) -> Result<bool, String>`, with `Budget::new("Fold::reaches did not end", bound::search_steps(self.objs.len()))` and `budget.spend()?` after each `pop`.
- `check_link`: `if self.reaches(t, to, from)? { ... }` for `supersedes` and `part_of`.
- No other code changes. `Ledger` is unchanged: it already maps a `check` error to `Refused` (write) or `Replay` (open), and an `apply` error to `Replay` (R3).

## 2. Why the limits are enough for correct code

**R1, derive.** Let n be the number of objects. Within one call of `derive` the inputs of the derived steps only move one way:
- `forgotten` and the `Superseded` state are set by events only, never by `derive`; so for each link `gone` and `superseded` are fixed. A link goes Confirmed → History → Content gone at most: **≤ 2 changes**.
- Flags are not changed by `derive`, so a decision goes Active → Needs review at most once: **≤ 1**. No derived step takes a decision out of Active or Needs review, so the set of active decisions is fixed.
- `used` (confirmed `assumes` links from active decisions to facts), `answered` and `linked` depend only on links being Confirmed and on the (fixed) active decisions. Links only leave Confirmed, so these sets only shrink.
- A fact: Unused → Current needs `used`; Current → Unused needs `had ∧ ¬used`. Since `used` only shrinks, the longest sequence is Unused → Current → Unused: **≤ 2**. A question likewise Open → Answered → Open: **≤ 2**. A wording Captured → Linked: **≤ 1**.

So one call makes at most 2n changes. Every pass that does not end the loop changes at least one object, and the last pass changes none: at most 2n + 1 passes.

**R2, reaches.** `start` is in the work list once; any other object enters only when `seen.insert` succeeds, so at most once. There are at most n objects (and `start` is one of them), so at most n pops; n + 1 leaves room for a `start` that is not an object at all.

## 3. Data
None. No event, table or stored format changes.

## 4. Failure modes and how they are handled
- **Bound reached in `derive`** (only by a fault): `apply` returns `Err`; `Ledger::write` returns `Replay { seq, reason }` with the event already stored, and `Ledger::open` stops at that sequence. The fold is left part-derived in memory, but the ledger has already returned an error for it; nothing reads it as valid (R3). Same behaviour as any `apply` error today.
- **Bound reached in `reaches`** (only by a fault): `check` returns `Err`; `write` refuses and appends nothing.
- **Overflow:** `saturating_*`; n is far below `usize::MAX / 2` in practice.

## 5. Tests that prove it

Test author (sees only this spec), new file `core/tests/bound.rs`:

| Test | Requirement |
|---|---|
| `derive_passes` gives 2n + 1 (n = 0, 1, 5, 1000) | R1, R5 |
| `search_steps` gives n + 1 (n = 0, 7, 1000) | R2, R5 |
| A `Budget` with limit k allows exactly k `spend` calls; call k + 1 is `Err` naming `what` and k; later calls stay `Err` (k = 1, 3) | R5 |
| A `Budget` with limit 0 refuses the first `spend` | R5 |
| The cycle checks still work with the bound: a `part_of` chain of 50 confirmed links, the link closing it is refused with the C3 cycle message (not the bound's), and a link that closes no cycle is accepted; the same for `supersedes` on a chain of decisions | R2, R4 |
| A fold with many derived steps in one event (a decision with many facts, links and questions, then forgotten) still applies, with the same derived states as before | R1, R4 |

The error path inside `Fold` can be reached only by a fault, so no ordinary test drives it. It is proven by the mutation run (R6): the 12 mutants that looped must now be caught. The existing core suite (`ledger_*`, `mutation_gaps`, property tests) proves R4.

## 6. Mutation run (decisions 047, 048, 050)
Changed core files: `core/src/bound.rs`, `core/src/objects.rs` (`core/src/lib.rs` gets one declaration). Per round: `--in-diff` on those, `--test-package phrone-core`. Before merge, one full run of `bound.rs` and `objects.rs` with `.cargo/mutants.toml`; baseline measured and its test count checked; timeouts re-run alone. R6 is checked against the 12 mutants listed in the requirements.

## 7. Notes (gate 6)
No `unsafe`, no new dependency, no network.

## 8. Results (2026-11-24)
- **Tests first:** 8 tests in `core/tests/bound.rs` by the test author (41d6969), seeing only this spec; they failed to compile before the implementation (`phrone_core::bound` missing). The 4 ledger tests among them passed on the old code, as R4 requires. Implementation 1c1b15b; no test changed. Core suite 453 pass, 1 ignored (as before); clippy clean.
- **Mutation testing, full run** (`core/src/objects.rs`, `core/src/bound.rs`, `--test-package phrone-core`, `.cargo/mutants.toml`, `-j 3`, nothing else running). Baseline checked: 452 passed, 1 ignored, 1 filtered out (`r3_deep_chain_and_wide_fan_in`); 22 s test, auto timeout 67 s.
  - 285 mutants in 40 min: 258 caught, 16 unviable, 1 missed, 10 timeouts.
  - **R6 met:** every mutant of `Fold::reaches` and `Fold::derive` is caught (38 in all; none missed; one, `derive` 917, timed out under `-j 3` and was caught alone, see below), so the 12 former loop mutants are among them (old lines → new: `reaches` 579 → 587; `derive` 866 → 872, 898 → 911, 903 → 916, 905 → 918, 906 → 919, 909 → 922, 914 → 927). Most took 4–12 s of test time instead of a full timeout. Every `bound.rs` mutant is caught.
  - The 11 not caught were run again alone (`--iterate`, `-j 1`, timeout 200 s): 4 min, 2 caught (`check_step` 669, `derive` 917: false timeouts under `-j 3`), 9 missed.
  - **The 9 missed are the equivalents already explained,** at shifted lines: C3's 8 (`specs/C3/design.md`, Results: `LinkType::allows` 107, `check_link` 737 and 775, `step_target` 351, `merges_lead_to` 720, `apply` 806, 809, 832) and C4's 1 (`apply` 837, C4 line 829). No timeout is left.
  - Cost compared with C4's full run (same file plus `ledger.rs`): 46 min plus 18 min of re-runs then, 40 + 4 min now for `objects.rs` alone; the loop mutants that each cost a full timeout are gone.
- **Independent review** (read-only, on the diff): nothing high or medium. It checked the proof of §2 step by step against `derive`'s inputs and found no derived step outside it, and confirmed that n is taken after the new object is pushed and that every error propagates. Three lows:

| # | Finding | Done |
|---|---|---|
| 1 | R3's "never holds a half-derived state" holds only for the failing call; the `Ledger` value stays usable after `Replay` (as for every `apply` error) | R3 reworded to say so; atomic `apply` stays out of scope |
| 2 | No test drives the error path inside the fold | By design: only a fault reaches it; proven by the mutation run (R6) |
| 3 | §1 said `derive(&had)?; Ok(())`; the code returns `derive(&had)` | §1 corrected |

# C3 — Design

How the requirements are met. Approved with the requirements (Y22).

## Layout
- `core/src/objects.rs` → `phrone_core::objects`: object kinds, states, the lifecycle tables, link types, the event vocabulary of decision 043, and the fold.
- `core/src/ledger.rs` → `phrone_core::ledger`: `Ledger`, the typed layer over `Store` (validate, append, derive, replay).
- The core keeps its **own** lifecycle tables. `tests/models/mod.rs` stays the independent reference; a test compares the two tables row by row.
- Harness: `harness/src/gen.rs` (derivation in the model, generator switch), `harness/src/sut.rs` (`objects()`), `harness/src/core_sut.rs` (real translation), `tests/properties/*.rs`, scenario steps for S10.

## Public API (sketch)
```rust
// phrone_core::objects
pub enum ObjectKind { Decision, Question, Wording, Fact, Link }
pub enum LinkType { SameAs, PartOf, Answers, Raises, Assumes, Supersedes, Reverses, Follows }
pub struct ObjectView {
    pub id: String, pub kind: ObjectKind, pub state: &'static str,
    pub in_use: bool, pub confirmed_at: Option<u64>,     // sequence number of the confirming event
    pub link: Option<(LinkType, String, String)>,        // type, from, to
}

// phrone_core::ledger
pub struct Ledger { /* Store + folded state */ }
pub enum Write {                                          // one variant per event kind of requirements §3
    DecisionProposed { content: serde_json::Value, origin: String },
    DecisionConfirmed { id: String },
    // … one per row of the table; creations return the new id
    LinkProposed { link_type: LinkType, from: String, to: String, basis_quote: Option<String> },
}
pub struct Written { pub seq: u64, pub object_id: String }
pub enum LedgerError { Refused(String), Store(StoreError), Replay { seq: u64, reason: String } }
impl Ledger {
    pub fn open(store: Store) -> Result<Ledger, LedgerError>;                 // replay (R9, R11)
    pub fn write(&mut self, w: Write, actor: serde_json::Value, provenance: &str) -> Result<Written, LedgerError>;
    pub fn objects(&self) -> Vec<ObjectView>;                                 // creation order (R12)
    pub fn object(&self, id: &str) -> Option<ObjectView>;
    pub fn evidence(&self) -> Vec<String>;                                    // ids of active decisions (R13)
    pub fn recall(&self, question: &str) -> Option<String>;                   // the active answer, if any (R13)
    pub fn state_digest(&self) -> [u8; 32];                                   // over objects and states (R10)
    pub fn store(&self) -> &Store;
}
```

## How a write goes
1. Check the event against the folded state (R3–R8). A refused write appends nothing.
2. Append it through the store: `append_content` when the kind carries content, `append` otherwise; `forget` for the two forgotten kinds.
3. Apply it to the folded state, then derive (§5 of the requirements) until nothing changes.

Replay is the same three steps without the append: read each stored event, check it, apply it, derive. So a state can only be reached through the same checks, whether events arrive now or are read back.

## Failure modes
- A crash between append and fold: the fold lives in memory only; the next `open` replays.
- A stored event that the rules refuse (tampering, or a file written by a newer version): `open` fails and names the event (R11).
- Core and reference tables drifting apart: the row-by-row comparison test.
- Derivation that never settles: each derived step moves an object forward in a finite machine, and the only way back (Question #6) is caused by an event, so one pass over the affected objects is enough; a test feeds the fold long random sequences and checks it settles.

## Tests that would prove it
- R3–R8: one accepted and one refused case per rule, per object kind.
- R5–R7: the reference model's guard cases (`harness/src/gen.rs`), mirrored against the core.
- §5: each derived step, its trigger, and the readings marked [Y22.5].
- R9–R11: incremental equals replay on generated sequences; a hand-damaged log is refused.
- R13 and S10.
- R14–R17: the property tests of `tests/properties/`, with the model deriving.

## What changes under `tests/` (owner trailer at merge)
- `tests/properties/generator.rs`: the tests that fire derived steps directly (T4b tests for Fact #6 / #7 and Decision #4 only from C4 on; in C3 the ones for Question #5 / #6, Wording #2, Link #4 / #5 where present), and the fixed-seed coverage test.
- `tests/properties/invariants.rs`: the model-agreement test loses `#[ignore]` and compares states.
- `tests/scenarios/S10-…scenario`: `Status: active` (protected path).

## Y23 round (requirements §8d, decision 046)
- **Core table:** `DECISION_ROWS` gains `(8, "Proposed", "Deleted")` and `(8, "Rejected", "Deleted")`.
- **Forget from Deleted:** the lifecycle check lets `decision.forgotten` through on a Deleted decision whose `forgotten` flag is false; the state stays Deleted. Every other kind on Deleted is refused as before, and so is a forget when the flag is true. The forget path (key, link quotes, Link #5, R2b, R9b) is the existing one.
- **Partners:** the R8 check gains the R19 conditions. The cycle check follows the `into` of Merged questions, so the fold keeps that partner on the object (a new field, filled by `question.merged`).
- **Recall:** `recall` returns `None` for a Rejected or Merged question before it looks for an answer.
- **Model (`harness/src/gen.rs`):** the merge target is kept per Merged question; `partner()` skips ineligible partners (R21); `guard_partner` refuses when none is eligible.
- **Adapter (`harness/src/core_sut.rs`):** the same eligible choice. A fallback names the most recent object of the kind when the model refused only for want of an eligible partner. The adapter records the merges it wrote, so it does not need a new ledger accessor.
- **Tests that would prove it:**
  - R18: each start state; the excluded and retracted paths, with their links' states and quotes; a second forget refused; replay of the same; R2b and R9b on a forget from Proposed and from an excluded decision.
  - R19: each refused partner and an allowed chain.
  - R20: a rejected question and a merged one.
  - R18m: the table comparison.
  - R21: model agreement and coverage.
- **What changes under `tests/` (owner trailer at merge, approved with Y23 A):** `tests/models/mod.rs` gains the two rows. A test that asserted a refusal which §8d now accepts is changed, never deleted, and listed in the results below.

## Results (2026-11-22)
- **Tests first:** the test author wrote the core tests R1–R13 and the harness tests R14–R17 from the approved spec, then tests for the readings in §8b; nothing compiled against the missing API until the implementation (commits f4fe402, df8936b).
- **Green:** the implementer (separate agent) made every test pass without changing a test (commits 6dc9a54, 8e2cd7f). One core bug found by I6 on the way (the quote of a link to an already-forgotten end survived), fixed with a unit test shown failing first.
- **Independent review** (read-only, separate reviewer, 8e2cd7f): no place where the code contradicts the approved spec. Findings and what was done:

| # | Finding | Done |
|---|---|---|
| 1 | A decision that is excluded, retracted, rejected or only proposed can never be forgotten (the machine allows #8 only from Active, Needs review, Superseded) | Owner decision: Y23 |
| 2 | `Ledger::open` did not verify the chain; a byte edit that keeps R3–R8 replayed as trusted | R11b; 3 tests red first; fixed (c34b168) |
| 3 | The crash-recovery write in `open` had no test, and forget follow-ups were recorded as the engine's | R9b, R2b; 3 tests red first; fixed (c34b168) |
| 4 | The model-agreement test only fed events the model accepts; core and model share much logic | R16b: agreement on refused events too (passes, shown non-vacuous). The independent check of the rules is the core tests. |
| 5, 6, 8 | No content accessor; three delete levels look alike; a store failure after a write's own event | Stated as limits (spec 8c) |
| 7 | What a named partner may be (a rejected decision, a rejected question, a merge cycle; recall of a rejected question) | Owner decision: Y23 |

- **Mutation testing** (`core/src/objects.rs`, `core/src/ledger.rs`, core tests):
  - Run 1 (machine loaded): 254 mutants, 202 caught, 29 unviable, 12 timeouts, 11 missed. The test author added `core/tests/ledger_pins.rs` for the behaviours behind them (recall of a non-question, id prefix on replay, actor table against the reference machines, R7 scope, forgotten wording).
  - Run 2 (alone, timeout 180 s): 254 mutants, 211 caught, 29 unviable, 8 timeouts, 6 missed. All 6 are equivalent:
    - `LinkType::allows` `||`→`&&` and `check_link` `||`→`&&` (the "end is a link" check exists in both; either one alone refuses);
    - `Ledger::recall` guard → `true` (an `answers` link can only point to a question, so a non-question has no active answer anyway);
    - `check_link` `tx < td` → `<=` (two distinct objects never share a confirmation seq: each event confirms one object);
    - `Fold::apply` `human && is_in_use` → `||` (no creation step is human into a not-in-use state or non-human into an in-use state);
    - `Fold::apply` `kind == Link && has_content` → `||` (`has_quote` is read only for links).
  - The 8 timeouts make derivation or the cycle search loop forever; the tests catch them by timing out.
- **Tests:** 616 pass across 35 targets, 14 pending (`cargo test --workspace`).

## Results of the Y23 and Y24 rounds (2026-11-23)
- **Tests first:** Y23 failing tests 4e070a2, implementation 5a87f5d, review pins 4fa7c36; Y24 failing tests ec0c2b0 (setups corrected in ee80a8a), implementation 0fccb7f, review fixes e6e2115. Changed assertions are listed in those commits (owner trailer at merge).
- **Independent reviews:** Y23 round in requirements §8d ("After the review of the round"; finding 1 became Y24); Y24 round in §8e (findings 1 and 2: cycle-attempt tests renamed for the rule that refuses them, the unreachable cycle filter stated).
- **Mutation testing, full run** (`core/src/objects.rs`, `core/src/ledger.rs`, whole workspace, timeout 180 s, then each timeout again on its own): 276 mutants, 231 caught, 29 unviable, 8 timeouts, 8 missed.
  - **Why the first pass showed 19 timeouts:** the whole-workspace suite takes longer than 180 s (`tests/properties/invariants.rs` alone takes about 150 s: `i6_forgotten_means_gone` 140 s, `i1_chain_integrity_after_every_event` 90 s, the same on main). A mutant that no fast test catches therefore times out at 180 s whether or not it loops. cargo-mutants' baseline measured only the core package (about 15 s), which hid this. The 16 that timed out twice were run again with `--timeout 900`: 8 missed, 8 timeouts.
  - **The 8 timeouts loop forever** (still running at 900 s): `Fold::reaches` `&&`→`||` ×2 (the cycle search never ends) and `Fold::derive` lines 746, 771 (guard → true), 772 (guard → true, delete `!`), 775, 780 (derivation reports a change on every pass, or flips a question between Open and Answered).
  - **The 8 missed are equivalent:**
    - `LinkType::allows` `||`→`&&` and `check_link` `||`→`&&`: the "end is a link" check exists in both; either one alone refuses.
    - `check_link` `tx < td` → `<=`: two distinct objects never share a confirmation seq.
    - `Fold::apply` `human && is_in_use` → `||`: the only human creation (Fact #2) lands in an in-use state; every other creation is Phrone's into a state not in use.
    - `Fold::apply` `kind == Link && has_content` → `||`: `has_quote` is read only for objects with a `link`.
    - `step_target` guard `o.state == "Deleted"` → `true`: decision 046 sends every forget to Deleted, so the guard only names the case.
    - `Fold::merges_lead_to` → `false`, and `Fold::apply` `== "question.merged"` → `!=`: `merged_into` is read only by the merge-cycle guard, which R22 makes unreachable (§8e "Consequence"). Under the second mutant a question's `merged_into` could hold a wording id (from `asked_again`), which never equals a question id.
  - **For C4 (decision 047):** the focused test set must still include `invariants`; its two slow tests set the timeout. Either a timeout above their run time, or a lower case count for them during mutation runs, has to be fixed in C4's design.

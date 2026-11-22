# T9 — Design

## Layout
- `harness/src/owner.rs` → `phrone_harness::owner` (declared in `harness/src/lib.rs`).
- Tests are `[[test]]` targets of `phrone-harness`, registered in `harness/Cargo.toml`:

| Target | File | Covers |
|---|---|---|
| `owner_policy` | `tests/owner/policy.rs` | R1, R8, R10 (pure functions, exact values) |
| `owner_plan` | `tests/owner/plan.rs` | R3–R5 |
| `owner_run` | `tests/owner/run.rs` | R2, R6, R7, R9, R11–R15 (reference target, negative controls, seeded runs) |
| `owner_pending` | `tests/owner/pending.rs` | R16 |

- Seeds: `#[path = "../properties/support/mod.rs"] mod support;` gives `support::seed()` (fixed by default; `PHRONE_PROPTEST_RANDOM=1` or `PHRONE_PROPTEST_SEED=<u64>` by hand). Plain loops over seeds; `proptest` is available but not required.
- Pending tests follow `tests/sim/daemon.rs`: a helper `fn pending(blocker: &str, what: &str) -> !` that panics, and `#[ignore = "pending(<blocker>)"]` on each test.

## Public API
```rust
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Judgement { Correct, PartlyRight, Wrong }

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Action { Accept, Edit, Reject, Skip }

pub fn decide(judgement: Judgement, low_value: bool) -> Action;                 // R1

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanConfig {
    pub weeks: usize,             // 8
    pub sessions_per_week: usize, // 5
    pub items_per_session: usize, // 8
    pub asks_per_session: usize,  // 2
    pub categories: Vec<String>,  // process, api, storage
    pub correct_pct: u8,          // 80
    pub partly_pct: u8,           // 10 (the rest is wrong)
    pub low_value_pct: u8,        // 10
    pub repeat_pct: u8,           // 50
}
impl Default for PlanConfig { /* the values above */ }

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item { pub id: String, pub category: String, pub question: String }
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ask { pub id: String, pub wording: String }
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Session { pub id: String, pub items: Vec<Item>, pub asks: Vec<Ask> }
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Week { pub n: usize, pub sessions: Vec<Session> }

/// What only the simulated owner knows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Gold {
    pub judgement: BTreeMap<String, Judgement>, // item id → judgement (every item)
    pub low_value: BTreeSet<String>,            // item ids
    pub repeats: BTreeMap<String, String>,      // ask id → the item id it repeats
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan { pub weeks: Vec<Week>, pub gold: Gold }

pub fn plan(seed: u64, cfg: &PlanConfig) -> Plan;                               // R3–R5

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueueItem { pub item: String, pub audit: bool }

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EngineEvent {
    AutoConfirmed { item: String, category: String },
    Earned { category: String },
    Revoked { category: String },
    LearningUpdated { loop_no: u8, inputs: Vec<String> },
}

pub trait OwnerTarget {                                                         // R6
    fn ask(&mut self, ask: &Ask) -> Option<String>;
    fn recall_answer(&mut self, ask: &str, accepted: bool);
    fn capture(&mut self, session: &Session);
    fn queue(&mut self) -> Vec<QueueItem>;
    fn review(&mut self, item: &str, action: Action);
    fn events(&self) -> Vec<EngineEvent>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Entry {
    Asked { week: usize, ask: String, recalled: Option<String>, accepted: bool },
    Reviewed { week: usize, item: String, action: Action, audit: bool },
    Engine(EngineEvent),
}
pub type Timeline = Vec<Entry>;

pub fn run(target: &mut dyn OwnerTarget, plan: &Plan) -> Result<Timeline, String>; // R7

pub fn unlock_rule(accepted: u64, edited_or_rejected: u64) -> bool;             // R8
pub fn check_l5(plan: &Plan, timeline: &[Entry]) -> Result<(), String>;         // R9
pub fn check_audit_rate(timeline: &[Entry]) -> Result<(), String>;              // R10
pub fn check_i9(timeline: &[Entry]) -> Result<(), String>;                      // R11

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WeekMetrics {
    pub week: usize, pub repeats: usize, pub caught: usize,
    pub recalls: usize, pub wrong_recalls: usize, pub reviewed: usize,
}
pub fn metrics(plan: &Plan, timeline: &[Entry]) -> Vec<WeekMetrics>;            // R12
pub fn catch_rate(weeks: &[WeekMetrics]) -> Option<f64>;
pub fn wrong_recall_share(weeks: &[WeekMetrics]) -> Option<f64>;

pub struct RefTarget { /* private */ }                                          // R13
impl RefTarget { pub fn new(seed: u64) -> RefTarget; }
impl OwnerTarget for RefTarget { /* … */ }
```

## Notes on the implementation
- **Unlock rule:** the sum is taken in log space (`ln term_0 = n·ln 0.95`, each next term adds `ln((n − i + 1) / i) + ln(0.05 / 0.95)`, combined with log-sum-exp), so it neither underflows nor overflows for large counts. `f64::ln_gamma` is not stable, so it is not used.
- **Audit rate:** both tails come from the same log-space binomial terms.
- **Independence:** `RefTarget` decides unlocking from the table in R8 (r = 0..=10; above 10 it stays locked or revokes). It never calls `unlock_rule`. A bug in one is caught by the other (the T4 review found the same risk in the lifecycle oracle).
- **Checks take the plan and the timeline only.** They never ask the target, so a target cannot answer a check in its own favour. The timeline holds what the runner itself saw (`Asked`, `Reviewed`) and the engine's own events in the order they appeared.

## Failure modes and how they are handled
- A buggy check that accepts everything: R14 negative controls reject broken timelines for every rule.
- A target that hides or rewrites events: `run` fails when `events()` is not append-only.
- A reference target that agrees with the check because both share one function: kept independent (above).
- A metric with nothing to measure: `None`, shown as "not measured", never as a pass.
- Synthetic recall is perfect by construction (the wording carries the question). It says nothing about real recall quality; that is K1.

## Tests that prove it
See the table under Layout. Results, review findings and mutation testing are added below after the round.

## After the test author's first hand-back (before any implementation)
The author wrote 230 tests from the spec (223 failing at the stub, 7 pending) and reported 13 unclear points. The spec was corrected; the author then updated the tests. Nothing was implemented in between.
- R2: a recall naming something outside the plan is dismissed.
- R4: asks are numbered from 1 inside their session.
- R7: `queue` is called once per week, also in a week without sessions; `Reviewed.week` is the week being answered; `run` needs a fresh target.
- R8: counts saturate; the `a + r ≥ 50` condition never decides alone (kept from decision 032).
- R9: a skip settles nothing. The first draft counted a skipped item as reviewed, which would forbid a queue that shows a skipped item again; nothing approved says that.
- R10: `N = 0` passes only with `A = 0`; `A > N` is always an error.
- R11: an auto-confirmed item is a valid input only once audited with an action other than `Skip`; empty inputs pass; loop number and input kind are not tied.
- R12: `metrics` trusts the timeline's own fields and ignores entries outside the plan's weeks.
- R13: the model covers up to 10 edits and rejects per category; event order inside one review; a skipped audit emits no learning update; `ask` emits no event.

## Results
- **Red first:** 240 tests failed at the stub (`not implemented: T9 stub`), none passed, 7 pending were listed. Checked by the implementer's own run, not only from the author's report.
- **Green:** the first implementation passed all 240. No test was changed to make it pass.

## Mutation testing (`harness/src/owner.rs`, against the three owner test targets)
193 mutants: 176 caught, 3 caught by timeout, 7 unviable, 7 missed.
- **Killed by a new test** (`r7_a_queue_entry_known_only_to_the_gold_labels_is_an_error`, added by the implementer): the guard in `run` that an id with a gold label must also be an item of a session.
- **Explained survivors (6):**
  - `unlock_rule`, `a + r < 50` → `<=` and `==`: the condition never decides alone (R8), as the test author predicted.
  - `unlock_rule`, shortcut `19·r > a` → `>=` and `19 + r > a`: the shortcut only skips the sum where the sum would say "locked" anyway, so moving it changes speed, not results.
  - `check_audit_rate`, both `< tail` → `<=`: the two sides are floating-point values that are never exactly equal.
- **Timeouts (3):** two mutants that never leave the loop in `binomial_ln_terms`, and `19·r > a` → `==`, which makes the huge-count tests run for ever.

## Independent review (read-only, separate reviewer)
The reviewer found no place where `owner.rs` differs from R1–R13 as written and no numerical error (unlock rule and audit rate checked against exact arithmetic; 100,000 mutated timelines against its own oracles; 12,000 reference runs). Its findings were in the spec, in one check and in test gaps. All confirmed findings are fixed test-first: the test author changes or adds the tests, they fail, then the code changes.

| # | Finding | Fix |
|---|---|---|
| 1 | The owner accepted a recall of an auto-confirm that the gold labels call wrong, so wrong "already decided" was invisible. | R2 gains the "right" condition; `caught` needs the owner's accept (R12). |
| 2 | R9 lets a skipped audit come back, but the audit-rate check counted entries. | R10 counts distinct items. |
| 3 | An engine could learn from its own recall prompt inside `ask`; `check_i9` accepted it. | R7: events of `ask` come before the `Asked` entry. |
| 4 | The default plan could never unlock (54 items per category, 58 needed), so L5 checks on it proved nothing. | 8 items per session; R15 asserts a real `Earned`. |
| 5 | I5 can be read as "auto-confirms of a revoked window are no longer active". | Not decided here: Y18 (3). |
| 6 | Gaps: no pinned failed-audit revoke; stale target on an empty plan; out-of-plan week still confirms; exact boundaries beyond r = 14 and N = 1000. | Tests added (R8, R10 tables extended, R14 end-to-end run). |
| 7 | A hand-built plan that repeats an id makes the reference target emit a timeline its own check rejects. | `run` rejects a plan with repeated ids (R7). |
| 8 | A comment overclaimed; `check_i9` alone accepted an "audit" before the auto-confirm; layout differs from harness §1. | Comment fixed; R11 tightened; layout asked in Y19 (5). |

**Tests changed after they were committed.** Findings 1, 2, 3 and 4 change expectations in tests that were already committed on this branch (for example the test that pinned "accept the recall of a wrong item"). The guard counts a removed assertion line in any commit, so this merge needs the owner's trailer (Y20). The changes were made by the test author, not by the implementer.

## After the review fixes
- **Red first:** the test author changed or added tests for findings 1–4, 7 and 8; exactly 23 failed against the unchanged code (the implementer's own run), each for the reason of its finding. The gap tests of finding 6 passed at once, as expected.
- **Green:** after the code change 269 tests pass and 7 are pending. No test was changed by the implementer.
- **Committed assertions that changed** (commit 77767e7, by the test author; the guard reports R3 for `tests/owner/plan.rs` and `tests/owner/run.rs`):
  - `r3_default_plan_has_eight_weeks_of_five_sessions` and `r5_defaults_match_the_spec`: 4 → 8 items per session.
  - `r2_an_item_unconfirmed_only_later_is_accepted_now_and_dismissed_later`, renamed `r2_a_wrong_auto_confirm_is_dismissed_before_and_after_its_audit`: the recall of a wrong auto-confirm is dismissed, not accepted.
  - `r12_metrics_read_the_timeline_as_it_is`: `caught` 1 → 0 for a recall the owner dismissed.
  - `r7_the_timeline_holds_every_owner_action_and_engine_event_in_order`: the events of `ask` move before the `Asked` entry.
  - helper `reference_run` (four `r15_*` tests): "no wrong recalls, catch rate 1" now only for plans of `Correct` items; a per-recall R2 check was added.
- **Mutation testing, second run** (after the fixes): 200 mutants, 183 caught, 3 caught by timeout, 8 unviable, 6 missed. The 6 are the same explained survivors as in the first run; every mutant in the new code is caught.
- **Second pass by the reviewer over the fixes:** asked for on 2026-11-22 06:38; the report arrived the same day, after the 13:53 backlog entry. See the next section. (An earlier version of this line guessed that the reviewer was waiting on a permission prompt. The reviewer says it was not. The guess was the implementer's and it was wrong.)

## Second review pass (same reviewer, read-only, over the fixes at c8b2274)
**Verdict:** all eight findings of the first pass are closed; nothing of medium or higher severity. The reviewer checked this by execution, not by reading only:
- each fix reverted in turn makes named tests fail; the union is exactly the 23 tests that were red before the fixes;
- its own runner, written from R7, against `run` on 2,500 chaotic targets and odd plans: 1,580 identical timelines, 920 refused by both, no divergence;
- its own oracles for `check_l5`, `check_i9`, `check_audit_rate` and `metrics`, updated to the corrected spec: 100,000 mutated reference timelines and 1,580 chaotic ones, no divergence;
- the branch's test files in a scratch crate: 269 passed, 7 ignored.

It did not run cargo in the repository, so the gates and the mutation runs are the implementer's.

**New findings (all low):**

| # | Finding | What is done |
|---|---|---|
| 1 | `r15_the_reference_target_passes_every_check_on_every_config_and_seed` asserts that the default config never earns, on every seed. R5 says "practically never", and seed 96598 earns (`storage`). The fixed seeds are not affected, so CI is not. Reproduced by the implementer. | R5 now states the number and the seed. The test changes a committed assertion and makes it weaker for one config, so it is the owner's call: Y20 (3). Not changed here. |
| 2 | R2 "an item without a gold judgement is not right" had no test: treating a missing judgement as right passed all 269 tests. The code is correct. | Test added by the test author; shown to fail against that change. |
| 3 | An id shared by an item and an ask fools `check_i9` (an unaudited auto-confirm passes as a recalled ask). Hand-built plans only. | R7: `run` refuses such a plan. Test first, then code. R11 states what the check alone still cannot see. |
| 4 | Fix 3 moved one boundary of R9 rule 7: a revoke emitted inside the `ask` call after the failing review is now accepted. No harm found: nothing can be auto-confirmed in between. | R9 now says which calls are "in time" and why. Pinned by tests. |
| 5 | `check_audit_rate`, run alone, counts audit marks on items that were never auto-confirmed. Unchanged by the fixes; `check_l5` rejects such a timeline. | Stated as a limit in R10 and pinned by a test. No code change: the existing tests pin the current counting. |
| 6 | Process: three spec sentences (R2 no gold judgement, R5 "practically never", R7 "not checked") were written in the code commit 57206fa, after the tests. Findings 1 and 2 follow from that. R5 said "107 items per category"; it is 107, 107 and 106. | R5 corrected. From here on a spec sentence goes to the test author before the code that relies on it; that is what this round does. |

## After the second review pass
- **Tests first:** the test author added 17 tests to `tests/owner/run.rs` and changed none (551 lines added, 0 removed; checked with `git diff --numstat` by the implementer). Against the unchanged code exactly 3 failed, the three for the new R7 rule, each with "run accepted a plan that uses one id for an item and for an ask". The other 14 passed at once, because the code already did what the new sentences say.
- **The 14 can fail:** three temporary wrong changes, one per area, each made the matching new test fail; the source file was restored and compared byte for byte afterwards.
  - a missing gold judgement counts as right → `r2_a_recall_of_a_confirmed_item_without_a_gold_judgement_is_dismissed` fails;
  - the events of `ask` are recorded after the `Asked` entry → `r9_a_revoke_emitted_inside_the_next_ask_is_in_time` fails;
  - the audit rate counts only audits of auto-confirmed items → `r10_stated_limit_audit_marks_on_items_never_auto_confirmed_satisfy_the_rate_check_alone` fails.
- **Spec made exact after the test author's questions** (commit 59d5988): R9 "in time" means any later `ask`, `capture` or `queue` call before the next owner entry, not only the next call; R2 says why "no gold judgement" and "edited" never meet in a run; R7 says session ids are not checked at all.
- **Code:** `run` refuses a plan that uses one id for an item and for an ask (6 lines, commit 415d8c5). No other code changed.
- **Green:** 286 tests pass (35 policy, 35 plan, 216 run) and 7 are pending. No test was changed by the implementer.
- **Mutation testing, third run:** 200 mutants, 183 caught, 3 caught by timeout, 8 unviable, 6 missed. The 6 are the same explained survivors as before. cargo-mutants made no mutant for the new guard, so its proof is the red-first run above.
- **Gates at 415d8c5** (`scripts/ci.sh`, 2026-11-22 14:53 to 15:25):
  - PASS: fmt, clippy, test, coverage.
  - FAIL deny: the sandbox refuses github.com (403), so the advisory list cannot be fetched (Y20).
  - FAIL guard: 2 violations, both R3 in commit 77767e7 (`tests/owner/plan.rs`, `tests/owner/run.rs`); 13 commits checked, and the four commits of this round add none (Y20).
  - FAIL harness: 81 of 83 cases pass; the two that fail (1 and 5) are the nested runs that need the deny gate.
- **Still open:** second-pass finding 1 (the test that asserts "never" for every seed) waits for the owner in Y20 (3).
- **Not done:** no third independent read of this round's changes (6 code lines and 17 added tests). They rest on the red-first run, the three temporary wrong changes and the third mutation run.

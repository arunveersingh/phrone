# C4 — Design

How the requirements are met. Draft, 2026-11-23; written with the recommended answers to Q1–Q4 (requirements §9). Tier 1.

## Modules and interfaces
- `core/src/objects.rs` (the fold): gains the propagation, the flag store and the C4 derived steps. If the file grows past about 1000 lines, the BFS and the flag type move to a new `core/src/propagate.rs` (`pub(crate)`), called only from `Fold`; the mutation commands below then include it.
- `core/src/ledger.rs`: `Write::DecisionReconfirmed` and `Write::FactRemoved` are accepted (they already exist); `Ledger::flags()`; `state_digest` covers flags.
- Harness: `harness/src/gen.rs` (model and `events_c4`), `harness/src/core_sut.rs` (`flags()`), `harness/src/steps.rs` (S6, S7), `tests/properties/*.rs`, `core/tests/*`.

```rust
// phrone_core::objects
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Flag {
    pub decision: String,     // the flagged decision (target_id)
    pub cause: String,        // the changed decision or fact (cause_id)
    pub seq: u64,             // sequence number of the change
    pub path: Vec<String>,    // decision ids from `decision` down to `cause`, both ends included
}

// phrone_core::ledger
impl Ledger {
    pub fn flags(&self) -> Vec<Flag>;   // R14: by flagged decision's creation order, then seq
}
```

## How an event goes (fold)
`Fold::apply(e, seq)` keeps its shape; the C4 parts are steps 2–4:
1. Apply the step to its object (as C3).
2. **Clear (R7, R8).** If the step is Decision #5, #6, #7 or #8 (Q3 C), remove every flag whose `decision` is this object.
3. **Propagate (R1–R5).** If the step is a change (§1 of the requirements; Q4 A: a forget on an already Deleted decision is not), run the BFS from `x = e.object_id` over the confirmed `assumes` links as they are now (before derivation):
   - build the reverse adjacency `to → [(link creation index, from)]` in one pass over links (`O(|E|)`), sorted by creation index;
   - BFS from `x`, `seen` set, `parent` map; each object and link visited once (`O(|V|+|E|)`);
   - for every reached decision that is active, insert `Flag { decision, cause: x, seq, path }` unless (decision, cause) is already present (R4). The path follows `parent` from the decision to `x`.
4. **Derive** until nothing changes (C3 §5 plus):
   - Decision #4: an Active decision that has a flag → Needs review (R6);
   - Fact #6 / #7 (Q2 B): before step 1 the fold records, for every Current fact, whether it had an active dependent (`had`). In the derive loop: Current fact with `had` and no active dependent now → Unused; Unused fact with an active dependent → Current. "Active dependent" = an active decision with a confirmed `assumes` link to the fact. The `had` set is taken once per event, so the loop still settles: each pass only moves objects forward, and Unused → Current needs a dependent, which derivation never removes.

`Fold::check` loses `C4_KINDS`; the lifecycle table already has rows #5 NeedsReview → Active and #8 Unused → Withdrawn, so `step_target` refuses every other state with no new code. Decision #4 and Fact #6 / #7 have no event kind, so `check` refuses them as today.

## Data (tables / events touched)
- No new event kind is written (Q1 A). Events newly accepted: `decision.reconfirmed` (transition 5), `fact.removed` (transition 8). Store schema unchanged.
- Fold state gains `flags: BTreeMap<(String, String), Flag>` and, per event, the `had` set (not kept).
- `state_digest` rows gain a second array of flags `[decision, cause, seq, path]` (R13). Digest values change; no test pins a value (checked: only comparisons).

## Failure modes and how they are handled
- **A path through a decision that is not active** (excluded or retracted; its links stay Confirmed): the BFS walks it; only the flagged end is filtered (R2). Pinned by a core test.
- **Derivation that never settles:** the Fact #6 / #7 rule cannot flip back and forth within one event (above). The existing settle test (long random sequences) runs with `events_c4`.
- **Replay of a damaged log** with `decision.reconfirmed` on an Active decision, or `fact.removed` on a Current fact: refused by the lifecycle check, naming the event (C3 R11).
- **Order inside an event:** clear, then propagate, then derive. A decision that is itself flagged and then superseded loses its own flag, and its dependents get a new one. A test pins this order.
- **Cost:** one BFS per change, linear in objects plus links. S20's budgets are not touched in C4. The deepest chain tested is 2,000 (`r3_deep_chain_and_wide_fan_in`). Known limit (review finding 2): every flag stores its full path, so a chain of depth n stores about n²/2 ids (a 2,000 chain: about 2 M; a 10k chain: about 50 M, too much). Real decision chains are short; if one ever is not, store each flag's parent link and rebuild the path on read (follow-up item C4b).

## Model (`harness/src/gen.rs`)
- `DERIVED_C3` becomes `DERIVED` with (Decision, 4), (Fact, 6), (Fact, 7) added; `C4_STEPS` is removed or reduced to the two event steps.
- `flags: BTreeMap<ObjectId, BTreeSet<ObjectId>>` (decision → causes). `apply`: clear on #5–#8 of a decision, then `flag_bfs` at a change (as today), then `derive()` with Decision #4 and the Fact #6 / #7 rule above.
- `flagged()` keeps its signature: decisions with a non-empty cause set.
- `is_change`: Decision 6..=8, Fact 5 | 9 (Fact #8 removed, conflict 6). The model has no "Deleted → Deleted" forget (C3 R18m reading), so Q4 does not reach it.
- `events_c4(max_len)` = `build(raw, Switch::C4)`: C3 kinds, every non-derived step. `pick` keeps `RARE_FORGET`. If the fixed-seed coverage misses Decision #5 or Fact #8, the generator gets a weight toward confirming `assumes` links and the changes that flag; any weight is stated in this file with its measured effect.

## Adapter (`harness/src/core_sut.rs`)
- `flags()`: map `Ledger::flags()` decisions back through `ids` (index of the core id) into a `BTreeSet<ObjectId>`.
- Translation is already in place for #5 and #8.

## Tests that prove it (test name → requirement)
Separate test author, from this spec only. Core tests in a new `core/tests/ledger_c4.rs` (the test author's file; planned as `ledger_propagate.rs`) unless stated; some names below differ slightly in that file:
- `r1_fact_revised_flags_direct_and_transitive` → R1, R2 (S6 shape at the core level)
- `r1_flags_over_links_before_derivation_supersede` and `…_forget` → R1 (§8b point 1 in the core)
- `r2_follows_never_flags`, `r2_proposed_rejected_history_contentgone_assumes_never_flag`, `r2_other_link_types_never_flag` → R2
- `r2_path_through_excluded_decision_flags_active_above` → R2 consequence (core only)
- `r3_bfs_visits_each_link_once` (counting through a test hook is not allowed; instead: a 2,000-deep chain and a wide fan-in finish and flag exactly the expected set) → R3
- `r4_same_cause_twice_one_flag`, `r4_two_causes_two_flags` → R4
- `r5_path_is_a_confirmed_chain_and_stable_on_replay` → R5, R12
- `r6_active_to_needs_review_in_the_same_event`, `r6_needs_review_stays_and_gains_a_flag`, `r6_decision_4_is_not_an_event` → R6
- `r7_reconfirm_from_needs_review_clears_all_flags`, `r7_reconfirm_refused_elsewhere_and_by_engine`, `r7_reconfirm_flags_nothing_and_keeps_confirmed_at` → R7
- `r8_supersede_reverse_delete_clear_own_flags` → R8 (Q3)
- `r9_fact_unused_only_after_last_dependent_leaves`, `r9_never_unused_while_an_active_decision_assumes`, `r9_unused_back_to_current`, `r9_hand_added_fact_stays_current`, `r9_fact_6_7_flag_nothing` → R9 (Q2; the backlog note)
- `r10_fact_removed_from_unused_only` → R10
- `r11_review_kinds_refused_on_write_and_replay` → R11 (Q1)
- `ledger_replay.rs`: incremental == replay for flags (existing proptests with the new draws) → R12, R13
- `q4_forget_of_excluded_decision_flags_nothing` → Q4 A
- Harness and properties: `i7_flags_come_only_from_confirmed_assumes` (rewritten per event) → R15; `model_agreement_flags_agree_with_model`, `model_agreement_real_replay_agrees_with_model`, `r16b_…` → R16, R19; `r14/r21` coverage → R17, R20; `CoreSut::flags` unit test → R18; S6, S7 → R21.

## Mutation runs (decisions 047, 048 B)
Core baseline: the `phrone-core` package tests take about 15 s (C3 design), so the first pass uses 3 × 15 = 45 s, raised to the 60 s minimum. Re-measure the baseline at the first run (cargo-mutants prints it) and write the measured value and timeout here. One job at a time while other work runs; `-j` only when the machine is otherwise idle.

**Each round** (first build, review fixes, owner-answer rounds), from the round's base commit:
```sh
git diff <round-base>..HEAD -- core/src/objects.rs core/src/ledger.rs core/src/propagate.rs > "$SCRATCH/round.diff"
# 1. the package that holds the mutated code
cargo mutants --in-diff "$SCRATCH/round.diff" --test-package phrone-core --timeout 60
# 2. only survivors and timeouts, against the property tests that drive the core through the seam
cargo mutants --in-diff "$SCRATCH/round.diff" --iterate --test-workspace=true --timeout 900
```
**Once before the merge** (full run of every changed core module):
```sh
cargo mutants -f core/src/objects.rs -f core/src/ledger.rs [-f core/src/propagate.rs] --test-package phrone-core --timeout 60
cargo mutants -f core/src/objects.rs -f core/src/ledger.rs [-f core/src/propagate.rs] --iterate --test-workspace=true --timeout 900
```
- Every timeout of step 2 is run again on its own before it counts as caught (047 point 4).
- Every survivor is caught by a new test (test author, test first) or explained below as equivalent.
- Mutants of C3 code already explained in `specs/C3/design.md` keep their explanation unless C4's change touches the line.

## Results (2026-11-23)
- **Tests first:** failing tests by the test author (83750a0); one test corrected after the implementer showed it contradicted R9 (5f64fd7: the fact is Unused after the exclusion, so it is withdrawn, not revised). Implementation by a separate implementer (f3e6beb), no test changed.
- **Independent review** (read-only): nothing high; the code matches R1–R14 on every path traced. Findings and what was done:

| # | Finding | Done |
|---|---|---|
| 1 | Excluded and retracted decisions are never drawn by the property tests (`CoreSut` maps Decision #8 to forget); the hand-written core tests pin them | Known limit; follow-up C4c (draw #8 as exclude / retract / forget in the model). Done in C4c (2026-12-20) |
| 2 | Each flag stores its full path: about n²/2 ids on a chain of depth n | Known limit, "Cost" above; follow-up C4b |
| 3 | The replay proptest rarely builds a flag; R12 rests on the two reopen tests | Known limit |
| 4 | `r3_deep_chain_and_wide_fan_in` does not assert time | Kept: a time assertion would be flaky; the BFS is linear by construction |
| 5 | One extra link scan per event (`used_facts`) | Same order as C3's derive; noted |
| 6 | R5's tie-break wording looser than the code | R5 reworded |

- **Mutation testing, changed lines** (`--in-diff` of main...wp/C4 on `core/src`, `--test-package phrone-core`, timeout 105 s, `-j 2`): 41 mutants in 22 min: 34 caught, 2 unviable, 4 timeouts, 1 missed. Survivors and timeouts against the whole workspace (timeout 900 s): 5 timeouts.
  - **4 loop forever** (`Fold::derive` lines 898 ×3, 903: the Fact #6 / #7 guards flip a fact between Current and Unused): 15–18 tests that take milliseconds were still running after 60 s.
  - **1 equivalent,** `Fold::apply` line 829 `kind == Decision && matches!(n, 5..=8)` → `||`: flags are keyed by decision, so a step of another kind removes nothing; the only other decision steps that are events (#2, #3) start from Proposed, which never holds a flag. Its 900 s timeout was load (four jobs beside a CI run): run alone, the one test it stalled in (`r3_deep_chain_and_wide_fan_in`) passes in 30 s, as unmutated.
  - Lesson for later runs: no `-j 4` beside a CI run; load turns slow tests into false timeouts.
- **Mutation testing, full run before merge** (decision 050; `core/src/objects.rs`, `core/src/ledger.rs`, `--test-package phrone-core`, `.cargo/mutants.toml`):
  - The 15 s baseline above was stale: with C4's tests the core suite took 53 s, 30 s of it in `r3_deep_chain_and_wide_fan_in` (the n²/2 path store, C4b). That test is skipped in mutation runs (`.cargo/mutants.toml`); CI still runs it. On C4's changed lines no mutant was caught by it alone. Measured baseline with the skip: 18 s, 389 tests; auto timeout 55 s.
  - First pass (`-j 3`): 312 mutants in 46 min: 255 caught, 31 unviable, 1 missed, 25 timeouts. The machine was loaded (a subagent was building beside it), so equivalent mutants also timed out.
  - The 26 uncaught were run again alone (`-j 1`, timeout 60 s, nothing else running; baseline checked: one `--skip`, 389 tests): 18 min, 5 caught, 9 missed, 12 timeouts. (One earlier re-run was discarded: the skip was given twice and filtered out every test; decision 050 point 5.)
  - **The 9 missed are all equivalent and already explained:** the 8 of C3 (`specs/C3/design.md`, "Results of the Y23 and Y24 rounds": `LinkType::allows` line 105, `check_link` lines 729 and 767 `<`→`<=`, `step_target` line 349, `merges_lead_to` line 712, `apply` lines 798, 801, 824) and C4's line 829 (above).
  - **The 12 timeouts loop forever**, alone at 60 s against an 18 s suite: `Fold::reaches` line 579 ×2 and `Fold::derive` lines 866, 905, 906 ×2, 909, 914 (C3's 8 loops, lines moved), and C4's 4 (`derive` lines 898 ×3, 903). A bound on `derive`'s passes and on the cycle search would make them fail at once (follow-up C4d).
  - No survivor reached the property-test pass (decision 050 point 3): every mutant is caught, unviable, a loop, or explained.

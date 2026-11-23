# C4 — Requirements (propagator: needs-review flags)

**Status of this file:** draft, 2026-11-23. Waits for the owner's answers to the questions in §9 (Y25 in the backlog once filed). Requirements that depend on an answer say so and are written with the recommended option; nothing in them is built before the answer.

**Tier:** 1 (decision 048 C: the propagator is named in tier 1). Every gate of CLAUDE.md's definition of done applies, including a separate test author and mutation runs.

**Serves:**
- formal model §6 (staleness propagation: $\mathrm{Flag}(x) = \{d \in D_{\mathrm{active}} : x \in \mathrm{assumes}^{+}(d)\}$, BFS backwards from $x$, $O(|V|+|E|)$, G7), §5 (lifecycles, human gate), §1 (state is a fold), §11 invariant **I7** (flags come only from confirmed `assumes` links) and the invariants C3 already holds (I2–I5, I8; I1 and I6 keep running);
- scenarios **S6** (fact revised flags dependents) and **S7** (decision superseded), both protected and owner-approved: this item implements them and changes only their `Status:` line;
- decision 030 §2 and §4 (typed links; needs-review propagation; nothing changes automatically, the owner re-confirms or revises), decision 031 §5 (a revised or withdrawn fact flags its dependents, directly or through other decisions) and §3 (unused facts are listed);
- decision 043 (one event kind per step; derived steps have no event) and its table `specs/C3/event-kinds-draft.md` (Decision #4 derived, #5 `decision.reconfirmed`; Fact #6, #7 derived, #8 `fact.removed`; Review flag `review.flagged` / `review.cleared`);
- decision 046 (forget from every decision state), decision 047 and 048 B (mutation runs), 048 C (tier);
- specs/C3 [Y22.2] (C4 adds Decision #4 and #5, Fact #6, #7 and #8 and the review flags), §8b points 1 and 11, R14, R16, R17;
- specs/T4b R4 (a delete flags; Fact #6 / #7 flag nothing) and the T4b review note in the backlog: **Fact #6 happens only when no active decision assumes the fact; the model does not enforce it, the core must**;
- page §16 of `PLAN-visualization-for-human.html` (Decision, Fact and Needs-review flag lifecycles) and `tests/models/mod.rs`;
- `spec/decision-record-v0.md` §6.24 and §7 (flag payload `target_id`, `cause_id`, `path`; a flag stays until the owner clears it, revises or reverses the decision).

## 1. Words used here
- **Active decision** ($D_{\mathrm{active}}$): a decision in Active or Needs review (as C3 R7).
- **Confirmed `assumes` link**: a Link object of type `assumes` in state Confirmed. Proposed, Rejected, History and Content gone links do not count; no other link type counts.
- **Change**: an accepted event of one of these steps (formal model §6, decision 030 §4, decision 031 §5, T4b R4): Decision #6 (`decision.superseded`), #7 (`decision.reversed`), #8 (`decision.excluded`, `decision.retracted`, `decision.forgotten`; see Q4 for a forget on an already Deleted decision); Fact #5 (`fact.revised`), #9 (`fact.withdrawn`). Nothing else is a change: not a confirmation, not Decision #5, not Fact #6, #7 or #8, not a link step.
- **Flag**: a record that a decision needs review, with its cause (the changed object) and a path. Held in the folded state (see Q1).

## 2. Propagation

**R1, flags at the change.** When a change to object `x` is accepted, the core raises a flag on every decision in $\mathrm{Flag}(x)$, computed over the confirmed `assumes` links in place **before** that event's derived steps run (C3 §8b point 1). So a superseded or deleted decision's dependents are flagged through links that go to History or Content gone in the same event.

**R2, only confirmed `assumes` links (I7, G7).** A decision is flagged only if a chain of confirmed `assumes` links leads from it to `x`. `follows` never flags, and neither does any other link type, nor a proposed, rejected, History or Content gone `assumes` link. The chain may pass through any decision whatever its state (the closure of formal model §6); only the flagged end must be active. *Consequence, stated:* in the core an excluded or retracted decision keeps its Confirmed links ([Y22.5]), so a change below it still reaches the active decisions above it. The model cannot show this (its #8 is the forget level, §8b point 2), so a core test pins it.

**R3, breadth-first, linear.** $\mathrm{Flag}(x)$ is computed by one breadth-first search backwards from `x` over the confirmed `assumes` links, each object and link visited at most once. The result does not depend on the order links were created.

**R4, one flag per decision and cause.** A flag is identified by (flagged decision, cause). A second change of the same cause while that flag is raised keeps the existing flag (no duplicate). A decision may carry several flags with different causes.

**R5, what a flag records** (record spec §6.24, page §16 "the cause and path are recorded"). Each flag holds the flagged decision, the cause, the sequence number of the change, and one path: the decisions from the flagged one down to the cause, each step a confirmed `assumes` link at the time of the change. The path is the one the BFS finds first: nodes in queue order, and at each node its links in creation order (review finding 6), so replay gives the same path.

## 3. Decision steps

**R6, Decision #4 is derived.** In the same event that raises a flag on an Active decision, that decision goes Active → Needs review. A decision already in Needs review stays there and gains the flag. Decision #4 is never an event: there is no `Write` for it, and no stored event can name it (C3 R11 refuses it on replay, as today).

**R7, Decision #5, `decision.reconfirmed` (lifts a C3 refusal).**
- Accepted only on a decision in Needs review, only with provenance `human_explicit` (R4 of C3, I5). Needs review → Active.
- It clears every flag on that decision. It is not a change: it flags nothing.
- The confirmation time stays as it was (C3 R6: set once).
- Refused from every other state, with the decision's state named in the refusal.

**R8, a flag ends when the decision leaves Needs review by your step** *(depends on Q3; written with the recommendation).* Decision #6, #7 and #8 on a flagged decision clear its flags in the same event (it is no longer in force, so there is nothing to review); its own dependents are flagged by R1 as for any change. A flag is never cleared by Phrone or by a derived step.

## 4. Fact steps

**R9, Fact #6 and #7 are derived** *(depends on Q2; written with the recommendation, option B).*
- **Fact #6, Current → Unused:** after an event, a Current fact goes Unused when it has no active decision with a confirmed `assumes` link to it **and** it had at least one just before that event. *Guard from the backlog note:* Fact #6 never happens while an active decision has a confirmed `assumes` link to the fact.
- **Fact #7, Unused → Current:** an Unused fact goes Current as soon as an active decision has a confirmed `assumes` link to it (a link confirmed, or a decision with such a link confirmed).
- A fact that no decision has ever rested on (added by hand, Fact #2, or confirmed before its decision, Fact #3) stays Current.
- Neither step is a change (T4b R4): they flag nothing. Neither sets a confirmation time (C3 §8b point 6). Neither is an event.

**R10, Fact #8, `fact.removed` (lifts a C3 refusal).** Accepted only on an Unused fact, only with `human_explicit`. Unused → Withdrawn. Refused from every other state (so never while an active decision rests on the fact, by R9). Not a change.

## 5. What stays refused
**R11.**
- Decision #4, Fact #6 and #7 as events (no event kind; C3 R11 on replay).
- `review.flagged` and `review.cleared` stay unknown kinds to the ledger, refused on write and on replay *(depends on Q1; recommendation A)*.
- Principles, compiled files and their flags (formal model §6 bullets 2 and 3) are not built here.

## 6. Replay and reading

**R12, replay rebuilds the flags.** `Ledger::open` rebuilds flags, Needs review and Unused states from the stored events through the same checks and the same propagation (formal model §1). Appending one by one and replaying give the same flags, paths and states.

**R13, determinism (I8).** `state_digest` also covers the flags (decision, cause, change seq, path), so two ledgers fed the same events agree on flags too, and I8 sees a replay that loses one.

**R14, reading the flags.** `Ledger::flags()` returns every raised flag, ordered by flagged decision's creation order, then by the change seq. `Ledger::object()` and `objects()` are unchanged (Needs review and Unused show as states).

## 7. I7, scenarios and harness

**R15, I7 (formal model §11).** After every accepted event of a generated sequence:
- the flags raised by that event are exactly $\mathrm{Flag}(x)$ for the changed `x`, computed by the brute-force oracle (`flag_oracle`) over the model state just before derivation; no event that is not a change raises a flag;
- every raised flag's path is a chain of `assumes` links that were Confirmed at its change;
- with R8: every flagged decision is in Needs review, and every decision in Needs review has a flag.

**R16, the model mirrors the core** (as C3 R14). `ModelState` (`harness/src/gen.rs`):
- moves Decision #4 and Fact #6 / #7 to the derived steps: it refuses them fired directly and derives them by R6 and R9;
- takes Decision #5 and Fact #8 as events (R7, R10);
- keeps flags per (decision, cause), raises them by R1 and clears them by R7 and R8; `flagged()` returns the decisions with at least one raised flag.

**R17, the generator switch.** A new strategy `events_c4` draws what the C4 core can take: the object kinds of C3 (no principle, compiled file or review flag object), every non-derived step including Decision #5 and Fact #8, and none of the derived steps. Every property test that feeds the core (`run`, `run_all` callers that feed `CoreSut`, R16b's probe) switches to it. `events` (full, with principles, compiled files and review-flag objects) stays for the L1 checks only.

**R18, the seam reports flags.** `CoreSut::flags()` returns the generator ids of the decisions `Ledger::flags()` names (it no longer panics). `CoreSut` translates Decision #5 to `decision.reconfirmed` and Fact #8 to `fact.removed` (already written; the core now takes them).

**R19, agreement includes flags (C3 R16 completed).** For every `events_c4` sequence, after every event: the core accepts exactly what the model accepts, both report the same objects and states, and `CoreSut::flags() == ModelState::flagged()`. R16b's probes also draw Decision #4, #5 and Fact #6, #7, #8 (no longer left out), so the core's refusal of a derived step fired directly is checked against the model.

**R20, every row is still exercised (C3 R17).** At the fixed seed, `events_c4` exercises every row of the five machines, Decision #4, #5 and Fact #6, #7, #8 included (the derived ones as consequences).

**R21, S6 and S7 run.** Each scenario gets step bindings in `harness/src/steps.rs` that use only `Ledger` writes and reads (`objects()`, `flags()`, `recall()`), and its `Status:` line goes from `pending(C4 propagator)` to `active` (protected path, owner trailer). S6 builds: fact Current; D1 assumes it; D2 assumes D1; D3 `follows` D1; all links confirmed; then `fact.revised`. S7 builds: D1 answers Q; D2 assumes D1; D3 confirmed; `decision.superseded` D1 by D3; then D3's `answers` link to Q confirmed (C3 R7 refuses it while D1 is active). "Kept as history" reads as: D1 is Superseded and still listed.

## 8. Tests whose assertions change (owner trailer at merge)
Each is changed, never deleted, and listed in the commit:
- `core/tests/ledger_lifecycle.rs`: `y22_2_decision_reconfirmed_is_not_built_yet`, `y22_2_fact_removed_is_not_built_yet` (now accepted from Needs review / Unused, refused elsewhere), `y22_2_no_needs_review_and_no_unused_in_c3` (now Needs review after the revision; `lonely` stays Current by R9).
- `core/tests/ledger_replay.rs`: `r11_c4_kinds_are_refused_on_replay` (a stored `decision.reconfirmed` on an Active decision is still refused, now by the lifecycle rule; on a Needs review decision it replays).
- `tests/properties/generator.rs`: `t4b_r4_fact_unused_and_back_flags_nothing` and `t4b_r1_decision_7_from_needs_review_flags_dependents` (they fire Decision #4 / Fact #6 / #7 directly; they reach those states through the derivation instead), `spec8b_9_model_refuses_derived_steps_fired_directly` (its control fires Decision #4; now it is refused), `r21_model_supersede_needs_an_eligible_partner` (fires Decision #4 to get a Needs review partner), the coverage tests `r12_…`, `r17_…`, `r21_…` (their `C4_STEPS` exclusion and derived list), `r14_generator_never_draws_derived_steps`.
- `tests/properties/invariants.rs`: `model_agreement_flags_agree_with_model` and `i7_flags_come_only_from_confirmed_assumes` lose `#[ignore]` and switch to `events_c4`. **The I7 test's check changes** (see §10, conflict 3): it compared the end-state oracle with flags that stay, which a correct propagator fails. It becomes the per-event check of R15. `probe` / `is_c4_step` (R16b) stop leaving out C4 steps; `run()` switches to `events_c4` (I1, I6, I8, C3 agreement then cover C4 events).
- `harness/src/gen.rs` unit test `generator_reaches_deep_states` (thresholds may move with the new generator).
- `tests/scenarios/S06-…`, `S07-…`: `Status:` line only.
- Additions (not changed assertions): `core/tests/ledger_replay.rs`'s write generator gains `DecisionReconfirmed` and `FactRemoved` draws.

## 9. Questions for the owner (do not build the marked parts before an answer)

**Answered by the owner on 2026-11-23 (decision 049): Q1 A, Q2 the recommendation, Q3 the recommendation, Q4 no.** Flags are derived state with no event; a fact is Unused only after it loses its last active decision; re-confirm, revise, reverse or delete (#5–#8) ends a decision's flags; forgetting an already excluded or retracted decision is not a change. The requirements marked "depends on Q…" stand as written.

**Q1. Are flags derived state, or events?** Decision 043 says a consequence has no event, and its table makes Decision #4 derived. The same table keeps `review.flagged` / `review.cleared` as Review flag steps #1 and #2, and record spec §7 says "replay emits `review.flagged`".
- **A (recommended):** flags are derived state of the fold, rebuilt by replay (R12). No `review.flagged` event is written; `review.flagged` / `review.cleared` stay reserved for the principle item, which may need a flag record of its own. Clearing is the decision step itself (#5, and #6–#8 by Q3). Pure replay, no new crash window, matches 043 rule 1.
- **B:** after each change, the core appends one `review.flagged` event per flag (provenance `engine`, `target_id`, `cause_id`, `path`), as a follow-up write like `content.forgotten`; replay checks each stored flag against the recomputed set and refuses a mismatch; `review.cleared` is written by #5. Gives the chain an explicit record of what the owner was told, at the cost of a second source of truth, a crash case like C3 R9b, and more tests.
- **C:** B, but `review.cleared` is also a separate owner act (clear without re-confirming). The page says only re-confirm, revise or reverse clears a flag, so C adds a step the approved machine does not have.

**Q2. When is a fact Unused?** Page §16 says Fact #6 is "no active decision rests on it **anymore**" and #7 "rests on it **again**" (a change of state). Decision 031 says facts no decision points to "are listed under unused facts" (a level).
- **A:** level: a Current or Unused fact is Unused exactly when no active decision has a confirmed `assumes` link to it. A hand-added fact goes Unused at once, and a fact confirmed before its decision goes Unused until the link is confirmed. Because Fact #5 starts only from Current, such a fact could then not be revised, only withdrawn or removed.
- **B (recommended):** edge, as R9: Unused only after it lost its last active dependent; a fact never used stays Current. The "unused facts" list of 031 can be a view (Current or Unused facts with no active dependent) when R1 builds views. Keeps Fact #2 and #5 meaningful.

**Q3. What ends a flag?** C3 §8b point 11 (an implementer's reading, not an owner decision) says a flag stays even after the decision leaves Active; the model does so today. Record spec §7 and page §16 say a flag stays until the owner re-confirms, revises or reverses; neither mentions delete.
- **A:** only Decision #5 clears; flags on superseded or deleted decisions stay for ever (keeps §8b point 11).
- **B:** #5, #6, #7 clear (the record spec's list); a deleted decision keeps its flags.
- **C (recommended):** #5, #6, #7 and #8 clear: every step of yours that takes the decision out of Needs review. Then "flagged" and "Needs review" are the same set (R15, last bullet), and a deleted decision shows nothing to review.

**Q4. Is forgetting an already excluded or retracted decision a change?** Decision 046 allows `decision.forgotten` on such a decision (Deleted → Deleted). In the core its Confirmed `assumes` links remain (R2), so treating it as a change would flag, a second time, active decisions above it that the owner may already have re-confirmed after the exclusion.
- **A (recommended):** no. A change is a step that takes a decision out of force or changes a fact; this forget changes neither, the decision left the active set at the exclude.
- **B:** yes, every `decision.forgotten` is a change (one rule for every #8 event).

## 10. Conflicts found in the sources (for the record)
1. Decision 048 and CLAUDE.md's "Gates scaled to risk" are on branch `wp/speed` (3bb0de3), not on main; this worktree (from main, a851526) has neither. This spec cites 048 as the owner approved it ("start all 4"); merge order matters.
2. Decision 043 / table (Decision #4 derived) vs record spec §7 ("replay emits `review.flagged`") and the table's Review flag row: Q1.
3. C3 §8b point 11 and the model (flags never cleared) vs record spec §7 and page §16 (cleared by re-confirm, revise, reverse): Q3. Related: the pending I7 test checks `sut.flags() ⊆ ⋃ flag_oracle(final state)`; flags raised through links that later went to History, or kept on decisions that left Active, are not in that set, so the test as written would fail a propagator that follows §8b point 1. Its check changes (§8).
4. Page §16 ("anymore", "again") vs decision 031 (unreferenced hand-added facts listed as unused): Q2.
5. The full generator `events` draws Decision #4 and Fact #6 / #7 as events and creates Review flag, Principle and Compiled file objects freely; the pending C4 tests use it (`run_all`), and `CoreSut` cannot translate those objects. Hence R17.
6. The model's `is_change` counts Fact #8 as a change. Harmless (an Unused fact has no active dependent, so the flag set is empty); the core follows §1 and does not count it.

## 11. Out of scope and limits
- Principle flags (basis $B(p)$, contradictions) and compiled-file staleness and drift (formal model §6 bullets 2–3): with their own items.
- `Ledger::evidence()` and `recall()` are unchanged: a decision in Needs review is still active, so it is still evidence and still recalled ("Still true?"). Whether a flagged decision should count as evidence is for K1 / L1 (decision 032).
- No UI, no review queue; flags are read through `Ledger::flags()`.
- `decision.included` stays out (C3 [Y22.3]).

## 12. New dependencies, unsafe, network
None. No `unsafe`, no network in tests.

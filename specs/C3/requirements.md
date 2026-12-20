# C3 — Requirements (objects and replay)

**Status of this file:** approved by the owner on 2026-11-22 (Y22: every recommendation accepted). The points marked **[Y22.n]** record those answers.

**Serves:**
- `spec/decision-record-v0.md` §3 (header, provenance), §5.7 (question, link, fact) and §6 (event kinds);
- decision 030 (question model, typed links), 031 (bounded facts), 043 (one named event kind per lifecycle step; derived steps have no event) with its table `specs/C3/event-kinds-draft.md`;
- decision 005 and C2 (forget destroys the key; the chain stays intact), decision 038 (hashes over ciphertext);
- formal model §1 (state is a fold), §4 (typed graph), §5 (lifecycles, human gate);
- invariants I2 (link signatures), I3 (`assumes` is time-ordered), I4 (one active answer per question), I5 (human gate), I8 (replay determinism);
- scenario S10 (a rejected candidate is never evidence and never recalled);
- page §16 of `PLAN-visualization-for-human.html` (object lifecycles) and `tests/models/mod.rs` (the reference machines).

## 1. What C3 builds

A typed layer over the event store (C1, C2): five objects with lifecycles, written as events and rebuilt by replay.

| Object | What it is | Content (encrypted, forgettable) |
|---|---|---|
| Wording | the exact words someone used | text, who asked, source reference |
| Question | one canonical, scoped question | canonical text |
| Decision | a choice that answers a question | statement, approval quote, alternatives |
| Fact | how things are, kept because a decision rests on it | statement |
| Link | a typed connection between two objects | basis quote |

Principle, compiled file and review flag are not in C3 (decision 043).

## 2. Settled points that shape the whole item

**Owner answers (Y22, 2026-11-22): every recommendation accepted.**

**[Y22.1] Derived steps are consequences, in the model too.** The reference model fired every numbered step as its own event; decision 043 gives ten steps no event (Decision #4, Question #5 and #6, Wording #2, Fact #6 and #7, Link #4 and #5, Principle #5, Compiled file #3).
- The reference model and the generator change: derived steps are no longer drawn; the model applies them as consequences, by the conditions in §5. The machines in `tests/models/mod.rs` keep their states and steps.
- The tests that fire derived steps directly (`r12_fixed_seed_generator_exercises_every_transition`, the T4b tests for Fact #6 / #7 and Decision #4) are rewritten by the separate test author. That changes assertions under `tests/`, so the merge carries the owner trailer.

**[Y22.2] C3 and C4 stay split.** C3 builds every event and derived step that does not need the `assumes` graph. C4 adds Decision #4 and #5, Fact #6, #7 and #8 and the review flags. In C3 the core refuses `decision.reconfirmed` and `fact.removed` with "not built yet (C4)", and the model-agreement test compares object states; it compares flags from C4 on.

**[Y22.3] Approved text corrected.** The totals in decision 043 and in the table now say 16 kept kinds and 10 derived steps (main, 1431cf5). `decision.included` is left out of C3: undoing an exclude becomes its own decision, because it adds a step to an owner-approved machine.

## 3. Events (decision 043 table, C3 part)

Every event body carries `object_id` and `transition` (the lifecycle number). An event whose kind and transition number do not match this table is refused.

| Object | # | Step | Event kind | Who (provenance) |
|---|---|---|---|---|
| Decision | 1 | proposed | `decision.proposed` | Phrone (`engine`, `mined`) |
| | 2 | you confirm | `decision.confirmed` | you (`human_explicit`) |
| | 3 | you reject | `decision.rejected` | you |
| | 4 | needs review | derived | C4 |
| | 5 | you re-confirm | `decision.reconfirmed` | you; C4 |
| | 6 | you revise | `decision.superseded` | you; names the new decision |
| | 7 | you change your mind | `decision.reversed` | you |
| | 8 | you delete | `decision.excluded`, `decision.retracted`, `decision.forgotten` | you |
| Question | 1 | recorded | `question.recorded` | Phrone |
| | 2 | you confirm | `question.confirmed` | you |
| | 3 | you merge | `question.merged` | you; names the question it joins |
| | 4 | you reject | `question.rejected` | you |
| | 5 | answered | derived | §5 |
| | 6 | answer gone | derived | §5 |
| | 7 | asked again | `question.asked_again` | Phrone; names the new wording |
| Wording | 1 | captured | `wording.captured` | Phrone |
| | 2 | linked | derived | §5 |
| | 3 | forgotten | `wording.forgotten` | you; destroys its key |
| Fact | 1 | proposed | `fact.recorded` | Phrone |
| | 2 | you add one | `fact.recorded` | you |
| | 3 | you confirm | `fact.confirmed` | you |
| | 4 | you reject | `fact.rejected` | you |
| | 5 | value changed | `fact.revised` | whoever records the change |
| | 6, 7 | unused, used again | derived | C4 |
| | 8 | you clean up | `fact.removed` | you; C4 |
| | 9 | no longer true | `fact.withdrawn` | whoever records the change |
| Link | 1 | proposed | `link.proposed` | Phrone |
| | 2 | you confirm | `link.confirmed` | you |
| | 3 | you reject | `link.rejected` | you |
| | 4 | to history | derived | §5 |
| | 5 | content gone | derived | §5 |

**R1, ids.** A new object gets an id from the store's id source, with a prefix by kind: `dec_`, `q_`, `qi_` (wording), `fact_`, `lnk_`. *Reading:* record spec §5.7 writes a decision endpoint as `evt_…`; with decision 043 a decision is an object with its own lifecycle, so the draft uses `dec_…` and corrects that line.

**R2, content.** The content fields of the table in §1 are stored encrypted under the object's own key (C2 `append_content`, subject = the object id). `wording.forgotten` and `decision.forgotten` destroy that key (C2 `forget`). Everything else in the body is plain: ids, kinds, transition numbers, scope, link type and ends, origin, dates.

## 4. What the core refuses at write time

**R3, lifecycle.** An event is refused when the object's current state has no such transition (reference: `tests/models/mod.rs`), when the object does not exist, or when a creation names an id that already exists.

**R4, human gate (I5).** A step whose actor in the machine is "you" or "you delete" is accepted only with provenance `human_explicit`. A step of Phrone is accepted with `engine` or `mined`. No object reaches an in-use state without a step of yours. (`engine_auto_confirmed` belongs to L5 and is refused in C3.)

**R5, link signatures (I2).** `link.proposed` is refused when:
- an end does not exist, or is itself a link;
- the pair is not allowed: `same_as` wording → question; `part_of` question → question; `answers` decision → question; `raises` decision or fact → question; `assumes` decision → decision or fact; `supersedes` and `reverses` decision → decision; `follows` any → any;
- both ends are the same object (except `follows`);
- `same_as` or `answers`: the same source already has such a link that is not rejected (each is a function);
- `supersedes`: the target already has a successor, or the new link would close a cycle;
- `part_of`: the new link would close a cycle.

**R6, `assumes` is time-ordered (I3).** A decision may assume only something confirmed before it. `link.proposed` of type `assumes` is refused unless the target has a confirmation time and the source either has none yet or has a later one. The confirmation time is set once, by the first step of yours that put the object in use; it stays when the object later leaves that state (as in the reference model).

**R7, one active answer (I4).** A step is refused when it would give a question a second active answer:
- confirming a decision (#2) that has a confirmed `answers` link to a question which already has another active answer;
- confirming an `answers` link from an active decision to a question which already has another active answer.
A decision is active in the states Active and Needs review.

**R8, named partners.** `decision.superseded` must name a decision as the new answer, and `question.merged` a question to join; each must exist. *[Y22.4], owner-approved:* the confirmed `supersedes` link is not required to exist at that moment, because the reference model does not require it.

## 5. Derived steps in C3

Derived steps are never events. After every accepted event the core re-derives until nothing changes; replay does the same.

| Step | Happens when | Reading |
|---|---|---|
| Wording #2, Captured → Linked | the wording has a confirmed `same_as` link | stays Linked afterwards (the machine has no step back) |
| Question #5, Open → Answered | an active decision has a confirmed `answers` link to it | a question that is still Proposed waits; it is checked again when confirmed |
| Question #6, Answered → Open | no active decision with a confirmed `answers` link to it is left | superseded, reversed and deleted decisions are not active |
| Link #4, Confirmed → History | one end is a Superseded decision | **[Y22.5], owner-approved:** applies to every link type, including the `supersedes` link itself |
| Link #5, Confirmed or History → Content gone | the content of one end was forgotten (`wording.forgotten`, `decision.forgotten`) | **[Y22.5], owner-approved:** an excluded or retracted decision keeps its links as they are. The link's own basis quote is forgotten with the end. A link that is still Proposed or already Rejected has no such step in the machine: its quote is forgotten all the same and its state stays |

## 6. Replay

**R9, state is a fold (formal model §1).** `Ledger::open` rebuilds every object and its state from the stored events. Appending events one by one and replaying the whole store give the same state.

**R10, determinism (I8).** Two ledgers fed the same events report the same objects, states and digest.

**R11, a damaged or foreign log is not trusted.** Replay fails, naming the event, when a stored event breaks R3–R8. It never guesses a state.

**R12, what a reader sees.** For every object: kind, state, whether it is in use, its confirmation time, and for links the type and ends. Content is read through C2 and is `None` once forgotten.

## 7. S10 and "never evidence, never recalled"

**R13.** A rejected decision (#3) is not active, is not an answer to any question, and is never returned by `Ledger::evidence()` (the confirmed, active decisions) or `Ledger::recall(question)` (the active answer of a question, if any). Scenario S10 becomes active with steps that use only these two calls. *Limit:* real recall and real evidence weighting come with K1 and L1; C3 only fixes what a rejected candidate can never be.

Changing the `Status:` line of the S10 file is a protected change (owner trailer).

## 8. Harness

**R14, the reference model derives (see [Y22.1]).** `ModelState::apply` applies the derived steps of §5 after each event; the generator stops drawing them. Decision #4 and Fact #6 / #7 stay as they are until C4 (see [Y22.2]); the generator gets a switch to leave them out for the C3 comparison.

**R15, the seam reports states.** `SystemUnderTest` gains `objects()`: every object with its kind and state, in creation order. `CoreSut` translates each generator event into the event of §3 and no longer mirrors the model to learn states.

**R16, model agreement.** For every generated sequence, after every event: the core accepts exactly what the model accepts, and both report the same objects and states. The existing pending test compares flags as well; that part waits for C4.

**R17, every numbered transition is still exercised.** The fixed-seed coverage test keeps its claim: each transition happens, the derived ones as consequences.

## 8b. Readings settled after the test author's questions (2026-11-22)
These are the implementer's readings of approved text, not owner decisions. Each one keeps every approved sentence true; the owner may override any of them.
1. **Flags are raised at the change, over the links in place before it.** The model records `Flag(x)` when `x` changes, before the derived steps of that event run. So when a decision is superseded or deleted, its dependents are flagged through the `assumes` links that were confirmed at that moment, and only then do those links go to History or Content gone (Link #4, #5). This keeps formal model §6, scenario S7 and the T4b flag tests true together. Flag comparison with the core still waits for C4.
2. *(Replaced by specs/C4c, 2026-12-20: the model now knows the delete level and draws exclude, retract and forget.)* **In the property tests, Decision #8 is the forget level.** The model has one step "you delete"; the harness already treats Deleted as forgotten (I6). `CoreSut` translates Decision #8 to `decision.forgotten`, and the model derives Link #5 on a link whose end is a Deleted decision. Exclude and retract are covered by the core tests only.
3. **Named partners in the model (R8).** The model mirrors R8: Decision #6 needs another decision to exist, Question #3 another question, Question #7 an existing wording. `CoreSut` names the most recently created one. The generator event keeps its shape.
4. **The C3 generator** (`events_c3`) leaves out the C4 steps and every object kind the core has no table for in C3 (principle, compiled file, review flag).
5. **Forgotten kinds in the store.** `decision.forgotten` and `wording.forgotten` are ledger events of their own; destroying the key then appends the store's `content.forgotten` event (C2). On replay the ledger skips the store's own kinds (`content.forgotten`) and refuses any other kind it does not know (R11: never guess).
6. **Confirmation time** (R6) comes only from a step of yours. A derived step (Wording #2, Question #5) never sets it.
7. **R4:** a step of Phrone written as `human_explicit` is refused, except `fact.recorded`, which is either (Fact #1 or #2). Record spec 6.22 lets `question.recorded` be `human_explicit`; the approved machine has only "Phrone records it", so C3 follows the machine.
8. **World steps** (`fact.revised`, `fact.withdrawn`) accept `human_explicit`, `engine` and `mined`.
9. **The model refuses a derived step fired directly**, as the core does, so both accept exactly the same events (R16).
10. **`question.asked_again`** must name an existing wording. **Scope** is not a field in C3 (it comes with P1, decision 036).
11. **A recorded flag stays** until it is cleared (C4), also when the flagged decision later leaves Active. Not compared in C3.
12. **A Forgotten wording** cannot be named by `question.asked_again` (it has no content left). Not tested in C3.
13. **`CoreSut` stores the model plaintext of a link as its basis quote**, so I6 can find it while the link is live and must not find it after Link #5.

## 8c. After the independent review (2026-11-22)
**R11b, the chain is verified before replay.** `Ledger::open` runs the store's chain verification first and fails, naming the first bad event (`Replay { seq }`), when the chain does not verify. Nothing is written to an unverified log. (Review finding 2: a byte edit that kept R3–R8 was replayed as trusted.)

**R2b, a forget is the owner's, also its follow-up writes.** Every `content.forgotten` that a forget causes (the object's own key, the basis quotes of its links, and a quote of a link proposed later to an already-forgotten end) carries the actor and provenance of the `decision.forgotten` / `wording.forgotten` event that caused it. (Review finding 3b: the follow-up writes were recorded as the engine's.)

**R9b, crash recovery is tested.** When the log holds a `decision.forgotten` or `wording.forgotten` without the matching `content.forgotten` (a crash between the two), `Ledger::open` destroys the key and appends the missing `content.forgotten`, with the actor and provenance of the forget event (R2b); the state and digest equal those of the normal path, and a second `open` appends nothing. This is the only write `open` makes, and only on a verified chain (R11b). (Implementer's addition, kept; review finding 3a: no test reached it.)

**R16b, agreement in both directions.** The model-agreement property also feeds events the model refuses (random creations, steps and links, leaving out C4 steps and non-C3 kinds) and checks that the core refuses exactly those and reports the same objects and states after every event. (Review finding 4: the generator only produced events the model accepts.)

**Known limits, recorded (review findings 5, 6, 8):**
- `Ledger` has no accessor for an object's content; a reader finds it through the store (R12 says content is read through C2). An accessor comes with the first reader that needs it (D1 or R1).
- Excluded, retracted and forgotten decisions all show as Deleted in `objects()` and in the digest; "hidden from all views" (record spec 6.12) is for the views that come with R1.
- If the follow-up forget of a write fails in the store, `write` reports the error although its own event is stored; replay finishes the forget at the next `open` (R9b).

**Waiting for the owner (Y23):** review finding 1 (a decision that is excluded, retracted, rejected or only proposed can never be forgotten) and finding 7 (what a named partner may be). Answered: §8d.

## 8d. Owner answers to Y23 (2026-11-22, decision 046)
The owner accepted both recommendations. **[Y23.1]** forget reaches every decision state; **[Y23.2]** named partners must be live, merges never close a cycle, and a rejected or merged question has no recall.

**R18, forget from every decision state [Y23.1].**
- `decision.forgotten` (#8, forget level) is accepted from Proposed, Active, Needs review, Rejected and Superseded; the decision becomes Deleted.
- It is also accepted from Deleted when the decision was excluded or retracted and is not yet forgotten. The state stays Deleted; the content is forgotten as in R2.
- It is refused on a decision already forgotten (a decision is forgotten once).
- `decision.excluded` and `decision.retracted` keep their paths: from Active, Needs review and Superseded only. They are refused from Proposed, Rejected and Deleted.
- Everything a forget does is unchanged (R2, R2b, R9b, §5 Link #5 and [Y22.5]): the key is destroyed; every link with this decision as an end has its basis quote forgotten; a Confirmed or History link goes to Content gone; a Proposed or Rejected link keeps its state. So forgetting an excluded or retracted decision now moves its Confirmed and History links to Content gone.
- The human gate (R4) is unchanged: `human_explicit` only.
- Replay (R11) applies the same rules: a stored forget of an already forgotten decision is refused.

**R18m, the machine.** The approved Decision machine gains two rows, in `tests/models/mod.rs` and in the core's table alike: `#8 Proposed → Deleted` and `#8 Rejected → Deleted` (actor "you delete"). The row-by-row comparison of the two tables stays. *Reading:* there is no `#8 Deleted → Deleted` row. In the model, Deleted already means forgotten (8b point 2), so such a row would let the model accept a second forget that the core refuses. Forgetting an excluded or retracted decision is a rule on the delete level, which only the core knows; it is tested in the core.

**R19, named partners are live [Y23.2].** In addition to R8:
- `decision.superseded` is refused when `by` is Rejected or Deleted (any level). *Reading:* "live" is taken as the owner's words, "not rejected, not deleted"; a Proposed, Active, Needs review or Superseded decision may be named.
- `question.merged` is refused when `into` is Rejected.
- `question.merged` is refused when it would close a cycle: following `into` from the named question, merge after merge, reaches the question being merged. Merging into a Merged question that does not lead back is allowed (a chain).

**R20, no recall for a rejected or merged question [Y23.2].** `Ledger::recall(q)` is `None` when `q` is Rejected or Merged, also when an active decision has a confirmed `answers` link to it. `evidence()` is unchanged.

**R21, harness (R14, R16, 8b point 3).**
- The model mirrors R18m (its machine table gains the two rows) and R19.
- The model remembers, for each Merged question, the question it joined, so it can check R19's cycle rule.
- Partner choice: the model and `CoreSut` name the most recently created *eligible* partner of the kind. Eligible means: another object of the kind; for a decision, not Rejected and not Deleted; for a question, not Rejected and not closing a cycle; for a wording, not Forgotten (as before). The model accepts the step only when an eligible partner exists.
- When the model refuses a Decision #6 or Question #3 step only because no eligible partner exists, but another object of that kind exists, `CoreSut` names the most recently created one of them. The core must then refuse the step, so R16b also reaches R19's refusals. When no other object of the kind exists, `CoreSut` refuses without writing, as before.
- R17 keeps its claim: the fixed-seed coverage test exercises every row, the two new ones included.

**After the review of the round (2026-11-22):**
- **To the owner (Y24), review finding 1:** R19 checks a partner only at the moment it is named. A Proposed decision named by `decision.superseded` can be rejected afterwards, and so can a Proposed question named by `question.merged` (also through a chain). The result is a decision superseded by a rejected one, or a merge with no canonical question left. That is the state decision 046 calls wrong, reached in two steps.
- **Known limit, review finding 2:** a question's merge target and a decision's delete level (forgotten or not) decide what the core accepts later. They are not in `objects()` or `state_digest()`, so the R10 digest comparison cannot see a replay that lost them. Tests pin both directly after a reopen instead.
- **Known limit, review finding 4:** the generator draws Decision #8 from Proposed or Rejected only one time in 12 (`RARE_FORGET` in `harness/src/gen.rs`). Without that weight, the fixed-seed coverage thresholds (r12, `generator_reaches_deep_states`) are missed. Results by weight were not monotonic, and the thresholds were already thin, so they pass partly by chance on the fixed seeds. The refused-event probe (R16b) draws without the weight.
- **Not specified, test author's question:** whether an `answers` link to a Rejected or Merged question may still be proposed or confirmed. R20 makes recall return nothing either way. Not tested.

## 8e. Owner answer to Y24 (2026-11-22)
**[Y24] A named partner must already be confirmed.** This replaces the reading in R19 that a Proposed partner may be named.

**R22, confirmed partners.**
- `decision.superseded` is accepted only when `by` is **Active or Needs review**. It is refused when `by` is Proposed, Rejected, Superseded or Deleted.
- `question.merged` is accepted only when `into` is **Open or Answered**, or **Merged** (a chain). It is refused when `into` is Proposed or Rejected. The cycle rule of R19 stays.
- Why this closes the gap: a step that rejects (Decision #3, Question #4) starts only from Proposed. So a decision or question named as a partner can never be rejected afterwards, and a chain of merges always ends at a confirmed question.
- Forgetting a named partner stays possible (decision 046). A decision then remains superseded by a forgotten one, by the owner's explicit act.
- Replay (R11) applies the same rule.
- **Consequence, stated:** with R22, the merge-cycle check of R19 cannot be reached through accepted events. Every question in a chain is Merged or confirmed, while the question being merged is Proposed. The check stays as a guard, and a mutant that survives there is explained by this sentence. The same holds for the cycle filter in the partner choice of the model and `CoreSut` (R22h): it never changes the partner of a real Question #3 step, and tests reach it only by calling `partner()` directly. Tests that try a cycle are named for the rule that refuses them now (review of the Y24 round, findings 1 and 2).

**R22h, harness (R21 updated).** An eligible partner is now, for a decision, one that is Active or Needs review; for a question, one that is Open, Answered or Merged and does not close a cycle. The fallback of R21 is unchanged: when the model refuses only for want of an eligible partner, `CoreSut` names the most recently created object of the kind, and the core must refuse. R17 keeps its claim: every row is exercised on the fixed seeds.

**Tests that change (owner trailer, approved with Y24 A and Y20):** the tests that accept a Proposed or Superseded decision as `by`, or a Proposed question as `into`, now expect a refusal. Each test is changed, never deleted, and listed in `design.md`.

## 9. Limits (stated)
- No principles, compiled files, review flags, propagation, recall quality or evidence weights.
- The owner's `decision.included`, earned auto-confirm, and delegation are not handled.
- A question is not required to exist before a decision is proposed; the `answers` link carries that (decision 030).
- Keys in memory are not zeroized (as in C2).

## 10. New dependencies
None expected.

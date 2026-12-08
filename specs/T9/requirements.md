# T9 — Requirements (L5 simulated-owner skeleton)

**Serves:**
- `spec/test-harness-v0.md` §1 (layout) and §6 (L5 simulated owner);
- decision 032 (learning loops L1–L4, earned autonomy L5) and decision 037 (repeat-catch rate, wrong "already decided");
- formal model §10 (repeat-catch formula), §12 (learning without self-reference) and §13 (earned autonomy rule);
- invariants I5 (an auto-confirm only inside an earned, unrevoked window) and I9 (no self-training);
- scenario S18 (stays pending on X1);
- decision 035 (test harness before code).

**What a skeleton means here (as in T7).** The simulated owner, the 8-week plan, the seam, the checks and a reference target exist and run today. Everything that needs the real extractor, review queue, recall, learning loops or autonomy engine is a visible pending test.

## Behaviour (module `phrone_harness::owner`)

### Owner policy (active now)

**R1, review policy** (harness §6).
- `decide(judgement, low_value)` returns the owner's action for one review item:
  - low value → `Skip`, whatever the judgement;
  - otherwise `Correct` → `Accept`, `PartlyRight` → `Edit`, `Wrong` → `Reject`.
- It is a pure function. The owner never acts at random.
- *Reading, asked in Y19 (2); confirmed by decision 056 §2:* harness §6 does not say whether skip wins over reject. T9 reads it as "skip wins".

**R2, recall policy.**
- When the target shows "already decided" for an ask, the owner accepts it only when all three hold:
  - the gold labels say this ask repeats exactly the item the target named;
  - that item is confirmed at that moment (R12 defines "confirmed");
  - what is recorded for that item is **right**: its gold judgement is `Correct`, or the owner has edited it (an earlier `Reviewed` entry for it with `Edit`). An item without a gold judgement is not right. (The owner cannot have edited such an item: R7 refuses its queue entry. So the two halves of this condition never meet in a run, and that combination is not tested.)
- In every other case the owner dismisses it, also when the target names something that is not in the plan.
- *Reading, Y19 (2); confirmed by decision 056 §2:* harness §6 gives no recall policy; it says the owner answers from the gold labels. So a recall of an auto-confirmed decision that the gold labels do not call correct is dismissed. It is a wrong "already decided" (decision 037), and the owner would reject the same item in an audit. (Review finding 1: the first version accepted it.)

### Plan (active now)

**R3, plan.** `plan(seed, cfg)` returns `cfg.weeks` weeks (default 8). Each week has `sessions_per_week` sessions. Each session has:
- `items_per_session` items: the candidates an extractor would produce from that session. An item has an id, a category and the question it answers.
- `asks_per_session` asks: questions asked in that session. An ask has an id and a wording.

The gold labels are kept apart from what the target sees (`Plan.gold`):
- a judgement for every item;
- the set of low-value items;
- for every ask that repeats an earlier question, the item it repeats.

**R4, shape.**
- Weeks are numbered from 1. Sessions are numbered from 1 inside their week; items and asks are numbered from 1 inside their session.
- Ids: session `w<week>-s<session>`, item `w<week>-s<session>-i<k>`, ask `w<week>-s<session>-a<k>`. All ids are unique.
- Categories are given round-robin over all items in plan order: the item with 0-based index `n` in the whole plan gets `categories[n % categories.len()]`.
- An item's question is `Q[<item id>]`.
- A repeat ask points only to an item of an **earlier week**. Its wording is `Q[<item id>] v<ask id>`. Week 1 therefore has no repeats.
- Any other ask is a new question. Its wording is `N[<ask id>]`.
- The plan has exactly `weeks × sessions_per_week × items_per_session` items and `weeks × sessions_per_week × asks_per_session` asks.

**R5, seeds and shares.**
- The same seed and config give an identical plan. Different seeds give different plans (in practice).
- The PRNG is the harness's own (`phrone_harness::sim::Rng`). No external randomness.
- Each item's judgement is drawn from the seed: `Correct` with probability `correct_pct`%, `PartlyRight` with `partly_pct`%, otherwise `Wrong`. So 100 / 0 gives only `Correct`, 0 / 100 only `PartlyRight`, and 0 / 0 only `Wrong`.
- Each item is low value with probability `low_value_pct`%.
- From week 2 on, each ask is a repeat with probability `repeat_pct`%. Its target is drawn uniformly from the items of earlier weeks.
- An ask can be a repeat only when earlier weeks hold at least one item. Otherwise it is a new question.
- Edge configs:
  - 0 weeks gives no weeks; 0 sessions per week gives weeks without sessions;
  - no categories gives sessions without items (there is nothing to assign), so every ask is a new question; the item count in R4 holds when there is at least one category;
  - a percentage above 100 counts as 100; when `correct_pct + partly_pct` is above 100, `Correct` is served first.
- Defaults: 8 weeks, 5 sessions per week, 8 items and 2 asks per session, categories `process`, `api`, `storage`, 80% correct, 10% partly right, 10% low value, 50% repeats. These are sizes for a synthetic plan, not targets.
- What the defaults can and cannot show (review finding 4):
  - with the default mix a category practically never earns autonomy: 80% correct is far below the 0.95 bar, by design. "Practically" is meant literally: it is rare, not impossible. The reviewer's second pass computed about 7 in a million per seed and found one such seed, 96598, where `storage` earns; the implementer reproduced that run. None of the fixed seeds earns. So a test may assert "stays locked" for the fixed seeds, but not for every seed (second review pass, finding 1). **Owner answer, Y20 point 3 (2026-11-22, A):** the test asserts "stays locked" for the default config on the fixed seeds only; on any other seed the default config may earn, and every R13 check must still pass;
  - with the default sizes a category of only `Correct`, not low-value items does earn it (320 items over three categories: 107, 107 and 106; 58 needed). The first version had 4 items per session, which gave 54 per category, so nothing could ever unlock.

### Seam and runner (active now)

**R6, seam.** A trait `OwnerTarget` is what the simulated owner drives. The real engine implements it later (pending). It has six calls:
- `ask(ask)`: a question asked in a session. `Some(item id)` means the target shows "Decided on …, still true?" for that item.
- `recall_answer(ask id, accepted)`: the owner's reaction to that prompt.
- `capture(session)`: the session ended; its items are the new candidates.
- `queue()`: what is waiting for the owner now. Each entry names an item and says whether it is an **audit** of an auto-confirmed item.
- `review(item id, action)`: the owner's answer to one queue entry.
- `events()`: every engine event so far, in order. There are four kinds: `AutoConfirmed { item, category }`, `Earned { category }`, `Revoked { category }` and `LearningUpdated { loop_no, inputs }`.

**R7, runner.** `run(target, plan)` plays the plan and returns a **timeline**:
- For each week in order, and each session in order:
  1. every ask is put to the target with `ask`. When the target names an item, the owner answers by R2 and the target is told with `recall_answer`. An `Asked` entry is recorded either way (`accepted` is false when nothing was shown).
  2. the session is handed over with `capture`.
- At the end of every week, also a week without sessions, the owner calls `queue` **once** and answers every entry, in the order given, by R1. Each answer is a `Reviewed` entry that keeps the entry's audit mark.
- `Asked.week` is the week of the session. `Reviewed.week` is the week whose queue is being answered, whatever week the item came from.
- After every call into the target the runner reads `events()` and appends the new events to the timeline as `Engine` entries. Around an owner action the order is:
  - `ask`: the events the target emits during `ask` come **before** the `Asked` entry, because that entry stands for the owner's answer to the prompt and the owner has not answered yet. The events emitted during `recall_answer` come after it. (Review finding 3: the first version put the `Asked` entry first, so an engine could "learn" from a prompt the owner had not answered and `check_i9` accepted it.)
  - `review`: the `Reviewed` entry comes first, then the events of that call (the call itself carries the owner's answer).
- `run` returns an error, never a silent pass, when:
  - the target is not fresh: `run` reads `events()` once before anything else, and it is an error when that is not empty (also for a plan without weeks);
  - the plan repeats an item id or an ask id (R4 says ids are unique; review finding 7);
  - the plan uses one id for an item and for an ask, wherever the two are in the plan (second review pass, finding 3: `check_i9` tells items and asks apart by id only, so an unaudited auto-confirm could pass as a recalled ask). Session ids are not checked, neither a repeated one nor one that equals an item or ask id: no entry of the timeline carries a session id;
  - a queue entry names something that is not an item of a session of the plan, or an item for which the gold labels hold no judgement;
  - `events()` is not append-only (events seen earlier changed or disappeared).

### Checks (active now, against the reference target and against broken timelines)

**R8, unlock rule** (formal model §13, decision 032 §2). `unlock_rule(a, r)` is true exactly when both hold:
- `a + r ≥ 50`;
- the 5th percentile of Beta(a + 1, r + 1) is at least 0.95. For whole numbers this is the closed form
  `Σ_{i=0..r} C(n, i) · 0.05^i · 0.95^(n − i) ≤ 0.05`, with `n = a + r + 1`.

Here `a` is the number of unedited accepts and `r` the number of edits and rejects. Exact boundary values (computed with exact fractions):

| r | 0 | 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 9 | 10 |
|---|---|---|---|---|---|---|---|---|---|---|---|
| smallest `a` that unlocks | 58 | 91 | 121 | 149 | 176 | 202 | 227 | 252 | 277 | 301 | 325 |

- More exact values (integer arithmetic, checked by the reviewer and again by the implementer): r = 11 → 349, r = 50 → 1209, r = 100 → 2252, r = 200 → 4284, r = 400 → 8272, r = 1000 → 20044, r = 5000 → 97298.
- One less than each value does not unlock. `unlock_rule(50, 0)` and `unlock_rule(49, 1)` are false.
- For a fixed `r` the rule is monotone in `a`. For a fixed `a` it is monotone the other way in `r`.
- It must stay correct for large counts (for example `a = 100 000`, `r = 0` unlocks; `a = 100 000`, `r = 10 000` does not). Sums of counts saturate; no input overflows or panics. The time grows with `r`; the rule is meant for the counts of a ledger, far below 10⁷.
- The first condition never decides alone: the second already needs `a + r ≥ 58`. It is kept because decision 032 states it.

**R9, earned autonomy check.** `check_l5(plan, timeline)` walks the timeline in order. Per category it keeps `a`, `r`, whether the category is unlocked, and whether a revoke is due.

Two words used below:
- an item is **settled** once it has a `Reviewed` entry without the audit mark and with an action other than `Skip`;
- an item is **audited** once it has a `Reviewed` entry with the audit mark and with an action other than `Skip`.

A skip settles nothing: a skipped item may be shown again, and may be auto-confirmed later. (*Reading, Y19 (2); confirmed by decision 056 §2:* nothing approved says a skipped item never comes back, so the check does not forbid it.)

It returns an error for each of these:
1. `Earned` for a category that is already unlocked, or whose counts do not satisfy R8 at that point.
2. `AutoConfirmed` when any of these holds:
   - the item is not in the plan, or the event's category is not the item's category;
   - the category is not unlocked, or a revoke is due for it;
   - the item was already auto-confirmed, or is already settled.
3. `Reviewed` with the audit mark for an item that was not auto-confirmed before, or that is already audited.
4. `Reviewed` without the audit mark for an item that was auto-confirmed, or that is already settled.
5. `Reviewed` or `AutoConfirmed` naming an item that is not in the plan.
6. `Revoked` for a category that is not unlocked.
7. **Revoke as soon as the rule fails:** every `Reviewed` entry with `Accept` adds 1 to `a` of the item's category; `Edit` or `Reject` adds 1 to `r`; `Skip` adds nothing. Audits count like any other review. When the category is unlocked and R8 no longer holds after the update, a revoke is due. It is an error when the next `Asked` or `Reviewed` entry, or the end of the timeline, is reached while a revoke is still due.

What rule 7 means for a target (second review pass, finding 4). The check reads the timeline, and R7 fixes where a target's events land in it:
- a `Revoked` emitted inside the failing `review` call itself is in time;
- so is one emitted inside a later `ask`, `capture` or `queue` call, as long as no `Asked` or `Reviewed` entry was recorded in between (rule 7 counts owner entries, not calls): the events of `ask` are recorded before its `Asked` entry, and `capture` and `queue` record no owner entry. The tests pin the first such call of each kind;
- one emitted inside the next `review` call is too late (the `Reviewed` entry of that call comes first), and so is one emitted after an `Asked` entry, for example inside `recall_answer` or a later `capture`.

Nothing can be auto-confirmed in the gap: rule 2 rejects an `AutoConfirmed` while a revoke is due. The `ask` case was "too late" before review finding 3 moved the events of `ask` in front of the `Asked` entry; it is "in time" on purpose, because the owner has not acted yet. (*Reading of this spec:* nothing approved says how fast "immediately" is beyond "before the owner's next action".)

Rules 3 and 4 hold whatever the action of the new entry: a settled item shown again is an error even when the owner skips it, and so is another audit of an audited item.

A `Revoked` for an unlocked category is always allowed (the engine may be more careful than the rule, and the owner may switch a category off). Counts are never reset, so a category can earn autonomy again.

**R10, audit rate check** (formal model §13: each auto-confirmed item is audited with probability 0.05). `check_audit_rate(timeline)`:
- `N` = number of `AutoConfirmed` entries. `A` = number of **distinct items** that have at least one `Reviewed` entry with the audit mark. An audit that was skipped and shown again (allowed by R9) is still one item. (Review finding 2: the first version counted entries, so a timeline R9 accepts could fail here.)
- It is an error when `P(Bin(N, 0.05) ≤ A) < 5·10⁻⁷` or `P(Bin(N, 0.05) ≥ A) < 5·10⁻⁷` (a two-sided exact test).
- `N = 0` with `A = 0` passes. `A > N` is always an error, also for `N = 0` (the second probability is 0).
- Accepted values of `A` (exact):

| N | 5 | 20 | 100 | 282 | 283 | 400 | 1000 | 1200 |
|---|---|---|---|---|---|---|---|---|
| A from … to | 0–4 | 0–8 | 0–19 | 0–35 | 1–35 | 3–44 | 20–87 | 27–100 |

- *Limits, stated honestly:* "about 5%" has no tolerance in the harness spec, so the test level is this spec's choice. It is set so that a correct engine practically never fails. A target that never audits is caught only from 283 auto-confirmed items. The check does not prove that the audited sample is uniformly random.
- *One more limit (second review pass, finding 5):* the check counts audit marks as it finds them. It does not ask whether an audited item was ever auto-confirmed. So, run alone, it can be satisfied by audit-marked reviews of other items: 300 auto-confirms with no audit fail, and the same timeline plus 15 audit-marked reviews of items that were never auto-confirmed passes. `check_l5` rejects that timeline (R9 rule 3). The two checks are meant to be run together, as R13 does.

**R11, no self-training check** (I9, formal model §12). `check_i9(timeline)` returns an error for a `LearningUpdated` event when:
- `loop_no` is not 1, 2, 3 or 4;
- an input is none of these, judged at the point of the event:
  - an item that has **not** been auto-confirmed so far and has an earlier `Reviewed` entry (any action, with or without the audit mark);
  - an item that **has** been auto-confirmed so far and is audited: a `Reviewed` entry with the audit mark and an action other than `Skip` that comes after its auto-confirm and before this event (an "audit" recorded before the auto-confirm does not count, so the check also holds when it is run without `check_l5`);
  - an ask with an earlier `Asked` entry in which the target showed a recall.

An auto-confirmed item that has not been audited is therefore never a valid input, and a skipped audit is not an audit. The digest route of decision 032 §3 does not exist in T9 (the digest comes with X1; Y18 (2)).

Not checked here: an update without inputs passes, and the loop number is not tied to the kind of input (that belongs to L1). The check takes the timeline only and tells an item from an ask by its id, so in a hand-built timeline one id used for both is read as the recalled ask. `run` never produces such a timeline (R7 refuses the plan).

**R12, metrics** (formal model §10, decision 037). `metrics(plan, timeline)` returns one row per plan week:
- **confirmed** (used by R2 and here): an item is confirmed at a point in the timeline when the latest entry about it, among `AutoConfirmed` and `Reviewed` with an action other than `Skip`, is `AutoConfirmed`, `Accept` or `Edit`.
- `repeats`: asks of the week that the gold labels mark as repeating an item that is confirmed when asked.
- `caught`: those repeats for which the target named exactly that item **and the owner accepted** (formal model §10: "recall shown and accepted").
- `recalls`: asks of the week for which the target showed any recall.
- `wrong_recalls`: recalls the owner dismissed (R2).
- `reviewed`: `Reviewed` entries of the week, every action and audits included. This is the owner's weekly load in items.

`catch_rate(rows)` = Σ caught / Σ repeats, and `wrong_recall_share(rows)` = Σ wrong_recalls / Σ recalls. Each is "not measured" (`None`) when its denominator is 0, never 0 or 1 by default.

`metrics` reads the timeline as it is: `caught` from `recalled` and `accepted`, `wrong_recalls` from `accepted`. It counts `Asked` and `Reviewed` entries only, and ignores entries whose week is not in the plan. Confirmation follows every entry in timeline order, whatever its week; the week only decides which row an entry is counted in. A timeline that `run` did not produce may contradict itself; that is not checked here.

The decision 037 pass bars are **not** checked in T9 (see Pending).

**R13, reference target.** `RefTarget::new(seed)` is an in-memory model that makes R7–R12 runnable today:
- `capture`: for each item in order, when its category is unlocked the item is auto-confirmed (`AutoConfirmed`) and, with probability 1/20 from the target's own seeded PRNG, queued as an audit. Otherwise it is queued as a candidate.
- `queue`: returns everything queued since the last call, in order, and empties the queue.
- `review`:
  - `Accept` and `Edit` confirm the item, `Reject` un-confirms it, `Skip` changes nothing;
  - counts are updated as in R9; then a locked category whose counts satisfy the rule gets `Earned`, and an unlocked category whose counts no longer satisfy it gets `Revoked`;
  - after that, `Edit` or `Reject` emits `LearningUpdated { loop_no: 1, inputs: [item] }`, and `Skip` of a candidate emits `LearningUpdated { loop_no: 3, inputs: [item] }` (decision 032 table: L1 learns from edits and rejects, L3 from skips). A skipped audit emits nothing (R11).
  - the model knows the rule only up to 10 edits and rejects per category (the R8 table). With more than 10 it never earns, and it revokes a category that is unlocked. R9 allows both.
- `ask`: perfect recall. It names the item whose question the wording starts with (`Q[<item id>]`), when that item was captured and is confirmed. Otherwise `None`. It emits no event.
- `recall_answer`: a dismissed prompt emits `LearningUpdated { loop_no: 2, inputs: [ask id] }`.
- The model's unlock decision must not call `unlock_rule` (R8), so the check and the model are independent.

On the reference target, for every seed tried:
- `check_l5`, `check_audit_rate` and `check_i9` pass;
- every recall names exactly the item the ask repeats (perfect recall), so a recall is dismissed only when that item is an auto-confirm that the gold labels do not call `Correct` and that the owner has not edited;
- when every item of the plan is `Correct`, the catch rate is 1 whenever it is measured and there are no wrong recalls.

After a revoke the model keeps the earlier auto-confirms of that category confirmed. *Reading, Y18 (3):* invariant I5 can also be read as "they are no longer active once the window is revoked" (review finding 5). That is the owner's call for X1; T9 does not decide it.

With one category, 100% correct and no low-value items, the reference target earns autonomy right after the 58th accept (the `Earned` event directly follows that `Reviewed` entry). In every week after the week in which it was earned, the owner's `reviewed` count is lower than in every week up to and including that week (formal model §13, expected review load).

**R14, negative controls.** Each rule of R9, R10 and R11 has at least one test in which a broken timeline or a broken target is **rejected**. A buggy check must not pass by default. At least:
- earned at 50 clean accepts; earned twice;
- an auto-confirm in a locked category; in the wrong category; of an item already settled;
- a failed audit that is not followed by a revoke; a revoke that comes only after the next owner action;
- an audit of an item that was never auto-confirmed; a second audit of one item;
- a target that never audits (N ≥ 283) and one that audits everything;
- a learning update whose input is an unaudited auto-confirm; an unknown id; an item reviewed only later; loop number 5;
- a target that never recalls (catch rate 0) and one that recalls the wrong item (wrong recalls counted);
- a target that learns from its own recall prompt inside `ask`, before the owner answered (R7, R11);
- a recall of an unaudited auto-confirm that the gold labels call wrong: dismissed, counted as a wrong recall and not as caught (R2, R12);
- a skipped audit that is shown again: accepted by `check_l5` and counted once by `check_audit_rate` (R9, R10).

One end-to-end run is pinned, not left to chance (the shape of S18): on the reference target a category earns autonomy, a later audit fails, `Revoked` directly follows that `Reviewed` entry, and all three checks pass.

**R15, seeded runs.** A test runs fixed seeds, plus the seed from `tests/properties/support` (so a random seed can be used by hand), over several plan configs on the reference target, and asserts R13. The same seed gives the same timeline. Every config that is meant to unlock asserts that an `Earned` really happened, and a default-size plan of only `Correct`, not low-value items earns at least once. A run without any engine event must not count as proof of L5.

### Pending (visible, never silent)

**R16.** Each of these is a test with `#[ignore = "pending(<blocker>)"]` whose body panics, so it is listed by `--ignored --list` and can never pass by default:
- `pending(X1 earned autonomy)`: the real engine under `check_l5` and `check_audit_rate`; scenario S18.
- `pending(L1 learning loops)`: I9 on real `learning.updated` events; review load trending down through L1–L3.
- `pending(K1 recall)`: repeat-catch rate and wrong recalls on the real recall.
- `pending(X2 dogfood check)`: the decision 037 targets met before dogfooding.
- ~~`pending(owner Y19)`: review minutes per week.~~ Active since T9c (decision 056 §1).
- `pending(T6c golden set G3)`: sessions built from G1–G3 instead of synthetic ones.
- `pending(T6d golden set G4)` (was `owner Y19`; decision 056 §3): re-asks in new wordings from G4.

## Out of scope
- Sessions built from golden sets, and a judge that derives `Correct / PartlyRight / Wrong` from golden labels.
- The review-time model and the decision 037 pass bars (they belong to X1 and X2; the bars are the owner's).
- The owner switching a category or the whole of L5 off.
- The weekly digest and principle confidence (formal model §9; Y18).
- No `// covers:` tags: T9 proves the checks, not the engine. I9 stays pending in the coverage map until L1.
- `scripts/ci.sh` is not changed (protected). The T9 tests run on fixed seeds in CI (Y19 (4)).
- Layout: harness §1 names `evals/owner-sim/` for the L5 policies. T9 keeps its tests in `tests/owner/`, where the guard protects assertions (rules R2–R4 of `guard-tests.sh` cover `tests/**` only). The difference is put to the owner in Y19 (5); T9 does not edit harness §1.

## New dependencies
None. No `unsafe`, no network, no file access.

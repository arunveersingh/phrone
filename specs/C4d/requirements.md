# C4d — Requirements (bound the fold's loops, so a looping fault fails at once)

**Status of this file:** 2026-11-24. Implements an approved follow-up; no new decision.

**Tier:** 1 (decision 048 C: `core/src/objects.rs` is the propagator and the fold). Every gate of CLAUDE.md's definition of done applies.

**Serves:**
- decision 050, Consequences, last point: "A bound on `Fold::derive`'s passes and on the cycle search would make such a mutant fail at once; that is a separate tier-1 item (follow-up C4d)";
- decisions 047 and 048 B (mutation runs must be affordable; a mutant that loops costs a full timeout each);
- specs/C4/design.md, Results: the 12 loop mutants of the C4 full run (`Fold::reaches` line 579 ×2; `Fold::derive` lines 866, 898 ×3, 903, 905, 906 ×2, 909, 914);
- formal model §1 (state is a fold: every event either folds or is refused) and §6 (G7: the propagator is linear, $O(|V|+|E|)$);
- C3 R5 and R6 (I2: `supersedes` and `part_of` never close a cycle) — their checks are the cycle search bounded here.

## 1. Words used here
- **n**: the number of objects in the fold (`Fold::objs`, links included) when the loop starts.
- **A fault**: code that does not do what the rules above say (a bug, or a mutant). With correct code no bound below is ever reached; the bounds exist so a fault ends in an error instead of a hang.

## 2. Requirements

**R1, derivation settles within 2n + 1 passes.** `Fold::derive` runs at most `2n + 1` passes. If a pass would start after that, the fold stops and the event's `apply` returns an error that names the bound (the words "did not settle" and the limit). It never loops without end.
- *Why 2n + 1 is enough for correct code* (the proof is in design §2): within one derivation each object changes state at most twice, every pass but the last changes at least one object, and the last pass changes none.

**R2, the cycle search ends within n + 1 steps.** `Fold::reaches` (used by the `supersedes` and `part_of` cycle checks, C3 R5) takes at most `n + 1` steps (one step = one object taken from its work list). If it would take another, it stops with an error that names the bound (the words "did not end" and the limit).
- *Why n + 1 is enough:* each object enters the work list at most once (it is marked seen when added), and the start is the only entry not reached by a link.

**R3, what the caller sees.**
- A bound reached in `check` (R2) refuses the write: `Ledger::write` returns `Refused` with the bound's message, and nothing is appended — the same as any other refusal.
- A bound reached in `apply` (R1) is reported as `LedgerError::Replay { seq, reason }` with the bound's message: on `write`, the event is already stored (as for any `apply` error today), and `open` stops at that sequence number. The failing call returns an error and `open` refuses the stored ledger. As for any `apply` error today, the in-memory `Ledger` value is not poisoned: its fold stays part-derived and a later `write` on the same value is not refused for that reason (making `apply` atomic is out of scope, §3).

**R4, nothing else changes.** With correct code no bound is reached: every existing test passes unchanged, every accepted or refused event stays accepted or refused, and the derived states are the same. The extra cost is one counter per loop.

**R5, the bounds are explicit and tested on their own.** The two limits are computed by named functions of `n` (`2n + 1` and `n + 1`), and the counting is done by one small type that both loops use. Tests pin the limits' values and the counter's behaviour (it allows exactly the limit, the next step is an error naming the limit), so a fault in the bound itself is caught by ordinary tests, not only under mutation.

**R6, acceptance in the mutation run.** In the full mutation run of the changed core files (decision 050), none of the 12 mutants listed under "Serves" times out: each is caught (its loop now ends in an error that fails a test) or, if it no longer loops, is caught or explained like any other mutant.

## 3. Out of scope
- `Fold::propagate`'s breadth-first search: it keeps a seen set, and none of its mutants looped in the C3 or C4 runs. Bounding it is not needed for R6.
- `Fold::merges_lead_to`: already bounded by `n + 1` (C3).
- Making `apply` atomic (undoing the event when derivation fails). Not needed: a bound is reached only by a fault, and R3's fail-closed behaviour is the same as for any `apply` error today.
- Any change to the rules of derivation (C3 §5, C4 R6, R9) or of the cycle checks.

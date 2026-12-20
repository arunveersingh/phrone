# C4c — Requirements: the model draws Decision #8 as exclude / retract / forget

**Tier 2** (harness: reference model, generator, `CoreSut`, property tests; decision 048). No core change is planned. If the new draws show the core disagreeing with an approved rule, that fix is a tier-1 change of its own (or goes to the owner when the rule is unclear), not part of this item.

**Serves:**
- specs/C4 design, "Results", review finding 1 (known limit): excluded and retracted decisions are never drawn by the property tests, because `CoreSut` maps Decision #8 to forget.
- C3 decision 043 and requirements §5 Decision #8: three delete levels, `decision.excluded`, `decision.retracted`, `decision.forgotten`.
- C3 [Y22.5]: an excluded or retracted decision keeps its links as they are.
- C3 R18 / decision 046 [Y23.1]: a forget is also accepted on a Deleted decision that was excluded or retracted and not yet forgotten (state stays Deleted). A second forget is refused. Exclude and retract are taken only from Active, Needs review and Superseded.
- specs/C4 R1 (Decision #8, every level, is a change) and Q4 / decision 049 (forgetting an already excluded or retracted decision is not a change); C4 R7, R8 (Decision #8 clears the decision's flags).
- Invariant I6 (forgotten means gone) and C3 R16 / R16b (the core accepts exactly what the model accepts, same objects and states, also on refused events); C4 R19 (flags agree).

**Readings replaced (C3 §8b, implementer readings the owner may override; no new decision):**
- 8b point 2 ("in the property tests, Decision #8 is the forget level"): replaced by R1–R3 below.
- R18m's machine stays as approved: no `#8 Deleted → Deleted` row in either table. R18m gave the reason that in the model "Deleted already means forgotten". That reason no longer holds, so the forget of an excluded or retracted decision becomes a model rule beside the table (R3), as it already is in the core (`step_target`). The row-by-row table comparison is unchanged.

## Behaviour
- **R1, three levels drawn.** The generator draws Decision #8 from Active, Needs review and Superseded as one of: forget, exclude, retract. From Proposed and Rejected only a forget can be drawn (as today, still rare).
- **R2, the model knows the level.** A Deleted decision is forgotten or not:
  - forgotten after a forget;
  - not forgotten after an exclude or retract.

  A link with a not-forgotten Deleted end keeps its state, including Confirmed and History ([Y22.5]). Only a forgotten end takes a link to Content gone (Link #5). The text of a not-forgotten Deleted decision is not in the forgotten set that I6 checks.
- **R3, forget after exclude or retract.** WHEN a forget is applied to a Deleted decision that is not forgotten THEN the model accepts it:
  - the state stays Deleted and the decision becomes forgotten;
  - its Confirmed and History links go to Content gone, and their quotes join the forgotten set (R18 last bullet);
  - it is not a change, so no flags are raised (Q4);
  - it clears the decision's flags. A Deleted decision holds none, so nothing changes.

  WHEN a forget is applied to a forgotten decision THEN the model refuses it, as the core does.
- **R4, exclude and retract.** An exclude or retract is accepted only on a decision in Active, Needs review or Superseded, which then goes to Deleted. It is a change (C4 R1), so flags are raised through the `assumes` links confirmed before it. It clears the decision's own flags (C4 R7, R8). It is refused on any other object or state, as the core refuses it.
- **R5, the core sees the same.** `CoreSut` writes `decision.excluded` / `decision.retracted` for R4 and `decision.forgotten` for every forget, the R3 one included. After every event, the existing agreement properties hold with the new draws:
  - the model and the core accept the same events;
  - they report the same objects and states;
  - they report the same flags.

  The R16b probes also include exclude and retract on any id.
- **R6, kept text is found.** I6's property also checks the other side: the text of an excluded or retracted decision that has not been forgotten is still found by the store scan (C3 R2: only a forget destroys content).
- **R7, coverage.** At the fixed seed, the generator draws each level at least once from each of Active, Needs review and Superseded. It also draws at least one R3 forget, and at least one link that stays Confirmed or History with an excluded or retracted end.

## Out of scope
- `decision.included` (undoing an exclude) is not an event in C3 (Y22.3).
- Views that hide Deleted decisions (record spec 6.12) come with R1.
- Any change to the core.

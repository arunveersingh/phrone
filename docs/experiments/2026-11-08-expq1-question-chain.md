# Exp Q1: Question chain from sessions 1 and 2 (2026-11-08)

**Tests:** R1 in `docs/foundations/first-principles.md`: the same question can be recognised in different wordings, and decisions can be linked into a chain.
**Criteria:** `2026-11-08-expq1-criteria.md`, frozen before the run.
**Raw output:** `2026-11-08-expq1-question-chain-raw.md`.

## Result: **PASS**

| # | Check | Result |
|---|---|---|
| 1 | Automatic merges: both gRPC-vs-HTTP questions → one canonical question; the owner's repeated "how we decide… chain" question → one canonical question | **PASS.** Q27 covers 5 instances, including the assistant's restatements. Q72 covers the owner's two verbatim asks. |
| 2 | No false merges (owner check; at most 1 wrong) | **PASS.** The owner reviewed and judged the questions okay. The Q1 merge was the extractor's own doubt and the owner accepted it. |
| 3 | Decomposition of the "local vs cloud" compound question | **PASS.** Q42 splits into Q43 (meaning), Q44 (cost), Q45 (pros and cons) and Q46 (which features need an LLM). |
| 4 | Chain: Exp 1 → Exp 2 / 2b → scope → name matches the owner's understanding | **PASS.** Owner judged it okay. |

**Owner's verdict, verbatim:** "question seems okay". This was one overall rating, not a separate answer per check. It is recorded as a pass for checks 2–4. A failure found later in any of those groups reopens this result.

## Numbers

- 77 canonical questions from 2 sessions; 15 same_as groups; 9 part_of trees; 55 decisions; 3 findings (E1, E2, E2b) used as earlier answers.
- **Near-identical wording kept apart correctly:** the three "May I run it?" / "Shall I run it?" questions refer to different experiments.
- **Need B evidence:** Q27 (transport) was asked 4 times and Q74 (run R1) 4 times. Both are exactly the re-asking Phrone should stop.

## What it taught us (feeds decision 030)

1. **Scope matters as much as wording.** Questions with the same words but a different referent ("run *which* experiment?") must not merge. The canonical question needs a scope, not just a text embedding.
2. **Inferred questions are common.** 6 important nodes (Q11, Q21, Q31, Q53, Q56 and others) were never asked out loud. They must be marked `inferred`, and the owner confirms them like any other candidate.
3. **"Follows in time" ≠ "assumes".** The extractor declined to invent dependencies the owner never stated (§6.9 of the raw file). The model needs both: a hard `assumes` and a soft, unconfirmed sequence.
4. **Findings act as answers.** Experiment results (E1, E2, E2b) are what decision 028 rests on, so the `assumes` target must allow findings, not only decisions.
5. **Ambiguous approvals need a flag.** "I am okay wothout decisions on 010-013" rests 5 decisions on one typo. An approval whose meaning is uncertain should be stored as such and shown at review time.
6. **Assistant additions after an approval** (5% asks in 023, void-on-script-change in 025) were caught. Each decision needs to separate the part the owner approved from the parts added later.

## Limits

- n = 2 sessions, one owner, one extractor run (Claude, in session). The run was not blind: the extractor had been part of the conversations it read.
- The review was a light pass, not a line-by-line audit of all 15 groups.
- R2 (is resurfacing welcome?) and R3 (confirming costs < 2 min) are still untested.

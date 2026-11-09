# 030 — Question model: decisions answer canonical questions and form a chain

**Date:** 2026-11-08
**Origin:** owner-initiated idea ("we ask a question and get the answer of it and then ask next question on the basis of this"; "a question can be asked in many different ways… a single question in itself can mean a series of question"). The assistant proposed the structure. Approved after Exp Q1 passed ("question seems okay").

## Context
- Needs B (no re-deciding) and C (revisit when the basis changes) in `docs/foundations/first-principles.md` cannot be met unless the store knows **which question** a decision answered and **which earlier answers** it rests on.
- Exp Q1 (`docs/experiments/2026-11-08-expq1-question-chain.md`) rebuilt sessions 1 and 2 as 77 canonical questions, 15 merge groups, 9 decomposition trees and 55 decisions. All four checks passed.
- Prior art: IBIS (issue → position → argument) and truth-maintenance systems (a belief keeps its justifications, so retracting one flags what depended on it).

## Decision
1. **Two layers for questions.**
   - A *question instance* is the verbatim wording, who asked it, and where (evidence; never edited).
   - A *canonical question* has a short neutral wording, a **scope** (project, area, and referent where needed), and a status: open / answered / superseded.
   - Instances link to a canonical question with `same_as`. Merging needs the same meaning **and** the same scope.
2. **Typed links**, each with provenance and confirmation like any other candidate:
   - `part_of`: a compound question to its sub-questions.
   - `answers`: a decision to a canonical question.
   - `raises`: a decision or fact to the next question.
   - `assumes`: a decision to an earlier decision **or fact** it rests on (facts: decision 031).
   - `supersedes` / `reverses`: a new decision to an old one.
   - `follows`: soft, in time only; never used to flag "needs review".
3. **Inferred questions** (never asked out loud) are allowed, marked `inferred`, and need the owner's confirmation.
4. **Needs-review propagation.** When a decision is superseded or reversed, or a fact is revised or withdrawn, everything that `assumes` it (transitively) is marked "needs review". Nothing changes automatically. The owner re-confirms or revises each one.
5. **Recall uses the canonical question.** When a new instance matches an answered canonical question, Phrone shows "Decided on <date>: X, because Y. Still true?" (loop step ⑤).
6. **Approval quality is recorded.** Every decision keeps the approval quote. An ambiguous approval is flagged `approval: uncertain`, and parts added by the assistant after the approval are listed separately (`added_after_approval`).
   - *Clarified 2026-11-09 (owner, backlog Y3):* a clear approval stays clear when the assistant only adds to the plan afterwards; the additions are listed in `added_after_approval` and are never treated as approved. If an addition changes or contradicts a part that was approved, the decision is flagged `approval: uncertain` as well, because the approval no longer matches what is being done.

## Consequences
- Schema v0 gains §5.7 Question and Link, event kinds 6.22–6.24, and the replay rules for propagation (edited in place; still v0, decision 027 / "no bump before release").
- Capture in Phase 1 produces questions and links from the start, not only decisions (first-principles §8.2).
- The review queue shows question, answer, why, assumes and evidence together, so the owner checks the chain in one place.
- Graph indexes stay derived (decision 015). The links are stored as events; any graph view is rebuilt from them.
- R2 (resurfacing is welcome) and R4 (assumption links catch real staleness) are still to be tested in dogfooding.

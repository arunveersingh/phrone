# 044 — Eval runner matches extractions to golden labels by evidence quote

**Date:** 2026-11-11
**Origin:** backlog Y15 (T6). The owner chose option A.

## Decision
1. **Matching rule.**
   - Each golden item lists its turn and its verbatim evidence quote(s).
   - An extracted item matches when it cites the same turn and its quote overlaps a golden quote. Overlap is checked on normalised text, with at least a minimum number of words in common; the minimum is fixed in the T6 spec.
2. **Doubtful items are listed, never silently scored.** Unmatched and doubly matched items are listed for the owner to review.
3. **Matching is deterministic and free** (no LLM judge).
4. **First acceptance test.** The recorded outputs of Exp 2, 2b and Q1 already carry evidence quotes. Re-scoring them must reproduce the reported numbers.

## Consequences
- The thresholds in `evals/thresholds.toml` measure precision and recall under this rule.
- Paraphrase-only matches are not credited. If that proves too strict, an LLM judge for unmatched items only (option C) can be added later, as a new decision.

## Amendment (2026-11-11, owner)
Bulk approvals ("a", "I am okay with your recommendations") make several golden decisions share one owner turn and one quote. About 17 of Exp 2's 23 extracted items cite such a turn.
- **Tie-break:** within a shared turn, extracted and golden items are paired by overlap of content words between their statements. The pairing is deterministic and free.
- **Doubtful pairs are listed:** pairs that are still tied or close go to the owner, never silently scored.
- **Acceptance:** re-scoring Exp 2 gives recall 20/20 and precision 20/23 against the answer key. The 3 extra genuine owner decisions noted in the Exp 2 report are listed.

## Amendment 2 (2026-11-11, owner, from T6b)
- **Small typos are tolerated.** Normalised words match when equal, or when they differ by at most 1 edit (if the shorter word has 4–7 letters) or 2 edits (8 or more). A word of 3 letters or fewer must match exactly, also against a longer word (T6b review). An extractor that fixes the owner's typo ("everythign" for "eberythign") is not penalised. The match stays deterministic.
- **Assistant-only golden items are negatives.** They are left out of recall. Crediting one to the owner is counted by the `assistant_credited_to_owner_max = 0` bar.
- **G2 contents (owner):**
  - the five extra decisions of session 1 are included: Rust, the trace direction, a living plan with resume, a competitor survey first, and git;
  - the assistant-only parts of 004 (stack), 005 (mechanism), 006 and 007 (consequences) are separate items;
  - the name Phrone is an approved proposal.

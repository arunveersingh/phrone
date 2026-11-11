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

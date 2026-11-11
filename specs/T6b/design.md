# T6b — Design
- `eval.rs`: `words_match(a, b)` (Levenshtein with the length thresholds) used by `in_order`; recall excludes `assistant_only` gold; an assistant-only gold paired with an extracted item that has no origin is listed as doubtful.
- Tests: `harness/tests/eval.rs` (R1, R2, synthetic); `harness/tests/eval_g2.rs` (R3–R5, skips visibly without `.private/`).

## Owner-reviewed dry run (R5, 2026-11-11)
Exp 2b scored against G2:
- **recall 13/13, precision 13/14;**
- no assistant-only item credited to the owner; nothing doubtful;
- **pairs:** 001–D3, 002–D5, 003–D2, 004a–D7, 005a–D8, 007a–D11, 007b–D12, name–D14, rust–D1, trace–D4, plan–D9, survey–D10, git–D13;
- **unpaired:** D6, which duplicates 003 ("ship that engine to public world");
- **assistant-only items** 004b, 005b, 006 and 007c: all unpaired, as they should be.

D7 pairs only because of the typo rule (the extractor wrote "everythign"; the owner wrote "eberythign").

## Review and mutation results
- **Review (read-only):** the core was found correct. Fixed with tests first:
  - **F1:** the shorter word sets the typo allowance, so "can" never matches "cant";
  - **F2:** assistant-only credit counts even when the pair is doubtful;
  - **F3:** insertion and deletion typos are tested;
  - **F4:** dry-run values are recorded here.
- **Mutation testing** (`eval.rs`, against the eval tests):
  - Run 1: 5 missed, all redundant code. The doubtful reasons were simplified to one message per pair, and a redundant check was removed from the typo rule.
  - Run 2: 150 tested, 143 caught, 7 unviable, 0 missed.

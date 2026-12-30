# 077 — A cassette's question quotes name their turn

**Date:** 2026-12-09
**Origin:** T6c independent review, finding H1 (Y32). The assistant recommended option A; the owner chose it ("i am okay with your recommendation").

## Context
In T6c's first format, an extracted question's quotes were plain strings, located in any turn that holds them. Two problems followed:
- **Identical wordings in different turns.** "May I run it?" is verbatim in S2-43 (Q66) and S2-45 (Q67), the first "deliberately not merged" pair of Exp Q1. An extractor merging them could only be scored doubtful, never wrong, so pre-registered criterion 2 could not catch the case it names.
- **Repeats.** The same quote given twice counted as two wordings, so any single-wording question could be made a "correct merge" and push merge precision past its bar.

Options were: (A) every question quote names its turn; (B) count distinct located turns, quotes still without turns; (C) keep the rule and accept the doubtful cases.

## Decision
1. In a cassette, each quote of a question is `{"turn": <n>, "quote": "…"}` (turn numbered as golden evidence is). A plain string is a load error for questions.
2. A question quote is located only in its named turn; a quote not found there is unlocated. Question pairing (T6c R3) and merges (R4) use only the named turn.
3. A **wording** is a distinct `(turn, normalised quote)`; a repeat is one wording. A merge has two or more distinct located wordings.
4. Decision items keep plain-string quotes (T6 R3); G1 and G2 cassettes are unchanged.

## Consequences
- T6c R2 and R4 amended; the converter writes turns for the Exp Q1 cassette (Q28, Q29, Q72 keep their repeated text, now as wordings in different turns).
- Merges of identical text across turns (Q66/Q67) are scored, and flagged `not_same_as` when the golden set says so.
- A live extractor (E1d) must keep the turn of every question wording it reports.

*Numbering:* written as 066 on the T6c branch on 2026-12-09; main took 066 (Touch ID through objc2) meanwhile, so it is filed as 077 when T6c was rebuilt over main on 2026-12-29.

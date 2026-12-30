# T6c — Requirements (golden set G3: questions, merges, part_of, assumes)

**Serves:**
- `spec/test-harness-v0.md` §5 (G3 from Exp Q1; bars `merge_precision_min` 0.93 and `assumes_precision_min` 0.85, already in `evals/thresholds.toml`);
- Y17, answered by the owner on 2026-11-22 (all recommendations A; recorded in the backlog item note): merge precision per group; `assumes` precision on direct links only; part_of reported without a bar; G3 holds everything in the raw file;
- decision 044 (matching by evidence quote, both amendments), decision 031 (experiment results are `fact` items), decision 030 (every decision answers a question);
- Y10 (inputs stay private);
- `docs/experiments/2026-11-08-expq1-question-chain-raw.md` (the labels) and `-criteria.md` (pre-registered criteria 1 and 2).

**Tier 2** (decision 048: harness and evals). Tests first by the implementer, one independent review, no mutation run. The golden file is a protected path: it is written as a draft, reviewed by the owner, and moved into `evals/golden/` only with the owner's approval file and trailer.

## Behaviour (module `phrone_harness::eval`; T6 and T6b rules unchanged)

**R1, G3 format.** A golden set may carry, besides `items`:
```json
{"questions": [{"id": "G3-Q27", "statement": "…", "inferred": false,
                "wordings": [{"turn": 212, "quote": "…"}]}],
 "not_same_as": [["G3-Q66", "G3-Q67"]],
 "part_of": [{"child": "G3-Q13a", "parent": "G3-Q13"}],
 "links": [{"from": "G3-D6", "kind": "assumes", "to": "G3-D5"}]}
```
- `items` holds the decisions (kind `decision`, with origin) and the facts (kind `fact`, origin null) that decisions assume (decision 031).
- Every link and part_of end, every `not_same_as` id, names an id of the set; an unknown id is a load error. A question may not be its own parent; part_of has no cycle.
- G1 and G2 have none of the new keys and load unchanged.

**R2, cassette format.** A cassette may carry `questions` (`{id, statement, quotes}`) and `links` (`{from, kind, to}`, ids of the cassette's items or questions). Old cassettes load unchanged. **Decision 077:** each question quote is `{"turn": n, "quote": "…"}` and is located only in its named turn; a plain string is a load error for questions. Duplicate ids (within items, within questions, or one id in both) are load errors, in a cassette and in a golden set; a non-boolean `inferred` is a load error.

**R3, question pairing.** Extracted questions pair with golden questions by the T6 rules (R4 of T6 and R1 of T6b), with each golden wording as an evidence quote. Question recall and precision are reported without a bar; inferred golden questions are left out of the recall denominator and listed when missed (they are A's reading, not words in the transcript).

**R4, merge precision (Y17 point 1).**
- A **wording** of an extracted question is a distinct `(turn, normalised quote)` among its quotes (decision 077: a repeat is one wording). It **belongs** to golden question G when it is located in its named turn, that turn is one of G's wording turns, and one of the two quotes contains the other (T6 containment, minimum size, typo tolerance).
- A **merge** is an extracted question with two or more distinct located wordings.
- A merge is **correct** when one golden question owns every one of its located wordings. Otherwise it is wrong, and listed with the golden questions it spans; a wrong merge that spans a `not_same_as` pair is marked as such (pre-registered criterion 2).
- A located wording that belongs to no golden question, or to more than one, makes the merge doubtful: listed, not scored.
- **merge precision** = correct merges / scored merges; n/a with no scored merge.

**R5, `assumes` precision (Y17 point 2).**
- An extracted `assumes` link is **scored** when both ends are paired (decision or fact items by T6 pairing; question ends never, since `assumes` joins decisions and facts).
- It is **correct** when the golden set has the same direct link between the paired golden ends. A link that only follows a golden chain (A assumes B assumes C, extracted A assumes C) counts wrong and is listed as `chain_only`.
- A link with an unpaired end is listed, never scored.
- **assumes precision** = correct / scored; n/a with nothing scored.

**R6, part_of precision (Y17 point 3).** Same rule as R5 over `part_of` links between paired questions; reported, no bar.

**R7, thresholds.** `check` reads the existing keys `merge_precision_min` and `assumes_precision_min`; an n/a metric is "not measured", never passed. No change to `evals/thresholds.toml`.

**R8, golden set G3** (draft `specs/T6c/G3.draft.json`; after owner approval `evals/golden/G3.json`).
- Input: `sessions-1-2.txt` (sha256, private).
- Converted from the raw file by a script kept in the repo (`scripts/expq1-to-g3.py`), so the owner can re-run it:
  - **questions:** all 93 rows of §1; the wordings are the quoted texts of the instances column, located by their S-id turn; a row marked inferred keeps `inferred: true` and takes its quote from the "(implicit in …)" text.
  - **not_same_as:** the pairs listed under "Deliberately not merged" (§2), each group expanded to pairs.
  - **part_of:** the 9 trees of §3 (Q59–Q63 expanded to five children).
  - **decisions:** D1–D55 of §4 with the origin's first word; statements from the answer column. **facts:** E1, E2, E2b (decision 031, `kind: experiment`).
  - **links:** every `assumes` entry of §4 (D and E ids; text in brackets dropped).
  - **evidence of decisions and facts:** a verbatim quote from the evidence turn: the owner's words for decisions, the assistant's report for facts. Quotes reused from G1 and G2 where the same decision is labelled there; otherwise written from the transcript and listed for the owner.
- The harness spec line for G3 is corrected to the real counts.
- Every evidence quote is checked to be in its turn: owner decisions cite USER turns (a Grok text pasted by the owner is inside a USER turn).

**R9, acceptance** (runs only where `.private/eval-inputs/` exists; otherwise a visible SKIP, never a silent pass).
- G3 loads, its input hash matches, every quote is located in its turn.
- Pre-registered criterion 1: the two gRPC/HTTP owner wordings (S2-4, S2-18) are wordings of one golden question; so are the two verbatim chain questions (S2-56, S2-66).
- A cassette converted mechanically from the raw file (`evals/cassettes/expq1.json`: its questions with their instance quotes, its decisions with the G3 evidence turn quotes, its `assumes` links) scores merge precision 1.0, `assumes` precision 1.0, part_of precision 1.0. This checks the scorer and the conversion agree; it is not a quality claim, since G3 was made from that output.
- The mode-none cassette (E1a R19) for G3 is generated and scored, with whatever result; recorded in design, not asserted beyond loading.

## Out of scope
- Settling the 17 doubts of §6 (the owner's, label by label, before G3 moves into `evals/golden/`).
- G4 (T6d), the linker (E1d), live recording.

## New dependencies
None (`serde_json`, `sha2` already in the harness). The converter script is Python 3, standard library only, like `scripts/board.py`.

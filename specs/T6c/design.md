# T6c — Design

## 1. Types (added to `phrone_harness::eval`; existing fields unchanged)
```rust
pub struct GoldQuestion { pub id: String, pub statement: String, pub inferred: bool, pub wordings: Vec<Evidence> }
pub struct Link { pub from: String, pub kind: String, pub to: String }
// GoldSet gains: questions: Vec<GoldQuestion>, not_same_as: Vec<(String, String)>,
//                part_of: Vec<Link> (kind "part_of", from = child, to = parent), links: Vec<Link>
pub struct CassetteQuestion { pub id: String, pub statement: String, pub quotes: Vec<String> }
// Cassette gains: questions: Vec<CassetteQuestion>, links: Vec<Link>
pub struct WrongMerge { pub question: String, pub owners: Vec<String>, pub not_same_as: bool }
pub struct MergeReport { pub correct: Vec<String>, pub wrong: Vec<WrongMerge>, pub doubtful: Vec<String> }
pub struct LinkReport { pub correct: Vec<String>, pub wrong: Vec<String>, pub chain_only: Vec<String>, pub unscored: Vec<String> }
pub struct QReport { pub question_pairs: Vec<Pair>, pub question_recall: Option<f64>, pub question_precision: Option<f64>,
                     pub missed_inferred: Vec<String>, pub merges: MergeReport, pub merge_precision: Option<f64>,
                     pub assumes: LinkReport, pub assumes_precision: Option<f64>,
                     pub part_of: LinkReport, pub part_of_precision: Option<f64> }
pub fn score_q(gold: &GoldSet, cassette: &Cassette, transcript: &[Turn]) -> QReport;
pub fn check_q(report: &Report, q: &QReport, t: &Thresholds) -> BTreeMap<String, Verdict>; // check + merge/assumes keys
```
- Missing keys load as empty, so G1, G2 and the old cassettes are untouched. `load_gold` validates ids (R1).
- `Report` and `score` are unchanged (tests build `Report` literally; a new field would mean editing them). `score_q` reuses the item pairing code on a view of questions as items (statement, wordings as evidence), so R3 has no second matcher; doubtful pairs map no link end. `check_q` is `check` plus `merge_precision_min` and `assumes_precision_min`. A cassette link naming an id the cassette does not have is a load error. Link kinds other than `assumes` and `part_of` are ignored.

## 2. Merge scoring (R4)
For each extracted question with two or more quotes located in the transcript: for each located quote, the set of golden questions it belongs to (located in one of their wording turns, containment either way). Any quote with an empty or multi-member set → doubtful. Else, one owner for all → correct; else wrong, with the owners, flagged when two owners form a `not_same_as` pair.

## 3. Link scoring (R5, R6)
Map each extracted end through the pairs (items for `assumes`, questions for `part_of`); doubtful pairs do not map. Both mapped → scored: present in the golden direct links → correct; reachable through golden links of the same kind → wrong and `chain_only`; else wrong. Otherwise unscored. Ids in reports are `from->to` of the extracted link.

## 4. G3 conversion (`scripts/expq1-to-g3.py`)
Reads the raw file and the private transcript, writes `evals/golden/G3.json` (the draft `specs/T6c/G3.draft.json` until the owner approved it on 2026-12-30, Y33; and the cassette `evals/cassettes/expq1.json`). Turn numbers come from the transcript's `### S1-n` headings, by the same rule as `parse_transcript`. Decision and fact quotes come from a table in the script (`EVIDENCE`), one entry per D/E id, written by reading the turn; each is checked to be in its turn before writing. The script fails on any quote it cannot locate, so a draft never holds an unchecked quote.

## 5. Files
- Tests: `harness/tests/eval_q.rs` (R1–R7, synthetic), `harness/tests/eval_g3.rs` (R9; reads `evals/golden/G3.json` since the approval commit, which moved the draft there).
- Protected: only `evals/golden/G3.json`, written last with the owner's approval file and trailer.

## 6. Results (2026-12-09)
- **Scorer:** 29 synthetic tests (`eval_q.rs`) pass; T6, T6b and E1a eval tests unchanged and green.
- **G3 draft** (`scripts/expq1-to-g3.py`): 93 questions (21 with several wordings, 11 inferred), 10 not_same_as pairs, 30 part_of links in 9 trees, 55 decisions, 3 facts, 39 `assumes` links. Every quote is verbatim in its turn (exact match, as G2's check); decisions cite USER turns, facts ASSISTANT turns.
- **Converter notes for the owner:**
  - Three rows write a repeated wording as "(same text)" (Q28 S2-4, Q29 S2-4, Q72 S2-66): the wording is the previous instance's text, located in the later turn. With them, 21 questions have several wordings, as Y17 counted.
  - Q11's raw wording "everythign" is "eberythign" in the transcript; G3 holds the verbatim text, the cassette the raw one.
  - Q59, Q60, Q62, Q63 take their wording from the red-team findings F2, F1, F4, F3 in S2-41 (assistant text).
  - Decision quotes: 37 reused from G1/G2 (same decision, same owner words, located by content in `sessions-1-2.txt`; D42–D48 share G1's "a"), 18 written from the transcript (D1, D8, D10, D13, D14, D16–D18, D23, D40, D41, D49–D55). Bulk approvals share one quote, as in G1 (decision 044 amendment): S2-20, S2-34, S2-36, S2-42, S2-48 per numbered decision ("004 - ok" …), S2-70.
  - Facts E1, E2, E2b (decision 031, `kind: experiment`) cite the assistant's result line in S2-43, S2-45, S2-47.
- **Acceptance (R9):** the mechanical cassette scores items recall 1.0 and precision 1.0 with no doubtful pair; questions recall and precision 1.0; merges 21 correct, 0 wrong, 0 doubtful (merge precision 1.0); `assumes` 39 correct (1.0); part_of 30 correct (1.0). Criterion 1 holds in the labels (S2-4/S2-18 and S2-56/S2-66 each one question).
- **Mode none on G3:** 2 items, 1 pair (doubtful), recall 0.000, precision 0.000. Expected: the rules find approvals of proposals, and sessions 1–2 hold few of the shapes they look for; recorded, not a bar.

## 7. Review (independent, 2026-12-09)
- **H1** question quotes carried no turn: identical text in two turns (Q66/Q67 "May I run it?") could only be doubtful, never a wrong `not_same_as` merge, and a repeated quote counted as a merge. Owner chose option A (Y32, **decision 077**): each question quote names its turn, is located only there, and a repeat is one wording. R2, R4 amended; converter writes turns.
- **M1** the G3 acceptance test asserted only precisions; it now asserts the counts (21 merges, 39 assumes, 30 part_of correct), item and question recall and precision 1.0, and nothing doubtful, unscored or unlocated.
- **M2** test that a doubtful pair maps no link end. **L2** a non-boolean `inferred` is a load error. **L3** duplicate ids (items, questions, or both) are load errors in sets and cassettes. **L6** test for part_of `chain_only`. **L4** harness spec line: 18 of the 21 multi-wording questions are the raw file's same_as groups (its "Q49 / Q50 / Q51 / Q52" bullet is four).
- Tests for 077 and the findings were committed before the code (6ca980f); they failed then by not compiling (the quote type changed), not one by one.
- **Recorded, not changed:**
  - **L1** a compound question's wording contains its parts' (Q13 ⊃ Q13c in S1-18, Q36 ⊃ Q36a in S2-12, Q71 ⊃ Q71a, Q71b in S2-54), so a merge touching those parts is doubtful by construction (R4's containment either way). For the owner's G3 review.
  - **L5** E1's statement ("about 5 a week", from the raw file) and its quote ("about 3–5") differ slightly; the quote supports it.

## Owner review and rebuild over main (2026-12-29)
- **Y33 answered:** the owner confirmed all 18 decision statements written from the transcript and the numbered proposals ("I am agreeding with proposal for all"), with the assistant's calls: Q59–Q63 wordings accepted, compound questions kept, and L5 resolved by changing E1's statement to "about 3–5 real owner decisions a week" (`STATEMENT_FIXES` in the converter; the raw experiment file keeps its wording). Regenerating changed only that statement, in the draft and the cassette.
- **Rebuilt as one commit over main** (the guard reads a merge commit's protected changes against its first parent). `harness/src/eval.rs` merged three-way with E1b's changes, no conflict.
- **Decision 066 renumbered 077:** main took 066 (Touch ID through objc2) after this branch wrote its own; every reference here is updated, and the tests `d066_*` are now `d077_*`.
- **Still to do after CI:** the owner's approval file to copy the draft into `evals/golden/G3.json` (protected), and the commit with the owner's trailer.
- **CI run 3 (2026-12-29, rebuilt branch):** fmt, clippy, test (2581 passed), deny, guard, coverage PASS; harness FAIL in one nested case: `r10_s12_daemon_down_whole_session_against_phroned` timed one capture at 62 ms against 50 ms while the nested runs shared the machine (the same run's main test gate passed it; 5/5 alone). Not on T6c's path (eval scorer, converter, data). Added to `scripts/load-sensitive.txt` under decision 072 (skipped only in nested and mutation runs, never weakened); guard and harness re-run.
- **Guard + harness re-run (2026-12-29):** guard PASS; harness FAIL on two things, both fixed: (1) the new load-sensitive entry was missing from `.cargo/mutants.toml` (load_sensitive_test R6), added; (2) a race in R1a's test helper: `fix2_other_uid_is_refused_without_a_check` set a read timeout after the daemon had already refused and closed, and macOS gives EINVAL then (as V1d found); the helper now accepts `InvalidInput` there as the CLI does (a read cannot block on a closed peer; every assertion unchanged). R1a's route tests 3/3, load_sensitive_test 12/12; harness re-run.

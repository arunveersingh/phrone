# T6 — Requirements (eval runner, scoring, thresholds, G1)

**Serves:**
- `spec/test-harness-v0.md` §5 (L4 extraction evals, starting thresholds, cassette replay in CI);
- decision 044 (matching by evidence quote, with the statement-overlap tie-break amendment);
- decisions 027 (prove it first) and 035 (test harness first);
- Y10 (inputs stay private);
- the Exp 2 report (`docs/experiments/2026-11-08-exp2-conversation-extraction.md`).

**Scope (owner split, 2026-11-11):** T6 builds the runner, the golden-set format, scoring, thresholds, cassette replay, and golden set G1. G2 is T6b and G3 is T6c.

## User-visible behaviour (module `phrone_harness::eval`)

**R1, transcripts.**
- A transcript is split into turns at lines starting `### `. Turns are numbered from 1 in order.
- A heading such as `### S1-3 USER` also carries the id `S1-3`, and the role is the last word (USER or ASSISTANT).

**R2, golden set format** (`evals/golden/<set>.json`, owner-approved, protected):
```json
{"set": "G1",
 "input": {"name": "session2-conversation.txt", "sha256": "<hex>"},
 "items": [{"id": "G1-010", "kind": "decision", "statement": "…",
            "origin": "owner_initiated | owner_approved_proposal",
            "evidence": [{"turn": 7, "quote": "…verbatim owner words…"}]}]}
```
- Loading checks the input's SHA-256 against the private file in `.private/eval-inputs/`. A mismatch or a missing input is an error, never a silent pass.

**R3, cassette format** (`evals/cassettes/<name>.json`): a recorded extractor output.
```json
{"set": "G1",
 "extractor": "exp2 sub-agent",
 "items": [{"id": "D3", "statement": "…", "origin": "…" | null,
            "quotes": ["…"]}]}
```
- Replay scores it without calling any model. CI never calls a model.

**R4, matching** (decision 044 and its amendment).
- Text is normalised: lowercase, every non-alphanumeric character becomes a space, and whitespace is collapsed.
- **Locating quotes:** an extracted quote is located in every transcript turn that contains it after normalisation. A quote found in no turn makes the item "unlocated" (listed).
- **Ellipses** (`...` or `…`) in a quote mark a gap. The quote splits into fragments; it is located in a turn only when every fragment appears there, in order, as whole words. One quote contains another when every fragment of the first appears in the second, in order. Quotes are normally shortened with ellipses, so this is not tuning to a result.
- **Candidates:** an extracted item E is a candidate for golden item G when some quote of E is located in a turn that is also one of G's evidence turns, and one normalised quote contains the other.
- **Minimum match size (044 point 1):** the shorter of the two quotes in a containment must have at least min(3, words of the longer quote) words, counting all fragments.
- **Turns:** a turn starts only at `### <id?> USER` or `### <id?> ASSISTANT`. Any other `### ` line is text inside the turn.
- **Pairing:** within the candidates, pairs are made one-to-one by content-word Jaccard overlap of the statements. Stopwords are removed. Pairs are taken highest score first.
- **Listed for review, never silently scored:**
  - a pair whose score is below 0.10;
  - a pair within 0.02 of an alternative for the same item;
  - a pair where either item's best candidate went to another item (review finding 8);
  - unlocated items.
- **Doubtful pairs do not count** toward any metric (review finding 1).

**R5, metrics.**
- **Decision recall** = paired golden / all golden.
- **Precision** = paired extracted / all extracted.
- **Origin accuracy** over pairs where both sides carry an origin, otherwise reported as n/a.
- **Assistant-only items credited to the owner:** a count. It is n/a when the cassette carries no origins, or when the golden set has no `assistant_only` items (review finding 3).
- The report lists every unpaired item on both sides and every doubtful pair.

**R6, thresholds** (`evals/thresholds.toml`, owner-approved, protected).
- The bars come from harness §5:
  - decision precision ≥ 0.95;
  - recall ≥ 0.85;
  - origin accuracy ≥ 0.90, with 0 assistant-only items credited to the owner;
  - merge precision ≥ 0.93;
  - recall precision ≥ 0.95;
  - assumes precision ≥ 0.85.
- `check(report, thresholds)` passes or fails per metric. A metric reported as n/a is listed as "not measured", never as passed.
- The thresholds file is strict (review finding 5): an unknown key, a key ending in neither `_min` nor `_max`, a duplicate key, or a non-finite value is an error.

**R7, golden set G1.**
- 23 decisions: 008–027, plus the 3 genuine owner decisions the Exp 2 report found outside the key (phasing, no version bump before release, register names later). The 3 were added on 2026-11-11 by the owner's decision.
- Statements come from the decision titles and origins from each decision file's Origin line.
- Evidence is the owner's approving turn and verbatim quote in `session2-conversation.txt`.
- The owner reviews the labels before merge.

**R8, acceptance.**
- **Conversion rules for the cassette:**
  - the quotes are the text inside straight double quotes in the evidence column;
  - "same as Dn" and "approved with Dn" add Dn's quotes.
- A cassette `evals/cassettes/exp2.json` is converted mechanically from `docs/experiments/2026-11-08-exp2-extracted-raw.md`: 23 items, with "same as Dn" evidence resolved to Dn's quote.
- Scoring it against G1 must give **recall 23/23** and **precision 23/23**, with no doubtful pairs. The thresholds check passes for precision and recall, and origin and assistant are NotMeasured.
- Every golden evidence quote must be found in its turn, and that turn must be USER (review finding 4).
- Any doubtful pairs are listed for the owner.
- This test runs only where `.private/eval-inputs/` is present. Without the inputs it is skipped with a visible message (inputs are private, Y10), never a silent pass.

## Out of scope
- G2 (T6b) and G3 (T6c).
- Recording new cassettes with a live LLM (that needs E1).
- The nightly live run.

## New dependencies
- `serde_json` is already in the harness.
- TOML for thresholds: a small hand parser for the flat `key = number` format, so the `toml` crate is not added. Noted here.

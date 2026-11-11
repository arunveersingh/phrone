# T6b — Requirements (golden set G2, runner amendments)

**Serves:**
- `spec/test-harness-v0.md` §5 (G2: "8 key items; assistant-only items marked");
- decision 044 amendment 2 (typo tolerance, assistant-only items as negatives, G2 contents);
- Y10 (inputs private);
- the Exp 2b report (`docs/experiments/2026-11-08-exp2b-unlabelled-transcript.md`).

## Behaviour

**R1, typo-tolerant words** (044 amendment 2).
- When a quote is located in a turn, or one quote is checked as contained in another, normalised words match if they are equal, or within a Levenshtein distance of 1 (shorter word 4–7 letters) or 2 (shorter word 8 or more). A word of 3 letters or fewer must be equal, also against a longer word. Crediting an assistant-only item to the owner counts even if that pair is doubtful (review F2).
- Fragment order and the whole-word rules are unchanged.

**R2, assistant-only items are negatives.**
- Golden items with origin `assistant_only` are left out of the recall denominator and never count as recalled.
- If one is paired with an extracted item that carries an owner origin, the pair counts in `assistant_credited_to_owner`.
- If one is paired with an extracted item that has no origin, the pair is listed in `doubtful`.
- An extraction paired with an assistant-only item does not count toward precision: extracting an assistant-only decision as the owner's is the error G2 exists to catch.

**R3, golden set G2** (`evals/golden/G2.json`, owner-reviewed, protected).
- Input: `session1-conversation.txt` (sha256).
- **Owner items:**
  - 001, generic;
  - 002, the engine is the product;
  - 003, ship publicly as open source;
  - 004a, the UI is the product;
  - 005a, view, filter, add and delete from the UI;
  - 007a, embeddable infrastructure;
  - 007b, business use cases;
  - the name Phrone, an approved proposal;
  - the five extra decisions: Rust, the trace direction, a living plan with resume, a competitor survey first, and git.
- **Assistant-only items:**
  - 004b, the Rust daemon and Tauri stack;
  - 005b, append-only events and three-level delete;
  - 006, reuse standards;
  - 007c, Apache-2.0, multi-principal and SDKs.

  Each takes its evidence from the assistant turn that proposed it.
- Every evidence quote is checked to be in its turn. Owner items cite USER turns; assistant-only items cite ASSISTANT turns.

**R4, the cassette** `evals/cassettes/exp2b.json` is converted from `docs/experiments/2026-11-08-exp2b-extracted-raw.md`:
- 14 items;
- the origin from each item's `origin:` line (the first word);
- the quotes from the straight-double-quoted text in its `evidence:` line.

**R5, acceptance.**
- Scoring the cassette against G2 gives `assistant_credited_to_owner == 0`.
- The recall, precision and pairs are whatever the dry run shows and the owner reviews. They are recorded in `design.md` and asserted by the test. The rules are never tuned to reach a number.

## Out of scope
G3 (T6c).

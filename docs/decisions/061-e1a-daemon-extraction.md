# 061 — E1a: the daemon extracts, proposals go to the project's store, mode none is gated on safety

**Date:** 2026-12-07
**Origin:** the assistant proposed three questions with recommendations after a survey of the code for E1a's spec. The owner chose every recommendation.

## Context
- Only `phroned` writes the stores; it has one writer thread. The CLI never opens a store.
- The socket offers only `GET /v0/health` and `POST /v0/turns`. Nothing reads turns or writes proposals.
- The daemon writes only `turns.db` today. `global.db` and the project stores are opened and checked, never written.
- So far every captured turn comes from a project that is not registered in `projects.toml`.
- The L4 bars (`evals/thresholds.toml`) were set for extraction by a model. In mode none, rules will likely not reach decision recall 0.85.
- The eval transcripts are on the owner's machine only (`.private/`, ignored by git), so CI cannot run extraction on them.

## Decision
1. **The daemon extracts.**
   - `phroned` gets an extraction job on its writer thread.
   - `phrone extract` asks for it over the socket through one new route, `POST /v0/extract`.
   - Only the verified `phrone` binary may call the route: the caller's executable hash must equal the expected shim (decision 052). Any other caller is refused.
   - Proposals are written by the daemon with actor Phrone and provenance `engine`.
   - The daemon stays the single writer.
2. **A proposal goes to the store of its turn's project.**
   - If the project is registered in `projects.toml`, the proposal goes to that project's store.
   - If it is not, the proposal goes to `global.db` (decision 036).
   - A proposal moves to another store only by being extracted again.
3. **The bars for mode none.**
   - Gated: decision precision ≥ 0.95, and no assistant-only item credited to the owner (0).
   - Reported, not gated: recall and origin accuracy.
   - `evals/thresholds.toml` is unchanged. It stays the bar for the model modes (E1b, E1c). E1a's spec states which bars apply to each mode.
4. **Rules only for explicit recommendations (same day, after a measurement).**
   - A Python run of the draft rules over the two private transcripts gave 2 candidates on G1 (at most 1 correct) and 0 on G2. One false positive was "May I run it?" → "run it": permission to act, not a decision.
   - The owner chose conservative rules. "Shall I", "Should I", "May I", "Want me to" and "Do you want me to" are not markers.
   - The precision bar applies whenever mode none proposes anything. An empty result is reported, not failed.
   - With these rules, both transcripts give 0 candidates. Mode none proposes very little on real sessions. Extraction quality comes with E1b.

## Consequences
- The API subset that ships grows by one route. Its caller check reuses D1's peer identity. Decision 051's owner channel is unchanged, because extraction only proposes and confirms nothing.
- For the first time, the daemon writes into `global.db` and project stores, with engine proposals only.
- Extraction output is recorded as cassettes. CI scores the committed cassettes, so the result is the same on every run. An owner-run test rebuilds them from the private transcripts and checks that they match.

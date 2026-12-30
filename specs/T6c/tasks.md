# T6c — Tasks
1. Tests first (`eval_q.rs`, synthetic data): R1 load and validation, R2 cassette, R3 question pairing, R4 merges (correct, wrong, not_same_as, doubtful, n/a), R5 links (correct, chain_only, wrong, unscored, n/a), R6 part_of, R7 thresholds.
2. Implement in `eval.rs` until green; T6/T6b/E1a eval tests unchanged and green.
3. Converter script; evidence table for D1–D55 and E1–E2b; draft G3 and the expq1 cassette; harness spec count line.
4. `eval_g3.rs` (R9) against the draft; mode-none result recorded.
5. CI, one independent review, fix findings test-first.
6. Owner: review the G3 draft (quotes written from the transcript, Q59/Q60/Q62/Q63, the facts, the 17 doubts); approval file; move the draft to `evals/golden/G3.json` with the trailer; merge.

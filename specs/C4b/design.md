# C4b — Design

## Modules and interfaces
- `core/src/objects.rs`, `Fold`:
  - `flags: BTreeMap<(String, String), Raised>` where `Raised { seq: u64, tree: usize }` (the decision and cause are the key).
  - `trees: BTreeMap<usize, Tree>`, `Tree { cause: String, parent: BTreeMap<String, String>, live: usize }`: one per propagation that raised at least one flag. `parent` holds the BFS parent of every decision on a raised flag's path (R2: at most one entry per reached decision). `live` counts the flags still pointing at it; at 0 the tree is removed (R3).
  - `propagate` builds the BFS exactly as today, raises the same flags, and stores the parent map of the reached decisions in a new tree (only when it raised a flag). It no longer builds `path`.
  - `flags()` rebuilds each `Flag { decision, cause, seq, path }` by following `parent` from the decision to the cause (R1). The public `Flag` struct is unchanged.
  - The `retain` that clears a decision's flags decrements `live` of each removed flag's tree and drops trees at 0 (R3).
  - `pub(crate) fn stored_ids(&self) -> usize` (test support): ids held in all trees' parent maps (R2, R3).
- `core/src/ledger.rs`: unchanged (reads `fold.flags()`).

## Data (tables / events touched)
None: flags are derived (decision 049); replay rebuilds trees as it rebuilds flags today.

## Failure modes and how they are handled
- A parent chain that does not reach the cause would be a bug: `flags()` stops at a missing parent, and the property tests compare every path with the reference model (`harness/src/gen.rs`), which keeps building full paths.

## Tests that prove it (test name → requirement)
- Existing C4 tests (`core/tests/ledger_c4.rs` and others), the model-based property tests (`harness`, I7) and replay tests: unchanged and green (R1, R4).
- New, in `core/src/objects.rs` unit tests (they need `stored_ids`): a chain of depth n (e.g. 500) stores ≤ 2n ids after one propagation (R2), where the old scheme stores about n²/2; after every flag of a change is cleared, `stored_ids` returns to what it was before the change (R3); a decision flagged by an earlier change keeps that change's path after a later change with the same cause (R4).
- `r3_deep_chain_and_wide_fan_in` (2,000 deep): unchanged assertions; its time is printed before and after.

## Measured (2026-12-20, debug build, this Mac)
- `c4b_flag_storage` R2, chain of 500: stored ids after one propagation 125,750 before, ≤ 1,002 bound after (one parent link per reached decision, about 500).
- `r3_deep_chain_and_wide_fan_in` (2,000 deep, 200 fan): the test takes ~27 s either way; ~23 s is building the chain (writes). Its "two propagations" step, which also reads `flags()` several times, went from 2.5 s to 4.2 s (three runs each): a read now rebuilds every path through map lookups where it cloned stored paths before. `Flag.path` is a full list, so a read of a deep chain still produces about n²/2 strings; writes do not read flags (`state_digest` is computed only when asked). Accepted as a read-time constant factor on extreme chains; the skip of this test in mutation runs stays, since its cost is the writes.

## Review (independent, on 22ca065)
- No confirmed finding (flags() unchanged, live accounting, tree ids not observable, R3 tests effective).
- **L1** (plausible, fixed): a tree kept the parent of every decision the search reached, not only those on its new flags' paths; with N flags kept under C4 R4 and one new dependent, a change stored N + 1 links. Fixed test-first (`review_l1_change_stores_only_the_new_flags_links`, failed with 51 for N = 50): `propagate` keeps only the links on the raised flags' paths. R2 reworded accordingly.
- While testing: `harness` `adapters_owner_only` (S15, turns through the 35 ms shim deadline) failed 1 in 10 alone on this branch and 1 in 20 on main's code: the known T9d load flake, not C4b.

# T4 — Requirements

**Serves:** decision 035 (§2 L1 core properties), `spec/test-harness-v0.md` §1 (layout `tests/properties/`, `tests/models/`), §2 (generator, invariants after every event, model-based, replay determinism, forget, propagation), §8.5 (coverage of the formal model); `docs/foundations/formal-model.md` §4 (link signatures), §4.2 (I3), §4.3 (I4), §5 (lifecycles, human gate G6), §6 (Flag), §11 (I1–I9); `PLAN-visualization-for-human.html` §16 (object lifecycles, numbered transitions and actors); decisions 005 (CRUD via appended events), 009 (proposals inactive until accepted), 030, 031.

## User-visible behaviour

### Reference lifecycle models (`tests/models/`, active now)
- R1: One reference state machine per object type drawn in page §16 — Decision, Question, Wording, Fact, Link, Principle, CompiledFile, ReviewFlag — with exactly the states and the numbered transitions shown there, each transition labelled with its actor (`You`, `Phrone`, `World`, `YouDelete`). Source/target states of each transition follow the page's description text; the table in design.md is the reviewable mapping.
- R2: An unknown transition (not in the machine for that state) is rejected (`Err`), never ignored.
- R3 (G6, human gate): WHEN all `You`/`YouDelete` transitions are removed from a machine THEN no path leads from its initial state to any of its "in use" states (Decision Active; Question Open, Answered; Wording Linked; Fact Current; Link Confirmed; Principle Active; CompiledFile Written). Checked by plain graph reachability. This test is active and must pass.

### Event generator (`tests/properties/`, active now)
- R4: A proptest strategy generates random but valid event sequences over the operations of harness §2 (create, confirm, edit, reject, supersede, revise fact, exclude, retract, forget, link, merge). Valid = each event is a legal transition of the reference model for its target object, and links respect formal-model §4 signatures.
- R5: Sequence length: up to 256 events per case in CI; `PHRONE_PROPTEST_MAX_EVENTS` raises it (nightly: 10 000). Shrinking works (proptest default).
- R6: Generator self-test: folding a generated sequence through the reference models, after EVERY event, the model state satisfies I2 (link signatures), I3 (`assumes` time-ordered), I4 (≤ 1 active answer per question), I5 (human gate: every active object reached Active through a `You` event) and the `supersedes` injectivity of §4.
- R7: Propagation oracle: `flag_oracle(state, x)` computes formal-model §6 Flag(x) by brute-force fixed point (no BFS); a property checks it equals a BFS over confirmed `assumes` links on active decisions, and that `follows` links never contribute (G7).

### Invariant checks against the real core (pending until WP1)
- R8: A trait `SystemUnderTest` (apply event, state digest, chain hashes, plaintext scan, flags) is the seam the core implements later. Property tests for I1, I6, I7, I8, I9 and model agreement ("real replay agrees with the model on every generated sequence") exist now and are marked `#[ignore = "pending(<WP id>)"]` (C1: I1, I8; C2: I6; C3: model agreement; C4: I7; L1: I9) — visible in the test summary, never silent (§8.4).

### Seeds
- R9: Property tests run with a fixed seed by default (reproducible CI) AND `scripts/ci.sh` runs them a second time with a random seed (CLAUDE.md DoD gate 3: "property (fixed and random seeds)"); a failing random seed is printed so it can be replayed.

### New dependency (CLAUDE.md DoD #6)
- R10: Adds dev-dependency `proptest` (MIT OR Apache-2.0) to `phrone-harness` only — named in harness §1 as the L1 tool. Must pass `cargo deny`. No network calls in tests.

## Out of scope
- The core (C1–C4), the coverage map script (T5), L5 earned-autonomy transitions (engine_auto_confirmed under `autonomy.earned`, added with L1/X1).

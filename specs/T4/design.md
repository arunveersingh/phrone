# T4 — Design

## Layout
- `tests/models/mod.rs` (+ one file per object type): reference machines. Compiled into `phrone-harness` as `pub mod models` via `#[path = "../../tests/models/mod.rs"]`, so they live where harness §1 puts them and are protected by guard R2/R3 like other tests.
- `tests/properties/*.rs`: `[[test]]` targets of `phrone-harness` (`path = "../tests/properties/<name>.rs"`): `lifecycle.rs` (R1–R3), `generator.rs` (R4–R7), `invariants.rs` (R8, pending).
- `harness/src/gen.rs`: the proptest strategy + model fold (`ModelState`), behind `[dev-dependencies]`? No: proptest must be a normal dependency of the harness lib for the strategy to be public — `phrone-harness` is never shipped (publish = false), so that's acceptable; noted in R10.
- `harness/src/sut.rs`: `SystemUnderTest` trait.

## Model API (`phrone_harness::models`)
- `enum Actor { You, Phrone, World, YouDelete }`
- `enum ObjectKind { Decision, Question, Wording, Fact, Link, Principle, CompiledFile, ReviewFlag }`
- `struct Machine { kind, states: &'static [&'static str], initial: &'static [&'static str], in_use: &'static [&'static str], transitions: &'static [Transition] }`, `struct Transition { n: u8, from: &'static str, to: &'static str, actor: Actor }`
- `fn machine(kind) -> &'static Machine`; `Machine::step(from, n) -> Result<&'static str, String>`; `Machine::reachable_without_you() -> Vec<&'static str>`.

## Transition table (source → target, from page §16 text)
Decision (initial Proposed; in use Active): 1 Phrone ∅→Proposed (creation; modelled as initial) · 2 You Proposed→Active · 3 You Proposed→Rejected · 4 World Active→NeedsReview · 5 You NeedsReview→Active · 6 You Active→Superseded and NeedsReview→Superseded · 7 You Active→Superseded and NeedsReview→Superseded (change mind / "no" on recall; Y4.1) · 8 YouDelete Active/NeedsReview/Superseded→Deleted.
Question (initial Proposed; in use Open, Answered): 1 Phrone ∅→Proposed · 2 You Proposed→Open · 3 You Proposed→Merged · 4 You Proposed→Rejected · 5 You Open→Answered · 6 World Answered→Open · 7 Phrone Answered→Answered.
Wording (initial Captured; in use Linked): 1 Phrone ∅→Captured · 2 You Captured→Linked · 3 YouDelete Captured/Linked→Forgotten.
Fact (initial Proposed, or Current via 2; in use Current; no OldValue state, Y4.3): 1 Phrone ∅→Proposed · 2 You ∅→Current · 3 You Proposed→Current · 4 You Proposed→Rejected · 5 World Current→Current (new value; old value kept as an OldValue history record) · 6 Phrone Current→Unused · 7 Phrone Unused→Current · 8 You Unused→Withdrawn (clean up) · 9 World Current/Unused→Withdrawn.
Link (initial Proposed; in use Confirmed): 1 Phrone ∅→Proposed · 2 You Proposed→Confirmed · 3 You Proposed→Rejected · 4 World Confirmed→History · 5 YouDelete Confirmed/History→ContentGone.
Principle (initial Proposed, or Active via 2; in use Active; Y4.2): 1 Phrone ∅→Proposed · 2 You ∅→Active (written by you) · 3 You Proposed→Active · 4 You Proposed→Rejected · 5 World Active→NeedsReview · 6 You NeedsReview→Active · 7 You Active/NeedsReview→Superseded · 8 You Active/NeedsReview→Retired.
CompiledFile (initial Preview; in use Written): 1 Phrone ∅→Preview (you ask or Phrone offers; modelled as Phrone, the weaker actor) · 2 You Preview→Written · 3 Phrone Written→Stale · 4 Phrone Stale→Preview · 5 World Written→Drifted · 6 Phrone Drifted→Preview.
ReviewFlag (initial Raised; no in-use state, derived): 1 Phrone ∅→Raised · 2 You Raised→Cleared ("only you can clear it").
Creation transitions (∅→X) are modelled as `from: "∅"`; G6 starts the search at "∅".

## Failure modes
- A wrong reading of the page is a spec bug, caught by owner review of this table, not by tests.

## Tests that prove it
R1 table shape per machine; R2 unknown transition; R3 G6 per machine (+ a mutated machine with a Phrone path to Active is detected); R4–R7 properties; R8 pending tests listed by `cargo test -- --ignored --list`; R9 ci.sh second run; R10 `cargo deny`.

## Implementation notes (after review)
- `assumes` (I3): `x` must be confirmed; `d` may be confirmed before `x` was (rejected) or not yet confirmed (allowed: it gets its `t` later). `t` is set once, at the first `You` transition into an in-use state.
- `supersedes`: injective AND acyclic (formal-model §4 "disjoint version chains"); `part_of` acyclic. Rejected links do not count.
- D_active (for I4 and Flag) = Active or NeedsReview: a decision under review is still in force.
- "Changed" for `flagged()` (§6 "superseded, revised or withdrawn"): Decision #6, #7, #8 (delete included), Fact #5, #8, #9. Fact #6 (Current→Unused) is not a change. Confirmed by the owner (Y4.4); tested in T4b.
- Sequence cost: about 1 s per case at 2 000 events; nightly 10 000 events is minutes per case. Incremental indexes come with the nightly job, not in T4.

## Owner questions on the table (not blocking T4)
1. Decision #6 and #7 both give Active→Superseded. Intended?
2. Fact initial is {Proposed, Current}, but Principle initial is {Proposed} although #2 is a You creation into Active. Use one rule for both.
3. Fact `OldValue` is listed as a state, but no transition targets it (the page calls it a history record).

## Owner answers Y4 (2026-11-09)
1. Keep #6 (revise) and #7 (change your mind) both into Superseded; the link type (`supersedes` / `reverses`) records why. Add NeedsReview→Superseded for #7.
2. A principle the owner writes starts Active (same rule as a fact added by hand). The owner can still retire it (#8) or revise it (#7).
3. Fact `OldValue` is a history record, not a state.
4. Deleting a decision counts as a change for flags; Fact Current→Unused does not.
Applied by backlog item T4b.

## Mutation testing (cargo-mutants, harness/src/gen.rs + tests/models/mod.rs)
- Run 1: 43 survivors in gen.rs, 0 in the models. Killed by the direct tests in `gen.rs` `model_tests` (bad states built without the guards, exact signature table, guard edge cases).
- Run 2: 185 caught, 3 timeouts (an infinite loop counts as caught), 11 missed. One was then killed (Link event clock `-=`, by `every_event_advances_the_clock`). The remaining 10 are explained:
  - `apply` Link clock `+=` → `*=`: equivalent. A Link event sets no `t`, and every other event still moves the clock strictly forward.
  - `guard_link` `tx < td` → `<=`: equivalent. Each `t` is set at a different event, so two times are never equal. `check_i3` still tests the strict order on a hand-built tie.
  - 8 in `pick`: they change only the generator's choice distribution (arm `0 | 1` falls through to `_ => None`; the `n_obj > 0` guards, where an empty state yields no candidate either way; link-kind bias; the pre-filter). `apply` still decides legality. The coverage floor is `generator_reaches_deep_states` (confirmed `assumes`, flags, answered questions).

//! T4 R4–R7: event generator self-test and propagation oracle.
//!
//! Assumed API (`phrone_harness::r#gen`; `gen` is a reserved keyword in edition 2024,
//! so the module from design.md `harness/src/gen.rs` is reached as `r#gen`) — choices made by the test author:
//! - `pub struct Event` (`Clone + Debug`); `fn events(max_len: usize) -> impl Strategy<Value = Vec<Event>>`
//!   produces valid sequences (R4) of length 0..=max_len.
//! - `fn max_events() -> usize`: `PHRONE_PROPTEST_MAX_EVENTS`, default 256 (R5).
//! - `pub type ObjectId` / struct: `Copy + Ord + Debug`.
//! - `#[derive(Default)] pub struct ModelState` with
//!   `apply(&mut self, &Event) -> Result<(), String>`,
//!   `check_i2 / check_i3 / check_i4 / check_i5 / check_supersedes_injective(&self) -> Result<(), String>`,
//!   `objects(&self) -> Vec<ObjectId>`.
//! - `fn flag_oracle(&ModelState, ObjectId) -> BTreeSet<ObjectId>`: formal-model §6 Flag(x)
//!   by brute-force fixed point; `fn flag_bfs(&ModelState, ObjectId) -> BTreeSet<ObjectId>`.
//! - Builder for hand-built states (R7, G7):
//!   - `ModelState::add_fact(&mut self) -> ObjectId`: a fact created by You (Fact #2, ∅→Current).
//!   - `ModelState::add_decision(&mut self) -> ObjectId`: a decision proposed and confirmed by
//!     You (Proposed→Active), timestamped after everything added before it.
//!   - `ModelState::link(&mut self, from, to, LinkKind) -> Result<ObjectId, String>`: a
//!     Proposed link (returns the link's id); signature-checked (I2/I3).
//!   - `ModelState::confirm_link(&mut self, link: ObjectId) -> Result<(), String>` (Link #2).
//! - `enum LinkKind { SameAs, PartOf, Answers, Raises, Assumes, Supersedes, Reverses, Follows }`.

mod support;

use std::collections::BTreeSet;

use phrone_harness::r#gen::{self, LinkKind, ModelState};
use proptest::prelude::*;

fn all_checks(s: &ModelState) -> Result<(), String> {
    s.check_i2().map_err(|e| format!("I2: {e}"))?;
    s.check_i3().map_err(|e| format!("I3: {e}"))?;
    s.check_i4().map_err(|e| format!("I4: {e}"))?;
    s.check_i5().map_err(|e| format!("I5: {e}"))?;
    s.check_supersedes_injective()
        .map_err(|e| format!("supersedes injective: {e}"))?;
    Ok(())
}

proptest! {
    #![proptest_config(support::config())]

    /// R4: every generated event is a legal transition of the reference model.
    // covers: I2, I3, I4, I5
    #[test]
    fn r4_every_generated_event_applies(events in r#gen::events(r#gen::max_events())) {
        let mut s = ModelState::default();
        for (i, e) in events.iter().enumerate() {
            let r = s.apply(e);
            prop_assert!(r.is_ok(), "event #{} {:?} rejected: {:?}", i, e, r);
        }
    }

    /// R5: the generator honours the length bound.
    #[test]
    fn r5_length_bounded(events in r#gen::events(r#gen::max_events())) {
        prop_assert!(events.len() <= r#gen::max_events());
    }

    /// R6: after EVERY event the model satisfies I2, I3, I4, I5 and supersedes injectivity.
    // covers: I2, I3, I4, I5
    #[test]
    fn r6_invariants_hold_after_every_event(events in r#gen::events(r#gen::max_events())) {
        let mut s = ModelState::default();
        prop_assert!(all_checks(&s).is_ok(), "empty state: {:?}", all_checks(&s));
        for (i, e) in events.iter().enumerate() {
            s.apply(e).map_err(|err| TestCaseError::fail(format!("event #{i} {e:?}: {err}")))?;
            if let Err(err) = all_checks(&s) {
                return Err(TestCaseError::fail(format!("after event #{i} {e:?}: {err}")));
            }
        }
    }

    /// R7: brute-force fixed-point Flag(x) equals the BFS, for every object.
    // covers: I7
    #[test]
    fn r7_flag_oracle_equals_bfs(events in r#gen::events(r#gen::max_events())) {
        let mut s = ModelState::default();
        for e in &events {
            s.apply(e).map_err(|err| TestCaseError::fail(format!("{e:?}: {err}")))?;
        }
        for x in s.objects() {
            let oracle = r#gen::flag_oracle(&s, x);
            let bfs = r#gen::flag_bfs(&s, x);
            prop_assert_eq!(&oracle, &bfs, "Flag({:?}) differs", x);
            prop_assert!(!oracle.contains(&x), "Flag({:?}) contains x itself", x);
        }
    }
}

/// R4/R5 sanity: the generator is not trivially empty (a strategy yielding only
/// `vec![]` would pass every property above).
#[test]
fn r4_generator_produces_non_trivial_sequences() {
    use proptest::strategy::ValueTree;
    use proptest::test_runner::TestRunner;
    let mut runner = TestRunner::new(support::config());
    let strat = r#gen::events(r#gen::max_events());
    let longest = (0..32)
        .map(|_| {
            strat
                .new_tree(&mut runner)
                .expect("strategy")
                .current()
                .len()
        })
        .max()
        .unwrap_or(0);
    assert!(
        longest >= 8,
        "generator produced at most {longest} events in 32 draws"
    );
}

#[test]
fn r5_max_events_default_is_256() {
    if std::env::var_os("PHRONE_PROPTEST_MAX_EVENTS").is_none() {
        assert_eq!(r#gen::max_events(), 256);
    }
}

// ---------------------------------------------------------------- R7 / G7 hand-built

// covers: I7
#[test]
fn r7_follows_link_never_flags() {
    let mut s = ModelState::default();
    let f = s.add_fact();
    let d = s.add_decision();
    let l = s
        .link(d, f, LinkKind::Follows)
        .expect("follows is any → any");
    s.confirm_link(l).expect("confirm follows");
    assert!(all_checks(&s).is_ok(), "{:?}", all_checks(&s));
    assert!(
        r#gen::flag_oracle(&s, f).is_empty(),
        "G7: follows must not flag (oracle)"
    );
    assert!(
        r#gen::flag_bfs(&s, f).is_empty(),
        "G7: follows must not flag (bfs)"
    );
}

// covers: I7
#[test]
fn r7_unconfirmed_assumes_never_flags() {
    let mut s = ModelState::default();
    let f = s.add_fact();
    let d = s.add_decision();
    let _l = s
        .link(d, f, LinkKind::Assumes)
        .expect("assumes D → F, fact earlier");
    assert!(
        r#gen::flag_oracle(&s, f).is_empty(),
        "only confirmed links propagate"
    );
    assert!(r#gen::flag_bfs(&s, f).is_empty());
}

// covers: I7
#[test]
fn r7_confirmed_assumes_flags_transitively() {
    // Positive control: f ← d1 ← d2 (assumes, confirmed) and d3 follows f.
    let mut s = ModelState::default();
    let f = s.add_fact();
    let d1 = s.add_decision();
    let l1 = s.link(d1, f, LinkKind::Assumes).expect("d1 assumes f");
    s.confirm_link(l1).expect("confirm");
    let d2 = s.add_decision();
    let l2 = s.link(d2, d1, LinkKind::Assumes).expect("d2 assumes d1");
    s.confirm_link(l2).expect("confirm");
    let d3 = s.add_decision();
    let l3 = s.link(d3, f, LinkKind::Follows).expect("d3 follows f");
    s.confirm_link(l3).expect("confirm");
    assert!(all_checks(&s).is_ok(), "{:?}", all_checks(&s));

    let want: BTreeSet<_> = [d1, d2].into_iter().collect();
    assert_eq!(r#gen::flag_oracle(&s, f), want);
    assert_eq!(r#gen::flag_bfs(&s, f), want);
    let want_d1: BTreeSet<_> = [d2].into_iter().collect();
    assert_eq!(r#gen::flag_oracle(&s, d1), want_d1);
    assert_eq!(r#gen::flag_bfs(&s, d1), want_d1);
}

// covers: I2, I3
#[test]
fn r4_link_signature_violations_are_rejected() {
    // I2 / I3 at write time (formal-model §4, §4.2).
    let mut s = ModelState::default();
    let f = s.add_fact();
    let d = s.add_decision();
    assert!(
        s.link(f, d, LinkKind::Assumes).is_err(),
        "assumes is D → D ∪ F"
    );
    assert!(
        s.link(d, f, LinkKind::Supersedes).is_err(),
        "supersedes is D → D"
    );
    assert!(s.link(d, f, LinkKind::Answers).is_err(), "answers is D → Q");
    let d_later = s.add_decision();
    assert!(
        s.link(d, d_later, LinkKind::Assumes).is_err(),
        "I3: may only assume objects confirmed before"
    );
    assert!(all_checks(&s).is_ok(), "{:?}", all_checks(&s));
}

// ---------------------------------------------------------------- T4b R4

/// T4b R4: deleting a decision (#8) flags the active decisions that assume it
/// through a confirmed `assumes` link.
// covers: Decision#8
#[test]
fn t4b_r4_deleting_a_decision_flags_confirmed_dependents() {
    use phrone_harness::r#gen::Event;
    let mut s = ModelState::default();
    let d1 = s.add_decision();
    let d2 = s.add_decision();
    let l = s.link(d2, d1, LinkKind::Assumes).expect("d2 assumes d1");
    s.confirm_link(l).expect("confirm");
    // Unrelated decision and an unconfirmed dependent: neither may be flagged.
    let d3 = s.add_decision();
    let _l3 = s
        .link(d3, d1, LinkKind::Assumes)
        .expect("d3 assumes d1 (left proposed)");
    assert!(s.flagged().is_empty(), "nothing changed yet");

    s.apply(&Event::Step { id: d1, n: 8 })
        .expect("Decision #8 Active → Deleted");
    assert_eq!(s.get(d1).expect("d1").state, "Deleted");
    assert!(all_checks(&s).is_ok(), "{:?}", all_checks(&s));
    let want: BTreeSet<_> = [d2].into_iter().collect();
    assert_eq!(
        s.flagged(),
        want,
        "delete must flag exactly the confirmed dependent"
    );
}

/// T4b R4: a fact going unused (#6) and back to current (#7) is not a change;
/// nothing is flagged. Positive control: a revision (#5) does flag.
// covers: Fact#6, Fact#7
#[test]
fn t4b_r4_fact_unused_and_back_flags_nothing() {
    use phrone_harness::r#gen::Event;
    let mut s = ModelState::default();
    let f = s.add_fact();
    let d = s.add_decision();
    let l = s.link(d, f, LinkKind::Assumes).expect("d assumes f");
    s.confirm_link(l).expect("confirm");

    s.apply(&Event::Step { id: f, n: 6 })
        .expect("Fact #6 Current → Unused");
    assert_eq!(s.get(f).expect("f").state, "Unused");
    assert!(
        s.flagged().is_empty(),
        "#6 must flag nothing: {:?}",
        s.flagged()
    );

    s.apply(&Event::Step { id: f, n: 7 })
        .expect("Fact #7 Unused → Current");
    assert_eq!(s.get(f).expect("f").state, "Current");
    assert!(
        s.flagged().is_empty(),
        "#7 must flag nothing: {:?}",
        s.flagged()
    );
    assert!(all_checks(&s).is_ok(), "{:?}", all_checks(&s));

    // Control: the same setup does flag on a real change (#5 revision).
    s.apply(&Event::Step { id: f, n: 5 })
        .expect("Fact #5 Current → Current");
    let want: BTreeSet<_> = [d].into_iter().collect();
    assert_eq!(s.flagged(), want, "control: #5 must flag the dependent");
}

/// T4b R1 / R4: a decision under review that the owner reverses (#7 from
/// NeedsReview) becomes Superseded and flags its confirmed dependents.
// covers: Decision#4, Decision#7
#[test]
fn t4b_r1_decision_7_from_needs_review_flags_dependents() {
    use phrone_harness::r#gen::Event;
    let mut s = ModelState::default();
    let d1 = s.add_decision();
    let d2 = s.add_decision();
    let l = s.link(d2, d1, LinkKind::Assumes).expect("d2 assumes d1");
    s.confirm_link(l).expect("confirm");
    assert!(s.flagged().is_empty(), "nothing changed yet");

    s.apply(&Event::Step { id: d1, n: 4 })
        .expect("Decision #4 Active → NeedsReview (World)");
    assert_eq!(s.get(d1).expect("d1").state, "NeedsReview");

    s.apply(&Event::Step { id: d1, n: 7 })
        .expect("Decision #7 NeedsReview → Superseded (You)");
    assert_eq!(s.get(d1).expect("d1").state, "Superseded");
    assert!(all_checks(&s).is_ok(), "{:?}", all_checks(&s));
    assert!(
        s.flagged().contains(&d2),
        "#7 is a change: d2 must be flagged, got {:?}",
        s.flagged()
    );
}

// ---------------------------------------------------------------- T5 R12

/// T5 R12: at the FIXED seed the generator exercises every numbered lifecycle
/// transition of every machine in `tests/models/` (Link #1 through
/// `Event::Link`), with I2–I5 holding after every event. A transition the
/// generator can never reach makes this fail, naming it.
// covers: Decision#1-8, Question#1-7, Wording#1-3, Fact#1-9, Link#1-5
// covers: Principle#1-8, CompiledFile#1-6, ReviewFlag#1-2
#[test]
fn r12_fixed_seed_generator_exercises_every_transition() {
    use phrone_harness::r#gen::Event;
    use phrone_harness::models::{ObjectKind, machine};
    use proptest::strategy::ValueTree;
    use proptest::test_runner::{Config as ProptestConfig, RngSeed, TestRunner};

    // Fixed seed and length regardless of PHRONE_PROPTEST_* (R12: "at the fixed seed").
    const SEQUENCES: usize = 64;
    const MAX_LEN: usize = 256;

    let want: BTreeSet<(ObjectKind, u8)> = ObjectKind::ALL
        .iter()
        .flat_map(|&k| machine(k).transitions.iter().map(move |t| (k, t.n)))
        .collect();
    assert!(
        want.len() > ObjectKind::ALL.len(),
        "models expose too few transitions: {want:?}"
    );

    let mut runner = TestRunner::new(ProptestConfig {
        rng_seed: RngSeed::Fixed(support::FIXED_SEED),
        failure_persistence: None,
        ..ProptestConfig::default()
    });
    let strat = r#gen::events(MAX_LEN);
    let mut seen: BTreeSet<(ObjectKind, u8)> = BTreeSet::new();
    for _ in 0..SEQUENCES {
        if seen.is_superset(&want) {
            break;
        }
        let events = strat.new_tree(&mut runner).expect("strategy").current();
        let mut s = ModelState::default();
        for (i, e) in events.iter().enumerate() {
            let hit = match e {
                Event::Create { kind, n } => (*kind, *n),
                Event::Step { id, n } => (
                    s.get(*id)
                        .unwrap_or_else(|| panic!("event #{i} {e:?}: unknown object"))
                        .kind,
                    *n,
                ),
                Event::Link { .. } => (ObjectKind::Link, 1),
            };
            s.apply(e)
                .unwrap_or_else(|err| panic!("event #{i} {e:?} rejected: {err}"));
            if let Err(err) = all_checks(&s) {
                panic!("after event #{i} {e:?}: {err}");
            }
            seen.insert(hit);
        }
    }

    let missing: Vec<String> = want
        .difference(&seen)
        .map(|(k, n)| format!("{k:?}#{n}"))
        .collect();
    assert!(
        missing.is_empty(),
        "generator at the fixed seed never exercised {} transition(s): {}",
        missing.len(),
        missing.join(", ")
    );
    let unknown: Vec<String> = seen
        .difference(&want)
        .map(|(k, n)| format!("{k:?}#{n}"))
        .collect();
    assert!(
        unknown.is_empty(),
        "generator produced transitions not in tests/models/: {}",
        unknown.join(", ")
    );
}

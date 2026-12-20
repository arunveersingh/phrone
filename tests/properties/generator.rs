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

use phrone_harness::r#gen::{self, Event, LinkKind, ModelState, ObjectId};
use phrone_harness::models::{NONE, ObjectKind, machine};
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
/// specs/C4 R9 (changed): #6 and #7 are derived; the fact goes Unused when
/// its last active decision leaves, Current when one rests on it again (was:
/// both fired directly).
// covers: Fact#6, Fact#7
#[test]
fn t4b_r4_fact_unused_and_back_flags_nothing() {
    use phrone_harness::r#gen::Event;
    let mut s = ModelState::default();
    let f = s.add_fact();
    let d = s.add_decision();
    let l = s.link(d, f, LinkKind::Assumes).expect("d assumes f");
    s.confirm_link(l).expect("confirm");

    s.apply(&Event::Step { id: d, n: 7 })
        .expect("Decision #7: d leaves, Fact #6 derived");
    assert_eq!(s.get(f).expect("f").state, "Unused");
    assert!(
        s.flagged().is_empty(),
        "#6 must flag nothing: {:?}",
        s.flagged()
    );

    let d2 = s.add_decision();
    let l2 = s.link(d2, f, LinkKind::Assumes).expect("d2 assumes f");
    s.confirm_link(l2).expect("confirm: Fact #7 derived");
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
    let want: BTreeSet<_> = [d2].into_iter().collect();
    assert_eq!(s.flagged(), want, "control: #5 must flag the dependent");
}

/// T4b R1 / R4: a decision under review that the owner reverses (#7 from
/// NeedsReview) becomes Superseded and flags its confirmed dependents.
/// specs/C4 R6, R8 (changed): Needs review is reached by Decision #4 derived
/// from a revised fact (was: #4 fired directly); the reversal ends d1's own
/// flag.
// covers: Decision#4, Decision#7
#[test]
fn t4b_r1_decision_7_from_needs_review_flags_dependents() {
    use phrone_harness::r#gen::Event;
    let mut s = ModelState::default();
    let f = s.add_fact();
    let d1 = s.add_decision();
    let l = s.link(d1, f, LinkKind::Assumes).expect("d1 assumes f");
    s.confirm_link(l).expect("confirm");
    let d2 = s.add_decision();
    let l = s.link(d2, d1, LinkKind::Assumes).expect("d2 assumes d1");
    s.confirm_link(l).expect("confirm");
    assert!(s.flagged().is_empty(), "nothing changed yet");

    s.apply(&Event::Step { id: f, n: 5 })
        .expect("Fact #5: d1 and d2 to Needs review (Decision #4 derived)");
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
    assert!(!s.flagged().contains(&d1), "C4 R8: d1's flag ended");
    assert_eq!(s.flag_causes(d2), BTreeSet::from([f, d1]));
}

// ---------------------------------------------------------------- T5 R12 / C3 R17

/// A numbered transition of one machine.
type Hit = (ObjectKind, u8);

/// specs/C4c R3: `id` is a Deleted decision (a Step #8 on it is the forget
/// of an excluded or retracted decision, no machine row).
fn is_deleted_decision(s: &ModelState, id: ObjectId) -> bool {
    s.get(id)
        .is_some_and(|o| (o.kind, o.state) == (ObjectKind::Decision, "Deleted"))
}

/// The steps that decision 043 derives among the five C3 objects (C3
/// requirements §5; specs/C4 R6, R9 add Decision #4 and Fact #6 / #7):
/// never an event. (Was `DERIVED_C3`, without the three C4 rows.)
const DERIVED: [(ObjectKind, u8); 8] = [
    (ObjectKind::Decision, 4),
    (ObjectKind::Question, 5),
    (ObjectKind::Question, 6),
    (ObjectKind::Wording, 2),
    (ObjectKind::Fact, 6),
    (ObjectKind::Fact, 7),
    (ObjectKind::Link, 4),
    (ObjectKind::Link, 5),
];

/// The event steps C4 adds ([Y22.2]; specs/C4 R7, R10); the C3 switch of
/// the generator leaves them out. (Was five steps, the derived ones
/// included.)
const C4_STEPS: [(ObjectKind, u8); 2] = [(ObjectKind::Decision, 5), (ObjectKind::Fact, 8)];

const C3_KINDS: [ObjectKind; 5] = [
    ObjectKind::Decision,
    ObjectKind::Question,
    ObjectKind::Wording,
    ObjectKind::Fact,
    ObjectKind::Link,
];

/// The transitions one event caused: the event's own step (`false`) and the
/// derived ones (`true`), read from the states before and after.
fn transitions_of(
    before: &ModelState,
    after: &ModelState,
    e: &Event,
) -> Result<Vec<(Hit, bool)>, String> {
    let own: Option<(ObjectId, u8)> = match e {
        Event::Create { n, .. } => Some((ObjectId(before.objects().len() as u32), *n)),
        Event::Link { .. } => Some((ObjectId(before.objects().len() as u32), 1)),
        // specs/C4c R3: a forget of an excluded or retracted decision is no
        // row (Deleted stays Deleted, beside the table).
        Event::Step { id, n: 8 } if is_deleted_decision(before, *id) => None,
        Event::Step { id, n } => Some((*id, *n)),
        // specs/C4c: the Decision #8 row at another level.
        Event::Delete { id, .. } => Some((*id, 8)),
    };
    let unique = |k: ObjectKind, from: &str, to: &str| -> Result<u8, String> {
        let ns: BTreeSet<u8> = machine(k)
            .transitions
            .iter()
            .filter(|t| t.from == from && t.to == to)
            .map(|t| t.n)
            .collect();
        match ns.len() {
            1 => Ok(*ns.iter().next().unwrap_or(&0)),
            _ => Err(format!(
                "{k:?}: {from} → {to} is not one transition: {ns:?}"
            )),
        }
    };
    let mut out = Vec::new();
    for id in after.objects() {
        let o = after.get(id).ok_or("listed object missing")?;
        let prev = before.get(id).map_or(NONE, |p| p.state);
        let mut from = prev;
        if let Some((oid, n)) = own
            && oid == id
        {
            let mid = machine(o.kind).step(prev, n)?;
            out.push(((o.kind, n), false));
            from = mid;
        }
        if from != o.state {
            out.push(((o.kind, unique(o.kind, from, o.state)?), true));
        }
    }
    Ok(out)
}

/// Run `sequences` fixed-seed sequences and collect what they exercised:
/// (transitions fired as events, transitions derived as consequences).
fn exercised(
    strat: impl Strategy<Value = Vec<Event>>,
    sequences: usize,
) -> (BTreeSet<Hit>, BTreeSet<Hit>) {
    use proptest::strategy::ValueTree;
    use proptest::test_runner::{Config as ProptestConfig, RngSeed, TestRunner};
    let mut runner = TestRunner::new(ProptestConfig {
        rng_seed: RngSeed::Fixed(support::FIXED_SEED),
        failure_persistence: None,
        ..ProptestConfig::default()
    });
    let (mut fired, mut derived) = (BTreeSet::new(), BTreeSet::new());
    for _ in 0..sequences {
        let events = strat.new_tree(&mut runner).expect("strategy").current();
        let mut s = ModelState::default();
        for (i, e) in events.iter().enumerate() {
            let before = s.clone();
            s.apply(e)
                .unwrap_or_else(|err| panic!("event #{i} {e:?} rejected: {err}"));
            if let Err(err) = all_checks(&s) {
                panic!("after event #{i} {e:?}: {err}");
            }
            let hits = transitions_of(&before, &s, e)
                .unwrap_or_else(|err| panic!("event #{i} {e:?}: {err}"));
            for (hit, is_derived) in hits {
                if is_derived {
                    derived.insert(hit);
                } else {
                    assert!(
                        !DERIVED.contains(&hit),
                        "event #{i} {e:?} fires the derived step {hit:?} directly"
                    );
                    fired.insert(hit);
                }
            }
        }
    }
    (fired, derived)
}

fn names(xs: impl IntoIterator<Item = (ObjectKind, u8)>) -> String {
    xs.into_iter()
        .map(|(k, n)| format!("{k:?}#{n}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// T5 R12, C3 R17: at the FIXED seed the generator exercises every numbered
/// lifecycle transition of every machine in `tests/models/` (Link #1 through
/// `Event::Link`), with I2–I5 holding after every event. Since C3 the derived
/// steps of requirements §5 happen as consequences, never as events. A
/// transition the generator can never reach makes this fail, naming it.
// covers: Decision#1-8, Question#1-7, Wording#1-3, Fact#1-9, Link#1-5
// covers: Principle#1-8, CompiledFile#1-6, ReviewFlag#1-2
#[test]
fn r12_fixed_seed_generator_exercises_every_transition() {
    // Fixed seed and length regardless of PHRONE_PROPTEST_* (R12: "at the fixed seed").
    // specs/C4 (changed): 128 sequences, was 64. With Decision #4 and Fact
    // #6 / #7 derived, the full generator spreads over eight kinds and missed
    // Question #7 and Fact #7 in 64 sequences at the fixed seed.
    const SEQUENCES: usize = 128;
    const MAX_LEN: usize = 256;

    let want: BTreeSet<(ObjectKind, u8)> = ObjectKind::ALL
        .iter()
        .flat_map(|&k| machine(k).transitions.iter().map(move |t| (k, t.n)))
        .collect();
    assert!(
        want.len() > ObjectKind::ALL.len(),
        "models expose too few transitions: {want:?}"
    );

    let (fired, derived) = exercised(r#gen::events(MAX_LEN), SEQUENCES);
    let seen: BTreeSet<(ObjectKind, u8)> = fired.union(&derived).copied().collect();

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
    // C3 R17: each derived step happened, as a consequence.
    let not_derived: Vec<_> = DERIVED
        .iter()
        .filter(|h| !derived.contains(h))
        .copied()
        .collect();
    assert!(
        not_derived.is_empty(),
        "derived steps never seen as consequences: {}",
        names(not_derived)
    );
    // Only the steps of §5 and of specs/C4 R6, R9 are derived.
    let extra: Vec<_> = derived
        .iter()
        .filter(|h| !DERIVED.contains(h))
        .copied()
        .collect();
    assert!(
        extra.is_empty(),
        "unexpected derived steps: {}",
        names(extra)
    );
}

/// C3 R14 / R17: the C3 switch of the generator, at the fixed seed, exercises
/// every transition of the five C3 machines except the C4 event steps, and
/// creates no object of another kind. Since C4 the model derives Decision #4
/// and Fact #6 / #7 under this switch too (was: left out with the C4 steps).
// covers: Decision#1-4, Decision#6-8, Question#1-7, Wording#1-3, Fact#1-7, Fact#9, Link#1-5
#[test]
fn r17_fixed_seed_c3_generator_exercises_the_c3_transitions() {
    const SEQUENCES: usize = 64;
    const MAX_LEN: usize = 256;
    let want: BTreeSet<(ObjectKind, u8)> = C3_KINDS
        .iter()
        .flat_map(|&k| machine(k).transitions.iter().map(move |t| (k, t.n)))
        .filter(|h| !C4_STEPS.contains(h))
        .collect();
    let (fired, derived) = exercised(r#gen::events_c3(MAX_LEN), SEQUENCES);
    let seen: BTreeSet<(ObjectKind, u8)> = fired.union(&derived).copied().collect();
    assert_eq!(
        seen,
        want,
        "missing: [{}] extra: [{}]",
        names(want.difference(&seen).copied()),
        names(seen.difference(&want).copied())
    );
    let derived_want: BTreeSet<(ObjectKind, u8)> = DERIVED.into_iter().collect();
    assert_eq!(
        derived, derived_want,
        "derived steps happen only as consequences"
    );
}

// ---------------------------------------------------------------- C3 R14

proptest! {
    #![proptest_config(support::config())]

    /// R14: the generator never draws a derived step (every setting), and
    /// the C3 switch draws no C4 step and no object outside C3. specs/C4
    /// R17 (changed): the derived list gains Decision #4 and Fact #6 / #7,
    /// and the C4 switch is checked too: no derived step, no object outside
    /// C3.
    // covers: Decision#4, Question#5, Question#6, Wording#2, Fact#6, Fact#7, Link#4, Link#5
    #[test]
    fn r14_generator_never_draws_derived_steps(
        all in r#gen::events(r#gen::max_events()),
        c3 in r#gen::events_c3(r#gen::max_events()),
        c4 in r#gen::events_c4(r#gen::max_events()),
    ) {
        for (events, is_c3, is_c4) in [(&all, false, false), (&c3, true, false), (&c4, false, true)] {
            let mut s = ModelState::default();
            for (i, e) in events.iter().enumerate() {
                let hit = match e {
                    Event::Create { kind, n } => (*kind, *n),
                    Event::Step { id, n } => (
                        s.get(*id).map(|o| o.kind).ok_or_else(|| {
                            TestCaseError::fail(format!("event #{i} {e:?}: unknown object"))
                        })?,
                        *n,
                    ),
                    Event::Link { .. } => (ObjectKind::Link, 1),
                    Event::Delete { .. } => (ObjectKind::Decision, 8),
                };
                prop_assert!(!DERIVED.contains(&hit), "c3={} #{} draws derived {:?}", is_c3, i, hit);
                if is_c3 {
                    prop_assert!(!C4_STEPS.contains(&hit), "C3 switch draws C4 step {:?}", hit);
                    prop_assert!(C3_KINDS.contains(&hit.0), "C3 switch creates a {:?}", hit.0);
                }
                if is_c4 {
                    prop_assert!(C3_KINDS.contains(&hit.0), "C4 switch creates a {:?}", hit.0);
                }
                s.apply(e).map_err(|err| TestCaseError::fail(format!("#{i} {e:?}: {err}")))?;
            }
        }
    }

    /// specs/C4 R17: every event of the C4 switch applies, I2–I5 hold after
    /// each, and (R15 last bullet, with R8) the flagged decisions are
    /// exactly the decisions in Needs review.
    // covers: I2, I3, I4, I5, I7
    #[test]
    fn r17_c4_events_apply_and_flagged_is_needs_review(events in r#gen::events_c4(r#gen::max_events())) {
        prop_assert!(events.len() <= r#gen::max_events());
        let mut s = ModelState::default();
        for (i, e) in events.iter().enumerate() {
            s.apply(e).map_err(|err| TestCaseError::fail(format!("event #{i} {e:?}: {err}")))?;
            if let Err(err) = all_checks(&s) {
                return Err(TestCaseError::fail(format!("after event #{i} {e:?}: {err}")));
            }
            let nr: BTreeSet<ObjectId> = s
                .objects()
                .into_iter()
                .filter(|id| s.get(*id).is_some_and(|o| o.kind == ObjectKind::Decision && o.state == "NeedsReview"))
                .collect();
            prop_assert_eq!(s.flagged(), nr, "after event #{} {:?}", i, e);
        }
    }

    /// R14: every event of the C3 switch applies, and I2–I5 hold after each.
    // covers: I2, I3, I4, I5
    #[test]
    fn r14_c3_events_apply_and_invariants_hold(events in r#gen::events_c3(r#gen::max_events())) {
        prop_assert!(events.len() <= r#gen::max_events());
        let mut s = ModelState::default();
        for (i, e) in events.iter().enumerate() {
            s.apply(e).map_err(|err| TestCaseError::fail(format!("event #{i} {e:?}: {err}")))?;
            if let Err(err) = all_checks(&s) {
                return Err(TestCaseError::fail(format!("after event #{i} {e:?}: {err}")));
            }
        }
    }
}

fn state(s: &ModelState, id: ObjectId) -> &'static str {
    s.get(id).expect("object").state
}

fn create(s: &mut ModelState, kind: ObjectKind, n: u8) -> ObjectId {
    s.apply(&Event::Create { kind, n }).expect("create");
    ObjectId(s.objects().len() as u32 - 1)
}

fn step(s: &mut ModelState, id: ObjectId, n: u8) {
    s.apply(&Event::Step { id, n })
        .unwrap_or_else(|e| panic!("step {id:?} #{n}: {e}"));
}

fn open_question(s: &mut ModelState) -> ObjectId {
    let q = create(s, ObjectKind::Question, 1);
    step(s, q, 2);
    q
}

/// R14, §5 Question #5: Open → Answered when an active decision has a
/// confirmed `answers` link to it; no event fires #5.
// covers: Question#5
#[test]
fn r14_model_derives_question_answered() {
    let mut s = ModelState::default();
    let q = open_question(&mut s);
    let d = s.add_decision();
    let l = s.link(d, q, LinkKind::Answers).expect("answers");
    assert_eq!(state(&s, q), "Open", "a proposed link does not answer");
    s.confirm_link(l).expect("confirm");
    assert_eq!(state(&s, q), "Answered");
    assert!(all_checks(&s).is_ok(), "{:?}", all_checks(&s));
    // Decision confirmed after the link.
    let q2 = open_question(&mut s);
    let d2 = create(&mut s, ObjectKind::Decision, 1);
    let l2 = s.link(d2, q2, LinkKind::Answers).expect("answers");
    s.confirm_link(l2).expect("confirm");
    assert_eq!(state(&s, q2), "Open", "a proposed decision is not active");
    step(&mut s, d2, 2);
    assert_eq!(state(&s, q2), "Answered");
}

/// R14, §5 reading: a question that is still Proposed waits, and is checked
/// again when confirmed.
// covers: Question#5
#[test]
fn r14_model_proposed_question_waits() {
    let mut s = ModelState::default();
    let q = create(&mut s, ObjectKind::Question, 1);
    let d = s.add_decision();
    let l = s.link(d, q, LinkKind::Answers).expect("answers");
    s.confirm_link(l).expect("confirm");
    assert_eq!(state(&s, q), "Proposed");
    step(&mut s, q, 2);
    assert_eq!(state(&s, q), "Answered", "#2, then #5 as a consequence");
}

/// R14, §5 Question #6: Answered → Open when no active answer is left
/// (superseded #6, reversed #7, deleted #8).
// covers: Question#6
#[test]
fn r14_model_derives_question_open_again() {
    for n in [6u8, 7, 8] {
        let mut s = ModelState::default();
        let q = open_question(&mut s);
        let d = s.add_decision();
        let l = s.link(d, q, LinkKind::Answers).expect("answers");
        s.confirm_link(l).expect("confirm");
        assert_eq!(state(&s, q), "Answered");
        // Spec 8b point 3: Decision #6 needs another decision to exist;
        // R22h: an Active one.
        let _partner = s.add_decision();
        step(&mut s, d, n);
        assert_eq!(state(&s, q), "Open", "Decision #{n}: Question #6");
        assert!(all_checks(&s).is_ok(), "{:?}", all_checks(&s));
    }
}

/// R14, §5 Wording #2: Captured → Linked on a confirmed `same_as` link.
// covers: Wording#2
#[test]
fn r14_model_derives_wording_linked() {
    let mut s = ModelState::default();
    let q = create(&mut s, ObjectKind::Question, 1);
    let w = create(&mut s, ObjectKind::Wording, 1);
    let l = s.link(w, q, LinkKind::SameAs).expect("same_as");
    assert_eq!(state(&s, w), "Captured");
    s.confirm_link(l).expect("confirm");
    assert_eq!(state(&s, w), "Linked");
    assert!(
        all_checks(&s).is_ok(),
        "I5 holds for a derived Linked: {:?}",
        all_checks(&s)
    );
    // A rejected same_as does not link.
    let w2 = create(&mut s, ObjectKind::Wording, 1);
    let l2 = s.link(w2, q, LinkKind::SameAs).expect("same_as");
    step(&mut s, l2, 3);
    assert_eq!(state(&s, w2), "Captured");
}

/// R14, §5 Link #4 [Y22.5]: every confirmed link with a Superseded end goes
/// to History, the `supersedes` link included; proposed links stay.
// covers: Link#4
#[test]
fn r14_model_derives_link_history() {
    let mut s = ModelState::default();
    let q = open_question(&mut s);
    let f = s.add_fact();
    let d1 = s.add_decision();
    let d2 = s.add_decision();
    let answers = s.link(d1, q, LinkKind::Answers).expect("answers");
    s.confirm_link(answers).expect("confirm");
    let sup = s.link(d2, d1, LinkKind::Supersedes).expect("supersedes");
    s.confirm_link(sup).expect("confirm");
    let follows = s.link(f, d1, LinkKind::Follows).expect("follows");
    s.confirm_link(follows).expect("confirm");
    let proposed = s.link(d1, f, LinkKind::Assumes).expect("assumes");
    let unrelated = s.link(d2, f, LinkKind::Follows).expect("follows");
    s.confirm_link(unrelated).expect("confirm");
    step(&mut s, d1, 6);
    for l in [answers, sup, follows] {
        assert_eq!(state(&s, l), "History", "{l:?}");
    }
    assert_eq!(state(&s, proposed), "Proposed");
    assert_eq!(state(&s, unrelated), "Confirmed");
    assert!(all_checks(&s).is_ok(), "{:?}", all_checks(&s));
}

/// R14, §5 Link #5: Confirmed or History → ContentGone when an end's content
/// is forgotten (here a wording, Wording #3).
// covers: Link#5
#[test]
fn r14_model_derives_link_content_gone() {
    let mut s = ModelState::default();
    let q = create(&mut s, ObjectKind::Question, 1);
    let w = create(&mut s, ObjectKind::Wording, 1);
    let l = s.link(w, q, LinkKind::SameAs).expect("same_as");
    s.confirm_link(l).expect("confirm");
    let w2 = create(&mut s, ObjectKind::Wording, 1);
    let p = s.link(w2, q, LinkKind::SameAs).expect("same_as");
    step(&mut s, w, 3);
    assert_eq!(state(&s, l), "ContentGone");
    step(&mut s, w2, 3);
    assert_eq!(state(&s, p), "Proposed", "a proposed link has no #5");
    assert!(s.forgotten_plaintexts().contains(&ModelState::plaintext(l)));
    assert!(all_checks(&s).is_ok(), "{:?}", all_checks(&s));
}

// ---------------------------------------------------------------- C3 spec 8b

/// Spec 8b point 1: flags are raised at the change, over the `assumes` links
/// confirmed at that moment; only then do those links derive to History
/// (superseded #6, reversed #7) or Content gone (deleted #8, point 2).
// covers: Decision#6, Decision#7, Decision#8, Link#4, Link#5, I7
#[test]
fn spec8b_1_flags_at_the_change_while_links_derive() {
    for (n, link_after) in [(6u8, "History"), (7, "History"), (8, "ContentGone")] {
        let mut s = ModelState::default();
        let d1 = s.add_decision();
        let d2 = s.add_decision();
        let l = s.link(d2, d1, LinkKind::Assumes).expect("d2 assumes d1");
        s.confirm_link(l).expect("confirm");
        // An unconfirmed dependent is never flagged.
        let d3 = create(&mut s, ObjectKind::Decision, 1);
        let _l3 = s.link(d3, d1, LinkKind::Assumes).expect("d3 assumes d1");
        assert!(s.flagged().is_empty(), "#{n}: nothing changed yet");
        step(&mut s, d1, n);
        assert_eq!(state(&s, l), link_after, "#{n}: Link #4 / #5 derived");
        assert_eq!(
            s.flagged(),
            BTreeSet::from([d2]),
            "#{n}: d2 flagged through the link confirmed at the change"
        );
        assert!(all_checks(&s).is_ok(), "{:?}", all_checks(&s));
    }
}

/// Spec 8b point 1: a link confirmed after the change does not flag (the
/// flag is raised over the links in place before it).
// covers: Link#4, I7
#[test]
fn spec8b_1_a_link_confirmed_after_the_change_does_not_flag() {
    let mut s = ModelState::default();
    let d1 = s.add_decision();
    let _partner = s.add_decision();
    step(&mut s, d1, 6);
    assert!(s.flagged().is_empty(), "no dependent at the change");
    let d3 = create(&mut s, ObjectKind::Decision, 1);
    let l = s.link(d3, d1, LinkKind::Assumes).expect("d1 keeps its t");
    s.confirm_link(l).expect("confirm");
    assert_eq!(state(&s, l), "History", "Link #4 at once");
    assert!(
        !s.flagged().contains(&d3),
        "d3 assumed d1 after the change: {:?}",
        s.flagged()
    );
}

/// Spec 8b point 2: Link #5 derives on a link whose end is a Deleted
/// decision, from Confirmed and from History; a proposed link stays.
// covers: Link#5, Decision#8
#[test]
fn spec8b_2_link_5_on_a_deleted_decision() {
    let mut s = ModelState::default();
    let q = open_question(&mut s);
    let f = s.add_fact();
    let d = s.add_decision();
    let a = s.link(d, q, LinkKind::Answers).expect("answers");
    s.confirm_link(a).expect("confirm");
    let p = s.link(d, f, LinkKind::Follows).expect("follows");
    step(&mut s, d, 8);
    assert_eq!(state(&s, a), "ContentGone", "from Confirmed");
    assert_eq!(state(&s, p), "Proposed", "a proposed link has no #5");
    assert!(s.forgotten_plaintexts().contains(&ModelState::plaintext(a)));
    // From History: superseded first, then deleted.
    let d1 = s.add_decision();
    let _d2 = s.add_decision();
    let h = s.link(d1, f, LinkKind::Follows).expect("follows");
    s.confirm_link(h).expect("confirm");
    step(&mut s, d1, 6);
    assert_eq!(state(&s, h), "History");
    step(&mut s, d1, 8);
    assert_eq!(state(&s, h), "ContentGone", "from History");
    assert!(all_checks(&s).is_ok(), "{:?}", all_checks(&s));
}

/// Spec 8b point 3: the model mirrors R8. Decision #6 needs another
/// decision, Question #3 another question, Question #7 an existing wording.
// covers: Decision#6, Question#3, Question#7
#[test]
fn spec8b_3_named_partners_in_the_model() {
    // Decision #6.
    let mut s = ModelState::default();
    let d = s.add_decision();
    assert!(
        s.apply(&Event::Step { id: d, n: 6 }).is_err(),
        "no other decision"
    );
    assert_eq!(state(&s, d), "Active", "refused: state unchanged");
    // R22h: the other decision must be confirmed; a Proposed one is not
    // enough.
    let other = create(&mut s, ObjectKind::Decision, 1);
    assert!(
        s.apply(&Event::Step { id: d, n: 6 }).is_err(),
        "the only other decision is Proposed (R22h)"
    );
    assert_eq!(state(&s, d), "Active", "refused: state unchanged");
    step(&mut s, other, 2);
    step(&mut s, d, 6);
    assert_eq!(state(&s, d), "Superseded");
    // Question #3.
    let mut s = ModelState::default();
    let q = create(&mut s, ObjectKind::Question, 1);
    let _w = create(&mut s, ObjectKind::Wording, 1);
    assert!(
        s.apply(&Event::Step { id: q, n: 3 }).is_err(),
        "no other question"
    );
    assert_eq!(state(&s, q), "Proposed");
    // R22h: the other question must be confirmed; a Proposed one is not
    // enough.
    let q2 = create(&mut s, ObjectKind::Question, 1);
    assert!(
        s.apply(&Event::Step { id: q, n: 3 }).is_err(),
        "the only other question is Proposed (R22h)"
    );
    assert_eq!(state(&s, q), "Proposed");
    step(&mut s, q2, 2);
    step(&mut s, q, 3);
    assert_eq!(state(&s, q), "Merged");
    // Question #7.
    let mut s = ModelState::default();
    let q = open_question(&mut s);
    let d = s.add_decision();
    let l = s.link(d, q, LinkKind::Answers).expect("answers");
    s.confirm_link(l).expect("confirm");
    assert_eq!(state(&s, q), "Answered");
    assert!(s.apply(&Event::Step { id: q, n: 7 }).is_err(), "no wording");
    let _w = create(&mut s, ObjectKind::Wording, 1);
    step(&mut s, q, 7);
    assert_eq!(state(&s, q), "Answered");
    assert!(all_checks(&s).is_ok(), "{:?}", all_checks(&s));
}

/// Spec 8b point 9: the model refuses each C3 derived step fired directly,
/// and changes nothing.
// covers: Question#5, Question#6, Wording#2, Link#4, Link#5
#[test]
fn spec8b_9_model_refuses_derived_steps_fired_directly() {
    let refuse = |s: &mut ModelState, id: ObjectId, n: u8, what: &str| {
        let before = state(s, id);
        let count = s.objects().len();
        assert!(
            s.apply(&Event::Step { id, n }).is_err(),
            "{what} fired directly"
        );
        assert_eq!(state(s, id), before, "{what}: state unchanged");
        assert_eq!(s.objects().len(), count);
    };
    let mut s = ModelState::default();
    let q = open_question(&mut s);
    refuse(&mut s, q, 5, "Question #5 (Open)");
    let w = create(&mut s, ObjectKind::Wording, 1);
    refuse(&mut s, w, 2, "Wording #2 (Captured)");
    let d = s.add_decision();
    let l = s.link(d, q, LinkKind::Answers).expect("answers");
    s.confirm_link(l).expect("confirm");
    assert_eq!(state(&s, q), "Answered");
    refuse(&mut s, q, 6, "Question #6 (Answered)");
    refuse(&mut s, l, 4, "Link #4 (Confirmed)");
    refuse(&mut s, l, 5, "Link #5 (Confirmed)");
    // specs/C4 R16 (changed): Decision #4 and Fact #6 / #7 are derived too,
    // so they are refused fired directly (was: the control fired Decision #4
    // and it was accepted).
    refuse(&mut s, d, 4, "Decision #4 (Active)");
    assert_eq!(state(&s, d), "Active");
    let f = s.add_fact();
    refuse(&mut s, f, 6, "Fact #6 (Current)");
    let d2 = s.add_decision();
    let a = s.link(d2, f, LinkKind::Assumes).expect("assumes");
    s.confirm_link(a).expect("confirm");
    step(&mut s, d2, 7); // f: Fact #6 derived
    assert_eq!(state(&s, f), "Unused");
    refuse(&mut s, f, 7, "Fact #7 (Unused)");
    // Control: the two C4 event steps are taken (#8 here; #5 below).
    step(&mut s, f, 8);
    assert_eq!(state(&s, f), "Withdrawn");
}

/// Spec 8b point 6: a derived step never sets the confirmation time.
// covers: Wording#2, Question#5
#[test]
fn spec8b_6_derived_steps_set_no_confirmation_time() {
    let mut s = ModelState::default();
    let q = open_question(&mut s);
    let tq = s.get(q).expect("q").t;
    assert!(tq.is_some(), "Question #2 is a step of yours");
    let w = create(&mut s, ObjectKind::Wording, 1);
    let l = s.link(w, q, LinkKind::SameAs).expect("same_as");
    s.confirm_link(l).expect("confirm");
    assert_eq!(state(&s, w), "Linked");
    assert_eq!(s.get(w).expect("w").t, None, "Wording #2 is derived");
    let d = s.add_decision();
    let a = s.link(d, q, LinkKind::Answers).expect("answers");
    s.confirm_link(a).expect("confirm");
    assert_eq!(state(&s, q), "Answered");
    assert_eq!(
        s.get(q).expect("q").t,
        tq,
        "Question #5 keeps the time of #2"
    );
    assert!(all_checks(&s).is_ok(), "{:?}", all_checks(&s));
}

// ---------------------------------------------------------------- C3 §8d (R21)

/// One exercised row: (kind, n, from, to).
type Row = (ObjectKind, u8, &'static str, &'static str);

/// The rows one event caused: its own step and the derived ones, read from
/// the states before and after (as `transitions_of`, by row).
fn rows_of(before: &ModelState, after: &ModelState, e: &Event) -> Result<Vec<Row>, String> {
    let own: Option<(ObjectId, u8)> = match e {
        Event::Create { n, .. } => Some((ObjectId(before.objects().len() as u32), *n)),
        Event::Link { .. } => Some((ObjectId(before.objects().len() as u32), 1)),
        // specs/C4c R3: no row (see `transitions_of`).
        Event::Step { id, n: 8 } if is_deleted_decision(before, *id) => None,
        Event::Step { id, n } => Some((*id, *n)),
        Event::Delete { id, .. } => Some((*id, 8)),
    };
    let mut out = Vec::new();
    for id in after.objects() {
        let o = after.get(id).ok_or("listed object missing")?;
        let prev = before.get(id).map_or(NONE, |p| p.state);
        let mut from = prev;
        if let Some(own) = own
            && own.0 == id
        {
            let t = machine(o.kind)
                .transition(prev, own.1)
                .ok_or_else(|| format!("{:?}: no #{} from {prev}", o.kind, own.1))?;
            out.push((o.kind, t.n, t.from, t.to));
            from = t.to;
        }
        if from != o.state {
            let ts: Vec<_> = machine(o.kind)
                .transitions
                .iter()
                .filter(|t| t.from == from && t.to == o.state)
                .collect();
            match ts.as_slice() {
                [t] => out.push((o.kind, t.n, t.from, t.to)),
                _ => return Err(format!("{:?}: {from} → {} is not one row", o.kind, o.state)),
            }
        }
    }
    Ok(out)
}

/// C3 R17 / R21: at the fixed seed, the C3 switch of the generator exercises
/// every row of the five C3 machines whose source state it can reach (no C4
/// event step; since C4 the model derives Needs review and Unused, so their
/// rows are wanted too, was: left out), the two rows of decision 046
/// included: Decision #8 Proposed → Deleted and #8 Rejected → Deleted.
// covers: Decision#8
#[test]
fn r21_fixed_seed_c3_generator_exercises_every_row() {
    use proptest::strategy::ValueTree;
    use proptest::test_runner::{Config as ProptestConfig, RngSeed, TestRunner};
    const SEQUENCES: usize = 64;
    const MAX_LEN: usize = 256;

    // Rows C3 can reach: BFS from ∅ over the rows that are not C4 steps.
    let mut want: BTreeSet<Row> = BTreeSet::new();
    for kind in C3_KINDS {
        let m = machine(kind);
        let live = |t: &&phrone_harness::models::Transition| !C4_STEPS.contains(&(kind, t.n));
        let mut reach: Vec<&str> = vec![NONE];
        let mut i = 0;
        while i < reach.len() {
            let s = reach[i];
            for t in m.transitions.iter().filter(live) {
                if t.from == s && !reach.contains(&t.to) {
                    reach.push(t.to);
                }
            }
            i += 1;
        }
        for t in m.transitions.iter().filter(live) {
            if reach.contains(&t.from) {
                want.insert((kind, t.n, t.from, t.to));
            }
        }
    }
    for new_row in [
        (ObjectKind::Decision, 8, "Proposed", "Deleted"),
        (ObjectKind::Decision, 8, "Rejected", "Deleted"),
    ] {
        assert!(
            want.contains(&new_row),
            "the reference machine lacks the decision 046 row {new_row:?}"
        );
    }

    let mut runner = TestRunner::new(ProptestConfig {
        rng_seed: RngSeed::Fixed(support::FIXED_SEED),
        failure_persistence: None,
        ..ProptestConfig::default()
    });
    let strat = r#gen::events_c3(MAX_LEN);
    let mut seen: BTreeSet<Row> = BTreeSet::new();
    for _ in 0..SEQUENCES {
        let events = strat.new_tree(&mut runner).expect("strategy").current();
        let mut s = ModelState::default();
        for (i, e) in events.iter().enumerate() {
            let before = s.clone();
            s.apply(e)
                .unwrap_or_else(|err| panic!("event #{i} {e:?} rejected: {err}"));
            for r in rows_of(&before, &s, e).unwrap_or_else(|err| panic!("#{i} {e:?}: {err}")) {
                seen.insert(r);
            }
        }
    }
    let missing: Vec<_> = want.difference(&seen).collect();
    let extra: Vec<_> = seen.difference(&want).collect();
    assert!(
        missing.is_empty() && extra.is_empty(),
        "missing rows: {missing:?}\nextra rows: {extra:?}"
    );
}

/// R21 / R18m: the model takes Decision #8 from Proposed and from Rejected;
/// the decision is Deleted (forgotten, spec 8b point 2), its Confirmed link
/// derives to Content gone, and a second #8 is refused.
// covers: Decision#8, Link#5
#[test]
fn r21_model_forgets_from_proposed_and_rejected() {
    for reject_first in [false, true] {
        let mut s = ModelState::default();
        let f = s.add_fact();
        let d = create(&mut s, ObjectKind::Decision, 1);
        let l = s.link(f, d, LinkKind::Follows).expect("follows");
        s.confirm_link(l).expect("confirm");
        if reject_first {
            step(&mut s, d, 3);
            assert_eq!(state(&s, d), "Rejected");
        }
        step(&mut s, d, 8);
        assert_eq!(state(&s, d), "Deleted", "rejected first: {reject_first}");
        assert_eq!(state(&s, l), "ContentGone", "Link #5");
        assert!(s.forgotten_plaintexts().contains(&ModelState::plaintext(d)));
        assert!(
            s.apply(&Event::Step { id: d, n: 8 }).is_err(),
            "no #8 Deleted → Deleted (R18m reading)"
        );
        assert!(all_checks(&s).is_ok(), "{:?}", all_checks(&s));
    }
}

/// R21 / R19, updated by R22h: Decision #6 needs an eligible partner, a
/// decision that is Active or Needs review; `partner` names the most
/// recently created eligible one.
// covers: Decision#6
#[test]
fn r21_model_supersede_needs_an_eligible_partner() {
    let mut s = ModelState::default();
    let d = s.add_decision();
    let old = s.add_decision(); // eligible (Active), created early
    let r = create(&mut s, ObjectKind::Decision, 1);
    step(&mut s, r, 3); // Rejected
    let x = create(&mut s, ObjectKind::Decision, 1);
    step(&mut s, x, 8); // Deleted
    assert_eq!(
        s.partner(d, ObjectKind::Decision),
        Some(old),
        "the most recent eligible partner, skipping Rejected and Deleted"
    );
    // Only ineligible partners left.
    step(&mut s, old, 8);
    assert_eq!(s.partner(d, ObjectKind::Decision), None);
    assert!(
        s.apply(&Event::Step { id: d, n: 6 }).is_err(),
        "only Rejected and Deleted decisions: refused"
    );
    assert_eq!(state(&s, d), "Active", "refused: state unchanged");
    // R22h: a Superseded decision is not eligible (was: eligible, R19
    // reading).
    let sup = s.add_decision();
    step(&mut s, sup, 7); // reversed: Superseded (#7 names no partner)
    assert_eq!(state(&s, sup), "Superseded");
    let r_late = create(&mut s, ObjectKind::Decision, 1);
    step(&mut s, r_late, 3);
    assert_eq!(s.partner(d, ObjectKind::Decision), None, "Superseded");
    // R22h: a Proposed one is not eligible either (was: eligible).
    let prop = create(&mut s, ObjectKind::Decision, 1);
    assert_eq!(s.partner(d, ObjectKind::Decision), None, "Proposed");
    assert!(
        s.apply(&Event::Step { id: d, n: 6 }).is_err(),
        "only Proposed, Superseded, Rejected and Deleted decisions: refused"
    );
    assert_eq!(state(&s, d), "Active", "refused: state unchanged");
    // A Needs review one is eligible. specs/C4 R6 (changed): Needs review is
    // reached by Decision #4 derived from a revised fact (was: fired
    // directly).
    let f = s.add_fact();
    let nr = s.add_decision();
    let a = s.link(nr, f, LinkKind::Assumes).expect("assumes");
    s.confirm_link(a).expect("confirm");
    step(&mut s, f, 5);
    assert_eq!(state(&s, nr), "NeedsReview");
    assert_eq!(s.partner(d, ObjectKind::Decision), Some(nr), "Needs review");
    // Once confirmed, the Proposed one is eligible. `nr` is newer and stays
    // the named partner (newest eligible, R21); once `nr` is forgotten,
    // `prop` is named.
    step(&mut s, prop, 2);
    assert_eq!(state(&s, prop), "Active");
    assert_eq!(
        s.partner(d, ObjectKind::Decision),
        Some(nr),
        "newest eligible"
    );
    step(&mut s, nr, 8);
    assert_eq!(s.partner(d, ObjectKind::Decision), Some(prop), "Active");
    step(&mut s, d, 6);
    assert_eq!(state(&s, d), "Superseded");
    assert!(all_checks(&s).is_ok(), "{:?}", all_checks(&s));
}

/// R21 / R19, updated by R22h: Question #3 needs an eligible partner, a
/// question that is Open, Answered or Merged and whose merge chain does not
/// lead back (two- and three-step cycles); merging into a Merged question
/// that does not lead back is a chain and allowed. With R22 the cycles are
/// built end first, so closing one is refused by the lifecycle too (§8e
/// "Consequence"); `partner` must still skip the questions that lead back.
// covers: Question#3
#[test]
fn r21_model_merge_needs_an_eligible_partner() {
    // Only a Rejected question: refused.
    let mut s = ModelState::default();
    let q = create(&mut s, ObjectKind::Question, 1);
    let r = create(&mut s, ObjectKind::Question, 1);
    step(&mut s, r, 4);
    assert_eq!(s.partner(q, ObjectKind::Question), None);
    assert!(
        s.apply(&Event::Step { id: q, n: 3 }).is_err(),
        "into Rejected"
    );
    assert_eq!(state(&s, q), "Proposed");
    // R22h: a Proposed question is not eligible.
    let _p = create(&mut s, ObjectKind::Question, 1);
    assert_eq!(s.partner(q, ObjectKind::Question), None, "Proposed");
    assert!(
        s.apply(&Event::Step { id: q, n: 3 }).is_err(),
        "into Proposed (R22h)"
    );
    assert_eq!(state(&s, q), "Proposed");
    // Answered is eligible.
    let ans = open_question(&mut s);
    let d = s.add_decision();
    let l = s.link(d, ans, LinkKind::Answers).expect("answers");
    s.confirm_link(l).expect("confirm");
    assert_eq!(state(&s, ans), "Answered");
    assert_eq!(s.partner(q, ObjectKind::Question), Some(ans), "Answered");

    // Two-step cycle: a into b (b confirmed, R22h); b's only other question
    // is a.
    let mut s = ModelState::default();
    let a = create(&mut s, ObjectKind::Question, 1);
    let b = create(&mut s, ObjectKind::Question, 1);
    assert_eq!(s.partner(a, ObjectKind::Question), None, "b is Proposed");
    step(&mut s, b, 2);
    assert_eq!(s.partner(a, ObjectKind::Question), Some(b));
    step(&mut s, a, 3); // a into b
    assert_eq!(
        s.partner(b, ObjectKind::Question),
        None,
        "a leads back to b"
    );
    assert!(
        s.apply(&Event::Step { id: b, n: 3 }).is_err(),
        "two-step cycle"
    );
    assert_eq!(state(&s, b), "Open");

    // Three-step cycle, built end first (R22h): b into the Open c, then a
    // into the Merged b; c's others both lead back. `c` is created first, so
    // the Merged `b` is the newest eligible partner of `a` (R21).
    let mut s = ModelState::default();
    let c = open_question(&mut s);
    let a = create(&mut s, ObjectKind::Question, 1);
    let b = create(&mut s, ObjectKind::Question, 1);
    assert_eq!(s.partner(b, ObjectKind::Question), Some(c));
    step(&mut s, b, 3); // b into c
    assert_eq!(s.partner(a, ObjectKind::Question), Some(b), "chain");
    step(&mut s, a, 3); // a into b
    assert_eq!(
        s.partner(c, ObjectKind::Question),
        None,
        "b and a lead to c"
    );
    assert!(
        s.apply(&Event::Step { id: c, n: 3 }).is_err(),
        "three-step cycle"
    );
    assert_eq!(state(&s, c), "Open");

    // Chain: x into y (Open, R22h); then z (older) into x, a Merged question
    // that does not lead back to z.
    let mut s = ModelState::default();
    let z = create(&mut s, ObjectKind::Question, 1);
    let y = open_question(&mut s);
    let x = create(&mut s, ObjectKind::Question, 1);
    assert_eq!(s.partner(x, ObjectKind::Question), Some(y));
    step(&mut s, x, 3); // x into y
    assert_eq!(
        s.partner(z, ObjectKind::Question),
        Some(x),
        "a Merged question that does not lead back is eligible"
    );
    step(&mut s, z, 3);
    assert_eq!(state(&s, z), "Merged");
    assert!(all_checks(&s).is_ok(), "{:?}", all_checks(&s));
}

// ---------------------------------------------------------------- C4 R20

/// specs/C4 R20: at the fixed seed, the C4 switch exercises every numbered
/// transition of the five C3 machines, Decision #4, #5 and Fact #6, #7, #8
/// included; the derived steps (Decision #4, Fact #6 / #7 and the C3 ones)
/// only as consequences, the others only as events.
// covers: Decision#1-8, Question#1-7, Wording#1-3, Fact#1-9, Link#1-5
#[test]
fn r20_fixed_seed_c4_generator_exercises_every_transition() {
    const SEQUENCES: usize = 64;
    const MAX_LEN: usize = 256;
    let want: BTreeSet<(ObjectKind, u8)> = C3_KINDS
        .iter()
        .flat_map(|&k| machine(k).transitions.iter().map(move |t| (k, t.n)))
        .collect();
    let (fired, derived) = exercised(r#gen::events_c4(MAX_LEN), SEQUENCES);
    let seen: BTreeSet<(ObjectKind, u8)> = fired.union(&derived).copied().collect();
    assert_eq!(
        seen,
        want,
        "missing: [{}] extra: [{}]",
        names(want.difference(&seen).copied()),
        names(seen.difference(&want).copied())
    );
    let derived_want: BTreeSet<(ObjectKind, u8)> = DERIVED.into_iter().collect();
    assert_eq!(
        derived, derived_want,
        "derived steps happen only as consequences"
    );
    for c4 in C4_STEPS {
        assert!(fired.contains(&c4), "{c4:?} never drawn as an event");
    }
}

/// specs/C4 R20 (and C3 R21 by row): at the fixed seed, the C4 switch
/// exercises every row of the five C3 machines.
// covers: Decision#4, Decision#5, Fact#6, Fact#7, Fact#8
#[test]
fn r20_fixed_seed_c4_generator_exercises_every_row() {
    use proptest::strategy::ValueTree;
    use proptest::test_runner::{Config as ProptestConfig, RngSeed, TestRunner};
    const SEQUENCES: usize = 64;
    const MAX_LEN: usize = 256;
    let want: BTreeSet<Row> = C3_KINDS
        .iter()
        .flat_map(|&k| {
            machine(k)
                .transitions
                .iter()
                .map(move |t| (k, t.n, t.from, t.to))
        })
        .collect();
    let mut runner = TestRunner::new(ProptestConfig {
        rng_seed: RngSeed::Fixed(support::FIXED_SEED),
        failure_persistence: None,
        ..ProptestConfig::default()
    });
    let strat = r#gen::events_c4(MAX_LEN);
    let mut seen: BTreeSet<Row> = BTreeSet::new();
    for _ in 0..SEQUENCES {
        let events = strat.new_tree(&mut runner).expect("strategy").current();
        let mut s = ModelState::default();
        for (i, e) in events.iter().enumerate() {
            let before = s.clone();
            s.apply(e)
                .unwrap_or_else(|err| panic!("event #{i} {e:?} rejected: {err}"));
            for r in rows_of(&before, &s, e).unwrap_or_else(|err| panic!("#{i} {e:?}: {err}")) {
                seen.insert(r);
            }
        }
    }
    let missing: Vec<_> = want.difference(&seen).collect();
    let extra: Vec<_> = seen.difference(&want).collect();
    assert!(
        missing.is_empty() && extra.is_empty(),
        "missing rows: {missing:?}\nextra rows: {extra:?}"
    );
}

// ---------------------------------------------------------------- C4 R16 (model)

/// A fact, decision `d1` assuming it, `d2` assuming `d1` (all confirmed).
fn chain(s: &mut ModelState) -> (ObjectId, ObjectId, ObjectId) {
    let f = s.add_fact();
    let d1 = s.add_decision();
    let l = s.link(d1, f, LinkKind::Assumes).expect("d1 assumes f");
    s.confirm_link(l).expect("confirm");
    let d2 = s.add_decision();
    let l = s.link(d2, d1, LinkKind::Assumes).expect("d2 assumes d1");
    s.confirm_link(l).expect("confirm");
    (f, d1, d2)
}

/// R16 / R1, R6: a change flags Flag(x) and the flagged Active decisions go
/// Needs review in the same event; the confirmation time stays.
// covers: Decision#4, I7
#[test]
fn r16_model_decision_4_is_derived_at_the_change() {
    let mut s = ModelState::default();
    let (f, d1, d2) = chain(&mut s);
    let t1 = s.get(d1).expect("d1").t;
    let oracle = r#gen::flag_oracle(&s, f);
    step(&mut s, f, 5);
    assert_eq!(s.flagged(), oracle);
    assert_eq!(s.flagged(), BTreeSet::from([d1, d2]));
    assert_eq!(state(&s, d1), "NeedsReview");
    assert_eq!(state(&s, d2), "NeedsReview");
    assert_eq!(s.get(d1).expect("d1").t, t1, "derived: no new time");
    assert_eq!(state(&s, f), "Current", "Needs review is still active");
    assert!(all_checks(&s).is_ok(), "{:?}", all_checks(&s));
}

/// R16 / R4: flags per (decision, cause); the same cause twice is one flag.
#[test]
fn r16_model_flags_per_decision_and_cause() {
    let mut s = ModelState::default();
    let (f, d1, d2) = chain(&mut s);
    let g = s.add_fact();
    let d3 = s.add_decision();
    for x in [f, g] {
        let l = s.link(d3, x, LinkKind::Assumes).expect("assumes");
        s.confirm_link(l).expect("confirm");
    }
    step(&mut s, f, 5);
    step(&mut s, f, 5);
    assert_eq!(s.flag_causes(d1), BTreeSet::from([f]));
    assert_eq!(s.flag_causes(d2), BTreeSet::from([f]));
    step(&mut s, g, 9);
    assert_eq!(s.flag_causes(d3), BTreeSet::from([f, g]));
    assert_eq!(state(&s, d3), "NeedsReview");
}

/// R16 / R7: Decision #5 (an event) from Needs review clears every flag of
/// that decision, flags nothing, keeps the confirmation time; refused from
/// any other state.
// covers: Decision#5
#[test]
fn r16_model_reconfirm_clears_flags() {
    let mut s = ModelState::default();
    let (f, d1, d2) = chain(&mut s);
    assert!(
        s.apply(&Event::Step { id: d1, n: 5 }).is_err(),
        "#5 from Active"
    );
    step(&mut s, f, 5);
    let t1 = s.get(d1).expect("d1").t;
    step(&mut s, d1, 5);
    assert_eq!(state(&s, d1), "Active");
    assert_eq!(s.get(d1).expect("d1").t, t1);
    assert_eq!(s.flagged(), BTreeSet::from([d2]), "d2 keeps its flag");
    step(&mut s, d2, 5);
    assert!(s.flagged().is_empty());
    let p = create(&mut s, ObjectKind::Decision, 1);
    assert!(
        s.apply(&Event::Step { id: p, n: 5 }).is_err(),
        "#5 from Proposed"
    );
    assert!(all_checks(&s).is_ok(), "{:?}", all_checks(&s));
}

/// R16 / R8 (Q3 C): #6, #7 and #8 of a flagged decision clear its flags;
/// its dependents are flagged with it as the cause (clear, then propagate).
// covers: Decision#6, Decision#7, Decision#8
#[test]
fn r16_model_leaving_clears_own_flags() {
    for n in [6u8, 7, 8] {
        let mut s = ModelState::default();
        let (f, d1, d2) = chain(&mut s);
        step(&mut s, f, 5);
        step(&mut s, d2, 5);
        let _partner = s.add_decision();
        step(&mut s, d1, n);
        assert!(s.flag_causes(d1).is_empty(), "#{n}: d1's flags end");
        assert_eq!(s.flag_causes(d2), BTreeSet::from([d1]), "#{n}");
        assert_eq!(s.flagged(), BTreeSet::from([d2]), "#{n}");
        assert_eq!(
            state(&s, f),
            "Unused",
            "#{n}: Fact #6, d1 was its only dependent"
        );
        assert!(all_checks(&s).is_ok(), "{:?}", all_checks(&s));
    }
}

/// R16 / R9 (Q2 B): Unused only after the last active dependent leaves; a
/// fact never used stays Current; Unused → Current when one rests on it
/// again (a link confirmed, or a decision confirmed).
// covers: Fact#6, Fact#7
#[test]
fn r16_model_fact_unused_and_current_derived() {
    let mut s = ModelState::default();
    let lonely = s.add_fact();
    let f = s.add_fact();
    let d1 = s.add_decision();
    let d2 = s.add_decision();
    for d in [d1, d2] {
        let l = s.link(d, f, LinkKind::Assumes).expect("assumes");
        s.confirm_link(l).expect("confirm");
    }
    step(&mut s, d1, 7);
    assert_eq!(state(&s, f), "Current", "d2 still rests on it");
    step(&mut s, d2, 8);
    assert_eq!(state(&s, f), "Unused");
    assert_eq!(state(&s, lonely), "Current", "never used");
    // Back by a decision confirmed after its link.
    let d3 = create(&mut s, ObjectKind::Decision, 1);
    let l = s.link(d3, f, LinkKind::Assumes).expect("assumes");
    s.confirm_link(l).expect("confirm");
    assert_eq!(state(&s, f), "Unused", "a proposed decision is not active");
    step(&mut s, d3, 2);
    assert_eq!(state(&s, f), "Current");
    assert!(s.flagged().is_empty(), "#6 / #7 flag nothing");
    assert!(all_checks(&s).is_ok(), "{:?}", all_checks(&s));
}

/// R16 / R10: Fact #8 is an event from Unused only, and not a change.
// covers: Fact#8
#[test]
fn r16_model_fact_removed_from_unused_only() {
    let mut s = ModelState::default();
    let f = s.add_fact();
    assert!(
        s.apply(&Event::Step { id: f, n: 8 }).is_err(),
        "#8 from Current"
    );
    let d = s.add_decision();
    let l = s.link(d, f, LinkKind::Assumes).expect("assumes");
    s.confirm_link(l).expect("confirm");
    step(&mut s, d, 7);
    assert_eq!(state(&s, f), "Unused");
    step(&mut s, f, 8);
    assert_eq!(state(&s, f), "Withdrawn");
    assert!(s.flagged().is_empty());
}

// ---------------------------------------------------------------- C4c

use phrone_harness::r#gen::DeleteLevel;

const LEVELS: [DeleteLevel; 2] = [DeleteLevel::Exclude, DeleteLevel::Retract];

fn delete(s: &mut ModelState, id: ObjectId, level: DeleteLevel) {
    s.apply(&Event::Delete { id, level })
        .unwrap_or_else(|e| panic!("delete {id:?} {level:?}: {e}"));
}

/// A decision `d` in `from` (Active, NeedsReview or Superseded) with a
/// confirmed `assumes` link `l` to a fact `f`: (f, d, l).
fn decision_in(s: &mut ModelState, from: &str) -> (ObjectId, ObjectId, ObjectId) {
    let f = s.add_fact();
    let d = s.add_decision();
    let l = s.link(d, f, LinkKind::Assumes).expect("d assumes f");
    s.confirm_link(l).expect("confirm");
    match from {
        "Active" => {}
        "NeedsReview" => step(s, f, 5),
        "Superseded" => {
            s.add_decision();
            step(s, d, 6);
        }
        _ => unreachable!("{from}"),
    }
    assert_eq!(state(s, d), from);
    (f, d, l)
}

/// specs/C4c R2, R4: exclude and retract take a decision from Active, Needs
/// review and Superseded to Deleted without forgetting it; its links keep
/// their state ([Y22.5]: Confirmed stays Confirmed, History stays History),
/// its text is kept, not forgotten, and its own flags end (C4 R7, R8).
// covers: Decision#8
#[test]
fn c4c_r4_exclude_and_retract_keep_links_and_text() {
    for level in LEVELS {
        for from in ["Active", "NeedsReview", "Superseded"] {
            let mut s = ModelState::default();
            let (_, d, l) = decision_in(&mut s, from);
            let link_before = state(&s, l);
            delete(&mut s, d, level);
            let o = s.get(d).expect("d");
            assert_eq!(o.state, "Deleted", "{level:?} from {from}");
            assert!(!o.forgotten, "{level:?} from {from}: not forgotten");
            assert_eq!(
                state(&s, l),
                link_before,
                "{level:?} from {from}: link kept"
            );
            let p = ModelState::plaintext(d);
            assert!(!s.forgotten_plaintexts().contains(&p), "{level:?} {from}");
            assert!(s.kept_deleted_plaintexts().contains(&p), "{level:?} {from}");
            assert!(!s.flagged().contains(&d), "{level:?} {from}: flags end");
            assert!(all_checks(&s).is_ok(), "{:?}", all_checks(&s));
        }
    }
}

/// specs/C4c R4: exclude and retract are refused from Proposed, Rejected and
/// Deleted (any level), and on anything that is not a decision; a refusal
/// leaves the state unchanged.
// covers: Decision#8
#[test]
fn c4c_r4_exclude_and_retract_refused_elsewhere() {
    for level in LEVELS {
        let mut s = ModelState::default();
        let f = s.add_fact();
        let proposed = create(&mut s, ObjectKind::Decision, 1);
        let rejected = create(&mut s, ObjectKind::Decision, 1);
        step(&mut s, rejected, 3);
        let excluded = s.add_decision();
        delete(&mut s, excluded, DeleteLevel::Exclude);
        let forgotten = s.add_decision();
        step(&mut s, forgotten, 8);
        for id in [proposed, rejected, excluded, forgotten, f, ObjectId(99)] {
            let before = format!(
                "{:?}",
                s.objects()
                    .iter()
                    .map(|i| s.get(*i).map(|o| (o.state, o.forgotten)))
                    .collect::<Vec<_>>()
            );
            assert!(
                s.apply(&Event::Delete { id, level }).is_err(),
                "{level:?} on {id:?} must be refused"
            );
            let after = format!(
                "{:?}",
                s.objects()
                    .iter()
                    .map(|i| s.get(*i).map(|o| (o.state, o.forgotten)))
                    .collect::<Vec<_>>()
            );
            assert_eq!(before, after, "refusal changed the state");
        }
    }
}

/// specs/C4c R4 (C4 R1): an exclude or retract is a change, so an active
/// decision that assumes the deleted one is flagged, with it as the cause.
// covers: Decision#8, Decision#4
#[test]
fn c4c_r4_exclude_and_retract_are_changes() {
    for level in LEVELS {
        let mut s = ModelState::default();
        let d1 = s.add_decision();
        let d2 = s.add_decision();
        let l = s.link(d2, d1, LinkKind::Assumes).expect("d2 assumes d1");
        s.confirm_link(l).expect("confirm");
        delete(&mut s, d1, level);
        assert_eq!(state(&s, d2), "NeedsReview", "{level:?}");
        assert_eq!(s.flag_causes(d2), BTreeSet::from([d1]), "{level:?}");
        assert_eq!(state(&s, l), "Confirmed", "{level:?}: [Y22.5]");
    }
}

/// specs/C4c R3 (C3 R18, C4 Q4): a forget of an excluded or retracted
/// decision is accepted; it stays Deleted, becomes forgotten, its Confirmed
/// and History links go to Content gone, their quotes join the forgotten
/// set; it flags nothing; a second forget is refused.
// covers: Decision#8, Link#5
#[test]
fn c4c_r3_forget_after_exclude_or_retract() {
    for level in LEVELS {
        let mut s = ModelState::default();
        let (_, d, l) = decision_in(&mut s, "Superseded");
        assert_eq!(state(&s, l), "History");
        // A second link to d, confirmed after d was superseded: it derives
        // to History at once (Link #4), so d2 is not flagged by the delete.
        let d2 = s.add_decision();
        let l2 = s.link(d2, d, LinkKind::Assumes);
        let l2 = l2.ok().filter(|l2| s.confirm_link(*l2).is_ok());
        delete(&mut s, d, level);
        if state(&s, d2) == "NeedsReview" {
            step(&mut s, d2, 5);
        }
        let flagged = s.flagged();
        step(&mut s, d, 8);
        let o = s.get(d).expect("d");
        assert_eq!(o.state, "Deleted", "{level:?}");
        assert!(o.forgotten, "{level:?}: forgotten");
        assert_eq!(state(&s, l), "ContentGone", "{level:?}: History link");
        if let Some(l2) = l2 {
            // (l2 is History, not Confirmed: see above; message kept as written.)
            assert_eq!(state(&s, l2), "ContentGone", "{level:?}: Confirmed link");
            assert!(
                s.forgotten_plaintexts()
                    .contains(&ModelState::plaintext(l2))
            );
        }
        let p = ModelState::plaintext(d);
        assert!(s.forgotten_plaintexts().contains(&p));
        assert!(!s.kept_deleted_plaintexts().contains(&p));
        assert!(s.forgotten_plaintexts().contains(&ModelState::plaintext(l)));
        assert_eq!(s.flagged(), flagged, "{level:?}: Q4, not a change");
        assert!(
            s.apply(&Event::Step { id: d, n: 8 }).is_err(),
            "{level:?}: a decision is forgotten once"
        );
        assert!(all_checks(&s).is_ok(), "{:?}", all_checks(&s));
    }
}

/// specs/C4c R2: a forget (Step #8) from Active is forgotten, as before.
// covers: Decision#8, Link#5
#[test]
fn c4c_r2_forget_from_active_is_forgotten() {
    let mut s = ModelState::default();
    let (_, d, l) = decision_in(&mut s, "Active");
    step(&mut s, d, 8);
    assert!(s.get(d).expect("d").forgotten);
    assert_eq!(state(&s, l), "ContentGone");
    assert!(s.kept_deleted_plaintexts().is_empty());
}

/// specs/C4c R7: at the fixed seed, the C4 generator (what the agreement
/// properties draw) deletes at each level from Active, Needs review and
/// Superseded, forgets an excluded or retracted decision at least once, and
/// keeps at least one Confirmed or History link to an excluded or retracted
/// decision.
// covers: Decision#8
#[test]
fn c4c_r7_fixed_seed_draws_every_level() {
    use proptest::strategy::ValueTree;
    use proptest::test_runner::{Config as ProptestConfig, RngSeed, TestRunner};
    use std::collections::BTreeMap;
    const SEQUENCES: usize = 64;
    const MAX_LEN: usize = 256;
    let mut runner = TestRunner::new(ProptestConfig {
        rng_seed: RngSeed::Fixed(support::FIXED_SEED),
        failure_persistence: None,
        ..ProptestConfig::default()
    });
    let strat = r#gen::events_c4(MAX_LEN);
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    let mut hit = |k: String| *seen.entry(k).or_default() += 1;
    for _ in 0..SEQUENCES {
        let events = strat.new_tree(&mut runner).expect("strategy").current();
        let mut s = ModelState::default();
        for (i, e) in events.iter().enumerate() {
            let before = s.clone();
            s.apply(e)
                .unwrap_or_else(|err| panic!("event #{i} {e:?} rejected: {err}"));
            match e {
                Event::Delete { id, level } => {
                    hit(format!("{level:?} from {}", state(&before, *id)));
                }
                Event::Step { id, n: 8 }
                    if before.get(*id).is_some_and(|o| {
                        o.kind == ObjectKind::Decision && o.state == "Deleted"
                    }) =>
                {
                    hit("forget after exclude or retract".into());
                }
                Event::Step { id, n: 8 }
                    if before
                        .get(*id)
                        .is_some_and(|o| o.kind == ObjectKind::Decision) =>
                {
                    hit(format!("forget from {}", state(&before, *id)));
                }
                _ => {}
            }
            let kept = s.objects().into_iter().any(|id| {
                let o = s.get(id).expect("listed");
                matches!(o.state, "Confirmed" | "History")
                    && o.link.is_some_and(|l| {
                        [l.from, l.to].iter().any(|e| {
                            s.get(*e).is_some_and(|x| {
                                x.kind == ObjectKind::Decision
                                    && x.state == "Deleted"
                                    && !x.forgotten
                            })
                        })
                    })
            });
            if kept {
                hit("kept link to an excluded or retracted decision".into());
            }
        }
    }
    eprintln!("C4c R7 counts at the fixed seed: {seen:?}");
    let mut want: Vec<String> = Vec::new();
    for level in LEVELS {
        for from in ["Active", "NeedsReview", "Superseded"] {
            want.push(format!("{level:?} from {from}"));
        }
    }
    want.push("forget after exclude or retract".into());
    want.push("kept link to an excluded or retracted decision".into());
    let missing: Vec<&String> = want.iter().filter(|k| !seen.contains_key(*k)).collect();
    assert!(
        missing.is_empty(),
        "not drawn: {missing:?}\ncounts: {seen:?}"
    );
}

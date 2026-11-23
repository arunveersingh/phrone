//! T4 R1–R3: reference lifecycle machines (`tests/models/`).
//!
//! Expected tables below are transcribed independently from the transition
//! table in specs/T4/design.md (source of truth), page §16 / formal-model §5.
//!
//! Assumed API (`phrone_harness::models`, design.md "Model API"):
//! - `enum Actor { You, Phrone, World, YouDelete }`: `Copy + Debug + PartialEq + Eq + Ord`
//! - `enum ObjectKind { Decision, Question, Wording, Fact, Link, Principle, CompiledFile, ReviewFlag }`:
//!   `Copy + Debug + PartialEq`
//! - `pub struct Machine { pub kind, pub states, pub initial, pub in_use, pub transitions }`
//!   (all `&'static`, no other fields, so a test can build one in a `static`)
//! - `pub struct Transition { pub n: u8, pub from: &'static str, pub to: &'static str, pub actor: Actor }`
//! - `fn machine(ObjectKind) -> &'static Machine`
//! - `Machine::step(&self, from: &str, n: u8) -> Result<&'static str, String>`
//! - `Machine::reachable_without_you(&self) -> Vec<&'static str>`: states reachable
//!   from "∅" using only `Phrone` and `World` transitions (may or may not list "∅").
//!
//! Conventions: creation transitions have `from: "∅"`; "∅" is NOT listed in
//! `states`. A transition with several sources is one entry per source, same `n`.

use std::collections::BTreeSet;

use phrone_harness::models::{Actor, Machine, ObjectKind, Transition, machine};

use Actor::{Phrone, World, You, YouDelete};

const NONE: &str = "∅";

const ALL_KINDS: [ObjectKind; 8] = [
    ObjectKind::Decision,
    ObjectKind::Question,
    ObjectKind::Wording,
    ObjectKind::Fact,
    ObjectKind::Link,
    ObjectKind::Principle,
    ObjectKind::CompiledFile,
    ObjectKind::ReviewFlag,
];

struct Expected {
    kind: ObjectKind,
    states: &'static [&'static str],
    initial: &'static [&'static str],
    in_use: &'static [&'static str],
    /// (n, from, to, actor)
    transitions: &'static [(u8, &'static str, &'static str, Actor)],
}

fn expected(kind: ObjectKind) -> Expected {
    match kind {
        ObjectKind::Decision => Expected {
            kind,
            states: &[
                "Proposed",
                "Active",
                "Rejected",
                "NeedsReview",
                "Superseded",
                "Deleted",
            ],
            initial: &["Proposed"],
            in_use: &["Active"],
            transitions: &[
                (1, NONE, "Proposed", Phrone),
                (2, "Proposed", "Active", You),
                (3, "Proposed", "Rejected", You),
                (4, "Active", "NeedsReview", World),
                (5, "NeedsReview", "Active", You),
                (6, "Active", "Superseded", You),
                (6, "NeedsReview", "Superseded", You),
                (7, "Active", "Superseded", You),
                (7, "NeedsReview", "Superseded", You),
                (8, "Active", "Deleted", YouDelete),
                (8, "NeedsReview", "Deleted", YouDelete),
                (8, "Superseded", "Deleted", YouDelete),
                // Decision 046 / specs/C3 R18m: forget reaches every state.
                (8, "Proposed", "Deleted", YouDelete),
                (8, "Rejected", "Deleted", YouDelete),
            ],
        },
        ObjectKind::Question => Expected {
            kind,
            states: &["Proposed", "Open", "Merged", "Rejected", "Answered"],
            initial: &["Proposed"],
            in_use: &["Open", "Answered"],
            transitions: &[
                (1, NONE, "Proposed", Phrone),
                (2, "Proposed", "Open", You),
                (3, "Proposed", "Merged", You),
                (4, "Proposed", "Rejected", You),
                (5, "Open", "Answered", You),
                (6, "Answered", "Open", World),
                (7, "Answered", "Answered", Phrone),
            ],
        },
        ObjectKind::Wording => Expected {
            kind,
            states: &["Captured", "Linked", "Forgotten"],
            initial: &["Captured"],
            in_use: &["Linked"],
            transitions: &[
                (1, NONE, "Captured", Phrone),
                (2, "Captured", "Linked", You),
                (3, "Captured", "Forgotten", YouDelete),
                (3, "Linked", "Forgotten", YouDelete),
            ],
        },
        ObjectKind::Fact => Expected {
            kind,
            // T4b R3: the old value is a history record kept by transition 5,
            // not a state.
            states: &["Proposed", "Current", "Unused", "Withdrawn", "Rejected"],
            // "initial Proposed, or Current via 2"
            initial: &["Proposed", "Current"],
            in_use: &["Current"],
            transitions: &[
                (1, NONE, "Proposed", Phrone),
                (2, NONE, "Current", You),
                (3, "Proposed", "Current", You),
                (4, "Proposed", "Rejected", You),
                (5, "Current", "Current", World),
                (6, "Current", "Unused", Phrone),
                (7, "Unused", "Current", Phrone),
                (8, "Unused", "Withdrawn", You),
                (9, "Current", "Withdrawn", World),
                (9, "Unused", "Withdrawn", World),
            ],
        },
        ObjectKind::Link => Expected {
            kind,
            states: &[
                "Proposed",
                "Confirmed",
                "Rejected",
                "History",
                "ContentGone",
            ],
            initial: &["Proposed"],
            in_use: &["Confirmed"],
            transitions: &[
                (1, NONE, "Proposed", Phrone),
                (2, "Proposed", "Confirmed", You),
                (3, "Proposed", "Rejected", You),
                (4, "Confirmed", "History", World),
                (5, "Confirmed", "ContentGone", YouDelete),
                (5, "History", "ContentGone", YouDelete),
            ],
        },
        ObjectKind::Principle => Expected {
            kind,
            states: &[
                "Proposed",
                "Active",
                "Rejected",
                "NeedsReview",
                "Superseded",
                "Retired",
            ],
            // T4b R2: a principle the owner writes starts Active (#2).
            initial: &["Proposed", "Active"],
            in_use: &["Active"],
            transitions: &[
                (1, NONE, "Proposed", Phrone),
                (2, NONE, "Active", You),
                (3, "Proposed", "Active", You),
                (4, "Proposed", "Rejected", You),
                (5, "Active", "NeedsReview", World),
                (6, "NeedsReview", "Active", You),
                (7, "Active", "Superseded", You),
                (7, "NeedsReview", "Superseded", You),
                (8, "Active", "Retired", You),
                (8, "NeedsReview", "Retired", You),
            ],
        },
        ObjectKind::CompiledFile => Expected {
            kind,
            states: &["Preview", "Written", "Stale", "Drifted"],
            initial: &["Preview"],
            in_use: &["Written"],
            transitions: &[
                (1, NONE, "Preview", Phrone),
                (2, "Preview", "Written", You),
                (3, "Written", "Stale", Phrone),
                (4, "Stale", "Preview", Phrone),
                (5, "Written", "Drifted", World),
                (6, "Drifted", "Preview", Phrone),
            ],
        },
        ObjectKind::ReviewFlag => Expected {
            kind,
            states: &["Raised", "Cleared"],
            initial: &["Raised"],
            in_use: &[],
            transitions: &[(1, NONE, "Raised", Phrone), (2, "Raised", "Cleared", You)],
        },
    }
}

fn set<'a>(xs: impl IntoIterator<Item = &'a &'static str>) -> BTreeSet<&'static str> {
    xs.into_iter().copied().collect()
}

type Row = (u8, &'static str, &'static str, Actor);

fn rows(m: &Machine) -> BTreeSet<Row> {
    m.transitions
        .iter()
        .map(|t| (t.n, t.from, t.to, t.actor))
        .collect()
}

// ---------------------------------------------------------------- R1

fn assert_shape(kind: ObjectKind) {
    let m = machine(kind);
    let e = expected(kind);
    assert_eq!(
        m.kind, e.kind,
        "{kind:?}: machine() returned the wrong kind"
    );
    assert_eq!(set(m.states), set(e.states), "{kind:?}: states");
    assert_eq!(m.states.len(), e.states.len(), "{kind:?}: duplicate states");
    assert_eq!(set(m.initial), set(e.initial), "{kind:?}: initial states");
    assert_eq!(set(m.in_use), set(e.in_use), "{kind:?}: in-use states");
    let want: BTreeSet<Row> = e.transitions.iter().copied().collect();
    assert_eq!(rows(m), want, "{kind:?}: transitions");
    assert_eq!(
        m.transitions.len(),
        e.transitions.len(),
        "{kind:?}: duplicate transitions"
    );
}

// covers: Decision#1-8
#[test]
fn r1_decision_machine_matches_table() {
    assert_shape(ObjectKind::Decision);
}

// covers: Question#1-7
#[test]
fn r1_question_machine_matches_table() {
    assert_shape(ObjectKind::Question);
}

// covers: Wording#1-3
#[test]
fn r1_wording_machine_matches_table() {
    assert_shape(ObjectKind::Wording);
}

// covers: Fact#1-9
#[test]
fn r1_fact_machine_matches_table() {
    assert_shape(ObjectKind::Fact);
}

// covers: Link#1-5
#[test]
fn r1_link_machine_matches_table() {
    assert_shape(ObjectKind::Link);
}

// covers: Principle#1-8
#[test]
fn r1_principle_machine_matches_table() {
    assert_shape(ObjectKind::Principle);
}

// covers: CompiledFile#1-6
#[test]
fn r1_compiled_file_machine_matches_table() {
    assert_shape(ObjectKind::CompiledFile);
}

// covers: ReviewFlag#1-2
#[test]
fn r1_review_flag_machine_matches_table() {
    assert_shape(ObjectKind::ReviewFlag);
}

#[test]
fn r1_machines_are_internally_consistent() {
    for kind in ALL_KINDS {
        let m = machine(kind);
        let states = set(m.states);
        assert!(!states.contains(NONE), "{kind:?}: ∅ must not be a state");
        for s in m.initial.iter().chain(m.in_use) {
            assert!(states.contains(s), "{kind:?}: {s} not in states");
        }
        for t in m.transitions {
            assert!(
                t.from == NONE || states.contains(t.from),
                "{kind:?}: #{} from {}",
                t.n,
                t.from
            );
            assert!(states.contains(t.to), "{kind:?}: #{} to {}", t.n, t.to);
        }
        // Every initial state is the target of a creation transition.
        for s in m.initial {
            assert!(
                m.transitions.iter().any(|t| t.from == NONE && t.to == *s),
                "{kind:?}: initial {s} has no ∅ transition"
            );
        }
    }
}

// covers: Decision#1-8, Question#1-7, Wording#1-3, Fact#1-9
// covers: Link#1-5, Principle#1-8, CompiledFile#1-6, ReviewFlag#1-2
#[test]
fn r1_step_follows_every_listed_transition() {
    for kind in ALL_KINDS {
        let m = machine(kind);
        for &(n, from, to, _) in expected(kind).transitions {
            assert_eq!(m.step(from, n), Ok(to), "{kind:?}: step({from}, {n})");
        }
    }
}

// ---------------------------------------------------------------- R2

#[test]
fn r2_unknown_transition_number_is_rejected() {
    for kind in ALL_KINDS {
        let m = machine(kind);
        for from in m.states.iter().copied().chain([NONE]) {
            for n in [0u8, 99, u8::MAX] {
                assert!(
                    m.step(from, n).is_err(),
                    "{kind:?}: step({from}, {n}) must be Err"
                );
            }
        }
    }
}

// covers: Decision#1-8, Question#1-7, Wording#1-3, Fact#1-9
// covers: Link#1-5, Principle#1-8, CompiledFile#1-6, ReviewFlag#1-2
#[test]
fn r2_valid_number_from_wrong_state_is_rejected() {
    // Exhaustive: every (state, n) not in the table is Err; every one in it is Ok.
    for kind in ALL_KINDS {
        let m = machine(kind);
        let e = expected(kind);
        let max_n = e.transitions.iter().map(|t| t.0).max().unwrap_or(0);
        for from in e.states.iter().copied().chain([NONE]) {
            for n in 1..=max_n {
                let listed = e.transitions.iter().find(|t| t.0 == n && t.1 == from);
                match listed {
                    Some(&(_, _, to, _)) => assert_eq!(m.step(from, n), Ok(to)),
                    None => assert!(
                        m.step(from, n).is_err(),
                        "{kind:?}: step({from}, {n}) must be Err, got {:?}",
                        m.step(from, n)
                    ),
                }
            }
        }
    }
}

#[test]
fn r2_specific_wrong_state_examples() {
    let d = machine(ObjectKind::Decision);
    assert!(
        d.step("Rejected", 2).is_err(),
        "a rejected decision cannot be confirmed"
    );
    assert!(d.step("Deleted", 5).is_err());
    assert!(
        d.step("Proposed", 4).is_err(),
        "only an active decision can need review"
    );
    let f = machine(ObjectKind::Fact);
    assert!(f.step("Proposed", 7).is_err(), "Phrone #7 only from Unused");
    assert!(f.step("Withdrawn", 3).is_err());
    let c = machine(ObjectKind::CompiledFile);
    assert!(c.step("Preview", 3).is_err());
    let r = machine(ObjectKind::ReviewFlag);
    assert!(r.step("Cleared", 2).is_err());
}

#[test]
fn r2_unknown_state_is_rejected() {
    for kind in ALL_KINDS {
        let m = machine(kind);
        assert!(m.step("NoSuchState", 1).is_err(), "{kind:?}");
        assert!(m.step("", 2).is_err(), "{kind:?}");
    }
}

// ---------------------------------------------------------------- R3 (G6)

// covers: I5
#[test]
fn r3_g6_no_in_use_state_reachable_without_you() {
    for kind in ALL_KINDS {
        let m = machine(kind);
        let reach = m.reachable_without_you();
        for s in m.in_use {
            assert!(
                !reach.contains(s),
                "{kind:?}: G6 broken, {s} reachable without You: {reach:?}"
            );
        }
    }
}

#[test]
fn r3_reachability_is_not_vacuous() {
    // Phrone creations must show up, so an always-empty result cannot pass R3.
    for kind in ALL_KINDS {
        let m = machine(kind);
        let reach = m.reachable_without_you();
        for t in expected(kind).transitions {
            if t.1 == NONE && t.3 == Phrone {
                assert!(
                    reach.contains(&t.2),
                    "{kind:?}: {} should be reachable via Phrone",
                    t.2
                );
            }
        }
    }
    // Phrone/World chains are followed beyond one hop.
    let c = machine(ObjectKind::CompiledFile).reachable_without_you();
    assert!(c.contains(&"Preview") && !c.contains(&"Stale") && !c.contains(&"Drifted"));
    let q = machine(ObjectKind::Question).reachable_without_you();
    assert!(q.contains(&"Proposed") && !q.contains(&"Merged") && !q.contains(&"Rejected"));
}

static BROKEN_TRANSITIONS: [Transition; 3] = [
    Transition {
        n: 1,
        from: "∅",
        to: "Proposed",
        actor: Actor::Phrone,
    },
    Transition {
        n: 2,
        from: "Proposed",
        to: "Active",
        actor: Actor::Phrone,
    },
    Transition {
        n: 3,
        from: "Proposed",
        to: "Rejected",
        actor: Actor::You,
    },
];

static BROKEN: Machine = Machine {
    kind: ObjectKind::Decision,
    states: &["Proposed", "Active", "Rejected"],
    initial: &["Proposed"],
    in_use: &["Active"],
    transitions: &BROKEN_TRANSITIONS,
};

static BROKEN_VIA_WORLD_TRANSITIONS: [Transition; 3] = [
    Transition {
        n: 1,
        from: "∅",
        to: "Proposed",
        actor: Actor::Phrone,
    },
    Transition {
        n: 2,
        from: "Proposed",
        to: "Waiting",
        actor: Actor::World,
    },
    Transition {
        n: 3,
        from: "Waiting",
        to: "Active",
        actor: Actor::Phrone,
    },
];

static BROKEN_VIA_WORLD: Machine = Machine {
    kind: ObjectKind::Decision,
    states: &["Proposed", "Waiting", "Active"],
    initial: &["Proposed"],
    in_use: &["Active"],
    transitions: &BROKEN_VIA_WORLD_TRANSITIONS,
};

#[test]
fn r3_g6_check_detects_a_phrone_path_to_active() {
    let reach = BROKEN.reachable_without_you();
    assert!(
        reach.contains(&"Active"),
        "mutated machine: Phrone Proposed→Active must be caught"
    );
    assert!(
        !reach.contains(&"Rejected"),
        "You transitions must be excluded"
    );

    let reach = BROKEN_VIA_WORLD.reachable_without_you();
    assert!(
        reach.contains(&"Active"),
        "multi-hop Phrone/World path must be caught"
    );
}

#[test]
fn r3_youdelete_does_not_count_as_a_non_human_path() {
    // YouDelete is removed too (it is a human action); Wording Forgotten is not reachable.
    let w = machine(ObjectKind::Wording).reachable_without_you();
    assert!(!w.contains(&"Forgotten"));
}

// ---------------------------------------------------------------- T4b

/// T4b R1: a decision under review that the owner reverses becomes Superseded.
// covers: Decision#7
#[test]
fn t4b_r1_decision_7_from_needs_review_supersedes() {
    let d = machine(ObjectKind::Decision);
    assert_eq!(d.step("NeedsReview", 7), Ok("Superseded"));
    assert_eq!(d.step("Active", 7), Ok("Superseded"), "#7 from Active kept");
    let sources: BTreeSet<&str> = d
        .transitions
        .iter()
        .filter(|t| t.n == 7)
        .map(|t| t.from)
        .collect();
    assert_eq!(sources, BTreeSet::from(["Active", "NeedsReview"]));
    for t in d.transitions.iter().filter(|t| t.n == 7) {
        assert_eq!(t.actor, You, "Decision #7 from {} must be You", t.from);
        assert_eq!(t.to, "Superseded");
    }
    // #6 unchanged: from Active and NeedsReview, by You.
    let six: BTreeSet<(&str, &str, Actor)> = d
        .transitions
        .iter()
        .filter(|t| t.n == 6)
        .map(|t| (t.from, t.to, t.actor))
        .collect();
    assert_eq!(
        six,
        BTreeSet::from([
            ("Active", "Superseded", You),
            ("NeedsReview", "Superseded", You)
        ])
    );
}

/// T4b R2: a principle the owner writes starts Active; only #2 by You gets there from ∅.
// covers: Principle#2
#[test]
fn t4b_r2_principle_initial_includes_active_via_you_only() {
    let p = machine(ObjectKind::Principle);
    assert_eq!(set(p.initial), BTreeSet::from(["Proposed", "Active"]));
    let into_active_from_none: Vec<&Transition> = p
        .transitions
        .iter()
        .filter(|t| t.from == NONE && t.to == "Active")
        .collect();
    assert_eq!(into_active_from_none.len(), 1, "{into_active_from_none:?}");
    assert_eq!(into_active_from_none[0].n, 2);
    assert_eq!(into_active_from_none[0].actor, You);
    assert_eq!(p.step(NONE, 2), Ok("Active"));
    // Every transition into Active is a You transition.
    for t in p.transitions.iter().filter(|t| t.to == "Active") {
        assert_eq!(
            t.actor, You,
            "Principle #{} into Active from {}",
            t.n, t.from
        );
    }
    // The owner can still revise (#7) or retire (#8) it.
    assert_eq!(p.step("Active", 7), Ok("Superseded"));
    assert_eq!(p.step("Active", 8), Ok("Retired"));
    // G6 still holds.
    let reach = p.reachable_without_you();
    assert!(
        !reach.contains(&"Active"),
        "G6: Principle Active reachable without You: {reach:?}"
    );
}

/// T4b R3: a fact's old value is history kept by #5, not a state.
// covers: Fact#5
#[test]
fn t4b_r3_fact_has_no_old_value_state() {
    let f = machine(ObjectKind::Fact);
    assert!(
        !f.states.contains(&"OldValue"),
        "OldValue must not be a Fact state: {:?}",
        f.states
    );
    assert_eq!(
        set(f.states),
        BTreeSet::from(["Proposed", "Current", "Unused", "Withdrawn", "Rejected"])
    );
    let five: Vec<&Transition> = f.transitions.iter().filter(|t| t.n == 5).collect();
    assert_eq!(five.len(), 1, "{five:?}");
    assert_eq!(
        (five[0].from, five[0].to, five[0].actor),
        ("Current", "Current", World)
    );
}

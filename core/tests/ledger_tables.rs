//! specs/C3 design "Layout": the core keeps its own lifecycle tables;
//! `tests/models/mod.rs` stays the independent reference, and this test
//! compares the two row by row. Also the event vocabulary of decision 043
//! (requirements §3; table `specs/C3/event-kinds-draft.md`).

#[allow(dead_code)]
#[path = "../../tests/models/mod.rs"]
mod models;

use std::collections::BTreeSet;

use phrone_core::objects::{self, ObjectKind};

const KINDS: [ObjectKind; 5] = [
    ObjectKind::Decision,
    ObjectKind::Question,
    ObjectKind::Wording,
    ObjectKind::Fact,
    ObjectKind::Link,
];

fn reference(kind: ObjectKind) -> &'static models::Machine {
    models::machine(match kind {
        ObjectKind::Decision => models::ObjectKind::Decision,
        ObjectKind::Question => models::ObjectKind::Question,
        ObjectKind::Wording => models::ObjectKind::Wording,
        ObjectKind::Fact => models::ObjectKind::Fact,
        ObjectKind::Link => models::ObjectKind::Link,
    })
}

fn set(xs: &[&'static str]) -> BTreeSet<&'static str> {
    xs.iter().copied().collect()
}

#[test]
fn tables_match_the_reference_machines_row_by_row() {
    assert_eq!(objects::NONE, models::NONE);
    for kind in KINDS {
        let m = reference(kind);
        assert_eq!(
            set(objects::states(kind)),
            set(m.states),
            "{kind:?}: states"
        );
        assert_eq!(
            objects::states(kind).len(),
            m.states.len(),
            "{kind:?}: duplicate states"
        );
        assert_eq!(
            set(objects::in_use_states(kind)),
            set(m.in_use),
            "{kind:?}: in-use states"
        );
        let core: Vec<(u8, &str, &str)> = objects::transitions(kind).to_vec();
        let want: Vec<(u8, &str, &str)> =
            m.transitions.iter().map(|t| (t.n, t.from, t.to)).collect();
        for row in &want {
            assert!(core.contains(row), "{kind:?}: core lacks row {row:?}");
        }
        for row in &core {
            assert!(want.contains(row), "{kind:?}: core has extra row {row:?}");
        }
        assert_eq!(core.len(), want.len(), "{kind:?}: duplicate rows");
    }
}

/// Requirements §3, copied independently: (kind, n, event kinds); an empty
/// list is a derived step.
const VOCABULARY: &[(ObjectKind, u8, &[&str])] = &[
    (ObjectKind::Decision, 1, &["decision.proposed"]),
    (ObjectKind::Decision, 2, &["decision.confirmed"]),
    (ObjectKind::Decision, 3, &["decision.rejected"]),
    (ObjectKind::Decision, 4, &[]),
    (ObjectKind::Decision, 5, &["decision.reconfirmed"]),
    (ObjectKind::Decision, 6, &["decision.superseded"]),
    (ObjectKind::Decision, 7, &["decision.reversed"]),
    (
        ObjectKind::Decision,
        8,
        &[
            "decision.excluded",
            "decision.retracted",
            "decision.forgotten",
        ],
    ),
    (ObjectKind::Question, 1, &["question.recorded"]),
    (ObjectKind::Question, 2, &["question.confirmed"]),
    (ObjectKind::Question, 3, &["question.merged"]),
    (ObjectKind::Question, 4, &["question.rejected"]),
    (ObjectKind::Question, 5, &[]),
    (ObjectKind::Question, 6, &[]),
    (ObjectKind::Question, 7, &["question.asked_again"]),
    (ObjectKind::Wording, 1, &["wording.captured"]),
    (ObjectKind::Wording, 2, &[]),
    (ObjectKind::Wording, 3, &["wording.forgotten"]),
    (ObjectKind::Fact, 1, &["fact.recorded"]),
    (ObjectKind::Fact, 2, &["fact.recorded"]),
    (ObjectKind::Fact, 3, &["fact.confirmed"]),
    (ObjectKind::Fact, 4, &["fact.rejected"]),
    (ObjectKind::Fact, 5, &["fact.revised"]),
    (ObjectKind::Fact, 6, &[]),
    (ObjectKind::Fact, 7, &[]),
    (ObjectKind::Fact, 8, &["fact.removed"]),
    (ObjectKind::Fact, 9, &["fact.withdrawn"]),
    (ObjectKind::Link, 1, &["link.proposed"]),
    (ObjectKind::Link, 2, &["link.confirmed"]),
    (ObjectKind::Link, 3, &["link.rejected"]),
    (ObjectKind::Link, 4, &[]),
    (ObjectKind::Link, 5, &[]),
];

#[test]
fn event_vocabulary_matches_decision_043() {
    for &(kind, n, want) in VOCABULARY {
        let got: BTreeSet<&str> = objects::event_kinds(kind, n).iter().copied().collect();
        let want: BTreeSet<&str> = want.iter().copied().collect();
        assert_eq!(got, want, "{kind:?} #{n}");
    }
    // Every numbered step of the reference machines is in the vocabulary,
    // and nothing else is.
    let listed: BTreeSet<(ObjectKind, u8)> = VOCABULARY.iter().map(|&(k, n, _)| (k, n)).collect();
    let numbered: BTreeSet<(ObjectKind, u8)> = KINDS
        .iter()
        .flat_map(|&k| reference(k).transitions.iter().map(move |t| (k, t.n)))
        .collect();
    assert_eq!(listed, numbered);
    for kind in KINDS {
        assert!(objects::event_kinds(kind, 0).is_empty(), "{kind:?} #0");
        assert!(objects::event_kinds(kind, 99).is_empty(), "{kind:?} #99");
    }
}

/// Decision 043 in C3: eight derived steps among the five objects (the other
/// two of the ten are Principle #5 and Compiled file #3).
#[test]
fn derived_steps_in_c3() {
    let derived: BTreeSet<(ObjectKind, u8)> = KINDS
        .iter()
        .flat_map(|&k| reference(k).transitions.iter().map(move |t| (k, t.n)))
        .filter(|&(k, n)| objects::event_kinds(k, n).is_empty())
        .collect();
    let want: BTreeSet<(ObjectKind, u8)> = [
        (ObjectKind::Decision, 4),
        (ObjectKind::Question, 5),
        (ObjectKind::Question, 6),
        (ObjectKind::Wording, 2),
        (ObjectKind::Fact, 6),
        (ObjectKind::Fact, 7),
        (ObjectKind::Link, 4),
        (ObjectKind::Link, 5),
    ]
    .into_iter()
    .collect();
    assert_eq!(derived, want);
}

//! specs/C3 R5 (link signatures, I2), R6 (`assumes` is time-ordered, I3),
//! R7 (one active answer per question, I4). Mirrors the reference model's
//! guard cases (`harness/src/gen.rs`, design "Tests that would prove it").

mod common;
mod ledger_common;

use ledger_common::*;
use phrone_core::ledger::Write;
use phrone_core::objects::{LinkType, ObjectKind};

const ALL_TYPES: [LinkType; 8] = [
    LinkType::SameAs,
    LinkType::PartOf,
    LinkType::Answers,
    LinkType::Raises,
    LinkType::Assumes,
    LinkType::Supersedes,
    LinkType::Reverses,
    LinkType::Follows,
];

const KINDS: [ObjectKind; 4] = [
    ObjectKind::Decision,
    ObjectKind::Question,
    ObjectKind::Wording,
    ObjectKind::Fact,
];

/// The allowed pairs of requirements R5, written out independently.
fn allowed(t: LinkType, a: ObjectKind, b: ObjectKind) -> bool {
    use ObjectKind::{Decision as D, Fact as F, Question as Q, Wording as W};
    match t {
        LinkType::SameAs => (a, b) == (W, Q),
        LinkType::PartOf => (a, b) == (Q, Q),
        LinkType::Answers => (a, b) == (D, Q),
        LinkType::Raises => (a, b) == (D, Q) || (a, b) == (F, Q),
        LinkType::Assumes => (a, b) == (D, D) || (a, b) == (D, F),
        LinkType::Supersedes | LinkType::Reverses => (a, b) == (D, D),
        LinkType::Follows => true,
    }
}

/// An object of `kind`, in use where it can be (so `assumes` targets have a
/// confirmation time), created before any source.
fn target(fx: &mut Fx, kind: ObjectKind) -> String {
    match kind {
        ObjectKind::Decision => fx.active_decision(),
        ObjectKind::Question => fx.open_question(),
        ObjectKind::Wording => fx.wording(),
        ObjectKind::Fact => fx.fact_current(),
        ObjectKind::Link => panic!("not a link end"),
    }
}

/// A fresh source of `kind`: proposed, so it has no confirmation time yet.
fn source(fx: &mut Fx, kind: ObjectKind) -> String {
    match kind {
        ObjectKind::Decision => fx.decision(),
        ObjectKind::Question => fx.question(),
        ObjectKind::Wording => fx.wording(),
        ObjectKind::Fact => fx.fact_proposed(),
        ObjectKind::Link => panic!("not a link end"),
    }
}

// ---------------------------------------------------------------------------
// R5: link signatures (I2).
// ---------------------------------------------------------------------------

/// Every type × every pair of end kinds: accepted exactly when allowed.
#[test]
fn r5_signature_table_is_exact() {
    let mut accepted = 0;
    for t in ALL_TYPES {
        for a in KINDS {
            for b in KINDS {
                let mut fx = Fx::new();
                let to = target(&mut fx, b);
                let from = source(&mut fx, a);
                let w = Fx::link_write(t, &from, &to, None);
                if allowed(t, a, b) {
                    let x = fx
                        .write(w, ENGINE)
                        .unwrap_or_else(|e| panic!("{t:?} {a:?}→{b:?} refused: {e:?}"));
                    let v = fx.view(&x.object_id);
                    assert_eq!(v.kind, ObjectKind::Link);
                    assert_eq!(v.state, "Proposed");
                    assert_eq!(v.link, Some((t, from, to)), "{t:?} {a:?}→{b:?}");
                    accepted += 1;
                } else {
                    fx.refused(w, ENGINE);
                }
            }
        }
    }
    // 1 + 1 + 1 + 2 + 2 + 1 + 1 + 16 allowed pairs.
    assert_eq!(accepted, 25);
}

#[test]
fn r5_ends_must_exist_and_not_be_links() {
    let mut fx = Fx::new();
    let d = fx.active_decision();
    let d2 = fx.active_decision();
    fx.refused(
        Fx::link_write(LinkType::Follows, &d, "dec_missing", None),
        ENGINE,
    );
    fx.refused(
        Fx::link_write(LinkType::Follows, "dec_missing", &d, None),
        ENGINE,
    );
    let l = fx.link(LinkType::Follows, &d, &d2);
    fx.refused(Fx::link_write(LinkType::Follows, &d, &l, None), ENGINE);
    fx.refused(Fx::link_write(LinkType::Follows, &l, &d, None), ENGINE);
    // Control: the same ends without the link are fine.
    fx.link(LinkType::Follows, &d2, &d);
}

#[test]
fn r5_self_links_only_for_follows() {
    let mut fx = Fx::new();
    let d = fx.active_decision();
    let q = fx.open_question();
    fx.refused(Fx::link_write(LinkType::Reverses, &d, &d, None), ENGINE);
    fx.refused(Fx::link_write(LinkType::Supersedes, &d, &d, None), ENGINE);
    fx.refused(Fx::link_write(LinkType::PartOf, &q, &q, None), ENGINE);
    fx.link(LinkType::Follows, &d, &d);
}

#[test]
fn r5_same_as_is_a_function_rejected_links_do_not_count() {
    let mut fx = Fx::new();
    let (q1, q2) = (fx.question(), fx.question());
    let w = fx.wording();
    let l = fx.link(LinkType::SameAs, &w, &q1);
    fx.refused(Fx::link_write(LinkType::SameAs, &w, &q2, None), ENGINE);
    fx.confirm_link(&l);
    fx.refused(Fx::link_write(LinkType::SameAs, &w, &q2, None), ENGINE);
    // A rejected one does not count.
    let w2 = fx.wording();
    let r = fx.link(LinkType::SameAs, &w2, &q1);
    fx.reject_link(&r);
    fx.link(LinkType::SameAs, &w2, &q2);
}

#[test]
fn r5_answers_is_a_function_rejected_links_do_not_count() {
    let mut fx = Fx::new();
    let (q1, q2) = (fx.open_question(), fx.open_question());
    let d = fx.active_decision();
    fx.link(LinkType::Raises, &d, &q1); // raises does not block answers
    let l = fx.link(LinkType::Answers, &d, &q1);
    fx.refused(Fx::link_write(LinkType::Answers, &d, &q2, None), ENGINE);
    fx.reject_link(&l);
    fx.link(LinkType::Answers, &d, &q2);
}

#[test]
fn r5_supersedes_has_one_successor_and_no_cycle() {
    let mut fx = Fx::new();
    let (d1, d2, d3) = (
        fx.active_decision(),
        fx.active_decision(),
        fx.active_decision(),
    );
    fx.link(LinkType::Supersedes, &d2, &d1);
    fx.refused(Fx::link_write(LinkType::Supersedes, &d1, &d2, None), ENGINE); // 2-cycle
    fx.link(LinkType::Supersedes, &d3, &d2);
    fx.refused(Fx::link_write(LinkType::Supersedes, &d1, &d3, None), ENGINE); // 3-cycle
    fx.refused(Fx::link_write(LinkType::Supersedes, &d3, &d1, None), ENGINE); // d1 has a successor
    // A rejected successor link frees the target.
    let d4 = fx.active_decision();
    let d5 = fx.active_decision();
    let s = fx.link(LinkType::Supersedes, &d4, &d5);
    fx.reject_link(&s);
    fx.link(LinkType::Supersedes, &d1, &d5);
}

#[test]
fn r5_part_of_has_no_cycle() {
    let mut fx = Fx::new();
    let q: Vec<String> = (0..4).map(|_| fx.open_question()).collect();
    fx.link(LinkType::PartOf, &q[0], &q[1]);
    fx.link(LinkType::PartOf, &q[1], &q[2]);
    fx.refused(Fx::link_write(LinkType::PartOf, &q[2], &q[0], None), ENGINE);
    fx.link(LinkType::PartOf, &q[0], &q[3]);
    fx.link(LinkType::PartOf, &q[3], &q[2]); // a diamond, not a cycle
    fx.refused(Fx::link_write(LinkType::PartOf, &q[2], &q[3], None), ENGINE);
}

// ---------------------------------------------------------------------------
// R6: `assumes` is time-ordered (I3).
// ---------------------------------------------------------------------------

#[test]
fn r6_confirmation_time_is_the_confirming_event() {
    let mut fx = Fx::new();
    let d = fx.decision();
    assert_eq!(fx.view(&d).confirmed_at, None);
    let c = fx.confirm_decision(&d);
    assert_eq!(fx.view(&d).confirmed_at, Some(c.seq));
    let f = fx.ok(Write::FactRecorded { content: text("f") }, HUMAN);
    assert_eq!(fx.view(&f.object_id).confirmed_at, Some(f.seq), "Fact #2");
    let q = fx.question();
    let qc = fx.ok(Write::QuestionConfirmed { id: q.clone() }, HUMAN);
    assert_eq!(fx.view(&q).confirmed_at, Some(qc.seq));
    let p = fx.fact_proposed();
    let pc = fx.ok(Write::FactConfirmed { id: p.clone() }, HUMAN);
    assert_eq!(fx.view(&p).confirmed_at, Some(pc.seq));
}

#[test]
fn r6_assumes_needs_a_target_confirmed_before_the_source() {
    let mut fx = Fx::new();
    let f = fx.fact_current();
    let d = fx.active_decision(); // confirmed after f
    fx.link(LinkType::Assumes, &d, &f);
    // Target never confirmed.
    let g = fx.fact_proposed();
    fx.refused(Fx::link_write(LinkType::Assumes, &d, &g, None), ENGINE);
    // Target confirmed after the source.
    let late = fx.fact_current();
    fx.refused(Fx::link_write(LinkType::Assumes, &d, &late, None), ENGINE);
    // A rejected decision is never confirmed: it cannot be assumed.
    let r = fx.decision();
    fx.ok(Write::DecisionRejected { id: r.clone() }, HUMAN);
    let d2 = fx.decision();
    fx.refused(Fx::link_write(LinkType::Assumes, &d2, &r, None), ENGINE);
}

#[test]
fn r6_a_proposed_source_may_assume_confirmed_targets() {
    let mut fx = Fx::new();
    let f = fx.fact_current();
    let d = fx.decision();
    let l = fx.link(LinkType::Assumes, &d, &f);
    fx.confirm_link(&l);
    fx.confirm_decision(&d);
    assert!(fx.view(&f).confirmed_at < fx.view(&d).confirmed_at);
    // Neither confirmed: refused.
    let g = fx.fact_proposed();
    let d2 = fx.decision();
    fx.refused(Fx::link_write(LinkType::Assumes, &d2, &g, None), ENGINE);
}

#[test]
fn r6_confirmation_time_stays_when_the_object_leaves_use() {
    let mut fx = Fx::new();
    let d1 = fx.active_decision();
    let t1 = fx.view(&d1).confirmed_at;
    assert!(t1.is_some());
    let by = fx.active_decision(); // R22: an Active partner
    fx.ok(Write::DecisionSuperseded { id: d1.clone(), by }, HUMAN);
    assert_eq!(fx.view(&d1).confirmed_at, t1, "kept after Superseded");
    assert!(!fx.view(&d1).in_use);
    let d2 = fx.decision();
    fx.link(LinkType::Assumes, &d2, &d1);
    let f = fx.fact_current();
    let tf = fx.view(&f).confirmed_at;
    fx.ok(Write::FactWithdrawn { id: f.clone() }, HUMAN);
    assert_eq!(fx.view(&f).confirmed_at, tf, "kept after Withdrawn");
    fx.link(LinkType::Assumes, &d2, &f);
}

#[test]
fn r6_confirmation_time_is_set_once() {
    let mut fx = Fx::new();
    let f = fx.fact_current();
    let t = fx.view(&f).confirmed_at;
    fx.ok(
        Write::FactRevised {
            id: f.clone(),
            content: text("v2"),
        },
        HUMAN,
    );
    assert_eq!(
        fx.view(&f).confirmed_at,
        t,
        "a revision is not a confirmation"
    );
}

// ---------------------------------------------------------------------------
// R7: one active answer per question (I4).
// ---------------------------------------------------------------------------

/// Question q answered by d1; d2 proposed with a confirmed `answers` link.
fn answered(fx: &mut Fx) -> (String, String, String) {
    let q = fx.open_question();
    let d1 = fx.active_decision();
    fx.confirmed_link(LinkType::Answers, &d1, &q);
    let d2 = fx.decision();
    let l2 = fx.link(LinkType::Answers, &d2, &q);
    fx.confirm_link(&l2); // accepted: d2 is not active
    (q, d1, d2)
}

#[test]
fn r7_confirming_a_second_answering_decision_is_refused() {
    let mut fx = Fx::new();
    let (q, d1, d2) = answered(&mut fx);
    fx.refused(Write::DecisionConfirmed { id: d2.clone() }, HUMAN);
    assert_eq!(fx.state(&d2), "Proposed");
    assert_eq!(fx.l.recall(&q), Some(d1.clone()));
    // Reversing d1 frees the question; then d2 can be confirmed.
    fx.ok(Write::DecisionReversed { id: d1 }, HUMAN);
    fx.confirm_decision(&d2);
    assert_eq!(fx.l.recall(&q), Some(d2));
}

#[test]
fn r7_confirming_a_second_answers_link_is_refused() {
    let mut fx = Fx::new();
    let q = fx.open_question();
    let d1 = fx.active_decision();
    fx.confirmed_link(LinkType::Answers, &d1, &q);
    let d2 = fx.active_decision();
    let r = fx.link(LinkType::Raises, &d2, &q);
    fx.confirm_link(&r); // raises is not an answer
    let l2 = fx.link(LinkType::Answers, &d2, &q); // proposing is fine
    fx.refused(Write::LinkConfirmed { id: l2.clone() }, HUMAN);
    assert_eq!(fx.state(&l2), "Proposed");
    // After d1 is excluded, the link can be confirmed.
    fx.ok(Write::DecisionExcluded { id: d1 }, HUMAN);
    fx.confirm_link(&l2);
    assert_eq!(fx.l.recall(&q), Some(d2));
}

#[test]
fn r7_unconfirmed_or_other_answers_do_not_count() {
    let mut fx = Fx::new();
    let q = fx.open_question();
    let d1 = fx.active_decision();
    fx.confirmed_link(LinkType::Answers, &d1, &q);
    // A proposed answers link does not block confirming its decision.
    let d3 = fx.decision();
    fx.link(LinkType::Answers, &d3, &q);
    fx.confirm_decision(&d3);
    // A decision answering another question is not a second answer of q.
    let other = fx.open_question();
    let d4 = fx.decision();
    fx.confirmed_link(LinkType::Answers, &d4, &other);
    fx.confirm_decision(&d4);
    assert_eq!(fx.l.recall(&q), Some(d1));
    assert_eq!(fx.l.recall(&other), Some(d4));
}

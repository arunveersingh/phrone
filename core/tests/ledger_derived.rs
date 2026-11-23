//! specs/C3 §5 (derived steps: Wording #2, Question #5 / #6, Link #4 / #5,
//! with the readings marked [Y22.5]), R12 (what a reader sees) and R13
//! (a rejected decision is never evidence and never recalled; S10).
//! Decision 043: derived steps have no event of their own.

mod common;
mod ledger_common;

use ledger_common::*;
use phrone_core::ledger::Write;
use phrone_core::objects::{LinkType, ObjectKind};

fn sorted(mut v: Vec<String>) -> Vec<String> {
    v.sort();
    v
}

// ---------------------------------------------------------------------------
// Derived steps have no event.
// ---------------------------------------------------------------------------

/// A write that causes derived steps appends exactly one event (or, for a
/// forget, only what C2 `forget` writes); never one per derived step.
#[test]
fn derived_steps_append_no_event() {
    let mut fx = Fx::new();
    let q = fx.question();
    let d = fx.active_decision();
    let w = fx.wording();
    let l = fx.link(LinkType::Answers, &d, &q);
    let s = fx.link(LinkType::SameAs, &w, &q);
    fx.confirm_link(&l);
    let before = fx.count();
    fx.ok(Write::QuestionConfirmed { id: q.clone() }, HUMAN);
    assert_eq!(fx.state(&q), "Answered", "#2 then derived #5");
    assert_eq!(fx.count(), before + 1, "Question #5 wrote an event");
    let before = fx.count();
    fx.confirm_link(&s);
    assert_eq!(fx.state(&w), "Linked");
    assert_eq!(fx.count(), before + 1, "Wording #2 wrote an event");
    let before = fx.count();
    // R22: the partner must be Active (two events: proposed, confirmed).
    let by = fx.active_decision();
    let before_sup = fx.count();
    assert_eq!(before_sup, before + 2);
    fx.ok(Write::DecisionSuperseded { id: d, by }, HUMAN);
    assert_eq!(fx.state(&q), "Open");
    assert_eq!(fx.state(&l), "History");
    assert_eq!(
        fx.count(),
        before_sup + 1,
        "Question #6 / Link #4 wrote events"
    );
    // No stored event names a derived step.
    for (seq, _) in fx.l.store().stored().expect("stored") {
        let st = statement(&fx.l, seq);
        let p = &st["predicate"];
        let kind = p["header"]["kind"].as_str().unwrap_or("");
        let n = p["body"]["transition"].as_u64();
        let derived = matches!(
            (kind.split('.').next().unwrap_or(""), n),
            ("question", Some(5 | 6)) | ("wording", Some(2)) | ("link", Some(4 | 5))
        );
        assert!(!derived, "seq {seq}: {kind} #{n:?} is a derived step");
    }
}

// ---------------------------------------------------------------------------
// Wording #2: Captured → Linked on a confirmed `same_as` link.
// ---------------------------------------------------------------------------

#[test]
fn wording_2_linked_by_a_confirmed_same_as() {
    let mut fx = Fx::new();
    let q = fx.question();
    let w = fx.wording();
    let l = fx.link(LinkType::SameAs, &w, &q);
    assert_eq!(fx.state(&w), "Captured", "a proposed link does not link");
    assert!(!fx.view(&w).in_use);
    fx.confirm_link(&l);
    assert_eq!(fx.state(&w), "Linked");
    assert!(fx.view(&w).in_use);
    // Stays Linked (no step back); forgetting is still possible from Linked.
    fx.ok(Write::WordingForgotten { id: w.clone() }, HUMAN);
    assert_eq!(fx.state(&w), "Forgotten");
}

#[test]
fn wording_2_not_from_a_rejected_same_as() {
    let mut fx = Fx::new();
    let q = fx.question();
    let w = fx.wording();
    let l = fx.link(LinkType::SameAs, &w, &q);
    fx.reject_link(&l);
    assert_eq!(fx.state(&w), "Captured");
    // Other link types from a wording do not link it (`follows` is any → any).
    let f = fx.link(LinkType::Follows, &w, &q);
    fx.confirm_link(&f);
    assert_eq!(fx.state(&w), "Captured");
}

// ---------------------------------------------------------------------------
// Question #5 and #6.
// ---------------------------------------------------------------------------

#[test]
fn question_5_answered_when_an_active_decision_answers() {
    let mut fx = Fx::new();
    let q = fx.open_question();
    let d = fx.active_decision();
    let l = fx.link(LinkType::Answers, &d, &q);
    assert_eq!(
        fx.state(&q),
        "Open",
        "a proposed answers link does not answer"
    );
    fx.confirm_link(&l);
    assert_eq!(fx.state(&q), "Answered");
    assert!(fx.view(&q).in_use);
}

#[test]
fn question_5_when_the_decision_is_confirmed_after_the_link() {
    let mut fx = Fx::new();
    let q = fx.open_question();
    let d = fx.decision();
    fx.confirmed_link(LinkType::Answers, &d, &q);
    assert_eq!(fx.state(&q), "Open", "a proposed decision is not active");
    fx.confirm_decision(&d);
    assert_eq!(fx.state(&q), "Answered");
}

/// Reading: a question that is still Proposed waits, and is checked again
/// when confirmed.
#[test]
fn question_5_a_proposed_question_waits() {
    let mut fx = Fx::new();
    let q = fx.question();
    let d = fx.active_decision();
    fx.confirmed_link(LinkType::Answers, &d, &q);
    assert_eq!(fx.state(&q), "Proposed");
    fx.ok(Write::QuestionConfirmed { id: q.clone() }, HUMAN);
    assert_eq!(fx.state(&q), "Answered");
}

#[test]
fn question_5_never_from_a_rejected_decision() {
    let mut fx = Fx::new();
    let q = fx.open_question();
    let d = fx.decision();
    fx.confirmed_link(LinkType::Answers, &d, &q);
    fx.ok(Write::DecisionRejected { id: d }, HUMAN);
    assert_eq!(fx.state(&q), "Open");
}

/// Question #6 for every way an answer goes: superseded, reversed, and the
/// three delete levels.
#[test]
fn question_6_open_again_when_the_answer_goes() {
    type Gone = fn(&mut Fx, &str) -> Write;
    let ways: [(&str, Gone); 5] = [
        ("superseded", |fx, d| Write::DecisionSuperseded {
            id: d.into(),
            by: fx.active_decision(), // R22: an Active partner
        }),
        ("reversed", |_, d| Write::DecisionReversed { id: d.into() }),
        ("excluded", |_, d| Write::DecisionExcluded { id: d.into() }),
        ("retracted", |_, d| Write::DecisionRetracted {
            id: d.into(),
        }),
        ("forgotten", |_, d| Write::DecisionForgotten {
            id: d.into(),
        }),
    ];
    for (name, gone) in ways {
        let mut fx = Fx::new();
        let q = fx.open_question();
        let d = fx.active_decision();
        fx.confirmed_link(LinkType::Answers, &d, &q);
        assert_eq!(fx.state(&q), "Answered");
        let w = gone(&mut fx, &d);
        fx.ok(w, HUMAN);
        assert_eq!(fx.state(&q), "Open", "{name}: Question #6");
        assert_eq!(fx.l.recall(&q), None, "{name}");
        // A new answer answers it again (#5 once more).
        let d2 = fx.active_decision();
        fx.confirmed_link(LinkType::Answers, &d2, &q);
        assert_eq!(fx.state(&q), "Answered", "{name}: answered again");
    }
}

#[test]
fn question_6_not_while_the_answer_stays() {
    let mut fx = Fx::new();
    let q = fx.open_question();
    let d = fx.active_decision();
    fx.confirmed_link(LinkType::Answers, &d, &q);
    // Unrelated changes leave the question answered.
    let other = fx.active_decision();
    fx.ok(Write::DecisionReversed { id: other }, HUMAN);
    let f = fx.fact_current();
    fx.ok(Write::FactWithdrawn { id: f }, HUMAN);
    let w = fx.wording();
    fx.ok(
        Write::QuestionAskedAgain {
            id: q.clone(),
            wording: w,
        },
        ENGINE,
    );
    assert_eq!(fx.state(&q), "Answered");
}

// ---------------------------------------------------------------------------
// Link #4: Confirmed → History when one end is a Superseded decision.
// ---------------------------------------------------------------------------

/// [Y22.5]: every link type, including the `supersedes` link itself.
#[test]
fn link_4_every_confirmed_link_of_a_superseded_decision() {
    let mut fx = Fx::new();
    let q = fx.open_question();
    let f = fx.fact_current();
    let d1 = fx.active_decision();
    let d0 = fx.active_decision();
    let d2 = fx.active_decision(); // R22: an Active partner
    let answers = fx.confirmed_link(LinkType::Answers, &d1, &q);
    let raises = fx.confirmed_link(LinkType::Raises, &d1, &q);
    let assumes = fx.confirmed_link(LinkType::Assumes, &d1, &f);
    let follows_in = fx.confirmed_link(LinkType::Follows, &f, &d1);
    let reverses = fx.confirmed_link(LinkType::Reverses, &d1, &d0);
    let sup = fx.confirmed_link(LinkType::Supersedes, &d2, &d1);
    let proposed = fx.link(LinkType::Follows, &d1, &f);
    let rejected = fx.link(LinkType::Follows, &q, &d1);
    fx.reject_link(&rejected);
    let unrelated = fx.confirmed_link(LinkType::Follows, &d0, &f);
    fx.ok(
        Write::DecisionSuperseded {
            id: d1.clone(),
            by: d2.clone(),
        },
        HUMAN,
    );
    assert_eq!(fx.state(&d1), "Superseded");
    for l in [&answers, &raises, &assumes, &follows_in, &reverses, &sup] {
        assert_eq!(fx.state(l), "History", "{l}: {:?}", fx.view(l).link);
        assert!(!fx.view(l).in_use);
    }
    assert_eq!(fx.state(&proposed), "Proposed", "no #4 from Proposed");
    assert_eq!(fx.state(&rejected), "Rejected", "no #4 from Rejected");
    assert_eq!(fx.state(&unrelated), "Confirmed");
}

#[test]
fn link_4_also_when_reversed() {
    let mut fx = Fx::new();
    let q = fx.open_question();
    let d = fx.active_decision();
    let l = fx.confirmed_link(LinkType::Answers, &d, &q);
    fx.ok(Write::DecisionReversed { id: d.clone() }, HUMAN);
    assert_eq!(fx.state(&d), "Superseded", "Decision #7 goes to Superseded");
    assert_eq!(fx.state(&l), "History");
}

/// A link confirmed while an end is already Superseded goes to History at once.
#[test]
fn link_4_for_a_link_confirmed_after_the_supersede() {
    let mut fx = Fx::new();
    let d1 = fx.active_decision();
    let d2 = fx.active_decision(); // R22: an Active partner
    let l = fx.link(LinkType::Supersedes, &d2, &d1);
    fx.ok(Write::DecisionSuperseded { id: d1, by: d2 }, HUMAN);
    assert_eq!(fx.state(&l), "Proposed");
    fx.confirm_link(&l);
    assert_eq!(fx.state(&l), "History");
}

/// [Y22.5]: an excluded or retracted decision keeps its links as they are.
#[test]
fn link_4_and_5_not_for_excluded_or_retracted() {
    for excluded in [true, false] {
        let mut fx = Fx::new();
        let q = fx.open_question();
        let d = fx.active_decision();
        let l = fx.link_quoted(LinkType::Answers, &d, &q, "kept-quote");
        fx.confirm_link(&l.object_id);
        let w = if excluded {
            Write::DecisionExcluded { id: d.clone() }
        } else {
            Write::DecisionRetracted { id: d.clone() }
        };
        fx.ok(w, HUMAN);
        assert_eq!(fx.state(&d), "Deleted");
        assert_eq!(fx.state(&l.object_id), "Confirmed", "excluded={excluded}");
        assert!(
            fx.content(l.seq).is_some(),
            "the quote stays (excluded={excluded})"
        );
    }
}

// ---------------------------------------------------------------------------
// Link #5: Confirmed or History → ContentGone when an end is forgotten.
// ---------------------------------------------------------------------------

#[test]
fn link_5_when_a_wording_is_forgotten() {
    let mut fx = Fx::new();
    let q = fx.question();
    let w = fx.wording();
    let l = fx.link_quoted(LinkType::SameAs, &w, &q, "w-quote");
    fx.confirm_link(&l.object_id);
    let other = fx.confirmed_link(LinkType::Follows, &q, &q);
    fx.ok(Write::WordingForgotten { id: w }, HUMAN);
    assert_eq!(fx.state(&l.object_id), "ContentGone");
    assert!(!fx.view(&l.object_id).in_use);
    assert_eq!(
        fx.content(l.seq),
        None,
        "the link's quote is forgotten with the end"
    );
    assert!(!fx.in_files(&secret("w-quote")));
    assert_eq!(fx.state(&other), "Confirmed");
}

#[test]
fn link_5_when_a_decision_is_forgotten() {
    let mut fx = Fx::new();
    let q = fx.open_question();
    let f = fx.fact_current();
    let d = fx.active_decision();
    let a = fx.link_quoted(LinkType::Answers, &d, &q, "a-quote");
    fx.confirm_link(&a.object_id);
    let b = fx.link_quoted(LinkType::Assumes, &d, &f, "b-quote");
    fx.confirm_link(&b.object_id);
    fx.ok(Write::DecisionForgotten { id: d.clone() }, HUMAN);
    assert_eq!(fx.state(&d), "Deleted");
    for (l, tag) in [(&a, "a-quote"), (&b, "b-quote")] {
        assert_eq!(fx.state(&l.object_id), "ContentGone");
        assert_eq!(fx.content(l.seq), None);
        assert!(!fx.in_files(&secret(tag)));
    }
    assert_eq!(fx.state(&q), "Open", "Question #6 as well");
}

#[test]
fn link_5_from_history() {
    let mut fx = Fx::new();
    let q = fx.open_question();
    let d1 = fx.active_decision();
    let l = fx.link_quoted(LinkType::Answers, &d1, &q, "h-quote");
    fx.confirm_link(&l.object_id);
    let by = fx.active_decision(); // R22: an Active partner
    fx.ok(Write::DecisionSuperseded { id: d1.clone(), by }, HUMAN);
    assert_eq!(fx.state(&l.object_id), "History");
    assert!(fx.content(l.seq).is_some(), "History keeps the quote");
    fx.ok(Write::DecisionForgotten { id: d1 }, HUMAN);
    assert_eq!(fx.state(&l.object_id), "ContentGone");
    assert_eq!(fx.content(l.seq), None);
}

/// [Y22.5]: a Proposed or Rejected link has no #5; its quote is forgotten
/// all the same and its state stays.
#[test]
fn link_5_reading_proposed_and_rejected_links_keep_their_state() {
    let mut fx = Fx::new();
    let (q1, q2) = (fx.question(), fx.question());
    let w = fx.wording();
    let r = fx.link_quoted(LinkType::SameAs, &w, &q1, "r-quote");
    fx.reject_link(&r.object_id);
    let p = fx.link_quoted(LinkType::SameAs, &w, &q2, "p-quote");
    fx.ok(Write::WordingForgotten { id: w }, HUMAN);
    assert_eq!(fx.state(&r.object_id), "Rejected");
    assert_eq!(fx.state(&p.object_id), "Proposed");
    for (l, tag) in [(&r, "r-quote"), (&p, "p-quote")] {
        assert_eq!(fx.content(l.seq), None, "{tag} forgotten with the end");
        assert!(!fx.in_files(&secret(tag)));
    }
    // A link without a quote is fine too.
    let d = fx.active_decision();
    let w2 = fx.wording();
    let bare = fx.confirmed_link(LinkType::Follows, &w2, &d);
    fx.ok(Write::WordingForgotten { id: w2 }, HUMAN);
    assert_eq!(fx.state(&bare), "ContentGone");
}

/// Derived states survive replay.
#[test]
fn derived_states_are_rebuilt_by_replay() {
    let mut fx = Fx::new();
    let q = fx.open_question();
    let w = fx.wording();
    let s = fx.confirmed_link(LinkType::SameAs, &w, &q);
    let d1 = fx.active_decision();
    let a = fx.confirmed_link(LinkType::Answers, &d1, &q);
    let by = fx.active_decision(); // R22: an Active partner
    fx.ok(Write::DecisionSuperseded { id: d1, by }, HUMAN);
    let w2 = fx.wording();
    let g = fx.confirmed_link(LinkType::Follows, &w2, &q);
    fx.ok(Write::WordingForgotten { id: w2 }, HUMAN);
    let want = fx.l.objects();
    let fx = fx.reopen();
    assert_eq!(fx.l.objects(), want);
    assert_eq!(fx.state(&w), "Linked");
    assert_eq!(fx.state(&s), "Confirmed");
    assert_eq!(fx.state(&a), "History");
    assert_eq!(fx.state(&q), "Open");
    assert_eq!(fx.state(&g), "ContentGone");
}

// ---------------------------------------------------------------------------
// R12: what a reader sees.
// ---------------------------------------------------------------------------

#[test]
fn r12_objects_in_creation_order_with_kind_state_and_link() {
    let mut fx = Fx::new();
    assert!(fx.l.objects().is_empty());
    let d = fx.decision();
    let q = fx.question();
    let w = fx.wording();
    let f = fx.fact_current();
    let l = fx.link(LinkType::Answers, &d, &q);
    let got: Vec<(String, ObjectKind, &str)> =
        fx.l.objects()
            .into_iter()
            .map(|o| (o.id, o.kind, o.state))
            .collect();
    assert_eq!(
        got,
        vec![
            (d.clone(), ObjectKind::Decision, "Proposed"),
            (q.clone(), ObjectKind::Question, "Proposed"),
            (w.clone(), ObjectKind::Wording, "Captured"),
            (f.clone(), ObjectKind::Fact, "Current"),
            (l.clone(), ObjectKind::Link, "Proposed"),
        ]
    );
    assert_eq!(
        fx.view(&l).link,
        Some((LinkType::Answers, d.clone(), q.clone()))
    );
    for id in [&d, &q, &w, &f] {
        assert_eq!(fx.view(id).link, None, "{id} is not a link");
    }
    assert!(fx.view(&f).in_use);
    assert!(fx.view(&f).confirmed_at.is_some());
    assert!(fx.l.object("dec_nope").is_none());
    // A step updates the view in place; order stays.
    fx.confirm_decision(&d);
    let v = fx.view(&d);
    assert_eq!((v.state, v.in_use), ("Active", true));
    assert_eq!(fx.l.objects()[0].id, d);
}

#[test]
fn r12_in_use_follows_the_machine() {
    let mut fx = Fx::new();
    let q = fx.open_question();
    assert!(fx.view(&q).in_use, "Open is in use");
    let d = fx.active_decision();
    let l = fx.confirmed_link(LinkType::Answers, &d, &q);
    assert!(fx.view(&q).in_use, "Answered is in use");
    assert!(fx.view(&l).in_use, "Confirmed is in use");
    let r = fx.decision();
    fx.ok(Write::DecisionRejected { id: r.clone() }, HUMAN);
    assert!(!fx.view(&r).in_use);
    fx.ok(Write::DecisionReversed { id: d.clone() }, HUMAN);
    assert!(!fx.view(&d).in_use, "Superseded is not in use");
    assert!(!fx.view(&l).in_use, "History is not in use");
}

// ---------------------------------------------------------------------------
// R13: a rejected decision is never evidence and never recalled.
// ---------------------------------------------------------------------------

#[test]
fn r13_rejected_decision_is_never_evidence_never_recalled() {
    let mut fx = Fx::new();
    let q = fx.open_question();
    let d = fx.decision();
    // Even with a confirmed answers link (allowed while d is proposed).
    fx.confirmed_link(LinkType::Answers, &d, &q);
    assert!(
        fx.l.evidence().is_empty(),
        "a proposed decision is not evidence"
    );
    fx.ok(Write::DecisionRejected { id: d.clone() }, HUMAN);
    let v = fx.view(&d);
    assert_eq!(v.state, "Rejected");
    assert!(!v.in_use, "a rejected decision is not active");
    assert!(!fx.l.evidence().contains(&d));
    assert_eq!(fx.l.recall(&q), None);
    assert_eq!(fx.state(&q), "Open", "it is not an answer");
    // Still true after replay.
    let fx = fx.reopen();
    assert!(!fx.l.evidence().contains(&d));
    assert_eq!(fx.l.recall(&q), None);
}

#[test]
fn r13_evidence_is_the_active_decisions() {
    let mut fx = Fx::new();
    let q = fx.open_question();
    let a = fx.active_decision();
    let b = fx.active_decision();
    let _proposed = fx.decision();
    let r = fx.decision();
    fx.ok(Write::DecisionRejected { id: r }, HUMAN);
    let s = fx.active_decision();
    // R22: the partner must be Active; `b` is, and is evidence anyway.
    fx.ok(
        Write::DecisionSuperseded {
            id: s,
            by: b.clone(),
        },
        HUMAN,
    );
    let x = fx.active_decision();
    fx.ok(Write::DecisionExcluded { id: x }, HUMAN);
    fx.confirmed_link(LinkType::Answers, &a, &q);
    assert_eq!(sorted(fx.l.evidence()), sorted(vec![a.clone(), b]));
    assert_eq!(fx.l.recall(&q), Some(a));
    let empty = fx.open_question();
    assert_eq!(fx.l.recall(&empty), None);
    assert_eq!(fx.l.recall("q_nope"), None);
}

/// Spec 8b point 6: the confirmation time comes only from a step of yours;
/// a derived step (Wording #2, Question #5) never sets it.
#[test]
fn spec8b_6_derived_steps_set_no_confirmation_time() {
    let mut fx = Fx::new();
    let q = fx.question();
    let w = fx.wording();
    fx.confirmed_link(LinkType::SameAs, &w, &q);
    assert_eq!(fx.state(&w), "Linked");
    assert_eq!(fx.view(&w).confirmed_at, None, "Wording #2 is derived");
    let d = fx.active_decision();
    fx.confirmed_link(LinkType::Answers, &d, &q);
    assert_eq!(fx.state(&q), "Proposed");
    let c = fx.ok(Write::QuestionConfirmed { id: q.clone() }, HUMAN);
    assert_eq!(fx.state(&q), "Answered", "#2, then derived #5");
    assert_eq!(fx.view(&q).confirmed_at, Some(c.seq), "the time of #2");
    // Answered → Open → Answered again keeps it.
    fx.ok(Write::DecisionReversed { id: d }, HUMAN);
    let d2 = fx.active_decision();
    fx.confirmed_link(LinkType::Answers, &d2, &q);
    assert_eq!(fx.state(&q), "Answered");
    assert_eq!(fx.view(&q).confirmed_at, Some(c.seq));
    let fx = fx.reopen();
    assert_eq!(fx.view(&w).confirmed_at, None);
    assert_eq!(fx.view(&q).confirmed_at, Some(c.seq));
}

//! specs/C3 R1 (ids), R2 (content and plain body), R3 (lifecycle), R4 (human
//! gate, I5), R8 (named partners), and the C4 steps of [Y22.2] (built in C4).
//! Decision 043 (one event kind per step, body carries `object_id` and
//! `transition`); decisions 005, 038 (content under the object's own key).

mod common;
mod ledger_common;

use ledger_common::*;
use phrone_core::ledger::Write;
use phrone_core::objects::{LinkType, ObjectKind};
use serde_json::json;

// ---------------------------------------------------------------------------
// R1: ids.
// ---------------------------------------------------------------------------

#[test]
fn r1_new_objects_get_ids_prefixed_by_kind() {
    let mut fx = Fx::new();
    let d = fx.decision();
    let q = fx.question();
    let w = fx.wording();
    let f = fx.fact_proposed();
    let l = fx.link(LinkType::SameAs, &w, &q);
    for (id, prefix, kind) in [
        (&d, "dec_", ObjectKind::Decision),
        (&q, "q_", ObjectKind::Question),
        (&w, "qi_", ObjectKind::Wording),
        (&f, "fact_", ObjectKind::Fact),
        (&l, "lnk_", ObjectKind::Link),
    ] {
        assert!(
            id.starts_with(prefix),
            "{kind:?} id {id} must start with {prefix}"
        );
        assert!(
            id.len() > prefix.len(),
            "{kind:?} id {id} has nothing after the prefix"
        );
        assert_eq!(fx.view(id).kind, kind);
        assert_eq!(&fx.view(id).id, id);
    }
    // `q_` is not a prefix of `qi_` ids by accident: kinds stay apart.
    assert!(!w.starts_with("q_"));
}

#[test]
fn r1_ids_are_distinct_and_survive_replay() {
    let mut fx = Fx::new();
    let ids: Vec<String> = (0..6).map(|_| fx.decision()).collect();
    let mut sorted = ids.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(sorted.len(), ids.len(), "duplicate ids: {ids:?}");
    let fx = fx.reopen();
    let after: Vec<String> = fx.l.objects().into_iter().map(|o| o.id).collect();
    assert_eq!(after, ids, "replay keeps ids and creation order");
}

// ---------------------------------------------------------------------------
// R2: content encrypted under the object's own key; the rest is plain.
// ---------------------------------------------------------------------------

#[test]
fn r2_content_is_encrypted_and_readable_per_kind() {
    let mut fx = Fx::new();
    let d = fx.decision_w("r2-dec");
    let q = fx.ok(
        Write::QuestionRecorded {
            content: text("r2-q"),
        },
        ENGINE,
    );
    let w = fx.wording_w("r2-w");
    let f = fx.ok(
        Write::FactRecorded {
            content: text("r2-f"),
        },
        ENGINE,
    );
    let l = fx.link_quoted(LinkType::SameAs, &w.object_id, &q.object_id, "r2-quote");
    for (seq, tag) in [
        (d.seq, "r2-dec"),
        (q.seq, "r2-q"),
        (w.seq, "r2-w"),
        (f.seq, "r2-f"),
    ] {
        assert_eq!(fx.content(seq), Some(text(tag)), "content of seq {seq}");
        assert!(!fx.in_files(&secret(tag)), "{tag}: plaintext in the files");
    }
    // The basis quote is the link's content.
    let c = fx.content(l.seq).expect("link content");
    assert!(
        c.to_string().contains(&secret("r2-quote")),
        "basis quote readable through C2: {c}"
    );
    assert!(
        !fx.in_files(&secret("r2-quote")),
        "basis quote in plaintext"
    );
}

#[test]
fn r2_fact_revision_is_encrypted_content() {
    let mut fx = Fx::new();
    let f = fx.fact_current();
    let r = fx.ok(
        Write::FactRevised {
            id: f.clone(),
            content: text("r2-revised"),
        },
        HUMAN,
    );
    assert_eq!(r.object_id, f);
    assert_eq!(fx.content(r.seq), Some(text("r2-revised")));
    assert!(!fx.in_files(&secret("r2-revised")));
    assert_eq!(fx.state(&f), "Current", "Fact #5 is Current → Current");
}

/// The events written so far, with the kind and number each must carry.
struct Rec(Vec<(u64, String, &'static str, u64)>);

impl Rec {
    /// Write `w` and remember it; returns the object id.
    fn w(&mut self, fx: &mut Fx, w: Write, prov: &str, kind: &'static str, n: u64) -> String {
        let x = fx.ok(w, prov);
        self.0.push((x.seq, x.object_id.clone(), kind, n));
        x.object_id
    }
}

fn plain_link(t: LinkType, from: &str, to: &str) -> Write {
    Fx::link_write(t, from, to, None)
}

/// Decision 043 point 2: every event body carries `object_id` and
/// `transition`, and the kind is the one of the table (requirements §3).
/// The two forgotten kinds are left out here (see the report: C2 `forget`
/// writes its own kind).
#[test]
fn r2_every_event_is_named_and_numbered() {
    let mut fx = Fx::new();
    let mut r = Rec(Vec::new());
    let fx = &mut fx;
    // Decision
    let proposed = |t: &str| Write::DecisionProposed {
        content: text(t),
        origin: "test".into(),
    };
    let d1 = r.w(fx, proposed("a"), ENGINE, "decision.proposed", 1);
    r.w(
        fx,
        Write::DecisionConfirmed { id: d1.clone() },
        HUMAN,
        "decision.confirmed",
        2,
    );
    let d2 = r.w(fx, proposed("b"), MINED, "decision.proposed", 1);
    r.w(
        fx,
        Write::DecisionRejected { id: d2 },
        HUMAN,
        "decision.rejected",
        3,
    );
    let d3 = fx.active_decision(); // R22: an Active partner
    r.w(
        fx,
        Write::DecisionSuperseded { id: d1, by: d3 },
        HUMAN,
        "decision.superseded",
        6,
    );
    let d4 = fx.active_decision();
    r.w(
        fx,
        Write::DecisionReversed { id: d4 },
        HUMAN,
        "decision.reversed",
        7,
    );
    let d5 = fx.active_decision();
    r.w(
        fx,
        Write::DecisionExcluded { id: d5 },
        HUMAN,
        "decision.excluded",
        8,
    );
    let d6 = fx.active_decision();
    r.w(
        fx,
        Write::DecisionRetracted { id: d6 },
        HUMAN,
        "decision.retracted",
        8,
    );
    // Question
    let q = r.w(
        fx,
        Write::QuestionRecorded { content: text("q") },
        ENGINE,
        "question.recorded",
        1,
    );
    r.w(
        fx,
        Write::QuestionConfirmed { id: q.clone() },
        HUMAN,
        "question.confirmed",
        2,
    );
    let q2 = fx.question();
    let q3 = fx.question();
    r.w(
        fx,
        Write::QuestionMerged {
            id: q2,
            into: q.clone(),
        },
        HUMAN,
        "question.merged",
        3,
    );
    r.w(
        fx,
        Write::QuestionRejected { id: q3 },
        HUMAN,
        "question.rejected",
        4,
    );
    let da = fx.active_decision();
    fx.confirmed_link(LinkType::Answers, &da, &q);
    assert_eq!(fx.state(&q), "Answered");
    let w = fx.wording();
    r.w(
        fx,
        Write::QuestionAskedAgain { id: q, wording: w },
        ENGINE,
        "question.asked_again",
        7,
    );
    // Wording
    r.w(
        fx,
        Write::WordingCaptured { content: text("w") },
        ENGINE,
        "wording.captured",
        1,
    );
    // Fact
    let f1 = r.w(
        fx,
        Write::FactRecorded {
            content: text("f1"),
        },
        ENGINE,
        "fact.recorded",
        1,
    );
    let f2 = r.w(
        fx,
        Write::FactRecorded {
            content: text("f2"),
        },
        HUMAN,
        "fact.recorded",
        2,
    );
    r.w(
        fx,
        Write::FactConfirmed { id: f1 },
        HUMAN,
        "fact.confirmed",
        3,
    );
    let f3 = fx.fact_proposed();
    r.w(
        fx,
        Write::FactRejected { id: f3 },
        HUMAN,
        "fact.rejected",
        4,
    );
    let revised = Write::FactRevised {
        id: f2.clone(),
        content: text("f2b"),
    };
    r.w(fx, revised, HUMAN, "fact.revised", 5);
    r.w(
        fx,
        Write::FactWithdrawn { id: f2 },
        HUMAN,
        "fact.withdrawn",
        9,
    );
    // Link
    let (dl, ql) = (fx.decision(), fx.question());
    let l1 = r.w(
        fx,
        plain_link(LinkType::Raises, &dl, &ql),
        ENGINE,
        "link.proposed",
        1,
    );
    r.w(
        fx,
        Write::LinkConfirmed { id: l1 },
        HUMAN,
        "link.confirmed",
        2,
    );
    let l2 = r.w(
        fx,
        plain_link(LinkType::Follows, &dl, &ql),
        ENGINE,
        "link.proposed",
        1,
    );
    r.w(
        fx,
        Write::LinkRejected { id: l2 },
        HUMAN,
        "link.rejected",
        3,
    );

    assert_eq!(r.0.len(), 24);
    for (seq, id, kind, n) in &r.0 {
        let st = statement(&fx.l, *seq);
        let p = &st["predicate"];
        assert_eq!(p["header"]["kind"], json!(kind), "seq {seq}");
        assert_eq!(p["body"]["object_id"], json!(id), "seq {seq} ({kind})");
        assert_eq!(p["body"]["transition"], json!(n), "seq {seq} ({kind})");
    }
}

/// R2: ids, kinds, link type and ends are plain; only content is sealed.
#[test]
fn r2_link_type_and_ends_are_plain() {
    let mut fx = Fx::new();
    let w = fx.wording();
    let q = fx.question();
    let l = fx.link_quoted(LinkType::SameAs, &w, &q, "plain-check");
    let raw = String::from_utf8(
        fx.l.store()
            .stored()
            .expect("stored")
            .into_iter()
            .find(|(s, _)| *s == l.seq)
            .expect("seq")
            .1,
    )
    .expect("utf8");
    assert!(raw.contains(&w), "from id is plain");
    assert!(raw.contains(&q), "to id is plain");
    assert!(
        raw.contains("same_as") || raw.contains("SameAs"),
        "link type is plain: {raw}"
    );
    assert!(!raw.contains(&secret("plain-check")), "quote is sealed");
    assert!(
        statement(&fx.l, l.seq)["predicate"]["body"]["content"]["ct"].is_string(),
        "the quote is C2 content"
    );
}

#[test]
fn r2_forgetting_a_wording_destroys_its_content() {
    let mut fx = Fx::new();
    let w = fx.wording_w("forget-w");
    assert_eq!(fx.content(w.seq), Some(text("forget-w")));
    fx.ok(
        Write::WordingForgotten {
            id: w.object_id.clone(),
        },
        HUMAN,
    );
    assert_eq!(fx.state(&w.object_id), "Forgotten");
    assert_eq!(
        fx.content(w.seq),
        None,
        "content gone after wording.forgotten"
    );
    assert!(!fx.in_files(&secret("forget-w")));
    fx.count(); // the chain still verifies
    let fx = fx.reopen();
    assert_eq!(fx.state(&w.object_id), "Forgotten");
    assert_eq!(fx.content(w.seq), None, "still gone after replay");
}

#[test]
fn r2_forgetting_a_decision_destroys_its_content() {
    let mut fx = Fx::new();
    let d = fx.decision_w("forget-d");
    fx.confirm_decision(&d.object_id);
    fx.ok(
        Write::DecisionForgotten {
            id: d.object_id.clone(),
        },
        HUMAN,
    );
    assert_eq!(fx.state(&d.object_id), "Deleted");
    assert_eq!(fx.content(d.seq), None);
    assert!(!fx.in_files(&secret("forget-d")));
    fx.count();
    let fx = fx.reopen();
    assert_eq!(fx.state(&d.object_id), "Deleted");
    assert_eq!(fx.content(d.seq), None);
}

#[test]
fn r2_excluding_a_decision_keeps_its_content() {
    let mut fx = Fx::new();
    let d = fx.decision_w("exclude-d");
    fx.confirm_decision(&d.object_id);
    fx.ok(
        Write::DecisionExcluded {
            id: d.object_id.clone(),
        },
        HUMAN,
    );
    assert_eq!(fx.state(&d.object_id), "Deleted");
    assert_eq!(
        fx.content(d.seq),
        Some(text("exclude-d")),
        "only decision.forgotten destroys the key"
    );
}

// ---------------------------------------------------------------------------
// R3: lifecycle. One accepted and one refused case per object kind.
// ---------------------------------------------------------------------------

#[test]
fn r3_decision_lifecycle() {
    let mut fx = Fx::new();
    let d = fx.decision();
    assert_eq!(fx.state(&d), "Proposed");
    fx.confirm_decision(&d);
    assert_eq!(fx.state(&d), "Active");
    // Refused: no #2 from Active, no #3 from Active.
    fx.refused(Write::DecisionConfirmed { id: d.clone() }, HUMAN);
    fx.refused(Write::DecisionRejected { id: d.clone() }, HUMAN);
    let r = fx.decision();
    fx.ok(Write::DecisionRejected { id: r.clone() }, HUMAN);
    assert_eq!(fx.state(&r), "Rejected");
    // A rejected decision cannot be confirmed, superseded, reversed, excluded
    // or retracted (forgetting it is allowed since decision 046, R18).
    fx.refused(Write::DecisionConfirmed { id: r.clone() }, HUMAN);
    fx.refused(Write::DecisionReversed { id: r.clone() }, HUMAN);
    fx.refused(Write::DecisionExcluded { id: r.clone() }, HUMAN);
    fx.refused(
        Write::DecisionSuperseded {
            id: r.clone(),
            by: d.clone(),
        },
        HUMAN,
    );
    // A proposed decision cannot be superseded, reversed, excluded or
    // retracted; it can be forgotten (decision 046, R18: #8 Proposed → Deleted).
    let p = fx.decision();
    fx.refused(Write::DecisionReversed { id: p.clone() }, HUMAN);
    fx.ok(Write::DecisionForgotten { id: p.clone() }, HUMAN);
    assert_eq!(fx.state(&p), "Deleted");
    // #8 from Superseded is allowed. After a retract, only a forget is
    // accepted (R18), and the state stays Deleted; nothing after that.
    fx.ok(Write::DecisionReversed { id: d.clone() }, HUMAN);
    assert_eq!(fx.state(&d), "Superseded");
    fx.refused(Write::DecisionReversed { id: d.clone() }, HUMAN);
    fx.ok(Write::DecisionRetracted { id: d.clone() }, HUMAN);
    assert_eq!(fx.state(&d), "Deleted");
    fx.ok(Write::DecisionForgotten { id: d.clone() }, HUMAN);
    assert_eq!(fx.state(&d), "Deleted");
    fx.refused(Write::DecisionForgotten { id: d.clone() }, HUMAN);
    fx.refused(Write::DecisionExcluded { id: d }, HUMAN);
}

#[test]
fn r3_question_lifecycle() {
    let mut fx = Fx::new();
    let q = fx.question();
    assert_eq!(fx.state(&q), "Proposed");
    fx.ok(Write::QuestionConfirmed { id: q.clone() }, HUMAN);
    assert_eq!(fx.state(&q), "Open");
    fx.refused(Write::QuestionConfirmed { id: q.clone() }, HUMAN);
    fx.refused(Write::QuestionRejected { id: q.clone() }, HUMAN);
    let other = fx.question();
    fx.refused(
        Write::QuestionMerged {
            id: q.clone(),
            into: other.clone(),
        },
        HUMAN,
    );
    // Asked again only when Answered (#7 is Answered → Answered).
    let w = fx.wording();
    fx.refused(
        Write::QuestionAskedAgain {
            id: q.clone(),
            wording: w.clone(),
        },
        ENGINE,
    );
    let r = fx.question();
    fx.ok(Write::QuestionRejected { id: r.clone() }, HUMAN);
    assert_eq!(fx.state(&r), "Rejected");
    fx.refused(Write::QuestionConfirmed { id: r }, HUMAN);
    fx.ok(
        Write::QuestionMerged {
            id: other.clone(),
            into: q.clone(),
        },
        HUMAN,
    );
    assert_eq!(fx.state(&other), "Merged");
    fx.refused(Write::QuestionConfirmed { id: other }, HUMAN);
    let d = fx.active_decision();
    fx.confirmed_link(LinkType::Answers, &d, &q);
    assert_eq!(fx.state(&q), "Answered");
    fx.ok(
        Write::QuestionAskedAgain {
            id: q.clone(),
            wording: w,
        },
        ENGINE,
    );
    assert_eq!(fx.state(&q), "Answered");
}

#[test]
fn r3_wording_lifecycle() {
    let mut fx = Fx::new();
    let w = fx.wording();
    assert_eq!(fx.state(&w), "Captured");
    fx.ok(Write::WordingForgotten { id: w.clone() }, HUMAN);
    assert_eq!(fx.state(&w), "Forgotten");
    fx.refused(Write::WordingForgotten { id: w }, HUMAN);
}

#[test]
fn r3_fact_lifecycle() {
    let mut fx = Fx::new();
    let f = fx.fact_proposed();
    assert_eq!(fx.state(&f), "Proposed");
    fx.refused(
        Write::FactRevised {
            id: f.clone(),
            content: text("x"),
        },
        HUMAN,
    );
    fx.refused(Write::FactWithdrawn { id: f.clone() }, HUMAN);
    fx.ok(Write::FactConfirmed { id: f.clone() }, HUMAN);
    assert_eq!(fx.state(&f), "Current");
    fx.refused(Write::FactConfirmed { id: f.clone() }, HUMAN);
    fx.refused(Write::FactRejected { id: f.clone() }, HUMAN);
    let r = fx.fact_proposed();
    fx.ok(Write::FactRejected { id: r.clone() }, HUMAN);
    assert_eq!(fx.state(&r), "Rejected");
    fx.refused(Write::FactConfirmed { id: r }, HUMAN);
    let c = fx.fact_current();
    assert_eq!(fx.state(&c), "Current", "Fact #2: the owner adds one");
    fx.refused(Write::FactConfirmed { id: c.clone() }, HUMAN);
    fx.ok(Write::FactWithdrawn { id: c.clone() }, HUMAN);
    assert_eq!(fx.state(&c), "Withdrawn");
    fx.refused(Write::FactWithdrawn { id: c.clone() }, HUMAN);
    fx.refused(
        Write::FactRevised {
            id: c,
            content: text("y"),
        },
        HUMAN,
    );
}

#[test]
fn r3_link_lifecycle() {
    let mut fx = Fx::new();
    let (d, q) = (fx.decision(), fx.question());
    let l = fx.link(LinkType::Raises, &d, &q);
    assert_eq!(fx.state(&l), "Proposed");
    fx.confirm_link(&l);
    assert_eq!(fx.state(&l), "Confirmed");
    fx.refused(Write::LinkConfirmed { id: l.clone() }, HUMAN);
    fx.refused(Write::LinkRejected { id: l }, HUMAN);
    let r = fx.link(LinkType::Follows, &d, &q);
    fx.reject_link(&r);
    assert_eq!(fx.state(&r), "Rejected");
    fx.refused(Write::LinkConfirmed { id: r }, HUMAN);
}

#[test]
fn r3_unknown_object_is_refused() {
    let mut fx = Fx::new();
    let _ = fx.decision();
    for w in [
        Write::DecisionConfirmed {
            id: "dec_nope".into(),
        },
        Write::QuestionConfirmed {
            id: "q_nope".into(),
        },
        Write::WordingForgotten {
            id: "qi_nope".into(),
        },
        Write::FactConfirmed {
            id: "fact_nope".into(),
        },
        Write::LinkConfirmed {
            id: "lnk_nope".into(),
        },
    ] {
        fx.refused(w, HUMAN);
    }
}

#[test]
fn r3_step_of_another_kind_is_refused() {
    let mut fx = Fx::new();
    let q = fx.question();
    let d = fx.decision();
    let f = fx.fact_proposed();
    fx.refused(Write::DecisionConfirmed { id: q.clone() }, HUMAN);
    fx.refused(Write::QuestionConfirmed { id: d.clone() }, HUMAN);
    fx.refused(Write::FactConfirmed { id: d.clone() }, HUMAN);
    fx.refused(Write::LinkConfirmed { id: f }, HUMAN);
    fx.refused(Write::WordingForgotten { id: q }, HUMAN);
    // Controls: the right kind is accepted.
    fx.confirm_decision(&d);
}

// ---------------------------------------------------------------------------
// R4: human gate (I5).
// ---------------------------------------------------------------------------

/// Every step of yours is refused with Phrone's provenance or L5's, and
/// accepted with `human_explicit`.
#[test]
fn r4_steps_of_yours_need_human_explicit() {
    type Make = fn(&mut Fx) -> Write;
    let cases: Vec<(&str, Make)> = vec![
        ("decision.confirmed", |fx| Write::DecisionConfirmed {
            id: fx.decision(),
        }),
        ("decision.rejected", |fx| Write::DecisionRejected {
            id: fx.decision(),
        }),
        ("decision.superseded", |fx| {
            let by = fx.active_decision(); // R22: an Active partner
            Write::DecisionSuperseded {
                id: fx.active_decision(),
                by,
            }
        }),
        ("decision.reversed", |fx| Write::DecisionReversed {
            id: fx.active_decision(),
        }),
        ("decision.excluded", |fx| Write::DecisionExcluded {
            id: fx.active_decision(),
        }),
        ("decision.retracted", |fx| Write::DecisionRetracted {
            id: fx.active_decision(),
        }),
        ("decision.forgotten", |fx| Write::DecisionForgotten {
            id: fx.active_decision(),
        }),
        ("question.confirmed", |fx| Write::QuestionConfirmed {
            id: fx.question(),
        }),
        ("question.merged", |fx| {
            let into = fx.open_question(); // R22: a confirmed partner
            Write::QuestionMerged {
                id: fx.question(),
                into,
            }
        }),
        ("question.rejected", |fx| Write::QuestionRejected {
            id: fx.question(),
        }),
        ("wording.forgotten", |fx| Write::WordingForgotten {
            id: fx.wording(),
        }),
        ("fact.confirmed", |fx| Write::FactConfirmed {
            id: fx.fact_proposed(),
        }),
        ("fact.rejected", |fx| Write::FactRejected {
            id: fx.fact_proposed(),
        }),
        ("link.confirmed", |fx| {
            let (d, q) = (fx.decision(), fx.question());
            Write::LinkConfirmed {
                id: fx.link(LinkType::Raises, &d, &q),
            }
        }),
        ("link.rejected", |fx| {
            let (d, q) = (fx.decision(), fx.question());
            Write::LinkRejected {
                id: fx.link(LinkType::Raises, &d, &q),
            }
        }),
    ];
    for (name, make) in cases {
        for bad in [ENGINE, MINED, AUTO, "human_observed", "platform"] {
            let mut fx = Fx::new();
            let w = make(&mut fx);
            let msg = fx.refused(w, bad);
            assert!(!msg.is_empty(), "{name} with {bad}: refusal names a reason");
        }
        let mut fx = Fx::new();
        let w = make(&mut fx);
        fx.ok(w, HUMAN);
        eprintln!("{name}: accepted with human_explicit");
    }
}

/// Steps of Phrone are accepted with `engine` or `mined`; L5's
/// `engine_auto_confirmed` is refused in C3.
#[test]
fn r4_steps_of_phrone_take_engine_or_mined() {
    for prov in [ENGINE, MINED] {
        let mut fx = Fx::new();
        let d = fx.ok(
            Write::DecisionProposed {
                content: text("p"),
                origin: "test".into(),
            },
            prov,
        );
        assert_eq!(fx.state(&d.object_id), "Proposed");
        let q = fx.ok(Write::QuestionRecorded { content: text("q") }, prov);
        assert_eq!(fx.state(&q.object_id), "Proposed");
        let w = fx.ok(Write::WordingCaptured { content: text("w") }, prov);
        assert_eq!(fx.state(&w.object_id), "Captured");
        let f = fx.ok(Write::FactRecorded { content: text("f") }, prov);
        assert_eq!(
            fx.state(&f.object_id),
            "Proposed",
            "Fact #1 from Phrone is a proposal"
        );
        fx.ok(
            Fx::link_write(LinkType::SameAs, &w.object_id, &q.object_id, None),
            prov,
        );
    }
    let mut fx = Fx::new();
    fx.refused(
        Write::DecisionProposed {
            content: text("x"),
            origin: "test".into(),
        },
        AUTO,
    );
    fx.refused(Write::QuestionRecorded { content: text("x") }, AUTO);
    fx.refused(Write::FactRecorded { content: text("x") }, AUTO);
}

/// R4 reading: "A step of Phrone is accepted with `engine` or `mined`", so
/// a proposal written as `human_explicit` is refused (Fact is the exception:
/// `fact.recorded` by you is Fact #2).
#[test]
fn r4_phrone_proposals_are_refused_as_human_explicit() {
    let mut fx = Fx::new();
    fx.refused(
        Write::DecisionProposed {
            content: text("x"),
            origin: "test".into(),
        },
        HUMAN,
    );
    fx.refused(Write::QuestionRecorded { content: text("x") }, HUMAN);
    fx.refused(Write::WordingCaptured { content: text("x") }, HUMAN);
    let (d, q) = (fx.decision(), fx.question());
    fx.refused(Fx::link_write(LinkType::Raises, &d, &q, None), HUMAN);
    let f = fx.ok(Write::FactRecorded { content: text("y") }, HUMAN);
    assert_eq!(fx.state(&f.object_id), "Current");
}

/// Fact #5 and #9 are World steps: "whoever records the change".
#[test]
fn r4_world_steps_accept_whoever_records_the_change() {
    for prov in [HUMAN, ENGINE, MINED] {
        let mut fx = Fx::new();
        let f = fx.fact_current();
        fx.ok(
            Write::FactRevised {
                id: f.clone(),
                content: text("v2"),
            },
            prov,
        );
        assert_eq!(fx.state(&f), "Current");
        fx.ok(Write::FactWithdrawn { id: f.clone() }, prov);
        assert_eq!(fx.state(&f), "Withdrawn");
    }
}

/// No object reaches an in-use state without a step of yours.
#[test]
fn r4_nothing_is_in_use_without_you() {
    let mut fx = Fx::new();
    let d = fx.decision();
    let q = fx.question();
    let w = fx.wording();
    let f = fx.fact_proposed();
    let l = fx.link(LinkType::SameAs, &w, &q);
    let a = fx.link(LinkType::Answers, &d, &q);
    for id in [&d, &q, &w, &f, &l, &a] {
        let v = fx.view(id);
        assert!(
            !v.in_use,
            "{id} is in use ({}) without a step of yours",
            v.state
        );
        assert_eq!(v.confirmed_at, None, "{id} has a confirmation time");
    }
}

// ---------------------------------------------------------------------------
// R8: named partners.
// ---------------------------------------------------------------------------

#[test]
fn r8_superseded_must_name_an_existing_decision() {
    let mut fx = Fx::new();
    let d = fx.active_decision();
    let f = fx.fact_current();
    let q = fx.question();
    fx.refused(
        Write::DecisionSuperseded {
            id: d.clone(),
            by: "dec_missing".into(),
        },
        HUMAN,
    );
    fx.refused(
        Write::DecisionSuperseded {
            id: d.clone(),
            by: f,
        },
        HUMAN,
    );
    fx.refused(
        Write::DecisionSuperseded {
            id: d.clone(),
            by: q,
        },
        HUMAN,
    );
    assert_eq!(fx.state(&d), "Active");
    // [Y22.4]: no confirmed `supersedes` link is required. R22: `new` is
    // Active.
    let new = fx.active_decision();
    fx.ok(
        Write::DecisionSuperseded {
            id: d.clone(),
            by: new,
        },
        HUMAN,
    );
    assert_eq!(fx.state(&d), "Superseded");
}

#[test]
fn r8_merged_must_name_an_existing_question() {
    let mut fx = Fx::new();
    let q = fx.question();
    let d = fx.decision();
    fx.refused(
        Write::QuestionMerged {
            id: q.clone(),
            into: "q_missing".into(),
        },
        HUMAN,
    );
    fx.refused(
        Write::QuestionMerged {
            id: q.clone(),
            into: d,
        },
        HUMAN,
    );
    assert_eq!(fx.state(&q), "Proposed");
    let target = fx.open_question();
    fx.ok(
        Write::QuestionMerged {
            id: q.clone(),
            into: target,
        },
        HUMAN,
    );
    assert_eq!(fx.state(&q), "Merged");
}

// ---------------------------------------------------------------------------
// [Y22.2]: the C4 steps, refused in C3, are built in C4 (specs/C4 R7, R9,
// R10; changed assertions listed for the owner trailer).
// ---------------------------------------------------------------------------

/// C4 R7: `decision.reconfirmed` is accepted from Needs review only (was:
/// refused as not built yet (C4) from Active and Proposed).
#[test]
fn y22_2_decision_reconfirmed_is_not_built_yet() {
    let mut fx = Fx::new();
    let d = fx.active_decision();
    let msg = fx.refused(Write::DecisionReconfirmed { id: d.clone() }, HUMAN);
    assert!(!msg.contains("not built yet"), "refusal text: {msg}");
    assert!(msg.contains("Active"), "names the state: {msg}");
    let p = fx.decision();
    let msg = fx.refused(Write::DecisionReconfirmed { id: p }, HUMAN);
    assert!(!msg.contains("not built yet"), "refusal text: {msg}");
    assert!(msg.contains("Proposed"), "names the state: {msg}");
    // From Needs review it is accepted.
    let f = fx.fact_current();
    let n = fx.active_decision();
    fx.confirmed_link(LinkType::Assumes, &n, &f);
    fx.ok(
        Write::FactRevised {
            id: f,
            content: text("y22-2"),
        },
        HUMAN,
    );
    assert_eq!(fx.state(&n), "NeedsReview");
    fx.ok(Write::DecisionReconfirmed { id: n.clone() }, HUMAN);
    assert_eq!(fx.state(&n), "Active");
}

/// C4 R10: `fact.removed` is refused on a Current fact (was: as not built
/// yet (C4)) and accepted on an Unused one.
#[test]
fn y22_2_fact_removed_is_not_built_yet() {
    let mut fx = Fx::new();
    let f = fx.fact_current();
    let msg = fx.refused(Write::FactRemoved { id: f.clone() }, HUMAN);
    assert!(!msg.contains("not built yet"), "refusal text: {msg}");
    let d = fx.active_decision();
    fx.confirmed_link(LinkType::Assumes, &d, &f);
    fx.ok(Write::DecisionReversed { id: d }, HUMAN);
    assert_eq!(fx.state(&f), "Unused");
    fx.ok(Write::FactRemoved { id: f.clone() }, HUMAN);
    assert_eq!(fx.state(&f), "Withdrawn");
}

/// C4 derives Decision #4 and Fact #6 / #7 (was: in C3 nothing does, `d`
/// stayed Active). `lonely` stays Current: no decision ever rested on it
/// (C4 R9, Q2 B).
#[test]
fn y22_2_no_needs_review_and_no_unused_in_c3() {
    let mut fx = Fx::new();
    let f = fx.fact_current();
    let lonely = fx.fact_current();
    let d = fx.active_decision();
    fx.confirmed_link(LinkType::Assumes, &d, &f);
    fx.ok(
        Write::FactRevised {
            id: f.clone(),
            content: text("changed"),
        },
        HUMAN,
    );
    assert_eq!(fx.state(&d), "NeedsReview", "Decision #4 (C4 R6)");
    assert_eq!(
        fx.state(&lonely),
        "Current",
        "never used: no Fact #6 (C4 R9)"
    );
    fx.ok(Write::FactWithdrawn { id: f }, HUMAN);
    assert_eq!(
        fx.state(&d),
        "NeedsReview",
        "stays; same cause, the flag is kept (C4 R4)"
    );
}

// ---------------------------------------------------------------------------
// Spec 8b points 5 and 10.
// ---------------------------------------------------------------------------

/// Spec 8b point 5: `decision.forgotten` and `wording.forgotten` are ledger
/// events of their own (named and numbered); destroying the key then appends
/// the store's `content.forgotten` for the object.
#[test]
fn spec8b_5_forgotten_kinds_are_ledger_events() {
    let mut fx = Fx::new();
    let d = fx.active_decision();
    let w = fx.wording();
    let fd = fx.ok(Write::DecisionForgotten { id: d.clone() }, HUMAN);
    let fw = fx.ok(Write::WordingForgotten { id: w.clone() }, HUMAN);
    for (x, id, kind, n) in [
        (&fd, &d, "decision.forgotten", 8),
        (&fw, &w, "wording.forgotten", 3),
    ] {
        assert_eq!(&x.object_id, id);
        let st = statement(&fx.l, x.seq);
        let p = &st["predicate"];
        assert_eq!(p["header"]["kind"], json!(kind), "seq {}", x.seq);
        assert_eq!(p["body"]["object_id"], json!(id));
        assert_eq!(p["body"]["transition"], json!(n));
        let later_forget =
            fx.l.store()
                .stored()
                .expect("stored")
                .into_iter()
                .filter(|(s, _)| *s > x.seq)
                .map(|(s, _)| statement(&fx.l, s))
                .any(|v| {
                    v["predicate"]["header"]["kind"] == json!("content.forgotten")
                        && v["predicate"]["body"]["subject"] == json!(id)
                });
        assert!(
            later_forget,
            "{kind}: no content.forgotten for {id} after it"
        );
    }
}

/// Spec 8b point 10: `question.asked_again` must name an existing wording.
#[test]
fn spec8b_10_asked_again_must_name_an_existing_wording() {
    let mut fx = Fx::new();
    let q = fx.open_question();
    let d = fx.active_decision();
    fx.confirmed_link(LinkType::Answers, &d, &q);
    assert_eq!(fx.state(&q), "Answered");
    fx.refused(
        Write::QuestionAskedAgain {
            id: q.clone(),
            wording: "qi_missing".into(),
        },
        ENGINE,
    );
    fx.refused(
        Write::QuestionAskedAgain {
            id: q.clone(),
            wording: d,
        },
        ENGINE,
    );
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

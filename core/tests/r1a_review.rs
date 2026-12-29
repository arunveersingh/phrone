//! specs/R1a R1–R7 and invariant I4 against `phrone_core::review`
//! (decisions 043, 065 §4–§7, 009, 034; C3 R4, R7, R8; C4).
//!
//! Written by the test author from the spec only (tests first, tier 1).
//!
//! # Names the implementer must provide (`phrone_core::review`)
//!
//! The design names the functions; where it leaves a name or a field open,
//! the test author chose it here:
//!
//! ```ignore
//! pub struct Actors { pub owner: serde_json::Value, pub phrone: serde_json::Value }
//! pub enum QuestionChoice { Existing(String), New(String) }
//! pub enum Choice { Keep, Replace, Later }
//!
//! #[derive(Debug)] pub enum ItemContent { Readable, Forgotten, Unreadable }
//! #[derive(Debug)] pub struct QueueItem {
//!     pub id: String,
//!     pub store: String,              // the label given to `queue`
//!     pub origin: String,
//!     pub statement: Option<String>,  // None when forgotten or unreadable (R1)
//!     pub content: ItemContent,
//!     pub approval: Value,            // the content's `approval` (quote, certainty, observed)
//!     pub source: Value,              // the content's `source` (host, session_id, proposal_turn)
//!     pub recorded_at: String,        // the event header's `recorded_at`
//! }
//! #[derive(Debug)] pub struct AnswerItem { pub id: String, pub statement: Option<String> }
//! #[derive(Debug)] pub struct QuestionItem {
//!     pub id: String,
//!     pub state: &'static str | String,   // "Open" | "Answered"
//!     pub text: Option<String>,           // the question's wording (`question.recorded {text}`)
//!     pub answer: Option<AnswerItem>,     // Answered: the active answer
//! }
//! #[derive(Debug)] pub struct ActiveAnswer {
//!     pub id: String, pub statement: Option<String>,
//!     pub store: String, pub host: Option<String>,
//! }
//! #[derive(Debug)] pub enum ReviewError {
//!     Conflict { active: ActiveAnswer },
//!     NotProposed,
//!     OtherStore,
//!     Refused { written: Vec<u64>, reason: String },
//!     Invalid(String),
//! }
//! #[derive(Debug)] pub struct Confirmed { pub question: String, pub seqs: Vec<u64> }
//! #[derive(Debug)] pub struct Edited { pub id: String, pub question: String, pub seqs: Vec<u64> }
//! #[derive(Debug)] pub struct Preview {
//!     pub id: String,
//!     pub kind: phrone_core::objects::ObjectKind,
//!     pub state: &'static str | String,
//!     pub statement: Option<String>,
//!     pub links: Vec<String>,                // ids of the links whose content goes
//!     pub question_reopens: Option<String>,  // the question left Open
//! }
//!
//! pub fn queue(l: &Ledger, store: &str) -> Vec<QueueItem>;
//! pub fn questions(l: &Ledger) -> Vec<QuestionItem>;
//! pub fn confirm(l: &mut Ledger, id: &str, q: QuestionChoice, a: &Actors) -> Result<Confirmed, ReviewError>;
//! pub fn resolve(l: &mut Ledger, id: &str, c: Choice, against: &str, q: QuestionChoice, a: &Actors)
//!     -> Result<Vec<u64>, ReviewError>;                       // the seqs written
//! pub fn reject(l: &mut Ledger, ids: &[String], a: &Actors) -> Vec<Result<u64, ReviewError>>;
//! pub fn edit(l: &mut Ledger, id: &str, statement: &str, q: QuestionChoice, a: &Actors)
//!     -> Result<Edited, ReviewError>;
//! pub fn forget_preview(l: &Ledger, id: &str) -> Result<Preview, ReviewError>;  // design: `-> Preview`;
//!                                                // a Result, since R1a forgets decisions only
//! pub fn forget(l: &mut Ledger, id: &str, a: &Actors) -> Result<u64, ReviewError>;
//! ```
//!
//! # Readings of the spec (stated, not guessed silently)
//! - R4 replace: the spec lists `decision.superseded {id: old, by: new}`
//!   first, but C3 R22 refuses a `decision.superseded` whose `by` is not
//!   Active, and the new decision is still Proposed then. So the test
//!   asserts the multiset of R4's events with their provenance and actor,
//!   and the end state, not their order. (Reported as a spec ambiguity.)
//! - R3 retry: "running the confirm again with the question it created
//!   succeeds" is read as: a confirm into a question the decision already
//!   has a live `answers` link to does not propose a second link.
//! - R3 partial failure: the answer's `written` names exactly the events
//!   appended (a pre-check that writes nothing is also allowed).
//! - R6 edit with a conflict: the edited proposal is written first (R6:
//!   "writes `decision.proposed` ... and then confirms it"); the owner's
//!   choice is then made with `resolve` on the edited proposal.

mod common;
mod ledger_common;

use std::collections::BTreeMap;

use common::{keyed_store, keys_path, proptest_config, raw};
use ledger_common::*;
use phrone_core::ledger::Write;
use phrone_core::objects::{LinkType, ObjectKind};
use phrone_core::review::{self, Actors, Choice, ItemContent, QuestionChoice, ReviewError};
use phrone_core::store::NewEvent;
use proptest::prelude::*;
use serde_json::{Value, json};

// ---------------------------------------------------------------- helpers

fn owner() -> Value {
    json!({"type": "human", "id": "owner"})
}

fn phrone() -> Value {
    json!({"type": "service", "id": "phroned@0.0.0"})
}

fn actors() -> Actors {
    Actors {
        owner: owner(),
        phrone: phrone(),
    }
}

const OAP: &str = "owner_approved_proposal";

/// specs/E1a R10 content of an approved candidate.
fn approved(statement: &str, host: &str, session: &str, turn: &str) -> Value {
    json!({
        "statement": statement,
        "approval": {"quote": "yes", "certainty": "clear", "observed": true,
                     "added_after_approval": []},
        "source": {"host": host, "session_id": session, "proposal_turn": turn,
                   "reply_turn": format!("{turn}-r"), "item": 0},
        "extractor": "rules-v1",
        "mode": "none",
    })
}

/// A Proposed candidate written by Phrone; its id.
fn candidate(fx: &mut Fx, statement: &str, host: &str) -> String {
    let n = fx.l.objects().len();
    fx.l.write(
        Write::DecisionProposed {
            content: approved(statement, host, &format!("s{n}"), &format!("t{n}")),
            origin: OAP.into(),
        },
        phrone(),
        ENGINE,
    )
    .unwrap_or_else(|e| panic!("propose: {e:?}"))
    .object_id
}

/// An Open question with wording `text` (recorded by Phrone, confirmed by you).
fn open_question_text(fx: &mut Fx, text: &str) -> String {
    let q = fx
        .ok(
            Write::QuestionRecorded {
                content: json!({"text": text}),
            },
            ENGINE,
        )
        .object_id;
    fx.ok(Write::QuestionConfirmed { id: q.clone() }, HUMAN);
    q
}

/// A question Answered by an Active decision `statement` (by `host`):
/// `(question, decision)`.
fn answered(fx: &mut Fx, wording: &str, statement: &str, host: &str) -> (String, String) {
    let q = open_question_text(fx, wording);
    let d = candidate(fx, statement, host);
    let l = fx.link(LinkType::Answers, &d, &q);
    fx.confirm_link(&l);
    fx.confirm_decision(&d);
    assert_eq!(fx.state(&q), "Answered", "precondition");
    (q, d)
}

fn last_seq(fx: &Fx) -> u64 {
    fx.l.store().last_seq().expect("last_seq")
}

/// One stored event as the tests read it.
#[derive(Clone, Debug)]
struct Ev {
    seq: u64,
    kind: String,
    provenance: String,
    actor: Value,
    body: Value,
}

/// Every stored ledger event after `after` (the store's own
/// `content.forgotten` events left out).
fn events_after(fx: &Fx, after: u64) -> Vec<Ev> {
    fx.l.store()
        .stored()
        .expect("stored")
        .into_iter()
        .filter(|(s, _)| *s > after)
        .filter_map(|(seq, b)| {
            let v: Value = serde_json::from_slice(&b).expect("json");
            let h = &v["predicate"]["header"];
            let kind = h["kind"].as_str().unwrap_or("").to_string();
            if kind == "content.forgotten" {
                return None;
            }
            Some(Ev {
                seq,
                kind,
                provenance: h["provenance"].as_str().unwrap_or("").to_string(),
                actor: h["actor"].clone(),
                body: v["predicate"]["body"].clone(),
            })
        })
        .collect()
}

fn kinds(evs: &[Ev]) -> Vec<String> {
    evs.iter().map(|e| e.kind.clone()).collect()
}

fn s(v: &[&str]) -> Vec<String> {
    v.iter().map(|x| x.to_string()).collect()
}

/// Phrone's steps are `engine` with Phrone's actor; yours are
/// `human_explicit` with the owner's actor (C3 R4, R1a R17).
fn assert_who(e: &Ev) {
    let phrones = [
        "decision.proposed",
        "question.recorded",
        "wording.captured",
        "link.proposed",
    ];
    if phrones.contains(&e.kind.as_str()) {
        assert_eq!(e.provenance, ENGINE, "{e:?}");
        assert_eq!(e.actor, phrone(), "{e:?}");
    } else {
        assert_eq!(e.provenance, HUMAN, "{e:?}");
        assert_eq!(e.actor, owner(), "{e:?}");
    }
}

/// Nothing appended and no state changed since `(count, digest)`.
fn unchanged(fx: &Fx, before: (u64, [u8; 32]), what: &str) {
    assert_eq!(fx.count(), before.0, "{what}: something was appended");
    assert_eq!(fx.l.state_digest(), before.1, "{what}: state changed");
}

fn snapshot(fx: &Fx) -> (u64, [u8; 32]) {
    (fx.count(), fx.l.state_digest())
}

/// The link object created by event `e` (a `link.proposed`).
fn link_of(fx: &Fx, e: &Ev) -> (LinkType, String, String) {
    let id = e.body["object_id"].as_str().expect("object_id");
    fx.view(id).link.expect("a link")
}

/// Decrypted content of event `seq`.
fn content(fx: &Fx, seq: u64) -> Value {
    fx.content(seq).unwrap_or(Value::Null)
}

/// I4 over the whole ledger: every question has at most one active answer
/// (an Active or Needs-review decision with a confirmed `answers` link).
fn active_answers(fx: &Fx) -> BTreeMap<String, Vec<String>> {
    let objs = fx.l.objects();
    let state: BTreeMap<String, &str> = objs.iter().map(|o| (o.id.clone(), o.state)).collect();
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for o in &objs {
        if let Some((LinkType::Answers, d, q)) = &o.link
            && o.state == "Confirmed"
            && matches!(state.get(d), Some(&"Active") | Some(&"NeedsReview"))
        {
            out.entry(q.clone()).or_default().push(d.clone());
        }
    }
    out
}

fn decision_ids(fx: &Fx) -> Vec<String> {
    fx.l.objects()
        .into_iter()
        .filter(|o| o.kind == ObjectKind::Decision)
        .map(|o| o.id)
        .collect()
}

// ---------------------------------------------------------------- R1

/// specs/R1a R1: the queue lists each Proposed decision with id, store,
/// origin, statement, approval, source and recorded time; decisions in
/// any other state are not listed; oldest first (here: in write order).
#[test]
fn r1_queue_lists_proposed_with_fields_oldest_first() {
    let mut fx = Fx::new();
    let a = candidate(&mut fx, "Use SQLite for the store", "cc");
    let b = candidate(&mut fx, "Cache the index", "kiro");
    let c = candidate(&mut fx, "Shard by tenant", "cc");
    let rejected = candidate(&mut fx, "Rejected one", "cc");
    fx.ok(
        Write::DecisionRejected {
            id: rejected.clone(),
        },
        HUMAN,
    );
    let active = candidate(&mut fx, "Active one", "cc");
    fx.confirm_decision(&active);

    let items = review::queue(&fx.l, "global");
    let ids: Vec<&str> = items.iter().map(|i| i.id.as_str()).collect();
    assert_eq!(ids, vec![a.as_str(), b.as_str(), c.as_str()], "{items:?}");

    let it = &items[1];
    assert_eq!(it.store, "global");
    assert_eq!(it.origin, OAP);
    assert_eq!(it.statement.as_deref(), Some("Cache the index"));
    assert!(matches!(it.content, ItemContent::Readable), "{it:?}");
    assert_eq!(it.approval["quote"], json!("yes"));
    assert_eq!(it.approval["certainty"], json!("clear"));
    assert_eq!(it.approval["observed"], json!(true));
    assert_eq!(it.source["host"], json!("kiro"));
    assert!(it.source["session_id"].is_string(), "{it:?}");
    assert!(it.source["proposal_turn"].is_string(), "{it:?}");
    assert_eq!(it.recorded_at, common::T0, "the header's recorded time");
}

/// specs/R1a R1: a Proposed decision whose content is forgotten, and one
/// whose content cannot be read, are listed as such, without text.
#[test]
fn r1_forgotten_and_unreadable_listed_without_text() {
    let mut fx = Fx::new();
    let kept = candidate(&mut fx, "kept statement", "cc");
    let gone = candidate(&mut fx, "gone statement", "cc");
    let bad = candidate(&mut fx, "bad statement", "cc");
    // The content key of `gone` is destroyed by the store (no ledger
    // forget: the decision stays Proposed).
    {
        let mut st = keyed_store(&fx.path, "z");
        st.forget(
            &gone,
            NewEvent {
                kind: "content.forgotten".into(),
                actor: owner(),
                provenance: HUMAN.into(),
                occurred_at: None,
                body: json!({}),
            },
        )
        .expect("forget")
        .expect("forgotten");
    }
    // The content key of `bad` is damaged.
    let n = raw(&keys_path(&fx.path))
        .execute(
            "UPDATE keys SET wrapped = randomblob(60) WHERE subject = ?1",
            [&bad],
        )
        .expect("damage key");
    assert_eq!(n, 1, "precondition: one key row");
    let fx = fx.reopen();
    assert_eq!(fx.state(&gone), "Proposed", "precondition");

    let items = review::queue(&fx.l, "global");
    assert_eq!(items.len(), 3, "{items:?}");
    let by: BTreeMap<&str, &review::QueueItem> = items.iter().map(|i| (i.id.as_str(), i)).collect();
    assert_eq!(
        by[kept.as_str()].statement.as_deref(),
        Some("kept statement")
    );
    assert!(matches!(by[gone.as_str()].content, ItemContent::Forgotten));
    assert_eq!(by[gone.as_str()].statement, None);
    assert!(matches!(by[bad.as_str()].content, ItemContent::Unreadable));
    assert_eq!(by[bad.as_str()].statement, None);
    let dbg = format!("{items:?}");
    assert!(
        !dbg.contains("gone statement"),
        "no text of a forgotten item"
    );
    assert!(
        !dbg.contains("bad statement"),
        "no text of an unreadable item"
    );
}

// ---------------------------------------------------------------- R2

/// specs/R1a R2: questions in state Open or Answered, with their wording;
/// for Answered, the active answer's id and statement. Proposed and
/// Rejected questions are not listed.
#[test]
fn r2_questions_open_and_answered() {
    let mut fx = Fx::new();
    let open = open_question_text(&mut fx, "Which queue?");
    let (ans, d) = answered(&mut fx, "gRPC or HTTP?", "HTTP+JSON", "cc");
    let proposed = fx
        .ok(
            Write::QuestionRecorded {
                content: json!({"text": "not yet"}),
            },
            ENGINE,
        )
        .object_id;
    let rejected = fx
        .ok(
            Write::QuestionRecorded {
                content: json!({"text": "never"}),
            },
            ENGINE,
        )
        .object_id;
    fx.ok(
        Write::QuestionRejected {
            id: rejected.clone(),
        },
        HUMAN,
    );

    let qs = review::questions(&fx.l);
    let ids: Vec<&str> = qs.iter().map(|q| q.id.as_str()).collect();
    assert!(
        ids.contains(&open.as_str()) && ids.contains(&ans.as_str()),
        "{qs:?}"
    );
    assert!(
        !ids.contains(&proposed.as_str()),
        "Proposed is not listed: {qs:?}"
    );
    assert!(
        !ids.contains(&rejected.as_str()),
        "Rejected is not listed: {qs:?}"
    );
    assert_eq!(qs.len(), 2, "{qs:?}");

    let o = qs.iter().find(|q| q.id == open).expect("open");
    assert_eq!(o.state, "Open");
    assert_eq!(o.text.as_deref(), Some("Which queue?"));
    assert!(o.answer.is_none(), "{o:?}");

    let a = qs.iter().find(|q| q.id == ans).expect("answered");
    assert_eq!(a.state, "Answered");
    assert_eq!(a.text.as_deref(), Some("gRPC or HTTP?"));
    let aa = a.answer.as_ref().expect("the active answer");
    assert_eq!(aa.id, d);
    assert_eq!(aa.statement.as_deref(), Some("HTTP+JSON"));
}

// ---------------------------------------------------------------- R3

/// specs/R1a R3 (065 §4): confirm into an existing question writes, in
/// order, `link.proposed answers decision→question` (Phrone),
/// `link.confirmed` (you), `decision.confirmed` (you); and nothing else.
#[test]
fn r3_confirm_existing_question_events_in_order() {
    let mut fx = Fx::new();
    let q = open_question_text(&mut fx, "Which store?");
    let d = candidate(&mut fx, "Use SQLite", "cc");
    let before = last_seq(&fx);

    let c = review::confirm(
        &mut fx.l,
        &d,
        QuestionChoice::Existing(q.clone()),
        &actors(),
    )
    .unwrap_or_else(|e| panic!("confirm: {e:?}"));
    assert_eq!(c.question, q);

    let evs = events_after(&fx, before);
    assert_eq!(
        kinds(&evs),
        s(&["link.proposed", "link.confirmed", "decision.confirmed"])
    );
    for e in &evs {
        assert_who(e);
    }
    assert_eq!(
        link_of(&fx, &evs[0]),
        (LinkType::Answers, d.clone(), q.clone())
    );
    assert_eq!(
        evs[1].body["object_id"], evs[0].body["object_id"],
        "confirms that link"
    );
    assert_eq!(evs[2].body["object_id"], json!(d));
    assert_eq!(
        c.seqs,
        evs.iter().map(|e| e.seq).collect::<Vec<_>>(),
        "the seqs it wrote"
    );
    assert_eq!(fx.state(&d), "Active");
    assert_eq!(fx.state(&q), "Answered");
    assert_eq!(fx.l.recall(&q), Some(d));
}

/// specs/R1a R3: confirm into a new question (wording typed by you)
/// writes `question.recorded {text}` (Phrone), `question.confirmed` (you),
/// `wording.captured {text}` (Phrone), `link.proposed same_as
/// wording→question` (Phrone), `link.confirmed` (you), then the three
/// writes of an existing question; in this order.
#[test]
fn r3_confirm_new_question_events_in_order() {
    let mut fx = Fx::new();
    let d = candidate(&mut fx, "HTTP+JSON", "cc");
    let before = last_seq(&fx);

    let c = review::confirm(
        &mut fx.l,
        &d,
        QuestionChoice::New("gRPC or HTTP?".into()),
        &actors(),
    )
    .unwrap_or_else(|e| panic!("confirm: {e:?}"));

    let evs = events_after(&fx, before);
    assert_eq!(
        kinds(&evs),
        s(&[
            "question.recorded",
            "question.confirmed",
            "wording.captured",
            "link.proposed",
            "link.confirmed",
            "link.proposed",
            "link.confirmed",
            "decision.confirmed",
        ])
    );
    for e in &evs {
        assert_who(e);
    }
    let q = evs[0].body["object_id"].as_str().expect("q id").to_string();
    let w = evs[2].body["object_id"].as_str().expect("w id").to_string();
    assert_eq!(c.question, q);
    assert_eq!(content(&fx, evs[0].seq)["text"], json!("gRPC or HTTP?"));
    assert_eq!(content(&fx, evs[2].seq)["text"], json!("gRPC or HTTP?"));
    assert_eq!(evs[1].body["object_id"], json!(q));
    assert_eq!(
        link_of(&fx, &evs[3]),
        (LinkType::SameAs, w.clone(), q.clone())
    );
    assert_eq!(evs[4].body["object_id"], evs[3].body["object_id"]);
    assert_eq!(
        link_of(&fx, &evs[5]),
        (LinkType::Answers, d.clone(), q.clone())
    );
    assert_eq!(evs[6].body["object_id"], evs[5].body["object_id"]);
    assert_eq!(evs[7].body["object_id"], json!(d));
    assert_eq!(c.seqs, evs.iter().map(|e| e.seq).collect::<Vec<_>>());
    assert_eq!(fx.state(&q), "Answered");
    assert_eq!(fx.state(&w), "Linked");
    assert_eq!(fx.state(&d), "Active");
}

/// specs/R1a R3: a new question's wording is 1–500 characters after
/// trimming; outside that nothing is written. Characters, not bytes.
#[test]
fn r3_new_question_length_bounds() {
    let mut fx = Fx::new();
    let d = candidate(&mut fx, "x", "cc");
    for bad in ["".to_string(), "   \t ".to_string(), "q".repeat(501)] {
        let before = snapshot(&fx);
        let r = review::confirm(&mut fx.l, &d, QuestionChoice::New(bad.clone()), &actors());
        assert!(
            matches!(r, Err(ReviewError::Invalid(_))),
            "{} chars: {r:?}",
            bad.chars().count()
        );
        unchanged(&fx, before, "bad wording");
    }
    // 500 multi-byte characters (1,000 bytes), padded with spaces that
    // trimming removes, are accepted.
    let ok = format!("  {}  ", "é".repeat(500));
    review::confirm(&mut fx.l, &d, QuestionChoice::New(ok), &actors())
        .unwrap_or_else(|e| panic!("500 characters: {e:?}"));
    assert_eq!(fx.state(&d), "Active");
}

/// specs/R1a R3: a question in another store is refused (S04, P1); nothing
/// is written.
#[test]
fn r3_question_of_another_store_refused() {
    let mut a = Fx::new();
    let mut b = Fx::new();
    let qb = open_question_text(&mut b, "Which store?");
    let d = candidate(&mut a, "Use SQLite", "cc");
    let before = snapshot(&a);
    let r = review::confirm(&mut a.l, &d, QuestionChoice::Existing(qb), &actors());
    assert!(matches!(r, Err(ReviewError::OtherStore)), "{r:?}");
    unchanged(&a, before, "other store");
    assert_eq!(a.state(&d), "Proposed");
}

/// specs/R1a R3: only a Proposed decision is confirmed; an Active,
/// Rejected or unknown one is refused and nothing is written.
#[test]
fn r3_only_proposed_is_confirmed() {
    let mut fx = Fx::new();
    let q = open_question_text(&mut fx, "Which?");
    let (_q2, active) = answered(&mut fx, "Other?", "done", "cc");
    let rej = candidate(&mut fx, "rejected", "cc");
    fx.ok(Write::DecisionRejected { id: rej.clone() }, HUMAN);
    for id in [active.as_str(), rej.as_str()] {
        let before = snapshot(&fx);
        let r = review::confirm(
            &mut fx.l,
            id,
            QuestionChoice::Existing(q.clone()),
            &actors(),
        );
        assert!(matches!(r, Err(ReviewError::NotProposed)), "{id}: {r:?}");
        unchanged(&fx, before, id);
    }
    let before = snapshot(&fx);
    let r = review::confirm(
        &mut fx.l,
        "dec_nope",
        QuestionChoice::Existing(q),
        &actors(),
    );
    assert!(
        matches!(
            r,
            Err(ReviewError::NotProposed) | Err(ReviewError::Invalid(_))
        ),
        "unknown: {r:?}"
    );
    unchanged(&fx, before, "unknown id");
}

/// specs/R1a R3: when a write is refused, the writes before it stay and
/// the answer names exactly them; the decision stays Proposed. Here the
/// decision already has a live `answers` link to another question, so its
/// `answers` link into the new question is refused (C3 R5).
#[test]
fn r3_refused_midway_names_what_was_written() {
    let mut fx = Fx::new();
    let other = fx.question();
    let d = candidate(&mut fx, "Use SQLite", "cc");
    fx.link(LinkType::Answers, &d, &other);
    let before = last_seq(&fx);

    let r = review::confirm(
        &mut fx.l,
        &d,
        QuestionChoice::New("Which store?".into()),
        &actors(),
    );
    let appended: Vec<u64> = events_after(&fx, before).iter().map(|e| e.seq).collect();
    match r {
        Err(ReviewError::Refused { written, reason }) => {
            assert_eq!(
                written, appended,
                "names exactly what was written ({reason})"
            );
            assert!(!reason.is_empty());
        }
        Err(ReviewError::Invalid(_)) => {
            assert!(
                appended.is_empty(),
                "a pre-check writes nothing: {appended:?}"
            );
        }
        other => panic!("expected Refused: {other:?}"),
    }
    assert_eq!(fx.state(&d), "Proposed", "the decision stays Proposed");
    assert!(
        !kinds(&events_after(&fx, before)).contains(&"decision.confirmed".to_string()),
        "no confirm was written"
    );
}

/// specs/R1a R3: running the confirm again with the question it created
/// succeeds: a decision whose `answers` link to the question is already
/// proposed, or proposed and confirmed, gets no second link.
#[test]
fn r3_retry_finishes_a_partial_confirm() {
    // The link was proposed only.
    let mut fx = Fx::new();
    let q = open_question_text(&mut fx, "Which store?");
    let d = candidate(&mut fx, "Use SQLite", "cc");
    fx.link(LinkType::Answers, &d, &q);
    let before = last_seq(&fx);
    review::confirm(
        &mut fx.l,
        &d,
        QuestionChoice::Existing(q.clone()),
        &actors(),
    )
    .unwrap_or_else(|e| panic!("retry after link.proposed: {e:?}"));
    assert_eq!(
        kinds(&events_after(&fx, before)),
        s(&["link.confirmed", "decision.confirmed"])
    );
    assert_eq!(fx.state(&d), "Active");

    // The link was proposed and confirmed.
    let mut fx = Fx::new();
    let q = open_question_text(&mut fx, "Which store?");
    let d = candidate(&mut fx, "Use SQLite", "cc");
    fx.confirmed_link(LinkType::Answers, &d, &q);
    let before = last_seq(&fx);
    review::confirm(
        &mut fx.l,
        &d,
        QuestionChoice::Existing(q.clone()),
        &actors(),
    )
    .unwrap_or_else(|e| panic!("retry after link.confirmed: {e:?}"));
    assert_eq!(
        kinds(&events_after(&fx, before)),
        s(&["decision.confirmed"])
    );
    assert_eq!(fx.l.recall(&q), Some(d));
}

// ---------------------------------------------------------------- R4

/// specs/R1a R4 (S14, I4, C3 R7): confirming into a question that already
/// has an active answer writes nothing and answers conflict, naming the
/// active answer (id, statement, host).
#[test]
fn r4_conflict_writes_nothing_and_names_the_active_answer() {
    let mut fx = Fx::new();
    let (q, old) = answered(&mut fx, "gRPC or HTTP?", "HTTP+JSON", "cc");
    let new = candidate(&mut fx, "gRPC", "kiro");
    let before = snapshot(&fx);

    let r = review::confirm(
        &mut fx.l,
        &new,
        QuestionChoice::Existing(q.clone()),
        &actors(),
    );
    match r {
        Err(ReviewError::Conflict { active }) => {
            assert_eq!(active.id, old);
            assert_eq!(active.statement.as_deref(), Some("HTTP+JSON"));
            assert_eq!(active.host.as_deref(), Some("cc"));
        }
        other => panic!("expected a conflict: {other:?}"),
    }
    unchanged(&fx, before, "conflict");
    assert_eq!(fx.state(&new), "Proposed");
    assert_eq!(fx.state(&old), "Active");
    assert_eq!(fx.l.recall(&q), Some(old));
}

/// specs/R1a R4 keep: the new decision is rejected (`decision.rejected`,
/// you); nothing else is written; the old answer stays.
#[test]
fn r4_keep_rejects_the_new_one() {
    let mut fx = Fx::new();
    let (q, old) = answered(&mut fx, "gRPC or HTTP?", "HTTP+JSON", "cc");
    let new = candidate(&mut fx, "gRPC", "kiro");
    let before = last_seq(&fx);
    let seqs = review::resolve(
        &mut fx.l,
        &new,
        Choice::Keep,
        &old,
        QuestionChoice::Existing(q.clone()),
        &actors(),
    )
    .unwrap_or_else(|e| panic!("keep: {e:?}"));
    let evs = events_after(&fx, before);
    assert_eq!(kinds(&evs), s(&["decision.rejected"]));
    assert_who(&evs[0]);
    assert_eq!(evs[0].body["object_id"], json!(new));
    assert_eq!(seqs, vec![evs[0].seq]);
    assert_eq!(fx.state(&new), "Rejected");
    assert_eq!(fx.l.recall(&q), Some(old));
}

/// specs/R1a R4 later: nothing is written; the new decision stays Proposed.
#[test]
fn r4_later_writes_nothing() {
    let mut fx = Fx::new();
    let (q, old) = answered(&mut fx, "gRPC or HTTP?", "HTTP+JSON", "cc");
    let new = candidate(&mut fx, "gRPC", "kiro");
    let before = snapshot(&fx);
    let seqs = review::resolve(
        &mut fx.l,
        &new,
        Choice::Later,
        &old,
        QuestionChoice::Existing(q.clone()),
        &actors(),
    )
    .unwrap_or_else(|e| panic!("later: {e:?}"));
    assert!(seqs.is_empty(), "{seqs:?}");
    unchanged(&fx, before, "later");
    assert_eq!(fx.state(&new), "Proposed");
    assert_eq!(fx.l.recall(&q), Some(old));
}

/// specs/R1a R4 replace: `decision.superseded {id: old, by: new}` (you),
/// `link.proposed supersedes new→old` (Phrone), `link.confirmed` (you), then
/// the confirm of R3 (`answers` link proposed and confirmed, decision
/// confirmed). The order is not asserted (see the readings above).
#[test]
fn r4_replace_supersedes_and_confirms() {
    let mut fx = Fx::new();
    let (q, old) = answered(&mut fx, "gRPC or HTTP?", "HTTP+JSON", "cc");
    let new = candidate(&mut fx, "gRPC", "kiro");
    let before = last_seq(&fx);
    let seqs = review::resolve(
        &mut fx.l,
        &new,
        Choice::Replace,
        &old,
        QuestionChoice::Existing(q.clone()),
        &actors(),
    )
    .unwrap_or_else(|e| panic!("replace: {e:?}"));
    let evs = events_after(&fx, before);
    let mut ks = kinds(&evs);
    ks.sort();
    assert_eq!(
        ks,
        s(&[
            "decision.confirmed",
            "decision.superseded",
            "link.confirmed",
            "link.confirmed",
            "link.proposed",
            "link.proposed",
        ]),
        "{evs:?}"
    );
    for e in &evs {
        assert_who(e);
    }
    assert_eq!(seqs, evs.iter().map(|e| e.seq).collect::<Vec<_>>());
    let sup = evs
        .iter()
        .find(|e| e.kind == "decision.superseded")
        .expect("superseded");
    assert_eq!(sup.body["object_id"], json!(old));
    assert_eq!(sup.body["by"], json!(new));
    let links: Vec<(LinkType, String, String)> = evs
        .iter()
        .filter(|e| e.kind == "link.proposed")
        .map(|e| link_of(&fx, e))
        .collect();
    assert!(
        links.contains(&(LinkType::Supersedes, new.clone(), old.clone())),
        "{links:?}"
    );
    assert!(
        links.contains(&(LinkType::Answers, new.clone(), q.clone())),
        "{links:?}"
    );
    // Both proposed links are confirmed by the two `link.confirmed`.
    let proposed: Vec<&Value> = evs
        .iter()
        .filter(|e| e.kind == "link.proposed")
        .map(|e| &e.body["object_id"])
        .collect();
    let confirmed: Vec<&Value> = evs
        .iter()
        .filter(|e| e.kind == "link.confirmed")
        .map(|e| &e.body["object_id"])
        .collect();
    for p in &proposed {
        assert!(confirmed.contains(p), "{p} confirmed");
    }
    assert_eq!(fx.state(&old), "Superseded");
    assert_eq!(fx.state(&new), "Active");
    assert_eq!(fx.l.recall(&q), Some(new));
}

/// specs/R1a R4: the choice names the active answer it was made against;
/// a choice against a decision that is not the question's active answer
/// is refused and writes nothing (nothing is decided without the owner's
/// choice on the real conflict).
#[test]
fn r4_resolve_against_a_stale_answer_is_refused() {
    let mut fx = Fx::new();
    let (q, _old) = answered(&mut fx, "gRPC or HTTP?", "HTTP+JSON", "cc");
    let new = candidate(&mut fx, "gRPC", "kiro");
    let unrelated = candidate(&mut fx, "unrelated", "cc");
    let before = snapshot(&fx);
    let r = review::resolve(
        &mut fx.l,
        &new,
        Choice::Replace,
        &unrelated,
        QuestionChoice::Existing(q),
        &actors(),
    );
    assert!(r.is_err(), "{r:?}");
    unchanged(&fx, before, "stale against");
}

// ---------------------------------------------------------------- R5

/// specs/R1a R5 (065 §7): reject is batched, one `decision.rejected` (you)
/// each, in the order given; one refused write does not stop the others;
/// the answer lists each result in order.
#[test]
fn r5_batch_reject_with_one_refused() {
    let mut fx = Fx::new();
    let a = candidate(&mut fx, "a", "cc");
    let (_q, active) = answered(&mut fx, "Q?", "active one", "cc");
    let c = candidate(&mut fx, "c", "kiro");
    let before = last_seq(&fx);
    let r = review::reject(
        &mut fx.l,
        &[c.clone(), active.clone(), a.clone()],
        &actors(),
    );
    assert_eq!(r.len(), 3, "{r:?}");
    assert!(r[0].is_ok() && r[1].is_err() && r[2].is_ok(), "{r:?}");
    let evs = events_after(&fx, before);
    assert_eq!(kinds(&evs), s(&["decision.rejected", "decision.rejected"]));
    assert_eq!(evs[0].body["object_id"], json!(c), "in the order given");
    assert_eq!(evs[1].body["object_id"], json!(a));
    for e in &evs {
        assert_who(e);
    }
    assert_eq!(r[0].as_ref().ok(), Some(&evs[0].seq));
    assert_eq!(r[2].as_ref().ok(), Some(&evs[1].seq));
    assert_eq!(fx.state(&a), "Rejected");
    assert_eq!(fx.state(&c), "Rejected");
    assert_eq!(fx.state(&active), "Active");
}

// ---------------------------------------------------------------- R6

/// The `decision.proposed` among `evs` (exactly one).
fn the_proposal(evs: &[Ev]) -> &Ev {
    let p: Vec<&Ev> = evs
        .iter()
        .filter(|e| e.kind == "decision.proposed")
        .collect();
    assert_eq!(p.len(), 1, "one edited proposal: {evs:?}");
    p[0]
}

/// specs/R1a R6 (065 §6, 043): edit writes `decision.proposed` (Phrone,
/// origin `owner_edited`, the new statement, the original's approval, the
/// original's source plus `edited_from`), confirms it with R3 in the same
/// step, and then rejects the original (you).
#[test]
fn r6_edit_proposes_confirms_and_rejects_the_original() {
    let mut fx = Fx::new();
    let q = open_question_text(&mut fx, "Which store?");
    let orig = candidate(&mut fx, "Use SQLite for teh store", "kiro");
    let before = last_seq(&fx);

    let e = review::edit(
        &mut fx.l,
        &orig,
        "Use SQLite for the store",
        QuestionChoice::Existing(q.clone()),
        &actors(),
    )
    .unwrap_or_else(|e| panic!("edit: {e:?}"));
    let evs = events_after(&fx, before);
    assert_eq!(
        kinds(&evs),
        s(&[
            "decision.proposed",
            "link.proposed",
            "link.confirmed",
            "decision.confirmed",
            "decision.rejected",
        ])
    );
    for ev in &evs {
        assert_who(ev);
    }
    let p = &evs[0];
    assert_eq!(p.body["origin"], json!("owner_edited"));
    assert_eq!(p.body["object_id"], json!(e.id));
    let c = content(&fx, p.seq);
    assert_eq!(c["statement"], json!("Use SQLite for the store"));
    assert_eq!(
        c["approval"],
        approved("", "", "", "")["approval"],
        "the original's approval"
    );
    assert_eq!(c["source"]["edited_from"], json!(orig));
    assert_eq!(
        c["source"]["host"],
        json!("kiro"),
        "plus the original's source"
    );
    assert!(c["source"]["proposal_turn"].is_string(), "{c}");
    assert_eq!(
        link_of(&fx, &evs[1]),
        (LinkType::Answers, e.id.clone(), q.clone())
    );
    assert_eq!(evs[3].body["object_id"], json!(e.id));
    assert_eq!(
        evs[4].body["object_id"],
        json!(orig),
        "the original is rejected last"
    );
    assert_eq!(e.question, q);
    assert_eq!(e.seqs, evs.iter().map(|x| x.seq).collect::<Vec<_>>());
    assert_eq!(fx.state(&e.id), "Active");
    assert_eq!(fx.state(&orig), "Rejected");
}

/// specs/R1a R6: the new statement is 1–300 characters; outside that
/// nothing is written. Characters, not bytes.
#[test]
fn r6_edit_statement_bounds() {
    let mut fx = Fx::new();
    let q = open_question_text(&mut fx, "Which?");
    let orig = candidate(&mut fx, "x", "cc");
    for bad in ["".to_string(), "s".repeat(301)] {
        let before = snapshot(&fx);
        let r = review::edit(
            &mut fx.l,
            &orig,
            &bad,
            QuestionChoice::Existing(q.clone()),
            &actors(),
        );
        assert!(
            matches!(r, Err(ReviewError::Invalid(_))),
            "{}: {r:?}",
            bad.len()
        );
        unchanged(&fx, before, "bad statement");
    }
    let ok = "é".repeat(300);
    let e = review::edit(
        &mut fx.l,
        &orig,
        &ok,
        QuestionChoice::Existing(q),
        &actors(),
    )
    .unwrap_or_else(|e| panic!("300 characters: {e:?}"));
    assert_eq!(fx.state(&e.id), "Active");
}

/// The edited proposal: the one decision that is neither `a` nor `b`.
fn edited_one(fx: &Fx, not: &[&str]) -> String {
    let d: Vec<String> = decision_ids(fx)
        .into_iter()
        .filter(|id| !not.contains(&id.as_str()))
        .collect();
    assert_eq!(d.len(), 1, "one edited proposal: {d:?}");
    d[0].clone()
}

/// specs/R1a R6 with R4: an edit into an answered question answers
/// conflict; the edited proposal is written and stays Proposed, the
/// original stays Proposed, no decision is confirmed.
#[test]
fn r6_edit_conflict_confirms_nothing() {
    let mut fx = Fx::new();
    let (q, old) = answered(&mut fx, "gRPC or HTTP?", "HTTP+JSON", "cc");
    let orig = candidate(&mut fx, "grpc", "kiro");
    let before = last_seq(&fx);
    let r = review::edit(
        &mut fx.l,
        &orig,
        "gRPC",
        QuestionChoice::Existing(q.clone()),
        &actors(),
    );
    match r {
        Err(ReviewError::Conflict { active }) => assert_eq!(active.id, old),
        other => panic!("expected a conflict: {other:?}"),
    }
    let evs = events_after(&fx, before);
    assert_eq!(
        kinds(&evs),
        s(&["decision.proposed"]),
        "only the edited proposal"
    );
    let p = the_proposal(&evs);
    assert_who(p);
    let edited = edited_one(&fx, &[&old, &orig]);
    assert_eq!(p.body["object_id"], json!(edited));
    assert_eq!(fx.state(&edited), "Proposed");
    assert_eq!(fx.state(&orig), "Proposed");
    assert_eq!(fx.l.recall(&q), Some(old));
}

/// specs/R1a R6: on the edit's conflict, "keep" and "later" leave the
/// original Proposed and reject the edited proposal.
#[test]
fn r6_edit_conflict_keep_and_later_reject_the_edited() {
    for choice in [Choice::Keep, Choice::Later] {
        let mut fx = Fx::new();
        let (q, old) = answered(&mut fx, "gRPC or HTTP?", "HTTP+JSON", "cc");
        let orig = candidate(&mut fx, "grpc", "kiro");
        let r = review::edit(
            &mut fx.l,
            &orig,
            "gRPC",
            QuestionChoice::Existing(q.clone()),
            &actors(),
        );
        assert!(matches!(r, Err(ReviewError::Conflict { .. })), "{r:?}");
        let edited = edited_one(&fx, &[&old, &orig]);
        let label = match choice {
            Choice::Keep => "keep",
            Choice::Later => "later",
            Choice::Replace => "replace",
        };
        let before = last_seq(&fx);
        review::resolve(
            &mut fx.l,
            &edited,
            choice,
            &old,
            QuestionChoice::Existing(q.clone()),
            &actors(),
        )
        .unwrap_or_else(|e| panic!("{label}: {e:?}"));
        let evs = events_after(&fx, before);
        assert_eq!(kinds(&evs), s(&["decision.rejected"]), "{label}");
        assert_eq!(evs[0].body["object_id"], json!(edited), "{label}");
        assert_who(&evs[0]);
        assert_eq!(fx.state(&edited), "Rejected", "{label}");
        assert_eq!(fx.state(&orig), "Proposed", "{label}: the original stays");
        assert_eq!(fx.l.recall(&q), Some(old), "{label}");
    }
}

/// specs/R1a R6: on the edit's conflict, "replace" supersedes the old
/// answer with the edited one, and once the edited one is Active the
/// original is rejected.
#[test]
fn r6_edit_conflict_replace_then_original_rejected() {
    let mut fx = Fx::new();
    let (q, old) = answered(&mut fx, "gRPC or HTTP?", "HTTP+JSON", "cc");
    let orig = candidate(&mut fx, "grpc", "kiro");
    let r = review::edit(
        &mut fx.l,
        &orig,
        "gRPC",
        QuestionChoice::Existing(q.clone()),
        &actors(),
    );
    assert!(matches!(r, Err(ReviewError::Conflict { .. })), "{r:?}");
    let edited = edited_one(&fx, &[&old, &orig]);
    let before = last_seq(&fx);
    review::resolve(
        &mut fx.l,
        &edited,
        Choice::Replace,
        &old,
        QuestionChoice::Existing(q.clone()),
        &actors(),
    )
    .unwrap_or_else(|e| panic!("replace: {e:?}"));
    let evs = events_after(&fx, before);
    assert_eq!(
        evs.last()
            .map(|e| (e.kind.as_str(), e.body["object_id"].clone())),
        Some(("decision.rejected", json!(orig))),
        "the original is rejected after the edited one is Active: {evs:?}"
    );
    assert_eq!(fx.state(&edited), "Active");
    assert_eq!(fx.state(&old), "Superseded");
    assert_eq!(fx.state(&orig), "Rejected");
    assert_eq!(fx.l.recall(&q), Some(edited));
}

// ---------------------------------------------------------------- R7

/// specs/R1a R7 (C4, api-v0 §4.2): the preview names the object, its kind
/// and state, the links whose content goes, and the question left Open
/// when it was the active answer. It writes nothing.
#[test]
fn r7_forget_preview_contents() {
    let mut fx = Fx::new();
    let (q, d) = answered(&mut fx, "gRPC or HTTP?", "HTTP+JSON", "cc");
    let answers_link =
        fx.l.objects()
            .into_iter()
            .find(|o| o.link == Some((LinkType::Answers, d.clone(), q.clone())))
            .expect("answers link")
            .id;
    let q2 = fx.question();
    let quoted = fx
        .link_quoted(LinkType::Raises, &d, &q2, "r7-quote")
        .object_id;
    let other = candidate(&mut fx, "other", "cc");
    let q3 = fx.question();
    let unrelated = fx.link(LinkType::Raises, &other, &q3);
    let before = snapshot(&fx);

    let p = review::forget_preview(&fx.l, &d).unwrap_or_else(|e| panic!("preview: {e:?}"));
    unchanged(&fx, before, "preview");
    assert_eq!(p.id, d);
    assert_eq!(p.kind, ObjectKind::Decision);
    assert_eq!(p.state, "Active");
    assert_eq!(p.statement.as_deref(), Some("HTTP+JSON"));
    assert!(p.links.contains(&answers_link), "{p:?}");
    assert!(
        p.links.contains(&quoted),
        "the quoted link's content goes: {p:?}"
    );
    assert!(!p.links.contains(&unrelated), "{p:?}");
    assert_eq!(p.question_reopens.as_deref(), Some(q.as_str()));

    // A Proposed decision answers nothing.
    let pp = review::forget_preview(&fx.l, &other).expect("preview");
    assert_eq!(pp.state, "Proposed");
    assert_eq!(pp.question_reopens, None);
}

/// specs/R1a R7: forget writes `decision.forgotten` (you delete,
/// `human_explicit`, the owner's actor); the content is gone; the question
/// it answered is Open again.
#[test]
fn r7_forget_writes_decision_forgotten() {
    let mut fx = Fx::new();
    let (q, d) = answered(&mut fx, "gRPC or HTTP?", "HTTP+JSON", "cc");
    let proposed_seq = events_after(&fx, 0)
        .into_iter()
        .find(|e| e.kind == "decision.proposed" && e.body["object_id"] == json!(d))
        .expect("proposed")
        .seq;
    assert!(fx.content(proposed_seq).is_some(), "precondition");
    let before = last_seq(&fx);
    let seq = review::forget(&mut fx.l, &d, &actors()).unwrap_or_else(|e| panic!("forget: {e:?}"));
    let evs = events_after(&fx, before);
    assert_eq!(kinds(&evs), s(&["decision.forgotten"]));
    assert_eq!(evs[0].seq, seq);
    assert_eq!(evs[0].provenance, HUMAN);
    assert_eq!(evs[0].actor, owner());
    assert_eq!(evs[0].body["object_id"], json!(d));
    assert_eq!(fx.state(&d), "Deleted");
    assert_eq!(fx.state(&q), "Open");
    assert_eq!(fx.content(proposed_seq), None, "the content is gone");
    assert!(!fx.in_files("HTTP+JSON"), "no plaintext left in the files");
}

/// specs/R1a R7 (065 §7): R1a forgets decisions only; another kind or an
/// unknown id is refused and nothing is written, also in the preview.
#[test]
fn r7_forget_decisions_only() {
    let mut fx = Fx::new();
    let q = open_question_text(&mut fx, "Which?");
    let before = snapshot(&fx);
    assert!(review::forget_preview(&fx.l, &q).is_err());
    assert!(review::forget(&mut fx.l, &q, &actors()).is_err());
    assert!(review::forget_preview(&fx.l, "dec_nope").is_err());
    assert!(review::forget(&mut fx.l, "dec_nope", &actors()).is_err());
    unchanged(&fx, before, "not a decision");
    assert_eq!(fx.state(&q), "Open");
}

// ---------------------------------------------------------------- I4

/// One step of the property: confirm `d` into question `q` (`q == 2`: a
/// new question), choosing `choice` on a conflict; or reject `d`.
#[derive(Clone, Debug)]
enum Op {
    Confirm { d: usize, q: usize, choice: u8 },
    Reject { d: usize },
    Edit { d: usize, q: usize, choice: u8 },
}

fn ops() -> impl Strategy<Value = Vec<Op>> {
    let op = prop_oneof![
        4 => (0..5usize, 0..3usize, 0..3u8).prop_map(|(d, q, choice)| Op::Confirm { d, q, choice }),
        1 => (0..5usize).prop_map(|d| Op::Reject { d }),
        1 => (0..5usize, 0..3usize, 0..3u8).prop_map(|(d, q, choice)| Op::Edit { d, q, choice }),
    ];
    prop::collection::vec(op, 1..12)
}

fn choice_of(n: u8) -> Choice {
    match n {
        0 => Choice::Keep,
        1 => Choice::Replace,
        _ => Choice::Later,
    }
}

proptest! {
    #![proptest_config(proptest_config(32))]

    /// Invariant I4 (C3 R7, R1a R4): random sequences of confirm, resolve,
    /// reject and edit never give a question two active answers, and every
    /// Active decision has exactly one confirmed `answers` link (065 §4:
    /// no confirmed decision without a question).
    #[test]
    fn i4_never_two_active_answers(seq in ops()) {
        let mut fx = Fx::new();
        let qs = [open_question_text(&mut fx, "Q one?"), open_question_text(&mut fx, "Q two?")];
        let ds: Vec<String> = (0..5).map(|i| candidate(&mut fx, &format!("d{i}"), "cc")).collect();
        for (n, op) in seq.iter().enumerate() {
            let pick = |q: usize, n: usize| if q < 2 {
                QuestionChoice::Existing(qs[q].clone())
            } else {
                QuestionChoice::New(format!("new question {n}?"))
            };
            match op {
                Op::Confirm { d, q, choice } => {
                    let id = ds[*d].clone();
                    let r = review::confirm(&mut fx.l, &id, pick(*q, n), &actors());
                    if let Err(ReviewError::Conflict { active }) = r {
                        let _ = review::resolve(
                            &mut fx.l, &id, choice_of(*choice), &active.id, pick(*q, n), &actors(),
                        );
                    }
                }
                Op::Reject { d } => {
                    let _ = review::reject(&mut fx.l, std::slice::from_ref(&ds[*d]), &actors());
                }
                Op::Edit { d, q, choice } => {
                    let id = ds[*d].clone();
                    let known = decision_ids(&fx);
                    let r = review::edit(&mut fx.l, &id, &format!("edited {n}"), pick(*q, n), &actors());
                    if let Err(ReviewError::Conflict { active }) = r {
                        let new: Vec<String> = decision_ids(&fx)
                            .into_iter()
                            .filter(|x| !known.contains(x))
                            .collect();
                        if let Some(e) = new.first() {
                            let _ = review::resolve(
                                &mut fx.l, e, choice_of(*choice), &active.id, pick(*q, n), &actors(),
                            );
                        }
                    }
                }
            }
            for (q, ans) in active_answers(&fx) {
                prop_assert!(ans.len() <= 1, "after {op:?}: question {q} has {ans:?}");
            }
            let objs = fx.l.objects();
            for d in objs.iter().filter(|o| o.kind == ObjectKind::Decision && o.state == "Active") {
                let n_links = objs
                    .iter()
                    .filter(|o| matches!(&o.link, Some((LinkType::Answers, f, _)) if *f == d.id)
                        && o.state == "Confirmed")
                    .count();
                prop_assert_eq!(n_links, 1, "after {:?}: active {} has {} answers links", op, d.id, n_links);
            }
        }
    }
}

/// Review finding 8 (specs/R1a R6, with R3's trimming of wording): an
/// edited statement is trimmed, then measured and stored trimmed: padding
/// is never stored, and 300 visible characters with padding are accepted.
#[test]
fn r6_edit_statement_is_trimmed_then_measured_and_stored() {
    let mut fx = Fx::new();
    let q = open_question_text(&mut fx, "Which?");
    let orig = candidate(&mut fx, "x", "cc");
    let padded = format!("  {}  ", "é".repeat(300));
    let before = last_seq(&fx);
    let e = review::edit(
        &mut fx.l,
        &orig,
        &padded,
        QuestionChoice::Existing(q),
        &actors(),
    )
    .unwrap_or_else(|e| panic!("300 characters with padding: {e:?}"));
    let evs = events_after(&fx, before);
    let proposed = evs
        .iter()
        .find(|ev| ev.kind == "decision.proposed" && ev.body["object_id"] == json!(e.id))
        .expect("the edited proposal");
    assert_eq!(
        content(&fx, proposed.seq)["statement"],
        json!("é".repeat(300)),
        "stored without its padding"
    );
}

// ---------------------------------------------------------------- mutation gaps (R1a run 1)

/// Mutation gap (`Store::fingerprint`, `Ledger::fingerprint` → constant;
/// specs/R1a R8, decision 062 §2): the once-fingerprint is keyed, stable,
/// and depends on the field, the value and the store.
#[test]
fn r8_fingerprint_is_keyed_stable_and_specific() {
    let mut a = Fx::new();
    let mut b = Fx::new();
    let fa =
        a.l.fingerprint("extract-once", b"t1\0item0")
            .expect("fingerprint");
    assert!(fa.starts_with("hmac-sha256:"), "{fa}");
    assert_eq!(fa.len(), "hmac-sha256:".len() + 64, "{fa}");
    assert_eq!(
        a.l.fingerprint("extract-once", b"t1\0item0")
            .expect("again"),
        fa,
        "stable"
    );
    assert_ne!(
        a.l.fingerprint("extract-once", b"t1\0item1")
            .expect("value"),
        fa,
        "depends on the value"
    );
    assert_ne!(
        a.l.fingerprint("other-field", b"t1\0item0").expect("field"),
        fa,
        "depends on the field"
    );
    assert_ne!(
        b.l.fingerprint("extract-once", b"t1\0item0")
            .expect("store b"),
        fa,
        "depends on the store (its own principal)"
    );
}

/// Mutation gap (`reason` → constant; specs/R1a R3): a refused write's
/// reason is the ledger's own refusal text. R3 asks only that the answer
/// names what was written; passing the ledger's text on unchanged is a
/// chosen contract (it is what the owner reads).
#[test]
fn r3_refused_reason_is_the_ledgers_text() {
    let mut fx = Fx::new();
    let other = fx.question();
    let d = candidate(&mut fx, "Use SQLite", "cc");
    fx.link(LinkType::Answers, &d, &other);
    let before = last_seq(&fx);
    let r = review::confirm(
        &mut fx.l,
        &d,
        QuestionChoice::New("Which store?".into()),
        &actors(),
    );
    // C3 I2 (objects.rs: answers is a function) refuses the second live
    // `answers` link after the new question was recorded.
    let Err(ReviewError::Refused { reason, .. }) = r else {
        panic!("expected a ledger refusal: {r:?}");
    };
    let made = events_after(&fx, before);
    let q = made
        .iter()
        .find(|e| e.kind == "question.recorded")
        .map(|e| e.body["object_id"].as_str().unwrap_or("").to_string())
        .expect("the question was recorded before the refusal");
    let direct = fx.l.write(
        Fx::link_write(LinkType::Answers, &d, &q, None),
        phrone(),
        ENGINE,
    );
    match direct {
        Err(phrone_core::ledger::LedgerError::Refused(msg)) => assert_eq!(reason, msg),
        other => panic!("the same write directly: {other:?}"),
    }
}

/// Mutation gap (`check_choice`: kind guard → true; specs/R1a R3): an
/// existing "question" that is a decision is refused; nothing is written.
/// The variant (`OtherStore`, "not a question of this store") is a chosen
/// contract; R3 does not name one.
#[test]
fn r3_question_must_be_a_question() {
    let mut fx = Fx::new();
    let d = candidate(&mut fx, "a", "cc");
    let not_q = candidate(&mut fx, "b", "cc");
    let before = snapshot(&fx);
    let r = review::confirm(&mut fx.l, &d, QuestionChoice::Existing(not_q), &actors());
    // Not a question of this store: OtherStore (the kind guard decides;
    // past it, a Proposed object would be refused as Invalid instead).
    assert!(matches!(r, Err(ReviewError::OtherStore)), "{r:?}");
    unchanged(&fx, before, "a decision as the question");
}

/// Mutation gap (`forget_preview` link filter; specs/R1a R7): the preview
/// lists the decision's own links only, and names the question it answers.
#[test]
fn r7_preview_lists_only_its_own_links() {
    let mut fx = Fx::new();
    let (q, d) = answered(&mut fx, "Which store?", "SQLite", "cc");
    let other_q = fx.question();
    let d2 = candidate(&mut fx, "Postgres", "cc");
    // A proposed link is listed when it has content to erase (its basis
    // quote).
    let l2 = fx
        .ok(
            Fx::link_write(LinkType::Answers, &d2, &other_q, Some("we said so".into())),
            ENGINE,
        )
        .object_id;
    let own: Vec<String> =
        fx.l.objects()
            .into_iter()
            .filter(|o| {
                o.link
                    .as_ref()
                    .is_some_and(|(_, from, to)| from == &d || to == &d)
            })
            .map(|o| o.id)
            .collect();
    assert!(!own.is_empty(), "precondition: d has its answers link");
    let p = review::forget_preview(&fx.l, &d).expect("preview d");
    assert_eq!(p.links, own, "only d's links");
    assert!(!p.links.contains(&l2), "not another decision's link");
    assert_eq!(p.question_reopens.as_deref(), Some(q.as_str()));
    let p2 = review::forget_preview(&fx.l, &d2).expect("preview d2");
    assert_eq!(
        p2.links,
        vec![l2],
        "its proposed link with a readable quote"
    );
    assert_eq!(p2.question_reopens, None, "answers nothing yet");
}

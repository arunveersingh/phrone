//! Review operations (specs/R1a R1–R7; decisions 043, 065 §4–§7; C3 R4,
//! R7, R8, R22): the queue, the questions, confirm into a question, the
//! owner's choice on a conflict, reject, edit and forget, as sequences of
//! ledger writes. Pure over a `Ledger`: no file, clock or socket here.
//!
//! Phrone's steps (proposals, questions, wordings, proposed links) are
//! written with `engine` and actor Phrone; your steps (confirmations,
//! rejections, supersede, forget) with `human_explicit` and actor owner
//! (C3 R4). The ledger appends one event at a time, so a sequence that
//! stops part-way leaves valid, visible states (design "Order and
//! atomicity").

use std::collections::BTreeMap;

use serde_json::{Value, json};

use crate::ledger::{Ledger, LedgerError, Write, Written};
use crate::objects::{LinkType, ObjectKind, ObjectView};

/// Where review writes go (design "Modules"): a `Ledger` itself, or the
/// daemon's wrapper that moves the registry head over each append (D1 R17).
pub trait Sink {
    fn ledger(&self) -> &Ledger;
    fn put(&mut self, w: Write, actor: Value, provenance: &str) -> Result<Written, LedgerError>;
}

impl Sink for Ledger {
    fn ledger(&self) -> &Ledger {
        self
    }

    fn put(&mut self, w: Write, actor: Value, provenance: &str) -> Result<Written, LedgerError> {
        self.write(w, actor, provenance)
    }
}

const ENGINE: &str = "engine";
const HUMAN: &str = "human_explicit";
/// R3: a new question's wording, after trimming.
const MAX_QUESTION_CHARS: usize = 500;
/// R6: an edited statement.
const MAX_STATEMENT_CHARS: usize = 300;

/// Who writes: the owner's steps and Phrone's steps (§1 Terms).
#[derive(Clone, Debug)]
pub struct Actors {
    pub owner: Value,
    pub phrone: Value,
}

/// The question a decision is confirmed into (R3).
#[derive(Clone, Debug)]
pub enum QuestionChoice {
    Existing(String),
    New(String),
}

/// The owner's choice on a conflict (R4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Keep,
    Replace,
    Later,
}

/// Whether a queue item's content can be shown (R1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ItemContent {
    Readable,
    Forgotten,
    Unreadable,
}

/// One Proposed decision (R1).
#[derive(Clone, Debug)]
pub struct QueueItem {
    pub id: String,
    pub store: String,
    pub origin: String,
    pub statement: Option<String>,
    pub content: ItemContent,
    pub approval: Value,
    pub source: Value,
    pub recorded_at: String,
}

#[derive(Clone, Debug)]
pub struct AnswerItem {
    pub id: String,
    pub statement: Option<String>,
}

/// One Open or Answered question (R2).
#[derive(Clone, Debug)]
pub struct QuestionItem {
    pub id: String,
    pub state: &'static str,
    pub text: Option<String>,
    pub answer: Option<AnswerItem>,
}

/// The active answer a confirm ran into (R4).
#[derive(Clone, Debug)]
pub struct ActiveAnswer {
    pub id: String,
    pub statement: Option<String>,
    pub store: String,
    pub host: Option<String>,
}

#[derive(Debug)]
pub enum ReviewError {
    /// R4: the question already has an active answer; nothing was written.
    Conflict { active: ActiveAnswer },
    /// The decision is not Proposed (or does not exist); nothing written.
    NotProposed,
    /// R3: the question is not of this store; nothing written.
    OtherStore,
    /// A write was refused part-way; `written` names what was appended.
    Refused { written: Vec<u64>, reason: String },
    /// The request is not valid; nothing written.
    Invalid(String),
}

#[derive(Clone, Debug)]
pub struct Confirmed {
    pub question: String,
    pub seqs: Vec<u64>,
}

#[derive(Clone, Debug)]
pub struct Edited {
    pub id: String,
    pub question: String,
    pub seqs: Vec<u64>,
}

/// What forgetting a decision changes (R7).
#[derive(Clone, Debug)]
pub struct Preview {
    pub id: String,
    pub kind: ObjectKind,
    pub state: &'static str,
    pub statement: Option<String>,
    /// The links whose content goes with it.
    pub links: Vec<String>,
    /// The question left Open, when this decision is its active answer.
    pub question_reopens: Option<String>,
}

/// The creating event of an object: its seq, recorded time and origin.
struct Created {
    seq: u64,
    recorded_at: String,
    origin: Option<String>,
}

/// One pass over the log: every object's creating event.
fn created(l: &Ledger) -> BTreeMap<String, Created> {
    let mut out = BTreeMap::new();
    let Ok(rows) = l.store().stored() else {
        return out;
    };
    for (seq, bytes) in rows {
        let Ok(v) = serde_json::from_slice::<Value>(&bytes) else {
            continue;
        };
        let kind = v["predicate"]["header"]["kind"].as_str().unwrap_or("");
        if !matches!(
            kind,
            "decision.proposed"
                | "question.recorded"
                | "wording.captured"
                | "link.proposed"
                | "fact.recorded"
        ) {
            continue;
        }
        let body = &v["predicate"]["body"];
        if let Some(id) = body["object_id"].as_str() {
            out.entry(id.to_string()).or_insert(Created {
                seq,
                recorded_at: v["predicate"]["header"]["recorded_at"]
                    .as_str()
                    .unwrap_or("")
                    .to_string(),
                origin: body["origin"].as_str().map(str::to_string),
            });
        }
    }
    out
}

/// The content of an object's creating event.
fn content_of(l: &Ledger, made: &BTreeMap<String, Created>, id: &str) -> (ItemContent, Value) {
    let Some(c) = made.get(id) else {
        return (ItemContent::Unreadable, Value::Null);
    };
    match l.store().content(c.seq) {
        Ok(Some(v)) => (ItemContent::Readable, v),
        Ok(None) => (ItemContent::Forgotten, Value::Null),
        Err(_) => (ItemContent::Unreadable, Value::Null),
    }
}

fn statement_of(v: &Value) -> Option<String> {
    v["statement"].as_str().map(str::to_string)
}

/// R1: the Proposed decisions, oldest first; `store` is the label shown.
pub fn queue(l: &Ledger, store: &str) -> Vec<QueueItem> {
    let made = created(l);
    let mut items: Vec<(u64, QueueItem)> = l
        .objects()
        .into_iter()
        .filter(|o| o.kind == ObjectKind::Decision && o.state == "Proposed")
        .map(|o| {
            let (content, v) = content_of(l, &made, &o.id);
            let c = made.get(&o.id);
            let readable = content == ItemContent::Readable;
            let item = QueueItem {
                statement: if readable { statement_of(&v) } else { None },
                approval: if readable {
                    v["approval"].clone()
                } else {
                    Value::Null
                },
                source: if readable {
                    v["source"].clone()
                } else {
                    Value::Null
                },
                content,
                origin: c.and_then(|c| c.origin.clone()).unwrap_or_default(),
                recorded_at: c.map(|c| c.recorded_at.clone()).unwrap_or_default(),
                store: store.to_string(),
                id: o.id,
            };
            (c.map_or(u64::MAX, |c| c.seq), item)
        })
        .collect();
    items.sort_by_key(|(seq, _)| *seq);
    items.into_iter().map(|(_, i)| i).collect()
}

/// R2: the Open and Answered questions, with their wording and active
/// answer.
pub fn questions(l: &Ledger) -> Vec<QuestionItem> {
    let made = created(l);
    l.objects()
        .into_iter()
        .filter(|o| o.kind == ObjectKind::Question && matches!(o.state, "Open" | "Answered"))
        .map(|o| {
            let (_, v) = content_of(l, &made, &o.id);
            let answer = l.recall(&o.id).map(|d| AnswerItem {
                statement: statement_of(&content_of(l, &made, &d).1),
                id: d,
            });
            QuestionItem {
                text: v["text"].as_str().map(str::to_string),
                state: o.state,
                answer,
                id: o.id,
            }
        })
        .collect()
}

/// Appends writes and keeps their seqs; a refusal names what was written.
struct Seq<'a, S: Sink + ?Sized> {
    l: &'a mut S,
    a: &'a Actors,
    seqs: Vec<u64>,
}

impl<S: Sink + ?Sized> Seq<'_, S> {
    fn phrone(&mut self, w: Write) -> Result<String, ReviewError> {
        self.put(w, ENGINE)
    }

    fn owner(&mut self, w: Write) -> Result<String, ReviewError> {
        self.put(w, HUMAN)
    }

    fn put(&mut self, w: Write, prov: &str) -> Result<String, ReviewError> {
        let actor = if prov == HUMAN {
            self.a.owner.clone()
        } else {
            self.a.phrone.clone()
        };
        match self.l.put(w, actor, prov) {
            Ok(x) => {
                self.seqs.push(x.seq);
                Ok(x.object_id)
            }
            Err(e) => Err(ReviewError::Refused {
                written: self.seqs.clone(),
                reason: reason(&e),
            }),
        }
    }
}

fn reason(e: &LedgerError) -> String {
    match e {
        LedgerError::Refused(r) => r.clone(),
        other => format!("{other:?}"),
    }
}

fn view(l: &Ledger, id: &str) -> Option<ObjectView> {
    l.object(id)
}

fn proposed_decision(l: &Ledger, id: &str) -> Result<ObjectView, ReviewError> {
    match view(l, id) {
        Some(o) if o.kind == ObjectKind::Decision && o.state == "Proposed" => Ok(o),
        _ => Err(ReviewError::NotProposed),
    }
}

/// R3: checks the choice; for an existing question, that it is of this
/// store and can take an answer.
fn check_choice(l: &Ledger, q: &QuestionChoice) -> Result<(), ReviewError> {
    match q {
        QuestionChoice::Existing(id) => match view(l, id) {
            Some(o) if o.kind == ObjectKind::Question => {
                if matches!(o.state, "Open" | "Answered") {
                    Ok(())
                } else {
                    Err(ReviewError::Invalid(format!(
                        "question {id} is {}, not open",
                        o.state
                    )))
                }
            }
            _ => Err(ReviewError::OtherStore),
        },
        QuestionChoice::New(text) => {
            let n = text.trim().chars().count();
            if n == 0 || n > MAX_QUESTION_CHARS {
                Err(ReviewError::Invalid(format!(
                    "a question has 1 to {MAX_QUESTION_CHARS} characters"
                )))
            } else {
                Ok(())
            }
        }
    }
}

/// R4: the active answer of `q` other than `d`, if any.
fn conflict(l: &Ledger, q: &str, d: &str) -> Option<ActiveAnswer> {
    let other = l.recall(q).filter(|a| a != d)?;
    let made = created(l);
    let (_, v) = content_of(l, &made, &other);
    Some(ActiveAnswer {
        statement: statement_of(&v),
        store: l.store().store_id().unwrap_or_default(),
        host: v["source"]["host"].as_str().map(str::to_string),
        id: other,
    })
}

/// A live (Proposed or Confirmed) `answers` link from `d` to `q`.
fn answers_link(l: &Ledger, d: &str, q: &str) -> Option<ObjectView> {
    l.objects().into_iter().find(|o| {
        matches!(o.state, "Proposed" | "Confirmed")
            && o.link
                .as_ref()
                .is_some_and(|(t, f, to)| *t == LinkType::Answers && f == d && to == q)
    })
}

/// R3, new question: the question, its wording and their `same_as` link.
fn new_question<S: Sink + ?Sized>(s: &mut Seq<'_, S>, text: &str) -> Result<String, ReviewError> {
    let text = text.trim();
    let q = s.phrone(Write::QuestionRecorded {
        content: json!({"text": text}),
    })?;
    s.owner(Write::QuestionConfirmed { id: q.clone() })?;
    let w = s.phrone(Write::WordingCaptured {
        content: json!({"text": text}),
    })?;
    let link = s.phrone(Write::LinkProposed {
        link_type: LinkType::SameAs,
        from: w,
        to: q.clone(),
        basis_quote: None,
    })?;
    s.owner(Write::LinkConfirmed { id: link })?;
    Ok(q)
}

/// The `answers` link from `d` to `q`, proposed when none is live; returns
/// its id and whether it still needs confirming.
fn propose_answers<S: Sink + ?Sized>(
    s: &mut Seq<'_, S>,
    d: &str,
    q: &str,
) -> Result<(String, bool), ReviewError> {
    if let Some(o) = answers_link(s.l.ledger(), d, q) {
        return Ok((o.id, o.state == "Proposed"));
    }
    let id = s.phrone(Write::LinkProposed {
        link_type: LinkType::Answers,
        from: d.to_string(),
        to: q.to_string(),
        basis_quote: None,
    })?;
    Ok((id, true))
}

/// R3's writes after the checks: question (new), link, decision.
fn confirm_into<S: Sink + ?Sized>(
    s: &mut Seq<'_, S>,
    d: &str,
    q: &QuestionChoice,
) -> Result<String, ReviewError> {
    let q = match q {
        QuestionChoice::Existing(id) => id.clone(),
        QuestionChoice::New(text) => new_question(s, text)?,
    };
    let (link, open) = propose_answers(s, d, &q)?;
    if open {
        s.owner(Write::LinkConfirmed { id: link })?;
    }
    s.owner(Write::DecisionConfirmed { id: d.to_string() })?;
    Ok(q)
}

/// R3, R4: confirm a Proposed decision into a question. A conflict writes
/// nothing and names the active answer.
pub fn confirm<S: Sink + ?Sized>(
    l: &mut S,
    id: &str,
    q: QuestionChoice,
    a: &Actors,
) -> Result<Confirmed, ReviewError> {
    proposed_decision(l.ledger(), id)?;
    check_choice(l.ledger(), &q)?;
    if let QuestionChoice::Existing(qid) = &q
        && let Some(active) = conflict(l.ledger(), qid, id)
    {
        return Err(ReviewError::Conflict { active });
    }
    let mut s = Seq {
        l,
        a,
        seqs: Vec::new(),
    };
    let question = confirm_into(&mut s, id, &q)?;
    Ok(Confirmed {
        question,
        seqs: s.seqs,
    })
}

/// The original of an edited proposal (R6): `source.edited_from` of a
/// decision whose origin is `owner_edited`.
fn edited_from(l: &Ledger, id: &str) -> Option<String> {
    let made = created(l);
    if made.get(id)?.origin.as_deref() != Some("owner_edited") {
        return None;
    }
    let (_, v) = content_of(l, &made, id);
    v["source"]["edited_from"].as_str().map(str::to_string)
}

/// R4 (and R6 for an edited proposal): the owner's choice on a conflict
/// between `id` (Proposed) and `against` (the question's active answer).
pub fn resolve<S: Sink + ?Sized>(
    l: &mut S,
    id: &str,
    c: Choice,
    against: &str,
    q: QuestionChoice,
    a: &Actors,
) -> Result<Vec<u64>, ReviewError> {
    proposed_decision(l.ledger(), id)?;
    let QuestionChoice::Existing(qid) = &q else {
        return Err(ReviewError::Invalid(
            "a conflict is about an existing question".into(),
        ));
    };
    check_choice(l.ledger(), &q)?;
    if l.ledger().recall(qid).as_deref() != Some(against) || against == id {
        return Err(ReviewError::Invalid(format!(
            "{against} is not the active answer of {qid}"
        )));
    }
    let original = edited_from(l.ledger(), id);
    let mut s = Seq {
        l,
        a,
        seqs: Vec::new(),
    };
    match c {
        Choice::Keep => {
            s.owner(Write::DecisionRejected { id: id.to_string() })?;
        }
        // R6: an edited proposal left for later is rejected; the original
        // stays Proposed. A plain proposal stays as it is.
        Choice::Later => {
            if original.is_some() {
                s.owner(Write::DecisionRejected { id: id.to_string() })?;
            }
        }
        Choice::Replace => {
            // C3 R7 and R22 allow only this order (spec R4).
            let (link, open) = propose_answers(&mut s, id, qid)?;
            s.owner(Write::DecisionConfirmed { id: id.to_string() })?;
            s.owner(Write::DecisionSuperseded {
                id: against.to_string(),
                by: id.to_string(),
            })?;
            let sup = s.phrone(Write::LinkProposed {
                link_type: LinkType::Supersedes,
                from: id.to_string(),
                to: against.to_string(),
                basis_quote: None,
            })?;
            s.owner(Write::LinkConfirmed { id: sup })?;
            if open {
                s.owner(Write::LinkConfirmed { id: link })?;
            }
            if let Some(o) = original
                && proposed_decision(s.l.ledger(), &o).is_ok()
            {
                s.owner(Write::DecisionRejected { id: o })?;
            }
        }
    }
    Ok(s.seqs)
}

/// R5: reject each decision, in the order given; one refusal does not stop
/// the others.
pub fn reject<S: Sink + ?Sized>(
    l: &mut S,
    ids: &[String],
    a: &Actors,
) -> Vec<Result<u64, ReviewError>> {
    ids.iter()
        .map(|id| {
            proposed_decision(l.ledger(), id)?;
            let mut s = Seq {
                l: &mut *l,
                a,
                seqs: Vec::new(),
            };
            s.owner(Write::DecisionRejected { id: id.clone() })?;
            Ok(s.seqs[0])
        })
        .collect()
}

/// R6: propose the owner's statement as `owner_edited`, confirm it into the
/// question, then reject the original. On a conflict only the edited
/// proposal is written; `resolve` on it finishes the choice.
pub fn edit<S: Sink + ?Sized>(
    l: &mut S,
    id: &str,
    statement: &str,
    q: QuestionChoice,
    a: &Actors,
) -> Result<Edited, ReviewError> {
    proposed_decision(l.ledger(), id)?;
    // Review finding 8: trimmed, then measured and stored trimmed (as R3
    // trims a question's wording).
    let statement = statement.trim();
    let n = statement.chars().count();
    if n == 0 || n > MAX_STATEMENT_CHARS {
        return Err(ReviewError::Invalid(format!(
            "a statement has 1 to {MAX_STATEMENT_CHARS} characters"
        )));
    }
    check_choice(l.ledger(), &q)?;
    let made = created(l.ledger());
    let (_, orig) = content_of(l.ledger(), &made, id);
    let mut source = orig["source"].as_object().cloned().unwrap_or_default();
    source.insert("edited_from".into(), json!(id));
    let content = json!({
        "statement": statement,
        "approval": orig["approval"].clone(),
        "source": source,
    });
    let conflicting = match &q {
        QuestionChoice::Existing(qid) => conflict(l.ledger(), qid, id),
        QuestionChoice::New(_) => None,
    };
    let mut s = Seq {
        l,
        a,
        seqs: Vec::new(),
    };
    let new = s.phrone(Write::DecisionProposed {
        content,
        origin: "owner_edited".into(),
    })?;
    if let Some(active) = conflicting {
        return Err(ReviewError::Conflict { active });
    }
    let question = confirm_into(&mut s, &new, &q)?;
    s.owner(Write::DecisionRejected { id: id.to_string() })?;
    Ok(Edited {
        id: new,
        question,
        seqs: s.seqs,
    })
}

fn decision(l: &Ledger, id: &str) -> Result<ObjectView, ReviewError> {
    match view(l, id) {
        Some(o) if o.kind == ObjectKind::Decision => Ok(o),
        _ => Err(ReviewError::Invalid(format!("{id} is not a decision"))),
    }
}

/// R7: what forgetting decision `id` changes. Writes nothing.
pub fn forget_preview(l: &Ledger, id: &str) -> Result<Preview, ReviewError> {
    let d = decision(l, id)?;
    let made = created(l);
    let (_, v) = content_of(l, &made, id);
    let links = l
        .objects()
        .into_iter()
        .filter(|o| {
            o.link
                .as_ref()
                .is_some_and(|(_, from, to)| from == id || to == id)
                && (matches!(o.state, "Confirmed" | "History")
                    || made
                        .get(&o.id)
                        .is_some_and(|c| matches!(l.store().content(c.seq), Ok(Some(_)))))
        })
        .map(|o| o.id)
        .collect();
    let question_reopens = l
        .objects()
        .into_iter()
        .filter(|o| o.state == "Confirmed")
        .filter_map(|o| match o.link {
            Some((LinkType::Answers, from, q)) if from == id => Some(q),
            _ => None,
        })
        .find(|q| l.recall(q).as_deref() == Some(id));
    Ok(Preview {
        id: d.id,
        kind: d.kind,
        state: d.state,
        statement: statement_of(&v),
        links,
        question_reopens,
    })
}

/// R7: forget decision `id` (owner delete). The token check is the
/// daemon's.
pub fn forget<S: Sink + ?Sized>(l: &mut S, id: &str, a: &Actors) -> Result<u64, ReviewError> {
    decision(l.ledger(), id)?;
    let mut s = Seq {
        l,
        a,
        seqs: Vec::new(),
    };
    s.owner(Write::DecisionForgotten { id: id.to_string() })?;
    Ok(s.seqs[0])
}

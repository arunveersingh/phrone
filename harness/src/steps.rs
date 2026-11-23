//! Scenario step definitions (specs/T3; the first ones come with C3).
//!
//! Every step works on the real core through `World::core`. A scenario whose
//! work package has not landed stays `pending(...)` and binds no steps.

use phrone_core::ledger::Write;
use phrone_core::objects::LinkType;
use serde_json::{Value, json};

use crate::core_sut::CoreSut;
use crate::scenario::{Registry, World};

/// Every step definition known so far.
pub fn registry() -> Registry {
    let mut r = Registry::new();
    // S10 (C3 requirements R13)
    r.register("a candidate decision", s10_candidate_waits);
    r.register("you reject the candidate", s10_reject);
    r.register("it is never counted as evidence", s10_never_evidence);
    r.register("it is never recalled", s10_never_recalled);
    // S6 and S7 (specs/C4 R21)
    r.register("fact", c4_fact);
    r.register("active decision", c4_active_decision);
    r.register("decisions", c4_decisions_flagged);
    r.register("decision", c4_decision);
    r.register("no other decision is flagged", c4_no_other_flagged);
    r.register("question", c4_question_answered_by);
    r
}

fn engine() -> Value {
    json!({"type": "system", "id": "phrone-engine"})
}

fn owner() -> Value {
    json!({"type": "human", "id": "owner"})
}

fn quoted(text: &str) -> Result<&str, String> {
    let start = text.find('"').ok_or("no quoted text")?;
    let rest = &text[start + 1..];
    let end = rest.find('"').ok_or("unterminated quote")?;
    Ok(&rest[..end])
}

fn write(w: &mut World, write: Write, actor: Value, prov: &str) -> Result<String, String> {
    let core = w
        .core
        .as_mut()
        .ok_or("no core: a Given step must come first")?;
    core.ledger_mut()
        .write(write, actor, prov)
        .map(|written| written.object_id)
        .map_err(|e| format!("{e:?}"))
}

fn named(w: &World, name: &str) -> Result<String, String> {
    w.names
        .get(name)
        .cloned()
        .ok_or_else(|| format!("nothing called {name:?} was set up"))
}

/// Given a candidate decision "<statement>" waits for your review.
/// The candidate answers a confirmed question through a confirmed `answers`
/// link, so "never recalled" has something it could wrongly recall.
fn s10_candidate_waits(w: &mut World, text: &str) -> Result<(), String> {
    if !text.ends_with("waits for your review") {
        return Err(format!("unknown step: {text}"));
    }
    let statement = quoted(text)?.to_string();
    w.core = Some(CoreSut::new());
    let q = write(
        w,
        Write::QuestionRecorded {
            content: json!({"text": format!("Which choice for: {statement}?")}),
        },
        engine(),
        "engine",
    )?;
    write(
        w,
        Write::QuestionConfirmed { id: q.clone() },
        owner(),
        "human_explicit",
    )?;
    let d = write(
        w,
        Write::DecisionProposed {
            content: json!({"statement": statement}),
            origin: "assistant".into(),
        },
        engine(),
        "engine",
    )?;
    let l = write(
        w,
        Write::LinkProposed {
            link_type: LinkType::Answers,
            from: d.clone(),
            to: q.clone(),
            basis_quote: None,
        },
        engine(),
        "engine",
    )?;
    write(w, Write::LinkConfirmed { id: l }, owner(), "human_explicit")?;
    w.names.insert("candidate".into(), d);
    w.names.insert("question".into(), q);
    Ok(())
}

/// When you reject the candidate.
fn s10_reject(w: &mut World, _text: &str) -> Result<(), String> {
    let d = named(w, "candidate")?;
    write(
        w,
        Write::DecisionRejected { id: d },
        owner(),
        "human_explicit",
    )?;
    Ok(())
}

fn ledger(w: &World) -> Result<&phrone_core::ledger::Ledger, String> {
    Ok(w.core.as_ref().ok_or("no core")?.ledger())
}

/// Then it is never counted as evidence.
fn s10_never_evidence(w: &mut World, _text: &str) -> Result<(), String> {
    let d = named(w, "candidate")?;
    let l = ledger(w)?;
    let state = l
        .object(&d)
        .map(|o| o.state)
        .ok_or("the candidate is gone")?;
    if state != "Rejected" {
        return Err(format!("the candidate is {state}, not Rejected"));
    }
    if l.evidence().contains(&d) {
        return Err("a rejected candidate is counted as evidence".into());
    }
    Ok(())
}

/// And it is never recalled.
fn s10_never_recalled(w: &mut World, _text: &str) -> Result<(), String> {
    let d = named(w, "candidate")?;
    let q = named(w, "question")?;
    match ledger(w)?.recall(&q) {
        Some(x) if x == d => Err("a rejected candidate is recalled".into()),
        Some(x) => Err(format!("{q} recalls {x}, but nothing was confirmed")),
        None => Ok(()),
    }
}

// ---------------------------------------------------------------- S6, S7
// specs/C4 R21: only `Ledger` writes and the reads `objects()`, `flags()`,
// `recall()`. Names: decisions and questions by their scenario name ("D1",
// "Q"), facts as `fact:<text>`. Each decision a Then step finds flagged is
// noted in `World::log` as `flagged <id>`, for "no other decision is flagged".

/// The core, created by the first Given step that needs one.
fn ensure_core(w: &mut World) {
    if w.core.is_none() {
        w.core = Some(CoreSut::new());
    }
}

fn fact_key(text: &str) -> Result<String, String> {
    Ok(format!("fact:{}", quoted(text)?))
}

/// The first word of `rest` and what follows it.
fn word(rest: &str) -> Result<(&str, &str), String> {
    let rest = rest.trim_start();
    let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
    if end == 0 {
        return Err("a name is missing".into());
    }
    Ok((&rest[..end], rest[end..].trim_start()))
}

/// Propose and confirm a link of type `t` from `from` to `to`.
fn confirmed_link(w: &mut World, t: LinkType, from: &str, to: &str) -> Result<String, String> {
    let l = write(
        w,
        Write::LinkProposed {
            link_type: t,
            from: from.to_string(),
            to: to.to_string(),
            basis_quote: None,
        },
        engine(),
        "engine",
    )?;
    write(
        w,
        Write::LinkConfirmed { id: l.clone() },
        owner(),
        "human_explicit",
    )?;
    Ok(l)
}

/// A decision proposed by Phrone and confirmed by you, named `name`.
fn new_active_decision(w: &mut World, name: &str) -> Result<String, String> {
    let d = write(
        w,
        Write::DecisionProposed {
            content: json!({"statement": format!("decision {name}")}),
            origin: "assistant".into(),
        },
        engine(),
        "engine",
    )?;
    write(
        w,
        Write::DecisionConfirmed { id: d.clone() },
        owner(),
        "human_explicit",
    )?;
    w.names.insert(name.to_string(), d.clone());
    Ok(d)
}

/// Given fact "<text>" is active. / When fact "<text>" is revised.
fn c4_fact(w: &mut World, text: &str) -> Result<(), String> {
    let key = fact_key(text)?;
    if text.ends_with("is active") {
        ensure_core(w);
        let f = write(
            w,
            Write::FactRecorded {
                content: json!({"text": quoted(text)?}),
            },
            owner(),
            "human_explicit",
        )?;
        w.names.insert(key, f);
        Ok(())
    } else if text.ends_with("is revised") {
        let f = named(w, &key)?;
        write(
            w,
            Write::FactRevised {
                id: f,
                content: json!({"text": format!("{} (revised)", quoted(text)?)}),
            },
            owner(),
            "human_explicit",
        )?;
        Ok(())
    } else {
        Err(format!("unknown step: {text}"))
    }
}

/// Given active decision <D> assumes fact "<text>" (confirmed link).
/// And active decision <D> assumes decision <E> (confirmed link).
/// And active decision <D> is linked to decision <E> by follows only (confirmed link).
/// Given active decision <D> answers question <Q>.
fn c4_active_decision(w: &mut World, text: &str) -> Result<(), String> {
    let rest = text
        .strip_prefix("active decision")
        .ok_or_else(|| format!("unknown step: {text}"))?;
    let (name, rest) = word(rest)?;
    ensure_core(w);
    if let Some(r) = rest.strip_prefix("assumes fact") {
        let f = named(w, &fact_key(r)?)?;
        let d = new_active_decision(w, name)?;
        confirmed_link(w, LinkType::Assumes, &d, &f)?;
    } else if let Some(r) = rest.strip_prefix("assumes decision") {
        let (other, tail) = word(r)?;
        if tail != "(confirmed link)" {
            return Err(format!("unknown step: {text}"));
        }
        let e = named(w, other)?;
        let d = new_active_decision(w, name)?;
        confirmed_link(w, LinkType::Assumes, &d, &e)?;
    } else if let Some(r) = rest.strip_prefix("is linked to decision") {
        let (other, tail) = word(r)?;
        if tail != "by follows only (confirmed link)" {
            return Err(format!("unknown step: {text}"));
        }
        let e = named(w, other)?;
        let d = new_active_decision(w, name)?;
        confirmed_link(w, LinkType::Follows, &d, &e)?;
    } else if let Some(r) = rest.strip_prefix("answers question") {
        let (qname, tail) = word(r)?;
        if !tail.is_empty() {
            return Err(format!("unknown step: {text}"));
        }
        let q = write(
            w,
            Write::QuestionRecorded {
                content: json!({"text": format!("question {qname}")}),
            },
            engine(),
            "engine",
        )?;
        write(
            w,
            Write::QuestionConfirmed { id: q.clone() },
            owner(),
            "human_explicit",
        )?;
        w.names.insert(qname.to_string(), q.clone());
        let d = new_active_decision(w, name)?;
        confirmed_link(w, LinkType::Answers, &d, &q)?;
    } else {
        return Err(format!("unknown step: {text}"));
    }
    Ok(())
}

/// Whether decision `id` has a raised flag; fails if it is flagged but not
/// in Needs review, or the reverse (specs/C4 R15 last bullet).
fn is_flagged(w: &World, id: &str) -> Result<bool, String> {
    let l = ledger(w)?;
    let flagged = l.flags().iter().any(|f| f.decision == id);
    let state = l
        .objects()
        .into_iter()
        .find(|o| o.id == id)
        .map(|o| o.state)
        .ok_or_else(|| format!("{id} is not listed"))?;
    if flagged != (state == "NeedsReview") {
        return Err(format!("{id} is {state}, flagged: {flagged}"));
    }
    Ok(flagged)
}

/// Check that the decision named `name` is flagged and note it.
fn expect_flagged(w: &mut World, name: &str) -> Result<(), String> {
    let id = named(w, name)?;
    if !is_flagged(w, &id)? {
        return Err(format!("decision {name} is not flagged"));
    }
    w.log.push(format!("flagged {id}"));
    Ok(())
}

/// Then decisions <D> and <E> are flagged needs review.
fn c4_decisions_flagged(w: &mut World, text: &str) -> Result<(), String> {
    let names = text
        .strip_prefix("decisions ")
        .and_then(|r| r.strip_suffix(" are flagged needs review"))
        .ok_or_else(|| format!("unknown step: {text}"))?;
    for name in names.split(" and ") {
        expect_flagged(w, name.trim())?;
    }
    Ok(())
}

/// Then decision <D> is not flagged. / decision <D> is flagged needs review.
/// / decision <D> is kept as history. / When decision <D> supersedes
/// decision <E> as the answer to <Q>.
fn c4_decision(w: &mut World, text: &str) -> Result<(), String> {
    let rest = text
        .strip_prefix("decision")
        .ok_or_else(|| format!("unknown step: {text}"))?;
    let (name, rest) = word(rest)?;
    match rest {
        "is not flagged" => {
            let id = named(w, name)?;
            if is_flagged(w, &id)? {
                return Err(format!("decision {name} is flagged"));
            }
            Ok(())
        }
        "is flagged needs review" => expect_flagged(w, name),
        "is kept as history" => {
            let id = named(w, name)?;
            match ledger(w)?.objects().into_iter().find(|o| o.id == id) {
                Some(o) if o.state == "Superseded" => Ok(()),
                Some(o) => Err(format!("decision {name} is {}, not Superseded", o.state)),
                None => Err(format!("decision {name} is no longer listed")),
            }
        }
        _ => {
            // <D> supersedes decision <E> as the answer to <Q>
            let r = rest
                .strip_prefix("supersedes decision")
                .ok_or_else(|| format!("unknown step: {text}"))?;
            let (old, r) = word(r)?;
            let qname = r
                .strip_prefix("as the answer to ")
                .ok_or_else(|| format!("unknown step: {text}"))?
                .trim();
            let old = named(w, old)?;
            let q = named(w, qname)?;
            let d = new_active_decision(w, name)?;
            write(
                w,
                Write::DecisionSuperseded {
                    id: old,
                    by: d.clone(),
                },
                owner(),
                "human_explicit",
            )?;
            // C3 R7 refuses this link while the old answer is active.
            confirmed_link(w, LinkType::Answers, &d, &q)?;
            Ok(())
        }
    }
}

/// Then no other decision is flagged (than the ones the steps before found).
fn c4_no_other_flagged(w: &mut World, _text: &str) -> Result<(), String> {
    let others: Vec<String> = ledger(w)?
        .flags()
        .into_iter()
        .map(|f| f.decision)
        .filter(|d| !w.log.contains(&format!("flagged {d}")))
        .collect();
    if others.is_empty() {
        Ok(())
    } else {
        Err(format!("also flagged: {others:?}"))
    }
}

/// Then question <Q> is answered by decision <D>.
fn c4_question_answered_by(w: &mut World, text: &str) -> Result<(), String> {
    let rest = text
        .strip_prefix("question")
        .ok_or_else(|| format!("unknown step: {text}"))?;
    let (qname, rest) = word(rest)?;
    let dname = rest
        .strip_prefix("is answered by decision ")
        .ok_or_else(|| format!("unknown step: {text}"))?
        .trim();
    let q = named(w, qname)?;
    let d = named(w, dname)?;
    match ledger(w)?.recall(&q) {
        Some(x) if x == d => Ok(()),
        Some(x) => Err(format!("question {qname} is answered by {x}, not {dname}")),
        None => Err(format!("question {qname} has no active answer")),
    }
}

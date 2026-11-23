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

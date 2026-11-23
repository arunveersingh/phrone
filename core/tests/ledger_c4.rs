//! specs/C4 R1–R14 and Q4 (decision 049): the needs-review propagator in
//! the core. Formal model §6 (Flag(x), BFS backwards over confirmed
//! `assumes` links), §11 I7; decision 030 §4, 031 §5, 043, 046.
//!
//! Assumed API (specs/C4/design.md):
//! ```ignore
//! // phrone_core::objects
//! pub struct Flag { pub decision: String, pub cause: String, pub seq: u64, pub path: Vec<String> }
//! // phrone_core::ledger
//! impl Ledger { pub fn flags(&self) -> Vec<Flag>; }
//! ```
//! The type is not named here (only its fields), so a different module for
//! `Flag` does not break these tests.

mod common;
mod ledger_common;

use std::collections::BTreeSet;

use common::{actor, hex, raw, sha256};
use ledger_common::*;
use phrone_core::ledger::{Ledger, LedgerError, Write, Written};
use phrone_core::objects::{self, LinkType, ObjectKind};
use serde_json::{Value, json};

// ---------------------------------------------------------------- helpers

/// One flag as plain data: (decision, cause, seq, path).
type F = (String, String, u64, Vec<String>);

fn flags(l: &Ledger) -> Vec<F> {
    l.flags()
        .into_iter()
        .map(|f| (f.decision, f.cause, f.seq, f.path))
        .collect()
}

/// (decision, cause) of every raised flag.
fn keys(l: &Ledger) -> BTreeSet<(String, String)> {
    flags(l).into_iter().map(|(d, c, _, _)| (d, c)).collect()
}

/// Decisions with at least one flag.
fn flagged(l: &Ledger) -> BTreeSet<String> {
    flags(l).into_iter().map(|(d, _, _, _)| d).collect()
}

fn flags_of(l: &Ledger, d: &str) -> Vec<F> {
    flags(l).into_iter().filter(|f| f.0 == d).collect()
}

fn set(xs: &[&String]) -> BTreeSet<String> {
    xs.iter().map(|s| (*s).clone()).collect()
}

fn pair(d: &str, c: &str) -> (String, String) {
    (d.to_string(), c.to_string())
}

fn revise(fx: &mut Fx, f: &str) -> Written {
    let n = fx.count();
    fx.ok(
        Write::FactRevised {
            id: f.into(),
            content: text(&format!("rev-{n}")),
        },
        HUMAN,
    )
}

fn reconfirm(fx: &mut Fx, d: &str) -> Written {
    fx.ok(Write::DecisionReconfirmed { id: d.into() }, HUMAN)
}

/// `from` assumes `to`, link confirmed.
fn assumes(fx: &mut Fx, from: &str, to: &str) -> String {
    fx.confirmed_link(LinkType::Assumes, from, to)
}

/// An Active decision that assumes each of `on` (each confirmed before it).
fn dependent(fx: &mut Fx, on: &[&str]) -> String {
    let d = fx.active_decision();
    for x in on {
        assumes(fx, &d, x);
    }
    d
}

/// The #8 levels and #6 / #7 as writes on `id`; `by` is an Active partner.
fn leave(id: &str, how: &str, by: &str) -> Write {
    let id = id.to_string();
    match how {
        "superseded" => Write::DecisionSuperseded {
            id,
            by: by.to_string(),
        },
        "reversed" => Write::DecisionReversed { id },
        "excluded" => Write::DecisionExcluded { id },
        "retracted" => Write::DecisionRetracted { id },
        "forgotten" => Write::DecisionForgotten { id },
        _ => panic!("unknown step {how}"),
    }
}

const LEAVE: [&str; 5] = [
    "superseded",
    "reversed",
    "excluded",
    "retracted",
    "forgotten",
];

/// Every flagged decision is in Needs review and every decision in Needs
/// review has a flag (R15 last bullet, with R8 / Q3).
fn flagged_iff_needs_review(fx: &Fx) {
    let nr: BTreeSet<String> =
        fx.l.objects()
            .into_iter()
            .filter(|o| o.kind == ObjectKind::Decision && o.state == "NeedsReview")
            .map(|o| o.id)
            .collect();
    assert_eq!(flagged(&fx.l), nr, "flagged == Needs review");
}

// ---------------------------------------------------------------- R1

/// R1, R2 (S6 shape): a revised fact flags the decisions that assume it,
/// directly or through another decision; `follows` and unrelated decisions
/// are not flagged. Each flag names the cause and the change's seq.
#[test]
fn r1_fact_revised_flags_direct_and_transitive() {
    let mut fx = Fx::new();
    let f = fx.fact_current();
    let d1 = dependent(&mut fx, &[&f]);
    let d2 = dependent(&mut fx, &[&d1]);
    let d3 = fx.active_decision();
    fx.confirmed_link(LinkType::Follows, &d3, &d1);
    let d4 = fx.active_decision();
    assert!(fx.l.flags().is_empty(), "nothing changed yet");
    let count = fx.count();
    let w = revise(&mut fx, &f);
    assert_eq!(fx.count(), count + 1, "one event, no flag events (Q1 A)");
    assert_eq!(flagged(&fx.l), set(&[&d1, &d2]));
    for (d, c, seq, _) in flags(&fx.l) {
        assert_eq!(c, f, "cause of {d}");
        assert_eq!(seq, w.seq, "seq of the change for {d}");
    }
    for d in [&d3, &d4] {
        assert_eq!(fx.state(d), "Active", "{d} untouched");
    }
    flagged_iff_needs_review(&fx);
}

/// R1: a withdrawn fact (Fact #9) is a change.
#[test]
fn r1_fact_withdrawn_flags_dependents() {
    let mut fx = Fx::new();
    let f = fx.fact_current();
    let d1 = dependent(&mut fx, &[&f]);
    let d2 = dependent(&mut fx, &[&d1]);
    let w = fx.ok(Write::FactWithdrawn { id: f.clone() }, HUMAN);
    assert_eq!(keys(&fx.l), [pair(&d1, &f), pair(&d2, &f)].into());
    assert!(flags(&fx.l).iter().all(|x| x.2 == w.seq));
    flagged_iff_needs_review(&fx);
}

/// R1 / C3 §8b point 1: superseding or reversing a decision flags its
/// dependents through the links confirmed before the event, though those
/// links go to History in the same event.
#[test]
fn r1_flags_over_links_before_derivation_supersede() {
    for how in ["superseded", "reversed"] {
        let mut fx = Fx::new();
        let d1 = fx.active_decision();
        let d2 = fx.active_decision();
        let l = assumes(&mut fx, &d2, &d1);
        let by = fx.active_decision();
        let w = fx.ok(leave(&d1, how, &by), HUMAN);
        assert_eq!(fx.state(&d1), "Superseded", "{how}");
        assert_eq!(fx.state(&l), "History", "{how}: Link #4 in the same event");
        assert_eq!(
            flags(&fx.l),
            vec![(d2.clone(), d1.clone(), w.seq, vec![d2.clone(), d1.clone()])],
            "{how}"
        );
        assert_eq!(fx.state(&d2), "NeedsReview", "{how}");
        assert_eq!(fx.state(&by), "Active", "{how}: the partner is not flagged");
    }
}

/// R1: every #8 level on an active decision is a change; for a forget the
/// links go to Content gone in the same event, after the flags are raised.
#[test]
fn r1_flags_over_links_before_derivation_forget() {
    for how in ["excluded", "retracted", "forgotten"] {
        let mut fx = Fx::new();
        let d1 = fx.active_decision();
        let d2 = fx.active_decision();
        let l = assumes(&mut fx, &d2, &d1);
        let w = fx.ok(leave(&d1, how, ""), HUMAN);
        assert_eq!(fx.state(&d1), "Deleted", "{how}");
        if how == "forgotten" {
            assert_eq!(fx.state(&l), "ContentGone", "{how}: Link #5");
        }
        assert_eq!(
            flags(&fx.l),
            vec![(d2.clone(), d1.clone(), w.seq, vec![d2.clone(), d1.clone()])],
            "{how}"
        );
        assert_eq!(fx.state(&d2), "NeedsReview", "{how}");
    }
}

/// R1 / §1: only the listed steps are changes. Proposals, confirmations,
/// rejections and link steps flag nothing, nor does a link confirmed after
/// a change.
#[test]
fn r1_non_changes_flag_nothing() {
    let mut fx = Fx::new();
    let f = fx.fact_current();
    let d1 = dependent(&mut fx, &[&f]);
    let p = fx.fact_proposed();
    fx.ok(Write::FactConfirmed { id: p.clone() }, HUMAN);
    let d2 = fx.decision();
    let l = fx.link(LinkType::Assumes, &d2, &d1);
    fx.confirm_link(&l);
    fx.confirm_decision(&d2);
    let r = fx.decision();
    fx.ok(Write::DecisionRejected { id: r }, HUMAN);
    let q = fx.open_question();
    fx.confirmed_link(LinkType::Answers, &d1, &q);
    let x = fx.link(LinkType::Assumes, &d2, &f);
    fx.reject_link(&x);
    assert!(fx.l.flags().is_empty(), "{:?}", flags(&fx.l));
    // A dependent whose link is confirmed after the change is not flagged
    // by that change.
    revise(&mut fx, &p);
    let late = fx.active_decision();
    assumes(&mut fx, &late, &p);
    assert!(fx.l.flags().is_empty(), "{:?}", flags(&fx.l));
    assert_eq!(fx.state(&late), "Active");
}

// ---------------------------------------------------------------- R2

/// R2 / G7: `follows` never flags, in either direction.
#[test]
fn r2_follows_never_flags() {
    let mut fx = Fx::new();
    let f = fx.fact_current();
    let d1 = fx.active_decision();
    fx.confirmed_link(LinkType::Follows, &d1, &f);
    let d2 = fx.active_decision();
    fx.confirmed_link(LinkType::Follows, &d2, &d1);
    revise(&mut fx, &f);
    let by = fx.active_decision();
    fx.ok(leave(&d1, "superseded", &by), HUMAN);
    assert!(fx.l.flags().is_empty(), "{:?}", flags(&fx.l));
    assert_eq!(fx.state(&d2), "Active");
}

/// R2: a proposed, rejected, History or Content gone `assumes` link never
/// flags; positive control: the same shape with a confirmed link does.
#[test]
fn r2_proposed_rejected_history_contentgone_assumes_never_flag() {
    let mut fx = Fx::new();
    let f = fx.fact_current();
    let d_prop = fx.active_decision();
    fx.link(LinkType::Assumes, &d_prop, &f);
    let d_rej = fx.active_decision();
    let l = fx.link(LinkType::Assumes, &d_rej, &f);
    fx.reject_link(&l);
    // History: top assumes mid assumes f; mid superseded (links → History).
    let mid = dependent(&mut fx, &[&f]);
    let top = dependent(&mut fx, &[&mid]);
    // Content gone: top2 assumes mid2 assumes f; mid2 forgotten.
    let mid2 = dependent(&mut fx, &[&f]);
    let top2 = dependent(&mut fx, &[&mid2]);
    let by = fx.active_decision();
    fx.ok(leave(&mid, "superseded", &by), HUMAN);
    fx.ok(leave(&mid2, "forgotten", ""), HUMAN);
    // Clear what those changes raised.
    reconfirm(&mut fx, &top);
    reconfirm(&mut fx, &top2);
    assert!(fx.l.flags().is_empty(), "{:?}", flags(&fx.l));
    let control = dependent(&mut fx, &[&f]);
    revise(&mut fx, &f);
    assert_eq!(
        flagged(&fx.l),
        set(&[&control]),
        "only the confirmed assumes link flags"
    );
    for d in [&d_prop, &d_rej, &top, &top2, &by] {
        assert_eq!(fx.state(d), "Active", "{d}");
    }
}

/// R2: no link type other than `assumes` flags (supersedes, reverses,
/// follows into the changed decision), and links leave the changed object
/// in one direction only: what it assumes is not flagged.
#[test]
fn r2_other_link_types_never_flag() {
    let mut fx = Fx::new();
    let below = fx.active_decision();
    let f = fx.fact_current();
    let x = dependent(&mut fx, &[&below, &f]);
    let q = fx.open_question();
    fx.confirmed_link(LinkType::Answers, &x, &q);
    fx.confirmed_link(LinkType::Raises, &x, &q);
    let s = fx.active_decision();
    fx.confirmed_link(LinkType::Supersedes, &s, &x);
    let r = fx.active_decision();
    fx.confirmed_link(LinkType::Reverses, &r, &x);
    let fo = fx.active_decision();
    fx.confirmed_link(LinkType::Follows, &fo, &x);
    fx.ok(Write::DecisionReversed { id: x.clone() }, HUMAN);
    assert!(fx.l.flags().is_empty(), "{:?}", flags(&fx.l));
    for d in [&below, &s, &r, &fo] {
        assert_eq!(fx.state(d), "Active", "{d}");
    }
}

/// R2 consequence ([Y22.5]): an excluded or retracted decision keeps its
/// Confirmed links, so a change below it reaches the active decisions above
/// it; the deleted decision itself is not flagged.
#[test]
fn r2_path_through_excluded_decision_flags_active_above() {
    for how in ["excluded", "retracted"] {
        let mut fx = Fx::new();
        let f = fx.fact_current();
        let d1 = fx.active_decision();
        let l1 = assumes(&mut fx, &d1, &f);
        let d2 = fx.active_decision();
        let l2 = assumes(&mut fx, &d2, &d1);
        fx.ok(leave(&d1, how, ""), HUMAN);
        assert_eq!(fx.state(&l1), "Confirmed", "{how}: [Y22.5]");
        assert_eq!(fx.state(&l2), "Confirmed", "{how}: [Y22.5]");
        assert_eq!(keys(&fx.l), [pair(&d2, &d1)].into(), "{how}");
        // R9: d1 was f's only active decision, so f is Unused; Fact #5
        // starts only from Current, so the change below is a withdrawal
        // (Fact #9, a change from Unused).
        assert_eq!(fx.state(&f), "Unused", "{how}: R9");
        reconfirm(&mut fx, &d2);
        let w = fx.ok(Write::FactWithdrawn { id: f.clone() }, HUMAN);
        assert_eq!(fx.state(&f), "Withdrawn", "{how}");
        assert_eq!(
            flags(&fx.l),
            vec![(
                d2.clone(),
                f.clone(),
                w.seq,
                vec![d2.clone(), d1.clone(), f.clone()]
            )],
            "{how}"
        );
        assert_eq!(fx.state(&d1), "Deleted", "{how}");
        assert_eq!(fx.state(&d2), "NeedsReview", "{how}");
    }
}

// ---------------------------------------------------------------- R3

/// R3: a deep chain and a wide fan-in finish and flag exactly the expected
/// set (a linear BFS; counting visits through a hook is not allowed).
#[test]
fn r3_deep_chain_and_wide_fan_in() {
    const DEPTH: usize = 2000;
    const FAN: usize = 200;
    let mut fx = Fx::new();
    let f = fx.fact_current();
    let mut chain = Vec::with_capacity(DEPTH);
    let mut below = f.clone();
    for _ in 0..DEPTH {
        let d = dependent(&mut fx, &[&below]);
        chain.push(d.clone());
        below = d;
    }
    let g = fx.fact_current();
    let mut fan = Vec::with_capacity(FAN);
    for _ in 0..FAN {
        fan.push(dependent(&mut fx, &[&g]));
    }
    // Every fan decision is assumed by one top decision: it is reached FAN
    // times but flagged once.
    let ids: Vec<&str> = fan.iter().map(String::as_str).collect();
    let top = dependent(&mut fx, &ids);

    let started = std::time::Instant::now();
    revise(&mut fx, &f);
    let want: BTreeSet<String> = chain.iter().cloned().collect();
    assert_eq!(flagged(&fx.l), want);
    let deepest = flags_of(&fx.l, &chain[DEPTH - 1]);
    assert_eq!(deepest.len(), 1);
    assert_eq!(deepest[0].3.len(), DEPTH + 1, "path from the top to f");

    revise(&mut fx, &g);
    let mut want: BTreeSet<String> = want;
    want.extend(fan.iter().cloned());
    want.insert(top.clone());
    assert_eq!(flagged(&fx.l), want);
    assert_eq!(
        flags_of(&fx.l, &top).len(),
        1,
        "one flag per (decision, cause)"
    );
    eprintln!("r3: two propagations took {:?}", started.elapsed());
}

/// R3: the result does not depend on the order the links were created.
#[test]
fn r3_result_independent_of_link_order() {
    let build = |reverse: bool| {
        let mut fx = Fx::new();
        let f = fx.fact_current();
        let a = fx.active_decision();
        let b = fx.active_decision();
        let c = fx.active_decision();
        let mut links = vec![(a.clone(), f.clone()), (b.clone(), a.clone())];
        links.push((c.clone(), a.clone()));
        links.push((c.clone(), b.clone()));
        if reverse {
            links.reverse();
        }
        let ls: Vec<String> = links
            .iter()
            .map(|(x, y)| fx.link(LinkType::Assumes, x, y))
            .collect();
        for l in &ls {
            fx.confirm_link(l);
        }
        revise(&mut fx, &f);
        // Object ids may differ between the two builds only by the order of
        // the links; the decisions are created in the same order.
        let pos = |id: &str| {
            fx.l.objects()
                .iter()
                .position(|o| o.id == id)
                .expect("listed")
        };
        let got: BTreeSet<(usize, usize)> = keys(&fx.l)
            .into_iter()
            .map(|(d, c)| (pos(&d), pos(&c)))
            .collect();
        (got, [a, b, c].map(|x| pos(&x)), pos(&f))
    };
    let (one, ds, f) = build(false);
    let (two, _, _) = build(true);
    assert_eq!(one, two);
    assert_eq!(one, ds.iter().map(|d| (*d, f)).collect());
}

// ---------------------------------------------------------------- R4

/// R4: a second change of the same cause while its flag is raised keeps the
/// existing flag (no duplicate, seq of the first change).
#[test]
fn r4_same_cause_twice_one_flag() {
    let mut fx = Fx::new();
    let f = fx.fact_current();
    let d1 = dependent(&mut fx, &[&f]);
    let d2 = dependent(&mut fx, &[&d1, &f]);
    let first = revise(&mut fx, &f);
    let before = flags(&fx.l);
    assert_eq!(
        before.len(),
        2,
        "d2 reached twice, flagged once: {before:?}"
    );
    revise(&mut fx, &f);
    assert_eq!(flags(&fx.l), before, "kept, not duplicated");
    assert!(before.iter().all(|x| x.2 == first.seq));
    assert_eq!(keys(&fx.l), [pair(&d1, &f), pair(&d2, &f)].into());
    // After re-confirming, the same cause raises a new flag.
    reconfirm(&mut fx, &d1);
    let third = revise(&mut fx, &f);
    assert_eq!(flags_of(&fx.l, &d1)[0].2, third.seq);
}

/// R4: one decision may carry several flags with different causes.
#[test]
fn r4_two_causes_two_flags() {
    let mut fx = Fx::new();
    let f1 = fx.fact_current();
    let f2 = fx.fact_current();
    let d = dependent(&mut fx, &[&f1, &f2]);
    let a = revise(&mut fx, &f1);
    let b = fx.ok(Write::FactWithdrawn { id: f2.clone() }, HUMAN);
    assert_eq!(
        flags(&fx.l),
        vec![
            (d.clone(), f1.clone(), a.seq, vec![d.clone(), f1.clone()]),
            (d.clone(), f2.clone(), b.seq, vec![d.clone(), f2.clone()]),
        ]
    );
    flagged_iff_needs_review(&fx);
}

// ---------------------------------------------------------------- R5

/// R5, R12: the path runs from the flagged decision down to the cause, each
/// step a confirmed `assumes` link at the change; replay gives the same path.
/// The shortest path is the BFS path; with two of equal length, the one
/// through the earlier-created links is taken.
#[test]
fn r5_path_is_a_confirmed_chain_and_stable_on_replay() {
    let mut fx = Fx::new();
    let f = fx.fact_current();
    let a = dependent(&mut fx, &[&f]);
    let b = dependent(&mut fx, &[&f]);
    let long = dependent(&mut fx, &[&a]);
    // top: assumes `a` and `b` (a first), and `long` (a longer way to f).
    let top = dependent(&mut fx, &[&a, &b, &long]);
    let w = revise(&mut fx, &f);
    let got = flags_of(&fx.l, &top);
    assert_eq!(
        got,
        vec![(
            top.clone(),
            f.clone(),
            w.seq,
            vec![top.clone(), a.clone(), f.clone()]
        )]
    );
    // Every path is a chain of assumes links that are Confirmed now (and
    // were at the change: nothing changed since).
    let confirmed: BTreeSet<(String, String)> =
        fx.l.objects()
            .into_iter()
            .filter(|o| o.state == "Confirmed")
            .filter_map(|o| o.link)
            .filter(|(t, _, _)| *t == LinkType::Assumes)
            .map(|(_, x, y)| (x, y))
            .collect();
    for (d, c, _, path) in flags(&fx.l) {
        assert_eq!(path.first(), Some(&d));
        assert_eq!(path.last(), Some(&c));
        for w in path.windows(2) {
            assert!(
                confirmed.contains(&(w[0].clone(), w[1].clone())),
                "{d}: step {} → {} is not a confirmed assumes link",
                w[0],
                w[1]
            );
        }
    }
    let before = flags(&fx.l);
    let fx = fx.reopen();
    assert_eq!(
        flags(&fx.l),
        before,
        "replay gives the same flags and paths"
    );
}

// ---------------------------------------------------------------- R6

/// R6: Active → Needs review in the event that raises the flag; no event of
/// its own; the confirmation time stays; still evidence and still recalled
/// (§11).
#[test]
fn r6_active_to_needs_review_in_the_same_event() {
    let mut fx = Fx::new();
    let f = fx.fact_current();
    let q = fx.open_question();
    let d = dependent(&mut fx, &[&f]);
    fx.confirmed_link(LinkType::Answers, &d, &q);
    let t = fx.view(&d).confirmed_at;
    let count = fx.count();
    revise(&mut fx, &f);
    assert_eq!(fx.count(), count + 1);
    assert_eq!(fx.state(&d), "NeedsReview");
    assert_eq!(fx.view(&d).confirmed_at, t, "Decision #4 sets no time");
    assert!(fx.l.evidence().contains(&d), "§11: still evidence");
    assert_eq!(fx.l.recall(&q), Some(d.clone()), "§11: still recalled");
    assert_eq!(fx.state(&q), "Answered");
}

/// R6: a decision already in Needs review stays there and gains the flag.
#[test]
fn r6_needs_review_stays_and_gains_a_flag() {
    let mut fx = Fx::new();
    let f1 = fx.fact_current();
    let f2 = fx.fact_current();
    let d = dependent(&mut fx, &[&f1, &f2]);
    revise(&mut fx, &f1);
    assert_eq!(fx.state(&d), "NeedsReview");
    revise(&mut fx, &f2);
    assert_eq!(fx.state(&d), "NeedsReview");
    assert_eq!(keys(&fx.l), [pair(&d, &f1), pair(&d, &f2)].into());
}

/// R6: Decision #4 has no event kind; a stored event numbered #4 is refused
/// on replay, whatever kind it claims.
#[test]
fn r6_decision_4_is_not_an_event() {
    assert!(objects::event_kinds(ObjectKind::Decision, 4).is_empty());
    for kind in [
        "decision.reconfirmed",
        "decision.confirmed",
        "decision.needs_review",
    ] {
        let mut fx = Fx::new();
        let d = fx.active_decision();
        let (seq, r, _dir) = damaged(fx, |p| {
            craft(
                p,
                "evt_x1",
                kind,
                ENGINE,
                json!({"object_id": d, "transition": 4}),
            )
        });
        assert_refused_at(seq, r, kind);
    }
}

// ---------------------------------------------------------------- R7

/// R7: Decision #5 from Needs review, by you: back to Active, every flag of
/// that decision cleared; other decisions keep theirs.
#[test]
fn r7_reconfirm_from_needs_review_clears_all_flags() {
    let mut fx = Fx::new();
    let f1 = fx.fact_current();
    let f2 = fx.fact_current();
    let d = dependent(&mut fx, &[&f1, &f2]);
    let other = dependent(&mut fx, &[&f1]);
    revise(&mut fx, &f1);
    revise(&mut fx, &f2);
    assert_eq!(flags_of(&fx.l, &d).len(), 2);
    let count = fx.count();
    reconfirm(&mut fx, &d);
    assert_eq!(fx.count(), count + 1, "one event, decision.reconfirmed");
    let st = statement(&fx.l, count + 1);
    assert_eq!(
        st["predicate"]["header"]["kind"],
        json!("decision.reconfirmed")
    );
    assert_eq!(st["predicate"]["body"]["transition"], json!(5));
    assert_eq!(fx.state(&d), "Active");
    assert!(flags_of(&fx.l, &d).is_empty());
    assert_eq!(keys(&fx.l), [pair(&other, &f1)].into());
    flagged_iff_needs_review(&fx);
}

/// R7: refused from every other state, naming the state; refused from
/// Needs review unless the provenance is `human_explicit`.
#[test]
fn r7_reconfirm_refused_elsewhere_and_by_engine() {
    let mut fx = Fx::new();
    let f = fx.fact_current();
    let nr = dependent(&mut fx, &[&f]);
    revise(&mut fx, &f);
    for prov in [ENGINE, MINED, AUTO] {
        fx.refused(Write::DecisionReconfirmed { id: nr.clone() }, prov);
    }
    assert_eq!(fx.state(&nr), "NeedsReview");

    let proposed = fx.decision();
    let active = fx.active_decision();
    let rejected = fx.decision();
    fx.ok(
        Write::DecisionRejected {
            id: rejected.clone(),
        },
        HUMAN,
    );
    let sup = fx.active_decision();
    fx.ok(Write::DecisionReversed { id: sup.clone() }, HUMAN);
    let del = fx.active_decision();
    fx.ok(Write::DecisionExcluded { id: del.clone() }, HUMAN);
    for (id, state) in [
        (&proposed, "Proposed"),
        (&active, "Active"),
        (&rejected, "Rejected"),
        (&sup, "Superseded"),
        (&del, "Deleted"),
    ] {
        let msg = fx.refused(Write::DecisionReconfirmed { id: id.clone() }, HUMAN);
        assert!(msg.contains(state), "refusal names {state}: {msg}");
        assert!(!msg.contains("not built yet"), "C4 is built: {msg}");
    }
    // A fact is not a decision.
    fx.refused(Write::DecisionReconfirmed { id: f }, HUMAN);
}

/// R7: re-confirming is not a change (flags nothing) and keeps the
/// confirmation time (C3 R6).
#[test]
fn r7_reconfirm_flags_nothing_and_keeps_confirmed_at() {
    let mut fx = Fx::new();
    let f = fx.fact_current();
    let d1 = dependent(&mut fx, &[&f]);
    let d2 = dependent(&mut fx, &[&d1]);
    revise(&mut fx, &f);
    reconfirm(&mut fx, &d2);
    assert_eq!(fx.state(&d2), "Active");
    let t = fx.view(&d1).confirmed_at;
    assert!(t.is_some());
    reconfirm(&mut fx, &d1);
    assert_eq!(fx.view(&d1).confirmed_at, t);
    assert!(fx.l.flags().is_empty(), "{:?}", flags(&fx.l));
    assert_eq!(fx.state(&d2), "Active", "d2 not flagged by d1's #5");
}

// ---------------------------------------------------------------- R8

/// R8 (Q3 C): Decision #6, #7 and #8 on a flagged decision clear its flags
/// in the same event; its dependents are flagged by R1. Order: clear, then
/// propagate.
#[test]
fn r8_supersede_reverse_delete_clear_own_flags() {
    for how in LEAVE {
        let mut fx = Fx::new();
        let f = fx.fact_current();
        let d = dependent(&mut fx, &[&f]);
        let up = dependent(&mut fx, &[&d]);
        revise(&mut fx, &f);
        reconfirm(&mut fx, &up);
        assert_eq!(fx.state(&d), "NeedsReview", "{how}");
        let by = fx.active_decision();
        let w = fx.ok(leave(&d, how, &by), HUMAN);
        assert!(flags_of(&fx.l, &d).is_empty(), "{how}: own flags cleared");
        assert_eq!(
            flags(&fx.l),
            vec![(up.clone(), d.clone(), w.seq, vec![up.clone(), d.clone()])],
            "{how}: the dependent is flagged by the change"
        );
        flagged_iff_needs_review(&fx);
    }
}

/// R8: a flag is never cleared by Phrone or by a derived step: Phrone's own
/// writes and the derived steps they cause leave it in place.
#[test]
fn r8_flags_not_cleared_by_phrone() {
    let mut fx = Fx::new();
    let f = fx.fact_current();
    let q = fx.open_question();
    let d = dependent(&mut fx, &[&f]);
    revise(&mut fx, &f);
    let before = flags(&fx.l);
    fx.decision();
    fx.fact_proposed();
    let w = fx.wording();
    fx.confirmed_link(LinkType::SameAs, &w, &q); // Wording #2 derived
    fx.confirmed_link(LinkType::Answers, &d, &q); // Question #5 derived
    assert_eq!(fx.state(&q), "Answered");
    assert_eq!(flags(&fx.l), before);
    assert_eq!(fx.state(&d), "NeedsReview");
}

// ---------------------------------------------------------------- R9

/// R9 (Q2 B): a Current fact goes Unused only when its last active
/// dependent leaves, in that event; no event of its own.
#[test]
fn r9_fact_unused_only_after_last_dependent_leaves() {
    for how in LEAVE {
        let mut fx = Fx::new();
        let f = fx.fact_current();
        let d1 = dependent(&mut fx, &[&f]);
        let d2 = dependent(&mut fx, &[&f]);
        let by = fx.active_decision();
        fx.ok(leave(&d1, how, &by), HUMAN);
        assert_eq!(fx.state(&f), "Current", "{how}: d2 still rests on it");
        let count = fx.count();
        fx.ok(Write::DecisionReversed { id: d2.clone() }, HUMAN);
        assert_eq!(fx.state(&f), "Unused", "{how}: Fact #6");
        assert_eq!(fx.count(), count + 1, "{how}: no event for #6");
    }
}

/// R9 guard (T4b review note): Fact #6 never happens while an active
/// decision has a confirmed `assumes` link to the fact; Needs review counts
/// as active; a proposed link or a proposed decision does not.
#[test]
fn r9_never_unused_while_an_active_decision_assumes() {
    let mut fx = Fx::new();
    let f = fx.fact_current();
    let d = dependent(&mut fx, &[&f]);
    revise(&mut fx, &f);
    assert_eq!(fx.state(&d), "NeedsReview");
    assert_eq!(fx.state(&f), "Current", "Needs review is active");
    // Only a proposed link and a proposed decision besides d.
    let p = fx.active_decision();
    fx.link(LinkType::Assumes, &p, &f);
    let pd = fx.decision();
    fx.confirmed_link(LinkType::Assumes, &pd, &f);
    fx.ok(Write::DecisionReversed { id: d.clone() }, HUMAN);
    assert_eq!(
        fx.state(&f),
        "Unused",
        "a proposed link or decision is no active dependent"
    );
    // Fact #8 is refused while an active decision rests on it.
    let g = fx.fact_current();
    let e = dependent(&mut fx, &[&g]);
    fx.refused(Write::FactRemoved { id: g.clone() }, HUMAN);
    assert_eq!(fx.state(&e), "Active");
}

/// R9: an Unused fact goes Current as soon as an active decision has a
/// confirmed `assumes` link to it: a link confirmed, or a decision with such
/// a link confirmed.
#[test]
fn r9_unused_back_to_current() {
    let unused = |fx: &mut Fx| {
        let f = fx.fact_current();
        let d = dependent(fx, &[&f]);
        fx.ok(Write::DecisionReversed { id: d }, HUMAN);
        assert_eq!(fx.state(&f), "Unused");
        f
    };
    // A link confirmed.
    let mut fx = Fx::new();
    let f = unused(&mut fx);
    let t = fx.view(&f).confirmed_at;
    let d = fx.active_decision();
    let l = fx.link(LinkType::Assumes, &d, &f);
    assert_eq!(fx.state(&f), "Unused", "a proposed link is not enough");
    let count = fx.count();
    fx.confirm_link(&l);
    assert_eq!(fx.state(&f), "Current", "Fact #7");
    assert_eq!(fx.count(), count + 1, "no event for #7");
    assert_eq!(fx.view(&f).confirmed_at, t, "Fact #7 sets no time");
    // A decision confirmed.
    let mut fx = Fx::new();
    let f = unused(&mut fx);
    let d = fx.decision();
    fx.confirmed_link(LinkType::Assumes, &d, &f);
    assert_eq!(fx.state(&f), "Unused", "a proposed decision is not enough");
    fx.confirm_decision(&d);
    assert_eq!(fx.state(&f), "Current", "Fact #7");
    // And it can go Unused again.
    fx.ok(Write::DecisionReversed { id: d }, HUMAN);
    assert_eq!(fx.state(&f), "Unused");
}

/// R9 / Q2 B: a fact no decision has ever rested on stays Current (added by
/// hand, Fact #2, or confirmed before its decision, Fact #3), and can be
/// revised.
#[test]
fn r9_hand_added_fact_stays_current() {
    let mut fx = Fx::new();
    let lonely = fx.fact_current();
    let early = fx.fact_proposed();
    fx.ok(Write::FactConfirmed { id: early.clone() }, HUMAN);
    // A dependent proposed then rejected never rested on it.
    let d = fx.active_decision();
    let l = fx.link(LinkType::Assumes, &d, &early);
    fx.reject_link(&l);
    fx.ok(Write::DecisionReversed { id: d }, HUMAN);
    for f in [&lonely, &early] {
        assert_eq!(fx.state(f), "Current", "{f}");
        revise(&mut fx, f);
        assert_eq!(fx.state(f), "Current", "{f}: Fact #5 allowed");
        fx.refused(Write::FactRemoved { id: f.clone() }, HUMAN);
    }
}

/// R9 / T4b R4: Fact #6 and #7 are not changes. Here a decision rests on the
/// fact through an excluded decision (its links stay Confirmed, R2), so a
/// flag with the fact as cause would be possible; none is raised.
#[test]
fn r9_fact_6_7_flag_nothing() {
    let mut fx = Fx::new();
    let f = fx.fact_current();
    let d1 = dependent(&mut fx, &[&f]);
    let d2 = dependent(&mut fx, &[&d1]);
    fx.ok(Write::DecisionExcluded { id: d1.clone() }, HUMAN);
    assert_eq!(fx.state(&f), "Unused", "Fact #6: d1 was its only dependent");
    assert_eq!(keys(&fx.l), [pair(&d2, &d1)].into(), "d1's change only");
    reconfirm(&mut fx, &d2);
    let d3 = fx.active_decision();
    assumes(&mut fx, &d3, &f);
    assert_eq!(fx.state(&f), "Current", "Fact #7");
    assert!(fx.l.flags().is_empty(), "{:?}", flags(&fx.l));
    assert_eq!(fx.state(&d2), "Active");
}

/// R9: an Unused fact cannot be revised (Fact #5 starts from Current) but
/// can be withdrawn (#9), which is a change: it reaches an active decision
/// through an excluded one (R2).
#[test]
fn r9_unused_fact_withdrawn_is_a_change() {
    let mut fx = Fx::new();
    let f = fx.fact_current();
    let d1 = dependent(&mut fx, &[&f]);
    let d2 = dependent(&mut fx, &[&d1]);
    fx.ok(Write::DecisionExcluded { id: d1.clone() }, HUMAN);
    reconfirm(&mut fx, &d2);
    assert_eq!(fx.state(&f), "Unused");
    fx.refused(
        Write::FactRevised {
            id: f.clone(),
            content: text("x"),
        },
        HUMAN,
    );
    let w = fx.ok(Write::FactWithdrawn { id: f.clone() }, HUMAN);
    assert_eq!(fx.state(&f), "Withdrawn");
    assert_eq!(
        flags(&fx.l),
        vec![(d2.clone(), f.clone(), w.seq, vec![d2.clone(), d1, f])]
    );
}

// ---------------------------------------------------------------- R10

/// R10: Fact #8 from Unused only, by you: Unused → Withdrawn, one
/// `fact.removed` event, not a change.
#[test]
fn r10_fact_removed_from_unused_only() {
    let mut fx = Fx::new();
    let f = fx.fact_current();
    let d1 = dependent(&mut fx, &[&f]);
    let d2 = dependent(&mut fx, &[&d1]);
    fx.ok(Write::DecisionExcluded { id: d1 }, HUMAN);
    reconfirm(&mut fx, &d2);
    assert_eq!(fx.state(&f), "Unused");
    for prov in [ENGINE, MINED, AUTO] {
        fx.refused(Write::FactRemoved { id: f.clone() }, prov);
    }
    let count = fx.count();
    fx.ok(Write::FactRemoved { id: f.clone() }, HUMAN);
    assert_eq!(fx.count(), count + 1);
    let st = statement(&fx.l, count + 1);
    assert_eq!(st["predicate"]["header"]["kind"], json!("fact.removed"));
    assert_eq!(st["predicate"]["body"]["transition"], json!(8));
    assert_eq!(fx.state(&f), "Withdrawn");
    assert!(
        fx.l.flags().is_empty(),
        "not a change, though d2 rests on f through d1: {:?}",
        flags(&fx.l)
    );
    fx.refused(Write::FactRemoved { id: f.clone() }, HUMAN);

    // Refused from Proposed, Current (with and without dependents), Rejected.
    let p = fx.fact_proposed();
    let r = fx.fact_proposed();
    fx.ok(Write::FactRejected { id: r.clone() }, HUMAN);
    let c = fx.fact_current();
    let used = fx.fact_current();
    dependent(&mut fx, &[&used]);
    for (id, state) in [
        (&p, "Proposed"),
        (&c, "Current"),
        (&used, "Current"),
        (&r, "Rejected"),
    ] {
        let msg = fx.refused(Write::FactRemoved { id: id.clone() }, HUMAN);
        assert!(!msg.contains("not built yet"), "C4 is built: {msg}");
        assert_eq!(fx.state(id), state);
    }
}

// ---------------------------------------------------------------- R11

/// R11 (Q1 A): `review.flagged` and `review.cleared` stay unknown kinds to
/// the ledger: a stored one is refused on replay, naming it. (There is no
/// `Write` for them, so they cannot be written.)
#[test]
fn r11_review_kinds_refused_on_replay() {
    for kind in ["review.flagged", "review.cleared"] {
        let mut fx = Fx::new();
        let f = fx.fact_current();
        let d = dependent(&mut fx, &[&f]);
        revise(&mut fx, &f);
        let (seq, r, _dir) = damaged(fx, |p| {
            craft(
                p,
                "evt_x1",
                kind,
                ENGINE,
                json!({"object_id": d, "target_id": d, "cause_id": f, "path": [d, f], "transition": 1}),
            )
        });
        assert_refused_at(seq, r, kind);
    }
}

/// R11: Fact #6 and #7 have no event kind; a stored event numbered #6 or #7
/// is refused on replay.
#[test]
fn r11_fact_6_and_7_are_not_events() {
    for (n, kind) in [
        (6u8, "fact.removed"),
        (7, "fact.confirmed"),
        (6, "fact.unused"),
    ] {
        let mut fx = Fx::new();
        let f = fx.fact_current();
        let d = dependent(&mut fx, &[&f]);
        if n == 7 {
            fx.ok(Write::DecisionReversed { id: d }, HUMAN);
            assert_eq!(fx.state(&f), "Unused");
        }
        let (seq, r, _dir) = damaged(fx, |p| {
            craft(
                p,
                "evt_x1",
                kind,
                ENGINE,
                json!({"object_id": f, "transition": n}),
            )
        });
        assert_refused_at(seq, r, &format!("{kind} #{n}"));
    }
    assert!(objects::event_kinds(ObjectKind::Fact, 6).is_empty());
    assert!(objects::event_kinds(ObjectKind::Fact, 7).is_empty());
}

/// R11 / C3 R11: `decision.reconfirmed` and `fact.removed` stored on the
/// wrong state are refused on replay by the lifecycle rule; on the right
/// state they replay.
#[test]
fn r11_c4_events_checked_by_the_lifecycle_on_replay() {
    // decision.reconfirmed on Active: refused.
    let mut fx = Fx::new();
    let d = fx.active_decision();
    let (seq, r, _dir) = damaged(fx, |p| {
        craft(
            p,
            "evt_x1",
            "decision.reconfirmed",
            HUMAN,
            json!({"object_id": d, "transition": 5}),
        )
    });
    assert_refused_at(seq, r, "decision.reconfirmed on Active");
    // ... by engine on Needs review: refused (human gate).
    let mut fx = Fx::new();
    let f = fx.fact_current();
    let d = dependent(&mut fx, &[&f]);
    revise(&mut fx, &f);
    let (seq, r, _dir) = damaged(fx, |p| {
        craft(
            p,
            "evt_x1",
            "decision.reconfirmed",
            ENGINE,
            json!({"object_id": d, "transition": 5}),
        )
    });
    assert_refused_at(seq, r, "decision.reconfirmed by engine");
    // fact.removed on Current: refused.
    let mut fx = Fx::new();
    let f = fx.fact_current();
    let (seq, r, _dir) = damaged(fx, |p| {
        craft(
            p,
            "evt_x1",
            "fact.removed",
            HUMAN,
            json!({"object_id": f, "transition": 8}),
        )
    });
    assert_refused_at(seq, r, "fact.removed on Current");
    // On the right states they replay.
    let mut fx = Fx::new();
    let f = fx.fact_current();
    let d = dependent(&mut fx, &[&f]);
    revise(&mut fx, &f);
    let g = fx.fact_current();
    let e = dependent(&mut fx, &[&g]);
    fx.ok(Write::DecisionReversed { id: e }, HUMAN);
    let (_, r, _dir) = damaged(fx, |p| {
        craft(
            p,
            "evt_x1",
            "decision.reconfirmed",
            HUMAN,
            json!({"object_id": d, "transition": 5}),
        );
        craft(
            p,
            "evt_x2",
            "fact.removed",
            HUMAN,
            json!({"object_id": g, "transition": 8}),
        )
    });
    let l = r.unwrap_or_else(|e| panic!("valid C4 events must replay: {e:?}"));
    assert_eq!(l.object(&d).expect("d").state, "Active");
    assert_eq!(l.object(&g).expect("g").state, "Withdrawn");
    assert!(l.flags().is_empty());
}

// ---------------------------------------------------------------- R12, R13

/// A script that reaches every C4 state: flags with paths, Needs review,
/// Unused, a re-confirmation, a removal, a chain through an excluded
/// decision.
fn c4_script(fx: &mut Fx) {
    let f = fx.fact_current();
    let g = fx.fact_current();
    let d1 = dependent(fx, &[&f]);
    let d2 = dependent(fx, &[&d1, &g]);
    let d3 = dependent(fx, &[&d2]);
    revise(fx, &f);
    revise(fx, &g);
    reconfirm(fx, &d3);
    let h = fx.fact_current();
    let e = dependent(fx, &[&h]);
    fx.ok(Write::DecisionReversed { id: e }, HUMAN);
    fx.ok(Write::FactRemoved { id: h }, HUMAN);
    fx.ok(Write::DecisionExcluded { id: d1 }, HUMAN);
    let k = fx.fact_current();
    let e2 = dependent(fx, &[&k]);
    fx.ok(Write::DecisionRetracted { id: e2 }, HUMAN);
}

/// R12: `open` rebuilds flags, Needs review and Unused from the stored
/// events; appending and replaying agree.
#[test]
fn r12_replay_rebuilds_flags_and_states() {
    let mut fx = Fx::new();
    c4_script(&mut fx);
    let states: BTreeSet<&str> = fx.l.objects().iter().map(|o| o.state).collect();
    for s in ["NeedsReview", "Unused", "Withdrawn", "Deleted"] {
        assert!(states.contains(s), "the script reaches {s}: {states:?}");
    }
    assert!(!fx.l.flags().is_empty());
    let objs = fx.l.objects();
    let fl = flags(&fx.l);
    let digest = fx.l.state_digest();
    let fx = fx.reopen();
    assert_eq!(fx.l.objects(), objs);
    assert_eq!(flags(&fx.l), fl);
    assert_eq!(fx.l.state_digest(), digest);
    flagged_iff_needs_review(&fx);
}

/// R13: two ledgers fed the same events agree on flags and digest; two
/// ledgers whose objects and states agree but whose flags differ (another
/// cause) have different digests.
#[test]
fn r13_digest_covers_flags() {
    let mut a = Fx::new();
    let mut b = Fx::new();
    c4_script(&mut a);
    c4_script(&mut b);
    assert_eq!(flags(&a.l), flags(&b.l));
    assert_eq!(a.l.state_digest(), b.l.state_digest());

    let build = |first: bool| {
        let mut fx = Fx::new();
        let f1 = fx.fact_current();
        let f2 = fx.fact_current();
        let _d = dependent(&mut fx, &[&f1, &f2]);
        revise(&mut fx, if first { &f1 } else { &f2 });
        fx
    };
    let (x, y) = (build(true), build(false));
    assert_eq!(x.l.objects(), y.l.objects(), "same objects and states");
    assert_ne!(keys(&x.l), keys(&y.l));
    assert_ne!(
        x.l.state_digest(),
        y.l.state_digest(),
        "the digest covers the flags"
    );
}

// ---------------------------------------------------------------- R14

/// R14: `flags()` is ordered by the flagged decision's creation order, then
/// by the change seq; `objects()` shows Needs review and Unused as states.
#[test]
fn r14_flags_ordered_by_decision_then_seq() {
    let mut fx = Fx::new();
    let f1 = fx.fact_current();
    let f2 = fx.fact_current();
    let a = dependent(&mut fx, &[&f1, &f2]);
    let b = dependent(&mut fx, &[&f1, &f2]);
    let s2 = revise(&mut fx, &f2).seq;
    let s1 = revise(&mut fx, &f1).seq;
    let got: Vec<(String, String, u64)> = flags(&fx.l)
        .into_iter()
        .map(|(d, c, s, _)| (d, c, s))
        .collect();
    assert_eq!(
        got,
        vec![
            (a.clone(), f2.clone(), s2),
            (a.clone(), f1.clone(), s1),
            (b.clone(), f2.clone(), s2),
            (b.clone(), f1.clone(), s1),
        ]
    );
    let view = fx.l.objects().into_iter().find(|o| o.id == a).expect("a");
    assert_eq!(view.state, "NeedsReview");
    assert!(!view.in_use, "Needs review is not an in-use state");
}

// ---------------------------------------------------------------- Q4

/// Q4 A (decision 049 point 4): forgetting an already excluded or retracted
/// decision is not a change; it raises no new flag (the exclusion did).
#[test]
fn q4_forget_of_excluded_decision_flags_nothing() {
    for how in ["excluded", "retracted"] {
        let mut fx = Fx::new();
        let d1 = fx.active_decision();
        let d2 = dependent(&mut fx, &[&d1]);
        fx.ok(leave(&d1, how, ""), HUMAN);
        assert_eq!(keys(&fx.l), [pair(&d2, &d1)].into(), "{how}");
        reconfirm(&mut fx, &d2);
        fx.ok(Write::DecisionForgotten { id: d1.clone() }, HUMAN);
        assert_eq!(fx.state(&d1), "Deleted", "{how}");
        assert!(fx.l.flags().is_empty(), "{how}: {:?}", flags(&fx.l));
        assert_eq!(fx.state(&d2), "Active", "{how}");
    }
}

// ---------------------------------------------------------------- replay helpers
// (copied from ledger_replay.rs: a crafted, chain-valid event and a replay)

fn craft(path: &std::path::Path, event_id: &str, kind: &str, provenance: &str, body: Value) -> u64 {
    let conn = raw(path);
    let (last_seq, last_bytes): (i64, Vec<u8>) = conn
        .query_row(
            "SELECT seq, bytes FROM events ORDER BY seq DESC LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .expect("last row");
    let mut st: Value = serde_json::from_slice(&last_bytes).expect("json");
    let h = &mut st["predicate"]["header"];
    h["event_id"] = json!(event_id);
    h["kind"] = json!(kind);
    h["provenance"] = json!(provenance);
    h["actor"] = actor();
    h["prev"] = json!(hex(&sha256(&last_bytes)));
    h["payload_key_id"] = Value::Null;
    st["predicate"]["body"] = body;
    st["subject"][0]["name"] = json!(event_id);
    let digest = hex(&sha256(&phrone_core::jcs::canonical(&st["predicate"])));
    st["subject"][0]["digest"]["sha256"] = Value::String(digest);
    let bytes = phrone_core::jcs::canonical(&st);
    let seq = last_seq + 1;
    conn.execute(
        "INSERT INTO events (seq, event_id, bytes, hash) VALUES (?1, ?2, ?3, ?4)",
        rusqlite::params![seq, event_id, bytes, sha256(&bytes).to_vec()],
    )
    .expect("insert crafted");
    u64::try_from(seq).expect("seq")
}

/// Close `fx`, let `damage` write to the files, and replay. The temp dir is
/// returned so a ledger that replays can still be read.
fn damaged(
    fx: Fx,
    damage: impl FnOnce(&std::path::Path) -> u64,
) -> (u64, Result<Ledger, LedgerError>, tempfile::TempDir) {
    let (r, dir, path, _) = fx.try_reopen();
    let l = r.expect("the undamaged log replays");
    drop(l);
    let seq = damage(&path);
    let store = common::keyed_store(&path, "z");
    if let Err(e) = store.verify() {
        panic!(
            "crafted log must be chain-valid, broke at {}: {}",
            e.seq, e.reason
        );
    }
    (seq, Ledger::open(store), dir)
}

fn assert_refused_at(seq: u64, r: Result<Ledger, LedgerError>, what: &str) {
    match r {
        Err(LedgerError::Replay { seq: s, reason }) => {
            assert_eq!(
                s, seq,
                "{what}: replay must name the damaged event ({reason})"
            );
            assert!(!reason.is_empty(), "{what}: a reason is given");
        }
        Err(e) => panic!("{what}: expected LedgerError::Replay, got {e:?}"),
        Ok(_) => panic!("{what}: a damaged log was trusted"),
    }
}

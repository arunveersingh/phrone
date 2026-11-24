//! specs/C4d R1 (derivation settles within 2n + 1 passes), R2 (the cycle
//! search ends within n + 1 steps), R4 (nothing else changes: with correct
//! code no bound is reached) and R5 (the bounds are explicit and tested on
//! their own). Design §5 lists these tests.
//!
//! Assumed API (specs/C4d/design.md §1):
//! ```ignore
//! // phrone_core::bound
//! pub fn derive_passes(objects: usize) -> usize; // 2n + 1
//! pub fn search_steps(objects: usize) -> usize;  // n + 1
//! pub struct Budget { .. }
//! impl Budget {
//!     pub fn new(what: &'static str, limit: usize) -> Budget;
//!     // Ok `limit` times; after that
//!     // Err(format!("{what} within {limit} (C4d bound: a fault in the fold)"))
//!     pub fn spend(&mut self) -> Result<(), String>;
//! }
//! ```
//! The ledger tests (R2 / R4 and R1 / R4) drive `phrone_core::ledger` the
//! way the C3 and C4 tests do (`ledger_common::Fx`). The bound's error path
//! inside the fold is reached only by a fault, so it is proven by the
//! mutation run (R6), not here.

mod common;
mod ledger_common;

use ledger_common::*;
use phrone_core::bound::{self, Budget};
use phrone_core::ledger::Write;
use phrone_core::objects::{LinkType, ObjectKind};

/// The words every bound message carries (design §1).
const BOUND_MARK: &str = "C4d bound";

// ---------------------------------------------------------------- R1, R2, R5

/// R1, R5: `Fold::derive` may run 2n + 1 passes over n objects.
#[test]
fn r1_derive_passes_is_two_n_plus_one() {
    for (n, want) in [(0, 1), (1, 3), (5, 11), (1000, 2001)] {
        assert_eq!(bound::derive_passes(n), want, "derive_passes({n})");
    }
}

/// R2, R5: `Fold::reaches` may take n + 1 steps over n objects.
#[test]
fn r2_search_steps_is_n_plus_one() {
    for (n, want) in [(0, 1), (7, 8), (1000, 1001)] {
        assert_eq!(bound::search_steps(n), want, "search_steps({n})");
    }
}

/// R5: a budget with limit k allows exactly k spends; the next one is an
/// error naming `what` and k, and every later one stays an error.
#[test]
fn r5_budget_allows_exactly_the_limit() {
    for k in [1usize, 3] {
        let what = "test loop did not settle";
        let mut b = Budget::new(what, k);
        for i in 1..=k {
            assert_eq!(b.spend(), Ok(()), "k = {k}: spend {i} of {k}");
        }
        let e = b
            .spend()
            .expect_err(&format!("k = {k}: spend {} must be refused", k + 1));
        assert!(e.contains(what), "k = {k}: message names what: {e}");
        assert!(
            e.contains(&format!("within {k}")),
            "k = {k}: message names the limit: {e}"
        );
        assert!(e.contains(BOUND_MARK), "k = {k}: bound's message: {e}");
        for j in 0..3 {
            assert!(
                b.spend().is_err(),
                "k = {k}: a spend after the limit ({}) stays an error",
                k + 2 + j
            );
        }
    }
}

/// R5: a budget with limit 0 refuses the first spend.
#[test]
fn r5_budget_with_limit_zero_refuses_at_once() {
    let what = "zero loop did not end";
    let mut b = Budget::new(what, 0);
    let e = b.spend().expect_err("limit 0: the first spend is refused");
    assert!(e.contains(what), "{e}");
    assert!(e.contains("within 0"), "{e}");
    assert!(b.spend().is_err(), "limit 0: still refused");
}

// ---------------------------------------------------------------- R2, R4

/// The refusal must come from the C3 cycle check (C3 R5), not the bound.
fn assert_cycle_refusal(msg: &str, what: &str) {
    assert!(
        !msg.contains(BOUND_MARK) && !msg.contains("did not end"),
        "{what}: refused by the bound, not the cycle check: {msg}"
    );
    assert!(
        msg.to_lowercase().contains("cycle"),
        "{what}: the C3 cycle refusal: {msg}"
    );
}

/// R2, R4 (C3 R5, I2): over a `part_of` chain of 50 confirmed links the
/// link that would close the cycle is refused by the cycle check, and a
/// link that closes no cycle is accepted.
#[test]
fn r2_r4_part_of_cycle_check_on_a_long_chain() {
    let mut fx = Fx::new();
    let q: Vec<String> = (0..51).map(|_| fx.open_question()).collect();
    for i in 0..50 {
        fx.confirmed_link(LinkType::PartOf, &q[i], &q[i + 1]);
    }
    // Closing: the last question part of the first.
    let msg = fx.refused(
        Fx::link_write(LinkType::PartOf, &q[50], &q[0], None),
        ENGINE,
    );
    assert_cycle_refusal(&msg, "part_of q50 -> q0");
    // Closing from the middle as well.
    let msg = fx.refused(
        Fx::link_write(LinkType::PartOf, &q[30], &q[10], None),
        ENGINE,
    );
    assert_cycle_refusal(&msg, "part_of q30 -> q10");
    // Not closing: a shortcut along the chain, and a new top.
    fx.link(LinkType::PartOf, &q[0], &q[50]);
    let top = fx.open_question();
    let l = fx.link(LinkType::PartOf, &q[50], &top);
    fx.confirm_link(&l);
    assert_eq!(fx.state(&l), "Confirmed");
}

/// R2, R4 (C3 R5, I2): the same for `supersedes` over a chain of 50
/// confirmed links between active decisions (each target has one successor).
#[test]
fn r2_r4_supersedes_cycle_check_on_a_long_chain() {
    let mut fx = Fx::new();
    let d: Vec<String> = (0..51).map(|_| fx.active_decision()).collect();
    for i in 0..50 {
        // d[i + 1] supersedes d[i]: d[i]'s one successor.
        fx.confirmed_link(LinkType::Supersedes, &d[i + 1], &d[i]);
    }
    // Closing: the first supersedes the last (the last has no successor yet).
    let msg = fx.refused(
        Fx::link_write(LinkType::Supersedes, &d[0], &d[50], None),
        ENGINE,
    );
    assert_cycle_refusal(&msg, "supersedes d0 -> d50");
    // Not closing: the first supersedes a new decision.
    let other = fx.active_decision();
    let l = fx.link(LinkType::Supersedes, &d[0], &other);
    fx.confirm_link(&l);
    assert_eq!(fx.state(&l), "Confirmed");
    // And a new decision may supersede the last of the chain.
    let next = fx.active_decision();
    fx.link(LinkType::Supersedes, &next, &d[50]);
}

// ---------------------------------------------------------------- R1, R4

const FACTS: usize = 40;
const RAISED: usize = 10;
const DEPENDENTS: usize = 10;

/// A decision that assumes `FACTS` facts, answers one question, raises
/// `RAISED` more, and has `DEPENDENTS` decisions that assume it; all links
/// confirmed. Returns (fx, decision, facts, answered, raised, dependents,
/// links from the decision, links to it).
#[allow(clippy::type_complexity)]
fn big_decision() -> (
    Fx,
    String,
    Vec<String>,
    String,
    Vec<String>,
    Vec<String>,
    Vec<String>,
    Vec<String>,
) {
    let mut fx = Fx::new();
    let facts: Vec<String> = (0..FACTS).map(|_| fx.fact_current()).collect();
    let q = fx.open_question();
    let raised: Vec<String> = (0..RAISED).map(|_| fx.open_question()).collect();
    let d = fx.active_decision();
    let mut own = Vec::new();
    for f in &facts {
        own.push(fx.confirmed_link(LinkType::Assumes, &d, f));
    }
    own.push(fx.confirmed_link(LinkType::Answers, &d, &q));
    for r in &raised {
        own.push(fx.confirmed_link(LinkType::Raises, &d, r));
    }
    let mut deps = Vec::new();
    let mut incoming = Vec::new();
    for _ in 0..DEPENDENTS {
        let x = fx.active_decision();
        incoming.push(fx.confirmed_link(LinkType::Assumes, &x, &d));
        deps.push(x);
    }
    for f in &facts {
        assert_eq!(fx.state(f), "Current", "before: {f}");
    }
    assert_eq!(fx.state(&q), "Answered", "before: answered by {d}");
    (fx, d, facts, q, raised, deps, own, incoming)
}

/// R1, R4: one forget with many derived steps (Link #5 on every link of the
/// decision, Fact #6 on every fact, Question #6, flags on the dependents)
/// applies, ends in the states C3 / C4 give, and replays.
#[test]
fn r1_r4_forget_with_many_derived_steps() {
    let (mut fx, d, facts, q, raised, deps, own, incoming) = big_decision();
    let count = fx.count();
    fx.ok(Write::DecisionForgotten { id: d.clone() }, HUMAN);
    assert!(fx.count() > count, "the forget was stored");
    let check = |fx: &Fx| {
        assert_eq!(fx.state(&d), "Deleted");
        for l in own.iter().chain(&incoming) {
            assert_eq!(fx.state(l), "ContentGone", "Link #5: {l}");
        }
        for f in &facts {
            assert_eq!(fx.state(f), "Unused", "Fact #6: {f}");
        }
        assert_eq!(fx.state(&q), "Open", "Question #6");
        for r in &raised {
            assert_eq!(fx.state(r), "Open", "raised question {r}");
        }
        for x in &deps {
            assert_eq!(fx.state(x), "NeedsReview", "dependent {x}");
        }
    };
    check(&fx);
    let want = fx.l.objects();
    let fx = fx.reopen();
    assert_eq!(fx.l.objects(), want, "replay gives the same objects");
    check(&fx);
}

/// R1, R4: the same decision superseded: every link goes to History
/// (Link #4), every fact Unused, the question Open again, the dependents
/// flagged; and it replays.
#[test]
fn r1_r4_supersede_with_many_derived_steps() {
    let (mut fx, d, facts, q, _raised, deps, own, incoming) = big_decision();
    let by = fx.active_decision();
    fx.ok(
        Write::DecisionSuperseded {
            id: d.clone(),
            by: by.clone(),
        },
        HUMAN,
    );
    let check = |fx: &Fx| {
        assert_eq!(fx.state(&d), "Superseded");
        for l in own.iter().chain(&incoming) {
            assert_eq!(fx.state(l), "History", "Link #4: {l}");
        }
        for f in &facts {
            assert_eq!(fx.state(f), "Unused", "Fact #6: {f}");
        }
        assert_eq!(fx.state(&q), "Open", "Question #6");
        for x in &deps {
            assert_eq!(fx.state(x), "NeedsReview", "dependent {x}");
        }
        assert_eq!(fx.state(&by), "Active", "the partner is not flagged");
    };
    check(&fx);
    let want = fx.l.objects();
    let fx = fx.reopen();
    assert_eq!(fx.l.objects(), want, "replay gives the same objects");
    check(&fx);
    let decisions =
        fx.l.objects()
            .into_iter()
            .filter(|o| o.kind == ObjectKind::Decision)
            .count();
    assert_eq!(decisions, 1 + DEPENDENTS + 1, "d, dependents, partner");
}

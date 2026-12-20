//! specs/C4b R2–R4: flag paths stored as one parent map per propagation and
//! rebuilt on read. R1 (same answers from `Ledger::flags()`) is covered by
//! the existing C4 tests (`ledger_c4.rs`) and the model-based property tests;
//! `r1_diamond_path_is_first_bfs_path` below is only a spot check.
//!
//! Written by the test author from the spec only (specs/C4b requirements and
//! design, specs/C4 R4, R5, R7, R14), with `ledger_c4.rs` for helpers.
//!
//! Assumed API:
//! ```ignore
//! impl Ledger {
//!     pub fn flags(&self) -> Vec<Flag>;      // C4 R14, unchanged
//!     #[doc(hidden)]
//!     pub fn flag_storage(&self) -> usize;   // decision ids held to rebuild paths
//! }
//! ```
//! Assumptions:
//! - `flag_storage()` counts every id held in the parent maps (a key and its
//!   parent count as two ids), so one entry per reached decision is at most
//!   2 ids per decision; the design's own test target is "≤ 2n ids". A small
//!   constant (+2) allows for the cause being counted once per tree.
//! - Clearing a decision's flags: C4 R7, `decision.reconfirmed` by the owner
//!   clears every flag on that decision (it is not a change, flags nothing).
//! - A link to a decision goes to History when that decision is retracted
//!   (C3 §8b, C4 R1 tests), so a later BFS no longer takes it.

mod common;
mod ledger_common;

use ledger_common::*;
use phrone_core::ledger::{Ledger, Write, Written};
use phrone_core::objects::LinkType;

// ---------------------------------------------------------------- helpers

/// One flag as plain data: (decision, cause, seq, path).
type F = (String, String, u64, Vec<String>);

fn flags(l: &Ledger) -> Vec<F> {
    l.flags()
        .into_iter()
        .map(|f| (f.decision, f.cause, f.seq, f.path))
        .collect()
}

fn flags_of(l: &Ledger, d: &str) -> Vec<F> {
    flags(l).into_iter().filter(|f| f.0 == d).collect()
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

/// A chain of `n` decisions over `f`: chain[0] assumes f, chain[i] assumes
/// chain[i-1].
fn chain(fx: &mut Fx, f: &str, n: usize) -> Vec<String> {
    let mut out = Vec::with_capacity(n);
    let mut below = f.to_string();
    for _ in 0..n {
        let d = dependent(fx, &[&below]);
        out.push(d.clone());
        below = d;
    }
    out
}

// ---------------------------------------------------------------- R2

/// R2: one propagation down a chain of depth N stores O(N) ids (at most one
/// parent per reached decision), not about N²/2 as full paths do. The deepest
/// flag still reads back with its full path of N+1 ids (R1).
#[test]
fn r2_chain_propagation_stores_linear_ids() {
    const N: usize = 500;
    let mut fx = Fx::new();
    let f = fx.fact_current();
    let ch = chain(&mut fx, &f, N);
    let before = fx.l.flag_storage();
    revise(&mut fx, &f);
    assert_eq!(fx.l.flags().len(), N, "every chain decision flagged once");
    let after = fx.l.flag_storage();
    let grew = after.saturating_sub(before);
    assert!(
        grew <= 2 * N + 2,
        "one propagation over a chain of {N} stored {grew} ids; \
         R2 allows at most 2N+2 = {} (full paths would be about N²/2 = {})",
        2 * N + 2,
        N * N / 2
    );
    let deepest = flags_of(&fx.l, &ch[N - 1]);
    assert_eq!(deepest.len(), 1);
    assert_eq!(deepest[0].3.len(), N + 1, "path from the top down to f");
    assert_eq!(deepest[0].3.first(), Some(&ch[N - 1]));
    assert_eq!(deepest[0].3.last(), Some(&f));
}

// ---------------------------------------------------------------- R3

/// R3: once every flag raised by a change is cleared (C4 R7: the owner
/// re-confirms each flagged decision), nothing is kept for that change:
/// storage is back to its value before the change.
#[test]
fn r3_storage_dropped_when_every_flag_cleared() {
    const N: usize = 20;
    let mut fx = Fx::new();
    let f = fx.fact_current();
    let ch = chain(&mut fx, &f, N);
    let before = fx.l.flag_storage();
    revise(&mut fx, &f);
    assert_eq!(fx.l.flags().len(), N);
    assert!(
        fx.l.flag_storage() > before,
        "the change keeps something to rebuild its paths"
    );
    // Clear from the top so a partly cleared chain is also exercised.
    for (i, d) in ch.iter().enumerate().rev() {
        reconfirm(&mut fx, d);
        if i > 0 {
            assert!(
                fx.l.flag_storage() > before,
                "flags still raised by the change ({i} left) keep its map"
            );
            // The remaining flags still read back whole.
            let top = flags_of(&fx.l, &ch[i - 1]);
            assert_eq!(top.len(), 1);
            assert_eq!(top[0].3.len(), i + 1, "path of {} after clears", ch[i - 1]);
        }
    }
    assert!(fx.l.flags().is_empty());
    assert_eq!(
        fx.l.flag_storage(),
        before,
        "every flag of the change cleared: its parent map is dropped"
    );
}

/// R3: storage does not grow with history alone: many change-and-clear
/// rounds leave storage where it started.
#[test]
fn r3_repeated_change_and_clear_does_not_grow() {
    let mut fx = Fx::new();
    let f = fx.fact_current();
    let ch = chain(&mut fx, &f, 5);
    let before = fx.l.flag_storage();
    for _ in 0..10 {
        revise(&mut fx, &f);
        for d in &ch {
            reconfirm(&mut fx, d);
        }
        assert!(fx.l.flags().is_empty());
        assert_eq!(fx.l.flag_storage(), before);
    }
}

// ---------------------------------------------------------------- R4

/// R4: a flag kept under C4 R4 keeps the path of the change that raised it.
/// d assumes x (first) and y; both assume f. Change 1 (revise f) flags d via
/// x: [d, x, f]. Then x is retracted, so the link d → x goes to History; a
/// new BFS from f would reach d only via y: [d, y, f]. Change 2 (revise f
/// again) keeps d's flag (same decision and cause) with change 1's path and
/// seq.
#[test]
fn r4_kept_flag_keeps_path_of_its_change_after_links_change() {
    let mut fx = Fx::new();
    let f = fx.fact_current();
    let x = dependent(&mut fx, &[&f]);
    let y = dependent(&mut fx, &[&f]);
    let d = dependent(&mut fx, &[&x, &y]);
    let first = revise(&mut fx, &f);
    let want = (
        d.clone(),
        f.clone(),
        first.seq,
        vec![d.clone(), x.clone(), f.clone()],
    );
    assert!(flags_of(&fx.l, &d).contains(&want), "change 1 path via x");

    // x leaves: the link d → x is no longer confirmed. d gains a flag with
    // cause x (a change); its flag with cause f stays.
    fx.ok(Write::DecisionRetracted { id: x.clone() }, HUMAN);
    // Clear y's flag so change 2 re-flags y over the link y → f and the BFS
    // reaches d via y alone.
    reconfirm(&mut fx, &y);
    let second = revise(&mut fx, &f);
    assert_eq!(
        flags_of(&fx.l, &y),
        vec![(y.clone(), f.clone(), second.seq, vec![y.clone(), f.clone()])],
        "change 2 reached y (so a BFS path [d, y, f] exists)"
    );
    let of_f: Vec<F> = flags_of(&fx.l, &d)
        .into_iter()
        .filter(|g| g.1 == f)
        .collect();
    assert_eq!(of_f, vec![want], "d keeps change 1's path and seq");
}

/// R4 variant: after change 1 the owner adds a shorter confirmed link
/// d → f, so a new BFS would give [d, f]; the kept flag keeps [d, x, f].
#[test]
fn r4_kept_flag_keeps_path_after_shorter_link_added() {
    let mut fx = Fx::new();
    let f = fx.fact_current();
    let x = dependent(&mut fx, &[&f]);
    let d = dependent(&mut fx, &[&x]);
    let first = revise(&mut fx, &f);
    let want = (
        d.clone(),
        f.clone(),
        first.seq,
        vec![d.clone(), x.clone(), f.clone()],
    );
    assert_eq!(flags_of(&fx.l, &d), vec![want.clone()]);
    assumes(&mut fx, &d, &f);
    revise(&mut fx, &f);
    assert_eq!(flags_of(&fx.l, &d), vec![want], "kept with change 1's path");
}

// ---------------------------------------------------------------- R1

/// R1 spot check (C4 R5): with two equal paths, the path is the first the BFS
/// finds: nodes in queue order, at each node its links in creation order.
/// a and b both assume f, but b's link to f is created first, so b is queued
/// before a; top's link to a is created before its link to b, yet top is
/// reached first while b is processed: [top, b, f].
#[test]
fn r1_diamond_path_is_first_bfs_path() {
    let mut fx = Fx::new();
    let f = fx.fact_current();
    let a = fx.active_decision();
    let b = fx.active_decision();
    assumes(&mut fx, &b, &f);
    assumes(&mut fx, &a, &f);
    let top = dependent(&mut fx, &[&a, &b]);
    let w = revise(&mut fx, &f);
    assert_eq!(
        flags_of(&fx.l, &top),
        vec![(
            top.clone(),
            f.clone(),
            w.seq,
            vec![top.clone(), b.clone(), f.clone()]
        )]
    );
    assert_eq!(
        flags(&fx.l),
        vec![
            (a.clone(), f.clone(), w.seq, vec![a.clone(), f.clone()]),
            (b.clone(), f.clone(), w.seq, vec![b.clone(), f.clone()]),
            (
                top.clone(),
                f.clone(),
                w.seq,
                vec![top.clone(), b.clone(), f.clone()]
            ),
        ],
        "ordered by decision creation (C4 R14)"
    );
}

// ---------------------------------------------------------------- review (C4b independent review; regression test written before the fix)

/// Review L1 (R2 tightened): a change stores parent links only for the
/// decisions on its new flags' paths, not for every decision the search
/// reached. f has N flagged dependents; one new dependent is added and f
/// changes again: the N keep their flags (C4 R4), one flag is raised, and
/// only its one link is stored (before the fix: N + 1).
#[test]
fn review_l1_change_stores_only_the_new_flags_links() {
    const N: usize = 50;
    let mut fx = Fx::new();
    let f = fx.fact_current();
    let old: Vec<String> = (0..N).map(|_| dependent(&mut fx, &[&f])).collect();
    revise(&mut fx, &f);
    assert_eq!(flags(&fx.l).len(), N);
    let before = fx.l.flag_storage();
    let new = dependent(&mut fx, &[&f]);
    revise(&mut fx, &f);
    let after = fx.l.flag_storage();
    assert_eq!(flags(&fx.l).len(), N + 1, "the N keep their flags, one new");
    assert_eq!(flags_of(&fx.l, &new)[0].3, vec![new.clone(), f.clone()]);
    assert!(
        after - before <= 1,
        "one new flag stored {} links (N = {N})",
        after - before
    );
    for d in &old {
        assert_eq!(flags_of(&fx.l, d)[0].3, vec![d.clone(), f.clone()]);
    }
}

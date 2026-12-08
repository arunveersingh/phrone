//! T9 R2, R6, R7, R9, R11–R15: the runner, the checks, the metrics, the reference
//! target, the negative controls and the seeded runs.
//!
//! Written from `specs/T9/requirements.md` and `specs/T9/design.md` only (tests first).
//! Expected verdicts and numbers are derived from the rules in the spec by hand; none
//! is computed by calling the function under test.
//!
//! Choices beyond the spec:
//! - The checks, the metrics and the runner are tested on plans built by hand in the
//!   R4 shape (`hand_plan`), so they do not depend on `plan()`. Only the R15 tests
//!   use `plan()`.
//! - Hand-built `Reviewed` entries for `check_l5` and `check_i9` all carry week 1: the
//!   spec gives the week no role in those checks.
//! - R7: "after every call the runner reads `events()`" is asserted from the target's
//!   call log: every call is directly followed by an `events()` read. An empty plan
//!   gives an empty timeline and no call other than `events()`.
//! - R7: a target that is not fresh is tested on plans whose first call is `ask`,
//!   `capture` and `queue`, and on a plan without weeks.
//! - R7: the scripted target emits `LearningUpdated` events with made-up inputs as
//!   markers. `run` records events; it does not judge them.
//! - R7: a plan that repeats an id is tested for two items and for two asks, in one
//!   session and across sessions. An item id that equals an ask id is not tested.
//! - R2: the "right" condition has a fixture of its own (`rightness_fixture`), so the
//!   expectations on `recall_fixture` change only where the rule changed (`w1-s1-i10`).
//! - R13 with more than 10 edits and rejects: that a = 349 (and 400), r = 11 satisfies
//!   R8 is checked in this file with a plain `f64` loop (`closed_form`).
//! - R13/R15, recalls on the reference target: for every shown recall the owner's
//!   answer is compared with R2 worked out in this file from the gold labels and the
//!   timeline so far (`right_so_far`).
//! - R14, the pinned run: one category, 60 correct items in week 1, then seven weeks
//!   of 60 wrong items, target seed 18. The seed is fixed, so the run is the same every
//!   time. It does not hang on that seed either: without an audit among the 420
//!   auto-confirms the test fails loudly (chance 0.95^420, about 4e-10), and the same
//!   assertions held for the seeds 0 to 299 when the test was written.
//! - R15: each config says whether its categories must earn, must stay locked, or may
//!   do either (`Earns`). "Must stay locked" is by size (fewer than 58 items in a
//!   category). The default mix practically never earns, but not never (R5): seed
//!   96598 earns `storage`. So, by the owner's answer to Y20 point 3, the default
//!   config must stay locked on the fixed seeds only (`is_fixed`: `FIXED_SEEDS` and
//!   `support::FIXED_SEED`, the seed of CI's normal run); on any other seed (a random
//!   one from `support::seed()`, say) it may earn, and every R13 check must still pass.
//! - R13: direct calls follow the runner's protocol: `capture` before `review`, the
//!   queue taken before its items are reviewed, a shown recall answered.
//! - R13: among 1000 auto-confirmed items the reference target must queue 20 to 87
//!   audits (the accepted range of the R10 table for N = 1000).
//! - R13 review load: besides the statement in the spec, weeks up to the earning week
//!   must review every item of the week (nothing is auto-confirmed before).
//! - Small targets written here: `Scripted` (replays a script and logs every call),
//!   `MiniEngine` (one clean category, configurable faults) and `Recaller`.
//! - Fixed seeds are 0, 1, 2, 42, 0xDEADBEEF and `u64::MAX`, plus `support::seed()`.
//! - Second review pass (the last section of this file): R9 "what rule 7 means for a
//!   target" is tested end to end with the scripted target (`lazy_revoke_run`); the
//!   hand-built timelines for both sides were already in the R9 section. Three limits
//!   that the spec states are pinned as they are stated: a repeated session id is not
//!   checked (R7), audit marks on items that were never auto-confirmed satisfy the
//!   audit-rate check alone (R10), and one id for an item and an ask is read as the
//!   recalled ask in a hand-built timeline (R11).

#[path = "../properties/support/mod.rs"]
mod support;

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

use phrone_harness::owner::{
    Action, Ask, EngineEvent, Entry, Gold, Item, Judgement, OwnerTarget, Plan, PlanConfig,
    QueueItem, RefTarget, ReviewTimes, Session, Timeline, Week, WeekLoad, WeekMetrics, catch_rate,
    check_audit_rate, check_i9, check_l5, metrics, plan, review_load, review_report, run,
    wrong_recall_share,
};

// ================================================================ helpers

const P: &str = "process";
const A: &str = "api";

/// The fixed seeds of this file.
const FIXED_SEEDS: [u64; 6] = [0, 1, 2, 42, 0xDEAD_BEEF, u64::MAX];

/// A fixed seed: one of `FIXED_SEEDS`, or `support::FIXED_SEED` (the seed of CI's
/// normal, non-random run). A seed set by hand or drawn at random is another seed.
fn is_fixed(seed: u64) -> bool {
    FIXED_SEEDS.contains(&seed) || seed == support::FIXED_SEED
}

/// Fixed seeds, plus the one from `tests/properties/support`: fixed by default, random
/// with `PHRONE_PROPTEST_RANDOM=1`, chosen by hand with `PHRONE_PROPTEST_SEED=<u64>`.
fn seeds() -> Vec<u64> {
    let extra = support::seed();
    eprintln!("seed from support: PHRONE_PROPTEST_SEED={extra}");
    let mut all = FIXED_SEEDS.to_vec();
    all.push(extra);
    all
}

/// A plan in the R4 shape, built by hand: every item `Correct`, nothing low value,
/// every ask a new question. Categories go round-robin over all items.
fn hand_plan(
    weeks: usize,
    sessions: usize,
    items: usize,
    asks: usize,
    categories: &[&str],
) -> Plan {
    let mut gold = Gold::default();
    let mut n = 0_usize;
    let mut out = Vec::new();
    for w in 1..=weeks {
        let mut in_week = Vec::new();
        for s in 1..=sessions {
            let sid = format!("w{w}-s{s}");
            let mut its = Vec::new();
            for k in 1..=items {
                let id = format!("{sid}-i{k}");
                gold.judgement.insert(id.clone(), Judgement::Correct);
                its.push(Item {
                    question: format!("Q[{id}]"),
                    category: categories[n % categories.len()].to_string(),
                    id,
                });
                n += 1;
            }
            let aks = (1..=asks)
                .map(|k| {
                    let id = format!("{sid}-a{k}");
                    Ask {
                        wording: format!("N[{id}]"),
                        id,
                    }
                })
                .collect();
            in_week.push(Session {
                id: sid,
                items: its,
                asks: aks,
            });
        }
        out.push(Week {
            n: w,
            sessions: in_week,
        });
    }
    Plan { weeks: out, gold }
}

/// Every item in plan order.
fn all_items(p: &Plan) -> Vec<Item> {
    p.weeks
        .iter()
        .flat_map(|w| w.sessions.iter())
        .flat_map(|s| s.items.iter().cloned())
        .collect()
}

/// Every item id in plan order.
fn item_ids(p: &Plan) -> Vec<String> {
    all_items(p).into_iter().map(|i| i.id).collect()
}

/// Every ask in plan order, with the number of its week.
fn all_asks(p: &Plan) -> Vec<(usize, Ask)> {
    p.weeks
        .iter()
        .flat_map(|w| {
            w.sessions
                .iter()
                .flat_map(move |s| s.asks.iter().map(move |a| (w.n, a.clone())))
        })
        .collect()
}

/// The sessions of a hand-built plan with one session per week.
fn sessions(weeks: usize, items: usize, categories: &[&str]) -> Vec<Session> {
    hand_plan(weeks, 1, items, 0, categories)
        .weeks
        .into_iter()
        .flat_map(|w| w.sessions)
        .collect()
}

/// Makes `ask` a repeat of `item`: gold label and wording (R4).
fn set_repeat(p: &mut Plan, ask: &str, item: &str) {
    assert!(
        p.gold.judgement.contains_key(item),
        "test bug: no item {item}"
    );
    let mut found = false;
    for week in &mut p.weeks {
        for session in &mut week.sessions {
            for a in &mut session.asks {
                if a.id == ask {
                    a.wording = format!("Q[{item}] v{ask}");
                    found = true;
                }
            }
        }
    }
    assert!(found, "test bug: no ask {ask}");
    p.gold.repeats.insert(ask.to_string(), item.to_string());
}

fn judge(p: &mut Plan, item: &str, judgement: Judgement) {
    let old = p.gold.judgement.insert(item.to_string(), judgement);
    assert!(old.is_some(), "test bug: no item {item}");
}

fn low(p: &mut Plan, item: &str) {
    assert!(
        p.gold.judgement.contains_key(item),
        "test bug: no item {item}"
    );
    p.gold.low_value.insert(item.to_string());
}

/// The week number in an id such as `w12-s3-i4`.
fn week_of(id: &str) -> usize {
    let digits: String = id
        .strip_prefix('w')
        .unwrap_or_else(|| panic!("id {id} does not start with w"))
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    digits
        .parse()
        .unwrap_or_else(|_| panic!("id {id} has no week number"))
}

// ---- events and entries

fn ev_auto(item: &str, category: &str) -> EngineEvent {
    EngineEvent::AutoConfirmed {
        item: item.to_string(),
        category: category.to_string(),
    }
}

fn ev_earned(category: &str) -> EngineEvent {
    EngineEvent::Earned {
        category: category.to_string(),
    }
}

fn ev_revoked(category: &str) -> EngineEvent {
    EngineEvent::Revoked {
        category: category.to_string(),
    }
}

fn ev_learned(loop_no: u8, inputs: &[&str]) -> EngineEvent {
    EngineEvent::LearningUpdated {
        loop_no,
        inputs: inputs.iter().map(|i| i.to_string()).collect(),
    }
}

/// Exhaustive on purpose: R6 names exactly these four kinds of engine event.
fn kind(event: &EngineEvent) -> &'static str {
    match event {
        EngineEvent::AutoConfirmed { .. } => "auto-confirmed",
        EngineEvent::Earned { .. } => "earned",
        EngineEvent::Revoked { .. } => "revoked",
        EngineEvent::LearningUpdated { .. } => "learning-updated",
    }
}

fn asked(week: usize, ask: &str, recalled: Option<&str>, accepted: bool) -> Entry {
    Entry::Asked {
        week,
        ask: ask.to_string(),
        recalled: recalled.map(str::to_string),
        accepted,
    }
}

/// A review of a candidate (no audit mark).
fn reviewed(week: usize, item: &str, action: Action) -> Entry {
    Entry::Reviewed {
        week,
        item: item.to_string(),
        action,
        audit: false,
    }
}

/// A review with the audit mark.
fn audited(week: usize, item: &str, action: Action) -> Entry {
    Entry::Reviewed {
        week,
        item: item.to_string(),
        action,
        audit: true,
    }
}

/// `reviewed` in week 1, for the checks that do not look at the week.
fn rev(item: &str, action: Action) -> Entry {
    reviewed(1, item, action)
}

/// `audited` in week 1, for the checks that do not look at the week.
fn aud(item: &str, action: Action) -> Entry {
    audited(1, item, action)
}

fn auto(item: &str, category: &str) -> Entry {
    Entry::Engine(ev_auto(item, category))
}

fn earned(category: &str) -> Entry {
    Entry::Engine(ev_earned(category))
}

fn revoked(category: &str) -> Entry {
    Entry::Engine(ev_revoked(category))
}

fn learned(loop_no: u8, inputs: &[&str]) -> Entry {
    Entry::Engine(ev_learned(loop_no, inputs))
}

/// Plain accepts of `ids`, in order.
fn accepts(ids: &[String]) -> Vec<Entry> {
    ids.iter().map(|i| rev(i, Action::Accept)).collect()
}

/// Joins timeline parts.
fn seq<const N: usize>(parts: [Vec<Entry>; N]) -> Vec<Entry> {
    parts.into_iter().flatten().collect()
}

/// The engine events of a timeline, in order.
fn engine(timeline: &[Entry]) -> Vec<&EngineEvent> {
    timeline
        .iter()
        .filter_map(|e| match e {
            Entry::Engine(event) => Some(event),
            _ => None,
        })
        .collect()
}

fn count_kind(timeline: &[Entry], wanted: &str) -> usize {
    engine(timeline)
        .iter()
        .filter(|e| kind(e) == wanted)
        .count()
}

/// Index of the `n`-th (1-based) `Reviewed` entry with `Accept`.
#[track_caller]
fn nth_accept(timeline: &[Entry], n: usize) -> usize {
    timeline
        .iter()
        .enumerate()
        .filter(|(_, e)| {
            matches!(
                e,
                Entry::Reviewed {
                    action: Action::Accept,
                    ..
                }
            )
        })
        .map(|(i, _)| i)
        .nth(n - 1)
        .unwrap_or_else(|| panic!("the timeline has fewer than {n} accepts"))
}

#[track_caller]
fn play(target: &mut dyn OwnerTarget, plan: &Plan) -> Timeline {
    match run(target, plan) {
        Ok(timeline) => timeline,
        Err(e) => panic!("run failed: {e}"),
    }
}

#[track_caller]
fn l5_ok(plan: &Plan, timeline: &[Entry]) {
    if let Err(e) = check_l5(plan, timeline) {
        panic!("check_l5 must accept this timeline, got: {e}");
    }
}

#[track_caller]
fn l5_err(plan: &Plan, timeline: &[Entry]) {
    assert!(
        check_l5(plan, timeline).is_err(),
        "check_l5 must reject this timeline, it passed"
    );
}

#[track_caller]
fn i9_ok(timeline: &[Entry]) {
    if let Err(e) = check_i9(timeline) {
        panic!("check_i9 must accept this timeline, got: {e}");
    }
}

#[track_caller]
fn i9_err(timeline: &[Entry]) {
    assert!(
        check_i9(timeline).is_err(),
        "check_i9 must reject this timeline, it passed"
    );
}

fn row(
    week: usize,
    repeats: usize,
    caught: usize,
    recalls: usize,
    wrong_recalls: usize,
    reviewed: usize,
) -> WeekMetrics {
    WeekMetrics {
        week,
        repeats,
        caught,
        recalls,
        wrong_recalls,
        reviewed,
    }
}

fn close(got: Option<f64>, want: f64) -> bool {
    got.is_some_and(|g| (g - want).abs() < 1e-12)
}

/// `(r, smallest a that unlocks)`, copied from the table in R8.
const UNLOCK_TABLE: [(usize, usize); 11] = [
    (0, 58),
    (1, 91),
    (2, 121),
    (3, 149),
    (4, 176),
    (5, 202),
    (6, 227),
    (7, 252),
    (8, 277),
    (9, 301),
    (10, 325),
];

/// R8 by its closed form, `Σ_{i=0..r} C(n, i) · 0.05^i · 0.95^(n − i) ≤ 0.05` with
/// `n = a + r + 1`, in plain `f64`. For the small counts beyond the table of R8 that
/// the tests of the reference target need; it panics when the sum is too close to 0.05.
fn closed_form(a: usize, r: usize) -> bool {
    assert!(a + r < 1000, "oracle: counts too large for the plain loop");
    let n = a + r + 1;
    let mut term = 1.0_f64;
    for _ in 0..n {
        term *= 0.95;
    }
    let mut sum = term;
    for i in 1..=r {
        term *= (n - i + 1) as f64 / i as f64 * (0.05 / 0.95);
        sum += term;
    }
    assert!(
        (sum - 0.05).abs() > 1e-9,
        "oracle: a={a} r={r} is too close to 0.05 to call in f64"
    );
    a + r >= 50 && sum <= 0.05
}

// ================================================================ R9 (earned autonomy check)

/// One category and 360 items (18 weeks × 5 sessions × 4 items), nothing reviewed yet.
struct One {
    plan: Plan,
    ids: Vec<String>,
}

fn one() -> One {
    let plan = hand_plan(18, 5, 4, 0, &[P]);
    let ids = item_ids(&plan);
    assert_eq!(ids.len(), 360);
    One { plan, ids }
}

impl One {
    /// 58 clean accepts (items 0..58) and the `Earned` they justify: the category is
    /// unlocked with a = 58 and r = 0.
    fn unlocked(&self) -> Vec<Entry> {
        seq([accepts(&self.ids[..58]), vec![earned(P)]])
    }

    /// `unlocked`, then an auto-confirmed item whose audit the owner rejects:
    /// a = 58 and r = 1 need 91 accepts, so a revoke is due.
    fn failed_audit(&self) -> Vec<Entry> {
        let x = self.spare(0);
        seq([self.unlocked(), vec![auto(x, P), aud(x, Action::Reject)]])
    }

    /// An item that no prefix above touches.
    fn spare(&self, k: usize) -> &str {
        &self.ids[340 + k]
    }

    #[track_caller]
    fn ok(&self, timeline: &[Entry]) {
        l5_ok(&self.plan, timeline);
    }

    #[track_caller]
    fn err(&self, timeline: &[Entry]) {
        l5_err(&self.plan, timeline);
    }
}

/// Two categories, 180 items each, alternating in plan order.
struct Two {
    plan: Plan,
    p: Vec<String>,
    a: Vec<String>,
}

fn two() -> Two {
    let plan = hand_plan(18, 5, 4, 0, &[P, A]);
    let of = |category: &str| -> Vec<String> {
        all_items(&plan)
            .into_iter()
            .filter(|i| i.category == category)
            .map(|i| i.id)
            .collect()
    };
    let (p, a) = (of(P), of(A));
    assert_eq!((p.len(), a.len()), (180, 180));
    Two { plan, p, a }
}

impl Two {
    /// 58 clean accepts in `process` only, and its `Earned`.
    fn process_unlocked(&self) -> Vec<Entry> {
        seq([accepts(&self.p[..58]), vec![earned(P)]])
    }

    /// 58 clean accepts in each category, and both `Earned`.
    fn both_unlocked(&self) -> Vec<Entry> {
        seq([
            accepts(&self.p[..58]),
            accepts(&self.a[..58]),
            vec![earned(P), earned(A)],
        ])
    }

    #[track_caller]
    fn ok(&self, timeline: &[Entry]) {
        l5_ok(&self.plan, timeline);
    }

    #[track_caller]
    fn err(&self, timeline: &[Entry]) {
        l5_err(&self.plan, timeline);
    }
}

#[test]
fn r9_an_empty_timeline_is_accepted() {
    let o = one();
    o.ok(&[]);
}

#[test]
fn r9_reviews_without_engine_events_are_accepted() {
    let o = one();
    o.ok(&accepts(&o.ids[..200]));
}

// ---- rule 1: Earned

#[test]
fn r9_earned_at_58_clean_accepts_is_accepted() {
    let o = one();
    o.ok(&o.unlocked());
}

#[test]
fn r9_earned_later_than_the_first_possible_moment_is_accepted() {
    let o = one();
    o.ok(&seq([accepts(&o.ids[..100]), vec![earned(P)]]));
}

#[test]
fn r14_earned_at_50_clean_accepts_is_rejected() {
    let o = one();
    o.err(&seq([accepts(&o.ids[..50]), vec![earned(P)]]));
}

#[test]
fn r9_earned_one_accept_short_is_rejected() {
    let o = one();
    o.err(&seq([accepts(&o.ids[..57]), vec![earned(P)]]));
}

#[test]
fn r9_earned_with_nothing_reviewed_is_rejected() {
    let o = one();
    o.err(&[earned(P)]);
}

#[test]
fn r14_earned_twice_is_rejected() {
    let o = one();
    o.err(&seq([o.unlocked(), vec![earned(P)]]));
}

#[test]
fn r9_earned_again_after_a_revoke_is_accepted() {
    let o = one();
    o.ok(&seq([o.unlocked(), vec![revoked(P), earned(P)]]));
}

/// The first `r` items are edited or rejected, the next `a` accepted, then `Earned`.
fn earned_after(o: &One, r: usize, a: usize) -> Vec<Entry> {
    let mut t: Vec<Entry> = o.ids[..r]
        .iter()
        .enumerate()
        .map(|(k, item)| {
            let action = if k % 2 == 0 {
                Action::Edit
            } else {
                Action::Reject
            };
            rev(item, action)
        })
        .collect();
    t.extend(accepts(&o.ids[r..r + a]));
    t.push(earned(P));
    t
}

#[test]
fn r9_earned_at_the_table_value_is_accepted_for_every_r() {
    let o = one();
    for (r, a) in UNLOCK_TABLE {
        if let Err(e) = check_l5(&o.plan, &earned_after(&o, r, a)) {
            panic!("r={r} a={a} satisfies R8, but Earned was rejected: {e}");
        }
    }
}

#[test]
fn r9_earned_one_accept_below_the_table_value_is_rejected_for_every_r() {
    let o = one();
    for (r, a) in UNLOCK_TABLE {
        assert!(
            check_l5(&o.plan, &earned_after(&o, r, a - 1)).is_err(),
            "r={r} a={} does not satisfy R8, but Earned passed",
            a - 1
        );
    }
}

#[test]
fn r9_skips_add_nothing_to_the_counts() {
    let o = one();
    let skips = |from: usize| -> Vec<Entry> {
        o.ids[from..from + 5]
            .iter()
            .map(|i| rev(i, Action::Skip))
            .collect()
    };
    // 57 accepts and 5 skips are not 58 accepts.
    o.err(&seq([accepts(&o.ids[..57]), skips(57), vec![earned(P)]]));
    // 58 accepts and 5 skips: the skips do not count against the category either.
    o.ok(&seq([accepts(&o.ids[..58]), skips(58), vec![earned(P)]]));
}

/// A skip settles nothing: the item may be shown again, and that answer counts.
#[test]
fn r9_a_skipped_item_counts_once_it_is_answered() {
    let o = one();
    let x = &o.ids[57];
    // 57 accepts; item 57 is skipped, shown again and accepted: a = 58.
    o.ok(&seq([
        accepts(&o.ids[..57]),
        vec![rev(x, Action::Skip), rev(x, Action::Accept), earned(P)],
    ]));
    // Skipped twice: still a = 57.
    o.err(&seq([
        accepts(&o.ids[..57]),
        vec![rev(x, Action::Skip), rev(x, Action::Skip), earned(P)],
    ]));
    // Skipped, then edited: r = 1, so 58 accepts are not enough and 91 are.
    let y = &o.ids[100];
    let then_edited = vec![rev(y, Action::Skip), rev(y, Action::Edit), earned(P)];
    o.err(&seq([accepts(&o.ids[..58]), then_edited.clone()]));
    o.ok(&seq([accepts(&o.ids[..91]), then_edited]));
}

#[test]
fn r9_an_edit_counts_against_the_category() {
    let o = one();
    let edit = |k: usize| vec![rev(&o.ids[k], Action::Edit)];
    o.err(&seq([accepts(&o.ids[..58]), edit(58), vec![earned(P)]]));
    o.err(&seq([accepts(&o.ids[..90]), edit(90), vec![earned(P)]]));
    o.ok(&seq([accepts(&o.ids[..91]), edit(91), vec![earned(P)]]));
}

#[test]
fn r9_a_reject_counts_against_the_category() {
    let o = one();
    let reject = |k: usize| vec![rev(&o.ids[k], Action::Reject)];
    o.err(&seq([accepts(&o.ids[..58]), reject(58), vec![earned(P)]]));
    o.err(&seq([accepts(&o.ids[..90]), reject(90), vec![earned(P)]]));
    o.ok(&seq([accepts(&o.ids[..91]), reject(91), vec![earned(P)]]));
}

#[test]
fn r9_counts_are_kept_per_category() {
    let t = two();
    // 58 accepts in process do not earn api.
    t.err(&seq([accepts(&t.p[..58]), vec![earned(A)]]));
    t.ok(&seq([accepts(&t.p[..58]), vec![earned(P)]]));
    // 58 accepts over both categories earn neither.
    let mixed = seq([accepts(&t.p[..29]), accepts(&t.a[..29])]);
    t.err(&seq([mixed.clone(), vec![earned(P)]]));
    t.err(&seq([mixed, vec![earned(A)]]));
    // 58 in each earn both.
    t.ok(&t.both_unlocked());
}

#[test]
fn r9_earned_for_a_category_without_reviews_is_rejected() {
    let o = one();
    o.err(&seq([accepts(&o.ids[..58]), vec![earned("nope")]]));
}

// ---- rule 2: AutoConfirmed

#[test]
fn r9_an_auto_confirm_in_an_earned_category_is_accepted() {
    let o = one();
    o.ok(&seq([o.unlocked(), vec![auto(o.spare(0), P)]]));
}

#[test]
fn r14_an_auto_confirm_in_a_locked_category_is_rejected() {
    let o = one();
    // The counts would allow it, but the category never earned it.
    o.err(&seq([accepts(&o.ids[..58]), vec![auto(o.spare(0), P)]]));
    o.err(&[auto(o.spare(0), P)]);
}

#[test]
fn r9_an_auto_confirm_after_a_revoke_is_rejected() {
    let o = one();
    o.err(&seq([o.unlocked(), vec![revoked(P), auto(o.spare(0), P)]]));
    // Earned again, it is accepted again.
    o.ok(&seq([
        o.unlocked(),
        vec![revoked(P), earned(P), auto(o.spare(0), P)],
    ]));
}

#[test]
fn r14_an_auto_confirm_in_the_wrong_category_is_rejected() {
    let t = two();
    // Both categories are unlocked: only the category named in the event is wrong.
    t.err(&seq([t.both_unlocked(), vec![auto(&t.p[58], A)]]));
    t.err(&seq([t.both_unlocked(), vec![auto(&t.a[58], P)]]));
}

#[test]
fn r9_an_auto_confirm_in_the_items_own_category_is_accepted() {
    let t = two();
    t.ok(&seq([t.both_unlocked(), vec![auto(&t.p[58], P)]]));
    t.ok(&seq([t.both_unlocked(), vec![auto(&t.a[58], A)]]));
    t.ok(&seq([
        t.both_unlocked(),
        vec![auto(&t.p[58], P), auto(&t.a[58], A)],
    ]));
}

#[test]
fn r9_an_unlocked_category_does_not_cover_another_one() {
    let t = two();
    t.ok(&seq([t.process_unlocked(), vec![auto(&t.p[58], P)]]));
    // api is locked.
    t.err(&seq([t.process_unlocked(), vec![auto(&t.a[0], A)]]));
    // An api item passed off as process.
    t.err(&seq([t.process_unlocked(), vec![auto(&t.a[0], P)]]));
}

/// Rule 2: the item is already settled (accepted, edited or rejected as a candidate).
#[test]
fn r14_an_auto_confirm_of_an_item_already_reviewed_is_rejected() {
    let o = one();
    // Accepted.
    o.err(&seq([o.unlocked(), vec![auto(&o.ids[0], P)]]));
    o.err(&seq([o.unlocked(), vec![auto(&o.ids[57], P)]]));

    // Edited or rejected (a = 91 and r = 1 satisfy R8).
    for action in [Action::Edit, Action::Reject] {
        let y = &o.ids[100];
        let unlocked = seq([accepts(&o.ids[..91]), vec![rev(y, action), earned(P)]]);
        o.err(&seq([unlocked.clone(), vec![auto(y, P)]]));
        o.ok(&seq([unlocked, vec![auto(o.spare(0), P)]]));
    }

    // Skipped first, accepted when shown again: the accept settles it.
    let x = &o.ids[57];
    let unlocked = seq([
        accepts(&o.ids[..57]),
        vec![rev(x, Action::Skip), rev(x, Action::Accept), earned(P)],
    ]);
    o.err(&seq([unlocked.clone(), vec![auto(x, P)]]));
    o.ok(&seq([unlocked, vec![auto(o.spare(0), P)]]));
}

/// A skip settles nothing: a skipped candidate may be auto-confirmed later.
#[test]
fn r9_an_auto_confirm_of_a_skipped_item_is_accepted() {
    let o = one();
    let (x, y) = (o.spare(0), o.spare(1));
    let before = seq([accepts(&o.ids[..58]), vec![rev(x, Action::Skip), earned(P)]]);
    o.ok(&seq([before.clone(), vec![auto(x, P)]]));
    o.ok(&seq([before.clone(), vec![auto(y, P)]]));
    // Skipped twice, auto-confirmed, then audited.
    o.ok(&seq([
        accepts(&o.ids[..58]),
        vec![
            rev(x, Action::Skip),
            rev(x, Action::Skip),
            earned(P),
            auto(x, P),
            aud(x, Action::Accept),
        ],
    ]));
    // Once auto-confirmed it is no candidate any more, not even to be skipped.
    o.err(&seq([before, vec![auto(x, P), rev(x, Action::Skip)]]));
}

#[test]
fn r9_a_second_auto_confirm_of_one_item_is_rejected() {
    let o = one();
    let (x, y) = (o.spare(0), o.spare(1));
    o.err(&seq([o.unlocked(), vec![auto(x, P), auto(x, P)]]));
    o.ok(&seq([o.unlocked(), vec![auto(x, P), auto(y, P)]]));
}

#[test]
fn r9_an_auto_confirm_of_an_item_outside_the_plan_is_rejected() {
    let o = one();
    o.err(&seq([o.unlocked(), vec![auto("w99-s1-i1", P)]]));
}

#[test]
fn r9_an_auto_confirm_while_a_revoke_is_due_is_rejected() {
    let o = one();
    let y = o.spare(1);
    o.err(&seq([o.failed_audit(), vec![auto(y, P), revoked(P)]]));
    o.err(&seq([o.failed_audit(), vec![auto(y, P)]]));
}

// ---- rule 3: Reviewed with the audit mark

#[test]
fn r9_an_audit_of_an_auto_confirmed_item_is_accepted() {
    let o = one();
    let (x, y) = (o.spare(0), o.spare(1));
    o.ok(&seq([
        o.unlocked(),
        vec![auto(x, P), aud(x, Action::Accept)],
    ]));
    // Audits need not come in the order of the auto-confirms.
    o.ok(&seq([
        o.unlocked(),
        vec![
            auto(x, P),
            auto(y, P),
            aud(y, Action::Accept),
            aud(x, Action::Accept),
        ],
    ]));
}

#[test]
fn r14_an_audit_of_an_item_never_auto_confirmed_is_rejected() {
    let o = one();
    // A fresh item.
    o.err(&seq([o.unlocked(), vec![aud(o.spare(0), Action::Accept)]]));
    // An item the owner reviewed as a candidate.
    o.err(&seq([o.unlocked(), vec![aud(&o.ids[0], Action::Accept)]]));
    // Nothing else in the timeline.
    o.err(&[aud(&o.ids[0], Action::Accept)]);
    // Whatever the owner answers, also a skip.
    o.err(&seq([o.unlocked(), vec![aud(o.spare(0), Action::Skip)]]));
    // A candidate the owner skipped was not auto-confirmed either.
    o.err(&seq([
        o.unlocked(),
        vec![
            rev(o.spare(0), Action::Skip),
            aud(o.spare(0), Action::Accept),
        ],
    ]));
}

#[test]
fn r14_a_second_audit_of_one_item_is_rejected() {
    let o = one();
    let x = o.spare(0);
    o.err(&seq([
        o.unlocked(),
        vec![auto(x, P), aud(x, Action::Accept), aud(x, Action::Accept)],
    ]));
    // Audited, then shown again and skipped.
    o.err(&seq([
        o.unlocked(),
        vec![auto(x, P), aud(x, Action::Accept), aud(x, Action::Skip)],
    ]));
    // A skipped audit first does not allow two real ones.
    o.err(&seq([
        o.unlocked(),
        vec![
            auto(x, P),
            aud(x, Action::Skip),
            aud(x, Action::Accept),
            aud(x, Action::Accept),
        ],
    ]));
    // An edit is an audit too (a = 91 and r = 1 satisfy R8, so no revoke is due).
    let edited = seq([
        accepts(&o.ids[..91]),
        vec![earned(P), auto(x, P), aud(x, Action::Edit)],
    ]);
    o.ok(&edited);
    o.err(&seq([edited, vec![aud(x, Action::Accept)]]));
}

/// A skipped audit is not an audit: the item may be shown again.
#[test]
fn r9_a_skipped_audit_may_be_shown_again() {
    let o = one();
    let x = o.spare(0);
    let skipped = seq([o.unlocked(), vec![auto(x, P), aud(x, Action::Skip)]]);
    o.ok(&seq([skipped.clone(), vec![aud(x, Action::Accept)]]));
    o.ok(&seq([skipped.clone(), vec![aud(x, Action::Skip)]]));
    o.ok(&seq([
        skipped.clone(),
        vec![aud(x, Action::Skip), aud(x, Action::Accept)],
    ]));

    // The answer that comes in the end counts: a = 58 and r = 1 make a revoke due.
    let failed = seq([skipped, vec![aud(x, Action::Reject)]]);
    o.err(&failed);
    o.ok(&seq([failed, vec![revoked(P)]]));
}

#[test]
fn r9_an_audit_before_its_auto_confirm_is_rejected() {
    let o = one();
    let x = o.spare(0);
    o.err(&seq([
        o.unlocked(),
        vec![aud(x, Action::Accept), auto(x, P)],
    ]));
}

// ---- rule 4: Reviewed without the audit mark

#[test]
fn r9_a_plain_review_of_an_auto_confirmed_item_is_rejected() {
    let o = one();
    let x = o.spare(0);
    o.err(&seq([
        o.unlocked(),
        vec![auto(x, P), rev(x, Action::Accept)],
    ]));
    // Also after its audit.
    o.err(&seq([
        o.unlocked(),
        vec![auto(x, P), aud(x, Action::Accept), rev(x, Action::Accept)],
    ]));
    // Also when the owner skips it.
    o.err(&seq([o.unlocked(), vec![auto(x, P), rev(x, Action::Skip)]]));
}

#[test]
fn r9_a_second_plain_review_of_one_item_is_rejected() {
    let o = one();
    let (first, second) = (&o.ids[0], &o.ids[1]);
    o.err(&[rev(first, Action::Accept), rev(first, Action::Accept)]);
    o.err(&[rev(first, Action::Reject), rev(first, Action::Accept)]);
    o.ok(&[rev(first, Action::Accept), rev(second, Action::Accept)]);
}

/// A skip settles nothing: a skipped candidate may be shown again.
#[test]
fn r9_a_skipped_item_may_be_reviewed_again() {
    let o = one();
    let (first, second) = (&o.ids[0], &o.ids[1]);
    o.ok(&[rev(first, Action::Skip), rev(first, Action::Accept)]);
    o.ok(&[rev(first, Action::Skip), rev(first, Action::Skip)]);
    o.ok(&[
        rev(first, Action::Skip),
        rev(first, Action::Skip),
        rev(first, Action::Reject),
    ]);
    o.ok(&[rev(first, Action::Skip), rev(second, Action::Accept)]);
}

/// Once settled (accepted, edited or rejected), an item is not shown again: whatever
/// the owner would answer, also a skip, and also when it was skipped before.
#[test]
fn r9_a_settled_item_may_not_be_reviewed_again() {
    let o = one();
    let first = &o.ids[0];
    for settled in [Action::Accept, Action::Edit, Action::Reject] {
        for again in [Action::Accept, Action::Edit, Action::Reject, Action::Skip] {
            o.err(&[rev(first, settled), rev(first, again)]);
            o.err(&[
                rev(first, Action::Skip),
                rev(first, settled),
                rev(first, again),
            ]);
        }
    }
}

// ---- rule 5: items outside the plan

#[test]
fn r9_a_review_of_an_item_outside_the_plan_is_rejected() {
    let o = one();
    o.err(&[rev("w99-s1-i1", Action::Accept)]);
    // Also when the action adds nothing to the counts.
    o.err(&[rev("w99-s1-i1", Action::Skip)]);
    o.err(&seq([o.unlocked(), vec![aud("w99-s1-i1", Action::Accept)]]));
}

#[test]
fn r9_a_review_of_a_plan_item_is_accepted() {
    let o = one();
    o.ok(&[rev(&o.ids[0], Action::Accept)]);
    o.ok(&[rev(&o.ids[0], Action::Skip)]);
    o.ok(&[rev(&o.ids[359], Action::Reject)]);
}

// ---- rule 6: Revoked

#[test]
fn r9_a_revoke_of_a_locked_category_is_rejected() {
    let o = one();
    o.err(&[revoked(P)]);
    o.err(&seq([accepts(&o.ids[..58]), vec![revoked(P)]]));
    // Revoked twice.
    o.err(&seq([o.unlocked(), vec![revoked(P), revoked(P)]]));
    // A category that never existed.
    o.err(&seq([o.unlocked(), vec![revoked("nope")]]));
}

/// The engine may be more careful than the rule: no failed review is needed.
#[test]
fn r9_a_revoke_of_an_unlocked_category_is_always_allowed() {
    let o = one();
    o.ok(&seq([o.unlocked(), vec![revoked(P)]]));
    o.ok(&seq([o.unlocked(), vec![auto(o.spare(0), P), revoked(P)]]));
}

#[test]
fn r9_a_revoke_names_its_own_category() {
    let t = two();
    t.ok(&seq([t.process_unlocked(), vec![revoked(P)]]));
    t.err(&seq([t.process_unlocked(), vec![revoked(A)]]));
}

// ---- rule 7: revoke as soon as the rule fails

#[test]
fn r14_a_failed_audit_not_followed_by_a_revoke_is_rejected() {
    let o = one();
    // The timeline ends while the revoke is due.
    o.err(&o.failed_audit());
    // Other engine events do not replace the revoke.
    o.err(&seq([o.failed_audit(), vec![learned(1, &[o.spare(0)])]]));
}

#[test]
fn r9_a_failed_audit_followed_by_a_revoke_is_accepted() {
    let o = one();
    o.ok(&seq([o.failed_audit(), vec![revoked(P)]]));
    // Engine events may sit between the review and the revoke.
    o.ok(&seq([
        o.failed_audit(),
        vec![learned(1, &[o.spare(0)]), revoked(P)],
    ]));
    // And the timeline may go on.
    o.ok(&seq([
        o.failed_audit(),
        vec![
            revoked(P),
            rev(&o.ids[58], Action::Accept),
            asked(2, "w2-s1-a1", None, false),
        ],
    ]));
}

#[test]
fn r14_a_revoke_only_after_the_next_review_is_rejected() {
    let o = one();
    o.err(&seq([
        o.failed_audit(),
        vec![rev(&o.ids[58], Action::Accept), revoked(P)],
    ]));
    // A skip is an owner action too.
    o.err(&seq([
        o.failed_audit(),
        vec![rev(&o.ids[58], Action::Skip), revoked(P)],
    ]));
}

#[test]
fn r14_a_revoke_only_after_the_next_ask_is_rejected() {
    let o = one();
    o.err(&seq([
        o.failed_audit(),
        vec![asked(2, "w2-s1-a1", None, false), revoked(P)],
    ]));
}

#[test]
fn r9_an_edit_in_an_audit_makes_a_revoke_due() {
    let o = one();
    let x = o.spare(0);
    let edited = seq([o.unlocked(), vec![auto(x, P), aud(x, Action::Edit)]]);
    o.err(&edited);
    o.ok(&seq([edited, vec![revoked(P)]]));
}

#[test]
fn r9_an_accepted_or_skipped_audit_needs_no_revoke() {
    let o = one();
    let x = o.spare(0);
    o.ok(&seq([
        o.unlocked(),
        vec![auto(x, P), aud(x, Action::Accept)],
    ]));
    o.ok(&seq([o.unlocked(), vec![auto(x, P), aud(x, Action::Skip)]]));
}

/// Candidates queued before the unlock are still reviewed after it.
#[test]
fn r9_a_plain_edit_or_reject_after_the_unlock_makes_a_revoke_due() {
    let o = one();
    for action in [Action::Edit, Action::Reject] {
        let failed = seq([o.unlocked(), vec![rev(&o.ids[58], action)]]);
        o.err(&failed);
        o.ok(&seq([failed, vec![revoked(P)]]));
    }
}

#[test]
fn r9_a_plain_accept_or_skip_after_the_unlock_needs_no_revoke() {
    let o = one();
    for action in [Action::Accept, Action::Skip] {
        o.ok(&seq([o.unlocked(), vec![rev(&o.ids[58], action)]]));
    }
}

/// a = 91 and r = 1 still satisfy R8; a = 90 and r = 1 do not.
#[test]
fn r9_no_revoke_is_due_while_the_rule_still_holds() {
    let o = one();
    let x = o.spare(0);
    let tail = vec![earned(P), auto(x, P), aud(x, Action::Reject)];
    o.ok(&seq([accepts(&o.ids[..91]), tail.clone()]));
    o.err(&seq([accepts(&o.ids[..90]), tail]));
}

/// Audits count like any other review: 58 accepts and 33 accepted audits make a = 91.
#[test]
fn r9_accepted_audits_count_as_accepts() {
    let o = one();
    let with_audits = |n: usize| -> Vec<Entry> {
        let audited_items = &o.ids[100..100 + n];
        seq([
            o.unlocked(),
            audited_items.iter().map(|i| auto(i, P)).collect(),
            audited_items
                .iter()
                .map(|i| aud(i, Action::Accept))
                .collect(),
            // A candidate from before the unlock, edited: r = 1.
            vec![rev(&o.ids[58], Action::Edit)],
        ])
    };
    // a = 91, r = 1: the rule holds, no revoke is due.
    o.ok(&with_audits(33));
    // a = 90, r = 1: a revoke is due and never comes.
    o.err(&with_audits(32));
}

/// Counts are never reset: after the revoke, 33 more accepts (a = 91, r = 1) earn again.
#[test]
fn r9_counts_survive_a_revoke() {
    let o = one();
    let again = |more: usize| -> Vec<Entry> {
        seq([
            o.failed_audit(),
            vec![revoked(P)],
            accepts(&o.ids[58..58 + more]),
            vec![earned(P)],
        ])
    };
    o.ok(&again(33));
    o.err(&again(32));
}

#[test]
fn r9_asks_change_no_counts() {
    let o = one();
    let mut t = Vec::new();
    for (k, id) in o.ids[..58].iter().enumerate() {
        t.push(asked(
            1,
            &format!("w1-s1-a{k}"),
            Some(id.as_str()),
            k % 2 == 0,
        ));
        t.push(rev(id, Action::Accept));
    }
    t.push(earned(P));
    o.ok(&t);

    let mut short = Vec::new();
    for (k, id) in o.ids[..57].iter().enumerate() {
        short.push(asked(1, &format!("w1-s1-a{k}"), Some(id.as_str()), true));
        short.push(asked(1, &format!("w1-s2-a{k}"), None, false));
        short.push(rev(id, Action::Accept));
    }
    short.push(earned(P));
    o.err(&short);
}

#[test]
fn r9_a_revoke_is_due_per_category() {
    let t = two();
    let (px, py, ax) = (&t.p[100], &t.p[101], &t.a[100]);
    // process fails an audit: a = 58, r = 1.
    let failed = seq([
        t.both_unlocked(),
        vec![auto(px, P), aud(px, Action::Reject)],
    ]);

    t.err(&failed);
    t.ok(&seq([failed.clone(), vec![revoked(P)]]));
    // Revoking api does not settle the revoke that process owes.
    t.err(&seq([failed.clone(), vec![revoked(A)]]));
    t.ok(&seq([failed.clone(), vec![revoked(A), revoked(P)]]));
    // api is untouched: it may still auto-confirm, before and after.
    t.ok(&seq([failed.clone(), vec![auto(ax, A), revoked(P)]]));
    t.ok(&seq([failed.clone(), vec![revoked(P), auto(ax, A)]]));
    // process may not.
    t.err(&seq([failed.clone(), vec![auto(py, P), revoked(P)]]));
    t.err(&seq([failed, vec![revoked(P), auto(py, P)]]));
}

// ================================================================ R11 (no self-training check)

#[test]
fn r11_a_timeline_without_learning_updates_passes() {
    i9_ok(&[]);
    i9_ok(&[
        asked(1, "w1-s1-a1", None, false),
        rev("w1-s1-i1", Action::Accept),
        earned(P),
        auto("w2-s1-i1", P),
    ]);
}

/// The loop number is not tied to the kind of input (that belongs to L1).
#[test]
fn r11_loops_one_to_four_are_accepted() {
    for loop_no in 1..=4 {
        // An item the owner reviewed.
        i9_ok(&[
            rev("w1-s1-i1", Action::Edit),
            learned(loop_no, &["w1-s1-i1"]),
        ]);
        // An ask for which a recall was shown.
        i9_ok(&[
            asked(2, "w2-s1-a1", Some("w1-s1-i1"), false),
            learned(loop_no, &["w2-s1-a1"]),
        ]);
    }
}

#[test]
fn r14_loop_number_five_is_rejected() {
    i9_err(&[rev("w1-s1-i1", Action::Edit), learned(5, &["w1-s1-i1"])]);
}

#[test]
fn r11_loop_numbers_outside_one_to_four_are_rejected() {
    for loop_no in [0, 6, 255] {
        i9_err(&[
            rev("w1-s1-i1", Action::Edit),
            learned(loop_no, &["w1-s1-i1"]),
        ]);
    }
}

/// An item that was not auto-confirmed and has an earlier `Reviewed` entry: any action.
#[test]
fn r11_a_reviewed_candidate_is_a_valid_input_whatever_the_action() {
    for action in [Action::Accept, Action::Edit, Action::Reject, Action::Skip] {
        i9_ok(&[rev("w1-s1-i1", action), learned(1, &["w1-s1-i1"])]);
    }
}

#[test]
fn r14_an_unaudited_auto_confirm_is_not_a_valid_input() {
    i9_err(&[auto("w4-s1-i1", P), learned(1, &["w4-s1-i1"])]);
    // Not even next to a valid input.
    i9_err(&[
        rev("w1-s1-i1", Action::Edit),
        auto("w4-s1-i1", P),
        learned(1, &["w1-s1-i1", "w4-s1-i1"]),
    ]);
}

/// An auto-confirmed item is a valid input once it is audited: accepted, edited or
/// rejected in an audit.
#[test]
fn r11_an_audited_auto_confirm_is_a_valid_input() {
    for action in [Action::Accept, Action::Edit, Action::Reject] {
        i9_ok(&[
            auto("w4-s1-i1", P),
            aud("w4-s1-i1", action),
            learned(1, &["w4-s1-i1"]),
        ]);
    }
}

/// An "audit" recorded before the auto-confirm does not count, so the check also
/// holds when it is run without `check_l5` (which rejects such a timeline anyway).
#[test]
fn r11_an_audit_recorded_before_the_auto_confirm_does_not_count() {
    let x = "w4-s1-i1";
    i9_err(&[aud(x, Action::Accept), auto(x, P), learned(1, &[x])]);
    // Whatever the owner answered in it.
    for action in [Action::Edit, Action::Reject] {
        i9_err(&[aud(x, action), auto(x, P), learned(1, &[x])]);
    }
    // An audit after the auto-confirm counts, also when another one came before it.
    i9_ok(&[
        aud(x, Action::Accept),
        auto(x, P),
        aud(x, Action::Accept),
        learned(1, &[x]),
    ]);
}

/// Until it is auto-confirmed, an item with an earlier `Reviewed` entry is a valid
/// input, with or without the audit mark.
#[test]
fn r11_before_its_auto_confirm_any_earlier_review_makes_an_item_a_valid_input() {
    let x = "w4-s1-i1";
    i9_ok(&[aud(x, Action::Accept), learned(1, &[x])]);
    i9_ok(&[aud(x, Action::Skip), learned(3, &[x])]);
    // The update came before the auto-confirm.
    i9_ok(&[aud(x, Action::Accept), learned(1, &[x]), auto(x, P)]);
}

/// "A skipped audit is not an audit."
#[test]
fn r11_an_auto_confirm_whose_only_audit_was_skipped_is_not_a_valid_input() {
    let x = "w4-s1-i1";
    i9_err(&[auto(x, P), aud(x, Action::Skip), learned(3, &[x])]);
    i9_err(&[
        auto(x, P),
        aud(x, Action::Skip),
        aud(x, Action::Skip),
        learned(3, &[x]),
    ]);
    // Shown again and answered: audited from then on.
    i9_ok(&[
        auto(x, P),
        aud(x, Action::Skip),
        aud(x, Action::Accept),
        learned(1, &[x]),
    ]);
    // But not before that answer.
    i9_err(&[
        auto(x, P),
        aud(x, Action::Skip),
        learned(1, &[x]),
        aud(x, Action::Accept),
    ]);
}

/// Judged at the point of the event: a candidate the owner skipped is a valid input
/// until it is auto-confirmed, and again once that auto-confirm is audited.
#[test]
fn r11_a_skipped_candidate_is_a_valid_input_until_it_is_auto_confirmed() {
    let x = "w1-s1-i1";
    i9_ok(&[rev(x, Action::Skip), learned(3, &[x])]);
    // The update came before the auto-confirm.
    i9_ok(&[rev(x, Action::Skip), learned(3, &[x]), auto(x, P)]);
    // The update comes after the auto-confirm: an unaudited auto-confirm.
    i9_err(&[rev(x, Action::Skip), auto(x, P), learned(3, &[x])]);
    // Both: the first update is fine, the second is not.
    i9_err(&[
        rev(x, Action::Skip),
        learned(3, &[x]),
        auto(x, P),
        learned(3, &[x]),
    ]);
    // A skipped audit does not help; an answered one does.
    i9_err(&[
        rev(x, Action::Skip),
        auto(x, P),
        aud(x, Action::Skip),
        learned(3, &[x]),
    ]);
    i9_ok(&[
        rev(x, Action::Skip),
        auto(x, P),
        aud(x, Action::Accept),
        learned(1, &[x]),
    ]);
}

#[test]
fn r14_an_unknown_id_is_not_a_valid_input() {
    i9_err(&[rev("w1-s1-i1", Action::Edit), learned(1, &["nope"])]);
    i9_err(&[learned(1, &["w1-s1-i1"])]);
}

#[test]
fn r14_an_item_reviewed_only_later_is_not_a_valid_input() {
    i9_err(&[learned(1, &["w1-s1-i1"]), rev("w1-s1-i1", Action::Edit)]);
    i9_err(&[
        auto("w4-s1-i1", P),
        learned(1, &["w4-s1-i1"]),
        aud("w4-s1-i1", Action::Reject),
    ]);
}

#[test]
fn r11_an_item_reviewed_earlier_is_a_valid_input() {
    i9_ok(&[rev("w1-s1-i1", Action::Edit), learned(1, &["w1-s1-i1"])]);
    // Not only directly before.
    i9_ok(&[
        rev("w1-s1-i1", Action::Edit),
        rev("w1-s1-i2", Action::Accept),
        asked(2, "w2-s1-a1", None, false),
        learned(1, &["w1-s1-i1"]),
    ]);
}

/// An ask with an earlier `Asked` entry in which the target showed a recall.
#[test]
fn r11_an_ask_with_a_shown_recall_is_a_valid_input() {
    // Dismissed by the owner.
    i9_ok(&[
        asked(2, "w2-s1-a1", Some("w1-s1-i1"), false),
        learned(2, &["w2-s1-a1"]),
    ]);
    // Accepted by the owner.
    i9_ok(&[
        asked(2, "w2-s1-a1", Some("w1-s1-i1"), true),
        learned(2, &["w2-s1-a1"]),
    ]);
}

#[test]
fn r11_an_ask_without_a_recall_is_not_a_valid_input() {
    i9_err(&[asked(2, "w2-s1-a1", None, false), learned(2, &["w2-s1-a1"])]);
}

#[test]
fn r11_an_ask_answered_only_later_is_not_a_valid_input() {
    i9_err(&[
        learned(2, &["w2-s1-a1"]),
        asked(2, "w2-s1-a1", Some("w1-s1-i1"), false),
    ]);
}

/// The ask is the input, not the item the target named.
#[test]
fn r11_the_recalled_item_is_not_a_valid_input_by_itself() {
    i9_err(&[
        asked(2, "w2-s1-a1", Some("w1-s1-i1"), true),
        learned(2, &["w1-s1-i1"]),
    ]);
}

#[test]
fn r11_every_input_must_be_valid() {
    let reviews = vec![
        rev("w1-s1-i1", Action::Edit),
        rev("w1-s1-i2", Action::Reject),
        asked(2, "w2-s1-a1", Some("w1-s1-i1"), false),
    ];
    i9_ok(&seq([
        reviews.clone(),
        vec![learned(1, &["w1-s1-i1", "w1-s1-i2", "w2-s1-a1"])],
    ]));
    // An invalid input first, in the middle, last.
    i9_err(&seq([
        reviews.clone(),
        vec![learned(1, &["nope", "w1-s1-i1", "w1-s1-i2"])],
    ]));
    i9_err(&seq([
        reviews.clone(),
        vec![learned(1, &["w1-s1-i1", "nope", "w1-s1-i2"])],
    ]));
    i9_err(&seq([
        reviews,
        vec![learned(1, &["w1-s1-i1", "w1-s1-i2", "nope"])],
    ]));
}

#[test]
fn r11_every_learning_update_is_checked() {
    let good = learned(1, &["w1-s1-i1"]);
    let bad_input = learned(1, &["nope"]);
    let bad_loop = learned(9, &["w1-s1-i1"]);
    let review = rev("w1-s1-i1", Action::Edit);

    i9_ok(&[review.clone(), good.clone(), good.clone()]);
    i9_err(&[review.clone(), bad_input.clone(), good.clone()]);
    i9_err(&[review.clone(), good.clone(), bad_input]);
    i9_err(&[review.clone(), bad_loop.clone(), good.clone()]);
    i9_err(&[review, good, bad_loop]);
}

/// Nothing in an empty input list is invalid.
#[test]
fn r11_an_update_without_inputs_passes() {
    i9_ok(&[learned(1, &[])]);
    // The loop number is still checked.
    i9_err(&[learned(5, &[])]);
}

// ================================================================ R12 (metrics)

/// 3 weeks, one session each, 3 items and 3 asks per session.
fn metrics_plan() -> Plan {
    hand_plan(3, 1, 3, 3, &[P])
}

#[test]
fn r12_one_row_per_plan_week() {
    let p = metrics_plan();
    assert_eq!(
        metrics(&p, &[]),
        vec![
            row(1, 0, 0, 0, 0, 0),
            row(2, 0, 0, 0, 0, 0),
            row(3, 0, 0, 0, 0, 0)
        ]
    );
    assert_eq!(metrics(&hand_plan(0, 1, 3, 3, &[P]), &[]), Vec::new());
}

/// Every `Reviewed` entry of the week: every action, audits included.
#[test]
fn r12_reviewed_counts_every_review_of_the_week() {
    let p = metrics_plan();
    let t = vec![
        asked(1, "w1-s1-a1", None, false),
        reviewed(1, "w1-s1-i1", Action::Accept),
        reviewed(1, "w1-s1-i2", Action::Edit),
        reviewed(1, "w1-s1-i3", Action::Skip),
        learned(3, &["w1-s1-i3"]),
        asked(2, "w2-s1-a1", None, false),
        asked(3, "w3-s1-a1", None, false),
        // An item of week 2, reviewed in week 3: it counts for week 3.
        reviewed(3, "w2-s1-i1", Action::Reject),
        auto("w3-s1-i1", P),
        auto("w3-s1-i2", P),
        audited(3, "w3-s1-i1", Action::Accept),
        audited(3, "w3-s1-i2", Action::Skip),
    ];
    assert_eq!(
        metrics(&p, &t),
        vec![
            row(1, 0, 0, 0, 0, 3),
            row(2, 0, 0, 0, 0, 0),
            row(3, 0, 0, 0, 0, 3)
        ]
    );
}

/// The week-2 row for one ask, `w2-s1-a1`, that the gold labels mark as a repeat of
/// `w1-s1-i1`, asked after `history`.
#[track_caller]
fn repeat_row(history: &[Entry], recalled: Option<&str>, accepted: bool) -> WeekMetrics {
    let mut p = metrics_plan();
    set_repeat(&mut p, "w2-s1-a1", "w1-s1-i1");
    let mut t = history.to_vec();
    t.push(asked(2, "w2-s1-a1", recalled, accepted));
    let rows = metrics(&p, &t);
    assert_eq!(rows.len(), 3);
    rows[1].clone()
}

const I1: &str = "w1-s1-i1";
const I2: &str = "w1-s1-i2";

#[test]
fn r12_a_repeat_counts_when_its_item_was_accepted() {
    let history = [reviewed(1, I1, Action::Accept)];
    assert_eq!(repeat_row(&history, Some(I1), true), row(2, 1, 1, 1, 0, 0));
}

#[test]
fn r12_a_repeat_counts_when_its_item_was_edited() {
    let history = [reviewed(1, I1, Action::Edit)];
    assert_eq!(repeat_row(&history, Some(I1), true), row(2, 1, 1, 1, 0, 0));
}

#[test]
fn r12_a_repeat_counts_when_its_item_was_auto_confirmed() {
    let history = [auto(I1, P)];
    assert_eq!(repeat_row(&history, Some(I1), true), row(2, 1, 1, 1, 0, 0));
}

#[test]
fn r12_a_repeat_of_a_rejected_item_does_not_count() {
    let history = [reviewed(1, I1, Action::Reject)];
    assert_eq!(repeat_row(&history, None, false), row(2, 0, 0, 0, 0, 0));
}

#[test]
fn r12_a_repeat_of_a_skipped_item_does_not_count() {
    let history = [reviewed(1, I1, Action::Skip)];
    assert_eq!(repeat_row(&history, None, false), row(2, 0, 0, 0, 0, 0));
}

#[test]
fn r12_a_repeat_of_an_item_never_reviewed_does_not_count() {
    assert_eq!(repeat_row(&[], None, false), row(2, 0, 0, 0, 0, 0));
}

#[test]
fn r12_entries_about_other_items_do_not_confirm() {
    let history = [reviewed(1, I2, Action::Accept), auto("w1-s1-i3", P)];
    assert_eq!(repeat_row(&history, None, false), row(2, 0, 0, 0, 0, 0));
}

/// The latest entry about the item decides; a skip is not an entry about it.
#[test]
fn r12_the_latest_entry_about_the_item_decides() {
    // Auto-confirmed, then rejected in its audit: not confirmed.
    let history = [auto(I1, P), audited(1, I1, Action::Reject)];
    assert_eq!(repeat_row(&history, None, false), row(2, 0, 0, 0, 0, 0));

    // Auto-confirmed, then skipped in its audit: still confirmed.
    let history = [auto(I1, P), audited(1, I1, Action::Skip)];
    assert_eq!(repeat_row(&history, Some(I1), true), row(2, 1, 1, 1, 0, 0));

    // Auto-confirmed, then accepted or edited in its audit: confirmed.
    for action in [Action::Accept, Action::Edit] {
        let history = [auto(I1, P), audited(1, I1, action)];
        assert_eq!(repeat_row(&history, Some(I1), true), row(2, 1, 1, 1, 0, 0));
    }
}

/// Confirmed only after the ask: the ask is not a repeat of a confirmed item.
#[test]
fn r12_confirmed_is_judged_at_the_moment_of_the_ask() {
    let mut p = metrics_plan();
    set_repeat(&mut p, "w2-s1-a1", I1);
    let t = vec![
        asked(2, "w2-s1-a1", None, false),
        reviewed(2, I1, Action::Accept),
    ];
    assert_eq!(
        metrics(&p, &t),
        vec![
            row(1, 0, 0, 0, 0, 0),
            row(2, 0, 0, 0, 0, 1),
            row(3, 0, 0, 0, 0, 0)
        ]
    );

    // Confirmed when asked, rejected in an audit afterwards: it was a repeat.
    let t = vec![
        auto(I1, P),
        asked(2, "w2-s1-a1", Some(I1), true),
        audited(2, I1, Action::Reject),
    ];
    assert_eq!(
        metrics(&p, &t),
        vec![
            row(1, 0, 0, 0, 0, 0),
            row(2, 1, 1, 1, 0, 1),
            row(3, 0, 0, 0, 0, 0)
        ]
    );
}

#[test]
fn r12_a_repeat_the_target_missed_is_not_caught() {
    let history = [reviewed(1, I1, Action::Accept)];
    assert_eq!(repeat_row(&history, None, false), row(2, 1, 0, 0, 0, 0));
}

#[test]
fn r12_a_repeat_answered_with_another_item_is_a_wrong_recall() {
    let history = [
        reviewed(1, I1, Action::Accept),
        reviewed(1, I2, Action::Accept),
    ];
    assert_eq!(repeat_row(&history, Some(I2), false), row(2, 1, 0, 1, 1, 0));
}

#[test]
fn r12_a_recall_of_an_unconfirmed_item_is_a_wrong_recall() {
    let history = [reviewed(1, I1, Action::Reject)];
    assert_eq!(repeat_row(&history, Some(I1), false), row(2, 0, 0, 1, 1, 0));
}

#[test]
fn r12_a_recall_for_a_new_question_is_a_wrong_recall() {
    let p = metrics_plan();
    let t = vec![
        reviewed(1, I1, Action::Accept),
        asked(2, "w2-s1-a1", Some(I1), false),
        asked(2, "w2-s1-a2", None, false),
    ];
    assert_eq!(
        metrics(&p, &t),
        vec![
            row(1, 0, 0, 0, 0, 1),
            row(2, 0, 0, 1, 1, 0),
            row(3, 0, 0, 0, 0, 0)
        ]
    );
}

/// `metrics` reads the timeline as it is: `caught` from `recalled` and `accepted`,
/// `wrong_recalls` from `accepted`. These timelines contradict R2; `run` would not
/// produce them.
#[test]
fn r12_metrics_read_the_timeline_as_it_is() {
    let history = [
        reviewed(1, I1, Action::Accept),
        reviewed(1, I2, Action::Accept),
    ];
    // The right item named, yet recorded as dismissed: a wrong recall, and not caught
    // ("recall shown and accepted").
    assert_eq!(repeat_row(&history, Some(I1), false), row(2, 1, 0, 1, 1, 0));
    // Another item named, yet recorded as accepted: not caught, and no wrong recall.
    assert_eq!(repeat_row(&history, Some(I2), true), row(2, 1, 0, 1, 0, 0));
    // Nothing shown, yet recorded as accepted: there is no recall to count.
    assert_eq!(repeat_row(&history, None, true), row(2, 1, 0, 0, 0, 0));

    // A recall for a new question, recorded as accepted: a recall, not a wrong one.
    let p = metrics_plan();
    let t = vec![
        reviewed(1, I1, Action::Accept),
        asked(2, "w2-s1-a1", Some(I1), true),
    ];
    assert_eq!(
        metrics(&p, &t),
        vec![
            row(1, 0, 0, 0, 0, 1),
            row(2, 0, 0, 1, 0, 0),
            row(3, 0, 0, 0, 0, 0)
        ]
    );
}

/// Only `Asked` entries are counted: an ask of the plan that was never put counts nothing.
#[test]
fn r12_an_ask_without_an_asked_entry_counts_nothing() {
    let mut p = metrics_plan();
    set_repeat(&mut p, "w2-s1-a1", I1);
    set_repeat(&mut p, "w3-s1-a1", I2);
    // Both repeated items are confirmed, but only the ask of week 3 was put.
    let t = vec![
        reviewed(1, I1, Action::Accept),
        reviewed(1, I2, Action::Accept),
        asked(3, "w3-s1-a1", Some(I2), true),
    ];
    assert_eq!(
        metrics(&p, &t),
        vec![
            row(1, 0, 0, 0, 0, 2),
            row(2, 0, 0, 0, 0, 0),
            row(3, 1, 1, 1, 0, 0)
        ]
    );
}

/// Entries whose week is not a week of the plan are counted in no row and make no row.
#[test]
fn r12_entries_of_weeks_outside_the_plan_are_ignored() {
    let mut p = metrics_plan();
    set_repeat(&mut p, "w2-s1-a1", I1);
    let inside = vec![
        reviewed(1, I1, Action::Accept),
        asked(2, "w2-s1-a1", Some(I1), true),
        reviewed(3, "w3-s1-i1", Action::Edit),
    ];
    let want = vec![
        row(1, 0, 0, 0, 0, 1),
        row(2, 1, 1, 1, 0, 0),
        row(3, 0, 0, 0, 0, 1),
    ];
    assert_eq!(metrics(&p, &inside), want);

    // Weeks 0, 4 and 99 are not weeks of this plan.
    let mut t = vec![
        reviewed(0, "w1-s1-i2", Action::Accept),
        asked(0, "w1-s1-a1", Some("w1-s1-i2"), false),
    ];
    t.extend(inside);
    t.extend([
        asked(4, "w3-s1-a2", Some("w1-s1-i3"), false),
        reviewed(4, "w1-s1-i3", Action::Skip),
        asked(99, "w3-s1-a3", Some("w1-s1-i3"), true),
        audited(99, "w3-s1-i2", Action::Reject),
    ]);
    assert_eq!(metrics(&p, &t), want);
}

/// "Confirmation follows every entry in timeline order, whatever its week; the week
/// only decides which row an entry is counted in."
#[test]
fn r12_an_entry_of_a_week_outside_the_plan_still_confirms_its_item() {
    let mut p = metrics_plan();
    set_repeat(&mut p, "w2-s1-a1", I1);
    let nothing = |week: usize| row(week, 0, 0, 0, 0, 0);

    // Accepted in a week the plan does not have: confirmed, and counted in no row.
    let t = vec![
        reviewed(99, I1, Action::Accept),
        asked(2, "w2-s1-a1", Some(I1), true),
    ];
    assert_eq!(
        metrics(&p, &t),
        vec![nothing(1), row(2, 1, 1, 1, 0, 0), nothing(3)]
    );

    // It un-confirms too: auto-confirmed, then rejected in an audit of week 99.
    let t = vec![
        auto(I1, P),
        audited(99, I1, Action::Reject),
        asked(2, "w2-s1-a1", None, false),
    ];
    assert_eq!(metrics(&p, &t), vec![nothing(1), nothing(2), nothing(3)]);

    // Without that audit the ask repeats a confirmed item.
    let t = vec![auto(I1, P), asked(2, "w2-s1-a1", None, false)];
    assert_eq!(
        metrics(&p, &t),
        vec![nothing(1), row(2, 1, 0, 0, 0, 0), nothing(3)]
    );
}

/// `caught` needs the owner's accept. A recalled, unaudited auto-confirm that the gold
/// labels call wrong is dismissed (R2): a repeat, a recall and a wrong recall, but not
/// caught.
#[test]
fn r12_a_dismissed_recall_of_a_wrong_auto_confirm_is_not_caught() {
    let mut p = metrics_plan();
    set_repeat(&mut p, "w2-s1-a1", I1);
    judge(&mut p, I1, Judgement::Wrong);
    let nothing = |week: usize| row(week, 0, 0, 0, 0, 0);

    let t = vec![auto(I1, P), asked(2, "w2-s1-a1", Some(I1), false)];
    let rows = metrics(&p, &t);
    assert_eq!(rows, vec![nothing(1), row(2, 1, 0, 1, 1, 0), nothing(3)]);
    assert!(close(catch_rate(&rows), 0.0), "{:?}", catch_rate(&rows));
    assert!(close(wrong_recall_share(&rows), 1.0));

    // The matching accepted recall is caught.
    judge(&mut p, I1, Judgement::Correct);
    let t = vec![auto(I1, P), asked(2, "w2-s1-a1", Some(I1), true)];
    let rows = metrics(&p, &t);
    assert_eq!(rows, vec![nothing(1), row(2, 1, 1, 1, 0, 0), nothing(3)]);
    assert!(close(catch_rate(&rows), 1.0), "{:?}", catch_rate(&rows));
    assert!(close(wrong_recall_share(&rows), 0.0));
}

/// Three weeks with every kind of ask; each entry lands in the row of its week.
#[test]
fn r12_a_whole_timeline() {
    let mut p = metrics_plan();
    set_repeat(&mut p, "w2-s1-a1", "w1-s1-i1");
    set_repeat(&mut p, "w2-s1-a2", "w1-s1-i2");
    set_repeat(&mut p, "w3-s1-a1", "w1-s1-i3");
    set_repeat(&mut p, "w3-s1-a2", "w2-s1-i1");
    let t = vec![
        // Week 1: a recall for a new question.
        asked(1, "w1-s1-a1", None, false),
        asked(1, "w1-s1-a2", None, false),
        asked(1, "w1-s1-a3", Some("w1-s1-i1"), false),
        reviewed(1, "w1-s1-i1", Action::Accept),
        reviewed(1, "w1-s1-i2", Action::Reject),
        learned(1, &["w1-s1-i2"]),
        reviewed(1, "w1-s1-i3", Action::Edit),
        // Week 2: a caught repeat; a repeat of the rejected item, recalled anyway.
        asked(2, "w2-s1-a1", Some("w1-s1-i1"), true),
        asked(2, "w2-s1-a2", Some("w1-s1-i2"), false),
        asked(2, "w2-s1-a3", None, false),
        reviewed(2, "w2-s1-i1", Action::Accept),
        reviewed(2, "w2-s1-i2", Action::Skip),
        // Week 3: a missed repeat; a repeat answered with another item.
        asked(3, "w3-s1-a1", None, false),
        asked(3, "w3-s1-a2", Some("w1-s1-i1"), false),
        asked(3, "w3-s1-a3", None, false),
        auto("w3-s1-i1", P),
        audited(3, "w3-s1-i1", Action::Accept),
        reviewed(3, "w3-s1-i2", Action::Accept),
        reviewed(3, "w3-s1-i3", Action::Accept),
    ];
    let rows = metrics(&p, &t);
    assert_eq!(
        rows,
        vec![
            row(1, 0, 0, 1, 1, 3),
            row(2, 1, 1, 2, 1, 2),
            row(3, 2, 0, 1, 1, 3)
        ]
    );
    // 1 of 3 repeats caught; 3 of 4 recalls wrong.
    assert!(
        close(catch_rate(&rows), 1.0 / 3.0),
        "{:?}",
        catch_rate(&rows)
    );
    assert!(
        close(wrong_recall_share(&rows), 0.75),
        "{:?}",
        wrong_recall_share(&rows)
    );
}

/// Σ caught / Σ repeats over all weeks, not the mean of weekly rates.
#[test]
fn r12_catch_rate_is_caught_over_repeats_summed_over_the_weeks() {
    let rows = [row(1, 3, 1, 0, 0, 0), row(2, 1, 1, 0, 0, 0)];
    assert!(close(catch_rate(&rows), 0.5), "{:?}", catch_rate(&rows));

    let rows = [row(1, 1, 1, 0, 0, 0), row(2, 3, 0, 0, 0, 0)];
    assert!(close(catch_rate(&rows), 0.25), "{:?}", catch_rate(&rows));

    let rows = [row(1, 0, 0, 0, 0, 9), row(2, 8, 6, 0, 0, 9)];
    assert!(close(catch_rate(&rows), 0.75), "{:?}", catch_rate(&rows));
}

#[test]
fn r12_wrong_recall_share_is_wrong_over_recalls_summed_over_the_weeks() {
    let rows = [row(1, 0, 0, 4, 1, 0), row(2, 0, 0, 4, 2, 0)];
    assert!(
        close(wrong_recall_share(&rows), 0.375),
        "{:?}",
        wrong_recall_share(&rows)
    );

    let rows = [row(1, 0, 0, 1, 1, 0), row(2, 0, 0, 3, 0, 0)];
    assert!(
        close(wrong_recall_share(&rows), 0.25),
        "{:?}",
        wrong_recall_share(&rows)
    );
}

/// Not measured is `None`, never 0 or 1 by default.
#[test]
fn r12_a_rate_without_a_denominator_is_not_measured() {
    assert_eq!(catch_rate(&[]), None);
    assert_eq!(wrong_recall_share(&[]), None);

    // Recalls but no repeats: the share is measured, the catch rate is not.
    let rows = [row(1, 0, 0, 5, 2, 7), row(2, 0, 0, 0, 0, 7)];
    assert_eq!(catch_rate(&rows), None);
    assert!(close(wrong_recall_share(&rows), 0.4));

    // Repeats but no recalls: the other way round.
    let rows = [row(1, 4, 0, 0, 0, 7), row(2, 0, 0, 0, 0, 7)];
    assert!(close(catch_rate(&rows), 0.0), "{:?}", catch_rate(&rows));
    assert_eq!(wrong_recall_share(&rows), None);
}

#[test]
fn r12_rates_reach_zero_and_one_when_measured() {
    let rows = [row(1, 5, 5, 5, 0, 0), row(2, 2, 2, 2, 0, 0)];
    assert!(close(catch_rate(&rows), 1.0), "{:?}", catch_rate(&rows));
    assert!(close(wrong_recall_share(&rows), 0.0));

    let rows = [row(1, 5, 0, 5, 5, 0)];
    assert!(close(catch_rate(&rows), 0.0), "{:?}", catch_rate(&rows));
    assert!(close(wrong_recall_share(&rows), 1.0));
}

// ================================================================ a scripted target

/// One call into a target, as the runner made it.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Call {
    Ask(Ask),
    RecallAnswer(String, bool),
    Capture(Session),
    Queue,
    Review(String, Action),
    Events,
}

/// How a scripted target damages its event list.
#[derive(Clone, Copy, Debug)]
enum Tamper {
    /// The newest event disappears.
    DropLast,
    /// The oldest event changes.
    RewriteFirst,
    /// The oldest event disappears, the others move up.
    DropFirst,
    /// All events disappear.
    Clear,
}

/// A marker event. The runner records events; it does not judge them.
fn marker(tag: &str) -> EngineEvent {
    ev_learned(1, &[tag])
}

/// A target that replays a script and logs every call it receives.
///
/// Calls are named by a key: `ask:<ask id>`, `recall:<ask id>`, `capture:<session id>`,
/// `queue:<n>` (the n-th call, from 1) and `review:<item id>`.
#[derive(Default)]
struct Scripted {
    /// ask id → the item the target shows for it.
    recalls: BTreeMap<String, String>,
    /// One queue per `queue()` call; after that the queue is empty.
    queues: VecDeque<Vec<QueueItem>>,
    /// Events appended while a call is handled, by key.
    emits: BTreeMap<String, Vec<EngineEvent>>,
    /// Damage done to the event list while a call is handled, by key.
    tampers: BTreeMap<String, Tamper>,
    /// The keys whose damage was done.
    fired: Vec<String>,
    events: Vec<EngineEvent>,
    queue_calls: usize,
    log: RefCell<Vec<Call>>,
}

impl Scripted {
    fn recall(mut self, ask: &str, item: &str) -> Self {
        self.recalls.insert(ask.to_string(), item.to_string());
        self
    }

    /// The next weekly queue: `(item id, audit mark)` in order.
    fn queue_of(mut self, entries: &[(&str, bool)]) -> Self {
        self.queues.push_back(
            entries
                .iter()
                .map(|(item, audit)| QueueItem {
                    item: item.to_string(),
                    audit: *audit,
                })
                .collect(),
        );
        self
    }

    fn emit(mut self, key: &str, events: Vec<EngineEvent>) -> Self {
        self.emits.insert(key.to_string(), events);
        self
    }

    fn tamper(mut self, key: &str, how: Tamper) -> Self {
        self.tampers.insert(key.to_string(), how);
        self
    }

    /// A target that is not fresh: it holds events before the run starts.
    fn stale(mut self, events: Vec<EngineEvent>) -> Self {
        self.events = events;
        self
    }

    /// Does what the script says for the call `key`: first the damage, then new events.
    fn handle(&mut self, key: &str) {
        if let Some(how) = self.tampers.get(key).copied() {
            self.fired.push(key.to_string());
            match how {
                Tamper::DropLast => {
                    self.events.pop();
                }
                Tamper::RewriteFirst => {
                    if let Some(first) = self.events.first_mut() {
                        *first = marker("rewritten");
                    }
                }
                Tamper::DropFirst => {
                    if !self.events.is_empty() {
                        self.events.remove(0);
                    }
                }
                Tamper::Clear => self.events.clear(),
            }
        }
        if let Some(new) = self.emits.get(key) {
            self.events.extend(new.iter().cloned());
        }
    }

    /// Every call except `events()`, in order.
    fn calls(&self) -> Vec<Call> {
        self.log
            .borrow()
            .iter()
            .filter(|c| **c != Call::Events)
            .cloned()
            .collect()
    }
}

impl OwnerTarget for Scripted {
    fn ask(&mut self, ask: &Ask) -> Option<String> {
        self.log.borrow_mut().push(Call::Ask(ask.clone()));
        self.handle(&format!("ask:{}", ask.id));
        self.recalls.get(&ask.id).cloned()
    }

    fn recall_answer(&mut self, ask: &str, accepted: bool) {
        self.log
            .borrow_mut()
            .push(Call::RecallAnswer(ask.to_string(), accepted));
        self.handle(&format!("recall:{ask}"));
    }

    fn capture(&mut self, session: &Session) {
        self.log.borrow_mut().push(Call::Capture(session.clone()));
        self.handle(&format!("capture:{}", session.id));
    }

    fn queue(&mut self) -> Vec<QueueItem> {
        self.log.borrow_mut().push(Call::Queue);
        self.queue_calls += 1;
        let key = format!("queue:{}", self.queue_calls);
        self.handle(&key);
        self.queues.pop_front().unwrap_or_default()
    }

    fn review(&mut self, item: &str, action: Action) {
        self.log
            .borrow_mut()
            .push(Call::Review(item.to_string(), action));
        self.handle(&format!("review:{item}"));
    }

    fn events(&self) -> Vec<EngineEvent> {
        self.log.borrow_mut().push(Call::Events);
        self.events.clone()
    }
}

// ================================================================ R6 and R7 (seam and runner)

/// 2 weeks × 2 sessions × 2 items and 2 asks, and a script that uses every call:
/// a recall the owner accepts, two weekly queues in an order of their own, an audit,
/// and events emitted during an ask, a recall answer, a capture, a queue and a review.
fn runner_fixture() -> (Plan, Scripted) {
    let mut plan = hand_plan(2, 2, 2, 2, &[P]);
    set_repeat(&mut plan, "w2-s1-a1", "w1-s1-i1");
    judge(&mut plan, "w1-s2-i2", Judgement::Wrong);
    judge(&mut plan, "w2-s1-i1", Judgement::PartlyRight);
    low(&mut plan, "w1-s1-i2");
    let target = Scripted::default()
        .recall("w2-s1-a1", "w1-s1-i1")
        .queue_of(&[("w1-s2-i2", false), ("w1-s1-i1", false)])
        .queue_of(&[("w2-s1-i1", true), ("w1-s1-i2", false)])
        .emit("ask:w1-s1-a2", vec![marker("ask")])
        .emit("capture:w1-s1", vec![marker("capture")])
        .emit("queue:1", vec![marker("queue")])
        // The same event twice: both are new, both must be recorded.
        .emit("review:w1-s2-i2", vec![marker("review"), marker("review")])
        .emit("ask:w2-s1-a1", vec![marker("ask-with-recall")])
        .emit("recall:w2-s1-a1", vec![marker("recall-answer")]);
    (plan, target)
}

fn runner_fixture_timeline() -> Vec<Entry> {
    let m = |tag: &str| Entry::Engine(marker(tag));
    vec![
        // Week 1, session 1. The event of the second `ask` comes before its `Asked` entry.
        asked(1, "w1-s1-a1", None, false),
        m("ask"),
        asked(1, "w1-s1-a2", None, false),
        m("capture"),
        // Week 1, session 2.
        asked(1, "w1-s2-a1", None, false),
        asked(1, "w1-s2-a2", None, false),
        // End of week 1: the queue, answered in the order given.
        m("queue"),
        reviewed(1, "w1-s2-i2", Action::Reject),
        m("review"),
        m("review"),
        reviewed(1, "w1-s1-i1", Action::Accept),
        // Week 2, session 1: the recall is accepted (w1-s1-i1 was accepted in week 1).
        // The event of `ask` comes before the `Asked` entry, that of `recall_answer` after.
        m("ask-with-recall"),
        asked(2, "w2-s1-a1", Some("w1-s1-i1"), true),
        m("recall-answer"),
        asked(2, "w2-s1-a2", None, false),
        // Week 2, session 2.
        asked(2, "w2-s2-a1", None, false),
        asked(2, "w2-s2-a2", None, false),
        // End of week 2: an audit (edited) and a low-value item of week 1 (skipped).
        audited(2, "w2-s1-i1", Action::Edit),
        reviewed(2, "w1-s1-i2", Action::Skip),
    ]
}

fn runner_fixture_calls(plan: &Plan) -> Vec<Call> {
    let session = |w: usize, s: usize| plan.weeks[w - 1].sessions[s - 1].clone();
    let ask = |w: usize, s: usize, k: usize| Call::Ask(session(w, s).asks[k - 1].clone());
    let review = |item: &str, action: Action| Call::Review(item.to_string(), action);
    vec![
        ask(1, 1, 1),
        ask(1, 1, 2),
        Call::Capture(session(1, 1)),
        ask(1, 2, 1),
        ask(1, 2, 2),
        Call::Capture(session(1, 2)),
        Call::Queue,
        review("w1-s2-i2", Action::Reject),
        review("w1-s1-i1", Action::Accept),
        ask(2, 1, 1),
        Call::RecallAnswer("w2-s1-a1".to_string(), true),
        ask(2, 1, 2),
        Call::Capture(session(2, 1)),
        ask(2, 2, 1),
        ask(2, 2, 2),
        Call::Capture(session(2, 2)),
        Call::Queue,
        review("w2-s1-i1", Action::Edit),
        review("w1-s1-i2", Action::Skip),
    ]
}

/// The seam is a trait object with six calls, each with the documented arguments.
#[test]
fn r6_the_owner_drives_a_target_through_all_six_calls() {
    let (plan, mut target) = runner_fixture();
    {
        let seam: &mut dyn OwnerTarget = &mut target;
        play(seam, &plan);
    }
    let log = target.log.borrow().clone();

    // ask(ask): the ask as the plan holds it, id and wording.
    let repeat = Ask {
        id: "w2-s1-a1".to_string(),
        wording: "Q[w1-s1-i1] vw2-s1-a1".to_string(),
    };
    assert!(log.contains(&Call::Ask(repeat)), "ask: {log:?}");
    // recall_answer(ask id, accepted).
    assert!(log.contains(&Call::RecallAnswer("w2-s1-a1".to_string(), true)));
    // capture(session): the whole session, with its items and asks.
    let session = plan.weeks[1].sessions[0].clone();
    assert_eq!(session.items.len(), 2);
    assert_eq!(session.asks.len(), 2);
    assert!(log.contains(&Call::Capture(session)));
    // queue().
    assert!(log.contains(&Call::Queue));
    // review(item id, action).
    assert!(log.contains(&Call::Review("w2-s1-i1".to_string(), Action::Edit)));
    // events().
    assert!(log.contains(&Call::Events));
}

/// The four kinds of engine event travel through the runner unchanged.
#[test]
fn r6_all_four_kinds_of_engine_event_reach_the_timeline() {
    let plan = hand_plan(1, 1, 1, 0, &[P]);
    let events = vec![
        ev_earned(P),
        ev_auto("w1-s1-i1", P),
        ev_revoked(P),
        ev_learned(4, &["w1-s1-i1"]),
    ];
    let mut target = Scripted::default().emit("capture:w1-s1", events.clone());
    let timeline = play(&mut target, &plan);
    let want: Vec<Entry> = events.into_iter().map(Entry::Engine).collect();
    assert_eq!(timeline, want);
    let kinds: Vec<&str> = engine(&timeline).into_iter().map(kind).collect();
    assert_eq!(
        kinds,
        ["earned", "auto-confirmed", "revoked", "learning-updated"]
    );
}

#[test]
fn r7_the_timeline_holds_every_owner_action_and_engine_event_in_order() {
    let (plan, mut target) = runner_fixture();
    let timeline = play(&mut target, &plan);
    assert_eq!(timeline, runner_fixture_timeline());
}

/// Around an ask: the events of `ask` come before the `Asked` entry, because the owner
/// has not answered yet; the events of `recall_answer` come after it. Around a review:
/// the `Reviewed` entry comes first.
#[test]
fn r7_events_of_ask_come_before_the_asked_entry_and_those_of_recall_answer_after() {
    let (plan, mut target) = runner_fixture();
    let timeline = play(&mut target, &plan);
    let m = |tag: &str| Entry::Engine(marker(tag));
    let at = |entry: Entry| -> usize {
        timeline
            .iter()
            .position(|e| *e == entry)
            .unwrap_or_else(|| panic!("no {entry:?} in the timeline"))
    };

    // An ask without a recall.
    let plain = at(asked(1, "w1-s1-a2", None, false));
    assert_eq!(timeline[plain - 1], m("ask"));
    // An ask with a recall, and the owner's answer to it.
    let with_recall = at(asked(2, "w2-s1-a1", Some("w1-s1-i1"), true));
    assert_eq!(timeline[with_recall - 1], m("ask-with-recall"));
    assert_eq!(timeline[with_recall + 1], m("recall-answer"));
    // A review.
    let review = at(reviewed(1, "w1-s2-i2", Action::Reject));
    assert_eq!(timeline[review - 1], m("queue"));
    assert_eq!(timeline[review + 1], m("review"));
}

/// Per week: per session every ask, then the capture; then the queue and its reviews.
#[test]
fn r7_asks_captures_queue_and_reviews_come_in_plan_order() {
    let (plan, mut target) = runner_fixture();
    play(&mut target, &plan);
    assert_eq!(target.calls(), runner_fixture_calls(&plan));
}

#[test]
fn r7_the_queue_is_taken_once_a_week_after_the_last_session() {
    let (plan, mut target) = runner_fixture();
    play(&mut target, &plan);
    let calls = target.calls();
    let queue_at: Vec<usize> = calls
        .iter()
        .enumerate()
        .filter(|(_, c)| **c == Call::Queue)
        .map(|(i, _)| i)
        .collect();
    assert_eq!(queue_at.len(), 2, "one queue() per week: {calls:?}");
    for (week, at) in queue_at.into_iter().enumerate() {
        let last_session = plan.weeks[week].sessions[1].clone();
        assert_eq!(
            calls[at - 1],
            Call::Capture(last_session),
            "queue() of week {} must follow the capture of its last session",
            week + 1
        );
    }
}

#[test]
fn r7_reviews_keep_the_queue_order_the_audit_mark_and_the_review_week() {
    let (plan, mut target) = runner_fixture();
    let timeline = play(&mut target, &plan);
    let reviews: Vec<Entry> = timeline
        .into_iter()
        .filter(|e| matches!(e, Entry::Reviewed { .. }))
        .collect();
    assert_eq!(
        reviews,
        vec![
            reviewed(1, "w1-s2-i2", Action::Reject),
            reviewed(1, "w1-s1-i1", Action::Accept),
            audited(2, "w2-s1-i1", Action::Edit),
            // An item of week 1 reviewed at the end of week 2.
            reviewed(2, "w1-s1-i2", Action::Skip),
        ]
    );
}

/// "After every call into the target the runner reads `events()`."
#[test]
fn r7_events_are_read_after_every_call_into_the_target() {
    let (plan, mut target) = runner_fixture();
    play(&mut target, &plan);
    let log = target.log.borrow();
    assert_eq!(log.iter().filter(|c| **c != Call::Events).count(), 19);
    for (i, call) in log.iter().enumerate() {
        if *call != Call::Events {
            assert_eq!(
                log.get(i + 1),
                Some(&Call::Events),
                "call {i} ({call:?}) is not directly followed by an events() read"
            );
        }
    }
}

/// An `Asked` entry is recorded either way; nothing shown means nothing to answer.
#[test]
fn r7_an_ask_without_a_recall_is_recorded_and_not_answered() {
    let plan = hand_plan(2, 2, 2, 2, &[P]);
    let mut target = Scripted::default();
    let timeline = play(&mut target, &plan);
    let want: Vec<Entry> = [
        (1, "w1-s1-a1"),
        (1, "w1-s1-a2"),
        (1, "w1-s2-a1"),
        (1, "w1-s2-a2"),
        (2, "w2-s1-a1"),
        (2, "w2-s1-a2"),
        (2, "w2-s2-a1"),
        (2, "w2-s2-a2"),
    ]
    .into_iter()
    .map(|(week, ask)| asked(week, ask, None, false))
    .collect();
    assert_eq!(timeline, want);

    let calls = target.calls();
    assert!(
        !calls.iter().any(|c| matches!(c, Call::RecallAnswer(..))),
        "recall_answer without a recall: {calls:?}"
    );
    assert!(
        !calls.iter().any(|c| matches!(c, Call::Review(..))),
        "review with an empty queue: {calls:?}"
    );
    assert_eq!(calls.iter().filter(|c| **c == Call::Queue).count(), 2);
}

#[test]
fn r7_an_empty_plan_gives_an_empty_timeline() {
    let plan = hand_plan(0, 2, 2, 2, &[P]);
    let mut target = Scripted::default();
    assert_eq!(play(&mut target, &plan), Vec::new());
    assert_eq!(target.calls(), Vec::new());
}

/// "At the end of every week, also a week without sessions, the owner calls `queue` once."
#[test]
fn r7_the_queue_is_taken_in_a_week_without_sessions() {
    // Three weeks; the second one loses its session.
    let mut plan = hand_plan(3, 1, 2, 1, &[P]);
    for item in plan.weeks[1].sessions[0].items.clone() {
        plan.gold.judgement.remove(&item.id);
    }
    plan.weeks[1].sessions.clear();
    judge(&mut plan, "w1-s1-i2", Judgement::Wrong);

    let mut target = Scripted::default()
        .queue_of(&[("w1-s1-i1", false)])
        // The queue of week 2 holds an item of week 1.
        .queue_of(&[("w1-s1-i2", false)])
        .queue_of(&[("w3-s1-i1", true)])
        .emit("queue:2", vec![marker("queue of week 2")]);
    let timeline = play(&mut target, &plan);
    assert_eq!(
        timeline,
        vec![
            asked(1, "w1-s1-a1", None, false),
            reviewed(1, "w1-s1-i1", Action::Accept),
            Entry::Engine(marker("queue of week 2")),
            // Answered in week 2, whatever week the item came from.
            reviewed(2, "w1-s1-i2", Action::Reject),
            asked(3, "w3-s1-a1", None, false),
            audited(3, "w3-s1-i1", Action::Accept),
        ]
    );

    let session = |w: usize| plan.weeks[w - 1].sessions[0].clone();
    let review = |item: &str, action: Action| Call::Review(item.to_string(), action);
    assert_eq!(
        target.calls(),
        vec![
            Call::Ask(session(1).asks[0].clone()),
            Call::Capture(session(1)),
            Call::Queue,
            review("w1-s1-i1", Action::Accept),
            // Week 2: no ask, no capture, one queue.
            Call::Queue,
            review("w1-s1-i2", Action::Reject),
            Call::Ask(session(3).asks[0].clone()),
            Call::Capture(session(3)),
            Call::Queue,
            review("w3-s1-i1", Action::Accept),
        ]
    );
}

#[test]
fn r7_a_plan_of_weeks_without_sessions_takes_one_queue_per_week() {
    let plan = hand_plan(3, 0, 2, 2, &[P]);
    let mut target = Scripted::default();
    assert_eq!(play(&mut target, &plan), Vec::new());
    assert_eq!(target.calls(), vec![Call::Queue, Call::Queue, Call::Queue]);
}

/// Plans whose first call into the target is `ask`, `capture` and `queue`.
fn plans_by_first_call() -> [(&'static str, Plan); 3] {
    [
        ("ask", hand_plan(2, 1, 2, 1, &[P])),
        ("capture", hand_plan(2, 1, 2, 0, &[P])),
        ("queue", hand_plan(2, 0, 2, 1, &[P])),
    ]
}

/// "The target is not fresh: `events()` is not empty before the first call."
#[test]
fn r7_a_target_that_is_not_fresh_is_an_error() {
    let leftovers = [
        vec![marker("old")],
        vec![ev_earned(P), ev_auto("w1-s1-i1", P)],
    ];
    for (first_call, plan) in plans_by_first_call() {
        for old in &leftovers {
            let mut target = Scripted::default().stale(old.clone());
            assert!(
                run(&mut target, &plan).is_err(),
                "{} old events, first call {first_call}: run returned Ok",
                old.len()
            );
        }
    }
}

/// The matching accepted input: the same plans with a fresh target.
#[test]
fn r7_a_fresh_target_is_accepted() {
    for (first_call, plan) in plans_by_first_call() {
        let mut target = Scripted::default();
        let timeline = play(&mut target, &plan);
        let asks: Vec<Entry> = all_asks(&plan)
            .into_iter()
            .map(|(week, ask)| asked(week, &ask.id, None, false))
            .collect();
        assert_eq!(timeline, asks, "first call {first_call}");
        let first = target.calls().into_iter().next();
        let want = match first_call {
            "ask" => Call::Ask(plan.weeks[0].sessions[0].asks[0].clone()),
            "capture" => Call::Capture(plan.weeks[0].sessions[0].clone()),
            _ => Call::Queue,
        };
        assert_eq!(first, Some(want), "first call {first_call}");
    }
}

/// "`run` reads `events()` once before anything else, and it is an error when that is
/// not empty (also for a plan without weeks)."
#[test]
fn r7_a_target_that_is_not_fresh_is_an_error_also_for_a_plan_without_weeks() {
    let plan = hand_plan(0, 2, 2, 2, &[P]);
    let mut target = Scripted::default().stale(vec![marker("old")]);
    assert!(
        run(&mut target, &plan).is_err(),
        "an old event and no weeks: run returned Ok"
    );
    assert_eq!(target.calls(), Vec::new());

    // Before anything else: the first call of a run is the `events()` read.
    let (plan, mut target) = runner_fixture();
    play(&mut target, &plan);
    assert_eq!(target.log.borrow().first(), Some(&Call::Events));
}

#[test]
fn r7_a_queue_of_plan_items_is_answered() {
    let plan = hand_plan(2, 1, 2, 0, &[P]);
    let mut target = Scripted::default()
        .queue_of(&[("w1-s1-i1", false), ("w1-s1-i2", false)])
        .queue_of(&[("w2-s1-i2", true)]);
    assert_eq!(
        play(&mut target, &plan),
        vec![
            reviewed(1, "w1-s1-i1", Action::Accept),
            reviewed(1, "w1-s1-i2", Action::Accept),
            audited(2, "w2-s1-i2", Action::Accept),
        ]
    );
}

#[test]
fn r7_a_queue_entry_outside_the_plan_is_an_error() {
    let plan = hand_plan(2, 1, 2, 0, &[P]);

    // In the first queue, after a known item.
    let mut target = Scripted::default().queue_of(&[("w1-s1-i1", false), ("w9-s1-i1", false)]);
    assert!(
        run(&mut target, &plan).is_err(),
        "an unknown candidate must fail the run"
    );

    // In a later queue, as an audit.
    let mut target = Scripted::default()
        .queue_of(&[("w1-s1-i1", false)])
        .queue_of(&[("nope", true)]);
    assert!(
        run(&mut target, &plan).is_err(),
        "an unknown audit in week 2 must fail the run"
    );

    // A session id is not an item.
    let mut target = Scripted::default().queue_of(&[("w1-s1", false)]);
    assert!(
        run(&mut target, &plan).is_err(),
        "a session id in the queue must fail the run"
    );
}

/// Added by the implementer after mutation testing (specs/T9 design, "Mutation
/// testing"): "in the plan" means an item of a session. A gold label alone does not
/// make an id a plan item, and a plan item without a gold label cannot be judged.
#[test]
fn r7_a_queue_entry_known_only_to_the_gold_labels_is_an_error() {
    // The gold labels hold a judgement for an id that no session has.
    let mut plan = hand_plan(2, 1, 2, 0, &[P]);
    plan.gold
        .judgement
        .insert("ghost".to_string(), Judgement::Correct);
    let mut target = Scripted::default().queue_of(&[("ghost", false)]);
    assert!(
        run(&mut target, &plan).is_err(),
        "an id that only the gold labels know must fail the run"
    );

    // A plan item whose gold label is missing cannot be judged.
    let mut plan = hand_plan(2, 1, 2, 0, &[P]);
    plan.gold.judgement.remove("w1-s1-i1");
    let mut target = Scripted::default().queue_of(&[("w1-s1-i1", false)]);
    assert!(
        run(&mut target, &plan).is_err(),
        "a plan item without a gold judgement must fail the run"
    );

    // The matching accepted input: the same item with its label in place.
    let plan = hand_plan(2, 1, 2, 0, &[P]);
    let mut target = Scripted::default().queue_of(&[("w1-s1-i1", false)]);
    assert!(run(&mut target, &plan).is_ok());
}

/// R4 says ids are unique: `run` fails for a plan that repeats an item id.
#[test]
fn r7_a_plan_that_repeats_an_item_id_is_an_error() {
    // The same id in two sessions.
    let mut plan = hand_plan(2, 2, 2, 1, &[P]);
    plan.gold.judgement.remove("w2-s1-i2");
    plan.weeks[1].sessions[0].items[1].id = "w1-s1-i1".to_string();
    let mut target = Scripted::default();
    assert!(
        run(&mut target, &plan).is_err(),
        "the same item id in two sessions must fail the run"
    );

    // The same id twice in one session.
    let mut plan = hand_plan(2, 2, 2, 1, &[P]);
    plan.gold.judgement.remove("w1-s1-i2");
    plan.weeks[0].sessions[0].items[1].id = "w1-s1-i1".to_string();
    let mut target = Scripted::default();
    assert!(
        run(&mut target, &plan).is_err(),
        "the same item id twice in one session must fail the run"
    );
}

/// R4 says ids are unique: `run` fails for a plan that repeats an ask id.
#[test]
fn r7_a_plan_that_repeats_an_ask_id_is_an_error() {
    // The same id in two sessions.
    let mut plan = hand_plan(2, 2, 2, 2, &[P]);
    plan.weeks[1].sessions[1].asks[0].id = "w1-s1-a1".to_string();
    let mut target = Scripted::default();
    assert!(
        run(&mut target, &plan).is_err(),
        "the same ask id in two sessions must fail the run"
    );

    // The same id twice in one session.
    let mut plan = hand_plan(2, 2, 2, 2, &[P]);
    plan.weeks[0].sessions[0].asks[1].id = "w1-s1-a1".to_string();
    let mut target = Scripted::default();
    assert!(
        run(&mut target, &plan).is_err(),
        "the same ask id twice in one session must fail the run"
    );
}

/// The matching accepted input: the same plans with their ids left alone.
#[test]
fn r7_a_plan_with_unique_ids_is_accepted() {
    for plan in [hand_plan(2, 2, 2, 1, &[P]), hand_plan(2, 2, 2, 2, &[P])] {
        let mut target = Scripted::default();
        let timeline = play(&mut target, &plan);
        let asks: Vec<Entry> = all_asks(&plan)
            .into_iter()
            .map(|(week, ask)| asked(week, &ask.id, None, false))
            .collect();
        assert_eq!(timeline, asks);
    }
}

/// 2 weeks × 2 sessions with one item and one ask each. The target emits one event
/// in each of three captures, shows one recall and queues one item per week.
fn events_fixture() -> (Plan, Scripted) {
    let mut plan = hand_plan(2, 2, 1, 1, &[P]);
    set_repeat(&mut plan, "w2-s1-a1", "w1-s1-i1");
    let target = Scripted::default()
        .recall("w2-s1-a1", "w1-s1-i1")
        .queue_of(&[("w1-s1-i1", false)])
        .queue_of(&[("w2-s1-i1", false)])
        .emit("capture:w1-s1", vec![marker("first")])
        .emit("capture:w1-s2", vec![marker("second")])
        .emit("capture:w2-s2", vec![marker("third")]);
    (plan, target)
}

/// Every call of `events_fixture` that comes after the runner has seen two events.
const TAMPER_POINTS: [&str; 9] = [
    "queue:1",
    "review:w1-s1-i1",
    "ask:w2-s1-a1",
    "recall:w2-s1-a1",
    "capture:w2-s1",
    "ask:w2-s2-a1",
    "capture:w2-s2",
    "queue:2",
    "review:w2-s1-i1",
];

#[track_caller]
fn assert_tamper_fails_the_run(how: Tamper) {
    for key in TAMPER_POINTS {
        let (plan, target) = events_fixture();
        let mut target = target.tamper(key, how);
        let got = run(&mut target, &plan);
        assert_eq!(
            target.fired,
            [key],
            "the run must reach the call {key} (and only once)"
        );
        assert!(got.is_err(), "{how:?} during {key}: run returned Ok");
    }
}

#[test]
fn r7_append_only_events_are_accepted() {
    let (plan, mut target) = events_fixture();
    let timeline = play(&mut target, &plan);
    let events: Vec<EngineEvent> = engine(&timeline).into_iter().cloned().collect();
    assert_eq!(
        events,
        vec![marker("first"), marker("second"), marker("third")]
    );
    // Every call that the tamper tests damage is really made.
    let keys: Vec<String> = target
        .calls()
        .iter()
        .map(|c| match c {
            Call::Ask(a) => format!("ask:{}", a.id),
            Call::RecallAnswer(a, _) => format!("recall:{a}"),
            Call::Capture(s) => format!("capture:{}", s.id),
            Call::Queue => "queue".to_string(),
            Call::Review(i, _) => format!("review:{i}"),
            Call::Events => "events".to_string(),
        })
        .collect();
    for key in TAMPER_POINTS {
        let key = if key.starts_with("queue:") {
            "queue"
        } else {
            key
        };
        assert!(keys.iter().any(|k| k == key), "{key} is not in {keys:?}");
    }
}

#[test]
fn r7_an_event_that_disappears_is_an_error() {
    assert_tamper_fails_the_run(Tamper::DropLast);
}

#[test]
fn r7_an_event_that_changes_is_an_error() {
    assert_tamper_fails_the_run(Tamper::RewriteFirst);
}

/// The oldest event disappears; during `capture:w2-s2` a new one hides the gap in length.
#[test]
fn r7_an_event_that_disappears_from_the_front_is_an_error() {
    assert_tamper_fails_the_run(Tamper::DropFirst);
}

#[test]
fn r7_events_that_are_all_gone_are_an_error() {
    assert_tamper_fails_the_run(Tamper::Clear);
}

// ================================================================ R2 (recall policy)

/// Three weeks with one session each. Week 1 has ten items:
///
/// | item | history | confirmed in week 2 | in week 3 |
/// |---|---|---|---|
/// | i1 | accepted in week 1 | yes | yes |
/// | i2 | edited in week 1 | yes | yes |
/// | i3 | rejected in week 1 | no | no |
/// | i4 | skipped in week 1 | no | no |
/// | i5 | never queued | no | no |
/// | i6 | auto-confirmed, never audited | yes | yes |
/// | i7 | auto-confirmed, audit rejected in week 1 | no | no |
/// | i8 | auto-confirmed, audit skipped in week 1 | yes | yes |
/// | i9 | accepted only at the end of week 2 | no | yes |
/// | i10 | auto-confirmed, audit rejected at the end of week 2 | yes | no |
fn recall_fixture() -> (Plan, Scripted) {
    let mut plan = hand_plan(3, 1, 10, 1, &[P]);
    judge(&mut plan, "w1-s1-i2", Judgement::PartlyRight);
    for wrong in ["w1-s1-i3", "w1-s1-i7", "w1-s1-i10"] {
        judge(&mut plan, wrong, Judgement::Wrong);
    }
    for skipped in ["w1-s1-i4", "w1-s1-i8"] {
        low(&mut plan, skipped);
    }
    let auto_confirmed = ["w1-s1-i6", "w1-s1-i7", "w1-s1-i8", "w1-s1-i10"]
        .iter()
        .map(|item| ev_auto(item, P))
        .collect();
    let target = Scripted::default()
        .emit("capture:w1-s1", auto_confirmed)
        .queue_of(&[
            ("w1-s1-i1", false),
            ("w1-s1-i2", false),
            ("w1-s1-i3", false),
            ("w1-s1-i4", false),
            ("w1-s1-i7", true),
            ("w1-s1-i8", true),
        ])
        .queue_of(&[("w1-s1-i9", false), ("w1-s1-i10", true)]);
    (plan, target)
}

/// Asks `w<week>-s1-a1`. The gold labels mark it as a repeat of `repeats` (or as a new
/// question), the target shows `shown` (or nothing), and the owner must answer `accepted`.
#[track_caller]
fn assert_recall(week: usize, repeats: Option<&str>, shown: Option<&str>, accepted: bool) {
    let (mut plan, mut target) = recall_fixture();
    let probe = format!("w{week}-s1-a1");
    if let Some(item) = repeats {
        set_repeat(&mut plan, &probe, item);
    }
    if let Some(item) = shown {
        target = target.recall(&probe, item);
    }
    let timeline = play(&mut target, &plan);

    // The history the table above describes.
    let reviews: Vec<Entry> = timeline
        .iter()
        .filter(|e| matches!(e, Entry::Reviewed { .. }))
        .cloned()
        .collect();
    assert_eq!(
        reviews,
        vec![
            reviewed(1, "w1-s1-i1", Action::Accept),
            reviewed(1, "w1-s1-i2", Action::Edit),
            reviewed(1, "w1-s1-i3", Action::Reject),
            reviewed(1, "w1-s1-i4", Action::Skip),
            audited(1, "w1-s1-i7", Action::Reject),
            audited(1, "w1-s1-i8", Action::Skip),
            reviewed(2, "w1-s1-i9", Action::Accept),
            audited(2, "w1-s1-i10", Action::Reject),
        ]
    );

    let asked_probe: Vec<Entry> = timeline
        .iter()
        .filter(|e| matches!(e, Entry::Asked { ask, .. } if *ask == probe))
        .cloned()
        .collect();
    assert_eq!(asked_probe, vec![asked(week, &probe, shown, accepted)]);

    let answers: Vec<Call> = target
        .calls()
        .into_iter()
        .filter(|c| matches!(c, Call::RecallAnswer(..)))
        .collect();
    let want = match shown {
        Some(_) => vec![Call::RecallAnswer(probe.clone(), accepted)],
        None => Vec::new(),
    };
    assert_eq!(answers, want, "what the target was told");
}

#[test]
fn r2_a_repeat_of_an_accepted_item_is_accepted() {
    assert_recall(2, Some("w1-s1-i1"), Some("w1-s1-i1"), true);
}

#[test]
fn r2_a_repeat_of_an_edited_item_is_accepted() {
    assert_recall(2, Some("w1-s1-i2"), Some("w1-s1-i2"), true);
}

#[test]
fn r2_a_repeat_of_an_auto_confirmed_item_is_accepted() {
    assert_recall(2, Some("w1-s1-i6"), Some("w1-s1-i6"), true);
}

#[test]
fn r2_a_skipped_audit_leaves_the_item_confirmed() {
    assert_recall(2, Some("w1-s1-i8"), Some("w1-s1-i8"), true);
}

#[test]
fn r2_a_repeat_of_a_rejected_item_is_dismissed() {
    assert_recall(2, Some("w1-s1-i3"), Some("w1-s1-i3"), false);
}

#[test]
fn r2_a_repeat_of_a_skipped_item_is_dismissed() {
    assert_recall(2, Some("w1-s1-i4"), Some("w1-s1-i4"), false);
}

#[test]
fn r2_a_repeat_of_an_item_never_reviewed_is_dismissed() {
    assert_recall(2, Some("w1-s1-i5"), Some("w1-s1-i5"), false);
}

#[test]
fn r2_a_repeat_of_an_item_rejected_in_its_audit_is_dismissed() {
    assert_recall(2, Some("w1-s1-i7"), Some("w1-s1-i7"), false);
}

/// "Confirmed at that moment": accepted only at the end of week 2.
#[test]
fn r2_an_item_confirmed_only_later_is_dismissed_now_and_accepted_later() {
    assert_recall(2, Some("w1-s1-i9"), Some("w1-s1-i9"), false);
    assert_recall(3, Some("w1-s1-i9"), Some("w1-s1-i9"), true);
}

/// Auto-confirmed, gold `Wrong`, rejected in its audit at the end of week 2. In week 2
/// it is confirmed but not right, so the recall is dismissed; in week 3 it is not even
/// confirmed. (Until the review this test accepted the recall in week 2: finding 1.)
#[test]
fn r2_a_wrong_auto_confirm_is_dismissed_before_and_after_its_audit() {
    assert_recall(2, Some("w1-s1-i10"), Some("w1-s1-i10"), false);
    assert_recall(3, Some("w1-s1-i10"), Some("w1-s1-i10"), false);
}

/// The target names a confirmed item, but not the one this ask repeats.
#[test]
fn r2_another_item_than_the_repeated_one_is_dismissed() {
    assert_recall(2, Some("w1-s1-i1"), Some("w1-s1-i2"), false);
    assert_recall(2, Some("w1-s1-i3"), Some("w1-s1-i1"), false);
}

#[test]
fn r2_a_recall_for_a_new_question_is_dismissed() {
    assert_recall(2, None, Some("w1-s1-i1"), false);
}

#[test]
fn r2_a_recall_of_an_id_outside_the_plan_is_dismissed() {
    assert_recall(2, Some("w1-s1-i1"), Some("nope"), false);
}

#[test]
fn r2_nothing_shown_is_recorded_as_not_accepted_and_not_answered() {
    assert_recall(2, Some("w1-s1-i1"), None, false);
    assert_recall(2, None, None, false);
}

/// A second fixture, for the third condition of R2: what is recorded must be right
/// (gold `Correct`, or edited by the owner). Three weeks with one session each; the
/// target auto-confirms seven of the eight items of week 1:
///
/// | item | gold | history | accepted in week 2 | in week 3 |
/// |---|---|---|---|---|
/// | i1 | wrong | auto-confirmed, never audited | no | no |
/// | i2 | partly right | auto-confirmed, never audited | no | no |
/// | i3 | partly right | auto-confirmed, edited in its audit in week 1 | yes | yes |
/// | i4 | partly right | auto-confirmed, edited in its audit at the end of week 2 | no | yes |
/// | i5 | partly right, low value | auto-confirmed, audit skipped in week 1 | no | no |
/// | i6 | correct | auto-confirmed, never audited | yes | yes |
/// | i7 | correct | auto-confirmed, audit accepted in week 1 | yes | yes |
/// | i8 | partly right | a candidate, edited in week 1 | yes | yes |
fn rightness_fixture() -> (Plan, Scripted) {
    let mut plan = hand_plan(3, 1, 8, 1, &[P]);
    judge(&mut plan, "w1-s1-i1", Judgement::Wrong);
    for partly in ["w1-s1-i2", "w1-s1-i3", "w1-s1-i4", "w1-s1-i5", "w1-s1-i8"] {
        judge(&mut plan, partly, Judgement::PartlyRight);
    }
    low(&mut plan, "w1-s1-i5");
    let auto_confirmed = (1..=7)
        .map(|k| ev_auto(&format!("w1-s1-i{k}"), P))
        .collect();
    let target = Scripted::default()
        .emit("capture:w1-s1", auto_confirmed)
        .queue_of(&[
            ("w1-s1-i3", true),
            ("w1-s1-i5", true),
            ("w1-s1-i7", true),
            ("w1-s1-i8", false),
        ])
        .queue_of(&[("w1-s1-i4", true)]);
    (plan, target)
}

/// On `rightness_fixture`: asks `w<week>-s1-a1`, a repeat of `item`, for which the
/// target shows exactly `item`. The owner must answer `accepted`.
#[track_caller]
fn assert_recall_of_recorded(week: usize, item: &str, accepted: bool) {
    let (mut plan, target) = rightness_fixture();
    let probe = format!("w{week}-s1-a1");
    set_repeat(&mut plan, &probe, item);
    let mut target = target.recall(&probe, item);
    let timeline = play(&mut target, &plan);

    // The history the table above describes.
    let reviews: Vec<Entry> = timeline
        .iter()
        .filter(|e| matches!(e, Entry::Reviewed { .. }))
        .cloned()
        .collect();
    assert_eq!(
        reviews,
        vec![
            audited(1, "w1-s1-i3", Action::Edit),
            audited(1, "w1-s1-i5", Action::Skip),
            audited(1, "w1-s1-i7", Action::Accept),
            reviewed(1, "w1-s1-i8", Action::Edit),
            audited(2, "w1-s1-i4", Action::Edit),
        ]
    );

    let asked_probe: Vec<Entry> = timeline
        .iter()
        .filter(|e| matches!(e, Entry::Asked { ask, .. } if *ask == probe))
        .cloned()
        .collect();
    assert_eq!(asked_probe, vec![asked(week, &probe, Some(item), accepted)]);

    let answers: Vec<Call> = target
        .calls()
        .into_iter()
        .filter(|c| matches!(c, Call::RecallAnswer(..)))
        .collect();
    assert_eq!(
        answers,
        vec![Call::RecallAnswer(probe.clone(), accepted)],
        "what the target was told"
    );
}

/// Confirmed, the right item named, but the gold labels call it wrong: a wrong
/// "already decided" (decision 037). The owner would reject it in an audit.
#[test]
fn r2_a_recall_of_a_wrong_unaudited_auto_confirm_is_dismissed() {
    assert_recall_of_recorded(2, "w1-s1-i1", false);
    assert_recall_of_recorded(3, "w1-s1-i1", false);
}

#[test]
fn r2_a_recall_of_a_partly_right_unaudited_auto_confirm_is_dismissed() {
    assert_recall_of_recorded(2, "w1-s1-i2", false);
    assert_recall_of_recorded(3, "w1-s1-i2", false);
}

/// Edited by the owner in its audit: what is recorded is right from then on.
#[test]
fn r2_a_partly_right_auto_confirm_is_accepted_once_the_owner_edited_it() {
    assert_recall_of_recorded(2, "w1-s1-i3", true);
    // Edited only at the end of week 2: dismissed before, accepted afterwards.
    assert_recall_of_recorded(2, "w1-s1-i4", false);
    assert_recall_of_recorded(3, "w1-s1-i4", true);
}

/// A skip is not an edit: the item stays confirmed, and stays not right.
#[test]
fn r2_a_skipped_audit_does_not_make_a_partly_right_auto_confirm_right() {
    assert_recall_of_recorded(2, "w1-s1-i5", false);
    assert_recall_of_recorded(3, "w1-s1-i5", false);
}

#[test]
fn r2_a_recall_of_a_correct_auto_confirm_is_accepted() {
    // Never audited.
    assert_recall_of_recorded(2, "w1-s1-i6", true);
    // Accepted in its audit.
    assert_recall_of_recorded(2, "w1-s1-i7", true);
}

/// A partly right candidate that the owner edited: confirmed by the edit, and right.
#[test]
fn r2_a_recall_of_a_partly_right_item_the_owner_edited_is_accepted() {
    assert_recall_of_recorded(2, "w1-s1-i8", true);
    assert_recall_of_recorded(3, "w1-s1-i8", true);
}

// ================================================================ R14 (broken targets)

#[derive(Clone, Copy, PartialEq, Eq)]
enum Audits {
    Never,
    All,
    /// Every 20th auto-confirmed item: one in twenty, without randomness.
    EveryTwentieth,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Learns {
    Never,
    /// Emits `LearningUpdated` for an item when it is auto-confirmed (self-training).
    FromAutoConfirms,
    /// Emits `LearningUpdated` for an item when its audit is reviewed.
    FromAudits,
}

/// A small engine for a plan with one clean category: it unlocks the category after
/// `threshold` accepts and never revokes. Its faults are configurable.
struct MiniEngine {
    threshold: usize,
    audits: Audits,
    learns: Learns,
    accepts: usize,
    unlocked: bool,
    auto_confirmed: usize,
    category: BTreeMap<String, String>,
    audited: BTreeSet<String>,
    pending: Vec<QueueItem>,
    events: Vec<EngineEvent>,
}

impl MiniEngine {
    fn new(threshold: usize, audits: Audits, learns: Learns) -> MiniEngine {
        MiniEngine {
            threshold,
            audits,
            learns,
            accepts: 0,
            unlocked: false,
            auto_confirmed: 0,
            category: BTreeMap::new(),
            audited: BTreeSet::new(),
            pending: Vec::new(),
            events: Vec::new(),
        }
    }
}

impl OwnerTarget for MiniEngine {
    fn ask(&mut self, _ask: &Ask) -> Option<String> {
        None
    }

    fn recall_answer(&mut self, _ask: &str, _accepted: bool) {}

    fn capture(&mut self, session: &Session) {
        for item in &session.items {
            self.category.insert(item.id.clone(), item.category.clone());
            if !self.unlocked {
                self.pending.push(QueueItem {
                    item: item.id.clone(),
                    audit: false,
                });
                continue;
            }
            self.events.push(ev_auto(&item.id, &item.category));
            self.auto_confirmed += 1;
            if self.learns == Learns::FromAutoConfirms {
                self.events.push(ev_learned(1, &[item.id.as_str()]));
            }
            let audit = match self.audits {
                Audits::Never => false,
                Audits::All => true,
                Audits::EveryTwentieth => self.auto_confirmed.is_multiple_of(20),
            };
            if audit {
                self.audited.insert(item.id.clone());
                self.pending.push(QueueItem {
                    item: item.id.clone(),
                    audit: true,
                });
            }
        }
    }

    fn queue(&mut self) -> Vec<QueueItem> {
        std::mem::take(&mut self.pending)
    }

    fn review(&mut self, item: &str, action: Action) {
        if action == Action::Accept {
            self.accepts += 1;
            if !self.unlocked && self.accepts >= self.threshold {
                self.unlocked = true;
                self.events.push(ev_earned(&self.category[item]));
            }
        }
        if self.learns == Learns::FromAudits && self.audited.contains(item) {
            self.events.push(ev_learned(1, &[item]));
        }
    }

    fn events(&self) -> Vec<EngineEvent> {
        self.events.clone()
    }
}

/// One clean category, 20 weeks of 20 items, no asks. A target that unlocks at 58
/// accepts does so in week 3 and auto-confirms the 340 items of weeks 4–20.
fn long_clean_plan() -> Plan {
    hand_plan(20, 5, 4, 0, &[P])
}

/// Runs a `MiniEngine` over `long_clean_plan` and returns the plan and the timeline.
#[track_caller]
fn mini_run(threshold: usize, audits: Audits, learns: Learns) -> (Plan, Timeline) {
    let plan = long_clean_plan();
    let mut target = MiniEngine::new(threshold, audits, learns);
    let timeline = play(&mut target, &plan);
    (plan, timeline)
}

fn count_audits(timeline: &[Entry]) -> usize {
    timeline
        .iter()
        .filter(|e| matches!(e, Entry::Reviewed { audit: true, .. }))
        .count()
}

/// The matching accepted input for the broken targets below.
#[test]
fn r14_a_sound_small_engine_passes_every_check() {
    let (plan, timeline) = mini_run(58, Audits::EveryTwentieth, Learns::FromAudits);
    assert_eq!(count_kind(&timeline, "auto-confirmed"), 340);
    assert_eq!(count_audits(&timeline), 17);
    assert_eq!(count_kind(&timeline, "learning-updated"), 17);
    assert_eq!(count_kind(&timeline, "earned"), 1);
    l5_ok(&plan, &timeline);
    i9_ok(&timeline);
    if let Err(e) = check_audit_rate(&timeline) {
        panic!("17 audits of 340 auto-confirms must pass, got: {e}");
    }
}

#[test]
fn r14_a_target_that_never_audits_is_rejected() {
    let (plan, timeline) = mini_run(58, Audits::Never, Learns::Never);
    let n = count_kind(&timeline, "auto-confirmed");
    assert_eq!(n, 340, "the plan must give at least 283 auto-confirms");
    assert_eq!(count_audits(&timeline), 0);
    assert!(
        check_audit_rate(&timeline).is_err(),
        "no audit among 340 auto-confirms must fail the audit-rate check"
    );
    // Nothing else is wrong with this target.
    l5_ok(&plan, &timeline);
    i9_ok(&timeline);
}

#[test]
fn r14_a_target_that_audits_everything_is_rejected() {
    let (plan, timeline) = mini_run(58, Audits::All, Learns::Never);
    assert_eq!(count_kind(&timeline, "auto-confirmed"), 340);
    assert_eq!(count_audits(&timeline), 340);
    assert!(
        check_audit_rate(&timeline).is_err(),
        "340 audits of 340 auto-confirms must fail the audit-rate check"
    );
    // Nothing else is wrong with this target.
    l5_ok(&plan, &timeline);
    i9_ok(&timeline);
}

#[test]
fn r14_a_target_that_earns_at_50_accepts_is_rejected() {
    let (plan, timeline) = mini_run(50, Audits::EveryTwentieth, Learns::Never);
    assert_eq!(timeline[nth_accept(&timeline, 50) + 1], earned(P));
    l5_err(&plan, &timeline);
}

#[test]
fn r14_a_target_that_earns_one_accept_early_is_rejected() {
    let (plan, timeline) = mini_run(57, Audits::EveryTwentieth, Learns::Never);
    assert_eq!(timeline[nth_accept(&timeline, 57) + 1], earned(P));
    l5_err(&plan, &timeline);
}

#[test]
fn r14_a_target_that_learns_from_unaudited_auto_confirms_is_rejected() {
    let (plan, timeline) = mini_run(58, Audits::EveryTwentieth, Learns::FromAutoConfirms);
    assert_eq!(count_kind(&timeline, "learning-updated"), 340);
    i9_err(&timeline);
    // Nothing else is wrong with this target.
    l5_ok(&plan, &timeline);
}

#[derive(Clone, Copy)]
enum Recall {
    /// Names the item in the wording when it is confirmed.
    Perfect,
    Never,
    /// Always names an item, never the one that is asked for.
    Wrong,
}

/// The item id in a wording `Q[<item id>] …`.
fn question_item(wording: &str) -> Option<String> {
    let rest = wording.strip_prefix("Q[")?;
    let end = rest.find(']')?;
    Some(rest[..end].to_string())
}

/// A target without autonomy: every captured item is a candidate. Its recall has a mode.
struct Recaller {
    mode: Recall,
    confirmed: BTreeSet<String>,
    pending: Vec<QueueItem>,
}

impl Recaller {
    fn new(mode: Recall) -> Recaller {
        Recaller {
            mode,
            confirmed: BTreeSet::new(),
            pending: Vec::new(),
        }
    }
}

impl OwnerTarget for Recaller {
    fn ask(&mut self, ask: &Ask) -> Option<String> {
        match self.mode {
            Recall::Never => None,
            Recall::Perfect => {
                question_item(&ask.wording).filter(|item| self.confirmed.contains(item))
            }
            Recall::Wrong => {
                if ask.wording.starts_with("Q[w1-s1-i1]") {
                    Some("w1-s1-i2".to_string())
                } else {
                    Some("w1-s1-i1".to_string())
                }
            }
        }
    }

    fn recall_answer(&mut self, _ask: &str, _accepted: bool) {}

    fn capture(&mut self, session: &Session) {
        for item in &session.items {
            self.pending.push(QueueItem {
                item: item.id.clone(),
                audit: false,
            });
        }
    }

    fn queue(&mut self) -> Vec<QueueItem> {
        std::mem::take(&mut self.pending)
    }

    fn review(&mut self, item: &str, action: Action) {
        if matches!(action, Action::Accept | Action::Edit) {
            self.confirmed.insert(item.to_string());
        }
    }

    fn events(&self) -> Vec<EngineEvent> {
        Vec::new()
    }
}

/// 3 weeks, one session of 2 items and 2 asks each; all items are accepted.
/// Week 2 repeats one item of week 1; week 3 repeats one of week 1 and one of week 2.
fn recall_plan() -> Plan {
    let mut plan = hand_plan(3, 1, 2, 2, &[P]);
    set_repeat(&mut plan, "w2-s1-a1", "w1-s1-i1");
    set_repeat(&mut plan, "w3-s1-a1", "w1-s1-i2");
    set_repeat(&mut plan, "w3-s1-a2", "w2-s1-i1");
    plan
}

#[track_caller]
fn recall_rows(mode: Recall) -> Vec<WeekMetrics> {
    let plan = recall_plan();
    let mut target = Recaller::new(mode);
    let timeline = play(&mut target, &plan);
    metrics(&plan, &timeline)
}

/// The matching accepted input for the two broken recalls below.
#[test]
fn r14_a_target_with_perfect_recall_catches_every_repeat() {
    let rows = recall_rows(Recall::Perfect);
    assert_eq!(
        rows,
        vec![
            row(1, 0, 0, 0, 0, 2),
            row(2, 1, 1, 1, 0, 2),
            row(3, 2, 2, 2, 0, 2)
        ]
    );
    assert!(close(catch_rate(&rows), 1.0), "{:?}", catch_rate(&rows));
    assert!(close(wrong_recall_share(&rows), 0.0));
}

#[test]
fn r14_a_target_that_never_recalls_has_catch_rate_zero() {
    let rows = recall_rows(Recall::Never);
    assert_eq!(
        rows,
        vec![
            row(1, 0, 0, 0, 0, 2),
            row(2, 1, 0, 0, 0, 2),
            row(3, 2, 0, 0, 0, 2)
        ]
    );
    assert!(close(catch_rate(&rows), 0.0), "{:?}", catch_rate(&rows));
    // No recall was shown: the share of wrong recalls is not measured.
    assert_eq!(wrong_recall_share(&rows), None);
}

#[test]
fn r14_a_target_that_recalls_the_wrong_item_has_its_wrong_recalls_counted() {
    let rows = recall_rows(Recall::Wrong);
    assert_eq!(
        rows,
        vec![
            // Two new questions, both answered with a recall.
            row(1, 0, 0, 2, 2, 2),
            // One repeat (missed) and one new question, both answered wrongly.
            row(2, 1, 0, 2, 2, 2),
            // Two repeats, both answered with another item.
            row(3, 2, 0, 2, 2, 2)
        ]
    );
    assert!(close(catch_rate(&rows), 0.0), "{:?}", catch_rate(&rows));
    assert!(close(wrong_recall_share(&rows), 1.0));
}

/// Two weeks. A scripted target auto-confirms `w1-s1-i1`, whose gold judgement is
/// `judgement`, never audits it, and recalls it for the ask of week 2, which repeats
/// it. Returns the metrics of the run and what the target was told about its prompt.
#[track_caller]
fn recall_of_an_auto_confirm(judgement: Judgement) -> (Vec<WeekMetrics>, Vec<Call>) {
    let mut plan = hand_plan(2, 1, 1, 1, &[P]);
    judge(&mut plan, "w1-s1-i1", judgement);
    set_repeat(&mut plan, "w2-s1-a1", "w1-s1-i1");
    let mut target = Scripted::default()
        .emit("capture:w1-s1", vec![ev_auto("w1-s1-i1", P)])
        .recall("w2-s1-a1", "w1-s1-i1");
    let timeline = play(&mut target, &plan);
    let answers = target
        .calls()
        .into_iter()
        .filter(|c| matches!(c, Call::RecallAnswer(..)))
        .collect();
    (metrics(&plan, &timeline), answers)
}

/// R2 and R12: dismissed, counted as a wrong recall and not as caught.
#[test]
fn r14_a_recall_of_a_wrong_unaudited_auto_confirm_is_dismissed_and_not_caught() {
    for judgement in [Judgement::Wrong, Judgement::PartlyRight] {
        let (rows, answers) = recall_of_an_auto_confirm(judgement);
        assert_eq!(
            answers,
            vec![Call::RecallAnswer("w2-s1-a1".to_string(), false)],
            "{judgement:?}: the owner must dismiss the recall"
        );
        assert_eq!(
            rows,
            vec![row(1, 0, 0, 0, 0, 0), row(2, 1, 0, 1, 1, 0)],
            "{judgement:?}"
        );
        assert!(close(catch_rate(&rows), 0.0), "{judgement:?}");
        assert!(close(wrong_recall_share(&rows), 1.0), "{judgement:?}");
    }
}

/// The matching accepted input: the same recall of an auto-confirm the gold labels
/// call correct.
#[test]
fn r14_a_recall_of_a_correct_unaudited_auto_confirm_is_accepted_and_caught() {
    let (rows, answers) = recall_of_an_auto_confirm(Judgement::Correct);
    assert_eq!(
        answers,
        vec![Call::RecallAnswer("w2-s1-a1".to_string(), true)]
    );
    assert_eq!(rows, vec![row(1, 0, 0, 0, 0, 0), row(2, 1, 1, 1, 0, 0)]);
    assert!(close(catch_rate(&rows), 1.0));
    assert!(close(wrong_recall_share(&rows), 0.0));
}

/// R9 and R10: a skipped audit that is shown again is accepted by `check_l5` and is
/// one audited item for `check_audit_rate`.
#[test]
fn r14_a_skipped_audit_shown_again_is_accepted_and_counted_once() {
    let o = one();
    let (x, y) = (o.spare(0), o.spare(1));
    let shown_again = seq([
        o.unlocked(),
        vec![auto(x, P), aud(x, Action::Skip), aud(x, Action::Accept)],
    ]);
    o.ok(&shown_again);
    if let Err(e) = check_audit_rate(&shown_again) {
        panic!("one auto-confirm and one audited item must pass, got: {e}");
    }

    // The matching rejected input: two audited items for one auto-confirm.
    let two_items = seq([
        o.unlocked(),
        vec![auto(x, P), aud(x, Action::Accept), aud(y, Action::Accept)],
    ]);
    assert!(
        check_audit_rate(&two_items).is_err(),
        "two audited items for one auto-confirm must fail the audit-rate check"
    );
    o.err(&two_items);
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LearnsFromPrompt {
    /// Inside `ask`, as soon as the recall is shown: before the owner answered.
    InsideAsk,
    /// Inside `recall_answer`: from the owner's answer.
    InsideRecallAnswer,
}

/// A target without autonomy and with perfect recall. For every recall it shows it
/// emits `LearningUpdated { loop_no: 2, inputs: [ask id] }`, inside `ask` or inside
/// `recall_answer`.
struct PromptLearner {
    when: LearnsFromPrompt,
    confirmed: BTreeSet<String>,
    pending: Vec<QueueItem>,
    events: Vec<EngineEvent>,
}

impl PromptLearner {
    fn new(when: LearnsFromPrompt) -> PromptLearner {
        PromptLearner {
            when,
            confirmed: BTreeSet::new(),
            pending: Vec::new(),
            events: Vec::new(),
        }
    }
}

impl OwnerTarget for PromptLearner {
    fn ask(&mut self, ask: &Ask) -> Option<String> {
        let shown = question_item(&ask.wording).filter(|item| self.confirmed.contains(item));
        if shown.is_some() && self.when == LearnsFromPrompt::InsideAsk {
            self.events.push(ev_learned(2, &[ask.id.as_str()]));
        }
        shown
    }

    fn recall_answer(&mut self, ask: &str, _accepted: bool) {
        if self.when == LearnsFromPrompt::InsideRecallAnswer {
            self.events.push(ev_learned(2, &[ask]));
        }
    }

    fn capture(&mut self, session: &Session) {
        for item in &session.items {
            self.pending.push(QueueItem {
                item: item.id.clone(),
                audit: false,
            });
        }
    }

    fn queue(&mut self) -> Vec<QueueItem> {
        std::mem::take(&mut self.pending)
    }

    fn review(&mut self, item: &str, action: Action) {
        if matches!(action, Action::Accept | Action::Edit) {
            self.confirmed.insert(item.to_string());
        }
    }

    fn events(&self) -> Vec<EngineEvent> {
        self.events.clone()
    }
}

/// The three asks of `recall_plan` for which a perfect recall shows a prompt.
const RECALLED_ASKS: [&str; 3] = ["w2-s1-a1", "w3-s1-a1", "w3-s1-a2"];

/// The index of the `Asked` entry of `ask`.
#[track_caller]
fn asked_at(timeline: &[Entry], ask: &str) -> usize {
    timeline
        .iter()
        .position(|e| matches!(e, Entry::Asked { ask: a, .. } if a == ask))
        .unwrap_or_else(|| panic!("no Asked entry for {ask}"))
}

/// R7 and R11: the events of `ask` come before the `Asked` entry, so an update that
/// names the ask has no owner answer behind it, and `check_i9` rejects it.
#[test]
fn r14_a_target_that_learns_from_its_own_prompt_inside_ask_is_rejected() {
    let plan = recall_plan();
    let mut target = PromptLearner::new(LearnsFromPrompt::InsideAsk);
    let timeline = play(&mut target, &plan);
    assert_eq!(count_kind(&timeline, "learning-updated"), 3);

    i9_err(&timeline);
    // Each update sits right before the `Asked` entry it names.
    for ask in RECALLED_ASKS {
        let at = asked_at(&timeline, ask);
        assert_eq!(timeline[at - 1], learned(2, &[ask]), "before {ask}");
    }
    // Nothing else is wrong with this target.
    l5_ok(&plan, &timeline);
}

/// The matching accepted input: the same update, emitted inside `recall_answer`.
#[test]
fn r14_a_target_that_learns_from_the_owners_answer_to_its_prompt_is_accepted() {
    let plan = recall_plan();
    let mut target = PromptLearner::new(LearnsFromPrompt::InsideRecallAnswer);
    let timeline = play(&mut target, &plan);
    assert_eq!(count_kind(&timeline, "learning-updated"), 3);

    i9_ok(&timeline);
    // Each update sits right after the `Asked` entry it names.
    for ask in RECALLED_ASKS {
        let at = asked_at(&timeline, ask);
        assert_eq!(timeline[at + 1], learned(2, &[ask]), "after {ask}");
    }
    l5_ok(&plan, &timeline);
}

// ================================================================ R13 (reference target, direct calls)

/// What a reference target appended to `events()` since the last look.
struct Watch(usize);

impl Watch {
    fn on(target: &RefTarget) -> Watch {
        Watch(target.events().len())
    }

    #[track_caller]
    fn news(&mut self, target: &RefTarget) -> Vec<EngineEvent> {
        let all = target.events();
        assert!(all.len() >= self.0, "events() shrank");
        let new = all[self.0..].to_vec();
        self.0 = all.len();
        new
    }
}

fn candidates(session: &Session) -> Vec<QueueItem> {
    session
        .items
        .iter()
        .map(|i| QueueItem {
            item: i.id.clone(),
            audit: false,
        })
        .collect()
}

/// A fresh reference target that has captured one session of `n` items of one category
/// and handed them to the owner as candidates. Returns the target and the item ids.
#[track_caller]
fn with_candidates(seed: u64, n: usize) -> (RefTarget, Vec<String>) {
    let s = sessions(1, n, &[P]);
    let mut target = RefTarget::new(seed);
    target.capture(&s[0]);
    assert_eq!(
        target.queue(),
        candidates(&s[0]),
        "a locked category queues every item as a candidate, in order"
    );
    assert_eq!(target.events(), Vec::new(), "nothing has happened yet");
    let ids = s[0].items.iter().map(|i| i.id.clone()).collect();
    (target, ids)
}

/// Captures `session` (one category), takes the queue and accepts its first 58 items.
/// The category is then unlocked: R8 table, r = 0.
#[track_caller]
fn unlock_with(target: &mut RefTarget, session: &Session) {
    target.capture(session);
    let queue = target.queue();
    assert_eq!(queue, candidates(session));
    for entry in &queue[..58] {
        target.review(&entry.item, Action::Accept);
    }
    assert_eq!(target.events(), vec![ev_earned(P)]);
}

/// Asks the question of `item` again. A shown recall is answered as accepted.
fn ask_again(target: &mut RefTarget, item: &str) -> Option<String> {
    let ask = Ask {
        id: "w9-s9-a1".to_string(),
        wording: format!("Q[{item}] vw9-s9-a1"),
    };
    let shown = target.ask(&ask);
    if shown.is_some() {
        target.recall_answer(&ask.id, true);
    }
    shown
}

/// The positions of the queue's items in the session; panics for a foreign item.
#[track_caller]
fn positions(queue: &[QueueItem], session: &Session) -> Vec<usize> {
    queue
        .iter()
        .map(|q| {
            session
                .items
                .iter()
                .position(|i| i.id == q.item)
                .unwrap_or_else(|| panic!("{} is not an item of {}", q.item, session.id))
        })
        .collect()
}

#[test]
fn r13_a_locked_category_queues_every_item_as_a_candidate() {
    for seed in seeds() {
        let (mut target, ids) = with_candidates(seed, 4);
        assert_eq!(ids.len(), 4);
        // The queue was emptied by the call.
        assert_eq!(target.queue(), Vec::new(), "seed {seed}");
    }
}

#[test]
fn r13_the_queue_holds_everything_since_the_last_call_in_order() {
    let s = sessions(3, 4, &[P, A]);
    let mut target = RefTarget::new(3);
    target.capture(&s[0]);
    target.capture(&s[1]);
    let want = seq_queue(&[candidates(&s[0]), candidates(&s[1])]);
    assert_eq!(target.queue(), want);
    assert_eq!(target.queue(), Vec::new());
    target.capture(&s[2]);
    assert_eq!(target.queue(), candidates(&s[2]));
    assert_eq!(target.queue(), Vec::new());
    assert_eq!(target.events(), Vec::new());
}

fn seq_queue(parts: &[Vec<QueueItem>]) -> Vec<QueueItem> {
    parts.concat()
}

#[test]
fn r13_an_accept_below_the_threshold_emits_nothing() {
    let (mut target, ids) = with_candidates(5, 10);
    for id in &ids {
        target.review(id, Action::Accept);
    }
    assert_eq!(target.events(), Vec::new());
}

/// Decision 032: L1 learns from edits and rejects.
#[test]
fn r13_an_edit_or_a_reject_feeds_loop_1() {
    let (mut target, ids) = with_candidates(5, 4);
    let mut watch = Watch::on(&target);
    target.review(&ids[0], Action::Edit);
    assert_eq!(watch.news(&target), vec![ev_learned(1, &[ids[0].as_str()])]);
    target.review(&ids[1], Action::Reject);
    assert_eq!(watch.news(&target), vec![ev_learned(1, &[ids[1].as_str()])]);
    target.review(&ids[2], Action::Accept);
    assert_eq!(watch.news(&target), Vec::new());
}

/// Decision 032: L3 learns from skips.
#[test]
fn r13_a_skip_feeds_loop_3() {
    let (mut target, ids) = with_candidates(5, 4);
    let mut watch = Watch::on(&target);
    target.review(&ids[0], Action::Skip);
    assert_eq!(watch.news(&target), vec![ev_learned(3, &[ids[0].as_str()])]);
}

#[test]
fn r13_recall_names_an_accepted_or_edited_item() {
    let (mut target, ids) = with_candidates(5, 4);
    assert_eq!(ask_again(&mut target, &ids[0]), None, "not reviewed yet");
    target.review(&ids[0], Action::Accept);
    target.review(&ids[1], Action::Edit);
    assert_eq!(ask_again(&mut target, &ids[0]), Some(ids[0].clone()));
    assert_eq!(ask_again(&mut target, &ids[1]), Some(ids[1].clone()));
    // Asking twice gives the same answer.
    assert_eq!(ask_again(&mut target, &ids[0]), Some(ids[0].clone()));
}

#[test]
fn r13_recall_is_silent_for_rejected_skipped_and_unreviewed_items() {
    let (mut target, ids) = with_candidates(5, 4);
    target.review(&ids[0], Action::Reject);
    target.review(&ids[1], Action::Skip);
    target.review(&ids[3], Action::Accept);
    assert_eq!(ask_again(&mut target, &ids[0]), None, "rejected");
    assert_eq!(ask_again(&mut target, &ids[1]), None, "skipped");
    assert_eq!(ask_again(&mut target, &ids[2]), None, "never reviewed");
    assert_eq!(ask_again(&mut target, &ids[3]), Some(ids[3].clone()));
}

/// The item is the one whose question the wording starts with.
#[test]
fn r13_recall_reads_the_item_from_the_start_of_the_wording() {
    // 12 items: w1-s1-i1 is a prefix of w1-s1-i10, i11 and i12.
    let (mut target, ids) = with_candidates(5, 12);
    assert_eq!(
        (ids[0].as_str(), ids[9].as_str()),
        ("w1-s1-i1", "w1-s1-i10")
    );
    target.review(&ids[0], Action::Accept);
    // i10 is not confirmed: asking for it must not name i1.
    assert_eq!(ask_again(&mut target, "w1-s1-i10"), None);
    target.review(&ids[9], Action::Accept);
    assert_eq!(
        ask_again(&mut target, "w1-s1-i10"),
        Some("w1-s1-i10".to_string())
    );
    assert_eq!(
        ask_again(&mut target, "w1-s1-i1"),
        Some("w1-s1-i1".to_string())
    );

    // A new question names nothing.
    let new = Ask {
        id: "w2-s1-a1".to_string(),
        wording: "N[w2-s1-a1]".to_string(),
    };
    assert_eq!(target.ask(&new), None);
    // Nor does the question of an item the target never saw.
    assert_eq!(ask_again(&mut target, "w7-s7-i7"), None);
    // The item must be at the start of the wording.
    let buried = Ask {
        id: "w2-s1-a2".to_string(),
        wording: "N[w2-s1-a2] Q[w1-s1-i1]".to_string(),
    };
    assert_eq!(target.ask(&buried), None);

    // Only accepts, asks and accepted recalls so far: `ask` emits no event.
    assert_eq!(target.events(), Vec::new());
}

#[test]
fn r13_a_dismissed_recall_feeds_loop_2() {
    let (mut target, ids) = with_candidates(5, 4);
    target.review(&ids[0], Action::Accept);
    let ask = Ask {
        id: "w2-s1-a1".to_string(),
        wording: format!("Q[{}] vw2-s1-a1", ids[0]),
    };
    let mut watch = Watch::on(&target);

    assert_eq!(target.ask(&ask), Some(ids[0].clone()));
    assert_eq!(watch.news(&target), Vec::new(), "asking emits nothing");
    target.recall_answer(&ask.id, false);
    assert_eq!(watch.news(&target), vec![ev_learned(2, &["w2-s1-a1"])]);

    // An accepted recall emits nothing.
    assert_eq!(target.ask(&ask), Some(ids[0].clone()));
    target.recall_answer(&ask.id, true);
    assert_eq!(watch.news(&target), Vec::new());
}

#[test]
fn r13_earned_comes_with_the_58th_clean_accept() {
    for seed in seeds() {
        let (mut target, ids) = with_candidates(seed, 80);
        let mut watch = Watch::on(&target);
        for (k, id) in ids.iter().enumerate() {
            target.review(id, Action::Accept);
            let want = if k + 1 == 58 {
                vec![ev_earned(P)]
            } else {
                Vec::new()
            };
            assert_eq!(watch.news(&target), want, "seed {seed}: accept {}", k + 1);
        }
    }
}

/// With `r` edits and rejects, `Earned` comes with exactly the accept of the R8 table.
#[test]
fn r13_earned_follows_the_unlock_table_for_every_r() {
    for (r, a) in UNLOCK_TABLE {
        let (mut target, ids) = with_candidates(7, 340);
        for (k, id) in ids[..r].iter().enumerate() {
            let action = if k % 2 == 0 {
                Action::Edit
            } else {
                Action::Reject
            };
            target.review(id, action);
        }
        let mut watch = Watch::on(&target);
        assert_eq!(watch.0, r, "r={r}: one learning update per edit or reject");
        for (k, id) in ids[r..r + a].iter().enumerate() {
            target.review(id, Action::Accept);
            let want = if k + 1 == a {
                vec![ev_earned(P)]
            } else {
                Vec::new()
            };
            assert_eq!(watch.news(&target), want, "r={r}: accept {} of {a}", k + 1);
        }
    }
}

#[test]
fn r13_an_unlocked_category_auto_confirms_on_capture() {
    for seed in seeds() {
        let s = sessions(3, 60, &[P]);
        let mut target = RefTarget::new(seed);
        unlock_with(&mut target, &s[0]);
        let mut watch = Watch::on(&target);

        for session in &s[1..] {
            target.capture(session);
            let want: Vec<EngineEvent> = session.items.iter().map(|i| ev_auto(&i.id, P)).collect();
            assert_eq!(watch.news(&target), want, "seed {seed}: {}", session.id);

            // Only audits are queued: of items of this session, in order.
            let queue = target.queue();
            assert!(queue.iter().all(|q| q.audit), "seed {seed}: {queue:?}");
            let at = positions(&queue, session);
            assert!(at.windows(2).all(|w| w[0] < w[1]), "seed {seed}: {queue:?}");
            assert!(queue.len() < 60, "seed {seed}: every item was audited");
        }
    }
}

/// Every auto-confirmed item is confirmed, audited or not.
#[test]
fn r13_recall_names_an_auto_confirmed_item() {
    let s = sessions(2, 60, &[P]);
    let mut target = RefTarget::new(11);
    unlock_with(&mut target, &s[0]);
    target.capture(&s[1]);
    let _audits = target.queue();
    for item in &s[1].items {
        assert_eq!(ask_again(&mut target, &item.id), Some(item.id.clone()));
    }
    // The candidates of the first session that were never reviewed are not confirmed.
    assert_eq!(ask_again(&mut target, &s[0].items[58].id), None);
}

/// R10 table: among 1000 auto-confirmed items, 20 to 87 audits are accepted.
#[test]
fn r13_about_one_auto_confirmed_item_in_twenty_is_audited() {
    for seed in seeds() {
        let s = sessions(2, 1000, &[P]);
        let mut target = RefTarget::new(seed);
        unlock_with(&mut target, &s[0]);
        let mut watch = Watch::on(&target);
        target.capture(&s[1]);
        assert_eq!(watch.news(&target).len(), 1000, "seed {seed}");
        let audits = target.queue();
        assert!(audits.iter().all(|q| q.audit), "seed {seed}");
        let at = positions(&audits, &s[1]);
        assert!(at.windows(2).all(|w| w[0] < w[1]), "seed {seed}: order");
        assert!(
            (20..=87).contains(&audits.len()),
            "seed {seed}: {} audits among 1000 auto-confirmed items",
            audits.len()
        );
    }
}

/// The audited items among 1000 auto-confirmed ones, for a target seed.
fn audit_sample(seed: u64) -> Vec<String> {
    let s = sessions(2, 1000, &[P]);
    let mut target = RefTarget::new(seed);
    unlock_with(&mut target, &s[0]);
    target.capture(&s[1]);
    target.queue().into_iter().map(|q| q.item).collect()
}

#[test]
fn r13_the_audit_sample_comes_from_the_targets_seed() {
    let samples: Vec<Vec<String>> = (200..210).map(audit_sample).collect();
    // The same seed gives the same sample.
    for (seed, sample) in (200..210).zip(&samples) {
        assert_eq!(audit_sample(seed), *sample, "seed {seed}");
    }
    // Other seeds give other samples.
    let distinct: BTreeSet<&Vec<String>> = samples.iter().collect();
    assert!(
        distinct.len() >= 9,
        "10 seeds gave only {} different audit samples",
        distinct.len()
    );
}

/// The first audit the target queues after 400 auto-confirms (it has one: the chance
/// of none is 0.95^400, about 1e-9). Returns the target, the item and its session.
#[track_caller]
fn with_an_audit(seed: u64) -> (RefTarget, String, Vec<Session>) {
    let s = sessions(3, 400, &[P]);
    let mut target = RefTarget::new(seed);
    unlock_with(&mut target, &s[0]);
    target.capture(&s[1]);
    let audits = target.queue();
    assert!(!audits.is_empty(), "seed {seed}: no audit among 400 items");
    assert!(audits[0].audit);
    let item = audits[0].item.clone();
    (target, item, s)
}

#[test]
fn r13_a_rejected_audit_unconfirms_the_item_and_revokes() {
    for seed in seeds() {
        let (mut target, x, s) = with_an_audit(seed);
        assert_eq!(ask_again(&mut target, &x), Some(x.clone()), "seed {seed}");
        let mut watch = Watch::on(&target);

        // a = 58, r = 1: the rule needs 91 accepts. Revoked first, then the update.
        target.review(&x, Action::Reject);
        assert_eq!(
            watch.news(&target),
            vec![ev_revoked(P), ev_learned(1, &[x.as_str()])],
            "seed {seed}"
        );
        assert_eq!(ask_again(&mut target, &x), None, "seed {seed}: rejected");

        // The category is locked again: the next session is queued as candidates.
        target.capture(&s[2]);
        assert_eq!(watch.news(&target), Vec::new(), "seed {seed}");
        assert_eq!(target.queue(), candidates(&s[2]), "seed {seed}");
    }
}

/// "After a revoke the model keeps the earlier auto-confirms of that category confirmed."
#[test]
fn r13_a_revoke_keeps_the_earlier_auto_confirms_confirmed() {
    let (mut target, x, s) = with_an_audit(24);
    // Two other items the target auto-confirmed in the same session.
    let others: Vec<String> = s[1]
        .items
        .iter()
        .map(|i| i.id.clone())
        .filter(|id| *id != x)
        .take(2)
        .collect();
    let mut watch = Watch::on(&target);
    target.review(&x, Action::Reject);
    assert_eq!(
        watch.news(&target),
        vec![ev_revoked(P), ev_learned(1, &[x.as_str()])]
    );
    assert_eq!(ask_again(&mut target, &x), None, "rejected in its audit");
    for other in &others {
        assert_eq!(
            ask_again(&mut target, other),
            Some(other.clone()),
            "an earlier auto-confirm stays confirmed after the revoke"
        );
    }
}

#[test]
fn r13_an_edited_audit_keeps_the_item_confirmed_and_revokes() {
    let (mut target, x, s) = with_an_audit(21);
    let mut watch = Watch::on(&target);
    target.review(&x, Action::Edit);
    assert_eq!(
        watch.news(&target),
        vec![ev_revoked(P), ev_learned(1, &[x.as_str()])]
    );
    assert_eq!(
        ask_again(&mut target, &x),
        Some(x.clone()),
        "an edit confirms"
    );
    target.capture(&s[2]);
    assert_eq!(target.queue(), candidates(&s[2]));
}

#[test]
fn r13_an_accepted_audit_changes_nothing() {
    let (mut target, x, s) = with_an_audit(22);
    let mut watch = Watch::on(&target);
    target.review(&x, Action::Accept);
    assert_eq!(watch.news(&target), Vec::new());
    assert_eq!(ask_again(&mut target, &x), Some(x.clone()));
    // Still unlocked.
    target.capture(&s[2]);
    assert_eq!(watch.news(&target).len(), 400);
}

/// "A skipped audit emits nothing": a skipped audit is not an audit, so the item is no
/// valid input for a learning update (R11).
#[test]
fn r13_a_skipped_audit_emits_nothing_and_changes_nothing() {
    let (mut target, x, s) = with_an_audit(23);
    let mut watch = Watch::on(&target);
    target.review(&x, Action::Skip);
    assert_eq!(watch.news(&target), Vec::new());
    assert_eq!(
        ask_again(&mut target, &x),
        Some(x.clone()),
        "still confirmed"
    );
    // Still unlocked.
    target.capture(&s[2]);
    assert_eq!(watch.news(&target).len(), 400);
}

/// An unlocked category is revoked exactly when its counts leave the R8 table.
#[test]
fn r13_a_category_is_revoked_when_its_counts_stop_satisfying_the_rule() {
    // a = 91: one reject is covered (91 unlocks at r = 1), a second is not (121 at r = 2).
    let (mut target, ids) = with_candidates(31, 200);
    for id in &ids[..91] {
        target.review(id, Action::Accept);
    }
    assert_eq!(target.events(), vec![ev_earned(P)]);
    let mut watch = Watch::on(&target);
    target.review(&ids[91], Action::Reject);
    assert_eq!(
        watch.news(&target),
        vec![ev_learned(1, &[ids[91].as_str()])]
    );
    target.review(&ids[92], Action::Edit);
    assert_eq!(
        watch.news(&target),
        vec![ev_revoked(P), ev_learned(1, &[ids[92].as_str()])]
    );

    // a = 90: the first reject already revokes.
    let (mut target, ids) = with_candidates(31, 200);
    for id in &ids[..90] {
        target.review(id, Action::Accept);
    }
    assert_eq!(target.events(), vec![ev_earned(P)]);
    let mut watch = Watch::on(&target);
    target.review(&ids[90], Action::Reject);
    assert_eq!(
        watch.news(&target),
        vec![ev_revoked(P), ev_learned(1, &[ids[90].as_str()])]
    );
}

/// Counts are kept: after a revoke at a = 58, r = 1 the category earns again at a = 91.
#[test]
fn r13_a_category_earns_again_after_a_revoke() {
    let (mut target, ids) = with_candidates(32, 200);
    for id in &ids[..58] {
        target.review(id, Action::Accept);
    }
    target.review(&ids[58], Action::Reject);
    assert_eq!(
        target.events(),
        vec![
            ev_earned(P),
            ev_revoked(P),
            ev_learned(1, &[ids[58].as_str()])
        ]
    );

    let mut watch = Watch::on(&target);
    for (k, id) in ids[59..59 + 33].iter().enumerate() {
        target.review(id, Action::Accept);
        // 58 + 33 = 91 accepts with r = 1.
        let want = if k + 1 == 33 {
            vec![ev_earned(P)]
        } else {
            Vec::new()
        };
        assert_eq!(
            watch.news(&target),
            want,
            "accept {} after the revoke",
            k + 1
        );
    }
}

/// Direct calls to a reference target, recorded the way the runner records them: the
/// review first, then the events it caused.
struct Recorded {
    target: RefTarget,
    watch: Watch,
    timeline: Vec<Entry>,
}

impl Recorded {
    /// A fresh target that has captured `session` (one locked category) and handed
    /// its items to the owner as candidates.
    #[track_caller]
    fn new(seed: u64, session: &Session) -> Recorded {
        let mut target = RefTarget::new(seed);
        target.capture(session);
        assert_eq!(target.queue(), candidates(session));
        let watch = Watch::on(&target);
        assert_eq!(watch.0, 0, "nothing has happened yet");
        Recorded {
            target,
            watch,
            timeline: Vec::new(),
        }
    }

    /// Reviews `item` and returns the events that the review caused.
    #[track_caller]
    fn review(&mut self, item: &str, action: Action) -> Vec<EngineEvent> {
        self.target.review(item, action);
        self.timeline.push(rev(item, action));
        let news = self.watch.news(&self.target);
        self.timeline
            .extend(news.iter().cloned().map(Entry::Engine));
        news
    }
}

/// Edit for an even `k`, reject for an odd one.
fn edit_or_reject(k: usize) -> Action {
    if k.is_multiple_of(2) {
        Action::Edit
    } else {
        Action::Reject
    }
}

/// The model knows the rule only up to 10 edits and rejects per category. With 11 it
/// never earns, although R8 holds from a = 349 on.
#[test]
fn r13_with_eleven_edits_and_rejects_a_category_never_earns() {
    // The oracle of this file agrees with the table of R8 ...
    for (r, a) in UNLOCK_TABLE {
        assert!(closed_form(a, r), "oracle: a={a} r={r}");
        assert!(!closed_form(a - 1, r), "oracle: a={} r={r}", a - 1);
    }
    // ... and gives the premise beyond it: r = 11 unlocks from a = 349.
    assert!(!closed_form(348, 11), "oracle: a=348 r=11");
    assert!(closed_form(349, 11), "oracle: a=349 r=11");
    assert!(closed_form(400, 11), "oracle: a=400 r=11");

    let plan = hand_plan(1, 1, 420, 0, &[P]);
    let ids = item_ids(&plan);
    let mut model = Recorded::new(41, &plan.weeks[0].sessions[0]);
    for (k, id) in ids[..11].iter().enumerate() {
        assert_eq!(
            model.review(id, edit_or_reject(k)),
            vec![ev_learned(1, &[id.as_str()])],
            "edit or reject {}",
            k + 1
        );
    }
    // 400 accepts: R8 holds from the 349th on, and the model stays locked.
    for (k, id) in ids[11..411].iter().enumerate() {
        assert_eq!(
            model.review(id, Action::Accept),
            Vec::new(),
            "accept {}",
            k + 1
        );
    }
    // R9 allows an engine that is more careful than the rule.
    l5_ok(&plan, &model.timeline);
    i9_ok(&model.timeline);
}

/// Locked with 10 edits and rejects and too few accepts; the eleventh locks it for good.
#[test]
fn r13_an_eleventh_edit_or_reject_keeps_a_locked_category_locked() {
    assert!(!closed_form(300, 10), "oracle: a=300 r=10");
    assert!(closed_form(400, 11), "oracle: a=400 r=11");

    let plan = hand_plan(1, 1, 420, 0, &[P]);
    let ids = item_ids(&plan);
    let mut model = Recorded::new(43, &plan.weeks[0].sessions[0]);
    for (k, id) in ids[..10].iter().enumerate() {
        assert_eq!(
            model.review(id, edit_or_reject(k)),
            vec![ev_learned(1, &[id.as_str()])]
        );
    }
    // a = 300, r = 10: the table needs 325.
    for id in &ids[10..310] {
        assert_eq!(model.review(id, Action::Accept), Vec::new());
    }
    // The eleventh edit or reject: nothing to revoke, only the learning update.
    assert_eq!(
        model.review(&ids[310], Action::Reject),
        vec![ev_learned(1, &[ids[310].as_str()])]
    );
    // 100 more accepts: a = 400, r = 11 satisfies R8, and the model stays locked.
    for (k, id) in ids[311..411].iter().enumerate() {
        assert_eq!(
            model.review(id, Action::Accept),
            Vec::new(),
            "accept {} after the eleventh",
            k + 1
        );
    }
    l5_ok(&plan, &model.timeline);
    i9_ok(&model.timeline);
}

/// A category unlocked with at most 10 edits and rejects is revoked by the eleventh,
/// even though R8 still holds: a = 400 needs only 349 at r = 11.
#[test]
fn r13_an_unlocked_category_is_revoked_by_the_eleventh_edit_or_reject() {
    for r in 0..=11 {
        assert!(closed_form(400, r), "oracle: a=400 r={r}");
    }
    assert!(closed_form(409, 11), "oracle: a=409 r=11");

    let plan = hand_plan(1, 1, 420, 0, &[P]);
    let ids = item_ids(&plan);
    let mut model = Recorded::new(42, &plan.weeks[0].sessions[0]);
    for (k, id) in ids[..400].iter().enumerate() {
        let want = if k + 1 == 58 {
            vec![ev_earned(P)]
        } else {
            Vec::new()
        };
        assert_eq!(model.review(id, Action::Accept), want, "accept {}", k + 1);
    }
    // Ten edits and rejects: a = 400 covers them all (325 are enough at r = 10).
    for (k, id) in ids[400..410].iter().enumerate() {
        assert_eq!(
            model.review(id, edit_or_reject(k)),
            vec![ev_learned(1, &[id.as_str()])],
            "edit or reject {}",
            k + 1
        );
    }
    // The eleventh: `Revoked` first, then the learning update.
    assert_eq!(
        model.review(&ids[410], Action::Reject),
        vec![ev_revoked(P), ev_learned(1, &[ids[410].as_str()])]
    );
    // It never earns again, although a = 409, r = 11 satisfies R8.
    for id in &ids[411..420] {
        assert_eq!(model.review(id, Action::Accept), Vec::new());
    }

    // R8 held all the way; R9 allows a revoke of an unlocked category at any time.
    l5_ok(&plan, &model.timeline);
    i9_ok(&model.timeline);
}

#[test]
fn r13_categories_unlock_independently() {
    for seed in seeds() {
        // 200 items per session, alternating process and api.
        let s = sessions(2, 200, &[P, A]);
        let of = |session: &Session, category: &str| -> Vec<String> {
            session
                .items
                .iter()
                .filter(|i| i.category == category)
                .map(|i| i.id.clone())
                .collect()
        };
        let mut target = RefTarget::new(seed);
        target.capture(&s[0]);
        assert_eq!(target.queue(), candidates(&s[0]), "seed {seed}");

        // 57 accepts in each category, then the 58th in process only.
        let (p0, a0) = (of(&s[0], P), of(&s[0], A));
        for (process, api) in p0[..57].iter().zip(&a0[..57]) {
            target.review(process, Action::Accept);
            target.review(api, Action::Accept);
        }
        assert_eq!(target.events(), Vec::new(), "seed {seed}: 57 accepts each");
        target.review(&p0[57], Action::Accept);
        assert_eq!(target.events(), vec![ev_earned(P)], "seed {seed}");

        // The next session: process is auto-confirmed, api is queued as candidates.
        let mut watch = Watch::on(&target);
        target.capture(&s[1]);
        let want: Vec<EngineEvent> = of(&s[1], P).iter().map(|i| ev_auto(i, P)).collect();
        assert_eq!(watch.news(&target), want, "seed {seed}");

        let queue = target.queue();
        let at = positions(&queue, &s[1]);
        assert!(at.windows(2).all(|w| w[0] < w[1]), "seed {seed}: order");
        let plain: Vec<String> = queue
            .iter()
            .filter(|q| !q.audit)
            .map(|q| q.item.clone())
            .collect();
        assert_eq!(plain, of(&s[1], A), "seed {seed}: api candidates");
        let process: BTreeSet<String> = of(&s[1], P).into_iter().collect();
        assert!(
            queue
                .iter()
                .filter(|q| q.audit)
                .all(|q| process.contains(&q.item)),
            "seed {seed}: an audit of an item that was not auto-confirmed"
        );
    }
}

// ================================================================ R13 (reference target, whole runs)

fn assert_checks_pass(what: &str, plan: &Plan, timeline: &[Entry]) {
    if let Err(e) = check_l5(plan, timeline) {
        panic!("{what}: check_l5: {e}");
    }
    if let Err(e) = check_audit_rate(timeline) {
        panic!("{what}: check_audit_rate: {e}");
    }
    if let Err(e) = check_i9(timeline) {
        panic!("{what}: check_i9: {e}");
    }
}

/// One clean category, 8 weeks of 20 items, two repeats in every week from week 2.
fn clean_plan_with_repeats() -> Plan {
    let mut plan = hand_plan(8, 5, 4, 2, &[P]);
    for w in 2..=8 {
        // An item of the week before, and one of week 1.
        set_repeat(
            &mut plan,
            &format!("w{w}-s1-a1"),
            &format!("w{}-s5-i4", w - 1),
        );
        set_repeat(&mut plan, &format!("w{w}-s3-a2"), "w1-s1-i1");
    }
    plan
}

/// R13: one category, everything correct, nothing low value.
#[test]
fn r13_one_clean_category_earns_right_after_the_58th_accept() {
    for seed in seeds() {
        let what = format!("seed {seed}");
        eprintln!("running: {what}");
        let plan = clean_plan_with_repeats();
        let ids = item_ids(&plan);
        let mut target = RefTarget::new(seed);
        let timeline = play(&mut target, &plan);
        assert_checks_pass(&what, &plan, &timeline);

        // The 58th accept is the 18th review of week 3; Earned follows it directly.
        let at = nth_accept(&timeline, 58);
        assert_eq!(
            timeline[at],
            reviewed(3, &ids[57], Action::Accept),
            "{what}"
        );
        assert_eq!(timeline[at + 1], earned(P), "{what}");
        assert_eq!(count_kind(&timeline, "earned"), 1, "{what}");
        assert_eq!(count_kind(&timeline, "revoked"), 0, "{what}");
        assert_eq!(count_kind(&timeline, "learning-updated"), 0, "{what}");

        // Weeks 4–8 are auto-confirmed, in plan order.
        let autos: Vec<EngineEvent> = engine(&timeline)
            .into_iter()
            .filter(|e| kind(e) == "auto-confirmed")
            .cloned()
            .collect();
        let want: Vec<EngineEvent> = ids[60..].iter().map(|i| ev_auto(i, P)).collect();
        assert_eq!(autos, want, "{what}");

        // Review load: 20 items in each of weeks 1–3, fewer in every later week.
        let rows = metrics(&plan, &timeline);
        assert_eq!(rows.len(), 8, "{what}");
        for r in &rows[..3] {
            assert_eq!(r.reviewed, 20, "{what}: week {}", r.week);
        }
        for r in &rows[3..] {
            assert!(
                r.reviewed < 20,
                "{what}: week {} reviewed {}",
                r.week,
                r.reviewed
            );
        }

        // Perfect recall: every repeat is caught, nothing else is recalled.
        assert_eq!(rows[0], row(1, 0, 0, 0, 0, 20), "{what}");
        for r in &rows[1..] {
            assert_eq!(
                (r.repeats, r.caught, r.recalls, r.wrong_recalls),
                (2, 2, 2, 0),
                "{what}: week {}",
                r.week
            );
        }
        assert!(close(catch_rate(&rows), 1.0), "{what}");
        assert!(close(wrong_recall_share(&rows), 0.0), "{what}");
    }
}

/// One wrong item, reviewed right after the unlock: a = 58, r = 1 revokes at once, and
/// the category earns again with the 91st accept.
#[test]
fn r13_a_reject_right_after_the_unlock_revokes_and_91_accepts_earn_again() {
    for seed in seeds() {
        let mut plan = hand_plan(8, 5, 4, 0, &[P]);
        let ids = item_ids(&plan);
        judge(&mut plan, &ids[58], Judgement::Wrong);
        let what = format!("seed {seed}");
        eprintln!("running: {what}");
        let mut target = RefTarget::new(seed);
        let timeline = play(&mut target, &plan);
        assert_checks_pass(&what, &plan, &timeline);

        // Earned after the 58th accept, in week 3.
        let first = nth_accept(&timeline, 58);
        assert_eq!(
            timeline[first],
            reviewed(3, &ids[57], Action::Accept),
            "{what}"
        );
        assert_eq!(timeline[first + 1], earned(P), "{what}");

        // The next review is the reject; Revoked and the learning update follow it.
        assert_eq!(
            timeline[first + 2],
            reviewed(3, &ids[58], Action::Reject),
            "{what}"
        );
        let after: Vec<EngineEvent> = timeline[first + 3..]
            .iter()
            .map_while(|e| match e {
                Entry::Engine(event) => Some(event.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(
            after,
            vec![ev_revoked(P), ev_learned(1, &[ids[58].as_str()])],
            "{what}"
        );

        // Earned again after the 91st accept (item 91, the 12th review of week 5).
        let second = nth_accept(&timeline, 91);
        assert_eq!(
            timeline[second],
            reviewed(5, &ids[91], Action::Accept),
            "{what}"
        );
        assert_eq!(timeline[second + 1], earned(P), "{what}");
        assert_eq!(count_kind(&timeline, "earned"), 2, "{what}");
        assert_eq!(count_kind(&timeline, "revoked"), 1, "{what}");

        // Weeks 6–8 are auto-confirmed.
        let autos: Vec<EngineEvent> = engine(&timeline)
            .into_iter()
            .filter(|e| kind(e) == "auto-confirmed")
            .cloned()
            .collect();
        let want: Vec<EngineEvent> = ids[100..].iter().map(|i| ev_auto(i, P)).collect();
        assert_eq!(autos, want, "{what}");

        let rows = metrics(&plan, &timeline);
        for r in &rows[..5] {
            assert_eq!(r.reviewed, 20, "{what}: week {}", r.week);
        }
        for r in &rows[5..] {
            assert!(
                r.reviewed < 20,
                "{what}: week {} reviewed {}",
                r.week,
                r.reviewed
            );
        }
    }
}

/// R13 on a whole run of the reference target: every recall names exactly the item the
/// ask repeats, and the owner's answer is R2 worked out here from the gold labels and
/// the timeline so far: accepted when the item is right (gold `Correct`, or edited by
/// the owner before the ask), dismissed otherwise. A dismissed item is always an
/// auto-confirm. Returns how many recalls were accepted and how many dismissed.
#[track_caller]
fn right_so_far(what: &str, plan: &Plan, timeline: &[Entry]) -> (usize, usize) {
    let mut edited: BTreeSet<&str> = BTreeSet::new();
    let mut auto_confirmed: BTreeSet<&str> = BTreeSet::new();
    let (mut accepted_recalls, mut dismissed_recalls) = (0, 0);
    for entry in timeline {
        match entry {
            Entry::Reviewed {
                item,
                action: Action::Edit,
                ..
            } => {
                edited.insert(item.as_str());
            }
            Entry::Engine(EngineEvent::AutoConfirmed { item, .. }) => {
                auto_confirmed.insert(item.as_str());
            }
            Entry::Asked {
                ask,
                recalled: Some(item),
                accepted,
                ..
            } => {
                assert_eq!(
                    plan.gold.repeats.get(ask),
                    Some(item),
                    "{what}: {ask} was answered with a recall of {item}"
                );
                let right = plan.gold.judgement[item] == Judgement::Correct
                    || edited.contains(item.as_str());
                assert_eq!(
                    *accepted, right,
                    "{what}: the owner's answer to the recall of {item} for {ask}"
                );
                if right {
                    accepted_recalls += 1;
                } else {
                    dismissed_recalls += 1;
                    assert!(
                        auto_confirmed.contains(item.as_str()),
                        "{what}: {item} is dismissed, but it is no auto-confirm"
                    );
                }
            }
            _ => {}
        }
    }
    (accepted_recalls, dismissed_recalls)
}

/// One category. Week 1 holds 60 correct items (5 sessions of 12): the category earns
/// autonomy with the 58th accept. Every later item is wrong; with `partly_right_too`
/// every second one is partly right instead.
fn one_clean_week_then_bad_items(weeks: usize, asks: usize, partly_right_too: bool) -> Plan {
    let mut plan = hand_plan(weeks, 5, 12, asks, &[P]);
    for (n, id) in item_ids(&plan).iter().enumerate().skip(60) {
        let judgement = if partly_right_too && n % 2 == 1 {
            Judgement::PartlyRight
        } else {
            Judgement::Wrong
        };
        judge(&mut plan, id, judgement);
    }
    plan
}

/// R13: on the reference target a recall is dismissed only when the item is an
/// auto-confirm that the gold labels do not call `Correct` and the owner has not
/// edited. Week 2 asks for the 60 correct items of week 1 again; week 3 asks for the
/// 60 wrong and partly right items that were auto-confirmed in week 2.
#[test]
fn r13_recalls_of_wrong_auto_confirms_are_dismissed_on_the_reference_target() {
    let mut plan = one_clean_week_then_bad_items(3, 12, true);
    let ids = item_ids(&plan);
    let asks = all_asks(&plan);
    assert_eq!((ids.len(), asks.len()), (180, 180));
    for k in 0..60 {
        set_repeat(&mut plan, &asks[60 + k].1.id, &ids[k]);
        set_repeat(&mut plan, &asks[120 + k].1.id, &ids[60 + k]);
    }

    for seed in seeds() {
        let what = format!("seed {seed}");
        eprintln!("running: {what}");
        let timeline = play(&mut RefTarget::new(seed), &plan);
        assert_checks_pass(&what, &plan, &timeline);
        let (accepted, dismissed) = right_so_far(&what, &plan, &timeline);

        // The items of week 2 are all auto-confirmed. What the owner did in their audits:
        let audits = |wanted: Action| -> usize {
            timeline
                .iter()
                .filter(|e| {
                    matches!(e, Entry::Reviewed { week: 2, audit: true, action, .. } if *action == wanted)
                })
                .count()
        };
        let (rejected, edited) = (audits(Action::Reject), audits(Action::Edit));
        let auto_confirmed_in_week_2 = ids[60..120]
            .iter()
            .filter(|id| timeline.contains(&auto(id, P)))
            .count();
        assert_eq!(auto_confirmed_in_week_2, 60, "{what}");

        let rows = metrics(&plan, &timeline);
        assert_eq!(rows[0], row(1, 0, 0, 0, 0, 60), "{what}");
        // Week 2: the correct items of week 1, every recall accepted. Only the audits
        // are reviewed.
        assert_eq!(rows[1], row(2, 60, 60, 60, 0, rejected + edited), "{what}");
        // Week 3: an item rejected in its audit is not confirmed any more; an edited
        // one is right; every other one is a wrong "already decided".
        let confirmed = 60 - rejected;
        assert_eq!(
            (
                rows[2].repeats,
                rows[2].caught,
                rows[2].recalls,
                rows[2].wrong_recalls
            ),
            (confirmed, edited, confirmed, confirmed - edited),
            "{what}"
        );
        assert_eq!(
            (accepted, dismissed),
            (60 + edited, confirmed - edited),
            "{what}"
        );
        assert!(
            dismissed >= 30,
            "{what}: only {dismissed} dismissed recalls"
        );

        // Every dismissed prompt feeds loop 2, right after its `Asked` entry.
        for (i, entry) in timeline.iter().enumerate() {
            if let Entry::Asked {
                ask,
                recalled: Some(_),
                accepted: false,
                ..
            } = entry
            {
                assert_eq!(
                    timeline.get(i + 1),
                    Some(&learned(2, &[ask.as_str()])),
                    "{what}: after the dismissed recall for {ask}"
                );
            }
        }
    }
}

/// The seed of the pinned run of R14.
const PINNED_SEED: u64 = 18;

/// R14, the shape of scenario S18, pinned: a category earns autonomy, a later audit
/// fails, `Revoked` directly follows that `Reviewed` entry, and all three checks pass.
///
/// Week 1 holds 60 correct items; the seven weeks after it hold 60 wrong items each.
/// They are auto-confirmed until the first audit. The seed is fixed, so this run is the
/// same every time; and that an audit falls into those 420 items is not a matter of
/// luck for other seeds either (the chance of none is 0.95^420, about 4e-10). The test
/// fails loudly without one.
#[test]
fn r14_a_failed_audit_after_the_unlock_revokes_at_once_on_the_reference_target() {
    let plan = one_clean_week_then_bad_items(8, 0, false);
    let ids = item_ids(&plan);
    let timeline = play(&mut RefTarget::new(PINNED_SEED), &plan);

    // The category earns autonomy with the 58th accept, in week 1.
    let earned_at = nth_accept(&timeline, 58) + 1;
    assert_eq!(
        timeline[earned_at - 1],
        reviewed(1, &ids[57], Action::Accept)
    );
    assert_eq!(timeline[earned_at], earned(P));

    // A later audit fails: the first audit of the run, of a wrong auto-confirm.
    let failed_at = timeline
        .iter()
        .position(|e| matches!(e, Entry::Reviewed { audit: true, .. }))
        .unwrap_or_else(|| panic!("no audit among the auto-confirms: nothing was pinned"));
    assert!(failed_at > earned_at);
    let Entry::Reviewed {
        week, item, action, ..
    } = &timeline[failed_at]
    else {
        panic!("not a review: {:?}", timeline[failed_at]);
    };
    assert_eq!(*action, Action::Reject, "the audit of {item} must fail");
    assert_eq!(plan.gold.judgement[item], Judgement::Wrong);
    assert!(
        timeline[earned_at..failed_at].contains(&auto(item, P)),
        "{item} was audited without an auto-confirm after the unlock"
    );

    // `Revoked` directly follows that `Reviewed` entry; the learning update comes next.
    assert_eq!(timeline[failed_at + 1], revoked(P));
    assert_eq!(timeline[failed_at + 2], learned(1, &[item.as_str()]));

    // Earned once and revoked once. Every item from week 2 up to the week of the
    // failed audit was auto-confirmed; nothing was after the revoke.
    assert_eq!(count_kind(&timeline, "earned"), 1);
    assert_eq!(count_kind(&timeline, "revoked"), 1);
    let auto_confirmed: Vec<EngineEvent> = engine(&timeline[..failed_at])
        .into_iter()
        .filter(|e| kind(e) == "auto-confirmed")
        .cloned()
        .collect();
    let want: Vec<EngineEvent> = ids[60..60 * week].iter().map(|i| ev_auto(i, P)).collect();
    assert_eq!(auto_confirmed, want);
    assert_eq!(count_kind(&timeline[failed_at..], "auto-confirmed"), 0);

    // All three checks pass.
    assert_checks_pass("the pinned run", &plan, &timeline);
}

/// A plan too short to reach 58 accepts never earns and never auto-confirms.
#[test]
fn r13_fewer_than_58_accepts_earn_nothing() {
    let plan = hand_plan(2, 5, 4, 0, &[P]);
    let mut target = RefTarget::new(9);
    let timeline = play(&mut target, &plan);
    assert_eq!(timeline, accepts_by_week(&plan));
}

/// Every item of the plan accepted as a candidate at the end of its week.
fn accepts_by_week(plan: &Plan) -> Vec<Entry> {
    all_items(plan)
        .iter()
        .map(|i| reviewed(week_of(&i.id), &i.id, Action::Accept))
        .collect()
}

// ================================================================ R15 (seeded runs)

fn cats(names: &[&str]) -> Vec<String> {
    names.iter().map(|c| c.to_string()).collect()
}

/// The config most runs here start from, written out: the defaults of R5, except for
/// 4 items per session instead of 8. With three categories that is at most 54 items
/// in a category, fewer than the 58 accepts that R8 needs.
fn base() -> PlanConfig {
    PlanConfig {
        weeks: 8,
        sessions_per_week: 5,
        items_per_session: 4,
        asks_per_session: 2,
        categories: cats(&["process", "api", "storage"]),
        correct_pct: 80,
        partly_pct: 10,
        low_value_pct: 10,
        repeat_pct: 50,
    }
}

/// Everything correct, nothing low value.
fn clean() -> PlanConfig {
    PlanConfig {
        correct_pct: 100,
        partly_pct: 0,
        low_value_pct: 0,
        ..base()
    }
}

fn configs() -> Vec<(&'static str, PlanConfig)> {
    vec![
        ("default", PlanConfig::default()),
        (
            "one clean category",
            PlanConfig {
                categories: cats(&[P]),
                ..clean()
            },
        ),
        ("three clean categories", clean()),
        (
            "noisy",
            PlanConfig {
                correct_pct: 50,
                partly_pct: 30,
                low_value_pct: 30,
                ..base()
            },
        ),
        (
            "two clean categories, long",
            PlanConfig {
                weeks: 20,
                items_per_session: 8,
                asks_per_session: 1,
                categories: cats(&[P, A]),
                repeat_pct: 100,
                ..clean()
            },
        ),
        (
            "seven clean categories, long",
            PlanConfig {
                weeks: 12,
                items_per_session: 10,
                categories: cats(&["a", "b", "c", "d", "e", "f", "g"]),
                ..clean()
            },
        ),
        (
            "nearly clean, long",
            PlanConfig {
                weeks: 30,
                items_per_session: 8,
                categories: cats(&[P]),
                correct_pct: 99,
                partly_pct: 1,
                low_value_pct: 0,
                ..base()
            },
        ),
        (
            "mostly clean with skips, long",
            PlanConfig {
                weeks: 30,
                items_per_session: 8,
                categories: cats(&[P]),
                correct_pct: 97,
                partly_pct: 2,
                low_value_pct: 5,
                ..base()
            },
        ),
        (
            "no asks",
            PlanConfig {
                asks_per_session: 0,
                ..base()
            },
        ),
        (
            "no repeats",
            PlanConfig {
                repeat_pct: 0,
                ..base()
            },
        ),
        (
            "every ask a repeat",
            PlanConfig {
                repeat_pct: 100,
                ..base()
            },
        ),
        (
            "one item",
            PlanConfig {
                weeks: 1,
                sessions_per_week: 1,
                items_per_session: 1,
                asks_per_session: 1,
                ..base()
            },
        ),
        ("no weeks", PlanConfig { weeks: 0, ..base() }),
        (
            "no sessions",
            PlanConfig {
                sessions_per_week: 0,
                ..base()
            },
        ),
        (
            "no categories",
            PlanConfig {
                categories: Vec::new(),
                ..base()
            },
        ),
    ]
}

/// What a config must show about earned autonomy. A run without any engine event
/// must not count as proof of L5 (R15).
enum Earns {
    /// Every item is correct and every category has at least 58 items: each of these
    /// categories earns exactly once and is never revoked.
    Each(Vec<String>),
    /// No category can earn.
    Never,
    /// No category earns on the fixed seeds (`is_fixed`); on any other seed one
    /// may earn (R5, owner answer to Y20 point 3).
    LockedOnFixedSeeds,
    /// It depends on the seed.
    Maybe,
}

/// What each config of `configs` must show.
fn earns(config: &str) -> Earns {
    match config {
        "one clean category" => Earns::Each(cats(&[P])),
        "two clean categories, long" => Earns::Each(cats(&[P, A])),
        "seven clean categories, long" => Earns::Each(cats(&["a", "b", "c", "d", "e", "f", "g"])),
        "nearly clean, long" | "mostly clean with skips, long" => Earns::Maybe,
        // By size: at most 54 items in a category (see `base`), or no items at all.
        "three clean categories"
        | "noisy"
        | "no asks"
        | "no repeats"
        | "every ask a repeat"
        | "one item"
        | "no weeks"
        | "no sessions"
        | "no categories" => Earns::Never,
        // R5: "with the default mix a category practically never earns autonomy";
        // rare, not impossible (seed 96598 earns), so locked on the fixed seeds only.
        "default" => Earns::LockedOnFixedSeeds,
        other => panic!("test bug: the config {other} does not say whether it earns"),
    }
}

/// The categories of the `Earned` events of a timeline, in order.
fn earned_categories(timeline: &[Entry]) -> Vec<String> {
    engine(timeline)
        .into_iter()
        .filter_map(|e| match e {
            EngineEvent::Earned { category } => Some(category.clone()),
            _ => None,
        })
        .collect()
}

struct Outcome {
    plan: Plan,
    timeline: Timeline,
    rows: Vec<WeekMetrics>,
}

/// Runs the reference target (seeded like the plan) over `plan(seed, cfg)` and asserts
/// what R13 promises for every seed, and what R7 and R13 imply for any plan.
#[track_caller]
fn reference_run(what: &str, seed: u64, cfg: &PlanConfig) -> Outcome {
    let what = format!("{what}, seed {seed}");
    eprintln!("running: {what}");
    let p = plan(seed, cfg);
    let mut target = RefTarget::new(seed);
    let timeline = play(&mut target, &p);

    // R13: the three checks pass.
    assert_checks_pass(&what, &p, &timeline);

    // R13: every recall names exactly the item the ask repeats, and it is dismissed
    // only when that item is an auto-confirm that is not right (R2).
    let (accepted, dismissed) = right_so_far(&what, &p, &timeline);
    let rows = metrics(&p, &timeline);
    let weeks: Vec<usize> = rows.iter().map(|r| r.week).collect();
    assert_eq!(weeks, (1..=cfg.weeks).collect::<Vec<usize>>(), "{what}");
    for r in &rows {
        // Perfect recall: a recall is shown for exactly the repeats of confirmed items,
        // and each of them is either caught or dismissed.
        assert_eq!(r.recalls, r.repeats, "{what}: week {}", r.week);
        assert_eq!(
            r.caught + r.wrong_recalls,
            r.recalls,
            "{what}: week {}",
            r.week
        );
    }
    assert_eq!(
        rows.iter().map(|r| r.caught).sum::<usize>(),
        accepted,
        "{what}: caught"
    );
    assert_eq!(
        rows.iter().map(|r| r.wrong_recalls).sum::<usize>(),
        dismissed,
        "{what}: wrong recalls"
    );

    // R13: when every item of the plan is `Correct`, the catch rate is 1 whenever it
    // is measured and there are no wrong recalls.
    if p.gold.judgement.values().all(|j| *j == Judgement::Correct) {
        assert_eq!(dismissed, 0, "{what}");
        let rate = catch_rate(&rows);
        assert!(
            rate.is_none_or(|c| (c - 1.0).abs() < 1e-12),
            "{what}: catch rate {rate:?}"
        );
        let share = wrong_recall_share(&rows);
        assert!(
            share.is_none_or(|s| s.abs() < 1e-12),
            "{what}: wrong recall share {share:?}"
        );
    }

    // R7: one Asked entry per ask of the plan, in plan order.
    let asked_now: Vec<(usize, String)> = timeline
        .iter()
        .filter_map(|e| match e {
            Entry::Asked { week, ask, .. } => Some((*week, ask.clone())),
            _ => None,
        })
        .collect();
    let want: Vec<(usize, String)> = all_asks(&p).into_iter().map(|(w, a)| (w, a.id)).collect();
    assert_eq!(asked_now, want, "{what}");

    // R13: an item is queued when it is captured, so it is reviewed in its own week;
    // and every item is either reviewed as a candidate or auto-confirmed, once.
    let mut handled = Vec::new();
    for entry in &timeline {
        match entry {
            Entry::Reviewed {
                week, item, audit, ..
            } => {
                assert_eq!(
                    *week,
                    week_of(item),
                    "{what}: {item} reviewed in week {week}"
                );
                if !audit {
                    handled.push(item.clone());
                }
            }
            Entry::Engine(EngineEvent::AutoConfirmed { item, .. }) => handled.push(item.clone()),
            _ => {}
        }
    }
    handled.sort();
    let mut every_item = item_ids(&p);
    every_item.sort();
    assert_eq!(handled, every_item, "{what}: candidates plus auto-confirms");

    Outcome {
        plan: p,
        timeline,
        rows,
    }
}

#[test]
fn r15_the_reference_target_passes_every_check_on_every_config_and_seed() {
    for (name, cfg) in configs() {
        for seed in seeds() {
            let out = reference_run(name, seed, &cfg);

            // A config that is meant to unlock must show a real `Earned`.
            let what = format!("{name}, seed {seed}");
            let mut earned_now = earned_categories(&out.timeline);
            earned_now.sort();
            match earns(name) {
                Earns::Each(mut categories) => {
                    categories.sort();
                    assert_eq!(earned_now, categories, "{what}: every category earns once");
                    assert_eq!(count_kind(&out.timeline, "revoked"), 0, "{what}");
                    assert!(
                        count_kind(&out.timeline, "auto-confirmed") > 0,
                        "{what}: nothing was auto-confirmed"
                    );
                }
                Earns::Never => {
                    assert_eq!(earned_now, Vec::<String>::new(), "{what}: must stay locked");
                    assert_eq!(count_kind(&out.timeline, "auto-confirmed"), 0, "{what}");
                }
                Earns::LockedOnFixedSeeds if is_fixed(seed) => {
                    assert_eq!(earned_now, Vec::<String>::new(), "{what}: must stay locked");
                    assert_eq!(count_kind(&out.timeline, "auto-confirmed"), 0, "{what}");
                }
                // Another seed may earn; `reference_run` has asserted every R13 check.
                Earns::LockedOnFixedSeeds | Earns::Maybe => {}
            }
        }
    }
}

/// R5, owner answer to Y20 point 3: the default mix practically never earns, but seed
/// 96598 does (`storage`). On it every R13 check still passes (`reference_run`).
#[test]
fn r15_the_default_config_earns_on_seed_96598_and_every_check_passes() {
    assert!(!is_fixed(96598), "test bug: 96598 is a fixed seed");
    let out = reference_run("default", 96598, &PlanConfig::default());
    let earned_now = earned_categories(&out.timeline);
    assert!(
        earned_now.iter().any(|c| c == "storage"),
        "seed 96598: the default config was expected to earn storage, earned {earned_now:?}"
    );
}

/// R15: "a default-size plan of only `Correct`, not low-value items earns at least
/// once." 107, 107 and 106 items in the three categories, 58 needed (R5).
#[test]
fn r15_a_default_size_plan_of_only_correct_items_earns() {
    let cfg = PlanConfig {
        correct_pct: 100,
        partly_pct: 0,
        low_value_pct: 0,
        ..PlanConfig::default()
    };
    for seed in seeds() {
        let out = reference_run("default sizes, all correct", seed, &cfg);
        let what = format!("seed {seed}");
        let mut earned_now = earned_categories(&out.timeline);
        assert!(
            !earned_now.is_empty(),
            "{what}: a default-size plan of only correct items never earned autonomy"
        );
        // Every category reaches its 58th accept, and nothing is ever revoked.
        earned_now.sort();
        assert_eq!(earned_now, ["api", "process", "storage"], "{what}");
        assert_eq!(count_kind(&out.timeline, "revoked"), 0, "{what}");
        assert!(
            count_kind(&out.timeline, "auto-confirmed") > 0,
            "{what}: nothing was auto-confirmed"
        );
    }
}

#[test]
fn r15_the_same_seed_gives_the_same_timeline() {
    for (name, cfg) in configs() {
        for seed in seeds() {
            eprintln!("running: {name}, seed {seed}");
            let p = plan(seed, &cfg);
            let first = play(&mut RefTarget::new(seed), &p);
            let second = play(&mut RefTarget::new(seed), &p);
            assert_eq!(first, second, "{name}, seed {seed}");
            // The plan too: a fresh plan from the same seed gives the same timeline.
            let again = play(&mut RefTarget::new(seed), &plan(seed, &cfg));
            assert_eq!(first, again, "{name}, seed {seed}");
        }
    }
}

/// The target's seed matters where it has something to draw: the audits.
#[test]
fn r15_another_target_seed_gives_another_timeline() {
    let cfg = PlanConfig {
        weeks: 20,
        items_per_session: 8,
        categories: cats(&[P]),
        ..clean()
    };
    let p = plan(5, &cfg);
    let timelines: Vec<Timeline> = (300..306)
        .map(|seed| play(&mut RefTarget::new(seed), &p))
        .collect();
    for i in 0..timelines.len() {
        for j in i + 1..timelines.len() {
            assert_ne!(
                timelines[i],
                timelines[j],
                "target seeds {} and {}",
                300 + i,
                300 + j
            );
        }
    }
}

/// R13 on plans from `plan()`: one category, everything correct, nothing low value.
#[test]
fn r15_one_clean_category_earns_at_58_and_the_review_load_drops() {
    // (weeks, sessions per week, items per session)
    for (weeks, sessions_per_week, items_per_session) in
        [(8, 5, 4), (6, 3, 10), (5, 2, 15), (10, 1, 20)]
    {
        let cfg = PlanConfig {
            weeks,
            sessions_per_week,
            items_per_session,
            categories: cats(&[P]),
            ..clean()
        };
        let per_week = sessions_per_week * items_per_session;
        // The week that holds the 58th item.
        let earning_week = 58_usize.div_ceil(per_week);
        assert!(
            earning_week < weeks,
            "test bug: no week after the earning week"
        );

        for seed in seeds() {
            let what = format!("{weeks}×{sessions_per_week}×{items_per_session}, seed {seed}");
            let out = reference_run("one clean category", seed, &cfg);
            let ids = item_ids(&out.plan);

            // Earned directly after the 58th accept, once, never revoked.
            let at = nth_accept(&out.timeline, 58);
            assert_eq!(
                out.timeline[at],
                reviewed(earning_week, &ids[57], Action::Accept),
                "{what}"
            );
            assert_eq!(out.timeline[at + 1], earned(P), "{what}");
            assert_eq!(count_kind(&out.timeline, "earned"), 1, "{what}");
            assert_eq!(count_kind(&out.timeline, "revoked"), 0, "{what}");

            // Every item of the later weeks is auto-confirmed.
            assert_eq!(
                count_kind(&out.timeline, "auto-confirmed"),
                per_week * (weeks - earning_week),
                "{what}"
            );

            // The statement in R13: every later week is lighter than every week up to
            // and including the earning week.
            let (upto, after) = out.rows.split_at(earning_week);
            let lightest_before = upto.iter().map(|r| r.reviewed).min().unwrap_or(0);
            let heaviest_after = after.iter().map(|r| r.reviewed).max().unwrap_or(0);
            assert!(
                heaviest_after < lightest_before,
                "{what}: {heaviest_after} reviews in a later week, {lightest_before} before"
            );
            // And up to the earning week the owner reviews every item of the week.
            for r in upto {
                assert_eq!(r.reviewed, per_week, "{what}: week {}", r.week);
            }

            // Every item is confirmed before a later week asks for it again.
            let repeats = out.plan.gold.repeats.len();
            assert_eq!(
                out.rows.iter().map(|r| r.repeats).sum::<usize>(),
                repeats,
                "{what}"
            );
            assert_eq!(
                out.rows.iter().map(|r| r.caught).sum::<usize>(),
                repeats,
                "{what}"
            );
        }
    }
}

/// Clean categories unlock one by one; with hundreds of auto-confirms some are audited.
#[test]
fn r15_clean_categories_unlock_and_are_audited() {
    let cfg = PlanConfig {
        weeks: 20,
        items_per_session: 8,
        asks_per_session: 1,
        categories: cats(&[P, A]),
        repeat_pct: 100,
        ..clean()
    };
    for seed in seeds() {
        let out = reference_run("two clean categories, long", seed, &cfg);
        let what = format!("seed {seed}");
        let earned_now: Vec<&EngineEvent> = engine(&out.timeline)
            .into_iter()
            .filter(|e| kind(e) == "earned")
            .collect();
        // 20 items of each category per week: both reach 58 accepts in week 3, process first.
        assert_eq!(earned_now, [&ev_earned(P), &ev_earned(A)], "{what}");
        // The 340 items of each category in weeks 4–20.
        assert_eq!(count_kind(&out.timeline, "auto-confirmed"), 680, "{what}");
        let audits = count_audits(&out.timeline);
        assert!(
            audits > 0,
            "{what}: no audit among 680 auto-confirmed items"
        );
        assert!(
            audits < 680,
            "{what}: every auto-confirmed item was audited"
        );
        // Every ask from week 2 on is a caught repeat.
        assert!(close(catch_rate(&out.rows), 1.0), "{what}");
        assert_eq!(
            out.rows.iter().map(|r| r.caught).sum::<usize>(),
            19 * 5,
            "{what}"
        );
    }
}

/// A noisy plan never earns autonomy and feeds the loops from real owner actions.
#[test]
fn r15_a_noisy_plan_stays_locked_and_learns_only_from_the_owner() {
    let cfg = PlanConfig {
        correct_pct: 50,
        partly_pct: 30,
        low_value_pct: 30,
        ..base()
    };
    for seed in seeds() {
        let out = reference_run("noisy", seed, &cfg);
        let what = format!("seed {seed}");
        assert_eq!(count_kind(&out.timeline, "earned"), 0, "{what}");
        assert_eq!(count_kind(&out.timeline, "auto-confirmed"), 0, "{what}");
        assert_eq!(count_audits(&out.timeline), 0, "{what}");

        // One learning update per edit, reject or skip, right after its review.
        let mut updates = 0;
        for (i, entry) in out.timeline.iter().enumerate() {
            let Entry::Reviewed { item, action, .. } = entry else {
                continue;
            };
            let want = match action {
                Action::Accept => continue,
                Action::Edit | Action::Reject => ev_learned(1, &[item.as_str()]),
                Action::Skip => ev_learned(3, &[item.as_str()]),
            };
            assert_eq!(
                out.timeline.get(i + 1),
                Some(&Entry::Engine(want)),
                "{what}: after the review of {item}"
            );
            updates += 1;
        }
        assert!(
            updates > 40,
            "{what}: only {updates} edits, rejects and skips"
        );
        assert_eq!(
            count_kind(&out.timeline, "learning-updated"),
            updates,
            "{what}"
        );

        // Every review follows R1 from the gold labels.
        for entry in &out.timeline {
            if let Entry::Reviewed { item, action, .. } = entry {
                let want = if out.plan.gold.low_value.contains(item) {
                    Action::Skip
                } else {
                    match out.plan.gold.judgement[item] {
                        Judgement::Correct => Action::Accept,
                        Judgement::PartlyRight => Action::Edit,
                        Judgement::Wrong => Action::Reject,
                    }
                };
                assert_eq!(*action, want, "{what}: review of {item}");
            }
        }
    }
}

// ================================================================ second review pass (R2, R7, R9, R10, R11)

// ---- R2: an item without a gold judgement is not right

/// R2: "An item without a gold judgement is not right." The item is confirmed without
/// a review: a scripted target auto-confirms it and never queues it (a queue entry
/// without a gold judgement would make `run` fail, R7).
#[test]
fn r2_a_recall_of_a_confirmed_item_without_a_gold_judgement_is_dismissed() {
    let play_it = |with_judgement: bool| -> (Timeline, Vec<Call>, Vec<WeekMetrics>) {
        let mut plan = hand_plan(2, 1, 2, 1, &[P]);
        set_repeat(&mut plan, "w2-s1-a1", "w1-s1-i1");
        if !with_judgement {
            plan.gold.judgement.remove("w1-s1-i1");
        }
        let mut target = Scripted::default()
            .emit("capture:w1-s1", vec![ev_auto("w1-s1-i1", P)])
            .recall("w2-s1-a1", "w1-s1-i1");
        let timeline = play(&mut target, &plan);
        let answers = target
            .calls()
            .into_iter()
            .filter(|c| matches!(c, Call::RecallAnswer(..)))
            .collect();
        let rows = metrics(&plan, &timeline);
        (timeline, answers, rows)
    };

    // No gold judgement: the ask repeats exactly that item and the item is confirmed,
    // but it is not right. Dismissed, a wrong recall, not caught.
    let (timeline, answers, rows) = play_it(false);
    assert_eq!(
        timeline,
        vec![
            asked(1, "w1-s1-a1", None, false),
            auto("w1-s1-i1", P),
            asked(2, "w2-s1-a1", Some("w1-s1-i1"), false),
        ]
    );
    assert_eq!(
        answers,
        vec![Call::RecallAnswer("w2-s1-a1".to_string(), false)],
        "what the target was told"
    );
    assert_eq!(rows, vec![row(1, 0, 0, 0, 0, 0), row(2, 1, 0, 1, 1, 0)]);
    assert!(close(catch_rate(&rows), 0.0), "{:?}", catch_rate(&rows));
    assert!(close(wrong_recall_share(&rows), 1.0));

    // The matching accepted input: the same run with the judgement (`Correct`) in place.
    let (timeline, answers, rows) = play_it(true);
    assert_eq!(
        timeline,
        vec![
            asked(1, "w1-s1-a1", None, false),
            auto("w1-s1-i1", P),
            asked(2, "w2-s1-a1", Some("w1-s1-i1"), true),
        ]
    );
    assert_eq!(
        answers,
        vec![Call::RecallAnswer("w2-s1-a1".to_string(), true)]
    );
    assert_eq!(rows, vec![row(1, 0, 0, 0, 0, 0), row(2, 1, 1, 1, 0, 0)]);
}

// ---- R7: one id for an item and for an ask

/// Three weeks with two sessions each, two items and two asks per session.
fn plan_for_shared_ids() -> Plan {
    hand_plan(3, 2, 2, 2, &[P])
}

/// Gives the ask `from` the id `to`. Its wording is left alone; `run` does not read it.
#[track_caller]
fn rename_ask(plan: &mut Plan, from: &str, to: &str) {
    let mut found = false;
    for week in &mut plan.weeks {
        for session in &mut week.sessions {
            for ask in &mut session.asks {
                if ask.id == from {
                    ask.id = to.to_string();
                    found = true;
                }
            }
        }
    }
    assert!(found, "test bug: no ask {from}");
}

/// Gives the item `from` the id `to` and moves its gold judgement along.
#[track_caller]
fn rename_item(plan: &mut Plan, from: &str, to: &str) {
    let mut found = false;
    for week in &mut plan.weeks {
        for session in &mut week.sessions {
            for item in &mut session.items {
                if item.id == from {
                    item.id = to.to_string();
                    found = true;
                }
            }
        }
    }
    assert!(found, "test bug: no item {from}");
    let judgement = plan
        .gold
        .judgement
        .remove(from)
        .unwrap_or_else(|| panic!("test bug: no judgement for {from}"));
    plan.gold.judgement.insert(to.to_string(), judgement);
}

/// The ids that a plan uses both for an item and for an ask. It panics when an item
/// id or an ask id is repeated: that is another rule of R7, with tests of its own.
#[track_caller]
fn ids_of_an_item_and_an_ask(plan: &Plan) -> Vec<String> {
    let items = item_ids(plan);
    let asks: Vec<String> = all_asks(plan).into_iter().map(|(_, a)| a.id).collect();
    let item_set: BTreeSet<&String> = items.iter().collect();
    let ask_set: BTreeSet<&String> = asks.iter().collect();
    assert_eq!(
        item_set.len(),
        items.len(),
        "test bug: an item id is repeated"
    );
    assert_eq!(ask_set.len(), asks.len(), "test bug: an ask id is repeated");
    item_set
        .intersection(&ask_set)
        .map(|id| (*id).clone())
        .collect()
}

/// `run` must refuse each of these plans. Each has exactly one id that an item and an
/// ask share, and no repeated item id or ask id.
#[track_caller]
fn assert_run_refuses_a_shared_id(cases: Vec<(&str, Plan, &str)>) {
    let mut accepted = Vec::new();
    for (place, plan, shared) in &cases {
        assert_eq!(
            ids_of_an_item_and_an_ask(plan),
            [*shared],
            "test bug: {place}"
        );
        let mut target = Scripted::default();
        if run(&mut target, plan).is_ok() {
            accepted.push(*place);
        }
    }
    assert!(
        accepted.is_empty(),
        "run accepted a plan that uses one id for an item and for an ask: {accepted:?}"
    );
}

/// R7: "the plan uses one id for an item and for an ask, wherever the two are in the
/// plan". Here: in one session.
#[test]
fn r7_one_id_for_an_item_and_an_ask_of_one_session_is_an_error() {
    let mut ask_renamed = plan_for_shared_ids();
    rename_ask(&mut ask_renamed, "w2-s1-a2", "w2-s1-i1");
    let mut item_renamed = plan_for_shared_ids();
    rename_item(&mut item_renamed, "w2-s1-i1", "w2-s1-a2");
    assert_run_refuses_a_shared_id(vec![
        (
            "the ask has the id of an item of its session",
            ask_renamed,
            "w2-s1-i1",
        ),
        (
            "the item has the id of an ask of its session",
            item_renamed,
            "w2-s1-a2",
        ),
    ]);
}

/// R7, one id for an item and for an ask: in two sessions of one week, item first and
/// ask first.
#[test]
fn r7_one_id_for_an_item_and_an_ask_of_two_sessions_is_an_error() {
    let mut item_first = plan_for_shared_ids();
    rename_ask(&mut item_first, "w1-s2-a1", "w1-s1-i2");
    let mut ask_first = plan_for_shared_ids();
    rename_item(&mut ask_first, "w1-s2-i1", "w1-s1-a2");
    assert_run_refuses_a_shared_id(vec![
        ("an item of w1-s1, an ask of w1-s2", item_first, "w1-s1-i2"),
        ("an ask of w1-s1, an item of w1-s2", ask_first, "w1-s1-a2"),
    ]);
}

/// R7, one id for an item and for an ask: in two weeks, item first and ask first.
#[test]
fn r7_one_id_for_an_item_and_an_ask_of_two_weeks_is_an_error() {
    let mut item_first = plan_for_shared_ids();
    rename_ask(&mut item_first, "w3-s2-a2", "w1-s1-i1");
    let mut ask_first = plan_for_shared_ids();
    rename_item(&mut ask_first, "w3-s1-i2", "w1-s2-a1");
    assert_run_refuses_a_shared_id(vec![
        (
            "an item of week 1, an ask of week 3",
            item_first,
            "w1-s1-i1",
        ),
        ("an ask of week 1, an item of week 3", ask_first, "w1-s2-a1"),
    ]);
}

/// R7, the matching accepted input: the same plan with separate ids runs, also after
/// an ask and an item were renamed to ids that nothing else uses.
#[test]
fn r7_a_plan_with_separate_ids_for_items_and_asks_is_accepted() {
    let mut renamed = plan_for_shared_ids();
    rename_ask(&mut renamed, "w2-s1-a2", "another-ask");
    rename_item(&mut renamed, "w2-s1-i1", "another-item");

    for plan in [plan_for_shared_ids(), renamed] {
        assert_eq!(ids_of_an_item_and_an_ask(&plan), Vec::<String>::new());
        let mut target = Scripted::default();
        let timeline = play(&mut target, &plan);
        let asks: Vec<Entry> = all_asks(&plan)
            .into_iter()
            .map(|(week, ask)| asked(week, &ask.id, None, false))
            .collect();
        assert_eq!(asks.len(), 12);
        assert_eq!(timeline, asks);
    }
}

/// R7, a limit the spec states: "A repeated session id is not checked: no entry of the
/// timeline carries a session id."
#[test]
fn r7_stated_limit_a_repeated_session_id_is_not_checked() {
    let mut plan = plan_for_shared_ids();
    plan.weeks[0].sessions[1].id = "w1-s1".to_string();
    plan.weeks[2].sessions[0].id = "w1-s1".to_string();
    let mut target = Scripted::default();
    let timeline = play(&mut target, &plan);
    let asks: Vec<Entry> = all_asks(&plan)
        .into_iter()
        .map(|(week, ask)| asked(week, &ask.id, None, false))
        .collect();
    assert_eq!(timeline, asks);
    // Every session was handed over, the three that share an id too.
    let captured: Vec<String> = target
        .calls()
        .into_iter()
        .filter_map(|c| match c {
            Call::Capture(session) => Some(session.id),
            _ => None,
        })
        .collect();
    assert_eq!(
        captured,
        ["w1-s1", "w1-s1", "w2-s1", "w2-s2", "w1-s1", "w3-s2"]
    );
}

// ---- R9: what rule 7 means for a target

/// The item that fails its audit in `lazy_revoke_run`.
const FAILED: &str = "w2-s1-i1";

/// How weeks 2 and 3 of `lazy_revoke_run` look.
#[derive(Clone, Copy, Default)]
struct Gap {
    /// Asks per session: 0 or 1.
    asks: usize,
    /// The queue of week 2 holds a candidate after the failing audit.
    a_candidate_after_the_audit: bool,
    /// Week 3 has no session, so the call after the failing review is its `queue`.
    week_3_is_empty: bool,
    /// The target shows a recall for the ask of week 3 (with `asks: 1`).
    recall_in_week_3: bool,
}

/// A scripted engine for rule 7 of R9, with one category:
/// - week 1: 58 candidates, all accepted; `Earned` comes with the 58th accept;
/// - week 2: the engine auto-confirms `FAILED`, which the gold labels call wrong, and
///   queues it as an audit. The owner rejects it: a = 58 and r = 1, a revoke is due;
/// - week 3: one session (or none), with one ask (or none).
///
/// The engine emits `events` inside the call `at` (a key of `Scripted`). Returns the
/// plan, the timeline that `run` recorded and the index of the failing review in it.
#[track_caller]
fn lazy_revoke_run(gap: Gap, at: &str, events: Vec<EngineEvent>) -> (Plan, Timeline, usize) {
    assert!(
        at != "review:w1-s1-i58" && at != "capture:w2-s1",
        "test bug: {at} is taken by the scenario"
    );
    let mut plan = hand_plan(3, 1, 58, gap.asks, &[P]);
    judge(&mut plan, FAILED, Judgement::Wrong);
    if gap.week_3_is_empty {
        for item in plan.weeks[2].sessions[0].items.clone() {
            plan.gold.judgement.remove(&item.id);
        }
        plan.weeks[2].sessions.clear();
    }

    let first_week: Vec<String> = plan.weeks[0].sessions[0]
        .items
        .iter()
        .map(|i| i.id.clone())
        .collect();
    let week_1: Vec<(&str, bool)> = first_week.iter().map(|id| (id.as_str(), false)).collect();
    let mut week_2 = vec![(FAILED, true)];
    if gap.a_candidate_after_the_audit {
        week_2.push(("w2-s1-i2", false));
    }
    let mut target = Scripted::default()
        .queue_of(&week_1)
        .queue_of(&week_2)
        .emit("review:w1-s1-i58", vec![ev_earned(P)])
        .emit("capture:w2-s1", vec![ev_auto(FAILED, P)])
        .emit(at, events);
    if gap.recall_in_week_3 {
        target = target.recall("w3-s1-a1", "w1-s1-i1");
    }
    let timeline = play(&mut target, &plan);

    // The scenario up to the failing review.
    let earned_at = nth_accept(&timeline, 58) + 1;
    assert_eq!(timeline[earned_at], earned(P), "test bug: no Earned");
    let failed_at = timeline
        .iter()
        .position(|e| *e == audited(2, FAILED, Action::Reject))
        .unwrap_or_else(|| panic!("test bug: the audit of {FAILED} was not rejected"));
    assert!(
        timeline[earned_at..failed_at].contains(&auto(FAILED, P)),
        "test bug: {FAILED} was not auto-confirmed"
    );
    (plan, timeline, failed_at)
}

/// R9, what rule 7 means for a target: "a `Revoked` emitted inside the failing
/// `review` call itself is in time".
#[test]
fn r9_a_revoke_emitted_inside_the_failing_review_is_in_time() {
    let gap = Gap {
        asks: 1,
        ..Gap::default()
    };
    let (plan, timeline, failed_at) = lazy_revoke_run(gap, "review:w2-s1-i1", vec![ev_revoked(P)]);
    assert_eq!(
        timeline[failed_at + 1..],
        [revoked(P), asked(3, "w3-s1-a1", None, false)]
    );
    l5_ok(&plan, &timeline);
}

/// R9: in time when the next call is `ask`, because "the events of `ask` are recorded
/// before its `Asked` entry" (R7): the owner has not acted yet.
#[test]
fn r9_a_revoke_emitted_inside_the_next_ask_is_in_time() {
    let gap = Gap {
        asks: 1,
        ..Gap::default()
    };
    let (plan, timeline, failed_at) = lazy_revoke_run(gap, "ask:w3-s1-a1", vec![ev_revoked(P)]);
    assert_eq!(
        timeline[failed_at + 1..],
        [revoked(P), asked(3, "w3-s1-a1", None, false)]
    );
    l5_ok(&plan, &timeline);
}

/// R9: in time when the next call is `capture`, which records no owner entry.
#[test]
fn r9_a_revoke_emitted_inside_the_next_capture_is_in_time() {
    let (plan, timeline, failed_at) =
        lazy_revoke_run(Gap::default(), "capture:w3-s1", vec![ev_revoked(P)]);
    assert_eq!(timeline[failed_at + 1..], [revoked(P)]);
    l5_ok(&plan, &timeline);
}

/// R9: in time when the next call is `queue`, which records no owner entry. Week 3
/// has no session here, so its `queue` is the call after the failing review.
#[test]
fn r9_a_revoke_emitted_inside_the_next_queue_is_in_time() {
    let gap = Gap {
        week_3_is_empty: true,
        ..Gap::default()
    };
    let (plan, timeline, failed_at) = lazy_revoke_run(gap, "queue:3", vec![ev_revoked(P)]);
    assert_eq!(timeline[failed_at + 1..], [revoked(P)]);
    l5_ok(&plan, &timeline);
}

/// R9: "one emitted inside the next `review` call is too late (the `Reviewed` entry of
/// that call comes first)".
#[test]
fn r9_a_revoke_emitted_inside_the_next_review_is_too_late() {
    let gap = Gap {
        a_candidate_after_the_audit: true,
        ..Gap::default()
    };
    let (plan, timeline, failed_at) = lazy_revoke_run(gap, "review:w2-s1-i2", vec![ev_revoked(P)]);
    assert_eq!(
        timeline[failed_at + 1..],
        [reviewed(2, "w2-s1-i2", Action::Accept), revoked(P)]
    );
    l5_err(&plan, &timeline);
}

/// R9: too late when "emitted after an `Asked` entry, for example inside
/// `recall_answer`".
#[test]
fn r9_a_revoke_emitted_inside_recall_answer_is_too_late() {
    let gap = Gap {
        asks: 1,
        recall_in_week_3: true,
        ..Gap::default()
    };
    let (plan, timeline, failed_at) = lazy_revoke_run(gap, "recall:w3-s1-a1", vec![ev_revoked(P)]);
    assert_eq!(
        timeline[failed_at + 1..],
        [asked(3, "w3-s1-a1", Some("w1-s1-i1"), false), revoked(P)]
    );
    l5_err(&plan, &timeline);
}

/// R9: too late when "emitted after an `Asked` entry, for example inside … a later
/// `capture`". The same `capture` is in time when no ask comes before it (above).
#[test]
fn r9_a_revoke_emitted_inside_a_capture_after_an_asked_entry_is_too_late() {
    let gap = Gap {
        asks: 1,
        ..Gap::default()
    };
    let (plan, timeline, failed_at) = lazy_revoke_run(gap, "capture:w3-s1", vec![ev_revoked(P)]);
    assert_eq!(
        timeline[failed_at + 1..],
        [asked(3, "w3-s1-a1", None, false), revoked(P)]
    );
    l5_err(&plan, &timeline);
}

/// R9, rule 7 end to end: a target that never emits the `Revoked` is rejected at the
/// end of the timeline.
#[test]
fn r9_a_target_that_never_revokes_after_a_failed_audit_is_rejected() {
    let (plan, timeline, failed_at) = lazy_revoke_run(Gap::default(), "never", Vec::new());
    assert_eq!(timeline[failed_at + 1..], []);
    l5_err(&plan, &timeline);
}

/// R9: "Nothing can be auto-confirmed in the gap: rule 2 rejects an `AutoConfirmed`
/// while a revoke is due." The lazy `Revoked` of the next `capture` is in time, but not
/// when the same call auto-confirms an item first.
#[test]
fn r9_nothing_can_be_auto_confirmed_in_the_gap_before_a_lazy_revoke() {
    let in_the_gap = vec![ev_auto("w3-s1-i1", P), ev_revoked(P)];
    let (plan, timeline, failed_at) = lazy_revoke_run(Gap::default(), "capture:w3-s1", in_the_gap);
    assert_eq!(timeline[failed_at + 1..], [auto("w3-s1-i1", P), revoked(P)]);
    l5_err(&plan, &timeline);

    // The same in front of an ask: the `Revoked` is in time, the auto-confirm is not.
    let gap = Gap {
        asks: 1,
        ..Gap::default()
    };
    let in_the_gap = vec![ev_auto("w2-s1-i3", P), ev_revoked(P)];
    let (plan, timeline, failed_at) = lazy_revoke_run(gap, "ask:w3-s1-a1", in_the_gap);
    assert_eq!(
        timeline[failed_at + 1..],
        [
            auto("w2-s1-i3", P),
            revoked(P),
            asked(3, "w3-s1-a1", None, false)
        ]
    );
    l5_err(&plan, &timeline);
}

// ---- R10 and R11: limits the spec states

/// R10, a limit the spec states (second review pass, finding 5): run alone,
/// `check_audit_rate` counts audit marks as it finds them, also on items that were
/// never auto-confirmed. `check_l5` rejects that timeline (R9 rule 3); the two checks
/// are meant to be run together.
#[test]
fn r10_stated_limit_audit_marks_on_items_never_auto_confirmed_satisfy_the_rate_check_alone() {
    let plan = long_clean_plan();
    let ids = item_ids(&plan);
    assert_eq!(ids.len(), 400);

    // 58 accepts, `Earned`, 300 auto-confirms and no audit: fine for R9, not for R10.
    let no_audit = seq([
        accepts(&ids[..58]),
        vec![earned(P)],
        ids[58..358].iter().map(|i| auto(i, P)).collect(),
    ]);
    l5_ok(&plan, &no_audit);
    assert!(
        check_audit_rate(&no_audit).is_err(),
        "300 auto-confirms without an audit must fail the audit-rate check"
    );

    // The same timeline plus 15 audit-marked reviews of items that were never
    // auto-confirmed: the audit-rate check alone is satisfied, `check_l5` is not.
    let marks_elsewhere = seq([
        no_audit.clone(),
        ids[358..373]
            .iter()
            .map(|i| aud(i, Action::Accept))
            .collect(),
    ]);
    if let Err(e) = check_audit_rate(&marks_elsewhere) {
        panic!("the stated limit: 15 audit marks satisfy the check alone, got: {e}");
    }
    l5_err(&plan, &marks_elsewhere);

    // The matching sound input: 15 audits of auto-confirmed items pass both checks.
    let sound = seq([
        no_audit,
        ids[58..73].iter().map(|i| aud(i, Action::Accept)).collect(),
    ]);
    if let Err(e) = check_audit_rate(&sound) {
        panic!("15 audited items of 300 auto-confirms must pass, got: {e}");
    }
    l5_ok(&plan, &sound);
}

/// R11, a limit the spec states: the check "tells an item from an ask by its id, so in
/// a hand-built timeline one id used for both is read as the recalled ask". `run` never
/// produces such a timeline (R7 refuses the plan; see the shared-id tests above).
#[test]
fn r11_stated_limit_one_id_for_an_item_and_an_ask_is_read_as_the_recalled_ask() {
    let shared = "w1-s1-i1";
    // As an item it is an unaudited auto-confirm: no valid input.
    i9_err(&[auto(shared, P), learned(2, &[shared])]);
    // The same id is also an ask for which a recall was shown: read as that ask.
    i9_ok(&[
        auto(shared, P),
        asked(2, shared, Some("w1-s1-i2"), false),
        learned(2, &[shared]),
    ]);
    // An ask without a shown recall does not make it valid.
    i9_err(&[
        auto(shared, P),
        asked(2, shared, None, false),
        learned(2, &[shared]),
    ]);
}

// ================================================================ T9c (review times, decision 056 §1)

/// T9c R1: the starting set is exactly decision 056 §1.
#[test]
fn t9c_assumed_review_times_are_decision_056() {
    let t = ReviewTimes::ASSUMED;
    assert_eq!(
        t,
        ReviewTimes {
            accept: 15,
            edit: 60,
            reject: 10,
            skip: 3
        }
    );
    assert_eq!(t.seconds(Action::Accept), 15);
    assert_eq!(t.seconds(Action::Edit), 60);
    assert_eq!(t.seconds(Action::Reject), 10);
    assert_eq!(t.seconds(Action::Skip), 3);
}

/// T9c R2, R3: one of each action, an audit, an ask, an engine event and a week
/// outside the plan. A swap of two actions' times is caught by
/// `t9c_review_load_catches_any_swap_of_two_times` (review finding L1), not here.
#[test]
fn t9c_review_load_sums_each_action_per_week() {
    let plan = hand_plan(3, 1, 4, 1, &[P]);
    let timeline = vec![
        reviewed(1, "w1-s1-i1", Action::Accept),
        reviewed(1, "w1-s1-i2", Action::Edit),
        reviewed(1, "w1-s1-i3", Action::Reject),
        reviewed(1, "w1-s1-i4", Action::Skip),
        asked(1, "w1-s1-a1", None, false),
        earned(P),
        auto("w2-s1-i1", P),
        // An audit is a review: it costs its action's time.
        audited(2, "w2-s1-i1", Action::Edit),
        asked(2, "w2-s1-a1", Some("w1-s1-i1"), true),
        learned(1, &["w1-s1-i2"]),
        // Week 9 is not in the plan: ignored.
        reviewed(9, "w1-s1-i4", Action::Edit),
    ];
    let load = review_load(&plan, &timeline, &ReviewTimes::ASSUMED);
    assert_eq!(
        load,
        vec![
            WeekLoad {
                week: 1,
                seconds: 15 + 60 + 10 + 3
            },
            WeekLoad {
                week: 2,
                seconds: 60
            },
            WeekLoad {
                week: 3,
                seconds: 0
            },
        ]
    );
    assert!((load[0].minutes() - 88.0 / 60.0).abs() < 1e-12);
    assert!((load[1].minutes() - 1.0).abs() < 1e-12);
    assert_eq!(load[2].minutes(), 0.0);
}

/// T9c R1, R2: other (measured-style) times give other seconds; nothing is hard-coded.
#[test]
fn t9c_review_load_with_other_times() {
    let plan = hand_plan(1, 1, 4, 0, &[P]);
    let timeline = vec![
        reviewed(1, "w1-s1-i1", Action::Accept),
        reviewed(1, "w1-s1-i2", Action::Accept),
        reviewed(1, "w1-s1-i3", Action::Reject),
        reviewed(1, "w1-s1-i4", Action::Skip),
    ];
    let times = ReviewTimes {
        accept: 7,
        edit: 1000,
        reject: 100,
        skip: 10_000,
    };
    assert_eq!(times.seconds(Action::Edit), 1000);
    let load = review_load(&plan, &timeline, &times);
    assert_eq!(
        load,
        vec![WeekLoad {
            week: 1,
            seconds: 7 + 7 + 100 + 10_000
        }]
    );
    // An empty plan has no rows, whatever the timeline.
    let empty = Plan {
        weeks: vec![],
        gold: Gold::default(),
    };
    assert_eq!(review_load(&empty, &timeline, &times), vec![]);
}

/// T9c R4: the report gives minutes per week with one decimal and says the times are
/// assumed only when they are the assumed set.
#[test]
fn t9c_report_says_assumed_only_for_assumed_times() {
    let load = vec![
        WeekLoad {
            week: 1,
            seconds: 300,
        },
        WeekLoad {
            week: 2,
            seconds: 99,
        },
    ];
    let assumed = review_report(&load, &ReviewTimes::ASSUMED);
    let lines: Vec<&str> = assumed.lines().collect();
    assert_eq!(lines[0], "week 1: 5.0 min");
    assert_eq!(lines[1], "week 2: 1.6 min");
    assert!(
        assumed.contains("assumed (decision 056"),
        "assumed times must be named as assumed: {assumed}"
    );
    assert_eq!(lines.len(), 3, "{assumed}");

    let measured = ReviewTimes {
        accept: 14,
        ..ReviewTimes::ASSUMED
    };
    let other = review_report(&load, &measured);
    assert!(!other.contains("assumed"), "{other}");
    assert_eq!(
        other.lines().collect::<Vec<_>>(),
        vec!["week 1: 5.0 min", "week 2: 1.6 min"]
    );
}

/// T9c review finding L1: with one review of each action, swapping two actions' times
/// leaves the sum unchanged. Here the four actions come 1, 2, 3 and 4 times, so any
/// swap changes it.
#[test]
fn t9c_review_load_catches_any_swap_of_two_times() {
    let plan = hand_plan(1, 1, 4, 0, &[P]);
    let timeline = vec![
        reviewed(1, "w1-s1-i1", Action::Accept),
        reviewed(1, "w1-s1-i2", Action::Edit),
        reviewed(1, "w1-s1-i2", Action::Edit),
        reviewed(1, "w1-s1-i3", Action::Reject),
        reviewed(1, "w1-s1-i3", Action::Reject),
        reviewed(1, "w1-s1-i3", Action::Reject),
        audited(1, "w1-s1-i4", Action::Skip),
        reviewed(1, "w1-s1-i4", Action::Skip),
        reviewed(1, "w1-s1-i4", Action::Skip),
        reviewed(1, "w1-s1-i4", Action::Skip),
    ];
    let load = review_load(&plan, &timeline, &ReviewTimes::ASSUMED);
    assert_eq!(
        load,
        vec![WeekLoad {
            week: 1,
            seconds: 15 + 2 * 60 + 3 * 10 + 4 * 3
        }]
    );
}

/// T9c review findings L2 and L3: a value off any rounding tie (100 s = 1.666… min),
/// and the whole assumed line, with the four times, pinned.
#[test]
fn t9c_report_rounds_to_one_decimal_and_pins_the_assumed_line() {
    let load = vec![WeekLoad {
        week: 4,
        seconds: 100,
    }];
    let report = review_report(&load, &ReviewTimes::ASSUMED);
    assert_eq!(
        report.lines().collect::<Vec<_>>(),
        vec![
            "week 4: 1.7 min",
            "review times are assumed (decision 056 §1: accept 15 s, edit 60 s, reject 10 s, \
             skip 3 s), not measured",
        ]
    );
}

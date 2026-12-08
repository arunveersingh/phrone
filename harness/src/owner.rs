//! L5 simulated-owner skeleton (specs/T9; harness §6; decisions 032, 037).
//!
//! A simulated owner reviews candidates from gold labels over a seeded plan of
//! weeks. `OwnerTarget` is the seam the real engine implements later;
//! `RefTarget` is an in-memory model of formal model §13 with perfect recall,
//! so the checks run today. The checks read the plan and the timeline only:
//! they never ask the target.

use std::collections::{BTreeMap, BTreeSet};

use crate::sim::Rng;

// ------------------------------------------------------------------ policy

/// What the gold labels say about one candidate.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Judgement {
    Correct,
    PartlyRight,
    Wrong,
}

/// The owner's answer to one review item.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Action {
    Accept,
    Edit,
    Reject,
    Skip,
}

/// R1 (harness §6): skip a low-value item; otherwise accept what is correct,
/// edit what is partly right and reject what is wrong.
pub fn decide(judgement: Judgement, low_value: bool) -> Action {
    if low_value {
        return Action::Skip;
    }
    match judgement {
        Judgement::Correct => Action::Accept,
        Judgement::PartlyRight => Action::Edit,
        Judgement::Wrong => Action::Reject,
    }
}

// -------------------------------------------------------------------- plan

/// Shape of a synthetic plan (sizes, not targets).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanConfig {
    pub weeks: usize,
    pub sessions_per_week: usize,
    pub items_per_session: usize,
    pub asks_per_session: usize,
    pub categories: Vec<String>,
    pub correct_pct: u8,
    /// The rest (100 − correct − partly) is wrong.
    pub partly_pct: u8,
    pub low_value_pct: u8,
    /// Share of asks, from week 2 on, that repeat an earlier question.
    pub repeat_pct: u8,
}

impl Default for PlanConfig {
    fn default() -> Self {
        PlanConfig {
            weeks: 8,
            sessions_per_week: 5,
            items_per_session: 8,
            asks_per_session: 2,
            categories: ["process", "api", "storage"].map(String::from).to_vec(),
            correct_pct: 80,
            partly_pct: 10,
            low_value_pct: 10,
            repeat_pct: 50,
        }
    }
}

/// A candidate as an extractor would produce it from a session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub id: String,
    pub category: String,
    pub question: String,
}

/// A question asked in a session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ask {
    pub id: String,
    pub wording: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Session {
    pub id: String,
    pub items: Vec<Item>,
    pub asks: Vec<Ask>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Week {
    /// 1-based.
    pub n: usize,
    pub sessions: Vec<Session>,
}

/// What only the simulated owner knows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Gold {
    /// Item id → judgement (every item).
    pub judgement: BTreeMap<String, Judgement>,
    /// Item ids the owner skips.
    pub low_value: BTreeSet<String>,
    /// Ask id → the item id whose question it repeats.
    pub repeats: BTreeMap<String, String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub weeks: Vec<Week>,
    pub gold: Gold,
}

/// A percentage above 100 counts as 100.
fn pct(p: u8) -> u64 {
    u64::from(p.min(100))
}

/// R3–R5: a seeded plan of synthetic sessions. Same seed and config, same plan.
pub fn plan(seed: u64, cfg: &PlanConfig) -> Plan {
    let mut rng = Rng::new(seed);
    let correct = pct(cfg.correct_pct);
    // Correct is served first when the two shares exceed 100.
    let correct_or_partly = correct + pct(cfg.partly_pct);
    let low_value = pct(cfg.low_value_pct);
    let repeat = pct(cfg.repeat_pct);

    let mut gold = Gold::default();
    let mut weeks = Vec::with_capacity(cfg.weeks);
    // Ids of the items of earlier weeks: the only targets a repeat may have.
    let mut earlier: Vec<String> = Vec::new();
    let mut item_index = 0_usize;

    for w in 1..=cfg.weeks {
        let mut this_week: Vec<String> = Vec::new();
        let mut sessions = Vec::with_capacity(cfg.sessions_per_week);
        for s in 1..=cfg.sessions_per_week {
            let session_id = format!("w{w}-s{s}");
            let mut items = Vec::new();
            if !cfg.categories.is_empty() {
                for k in 1..=cfg.items_per_session {
                    let id = format!("{session_id}-i{k}");
                    let category = cfg.categories[item_index % cfg.categories.len()].clone();
                    item_index += 1;
                    let roll = rng.below(100);
                    let judgement = if roll < correct {
                        Judgement::Correct
                    } else if roll < correct_or_partly {
                        Judgement::PartlyRight
                    } else {
                        Judgement::Wrong
                    };
                    gold.judgement.insert(id.clone(), judgement);
                    if rng.below(100) < low_value {
                        gold.low_value.insert(id.clone());
                    }
                    this_week.push(id.clone());
                    items.push(Item {
                        question: format!("Q[{id}]"),
                        id,
                        category,
                    });
                }
            }
            let mut asks = Vec::with_capacity(cfg.asks_per_session);
            for k in 1..=cfg.asks_per_session {
                let id = format!("{session_id}-a{k}");
                let wording = if !earlier.is_empty() && rng.below(100) < repeat {
                    let pick = rng.below(earlier.len() as u64) as usize;
                    let target = earlier[pick].clone();
                    let wording = format!("Q[{target}] v{id}");
                    gold.repeats.insert(id.clone(), target);
                    wording
                } else {
                    format!("N[{id}]")
                };
                asks.push(Ask { id, wording });
            }
            sessions.push(Session {
                id: session_id,
                items,
                asks,
            });
        }
        earlier.append(&mut this_week);
        weeks.push(Week { n: w, sessions });
    }
    Plan { weeks, gold }
}

// ---------------------------------------------------------- seam and runner

/// One entry of the owner's review queue.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueueItem {
    pub item: String,
    /// True when this is an audit of an auto-confirmed item.
    pub audit: bool,
}

/// What the engine reports about itself (decision 032 events).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EngineEvent {
    AutoConfirmed { item: String, category: String },
    Earned { category: String },
    Revoked { category: String },
    LearningUpdated { loop_no: u8, inputs: Vec<String> },
}

/// R6: what the simulated owner drives. The real engine implements it later.
pub trait OwnerTarget {
    /// A question asked in a session. `Some(item id)`: the target shows
    /// "Decided on …, still true?" for that item.
    fn ask(&mut self, ask: &Ask) -> Option<String>;
    /// The owner's reaction to that prompt.
    fn recall_answer(&mut self, ask: &str, accepted: bool);
    /// The session ended; its items are the new candidates.
    fn capture(&mut self, session: &Session);
    /// What is waiting for the owner now.
    fn queue(&mut self) -> Vec<QueueItem>;
    /// The owner's answer to one queue entry.
    fn review(&mut self, item: &str, action: Action);
    /// Every engine event so far, in order (append-only).
    fn events(&self) -> Vec<EngineEvent>;
}

/// One entry of a run: what the runner itself saw, and the engine's events in
/// the order they appeared.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Entry {
    Asked {
        week: usize,
        ask: String,
        recalled: Option<String>,
        accepted: bool,
    },
    Reviewed {
        week: usize,
        item: String,
        action: Action,
        audit: bool,
    },
    Engine(EngineEvent),
}

pub type Timeline = Vec<Entry>;

/// R12 "confirmed": the items whose latest entry, among auto-confirms and
/// reviews other than a skip, is an auto-confirm, an accept or an edit.
#[derive(Default)]
struct Confirmed<'a>(BTreeSet<&'a str>);

impl<'a> Confirmed<'a> {
    fn apply(&mut self, entry: &'a Entry) {
        match entry {
            Entry::Reviewed { item, action, .. } => match action {
                Action::Accept | Action::Edit => {
                    self.0.insert(item);
                }
                Action::Reject => {
                    self.0.remove(item.as_str());
                }
                Action::Skip => {}
            },
            Entry::Engine(EngineEvent::AutoConfirmed { item, .. }) => {
                self.0.insert(item);
            }
            Entry::Asked { .. } | Entry::Engine(_) => {}
        }
    }

    fn contains(&self, item: &str) -> bool {
        self.0.contains(item)
    }
}

/// The runner's own state: the timeline so far, the engine events already
/// seen, which items are confirmed and which the owner has edited (owned ids).
struct Recorder {
    timeline: Timeline,
    seen: Vec<EngineEvent>,
    confirmed: BTreeSet<String>,
    edited: BTreeSet<String>,
}

impl Recorder {
    /// Reads `events()` and appends the new ones. The log must be append-only.
    fn drain(&mut self, target: &dyn OwnerTarget) -> Result<(), String> {
        let now = target.events();
        if now.len() < self.seen.len() || now[..self.seen.len()] != self.seen[..] {
            return Err(format!(
                "the target changed or dropped engine events it had already reported \
                 ({} seen before, {} now): events() must be append-only",
                self.seen.len(),
                now.len()
            ));
        }
        for event in &now[self.seen.len()..] {
            if let EngineEvent::AutoConfirmed { item, .. } = event {
                self.confirmed.insert(item.clone());
            }
            self.timeline.push(Entry::Engine(event.clone()));
        }
        self.seen = now;
        Ok(())
    }
}

/// R7: plays the plan against the target and returns the timeline.
pub fn run(target: &mut dyn OwnerTarget, plan: &Plan) -> Result<Timeline, String> {
    let before = target.events();
    if !before.is_empty() {
        return Err(format!(
            "run needs a fresh target: it already holds {} engine events",
            before.len()
        ));
    }
    let mut planned: BTreeSet<&str> = BTreeSet::new();
    for item in plan_items(plan) {
        if !planned.insert(item.id.as_str()) {
            return Err(format!("the plan repeats the item id '{}'", item.id));
        }
    }
    let mut asks: BTreeSet<&str> = BTreeSet::new();
    for ask in plan_asks(plan) {
        if !asks.insert(ask.id.as_str()) {
            return Err(format!("the plan repeats the ask id '{}'", ask.id));
        }
    }
    // The timeline and `check_i9` tell an item from an ask by its id only.
    if let Some(shared) = planned.intersection(&asks).next() {
        return Err(format!(
            "the plan uses the id '{shared}' for an item and for an ask"
        ));
    }
    let mut rec = Recorder {
        timeline: Timeline::new(),
        seen: Vec::new(),
        confirmed: BTreeSet::new(),
        edited: BTreeSet::new(),
    };

    for week in &plan.weeks {
        for session in &week.sessions {
            for ask in &session.asks {
                let recalled = target.ask(ask);
                // What the target emits while asking comes before the owner's
                // answer: the owner has not reacted yet.
                rec.drain(target)?;
                // R2: accept only a recall of exactly the repeated item, while
                // that item is confirmed and what is recorded for it is right
                // (the gold labels call it correct, or the owner edited it).
                let accepted = recalled.as_ref().is_some_and(|item| {
                    plan.gold.repeats.get(&ask.id) == Some(item)
                        && rec.confirmed.contains(item)
                        && (plan.gold.judgement.get(item) == Some(&Judgement::Correct)
                            || rec.edited.contains(item))
                });
                let shown = recalled.is_some();
                rec.timeline.push(Entry::Asked {
                    week: week.n,
                    ask: ask.id.clone(),
                    recalled,
                    accepted,
                });
                if shown {
                    target.recall_answer(&ask.id, accepted);
                    rec.drain(target)?;
                }
            }
            target.capture(session);
            rec.drain(target)?;
        }

        let queue = target.queue();
        rec.drain(target)?;
        for entry in queue {
            let judgement = match plan.gold.judgement.get(&entry.item) {
                Some(judgement) if planned.contains(entry.item.as_str()) => *judgement,
                _ => {
                    return Err(format!(
                        "week {}: the queue names '{}', which is not an item of the plan",
                        week.n, entry.item
                    ));
                }
            };
            let action = decide(judgement, plan.gold.low_value.contains(&entry.item));
            target.review(&entry.item, action);
            match action {
                Action::Accept => {
                    rec.confirmed.insert(entry.item.clone());
                }
                Action::Edit => {
                    rec.confirmed.insert(entry.item.clone());
                    rec.edited.insert(entry.item.clone());
                }
                Action::Reject => {
                    rec.confirmed.remove(&entry.item);
                }
                Action::Skip => {}
            }
            rec.timeline.push(Entry::Reviewed {
                week: week.n,
                item: entry.item,
                action,
                audit: entry.audit,
            });
            rec.drain(target)?;
        }
    }
    Ok(rec.timeline)
}

fn plan_items(plan: &Plan) -> impl Iterator<Item = &Item> {
    plan.weeks
        .iter()
        .flat_map(|week| &week.sessions)
        .flat_map(|session| &session.items)
}

fn plan_asks(plan: &Plan) -> impl Iterator<Item = &Ask> {
    plan.weeks
        .iter()
        .flat_map(|week| &week.sessions)
        .flat_map(|session| &session.asks)
}

// ------------------------------------------------------------------ checks

/// The bar of decision 032: the lower bound of the precision must reach it.
const PRECISION_BAR: f64 = 0.95;
/// The lower bound is the 5th percentile (formal model §13).
const LOWER_TAIL: f64 = 0.05;
/// Fewer reviews than this never unlock (decision 032 §2).
const MIN_REVIEWS: u64 = 50;
/// Each auto-confirmed item is audited with this probability (formal model §13).
const AUDIT_RATE: f64 = 0.05;
/// Each tail of the two-sided audit-rate test (specs/T9 R10).
const AUDIT_TAIL: f64 = 5e-7;

/// ln(e^x + e^y), without leaving log space.
fn ln_add(ln_x: f64, ln_y: f64) -> f64 {
    let (hi, lo) = if ln_x >= ln_y {
        (ln_x, ln_y)
    } else {
        (ln_y, ln_x)
    };
    if lo == f64::NEG_INFINITY {
        hi
    } else {
        hi + (lo - hi).exp().ln_1p()
    }
}

/// Feeds `visit` with `(i, ln(C(n, i) · (1 − p)^i · p^(n − i)))` for
/// `i = 0..=last`, in log space so neither end under- or overflows. Stops
/// early when `visit` returns false.
fn binomial_ln_terms(n: f64, last: u64, p: f64, mut visit: impl FnMut(u64, f64) -> bool) {
    let step = (1.0 - p).ln() - p.ln();
    let mut ln_term = n * p.ln();
    let mut i = 0_u64;
    loop {
        if !visit(i, ln_term) || i == last {
            return;
        }
        i += 1;
        let k = i as f64;
        ln_term += (n - k + 1.0).ln() - k.ln() + step;
    }
}

/// R8 (formal model §13, decision 032 §2): at least 50 reviews, and the 5th
/// percentile of Beta(a + 1, r + 1) is at least 0.95. For whole numbers that
/// is `Σ_{i=0..r} C(n, i) · 0.05^i · 0.95^(n − i) ≤ 0.05` with `n = a + r + 1`.
pub fn unlock_rule(accepted: u64, edited_or_rejected: u64) -> bool {
    let (a, r) = (accepted, edited_or_rejected);
    if a.saturating_add(r) < MIN_REVIEWS {
        return false;
    }
    // The sum is P(Bin(n, 0.05) ≤ r). A binomial median is never above ⌈n/20⌉,
    // so r ≥ n/20 (that is 19·r ≥ a + 1) puts the sum at 1/2 or more: locked.
    // This also bounds the loop below: it runs r + 1 times, with r below a/19.
    if 19 * u128::from(r) > u128::from(a) {
        return false;
    }
    let n = a as f64 + r as f64 + 1.0;
    let bar = LOWER_TAIL.ln();
    let mut ln_sum = f64::NEG_INFINITY;
    let mut within = true;
    binomial_ln_terms(n, r, PRECISION_BAR, |_, ln_term| {
        ln_sum = ln_add(ln_sum, ln_term);
        within = ln_sum <= bar;
        within
    });
    within
}

#[derive(Default)]
struct CategoryState {
    accepted: u64,
    edited_or_rejected: u64,
    unlocked: bool,
    revoke_due: bool,
}

/// R9: the engine earned, used and gave up autonomy by the rule.
pub fn check_l5(plan: &Plan, timeline: &[Entry]) -> Result<(), String> {
    let category_of: BTreeMap<&str, &str> = plan_items(plan)
        .map(|item| (item.id.as_str(), item.category.as_str()))
        .collect();
    let mut categories: BTreeMap<&str, CategoryState> = BTreeMap::new();
    let mut auto_confirmed: BTreeSet<&str> = BTreeSet::new();
    let mut settled: BTreeSet<&str> = BTreeSet::new();
    let mut audited: BTreeSet<&str> = BTreeSet::new();

    let due = |categories: &BTreeMap<&str, CategoryState>| -> Option<String> {
        categories
            .iter()
            .find(|(_, state)| state.revoke_due)
            .map(|(category, _)| (*category).to_string())
    };

    for (at, entry) in timeline.iter().enumerate() {
        match entry {
            Entry::Asked { .. } => {
                if let Some(category) = due(&categories) {
                    return Err(format!(
                        "entry {at}: '{category}' was not revoked as soon as the rule failed \
                         (the owner asked again first)"
                    ));
                }
            }
            Entry::Reviewed {
                item,
                action,
                audit,
                ..
            } => {
                if let Some(category) = due(&categories) {
                    return Err(format!(
                        "entry {at}: '{category}' was not revoked as soon as the rule failed \
                         (the owner reviewed again first)"
                    ));
                }
                let Some(&category) = category_of.get(item.as_str()) else {
                    return Err(format!(
                        "entry {at}: review of '{item}', which is not in the plan"
                    ));
                };
                let was_auto = auto_confirmed.contains(item.as_str());
                if *audit {
                    if !was_auto {
                        return Err(format!(
                            "entry {at}: audit of '{item}', which was never auto-confirmed"
                        ));
                    }
                    if audited.contains(item.as_str()) {
                        return Err(format!("entry {at}: '{item}' was already audited"));
                    }
                    if *action != Action::Skip {
                        audited.insert(item);
                    }
                } else {
                    if was_auto {
                        return Err(format!(
                            "entry {at}: '{item}' was auto-confirmed, so its review must be \
                             marked as an audit"
                        ));
                    }
                    if settled.contains(item.as_str()) {
                        return Err(format!("entry {at}: '{item}' was already reviewed"));
                    }
                    if *action != Action::Skip {
                        settled.insert(item);
                    }
                }
                let state = categories.entry(category).or_default();
                match action {
                    Action::Accept => state.accepted += 1,
                    Action::Edit | Action::Reject => state.edited_or_rejected += 1,
                    Action::Skip => {}
                }
                if state.unlocked && !unlock_rule(state.accepted, state.edited_or_rejected) {
                    state.revoke_due = true;
                }
            }
            Entry::Engine(EngineEvent::AutoConfirmed { item, category }) => {
                match category_of.get(item.as_str()) {
                    None => {
                        return Err(format!(
                            "entry {at}: auto-confirm of '{item}', which is not in the plan"
                        ));
                    }
                    Some(planned) if *planned != category.as_str() => {
                        return Err(format!(
                            "entry {at}: '{item}' is in '{planned}' but was auto-confirmed \
                             under '{category}'"
                        ));
                    }
                    Some(_) => {}
                }
                let state = categories.entry(category.as_str()).or_default();
                if !state.unlocked {
                    return Err(format!(
                        "entry {at}: auto-confirm of '{item}' while '{category}' has not \
                         earned autonomy"
                    ));
                }
                if state.revoke_due {
                    return Err(format!(
                        "entry {at}: auto-confirm of '{item}' although '{category}' no longer \
                         satisfies the rule and must be revoked"
                    ));
                }
                if auto_confirmed.contains(item.as_str()) {
                    return Err(format!("entry {at}: '{item}' was auto-confirmed twice"));
                }
                if settled.contains(item.as_str()) {
                    return Err(format!(
                        "entry {at}: auto-confirm of '{item}', which the owner already reviewed"
                    ));
                }
                auto_confirmed.insert(item);
            }
            Entry::Engine(EngineEvent::Earned { category }) => {
                let state = categories.entry(category.as_str()).or_default();
                if state.unlocked {
                    return Err(format!(
                        "entry {at}: '{category}' earned autonomy twice without a revoke"
                    ));
                }
                if !unlock_rule(state.accepted, state.edited_or_rejected) {
                    return Err(format!(
                        "entry {at}: '{category}' earned autonomy with {} accepted and {} edited \
                         or rejected, which does not satisfy the rule",
                        state.accepted, state.edited_or_rejected
                    ));
                }
                state.unlocked = true;
            }
            Entry::Engine(EngineEvent::Revoked { category }) => {
                let state = categories.entry(category.as_str()).or_default();
                if !state.unlocked {
                    return Err(format!(
                        "entry {at}: '{category}' was revoked but had not earned autonomy"
                    ));
                }
                state.unlocked = false;
                state.revoke_due = false;
            }
            Entry::Engine(EngineEvent::LearningUpdated { .. }) => {}
        }
    }
    match due(&categories) {
        Some(category) => Err(format!(
            "end of the timeline: '{category}' no longer satisfies the rule and was never revoked"
        )),
        None => Ok(()),
    }
}

/// R10: the number of audits fits "each auto-confirm is audited with
/// probability 0.05" (two-sided exact binomial test).
pub fn check_audit_rate(timeline: &[Entry]) -> Result<(), String> {
    let mut auto_confirmed = 0_u64;
    // Items, not entries: a skipped audit that is shown again is one item.
    let mut audited_items: BTreeSet<&str> = BTreeSet::new();
    for entry in timeline {
        match entry {
            Entry::Engine(EngineEvent::AutoConfirmed { .. }) => auto_confirmed += 1,
            Entry::Reviewed {
                audit: true, item, ..
            } => {
                audited_items.insert(item);
            }
            _ => {}
        }
    }
    let audits = audited_items.len() as u64;
    if audits > auto_confirmed {
        return Err(format!(
            "{audits} audits for only {auto_confirmed} auto-confirmed items"
        ));
    }
    let mut ln_at_most = f64::NEG_INFINITY;
    let mut ln_at_least = f64::NEG_INFINITY;
    binomial_ln_terms(
        auto_confirmed as f64,
        auto_confirmed,
        1.0 - AUDIT_RATE,
        |i, ln_term| {
            if i <= audits {
                ln_at_most = ln_add(ln_at_most, ln_term);
            }
            if i >= audits {
                ln_at_least = ln_add(ln_at_least, ln_term);
            }
            true
        },
    );
    let tail = AUDIT_TAIL.ln();
    if ln_at_most < tail {
        return Err(format!(
            "{audits} audits for {auto_confirmed} auto-confirmed items: too few for a 5% audit rate"
        ));
    }
    if ln_at_least < tail {
        return Err(format!(
            "{audits} audits for {auto_confirmed} auto-confirmed items: too many for a 5% audit rate"
        ));
    }
    Ok(())
}

/// R11 (I9): every learning input is something the owner reacted to; an
/// auto-confirmed item only once it is audited.
pub fn check_i9(timeline: &[Entry]) -> Result<(), String> {
    let mut auto_confirmed: BTreeSet<&str> = BTreeSet::new();
    let mut reviewed: BTreeSet<&str> = BTreeSet::new();
    let mut audited: BTreeSet<&str> = BTreeSet::new();
    let mut recalled_asks: BTreeSet<&str> = BTreeSet::new();

    for (at, entry) in timeline.iter().enumerate() {
        match entry {
            Entry::Asked { ask, recalled, .. } => {
                if recalled.is_some() {
                    recalled_asks.insert(ask);
                }
            }
            Entry::Reviewed {
                item,
                action,
                audit,
                ..
            } => {
                reviewed.insert(item);
                // An audit counts only when it follows the auto-confirm.
                if *audit && *action != Action::Skip && auto_confirmed.contains(item.as_str()) {
                    audited.insert(item);
                }
            }
            Entry::Engine(EngineEvent::AutoConfirmed { item, .. }) => {
                auto_confirmed.insert(item);
            }
            Entry::Engine(EngineEvent::LearningUpdated { loop_no, inputs }) => {
                if !(1..=4).contains(loop_no) {
                    return Err(format!(
                        "entry {at}: learning loop {loop_no} does not exist (L1 to L4)"
                    ));
                }
                for input in inputs {
                    let input = input.as_str();
                    if recalled_asks.contains(input) {
                        continue;
                    }
                    if auto_confirmed.contains(input) {
                        if !audited.contains(input) {
                            return Err(format!(
                                "entry {at}: loop {loop_no} learned from '{input}', an unaudited \
                                 auto-confirm"
                            ));
                        }
                    } else if !reviewed.contains(input) {
                        return Err(format!(
                            "entry {at}: loop {loop_no} learned from '{input}', which the owner \
                             has not reviewed"
                        ));
                    }
                }
            }
            Entry::Engine(_) => {}
        }
    }
    Ok(())
}

// ----------------------------------------------------------------- metrics

/// R12: one row per plan week.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WeekMetrics {
    pub week: usize,
    /// Asks that repeat a question whose answer is confirmed when asked.
    pub repeats: usize,
    /// Repeats for which the target named exactly that item and the owner accepted.
    pub caught: usize,
    /// Asks for which the target showed any recall.
    pub recalls: usize,
    /// Recalls the owner dismissed.
    pub wrong_recalls: usize,
    /// The owner's load: every review of the week, audits and skips included.
    pub reviewed: usize,
}

pub fn metrics(plan: &Plan, timeline: &[Entry]) -> Vec<WeekMetrics> {
    let mut rows: Vec<WeekMetrics> = plan
        .weeks
        .iter()
        .map(|week| WeekMetrics {
            week: week.n,
            ..WeekMetrics::default()
        })
        .collect();
    let mut confirmed = Confirmed::default();

    for entry in timeline {
        match entry {
            Entry::Asked {
                week,
                ask,
                recalled,
                accepted,
            } => {
                if let Some(row) = rows.iter_mut().find(|row| row.week == *week) {
                    if let Some(target) = plan.gold.repeats.get(ask)
                        && confirmed.contains(target)
                    {
                        row.repeats += 1;
                        if recalled.as_ref() == Some(target) && *accepted {
                            row.caught += 1;
                        }
                    }
                    if recalled.is_some() {
                        row.recalls += 1;
                        if !accepted {
                            row.wrong_recalls += 1;
                        }
                    }
                }
            }
            Entry::Reviewed { week, .. } => {
                if let Some(row) = rows.iter_mut().find(|row| row.week == *week) {
                    row.reviewed += 1;
                }
            }
            Entry::Engine(_) => {}
        }
        confirmed.apply(entry);
    }
    rows
}

fn share(part: usize, whole: usize) -> Option<f64> {
    (whole > 0).then(|| part as f64 / whole as f64)
}

/// Σ caught / Σ repeats; `None` (not measured) without repeats.
pub fn catch_rate(weeks: &[WeekMetrics]) -> Option<f64> {
    share(
        weeks.iter().map(|w| w.caught).sum(),
        weeks.iter().map(|w| w.repeats).sum(),
    )
}

/// Σ wrong recalls / Σ recalls; `None` (not measured) without recalls.
pub fn wrong_recall_share(weeks: &[WeekMetrics]) -> Option<f64> {
    share(
        weeks.iter().map(|w| w.wrong_recalls).sum(),
        weeks.iter().map(|w| w.recalls).sum(),
    )
}

// ------------------------------------------------------------ review time

/// Seconds the owner spends on one review, per action (specs/T9c R1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReviewTimes {
    pub accept: u64,
    pub edit: u64,
    pub reject: u64,
    pub skip: u64,
}

impl ReviewTimes {
    /// Decision 056 §1: the starting values, assumed, not measured. X2's
    /// measured medians replace them by passing another `ReviewTimes`.
    pub const ASSUMED: ReviewTimes = ReviewTimes {
        accept: 15,
        edit: 60,
        reject: 10,
        skip: 3,
    };

    pub fn seconds(&self, action: Action) -> u64 {
        match action {
            Action::Accept => self.accept,
            Action::Edit => self.edit,
            Action::Reject => self.reject,
            Action::Skip => self.skip,
        }
    }
}

/// The owner's review time in one plan week (specs/T9c R2).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WeekLoad {
    pub week: usize,
    pub seconds: u64,
}

impl WeekLoad {
    /// R3: seconds / 60, not rounded.
    pub fn minutes(&self) -> f64 {
        self.seconds as f64 / 60.0
    }
}

/// R2: one row per plan week, in plan order. Every `Reviewed` entry of the
/// week costs its action's time, audits included (the same entries as
/// `WeekMetrics::reviewed`); asks and engine events cost nothing; entries of
/// a week not in the plan are ignored.
pub fn review_load(plan: &Plan, timeline: &[Entry], times: &ReviewTimes) -> Vec<WeekLoad> {
    let mut rows: Vec<WeekLoad> = plan
        .weeks
        .iter()
        .map(|week| WeekLoad {
            week: week.n,
            seconds: 0,
        })
        .collect();
    for entry in timeline {
        if let Entry::Reviewed { week, action, .. } = entry
            && let Some(row) = rows.iter_mut().find(|row| row.week == *week)
        {
            row.seconds += times.seconds(*action);
        }
    }
    rows
}

/// R4: minutes per week, one decimal; when the times are the assumed set,
/// a last line says so (decision 056, consequences).
pub fn review_report(load: &[WeekLoad], times: &ReviewTimes) -> String {
    let mut out: Vec<String> = load
        .iter()
        .map(|w| format!("week {}: {:.1} min", w.week, w.minutes()))
        .collect();
    if *times == ReviewTimes::ASSUMED {
        let t = ReviewTimes::ASSUMED;
        out.push(format!(
            "review times are assumed (decision 056 §1: accept {} s, edit {} s, reject {} s, \
             skip {} s), not measured",
            t.accept, t.edit, t.reject, t.skip
        ));
    }
    out.join("\n")
}

// -------------------------------------------------------- reference target

/// Smallest number of unedited accepts that unlocks, per number of edits and
/// rejects (specs/T9 R8, computed with exact fractions). Kept as a table so
/// the model does not share code with `unlock_rule`.
const MODEL_MIN_ACCEPTS: [u64; 11] = [58, 91, 121, 149, 176, 202, 227, 252, 277, 301, 325];

/// R13: an in-memory model of formal model §13 with perfect recall.
pub struct RefTarget {
    rng: Rng,
    /// Captured item id → category.
    categories: BTreeMap<String, String>,
    confirmed: BTreeSet<String>,
    auto_confirmed: BTreeSet<String>,
    pending: Vec<QueueItem>,
    /// Category → (accepted, edited or rejected).
    counts: BTreeMap<String, (u64, u64)>,
    unlocked: BTreeSet<String>,
    events: Vec<EngineEvent>,
}

impl RefTarget {
    pub fn new(seed: u64) -> RefTarget {
        RefTarget {
            rng: Rng::new(seed),
            categories: BTreeMap::new(),
            confirmed: BTreeSet::new(),
            auto_confirmed: BTreeSet::new(),
            pending: Vec::new(),
            counts: BTreeMap::new(),
            unlocked: BTreeSet::new(),
            events: Vec::new(),
        }
    }

    /// The model's own reading of the rule: the table, up to 10 edits and rejects.
    fn model_allows(accepted: u64, edited_or_rejected: u64) -> bool {
        usize::try_from(edited_or_rejected)
            .ok()
            .and_then(|r| MODEL_MIN_ACCEPTS.get(r))
            .is_some_and(|min| accepted >= *min)
    }
}

impl OwnerTarget for RefTarget {
    fn ask(&mut self, ask: &Ask) -> Option<String> {
        let rest = ask.wording.strip_prefix("Q[")?;
        let item = &rest[..rest.find(']')?];
        self.confirmed.contains(item).then(|| item.to_string())
    }

    fn recall_answer(&mut self, ask: &str, accepted: bool) {
        if !accepted {
            self.events.push(EngineEvent::LearningUpdated {
                loop_no: 2,
                inputs: vec![ask.to_string()],
            });
        }
    }

    fn capture(&mut self, session: &Session) {
        for item in &session.items {
            self.categories
                .insert(item.id.clone(), item.category.clone());
            if self.unlocked.contains(&item.category) {
                self.events.push(EngineEvent::AutoConfirmed {
                    item: item.id.clone(),
                    category: item.category.clone(),
                });
                self.confirmed.insert(item.id.clone());
                self.auto_confirmed.insert(item.id.clone());
                if self.rng.below(20) == 0 {
                    self.pending.push(QueueItem {
                        item: item.id.clone(),
                        audit: true,
                    });
                }
            } else {
                self.pending.push(QueueItem {
                    item: item.id.clone(),
                    audit: false,
                });
            }
        }
    }

    fn queue(&mut self) -> Vec<QueueItem> {
        std::mem::take(&mut self.pending)
    }

    fn review(&mut self, item: &str, action: Action) {
        let Some(category) = self.categories.get(item).cloned() else {
            return;
        };
        let counts = self.counts.entry(category.clone()).or_default();
        match action {
            Action::Accept => {
                counts.0 += 1;
                self.confirmed.insert(item.to_string());
            }
            Action::Edit => {
                counts.1 += 1;
                self.confirmed.insert(item.to_string());
            }
            Action::Reject => {
                counts.1 += 1;
                self.confirmed.remove(item);
            }
            Action::Skip => {}
        }
        let allowed = RefTarget::model_allows(counts.0, counts.1);
        let unlocked = self.unlocked.contains(&category);
        if allowed && !unlocked {
            self.unlocked.insert(category.clone());
            self.events.push(EngineEvent::Earned { category });
        } else if unlocked && !allowed {
            self.unlocked.remove(&category);
            self.events.push(EngineEvent::Revoked { category });
        }
        // Decision 032: L1 learns from edits and rejects, L3 from skipped
        // candidates. A skipped audit is not an owner judgement.
        let loop_no = match action {
            Action::Edit | Action::Reject => Some(1),
            Action::Skip if !self.auto_confirmed.contains(item) => Some(3),
            Action::Accept | Action::Skip => None,
        };
        if let Some(loop_no) = loop_no {
            self.events.push(EngineEvent::LearningUpdated {
                loop_no,
                inputs: vec![item.to_string()],
            });
        }
    }

    fn events(&self) -> Vec<EngineEvent> {
        self.events.clone()
    }
}

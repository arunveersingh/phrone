//! Typed objects over the event store (specs/C3; decisions 030, 031, 043).
//!
//! The core keeps its own lifecycle tables. `tests/models/mod.rs` stays the
//! independent reference; `core/tests/ledger_tables.rs` compares the two
//! row by row. This module also holds the event vocabulary of decision 043
//! and the fold: validation (requirements R3–R8), application, and the
//! derived steps of requirements §5.

use std::collections::{BTreeMap, BTreeSet};

use crate::bound::{self, Budget};

/// The five object kinds of C3.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ObjectKind {
    Decision,
    Question,
    Wording,
    Fact,
    Link,
}

impl ObjectKind {
    /// Every kind, in table order.
    pub const ALL: [ObjectKind; 5] = [
        ObjectKind::Decision,
        ObjectKind::Question,
        ObjectKind::Wording,
        ObjectKind::Fact,
        ObjectKind::Link,
    ];

    /// The id prefix of requirements R1.
    pub fn id_prefix(self) -> &'static str {
        match self {
            ObjectKind::Decision => "dec_",
            ObjectKind::Question => "q_",
            ObjectKind::Wording => "qi_",
            ObjectKind::Fact => "fact_",
            ObjectKind::Link => "lnk_",
        }
    }

    /// The first part of this kind's event names (`decision.confirmed`).
    pub fn event_prefix(self) -> &'static str {
        match self {
            ObjectKind::Decision => "decision",
            ObjectKind::Question => "question",
            ObjectKind::Wording => "wording",
            ObjectKind::Fact => "fact",
            ObjectKind::Link => "link",
        }
    }

    fn from_event_prefix(s: &str) -> Option<ObjectKind> {
        ObjectKind::ALL.into_iter().find(|k| k.event_prefix() == s)
    }
}

/// Typed links (formal model §4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LinkType {
    SameAs,
    PartOf,
    Answers,
    Raises,
    Assumes,
    Supersedes,
    Reverses,
    Follows,
}

impl LinkType {
    pub const ALL: [LinkType; 8] = [
        LinkType::SameAs,
        LinkType::PartOf,
        LinkType::Answers,
        LinkType::Raises,
        LinkType::Assumes,
        LinkType::Supersedes,
        LinkType::Reverses,
        LinkType::Follows,
    ];

    /// The stored name (record spec §5.7).
    pub fn as_str(self) -> &'static str {
        match self {
            LinkType::SameAs => "same_as",
            LinkType::PartOf => "part_of",
            LinkType::Answers => "answers",
            LinkType::Raises => "raises",
            LinkType::Assumes => "assumes",
            LinkType::Supersedes => "supersedes",
            LinkType::Reverses => "reverses",
            LinkType::Follows => "follows",
        }
    }

    /// Inverse of `as_str`.
    pub fn parse(s: &str) -> Option<LinkType> {
        LinkType::ALL.into_iter().find(|t| t.as_str() == s)
    }

    /// The signature check of requirements R5 (I2). `follows` is any → any.
    pub fn allows(self, from: ObjectKind, to: ObjectKind) -> bool {
        use ObjectKind::{Decision as D, Fact as F, Question as Q, Wording as W};
        if from == ObjectKind::Link || to == ObjectKind::Link {
            return false;
        }
        match self {
            LinkType::SameAs => from == W && to == Q,
            LinkType::PartOf => from == Q && to == Q,
            LinkType::Answers => from == D && to == Q,
            LinkType::Raises => matches!(from, D | F) && to == Q,
            LinkType::Assumes => from == D && matches!(to, D | F),
            LinkType::Supersedes | LinkType::Reverses => from == D && to == D,
            LinkType::Follows => true,
        }
    }
}

/// What a reader sees of one object (requirements R12).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObjectView {
    pub id: String,
    pub kind: ObjectKind,
    pub state: &'static str,
    pub in_use: bool,
    /// Sequence number of the event of yours that first put it in use (R6).
    pub confirmed_at: Option<u64>,
    /// For links: type, from, to.
    pub link: Option<(LinkType, String, String)>,
}

/// The "no object yet" source of creation transitions.
pub const NONE: &str = "∅";

/// Who takes a step (formal model §5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Actor {
    /// The owner (`human_explicit`).
    You,
    /// Phrone (`engine`, `mined`).
    Phrone,
    /// Whoever records a change in the world.
    World,
    /// The owner deleting or forgetting (also `human_explicit`).
    YouDelete,
}

type Row = (u8, &'static str, &'static str);

const DECISION_STATES: &[&str] = &[
    "Proposed",
    "Active",
    "Rejected",
    "NeedsReview",
    "Superseded",
    "Deleted",
];
const DECISION_ROWS: &[Row] = &[
    (1, NONE, "Proposed"),
    (2, "Proposed", "Active"),
    (3, "Proposed", "Rejected"),
    (4, "Active", "NeedsReview"),
    (5, "NeedsReview", "Active"),
    (6, "Active", "Superseded"),
    (6, "NeedsReview", "Superseded"),
    (7, "Active", "Superseded"),
    (7, "NeedsReview", "Superseded"),
    (8, "Active", "Deleted"),
    (8, "NeedsReview", "Deleted"),
    (8, "Superseded", "Deleted"),
    // Decision 046, requirements R18m: forget reaches every decision state.
    (8, "Proposed", "Deleted"),
    (8, "Rejected", "Deleted"),
];

const QUESTION_STATES: &[&str] = &["Proposed", "Open", "Merged", "Rejected", "Answered"];
const QUESTION_ROWS: &[Row] = &[
    (1, NONE, "Proposed"),
    (2, "Proposed", "Open"),
    (3, "Proposed", "Merged"),
    (4, "Proposed", "Rejected"),
    (5, "Open", "Answered"),
    (6, "Answered", "Open"),
    (7, "Answered", "Answered"),
];

const WORDING_STATES: &[&str] = &["Captured", "Linked", "Forgotten"];
const WORDING_ROWS: &[Row] = &[
    (1, NONE, "Captured"),
    (2, "Captured", "Linked"),
    (3, "Captured", "Forgotten"),
    (3, "Linked", "Forgotten"),
];

const FACT_STATES: &[&str] = &["Proposed", "Current", "Unused", "Withdrawn", "Rejected"];
const FACT_ROWS: &[Row] = &[
    (1, NONE, "Proposed"),
    (2, NONE, "Current"),
    (3, "Proposed", "Current"),
    (4, "Proposed", "Rejected"),
    (5, "Current", "Current"),
    (6, "Current", "Unused"),
    (7, "Unused", "Current"),
    (8, "Unused", "Withdrawn"),
    (9, "Current", "Withdrawn"),
    (9, "Unused", "Withdrawn"),
];

const LINK_STATES: &[&str] = &[
    "Proposed",
    "Confirmed",
    "Rejected",
    "History",
    "ContentGone",
];
const LINK_ROWS: &[Row] = &[
    (1, NONE, "Proposed"),
    (2, "Proposed", "Confirmed"),
    (3, "Proposed", "Rejected"),
    (4, "Confirmed", "History"),
    (5, "Confirmed", "ContentGone"),
    (5, "History", "ContentGone"),
];

/// Every state of `kind` (creation source `"∅"` not included).
pub fn states(kind: ObjectKind) -> &'static [&'static str] {
    match kind {
        ObjectKind::Decision => DECISION_STATES,
        ObjectKind::Question => QUESTION_STATES,
        ObjectKind::Wording => WORDING_STATES,
        ObjectKind::Fact => FACT_STATES,
        ObjectKind::Link => LINK_STATES,
    }
}

/// The in-use states of `kind`.
pub fn in_use_states(kind: ObjectKind) -> &'static [&'static str] {
    match kind {
        ObjectKind::Decision => &["Active"],
        ObjectKind::Question => &["Open", "Answered"],
        ObjectKind::Wording => &["Linked"],
        ObjectKind::Fact => &["Current"],
        ObjectKind::Link => &["Confirmed"],
    }
}

/// The numbered transitions of `kind`: (number, from, to). A step with
/// several sources appears once per source.
pub fn transitions(kind: ObjectKind) -> &'static [(u8, &'static str, &'static str)] {
    match kind {
        ObjectKind::Decision => DECISION_ROWS,
        ObjectKind::Question => QUESTION_ROWS,
        ObjectKind::Wording => WORDING_ROWS,
        ObjectKind::Fact => FACT_ROWS,
        ObjectKind::Link => LINK_ROWS,
    }
}

/// The actor of step `n` of `kind` (the same for every source state).
pub fn actor(kind: ObjectKind, n: u8) -> Option<Actor> {
    use Actor::{Phrone, World, You, YouDelete};
    let a = match (kind, n) {
        (ObjectKind::Decision, 1) => Phrone,
        (ObjectKind::Decision, 2 | 3 | 5 | 6 | 7) => You,
        (ObjectKind::Decision, 4) => World,
        (ObjectKind::Decision, 8) => YouDelete,
        (ObjectKind::Question, 1 | 7) => Phrone,
        (ObjectKind::Question, 2..=5) => You,
        (ObjectKind::Question, 6) => World,
        (ObjectKind::Wording, 1) => Phrone,
        (ObjectKind::Wording, 2) => You,
        (ObjectKind::Wording, 3) => YouDelete,
        (ObjectKind::Fact, 1 | 6 | 7) => Phrone,
        (ObjectKind::Fact, 2 | 3 | 4 | 8) => You,
        (ObjectKind::Fact, 5 | 9) => World,
        (ObjectKind::Link, 1) => Phrone,
        (ObjectKind::Link, 2 | 3) => You,
        (ObjectKind::Link, 4) => World,
        (ObjectKind::Link, 5) => YouDelete,
        _ => return None,
    };
    Some(a)
}

/// The event kinds of step `n` of `kind` (decision 043; requirements §3).
/// Empty for a derived step and for a number the machine does not have.
pub fn event_kinds(kind: ObjectKind, n: u8) -> &'static [&'static str] {
    match (kind, n) {
        (ObjectKind::Decision, 1) => &["decision.proposed"],
        (ObjectKind::Decision, 2) => &["decision.confirmed"],
        (ObjectKind::Decision, 3) => &["decision.rejected"],
        (ObjectKind::Decision, 5) => &["decision.reconfirmed"],
        (ObjectKind::Decision, 6) => &["decision.superseded"],
        (ObjectKind::Decision, 7) => &["decision.reversed"],
        (ObjectKind::Decision, 8) => &[
            "decision.excluded",
            "decision.retracted",
            "decision.forgotten",
        ],
        (ObjectKind::Question, 1) => &["question.recorded"],
        (ObjectKind::Question, 2) => &["question.confirmed"],
        (ObjectKind::Question, 3) => &["question.merged"],
        (ObjectKind::Question, 4) => &["question.rejected"],
        (ObjectKind::Question, 7) => &["question.asked_again"],
        (ObjectKind::Wording, 1) => &["wording.captured"],
        (ObjectKind::Wording, 3) => &["wording.forgotten"],
        (ObjectKind::Fact, 1 | 2) => &["fact.recorded"],
        (ObjectKind::Fact, 3) => &["fact.confirmed"],
        (ObjectKind::Fact, 4) => &["fact.rejected"],
        (ObjectKind::Fact, 5) => &["fact.revised"],
        (ObjectKind::Fact, 8) => &["fact.removed"],
        (ObjectKind::Fact, 9) => &["fact.withdrawn"],
        (ObjectKind::Link, 1) => &["link.proposed"],
        (ObjectKind::Link, 2) => &["link.confirmed"],
        (ObjectKind::Link, 3) => &["link.rejected"],
        _ => &[],
    }
}

/// The two kinds that destroy the object's key (requirements R2).
pub(crate) fn forgets(kind: &str) -> bool {
    matches!(kind, "decision.forgotten" | "wording.forgotten")
}

fn target(kind: ObjectKind, from: &str, n: u8) -> Option<&'static str> {
    transitions(kind)
        .iter()
        .find(|(m, f, _)| *m == n && *f == from)
        .map(|(_, _, t)| *t)
}

/// The state step `e` moves the existing object `o` to, if the step is
/// allowed from its state. Beyond the table (requirements R18, decision 046):
/// - `decision.excluded` and `decision.retracted` keep their paths, from
///   Active, Needs review and Superseded only;
/// - `decision.forgotten` is also taken on a Deleted decision that was
///   excluded or retracted (state stays Deleted), and never on a decision
///   already forgotten (a decision is forgotten once).
fn step_target(o: &Obj, e: &Ev) -> Option<&'static str> {
    let n = e.transition;
    match e.kind.as_str() {
        "decision.excluded" | "decision.retracted"
            if !matches!(o.state, "Active" | "NeedsReview" | "Superseded") =>
        {
            None
        }
        "decision.forgotten" if o.forgotten => None,
        "decision.forgotten" if o.state == "Deleted" => Some("Deleted"),
        _ => target(o.kind, o.state, n),
    }
}

fn is_in_use(kind: ObjectKind, state: &str) -> bool {
    in_use_states(kind).contains(&state)
}

// ---------------------------------------------------------------------------
// The fold.
// ---------------------------------------------------------------------------

/// One event as the fold sees it: read from a write or from the store.
#[derive(Clone, Debug)]
pub(crate) struct Ev {
    pub kind: String,
    pub provenance: String,
    pub object_id: String,
    pub transition: u8,
    /// `decision.superseded` names `by`, `question.merged` names `into`,
    /// `question.asked_again` names `wording`.
    pub partner: Option<String>,
    /// `link.proposed`: type, from, to.
    pub link: Option<(LinkType, String, String)>,
    /// Whether the event carries content (for a link: its basis quote).
    pub has_content: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct Obj {
    pub id: String,
    pub kind: ObjectKind,
    pub state: &'static str,
    pub confirmed_at: Option<u64>,
    pub link: Option<(LinkType, String, String)>,
    /// Its content key was destroyed (`decision.forgotten`, `wording.forgotten`).
    pub forgotten: bool,
    /// A link created with a basis quote.
    pub has_quote: bool,
    /// A Merged question: the question it joined (R19 cycle check).
    pub merged_into: Option<String>,
}

impl Obj {
    fn view(&self) -> ObjectView {
        ObjectView {
            id: self.id.clone(),
            kind: self.kind,
            state: self.state,
            in_use: is_in_use(self.kind, self.state),
            confirmed_at: self.confirmed_at,
            link: self.link.clone(),
        }
    }
}

fn is_active_decision(o: &Obj) -> bool {
    o.kind == ObjectKind::Decision && matches!(o.state, "Active" | "NeedsReview")
}

/// Rejected links no longer count for the shape rules of R5.
fn link_live(o: &Obj) -> bool {
    o.state != "Rejected"
}

/// A needs-review flag (specs/C4 R5; record spec §6.24): derived state of
/// the fold, rebuilt by replay (decision 049 point 1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Flag {
    /// The flagged decision (`target_id`).
    pub decision: String,
    /// The changed decision or fact (`cause_id`).
    pub cause: String,
    /// Sequence number of the change that raised it.
    pub seq: u64,
    /// Decision ids from `decision` down to `cause`, both ends included;
    /// each step a confirmed `assumes` link at the change.
    pub path: Vec<String>,
}

/// Whether step `n` of `kind`, taken from state `from`, is a change
/// (specs/C4 §1): Decision #6, #7, #8 (but not a forget of a decision
/// already Deleted, decision 049 point 4), Fact #5, #9.
fn is_change(kind: ObjectKind, n: u8, from: &str) -> bool {
    match kind {
        ObjectKind::Decision => matches!(n, 6 | 7) || (n == 8 && from != "Deleted"),
        ObjectKind::Fact => matches!(n, 5 | 9),
        _ => false,
    }
}

/// The folded state: every object in creation order.
#[derive(Clone, Debug, Default)]
pub(crate) struct Fold {
    objs: Vec<Obj>,
    index: BTreeMap<String, usize>,
    /// Raised flags by (flagged decision, cause) (specs/C4 R4): the change's
    /// seq and the tree its path is read from (specs/C4b).
    flags: BTreeMap<(String, String), Raised>,
    /// One BFS tree per change that raised a flag (specs/C4b R2, R3).
    trees: BTreeMap<u64, Tree>,
    next_tree: u64,
}

/// A raised flag's own data; decision and cause are its key.
#[derive(Clone, Debug)]
struct Raised {
    seq: u64,
    tree: u64,
}

/// The parent links one propagation found (specs/C4b R2): each reached
/// decision to the node it was reached from; the cause has none. `live`
/// counts the flags still reading it (R3).
#[derive(Clone, Debug)]
struct Tree {
    parent: BTreeMap<String, String>,
    live: usize,
}

impl Fold {
    /// Every raised flag, ordered by the flagged decision's creation order,
    /// then by the change seq (specs/C4 R14).
    pub fn flags(&self) -> Vec<Flag> {
        let mut out: Vec<(usize, Flag)> = self
            .flags
            .iter()
            .map(|((d, c), r)| {
                (
                    self.index.get(d).copied().unwrap_or(usize::MAX),
                    Flag {
                        decision: d.clone(),
                        cause: c.clone(),
                        seq: r.seq,
                        path: self.path(d, r.tree),
                    },
                )
            })
            .collect();
        out.sort_by(|(a, x), (b, y)| (a, x.seq, &x.cause).cmp(&(b, y.seq, &y.cause)));
        out.into_iter().map(|(_, f)| f).collect()
    }

    /// specs/C4b R1: the path from `d` to the cause, rebuilt from the tree
    /// of the change that raised the flag (C4 R5: the BFS's first path).
    fn path(&self, d: &str, tree: u64) -> Vec<String> {
        let mut path = vec![d.to_string()];
        if let Some(t) = self.trees.get(&tree) {
            let mut at = d;
            while let Some(p) = t.parent.get(at) {
                path.push(p.clone());
                at = p;
            }
        }
        path
    }

    /// specs/C4b R3: drop the flags of decision `id`, and every tree no flag
    /// reads any more.
    fn clear_flags(&mut self, id: &str) {
        let trees = &mut self.trees;
        self.flags.retain(|(d, _), r| {
            if d != id {
                return true;
            }
            if let Some(t) = trees.get_mut(&r.tree) {
                t.live -= 1;
                if t.live == 0 {
                    trees.remove(&r.tree);
                }
            }
            false
        });
    }

    /// specs/C4b R2, R3: parent links held to rebuild flag paths.
    pub(crate) fn stored_ids(&self) -> usize {
        self.trees.values().map(|t| t.parent.len()).sum()
    }

    /// Facts an active decision rests on: the `to` end of a Confirmed
    /// `assumes` link from an active decision (specs/C4 R9).
    fn used_facts(&self) -> BTreeSet<String> {
        self.links()
            .filter(|(o, (t, _, _))| *t == LinkType::Assumes && o.state == "Confirmed")
            .filter(|(_, (_, from, _))| self.get(from).is_some_and(is_active_decision))
            .filter(|(_, (_, _, to))| self.get(to).is_some_and(|x| x.kind == ObjectKind::Fact))
            .map(|(_, (_, _, to))| to.clone())
            .collect()
    }

    /// Flag(x) (formal model §6; specs/C4 R1–R5): one breadth-first search
    /// backwards from `x` over the confirmed `assumes` links in place now,
    /// each object and link visited once. Every reached active decision gets
    /// a flag with cause `x`, unless it already has one (R4). The path is the
    /// one the search finds first; links are taken in creation order.
    fn propagate(&mut self, x: &str, seq: u64) {
        // Reverse adjacency, `to → [from]`, in link creation order.
        let mut back: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for (o, (t, from, to)) in self.links() {
            if *t == LinkType::Assumes && o.state == "Confirmed" {
                back.entry(to.as_str()).or_default().push(from.as_str());
            }
        }
        let mut parent: BTreeMap<&str, &str> = BTreeMap::new();
        let mut seen: BTreeSet<&str> = BTreeSet::from([x]);
        let mut order: Vec<&str> = Vec::new();
        let mut queue = std::collections::VecDeque::from([x]);
        while let Some(y) = queue.pop_front() {
            for &d in back.get(y).map(Vec::as_slice).unwrap_or(&[]) {
                if seen.insert(d) {
                    parent.insert(d, y);
                    order.push(d);
                    queue.push_back(d);
                }
            }
        }
        let raised: Vec<&str> = order
            .into_iter()
            .filter(|d| {
                self.get(d).is_some_and(is_active_decision)
                    && !self.flags.contains_key(&(d.to_string(), x.to_string()))
            })
            .collect();
        if raised.is_empty() {
            return;
        }
        // specs/C4b R2 (review L1): the parent links on the new flags' paths
        // only, each kept once.
        let mut kept: BTreeMap<String, String> = BTreeMap::new();
        for &d in &raised {
            let mut at = d;
            while let Some(&p) = parent.get(at) {
                if kept.insert(at.to_string(), p.to_string()).is_some() {
                    break;
                }
                at = p;
            }
        }
        let parent = kept;
        let keys: Vec<(String, String)> = raised
            .iter()
            .map(|d| (d.to_string(), x.to_string()))
            .collect();
        let tree = self.next_tree;
        self.next_tree += 1;
        self.trees.insert(
            tree,
            Tree {
                parent,
                live: keys.len(),
            },
        );
        for k in keys {
            self.flags.insert(k, Raised { seq, tree });
        }
    }

    pub fn views(&self) -> Vec<ObjectView> {
        self.objs.iter().map(Obj::view).collect()
    }

    pub fn view(&self, id: &str) -> Option<ObjectView> {
        self.get(id).map(Obj::view)
    }

    pub fn get(&self, id: &str) -> Option<&Obj> {
        self.index.get(id).map(|&i| &self.objs[i])
    }

    pub fn objs(&self) -> &[Obj] {
        &self.objs
    }

    fn links(&self) -> impl Iterator<Item = (&Obj, &(LinkType, String, String))> {
        self.objs
            .iter()
            .filter_map(|o| o.link.as_ref().map(|l| (o, l)))
    }

    /// Active decisions with a confirmed `answers` link to `q`.
    pub fn active_answers(&self, q: &str) -> BTreeSet<String> {
        self.links()
            .filter(|(o, (t, _, to))| *t == LinkType::Answers && to == q && o.state == "Confirmed")
            .filter(|(_, (_, from, _))| self.get(from).is_some_and(is_active_decision))
            .map(|(_, (_, from, _))| from.clone())
            .collect()
    }

    /// Ids of the active decisions, in creation order.
    pub fn active_decisions(&self) -> Vec<String> {
        self.objs
            .iter()
            .filter(|o| is_active_decision(o))
            .map(|o| o.id.clone())
            .collect()
    }

    /// Whether a path of live `t` links leads from `start` to `goal`. At most
    /// n + 1 steps (specs/C4d R2); a fault that would loop is an error.
    fn reaches(&self, t: LinkType, start: &str, goal: &str) -> Result<bool, String> {
        let mut budget = Budget::new(
            "Fold::reaches did not end",
            bound::search_steps(self.objs.len()),
        );
        let mut seen: BTreeSet<&str> = BTreeSet::from([start]);
        let mut todo = vec![start];
        while let Some(x) = todo.pop() {
            budget.spend()?;
            if x == goal {
                return Ok(true);
            }
            for (o, (lt, from, to)) in self.links() {
                if *lt == t && link_live(o) && from == x && seen.insert(to.as_str()) {
                    todo.push(to.as_str());
                }
            }
        }
        Ok(false)
    }

    /// Check `e` against the folded state (requirements R3–R8). Changes nothing.
    pub fn check(&self, e: &Ev) -> Result<(), String> {
        let kind = e
            .kind
            .split_once('.')
            .and_then(|(p, _)| ObjectKind::from_event_prefix(p))
            .ok_or_else(|| format!("unknown event kind {:?}", e.kind))?;
        let n = e.transition;
        if !event_kinds(kind, n).contains(&e.kind.as_str()) {
            return Err(format!(
                "{} does not name {kind:?} step #{n} (decision 043)",
                e.kind
            ));
        }
        let actor = actor(kind, n).ok_or_else(|| format!("{kind:?} has no step #{n}"))?;
        check_provenance(actor, &e.kind, &e.provenance)?;
        if target(kind, NONE, n).is_some() {
            // A creation.
            if self.index.contains_key(&e.object_id) {
                return Err(format!("{} already exists", e.object_id));
            }
            if !e.object_id.starts_with(kind.id_prefix())
                || e.object_id.len() <= kind.id_prefix().len()
            {
                return Err(format!(
                    "{kind:?} id {:?} must start with {}",
                    e.object_id,
                    kind.id_prefix()
                ));
            }
            if kind == ObjectKind::Link {
                let (t, from, to) = e.link.as_ref().ok_or("link.proposed without ends")?;
                self.check_link(*t, from, to)?;
            }
            return Ok(());
        }
        let o = self
            .get(&e.object_id)
            .ok_or_else(|| format!("no object {}", e.object_id))?;
        if o.kind != kind {
            return Err(format!("{} is a {:?}, not a {kind:?}", o.id, o.kind));
        }
        let to = step_target(o, e).ok_or_else(|| {
            let what = if o.forgotten {
                " (already forgotten)"
            } else {
                ""
            };
            format!("{} {}: not from {}{what}", e.kind, o.id, o.state)
        })?;
        self.check_step(e, o, to)
    }

    /// R7 and R8 for a step of an existing object.
    fn check_step(&self, e: &Ev, o: &Obj, to: &str) -> Result<(), String> {
        // R7: confirming a decision must not give a question a second answer.
        if o.kind == ObjectKind::Decision
            && !is_active_decision(o)
            && matches!(to, "Active" | "NeedsReview")
        {
            for (lo, (t, from, q)) in self.links() {
                if *t == LinkType::Answers
                    && *from == o.id
                    && lo.state == "Confirmed"
                    && !self.active_answers(q).is_empty()
                {
                    return Err(format!("I4: question {q} already has an active answer"));
                }
            }
        }
        // R7: confirming an `answers` link from an active decision.
        if let Some((LinkType::Answers, from, q)) = &o.link
            && to == "Confirmed"
            && self.get(from).is_some_and(is_active_decision)
            && self.active_answers(q).iter().any(|d| d != from)
        {
            return Err(format!("I4: question {q} already has an active answer"));
        }
        // R8: named partners.
        let want = match e.kind.as_str() {
            "decision.superseded" => Some(ObjectKind::Decision),
            "question.merged" => Some(ObjectKind::Question),
            "question.asked_again" => Some(ObjectKind::Wording),
            _ => None,
        };
        if let Some(want) = want {
            let p = e
                .partner
                .as_deref()
                .ok_or_else(|| format!("{} must name a {want:?}", e.kind))?;
            let po = self
                .get(p)
                .ok_or_else(|| format!("{}: no object {p}", e.kind))?;
            if po.kind != want {
                return Err(format!("{}: {p} is not a {want:?}", e.kind));
            }
            if po.id == o.id {
                return Err(format!("{}: {p} names itself", e.kind));
            }
            if want == ObjectKind::Wording && po.state == "Forgotten" {
                return Err(format!("{}: wording {p} was forgotten", e.kind));
            }
            // R22 (replaces R19's reading): a named partner is already
            // confirmed, so it can never be rejected afterwards.
            if want == ObjectKind::Decision && !matches!(po.state, "Active" | "NeedsReview") {
                return Err(format!("{}: decision {p} is {}", e.kind, po.state));
            }
            if want == ObjectKind::Question {
                if !matches!(po.state, "Open" | "Answered" | "Merged") {
                    return Err(format!("{}: question {p} is {}", e.kind, po.state));
                }
                // R19's cycle rule stays as a guard. With R22 it cannot be
                // reached through accepted events (§8e "Consequence").
                if self.merges_lead_to(p, &o.id) {
                    return Err(format!("{}: merging into {p} would close a cycle", e.kind));
                }
            }
        }
        Ok(())
    }

    /// Whether following `merged_into` from `start`, merge after merge,
    /// reaches `goal` (R19). Bounded by the number of objects, so a damaged
    /// fold cannot make it loop.
    fn merges_lead_to(&self, start: &str, goal: &str) -> bool {
        let mut x = start;
        for _ in 0..=self.objs.len() {
            if x == goal {
                return true;
            }
            match self.get(x).and_then(|o| o.merged_into.as_deref()) {
                Some(next) => x = next,
                None => return false,
            }
        }
        false
    }

    /// R5 (I2) and R6 (I3) for a new link.
    fn check_link(&self, t: LinkType, from: &str, to: &str) -> Result<(), String> {
        let a = self.get(from).ok_or_else(|| format!("no object {from}"))?;
        let b = self.get(to).ok_or_else(|| format!("no object {to}"))?;
        if a.kind == ObjectKind::Link || b.kind == ObjectKind::Link {
            return Err("link ends must not be links".into());
        }
        if !t.allows(a.kind, b.kind) {
            return Err(format!(
                "I2: {} is not {:?} → {:?}",
                t.as_str(),
                a.kind,
                b.kind
            ));
        }
        if from == to && t != LinkType::Follows {
            return Err(format!("{}: self link", t.as_str()));
        }
        let mut live = self
            .links()
            .filter(|(o, (lt, _, _))| *lt == t && link_live(o))
            .map(|(_, l)| l);
        match t {
            LinkType::SameAs | LinkType::Answers => {
                if live.any(|(_, f, _)| f == from) {
                    return Err(format!("I2: {} is a function; {from} has one", t.as_str()));
                }
            }
            LinkType::Supersedes => {
                if live.any(|(_, _, x)| x == to) {
                    return Err(format!("supersedes: {to} already has a successor"));
                }
                if self.reaches(t, to, from)? {
                    return Err("supersedes would close a cycle".into());
                }
            }
            LinkType::PartOf => {
                if self.reaches(t, to, from)? {
                    return Err("I2: part_of would close a cycle".into());
                }
            }
            LinkType::Assumes => match (a.confirmed_at, b.confirmed_at) {
                (Some(td), Some(tx)) if tx < td => {}
                (None, Some(_)) => {}
                _ => {
                    return Err(format!(
                        "I3: {from} may assume only something confirmed before it"
                    ));
                }
            },
            LinkType::Raises | LinkType::Reverses | LinkType::Follows => {}
        }
        Ok(())
    }

    /// Apply a checked event at `seq`, then derive until nothing changes.
    pub fn apply(&mut self, e: &Ev, seq: u64) -> Result<(), String> {
        let kind = e
            .kind
            .split_once('.')
            .and_then(|(p, _)| ObjectKind::from_event_prefix(p))
            .ok_or_else(|| format!("unknown event kind {:?}", e.kind))?;
        let n = e.transition;
        let human = matches!(actor(kind, n), Some(Actor::You));
        // Fact #6 (specs/C4 R9, Q2 B): the facts an active decision rested
        // on just before this event.
        let had = self.used_facts();
        let mut changed: Option<&str> = None;
        if let Some(to) = target(kind, NONE, n) {
            let o = Obj {
                id: e.object_id.clone(),
                kind,
                state: to,
                confirmed_at: (human && is_in_use(kind, to)).then_some(seq),
                link: e.link.clone(),
                forgotten: false,
                has_quote: kind == ObjectKind::Link && e.has_content,
                merged_into: None,
            };
            self.index.insert(o.id.clone(), self.objs.len());
            self.objs.push(o);
        } else {
            let i = *self
                .index
                .get(&e.object_id)
                .ok_or_else(|| format!("no object {}", e.object_id))?;
            let o = &mut self.objs[i];
            let to = step_target(o, e)
                .ok_or_else(|| format!("{} {}: not from {}", e.kind, o.id, o.state))?;
            if human && is_in_use(kind, to) && o.confirmed_at.is_none() {
                o.confirmed_at = Some(seq);
            }
            if is_change(kind, n, o.state) {
                changed = Some(&e.object_id);
            }
            o.state = to;
            if forgets(&e.kind) {
                o.forgotten = true;
            }
            if e.kind == "question.merged" {
                o.merged_into = e.partner.clone();
            }
            // specs/C4 R7, R8 (decision 049 point 3): your Decision #5–#8
            // ends the decision's flags. First clear, then propagate.
            if kind == ObjectKind::Decision && matches!(n, 5..=8) {
                let id = e.object_id.clone();
                self.clear_flags(&id);
            }
        }
        // specs/C4 R1: over the links in place before derivation.
        if let Some(x) = changed {
            self.propagate(x, seq);
        }
        self.derive(&had)
    }

    /// The derived steps of requirements §5 and specs/C4 R6, R9, until
    /// nothing changes. They never set a confirmation time (spec 8b point 6)
    /// and are never a change. `had`: the facts an active decision rested on
    /// before the event. At most 2n + 1 passes (specs/C4d R1); a fault that
    /// would loop is an error.
    fn derive(&mut self, had: &BTreeSet<String>) -> Result<(), String> {
        let mut budget = Budget::new(
            "Fold::derive did not settle",
            bound::derive_passes(self.objs.len()),
        );
        loop {
            budget.spend()?;
            let mut changed = false;
            // Link #4 and #5.
            for i in 0..self.objs.len() {
                let Some((_, from, to)) = &self.objs[i].link else {
                    continue;
                };
                let ends = [self.get(from), self.get(to)];
                let gone = ends.iter().flatten().any(|o| o.forgotten);
                let superseded = ends
                    .iter()
                    .flatten()
                    .any(|o| o.kind == ObjectKind::Decision && o.state == "Superseded");
                let state = self.objs[i].state;
                let next = match state {
                    "Confirmed" | "History" if gone => "ContentGone",
                    "Confirmed" if superseded => "History",
                    _ => state,
                };
                if next != state {
                    self.objs[i].state = next;
                    changed = true;
                }
            }
            // Wording #2 and Question #5 / #6.
            let mut linked: BTreeSet<String> = BTreeSet::new();
            let mut answered: BTreeSet<String> = BTreeSet::new();
            for (o, (t, from, to)) in self.links() {
                if o.state != "Confirmed" {
                    continue;
                }
                match t {
                    LinkType::SameAs => {
                        linked.insert(from.clone());
                    }
                    LinkType::Answers if self.get(from).is_some_and(is_active_decision) => {
                        answered.insert(to.clone());
                    }
                    _ => {}
                }
            }
            let flagged: BTreeSet<&str> = self.flags.keys().map(|(d, _)| d.as_str()).collect();
            let used = self.used_facts();
            for o in &mut self.objs {
                let next = match (o.kind, o.state) {
                    // Decision #4 (R6): an Active decision with a raised flag.
                    (ObjectKind::Decision, "Active") if flagged.contains(o.id.as_str()) => {
                        "NeedsReview"
                    }
                    // Fact #6 (R9): it lost its last active dependent.
                    (ObjectKind::Fact, "Current")
                        if had.contains(&o.id) && !used.contains(&o.id) =>
                    {
                        "Unused"
                    }
                    // Fact #7 (R9): an active decision rests on it again.
                    (ObjectKind::Fact, "Unused") if used.contains(&o.id) => "Current",
                    (ObjectKind::Wording, "Captured") if linked.contains(&o.id) => "Linked",
                    (ObjectKind::Question, "Open") if answered.contains(&o.id) => "Answered",
                    (ObjectKind::Question, "Answered") if !answered.contains(&o.id) => "Open",
                    _ => o.state,
                };
                if next != o.state {
                    o.state = next;
                    changed = true;
                }
            }
            if !changed {
                return Ok(());
            }
        }
    }
}

/// R4 (I5): who may take a step, by provenance. Spec 8b points 7 and 8.
fn check_provenance(actor: Actor, kind: &str, prov: &str) -> Result<(), String> {
    let ok = match actor {
        Actor::You | Actor::YouDelete => prov == "human_explicit",
        Actor::Phrone => matches!(prov, "engine" | "mined"),
        Actor::World => matches!(prov, "human_explicit" | "engine" | "mined"),
    };
    if ok {
        Ok(())
    } else {
        Err(format!(
            "{kind}: provenance {prov:?} is not allowed for a step of {actor:?} (R4)"
        ))
    }
}

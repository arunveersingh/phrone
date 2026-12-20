//! L1 event generator and model fold (specs/T4 R4–R7).
//!
//! `ModelState` folds events through the reference machines in
//! `tests/models/`. `apply` validates first and changes nothing on error.
//! Since C3 (requirements R14, [Y22.1]) the steps that decision 043 derives
//! are consequences: `apply` refuses them fired directly and derives them
//! after each event (requirements §5). Flags are recorded at the change,
//! before that derivation (spec 8b point 1).
//! Since C4 (specs/C4 R16, decision 049) Decision #4 and Fact #6 / #7 are
//! derived too, flags are kept per (decision, cause), and a flag ends when
//! the owner re-confirms, supersedes, reverses or deletes the decision
//! (Decision #5–#8).
//! `events` is a proptest strategy: it draws raw choices and turns each one
//! into an event that is legal in the state reached so far, so every
//! generated sequence applies cleanly. `events_c3` is the C3 switch: no C4
//! event step and no object kind outside C3 (spec 8b point 4). `events_c4`
//! is the C4 switch (specs/C4 R17): the C3 object kinds and every step that
//! is an event.
//!
//! `gen` is a reserved keyword in edition 2024, so the module is `r#gen`.

use std::collections::{BTreeMap, BTreeSet};

use proptest::prelude::*;

use crate::models::{Actor, NONE, ObjectKind, machine};

/// An object's id: its position in creation order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ObjectId(pub u32);

/// Link types (formal-model §4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LinkKind {
    SameAs,
    PartOf,
    Answers,
    Raises,
    Assumes,
    Supersedes,
    Reverses,
    Follows,
}

impl LinkKind {
    pub const ALL: [LinkKind; 8] = [
        LinkKind::SameAs,
        LinkKind::PartOf,
        LinkKind::Answers,
        LinkKind::Raises,
        LinkKind::Assumes,
        LinkKind::Supersedes,
        LinkKind::Reverses,
        LinkKind::Follows,
    ];

    /// Signature check on endpoint kinds (I2). `follows` is any → any.
    pub fn allows(self, from: ObjectKind, to: ObjectKind) -> bool {
        use ObjectKind::{Decision as D, Fact as F, Question as Q, Wording as W};
        match self {
            LinkKind::SameAs => from == W && to == Q,
            LinkKind::PartOf => from == Q && to == Q,
            LinkKind::Answers => from == D && to == Q,
            LinkKind::Raises => matches!(from, D | F) && to == Q,
            LinkKind::Assumes => from == D && matches!(to, D | F),
            LinkKind::Supersedes | LinkKind::Reverses => from == D && to == D,
            LinkKind::Follows => true,
        }
    }
}

/// The delete levels of Decision #8 that do not forget (specs/C4c R1, R4;
/// C3 decision 043). A forget is `Event::Step { n: 8 }`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeleteLevel {
    Exclude,
    Retract,
}

/// One event of the log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// Creation transition `n` (from "∅") of a new object of `kind`.
    Create { kind: ObjectKind, n: u8 },
    /// Transition `n` of object `id` from its current state.
    Step { id: ObjectId, n: u8 },
    /// A proposed link (Link transition 1) from `from` to `to`.
    Link {
        from: ObjectId,
        to: ObjectId,
        kind: LinkKind,
    },
    /// Decision #8 at the exclude or retract level (specs/C4c R4).
    Delete { id: ObjectId, level: DeleteLevel },
}

/// The endpoints of a link object.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LinkEnds {
    pub from: ObjectId,
    pub to: ObjectId,
    pub kind: LinkKind,
}

/// One object in the model.
#[derive(Clone, Debug)]
pub struct Object {
    pub kind: ObjectKind,
    pub state: &'static str,
    /// Confirmation time: set once, when a `You` transition first puts it in use.
    pub t: Option<u64>,
    /// Some `You` transition put this object into an in-use state (I5).
    pub human_gate: bool,
    /// Present for link objects.
    pub link: Option<LinkEnds>,
    /// A decision's content was forgotten (specs/C4c R2): a Deleted decision
    /// that is not forgotten was excluded or retracted.
    pub forgotten: bool,
}

/// The fold of an event sequence through the reference machines.
#[derive(Clone, Debug, Default)]
pub struct ModelState {
    objects: Vec<Object>,
    clock: u64,
    /// Raised flags, decision → causes: `Flag(x)` recorded when `x` changed
    /// (formal-model §6; spec 8b point 1; specs/C4 R1, R4), cleared by
    /// Decision #5–#8 of the flagged decision (specs/C4 R7, R8; decision 049
    /// point 3, replacing spec 8b point 11).
    flags: BTreeMap<ObjectId, BTreeSet<ObjectId>>,
    /// Each Merged question and the question it joined (requirements R21:
    /// the model checks R19's cycle rule).
    merges: BTreeMap<ObjectId, ObjectId>,
}

/// The steps that decision 043 derives among the five C3 objects (C3
/// requirements §5, specs/C4 R6, R9): never an event.
pub const DERIVED: [(ObjectKind, u8); 8] = [
    (ObjectKind::Decision, 4),
    (ObjectKind::Question, 5),
    (ObjectKind::Question, 6),
    (ObjectKind::Wording, 2),
    (ObjectKind::Fact, 6),
    (ObjectKind::Fact, 7),
    (ObjectKind::Link, 4),
    (ObjectKind::Link, 5),
];

/// The event steps C4 adds ([Y22.2]; specs/C4 R7, R10); `events_c3` leaves
/// them out.
pub const C4_STEPS: [(ObjectKind, u8); 2] = [(ObjectKind::Decision, 5), (ObjectKind::Fact, 8)];

/// Which generator: the full one, the C3 switch or the C4 switch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Switch {
    All,
    C3,
    C4,
}

/// The object kinds the core has a table for in C3 (links come from `Event::Link`).
const C3_CREATABLE: [ObjectKind; 4] = [
    ObjectKind::Decision,
    ObjectKind::Question,
    ObjectKind::Wording,
    ObjectKind::Fact,
];

/// The generator draws Decision #8 from Proposed or Rejected (decision 046)
/// one time in this many (a weight, not a rule; see `pick`).
const RARE_FORGET: u32 = 12;

/// One step draw in this many targets an object the propagator is about
/// (Needs review, Unused, a proposed `assumes` link, an object an active
/// decision assumes), and one `assumes` link draw in this many prefers an
/// Unused fact (weights, not rules; see `pick`). Measured at the fixed seed
/// (2026-11-23, C4 test author): without them `events_c4` never drew Fact
/// #8, never left Needs review by #6 or #7 and never derived Fact #7;
/// `generator_reaches_deep_states` counted 52 confirmed `assumes` links and
/// 5 flags raised, with them 136 and 29. 2 and 4 left Fact #7 unreached.
const REVIEW_WEIGHT: u32 = 3;

/// Default and env override for the sequence length (R5).
pub fn max_events() -> usize {
    std::env::var("PHRONE_PROPTEST_MAX_EVENTS")
        .ok()
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(256)
}

fn is_active_decision(o: &Object) -> bool {
    o.kind == ObjectKind::Decision && matches!(o.state, "Active" | "NeedsReview")
}

/// Rejected links no longer count for signature-shape rules.
fn link_live(o: &Object) -> bool {
    o.state != "Rejected"
}

impl ModelState {
    /// Every object id, in creation order.
    pub fn objects(&self) -> Vec<ObjectId> {
        (0..self.objects.len() as u32).map(ObjectId).collect()
    }

    /// The object with `id`.
    pub fn get(&self, id: ObjectId) -> Option<&Object> {
        self.objects.get(id.0 as usize)
    }

    fn obj(&self, id: ObjectId) -> Result<&Object, String> {
        self.get(id).ok_or_else(|| format!("no object {id:?}"))
    }

    fn links(&self) -> impl Iterator<Item = (ObjectId, &Object, LinkEnds)> {
        self.objects
            .iter()
            .enumerate()
            .filter_map(|(i, o)| o.link.map(|l| (ObjectId(i as u32), o, l)))
    }

    /// Apply one event. On error the state is unchanged.
    pub fn apply(&mut self, e: &Event) -> Result<(), String> {
        match *e {
            Event::Create { kind, n } => {
                if kind == ObjectKind::Link {
                    return Err("links are created with Event::Link".into());
                }
                let had = self.used_facts();
                let tr = machine(kind)
                    .transition(NONE, n)
                    .ok_or_else(|| format!("{kind:?}: no creation transition #{n}"))?;
                self.clock += 1;
                let mut o = Object {
                    kind,
                    state: NONE,
                    t: None,
                    human_gate: false,
                    link: None,
                    forgotten: false,
                };
                Self::enter(&mut o, tr.to, tr.actor, self.clock);
                self.objects.push(o);
                self.derive(&had);
                Ok(())
            }
            Event::Step { id, n } => {
                let o = self.obj(id)?;
                if DERIVED.contains(&(o.kind, n)) {
                    return Err(format!(
                        "{id:?} {:?} #{n} is derived (decision 043), not an event",
                        o.kind
                    ));
                }
                // specs/C4c R3 (C3 R18, C4 Q4): a forget of an excluded or
                // retracted decision, beside the table (no Deleted → Deleted
                // row, R18m): it stays Deleted, is forgotten, flags nothing.
                if (o.kind, n, o.state) == (ObjectKind::Decision, 8, "Deleted") {
                    if o.forgotten {
                        return Err(format!("{id:?} Decision #8: already forgotten"));
                    }
                    let had = self.used_facts();
                    self.clock += 1;
                    self.objects[id.0 as usize].forgotten = true;
                    self.flags.remove(&id);
                    self.derive(&had);
                    return Ok(());
                }
                let m = machine(o.kind);
                let tr = m
                    .transition(o.state, n)
                    .ok_or_else(|| format!("{id:?} {:?}: no #{n} from {}", o.kind, o.state))?;
                self.guard_step(id, o, tr.to)?;
                let named = self.guard_partner(id, o.kind, n)?;
                let kind = o.kind;
                let changes = Self::is_change(kind, n);
                if (kind, n) == (ObjectKind::Question, 3)
                    && let Some(into) = named
                {
                    self.merges.insert(id, into);
                }
                let had = self.used_facts();
                self.clock += 1;
                let clock = self.clock;
                let o = &mut self.objects[id.0 as usize];
                Self::enter(o, tr.to, tr.actor, clock);
                // specs/C4c R2: Step #8 is the forget level.
                if kind == ObjectKind::Decision && n == 8 {
                    o.forgotten = true;
                }
                // specs/C4 R7, R8: your step that takes a decision out of
                // Needs review (or out of force) ends its flags. First clear,
                // then propagate (design "Order inside an event").
                if kind == ObjectKind::Decision && matches!(n, 5..=8) {
                    self.flags.remove(&id);
                }
                if changes {
                    // Spec 8b point 1: over the links in place before derivation.
                    for d in flag_bfs(self, id) {
                        self.flags.entry(d).or_default().insert(id);
                    }
                }
                self.derive(&had);
                Ok(())
            }
            Event::Link { from, to, kind } => {
                self.guard_link(from, to, kind)?;
                let had = self.used_facts();
                self.clock += 1;
                let tr = machine(ObjectKind::Link)
                    .transition(NONE, 1)
                    .ok_or("link machine has no creation #1")?;
                let mut o = Object {
                    kind: ObjectKind::Link,
                    state: NONE,
                    t: None,
                    human_gate: false,
                    link: Some(LinkEnds { from, to, kind }),
                    forgotten: false,
                };
                Self::enter(&mut o, tr.to, tr.actor, self.clock);
                self.objects.push(o);
                self.derive(&had);
                Ok(())
            }
            Event::Delete { id, level } => {
                // specs/C4c R4: Decision #8 at the exclude or retract level,
                // only from Active, Needs review and Superseded (C3 R18).
                let o = self.obj(id)?;
                if o.kind != ObjectKind::Decision
                    || !matches!(o.state, "Active" | "NeedsReview" | "Superseded")
                {
                    return Err(format!(
                        "{id:?} {:?} {level:?}: not from {}",
                        o.kind, o.state
                    ));
                }
                let tr = machine(o.kind)
                    .transition(o.state, 8)
                    .ok_or_else(|| format!("{id:?}: no #8 from {}", o.state))?;
                let had = self.used_facts();
                self.clock += 1;
                let clock = self.clock;
                Self::enter(&mut self.objects[id.0 as usize], tr.to, tr.actor, clock);
                // As Step #8: clear the decision's flags, then propagate (a
                // change, C4 R1), then derive.
                self.flags.remove(&id);
                for d in flag_bfs(self, id) {
                    self.flags.entry(d).or_default().insert(id);
                }
                self.derive(&had);
                Ok(())
            }
        }
    }

    /// Facts an active decision rests on: the `to` end of a Confirmed
    /// `assumes` link whose `from` is an active decision (specs/C4 R9).
    fn used_facts(&self) -> BTreeSet<ObjectId> {
        self.links()
            .filter(|(_, o, l)| l.kind == LinkKind::Assumes && o.state == "Confirmed")
            .filter(|(_, _, l)| self.get(l.from).is_some_and(is_active_decision))
            .filter(|(_, _, l)| self.get(l.to).is_some_and(|t| t.kind == ObjectKind::Fact))
            .map(|(_, _, l)| l.to)
            .collect()
    }

    /// The derived steps of requirements §5, until nothing changes:
    /// Link #4 (an end is a Superseded decision), Link #5 (an end's content
    /// is gone: a Forgotten wording or a Deleted decision, spec 8b point 2),
    /// Wording #2 (a confirmed `same_as`), Question #5 / #6 (an active
    /// decision answers it, or none is left). Since C4: Decision #4 (an
    /// Active decision with a raised flag, R6), Fact #6 (a Current fact that
    /// an active decision rested on just before the event, `had`, and none
    /// does now, R9 / Q2 B) and Fact #7 (an Unused fact an active decision
    /// rests on again). They set no confirmation time (spec 8b point 6). A
    /// derived Linked is caused by your confirmation of the `same_as` link,
    /// so it counts for the human gate (I5).
    fn derive(&mut self, had: &BTreeSet<ObjectId>) {
        loop {
            let mut changed = false;
            for i in 0..self.objects.len() {
                let Some(l) = self.objects[i].link else {
                    continue;
                };
                let ends = [self.get(l.from), self.get(l.to)];
                // specs/C4c R2: a forgotten decision, not an excluded or
                // retracted one ([Y22.5]).
                let gone = ends.iter().flatten().any(|o| {
                    (o.kind, o.state) == (ObjectKind::Wording, "Forgotten")
                        || (o.kind == ObjectKind::Decision && o.forgotten)
                });
                let superseded = ends
                    .iter()
                    .flatten()
                    .any(|o| o.kind == ObjectKind::Decision && o.state == "Superseded");
                let state = self.objects[i].state;
                let next = match state {
                    "Confirmed" | "History" if gone => "ContentGone",
                    "Confirmed" if superseded => "History",
                    _ => state,
                };
                if next != state {
                    self.objects[i].state = next;
                    changed = true;
                }
            }
            let mut linked = BTreeSet::new();
            let mut answered = BTreeSet::new();
            for (_, o, l) in self.links() {
                if o.state != "Confirmed" {
                    continue;
                }
                match l.kind {
                    LinkKind::SameAs => {
                        linked.insert(l.from);
                    }
                    LinkKind::Answers if self.get(l.from).is_some_and(is_active_decision) => {
                        answered.insert(l.to);
                    }
                    _ => {}
                }
            }
            let flagged = self.flagged();
            let used = self.used_facts();
            for (i, o) in self.objects.iter_mut().enumerate() {
                let id = ObjectId(i as u32);
                let next = match (o.kind, o.state) {
                    (ObjectKind::Decision, "Active") if flagged.contains(&id) => "NeedsReview",
                    (ObjectKind::Fact, "Current") if had.contains(&id) && !used.contains(&id) => {
                        "Unused"
                    }
                    (ObjectKind::Fact, "Unused") if used.contains(&id) => "Current",
                    (ObjectKind::Wording, "Captured") if linked.contains(&id) => "Linked",
                    (ObjectKind::Question, "Open") if answered.contains(&id) => "Answered",
                    (ObjectKind::Question, "Answered") if !answered.contains(&id) => "Open",
                    _ => o.state,
                };
                if next != o.state {
                    if machine(o.kind).is_in_use(next) {
                        o.human_gate = true;
                    }
                    o.state = next;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
    }

    /// Requirements R8 and R19 mirrored (spec 8b points 3 and 12, R21):
    /// Decision #6, Question #3 and Question #7 need an eligible partner
    /// (see `partner`). Returns the partner named, if the step names one.
    fn guard_partner(
        &self,
        id: ObjectId,
        kind: ObjectKind,
        n: u8,
    ) -> Result<Option<ObjectId>, String> {
        let want = match (kind, n) {
            (ObjectKind::Decision, 6) => ObjectKind::Decision,
            (ObjectKind::Question, 3) => ObjectKind::Question,
            (ObjectKind::Question, 7) => ObjectKind::Wording,
            _ => return Ok(None),
        };
        match self.partner(id, want) {
            Some(p) => Ok(Some(p)),
            None => Err(format!("R8/R19: {kind:?} #{n} needs an eligible {want:?}")),
        }
    }

    /// Whether following the merges from `start`, merge after merge,
    /// reaches `goal` (R19).
    fn merges_lead_to(&self, start: ObjectId, goal: ObjectId) -> bool {
        let mut x = start;
        for _ in 0..=self.objects.len() {
            if x == goal {
                return true;
            }
            match self.merges.get(&x) {
                Some(&next) => x = next,
                None => return false,
            }
        }
        false
    }

    /// The partner the core is told about (spec 8b point 3, R21, R22h): the
    /// most recently created *eligible* object of `kind` other than `id`. A
    /// decision must be Active or Needs review; a question must be Open,
    /// Answered or Merged and must not lead back to `id` through merges; a
    /// wording must not be forgotten.
    pub fn partner(&self, id: ObjectId, kind: ObjectKind) -> Option<ObjectId> {
        self.objects
            .iter()
            .enumerate()
            .rev()
            .map(|(i, o)| (ObjectId(i as u32), o))
            .find(|&(i, o)| {
                i != id
                    && o.kind == kind
                    && match kind {
                        ObjectKind::Decision => matches!(o.state, "Active" | "NeedsReview"),
                        ObjectKind::Question => {
                            matches!(o.state, "Open" | "Answered" | "Merged")
                                && !self.merges_lead_to(i, id)
                        }
                        ObjectKind::Wording => o.state != "Forgotten",
                        _ => true,
                    }
            })
            .map(|(i, _)| i)
    }

    fn enter(o: &mut Object, to: &'static str, actor: Actor, clock: u64) {
        if actor == Actor::You && machine(o.kind).is_in_use(to) {
            o.human_gate = true;
            if o.t.is_none() {
                o.t = Some(clock);
            }
        }
        o.state = to;
    }

    /// Transitions that change an object's content (formal-model §6,
    /// specs/C4 §1): decision superseded, reversed or deleted; fact revised
    /// or withdrawn. Fact #8 (removed) is not a change (C4 §10 conflict 6).
    /// A forget of an excluded or retracted decision (C4 Q4) is not a change;
    /// it is handled beside the table in `apply` (specs/C4c R3).
    fn is_change(kind: ObjectKind, n: u8) -> bool {
        match kind {
            ObjectKind::Decision => matches!(n, 6..=8),
            ObjectKind::Fact => matches!(n, 5 | 9),
            _ => false,
        }
    }

    /// Extra rules beyond the machine (I4 at confirmation of an `answers` link).
    fn guard_step(&self, id: ObjectId, o: &Object, to: &str) -> Result<(), String> {
        // A decision becoming active must not give its question a second answer.
        if o.kind == ObjectKind::Decision
            && !is_active_decision(o)
            && matches!(to, "Active" | "NeedsReview")
        {
            for (_, lo, l) in self.links() {
                if l.kind == LinkKind::Answers
                    && l.from == id
                    && lo.state == "Confirmed"
                    && !self.active_answers(l.to).is_empty()
                {
                    return Err(format!(
                        "I4: question {:?} already has an active answer",
                        l.to
                    ));
                }
            }
        }
        if let Some(l) = o.link
            && l.kind == LinkKind::Answers
            && to == "Confirmed"
            && self.obj(l.from).is_ok_and(is_active_decision)
            && self.active_answers(l.to).iter().any(|d| *d != l.from)
        {
            return Err(format!(
                "I4: question {:?} already has an active answer",
                l.to
            ));
        }
        Ok(())
    }

    /// Active decisions with a confirmed `answers` link to `q`.
    fn active_answers(&self, q: ObjectId) -> BTreeSet<ObjectId> {
        self.links()
            .filter(|(_, o, l)| l.kind == LinkKind::Answers && l.to == q && o.state == "Confirmed")
            .filter(|(_, _, l)| self.get(l.from).is_some_and(is_active_decision))
            .map(|(_, _, l)| l.from)
            .collect()
    }

    fn guard_link(&self, from: ObjectId, to: ObjectId, kind: LinkKind) -> Result<(), String> {
        let a = self.obj(from)?;
        let b = self.obj(to)?;
        if a.kind == ObjectKind::Link || b.kind == ObjectKind::Link {
            return Err("link endpoints must not be links".into());
        }
        if !kind.allows(a.kind, b.kind) {
            return Err(format!("I2: {kind:?} is not {:?} → {:?}", a.kind, b.kind));
        }
        if from == to && kind != LinkKind::Follows {
            return Err(format!("{kind:?}: self link"));
        }
        let live = |k: LinkKind| {
            self.links()
                .filter(move |(_, o, l)| l.kind == k && link_live(o))
                .map(|(_, _, l)| l)
        };
        match kind {
            LinkKind::SameAs | LinkKind::Answers => {
                if live(kind).any(|l| l.from == from) {
                    return Err(format!("I2: {kind:?} is a function; {from:?} has one"));
                }
            }
            LinkKind::Supersedes => {
                if live(kind).any(|l| l.to == to) {
                    return Err(format!("supersedes is injective; {to:?} has a successor"));
                }
                if self.reaches(LinkKind::Supersedes, to, from) {
                    return Err("supersedes would form a cycle, not a chain".into());
                }
            }
            LinkKind::PartOf => {
                if self.reaches(LinkKind::PartOf, to, from) {
                    return Err("I2: part_of would form a cycle".into());
                }
            }
            // An unconfirmed decision gets its t later, after every confirmed x.
            LinkKind::Assumes => match (a.t, b.t) {
                (Some(td), Some(tx)) if tx < td => {}
                (None, Some(_)) => {}
                _ => {
                    return Err(format!(
                        "I3: {from:?} may only assume objects confirmed before it"
                    ));
                }
            },
            LinkKind::Raises | LinkKind::Reverses | LinkKind::Follows => {}
        }
        Ok(())
    }

    /// Whether a path of live `kind` links leads from `start` to `goal`.
    fn reaches(&self, kind: LinkKind, start: ObjectId, goal: ObjectId) -> bool {
        let mut seen = BTreeSet::from([start]);
        let mut todo = vec![start];
        while let Some(x) = todo.pop() {
            if x == goal {
                return true;
            }
            for (_, o, l) in self.links() {
                if l.kind == kind && link_live(o) && l.from == x && seen.insert(l.to) {
                    todo.push(l.to);
                }
            }
        }
        false
    }

    // ------------------------------------------------------------ checks (R6)

    /// I2: every link joins two non-link objects and matches its signature; `same_as` and `answers` are
    /// functions; `part_of` is acyclic.
    pub fn check_i2(&self) -> Result<(), String> {
        let mut func: BTreeMap<(LinkKind, ObjectId), ObjectId> = BTreeMap::new();
        for (id, o, l) in self.links() {
            let a = self.obj(l.from)?.kind;
            let b = self.obj(l.to)?.kind;
            if a == ObjectKind::Link || b == ObjectKind::Link {
                return Err(format!("link {id:?}: an endpoint is a link"));
            }
            if !l.kind.allows(a, b) {
                return Err(format!("link {id:?}: {:?} is not {a:?} → {b:?}", l.kind));
            }
            if matches!(l.kind, LinkKind::SameAs | LinkKind::Answers)
                && link_live(o)
                && func.insert((l.kind, l.from), id).is_some()
            {
                return Err(format!("{:?} from {:?} twice", l.kind, l.from));
            }
            if l.kind == LinkKind::PartOf
                && link_live(o)
                && self.reaches(LinkKind::PartOf, l.to, l.from)
            {
                return Err(format!("part_of cycle through {id:?}"));
            }
        }
        Ok(())
    }

    /// I3: `t(x) < t(d)` for every `assumes` link (`x` confirmed; `d` confirmed
    /// later or not yet).
    pub fn check_i3(&self) -> Result<(), String> {
        for (id, _, l) in self.links().filter(|(_, _, l)| l.kind == LinkKind::Assumes) {
            let td = self.obj(l.from)?.t;
            let tx = self.obj(l.to)?.t;
            match (td, tx) {
                (Some(td), Some(tx)) if tx < td => {}
                (None, Some(_)) => {}
                _ => return Err(format!("assumes {id:?}: t(to)={tx:?} t(from)={td:?}")),
            }
        }
        Ok(())
    }

    /// I4: at most one active answer per question.
    pub fn check_i4(&self) -> Result<(), String> {
        for (i, o) in self.objects.iter().enumerate() {
            if o.kind == ObjectKind::Question {
                let n = self.active_answers(ObjectId(i as u32)).len();
                if n > 1 {
                    return Err(format!("question {i} has {n} active answers"));
                }
            }
        }
        Ok(())
    }

    /// I5: every object in an in-use state got there through a `You` event.
    pub fn check_i5(&self) -> Result<(), String> {
        for (i, o) in self.objects.iter().enumerate() {
            if machine(o.kind).is_in_use(o.state) && !o.human_gate {
                return Err(format!("{:?} {i} is {} without You", o.kind, o.state));
            }
        }
        Ok(())
    }

    /// Each decision has at most one live successor, and chains have no cycles.
    pub fn check_supersedes_injective(&self) -> Result<(), String> {
        let mut seen = BTreeSet::new();
        for (_, o, l) in self.links() {
            if l.kind == LinkKind::Supersedes && link_live(o) {
                if !seen.insert(l.to) {
                    return Err(format!("{:?} has two successors", l.to));
                }
                if self.reaches(LinkKind::Supersedes, l.to, l.from) {
                    return Err(format!("supersedes cycle through {:?}", l.from));
                }
            }
        }
        Ok(())
    }

    // ------------------------------------------------------------ helpers

    /// Decisions with at least one raised flag: `Flag(x)` recorded at each
    /// change (spec 8b point 1), less the flags your Decision #5–#8 ended
    /// (specs/C4 R7, R8).
    pub fn flagged(&self) -> BTreeSet<ObjectId> {
        self.flags
            .iter()
            .filter(|(_, causes)| !causes.is_empty())
            .map(|(d, _)| *d)
            .collect()
    }

    /// The causes of the raised flags of `decision` (specs/C4 R4).
    pub fn flag_causes(&self, decision: ObjectId) -> BTreeSet<ObjectId> {
        self.flags.get(&decision).cloned().unwrap_or_default()
    }

    /// Plaintext marker of an object (what the core must shred when forgotten).
    pub fn plaintext(id: ObjectId) -> String {
        format!("phrone-plaintext-{}", id.0)
    }

    /// Plaintext of every item forgotten so far (Wording #3, Link #5, Decision #8).
    pub fn forgotten_plaintexts(&self) -> Vec<String> {
        self.objects
            .iter()
            .enumerate()
            .filter(|(_, o)| {
                matches!(o.state, "Forgotten" | "ContentGone")
                    || (o.kind == ObjectKind::Decision && o.forgotten)
            })
            .map(|(i, _)| Self::plaintext(ObjectId(i as u32)))
            .collect()
    }

    /// specs/C4c R6: text of every Deleted decision that is not forgotten
    /// (excluded or retracted), which the store must still hold.
    pub fn kept_deleted_plaintexts(&self) -> Vec<String> {
        self.objects
            .iter()
            .enumerate()
            .filter(|(_, o)| (o.kind, o.state) == (ObjectKind::Decision, "Deleted") && !o.forgotten)
            .map(|(i, _)| Self::plaintext(ObjectId(i as u32)))
            .collect()
    }

    // ------------------------------------------------------------ builder (tests)

    fn must(&mut self, e: Event) -> ObjectId {
        if let Err(err) = self.apply(&e) {
            panic!("builder event {e:?} rejected: {err}");
        }
        ObjectId(self.objects.len() as u32 - 1)
    }

    /// A fact the owner creates directly (Fact #2, ∅ → Current).
    pub fn add_fact(&mut self) -> ObjectId {
        self.must(Event::Create {
            kind: ObjectKind::Fact,
            n: 2,
        })
    }

    /// A decision Phrone proposes and the owner confirms (Proposed → Active).
    pub fn add_decision(&mut self) -> ObjectId {
        let id = self.must(Event::Create {
            kind: ObjectKind::Decision,
            n: 1,
        });
        if let Err(err) = self.apply(&Event::Step { id, n: 2 }) {
            panic!("confirm decision: {err}");
        }
        id
    }

    /// A proposed link; returns the link's id.
    pub fn link(
        &mut self,
        from: ObjectId,
        to: ObjectId,
        kind: LinkKind,
    ) -> Result<ObjectId, String> {
        self.apply(&Event::Link { from, to, kind })?;
        Ok(ObjectId(self.objects.len() as u32 - 1))
    }

    /// Confirm a proposed link (Link #2).
    pub fn confirm_link(&mut self, link: ObjectId) -> Result<(), String> {
        if self.obj(link)?.kind != ObjectKind::Link {
            return Err(format!("{link:?} is not a link"));
        }
        self.apply(&Event::Step { id: link, n: 2 })
    }

    // ------------------------------------------------------------ generator

    /// Turn one raw draw into an event legal in this state.
    /// Returns a candidate (may be illegal) and a creation that is always legal.
    /// With `Switch::C3`, only C3 object kinds and no C4 step (spec 8b point
    /// 4); with `Switch::C4`, only C3 object kinds (specs/C4 R17).
    fn pick(&self, (op, a, b, c): (u32, u32, u32, u32), sw: Switch) -> (Option<Event>, Event) {
        let fallback = || {
            let kind = if sw != Switch::All {
                C3_CREATABLE[a as usize % C3_CREATABLE.len()]
            } else {
                ObjectKind::ALL[a as usize % ObjectKind::ALL.len()]
            };
            let kind = if kind == ObjectKind::Link {
                ObjectKind::Decision
            } else {
                kind
            };
            let creations: Vec<u8> = machine(kind)
                .transitions
                .iter()
                .filter(|t| t.from == NONE)
                .map(|t| t.n)
                .collect();
            Event::Create {
                kind,
                n: creations[b as usize % creations.len()],
            }
        };
        let n_obj = self.objects.len() as u32;
        let candidate = match op % 8 {
            0 | 1 => None,
            2..=5 if n_obj > 0 => {
                // Weight (specs/C4 design "Model"): one step draw in
                // REVIEW_WEIGHT targets an object the propagator is about,
                // when there is one: a decision in Needs review, an Unused
                // fact, a proposed `assumes` link, or an object an active
                // decision assumes through a confirmed link. So flags are
                // raised and the rows leaving Needs review and Unused
                // (Decision #5–#8, Fact #8, #9) are exercised at the fixed
                // seed. Measured effect: see `REVIEW_WEIGHT`.
                let assumed: BTreeSet<ObjectId> = self
                    .links()
                    .filter(|(_, o, l)| l.kind == LinkKind::Assumes && o.state == "Confirmed")
                    .filter(|(_, _, l)| self.get(l.from).is_some_and(is_active_decision))
                    .map(|(_, _, l)| l.to)
                    .collect();
                let rare: Vec<u32> = (0..n_obj)
                    .filter(|&i| {
                        let o = &self.objects[i as usize];
                        matches!(
                            (o.kind, o.state),
                            (ObjectKind::Decision, "NeedsReview") | (ObjectKind::Fact, "Unused")
                        ) || (o.state == "Proposed"
                            && o.link.is_some_and(|l| l.kind == LinkKind::Assumes))
                            || assumed.contains(&ObjectId(i))
                    })
                    .collect();
                let id = if !rare.is_empty() && (c / RARE_FORGET).is_multiple_of(REVIEW_WEIGHT) {
                    ObjectId(rare[a as usize % rare.len()])
                } else {
                    ObjectId(a % n_obj)
                };
                let o = &self.objects[id.0 as usize];
                // specs/C4c R3: an excluded or retracted decision can be
                // forgotten (beside the table).
                // Weighted like the forget rows above (review: drawn at once,
                // excluded decisions with kept links were short-lived).
                if (o.kind, o.state) == (ObjectKind::Decision, "Deleted") && !o.forgotten {
                    let forget = c % RARE_FORGET == 0;
                    return (forget.then_some(Event::Step { id, n: 8 }), fallback());
                }
                let ns: Vec<u8> = machine(o.kind)
                    .transitions
                    .iter()
                    .filter(|t| t.from == o.state)
                    .map(|t| t.n)
                    .filter(|n| !DERIVED.contains(&(o.kind, *n)))
                    .filter(|n| !(sw == Switch::C3 && C4_STEPS.contains(&(o.kind, *n))))
                    // Weight: the forget rows of decision 046 (Decision #8
                    // from Proposed or Rejected) are drawn one time in
                    // RARE_FORGET, so they do not drain the decisions that
                    // the deeper states (answers, flags) are built on.
                    .filter(|n| {
                        !(o.kind == ObjectKind::Decision
                            && *n == 8
                            && matches!(o.state, "Proposed" | "Rejected")
                            && c % RARE_FORGET != 0)
                    })
                    .collect();
                (!ns.is_empty()).then(|| {
                    let n = ns[b as usize % ns.len()];
                    // specs/C4c R1: Decision #8 from Active, Needs review or
                    // Superseded is a forget, an exclude or a retract, by a
                    // draw independent of the weights above.
                    let level = (c >> 16) % 3;
                    if o.kind == ObjectKind::Decision
                        && n == 8
                        && matches!(o.state, "Active" | "NeedsReview" | "Superseded")
                        && level != 0
                    {
                        let level = if level == 1 {
                            DeleteLevel::Exclude
                        } else {
                            DeleteLevel::Retract
                        };
                        Event::Delete { id, level }
                    } else {
                        Event::Step { id, n }
                    }
                })
            }
            6 | 7 if n_obj > 0 => {
                // Bias toward `assumes` (drives I3 and R7) and `answers` (I4).
                let kind = match a % 4 {
                    0 => LinkKind::Assumes,
                    1 => LinkKind::Answers,
                    _ => LinkKind::ALL[(a / 4) as usize % LinkKind::ALL.len()],
                };
                // Cheap pre-filter: endpoint kinds, and for `assumes` the time order.
                let fits = |f: u32, t: u32| {
                    let (x, y) = (&self.objects[f as usize], &self.objects[t as usize]);
                    x.kind != ObjectKind::Link
                        && y.kind != ObjectKind::Link
                        && kind.allows(x.kind, y.kind)
                        && (kind != LinkKind::Assumes
                            || matches!((x.t, y.t), (Some(td), Some(tx)) if tx < td)
                            || (x.state == "Proposed" && y.t.is_some()))
                };
                let froms: Vec<u32> = (0..n_obj)
                    .filter(|&f| (0..n_obj).any(|t| fits(f, t)))
                    .collect();
                if froms.is_empty() {
                    None
                } else {
                    let f = froms[b as usize % froms.len()];
                    let mut tos: Vec<u32> = (0..n_obj).filter(|&t| fits(f, t)).collect();
                    // Weight (see `REVIEW_WEIGHT`): an `assumes` link prefers
                    // an Unused fact, so Fact #7 is exercised.
                    let unused: Vec<u32> = tos
                        .iter()
                        .copied()
                        .filter(|&t| self.objects[t as usize].state == "Unused")
                        .collect();
                    if !unused.is_empty() && (c / RARE_FORGET).is_multiple_of(REVIEW_WEIGHT) {
                        tos = unused;
                    }
                    Some(Event::Link {
                        from: ObjectId(f),
                        to: ObjectId(tos[c as usize % tos.len()]),
                        kind,
                    })
                }
            }
            _ => None,
        };
        (candidate, fallback())
    }
}

/// Build a legal sequence from raw draws.
fn build(raw: Vec<(u32, u32, u32, u32)>, sw: Switch) -> Vec<Event> {
    let mut s = ModelState::default();
    let mut out = Vec::with_capacity(raw.len());
    for r in raw {
        // `apply` changes nothing on error, so no clone is needed to test a candidate.
        let (candidate, fallback) = s.pick(r, sw);
        for e in candidate.into_iter().chain([fallback]) {
            if s.apply(&e).is_ok() {
                out.push(e);
                break;
            }
        }
    }
    out
}

/// Random but valid event sequences of length `0..=max_len` (R4, R5).
pub fn events(max_len: usize) -> impl Strategy<Value = Vec<Event>> {
    proptest::collection::vec(any::<(u32, u32, u32, u32)>(), 0..=max_len)
        .prop_map(|raw| build(raw, Switch::All))
}

/// The C3 switch (R14, spec 8b point 4): as `events`, without the C4 event
/// steps and without principles, compiled files and review flags.
pub fn events_c3(max_len: usize) -> impl Strategy<Value = Vec<Event>> {
    proptest::collection::vec(any::<(u32, u32, u32, u32)>(), 0..=max_len)
        .prop_map(|raw| build(raw, Switch::C3))
}

/// The C4 switch (specs/C4 R17): what the C4 core can take. The object
/// kinds of C3 (no principle, compiled file or review flag) and every step
/// that is an event, Decision #5 and Fact #8 included; no derived step.
pub fn events_c4(max_len: usize) -> impl Strategy<Value = Vec<Event>> {
    proptest::collection::vec(any::<(u32, u32, u32, u32)>(), 0..=max_len)
        .prop_map(|raw| build(raw, Switch::C4))
}

/// Flag(x) by brute-force fixed point over confirmed `assumes` links
/// (formal-model §6), then restricted to active decisions.
pub fn flag_oracle(s: &ModelState, x: ObjectId) -> BTreeSet<ObjectId> {
    // Independent of the helpers flag_bfs uses: read the objects directly.
    let confirmed: Vec<LinkEnds> = s
        .objects
        .iter()
        .filter(|o| o.kind == ObjectKind::Link && o.state == "Confirmed")
        .filter_map(|o| o.link)
        .filter(|l| l.kind == LinkKind::Assumes)
        .collect();
    let mut reach: BTreeSet<ObjectId> = BTreeSet::new();
    loop {
        let before = reach.len();
        for l in &confirmed {
            if l.to == x || reach.contains(&l.to) {
                reach.insert(l.from);
            }
        }
        if reach.len() == before {
            break;
        }
    }
    // D_active: a decision still in force (Active, or Active and under review).
    reach
        .into_iter()
        .filter(|d| {
            s.objects.get(d.0 as usize).is_some_and(|o| {
                o.kind == ObjectKind::Decision && (o.state == "Active" || o.state == "NeedsReview")
            })
        })
        .collect()
}

/// Flag(x) by breadth-first search backwards from `x`.
pub fn flag_bfs(s: &ModelState, x: ObjectId) -> BTreeSet<ObjectId> {
    let mut back: BTreeMap<ObjectId, Vec<ObjectId>> = BTreeMap::new();
    for (_, o, l) in s.links() {
        if l.kind == LinkKind::Assumes && o.state == "Confirmed" {
            back.entry(l.to).or_default().push(l.from);
        }
    }
    let mut seen = BTreeSet::new();
    let mut queue = std::collections::VecDeque::from([x]);
    while let Some(y) = queue.pop_front() {
        for &d in back.get(&y).map(Vec::as_slice).unwrap_or(&[]) {
            if seen.insert(d) {
                queue.push_back(d);
            }
        }
    }
    seen.into_iter()
        .filter(|d| s.get(*d).is_some_and(is_active_decision))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::strategy::ValueTree;
    use proptest::test_runner::{Config, RngSeed, TestRunner};

    /// Regression (random seed 88271548796485, R6 I4): a proposed decision
    /// with a confirmed `answers` link must not become a second active answer.
    #[test]
    fn confirming_a_second_answer_is_refused() {
        let mut s = ModelState::default();
        let q = s.must(Event::Create {
            kind: ObjectKind::Question,
            n: 1,
        });
        s.apply(&Event::Step { id: q, n: 2 }).expect("open q");
        let d1 = s.add_decision();
        let l1 = s.link(d1, q, LinkKind::Answers).expect("d1 answers q");
        s.confirm_link(l1).expect("confirm");
        let d2 = s.must(Event::Create {
            kind: ObjectKind::Decision,
            n: 1,
        });
        let l2 = s.link(d2, q, LinkKind::Answers).expect("d2 answers q");
        s.confirm_link(l2).expect("d2 not active yet");
        let before = s.clone();
        assert!(s.apply(&Event::Step { id: d2, n: 2 }).is_err());
        assert_eq!(
            s.objects[d2.0 as usize].state,
            before.objects[d2.0 as usize].state
        );
        s.check_i4().expect("I4 holds");
        // Superseding d1 frees the question; then d2 can be confirmed.
        s.apply(&Event::Step { id: d1, n: 7 })
            .expect("supersede d1");
        s.apply(&Event::Step { id: d2, n: 2 }).expect("confirm d2");
        s.check_i4().expect("I4 holds");
    }

    /// The generator must reach the states R6/R7 are about, or those
    /// properties pass vacuously.
    #[test]
    fn generator_reaches_deep_states() {
        let mut runner = TestRunner::new(Config {
            rng_seed: RngSeed::Fixed(7),
            ..Config::default()
        });
        let strat = events(256);
        let (mut confirmed_assumes, mut flagged, mut answered, mut steps) = (0, 0, 0, 0);
        for _ in 0..64 {
            let evs = strat.new_tree(&mut runner).expect("tree").current();
            let mut s = ModelState::default();
            for e in &evs {
                // specs/C4 R8: flags now end, so the flags raised along the
                // way are counted (was: the flagged set at the end).
                let before = s.flagged();
                s.apply(e).expect("valid");
                steps += usize::from(matches!(e, Event::Step { .. }));
                flagged += s.flagged().difference(&before).count();
            }
            confirmed_assumes += s
                .links()
                .filter(|(_, o, l)| l.kind == LinkKind::Assumes && o.state == "Confirmed")
                .count();
            answered += s
                .objects()
                .iter()
                .filter(|q| s.active_answers(**q).len() == 1)
                .count();
        }
        eprintln!(
            "steps {steps} assumes {confirmed_assumes} flagged {flagged} answered {answered}"
        );
        assert!(steps > 1000, "steps {steps}");
        assert!(
            confirmed_assumes > 20,
            "confirmed assumes {confirmed_assumes}"
        );
        assert!(flagged > 5, "flagged {flagged}");
        assert!(answered > 5, "answered questions {answered}");
    }
}

/// Direct tests of the model's guards and checks (mutation testing, review).
#[cfg(test)]
mod model_tests {
    use super::*;
    use ObjectKind::{Decision as D, Fact as F, Question as Q, Wording as W};

    fn create(s: &mut ModelState, kind: ObjectKind, n: u8) -> ObjectId {
        s.must(Event::Create { kind, n })
    }
    fn step(s: &mut ModelState, id: ObjectId, n: u8) -> Result<(), String> {
        s.apply(&Event::Step { id, n })
    }
    fn open_question(s: &mut ModelState) -> ObjectId {
        let q = create(s, Q, 1);
        step(s, q, 2).expect("open");
        q
    }
    fn t(s: &ModelState, id: ObjectId) -> Option<u64> {
        s.get(id).and_then(|o| o.t)
    }
    /// Push an object as-is, bypassing every guard (to show checks fail).
    fn raw(
        s: &mut ModelState,
        kind: ObjectKind,
        state: &'static str,
        t: Option<u64>,
        link: Option<LinkEnds>,
    ) -> ObjectId {
        s.objects.push(Object {
            kind,
            state,
            t,
            human_gate: true,
            link,
            forgotten: false,
        });
        ObjectId(s.objects.len() as u32 - 1)
    }
    fn raw_link(s: &mut ModelState, from: ObjectId, to: ObjectId, kind: LinkKind) -> ObjectId {
        raw(
            s,
            ObjectKind::Link,
            "Confirmed",
            Some(1000),
            Some(LinkEnds { from, to, kind }),
        )
    }

    // ---- signature table (formal-model §4), written out independently

    #[test]
    fn signature_table_is_exact() {
        let kinds = [D, Q, W, F, ObjectKind::Principle];
        let want = |k: LinkKind, a: ObjectKind, b: ObjectKind| match k {
            LinkKind::SameAs => (a, b) == (W, Q),
            LinkKind::PartOf => (a, b) == (Q, Q),
            LinkKind::Answers => (a, b) == (D, Q),
            LinkKind::Raises => (a, b) == (D, Q) || (a, b) == (F, Q),
            LinkKind::Assumes => (a, b) == (D, D) || (a, b) == (D, F),
            LinkKind::Supersedes | LinkKind::Reverses => (a, b) == (D, D),
            LinkKind::Follows => true,
        };
        for k in LinkKind::ALL {
            for a in kinds {
                for b in kinds {
                    assert_eq!(k.allows(a, b), want(k, a, b), "{k:?} {a:?}→{b:?}");
                }
            }
        }
    }

    // ---- clock and confirmation time

    #[test]
    fn every_event_advances_the_clock() {
        let mut s = ModelState::default();
        let f1 = s.add_fact();
        let f2 = s.add_fact();
        assert!(t(&s, f1) < t(&s, f2), "Create advances the clock");
        let d = create(&mut s, D, 1);
        let f3 = s.add_fact();
        step(&mut s, d, 2).expect("confirm d after f3");
        assert!(t(&s, f3) < t(&s, d), "Step advances the clock");
        s.link(d, f3, LinkKind::Assumes)
            .expect("f3 confirmed before d");
        let f4 = s.add_fact();
        assert!(
            t(&s, d) < t(&s, f4),
            "a Link event never moves the clock back"
        );
    }

    #[test]
    fn rejection_by_you_sets_no_confirmation_time() {
        let mut s = ModelState::default();
        let d = create(&mut s, D, 1);
        step(&mut s, d, 3).expect("reject");
        assert_eq!(t(&s, d), None);
        assert!(!s.get(d).expect("d").human_gate);
        let d2 = s.add_decision();
        assert!(s.link(d2, d, LinkKind::Assumes).is_err(), "never confirmed");
    }

    // ---- guard_link

    #[test]
    fn link_endpoints_cannot_be_links() {
        let mut s = ModelState::default();
        let d = s.add_decision();
        let d2 = s.add_decision();
        let l = s.link(d, d2, LinkKind::Follows).expect("follows");
        assert!(s.link(d, l, LinkKind::Follows).is_err());
        assert!(s.link(l, d, LinkKind::Follows).is_err());
    }

    #[test]
    fn self_links_only_for_follows() {
        let mut s = ModelState::default();
        let d = s.add_decision();
        assert!(s.link(d, d, LinkKind::Reverses).is_err());
        assert!(s.link(d, d, LinkKind::Supersedes).is_err());
        s.link(d, d, LinkKind::Follows).expect("follows any → any");
    }

    #[test]
    fn answers_is_a_function_but_rejected_links_do_not_count() {
        let mut s = ModelState::default();
        let (q1, q2) = (open_question(&mut s), open_question(&mut s));
        let d = s.add_decision();
        s.link(d, q1, LinkKind::Raises)
            .expect("raises does not block answers");
        let l = s.link(d, q1, LinkKind::Answers).expect("first answer");
        assert!(
            s.link(d, q2, LinkKind::Answers).is_err(),
            "second live answers"
        );
        step(&mut s, l, 3).expect("reject l");
        s.link(d, q2, LinkKind::Answers)
            .expect("rejected link freed d");
        let w = create(&mut s, W, 1);
        s.link(w, q1, LinkKind::SameAs).expect("same_as");
        assert!(
            s.link(w, q2, LinkKind::SameAs).is_err(),
            "same_as is a function"
        );
    }

    #[test]
    fn part_of_cycles_are_refused() {
        let mut s = ModelState::default();
        let q: Vec<_> = (0..4).map(|_| open_question(&mut s)).collect();
        s.link(q[0], q[1], LinkKind::PartOf).expect("0→1");
        s.link(q[1], q[2], LinkKind::PartOf).expect("1→2");
        assert!(
            s.link(q[2], q[0], LinkKind::PartOf).is_err(),
            "2→0 closes a cycle"
        );
        s.link(q[0], q[3], LinkKind::PartOf).expect("0→3");
        s.link(q[3], q[2], LinkKind::PartOf)
            .expect("3→2 is a diamond, not a cycle");
        let r = s.link(q[2], q[3], LinkKind::PartOf);
        assert!(r.is_err(), "2→3 closes 3→2");
    }

    #[test]
    fn rejected_part_of_does_not_block() {
        let mut s = ModelState::default();
        let (a, b) = (open_question(&mut s), open_question(&mut s));
        let l = s.link(a, b, LinkKind::PartOf).expect("a→b");
        step(&mut s, l, 3).expect("reject");
        s.link(b, a, LinkKind::PartOf)
            .expect("rejected edge is gone");
        s.check_i2().expect("I2");
    }

    /// Review finding 1: `supersedes` must form disjoint chains, not cycles.
    #[test]
    fn supersedes_cycles_are_refused() {
        let mut s = ModelState::default();
        let (d1, d2, d3) = (s.add_decision(), s.add_decision(), s.add_decision());
        s.link(d2, d1, LinkKind::Supersedes)
            .expect("d2 supersedes d1");
        assert!(s.link(d1, d2, LinkKind::Supersedes).is_err(), "2-cycle");
        s.link(d3, d2, LinkKind::Supersedes)
            .expect("d3 supersedes d2");
        assert!(s.link(d1, d3, LinkKind::Supersedes).is_err(), "3-cycle");
        assert!(
            s.link(d3, d1, LinkKind::Supersedes).is_err(),
            "d1 has a successor"
        );
    }

    /// Review finding 5: a proposed decision may carry `assumes` links to
    /// objects already confirmed; I3 then holds when it is confirmed.
    #[test]
    fn proposed_decision_may_assume_confirmed_objects() {
        let mut s = ModelState::default();
        let f = s.add_fact();
        let d = create(&mut s, D, 1);
        let l = s
            .link(d, f, LinkKind::Assumes)
            .expect("proposed d assumes f");
        s.confirm_link(l).expect("confirm link");
        s.check_i3().expect("I3 while d is proposed");
        step(&mut s, d, 2).expect("confirm d");
        s.check_i3().expect("I3 after confirmation");
        let g = create(&mut s, F, 1);
        assert!(
            s.link(d, g, LinkKind::Assumes).is_err(),
            "g is not confirmed"
        );
        let d2 = create(&mut s, D, 1);
        assert!(
            s.link(d2, g, LinkKind::Assumes).is_err(),
            "neither is confirmed"
        );
    }

    // ---- I4 guards

    #[test]
    fn second_active_answer_via_link_confirmation_is_refused() {
        let mut s = ModelState::default();
        let q = open_question(&mut s);
        let (d1, d2) = (s.add_decision(), s.add_decision());
        let l1 = s.link(d1, q, LinkKind::Answers).expect("d1");
        s.confirm_link(l1).expect("confirm d1's answer");
        let r = s.link(d2, q, LinkKind::Raises).expect("raises");
        s.confirm_link(r).expect("raises is not an answer");
        let l2 = s.link(d2, q, LinkKind::Answers).expect("proposed is fine");
        assert!(s.confirm_link(l2).is_err(), "second active answer");
        s.check_i4().expect("I4");
    }

    #[test]
    fn decision_returning_from_review_keeps_its_own_answer() {
        let mut s = ModelState::default();
        let q = open_question(&mut s);
        let f = s.add_fact();
        let d = s.add_decision();
        let l = s.link(d, q, LinkKind::Answers).expect("answers");
        s.confirm_link(l).expect("confirm");
        // specs/C4 R6: Decision #4 is derived (was: fired directly).
        let a = s.link(d, f, LinkKind::Assumes).expect("assumes");
        s.confirm_link(a).expect("confirm");
        step(&mut s, f, 5).expect("revise f: d needs review");
        assert_eq!(s.get(d).expect("d").state, "NeedsReview");
        step(&mut s, d, 5).expect("back to active: its own answer is not a second one");
        let d2 = create(&mut s, D, 1);
        let other = open_question(&mut s);
        let l2 = s.link(d2, other, LinkKind::Answers).expect("answers other");
        s.confirm_link(l2).expect("confirm");
        step(&mut s, d2, 2).expect("d2 answers a different question");
        let d3 = create(&mut s, D, 1);
        s.link(d3, q, LinkKind::Answers)
            .expect("proposed answer, not confirmed");
        step(&mut s, d3, 2).expect("an unconfirmed answers link does not count");
        s.check_i4().expect("I4");
    }

    // ---- checks fail on bad states built without the guards

    #[test]
    fn check_i2_detects_bad_links() {
        let mut s = ModelState::default();
        let (d, f) = (s.add_decision(), s.add_fact());
        let q = open_question(&mut s);
        s.check_i2().expect("clean");
        let mut bad = s.clone();
        raw_link(&mut bad, f, d, LinkKind::Assumes);
        assert!(bad.check_i2().is_err(), "signature");
        let mut bad = s.clone();
        raw_link(&mut bad, d, q, LinkKind::Answers);
        raw_link(&mut bad, d, q, LinkKind::Answers);
        assert!(bad.check_i2().is_err(), "answers twice");
        let mut bad = s.clone();
        let q2 = open_question(&mut bad);
        raw_link(&mut bad, q, q2, LinkKind::PartOf);
        raw_link(&mut bad, q2, q, LinkKind::PartOf);
        assert!(bad.check_i2().is_err(), "part_of cycle");
        // Review finding 6: a link whose endpoint is a link.
        let mut bad = s.clone();
        let l = raw_link(&mut bad, d, d, LinkKind::Follows);
        raw_link(&mut bad, l, d, LinkKind::Follows);
        assert!(bad.check_i2().is_err(), "endpoint is a link");
        // Rejected duplicates do not count.
        let mut ok = s.clone();
        raw_link(&mut ok, d, q, LinkKind::Answers);
        raw(
            &mut ok,
            ObjectKind::Link,
            "Rejected",
            None,
            Some(LinkEnds {
                from: d,
                to: q,
                kind: LinkKind::Answers,
            }),
        );
        ok.check_i2().expect("rejected duplicate is fine");
    }

    #[test]
    fn check_i3_detects_time_order_breaks() {
        let mut s = ModelState::default();
        let d = s.add_decision();
        let f = s.add_fact();
        let mut bad = s.clone();
        raw_link(&mut bad, d, f, LinkKind::Assumes);
        assert!(bad.check_i3().is_err(), "f confirmed after d");
        let mut bad = s.clone();
        let g = create(&mut bad, F, 1);
        raw_link(&mut bad, d, g, LinkKind::Assumes);
        assert!(bad.check_i3().is_err(), "g never confirmed");
        let mut bad = s.clone();
        let tie = raw(&mut bad, F, "Current", t(&s, d), None);
        raw_link(&mut bad, d, tie, LinkKind::Assumes);
        assert!(bad.check_i3().is_err(), "equal times");
    }

    #[test]
    fn check_i4_detects_two_active_answers() {
        let mut s = ModelState::default();
        let q = open_question(&mut s);
        let (d1, d2) = (s.add_decision(), s.add_decision());
        raw_link(&mut s, d1, q, LinkKind::Answers);
        s.check_i4().expect("one");
        raw_link(&mut s, d2, q, LinkKind::Answers);
        assert!(s.check_i4().is_err());
    }

    #[test]
    fn check_i5_detects_in_use_without_you() {
        let mut s = ModelState::default();
        s.add_decision();
        s.check_i5().expect("clean");
        let id = raw(&mut s, D, "Active", Some(9), None);
        s.objects[id.0 as usize].human_gate = false;
        assert!(s.check_i5().is_err());
    }

    #[test]
    fn check_supersedes_detects_two_successors_and_cycles() {
        let mut s = ModelState::default();
        let (d1, d2, d3) = (s.add_decision(), s.add_decision(), s.add_decision());
        let mut bad = s.clone();
        raw_link(&mut bad, d2, d1, LinkKind::Supersedes);
        bad.check_supersedes_injective().expect("one successor");
        raw_link(&mut bad, d3, d1, LinkKind::Supersedes);
        assert!(bad.check_supersedes_injective().is_err(), "two successors");
        let mut bad = s.clone();
        raw_link(&mut bad, d2, d1, LinkKind::Supersedes);
        raw_link(&mut bad, d1, d2, LinkKind::Supersedes);
        assert!(
            bad.check_supersedes_injective().is_err(),
            "cycle (review finding 1)"
        );
    }

    // ---- flagged() and forgetting

    #[test]
    fn flagged_follows_changes_only() {
        let mut s = ModelState::default();
        let f = s.add_fact();
        let d1 = s.add_decision();
        let l = s.link(d1, f, LinkKind::Assumes).expect("assumes");
        s.confirm_link(l).expect("confirm");
        let d2 = s.add_decision();
        let l = s.link(d2, d1, LinkKind::Assumes).expect("assumes");
        s.confirm_link(l).expect("confirm");
        assert!(s.flagged().is_empty(), "confirmations are not changes");
        let mut sup = s.clone();
        step(&mut sup, d1, 7).expect("supersede d1");
        assert_eq!(sup.flagged(), BTreeSet::from([d2]));
        step(&mut s, f, 5).expect("revise f");
        assert_eq!(s.flagged(), BTreeSet::from([d1, d2]));
    }

    #[test]
    fn forgotten_plaintexts_lists_exactly_the_forgotten() {
        let mut s = ModelState::default();
        let w1 = create(&mut s, W, 1);
        let _w2 = create(&mut s, W, 1);
        assert!(s.forgotten_plaintexts().is_empty());
        step(&mut s, w1, 3).expect("forget");
        assert_eq!(s.forgotten_plaintexts(), vec![ModelState::plaintext(w1)]);
        assert_eq!(ModelState::plaintext(ObjectId(3)), "phrone-plaintext-3");
    }
}

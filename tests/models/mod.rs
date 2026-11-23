//! Reference lifecycle machines (specs/T4 R1–R3; formal-model §5; page §16).
//!
//! One machine per object type. Each numbered transition carries its actor.
//! Creation transitions start at `"∅"`, which is not listed in `states`.
//! A transition with several source states appears once per source, same `n`.
//! The mapping from the page is the table in `specs/T4/design.md`.

/// Who performs a transition.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Actor {
    /// The owner, through an explicit (`human_explicit`) event.
    You,
    /// Phrone, on its own.
    Phrone,
    /// Something outside Phrone and the owner (time, files, sources).
    World,
    /// The owner forgetting or deleting content (also human).
    YouDelete,
}

impl Actor {
    /// Whether this actor is the human owner (removed for the G6 check).
    pub fn is_human(self) -> bool {
        matches!(self, Actor::You | Actor::YouDelete)
    }
}

/// The object types drawn in page §16.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ObjectKind {
    Decision,
    Question,
    Wording,
    Fact,
    Link,
    Principle,
    CompiledFile,
    ReviewFlag,
}

impl ObjectKind {
    /// Every kind, in page order.
    pub const ALL: [ObjectKind; 8] = [
        ObjectKind::Decision,
        ObjectKind::Question,
        ObjectKind::Wording,
        ObjectKind::Fact,
        ObjectKind::Link,
        ObjectKind::Principle,
        ObjectKind::CompiledFile,
        ObjectKind::ReviewFlag,
    ];
}

/// One numbered transition.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Transition {
    pub n: u8,
    pub from: &'static str,
    pub to: &'static str,
    pub actor: Actor,
}

/// A lifecycle machine.
#[derive(Debug)]
pub struct Machine {
    pub kind: ObjectKind,
    pub states: &'static [&'static str],
    pub initial: &'static [&'static str],
    pub in_use: &'static [&'static str],
    pub transitions: &'static [Transition],
}

/// The "no object yet" source of creation transitions.
pub const NONE: &str = "∅";

impl Machine {
    /// Apply transition `n` from state `from`; anything not in the table is an error.
    pub fn step(&self, from: &str, n: u8) -> Result<&'static str, String> {
        self.transitions
            .iter()
            .find(|t| t.n == n && t.from == from)
            .map(|t| t.to)
            .ok_or_else(|| format!("{:?}: no transition #{n} from {from:?}", self.kind))
    }

    /// The transition `n` from `from`, if any.
    pub fn transition(&self, from: &str, n: u8) -> Option<&'static Transition> {
        self.transitions.iter().find(|t| t.n == n && t.from == from)
    }

    /// States reachable from `"∅"` using only non-human (`Phrone`, `World`)
    /// transitions. `"∅"` itself is not listed.
    pub fn reachable_without_you(&self) -> Vec<&'static str> {
        let mut seen: Vec<&'static str> = vec![NONE];
        let mut i = 0;
        while i < seen.len() {
            let s = seen[i];
            for t in self.transitions {
                if !t.actor.is_human() && t.from == s && !seen.contains(&t.to) {
                    seen.push(t.to);
                }
            }
            i += 1;
        }
        seen.retain(|s| *s != NONE);
        seen
    }

    /// Whether `state` is an in-use state.
    pub fn is_in_use(&self, state: &str) -> bool {
        self.in_use.contains(&state)
    }
}

use Actor::{Phrone, World, You, YouDelete};

const fn t(n: u8, from: &'static str, to: &'static str, actor: Actor) -> Transition {
    Transition { n, from, to, actor }
}

static DECISION: Machine = Machine {
    kind: ObjectKind::Decision,
    states: &[
        "Proposed",
        "Active",
        "Rejected",
        "NeedsReview",
        "Superseded",
        "Deleted",
    ],
    initial: &["Proposed"],
    in_use: &["Active"],
    transitions: &[
        t(1, NONE, "Proposed", Phrone),
        t(2, "Proposed", "Active", You),
        t(3, "Proposed", "Rejected", You),
        t(4, "Active", "NeedsReview", World),
        t(5, "NeedsReview", "Active", You),
        t(6, "Active", "Superseded", You),
        t(6, "NeedsReview", "Superseded", You),
        t(7, "Active", "Superseded", You),
        t(7, "NeedsReview", "Superseded", You),
        t(8, "Active", "Deleted", YouDelete),
        t(8, "NeedsReview", "Deleted", YouDelete),
        t(8, "Superseded", "Deleted", YouDelete),
        // Decision 046 / specs/C3 R18m: forget reaches every decision state.
        t(8, "Proposed", "Deleted", YouDelete),
        t(8, "Rejected", "Deleted", YouDelete),
    ],
};

static QUESTION: Machine = Machine {
    kind: ObjectKind::Question,
    states: &["Proposed", "Open", "Merged", "Rejected", "Answered"],
    initial: &["Proposed"],
    in_use: &["Open", "Answered"],
    transitions: &[
        t(1, NONE, "Proposed", Phrone),
        t(2, "Proposed", "Open", You),
        t(3, "Proposed", "Merged", You),
        t(4, "Proposed", "Rejected", You),
        t(5, "Open", "Answered", You),
        t(6, "Answered", "Open", World),
        t(7, "Answered", "Answered", Phrone),
    ],
};

static WORDING: Machine = Machine {
    kind: ObjectKind::Wording,
    states: &["Captured", "Linked", "Forgotten"],
    initial: &["Captured"],
    in_use: &["Linked"],
    transitions: &[
        t(1, NONE, "Captured", Phrone),
        t(2, "Captured", "Linked", You),
        t(3, "Captured", "Forgotten", YouDelete),
        t(3, "Linked", "Forgotten", YouDelete),
    ],
};

static FACT: Machine = Machine {
    kind: ObjectKind::Fact,
    // A revised value (#5, Current→Current) keeps the old value as a history
    // record, not as a state (owner answer Y4.3).
    states: &["Proposed", "Current", "Unused", "Withdrawn", "Rejected"],
    initial: &["Proposed", "Current"],
    in_use: &["Current"],
    transitions: &[
        t(1, NONE, "Proposed", Phrone),
        t(2, NONE, "Current", You),
        t(3, "Proposed", "Current", You),
        t(4, "Proposed", "Rejected", You),
        t(5, "Current", "Current", World),
        t(6, "Current", "Unused", Phrone),
        t(7, "Unused", "Current", Phrone),
        t(8, "Unused", "Withdrawn", You),
        t(9, "Current", "Withdrawn", World),
        t(9, "Unused", "Withdrawn", World),
    ],
};

static LINK: Machine = Machine {
    kind: ObjectKind::Link,
    states: &[
        "Proposed",
        "Confirmed",
        "Rejected",
        "History",
        "ContentGone",
    ],
    initial: &["Proposed"],
    in_use: &["Confirmed"],
    transitions: &[
        t(1, NONE, "Proposed", Phrone),
        t(2, "Proposed", "Confirmed", You),
        t(3, "Proposed", "Rejected", You),
        t(4, "Confirmed", "History", World),
        t(5, "Confirmed", "ContentGone", YouDelete),
        t(5, "History", "ContentGone", YouDelete),
    ],
};

static PRINCIPLE: Machine = Machine {
    kind: ObjectKind::Principle,
    states: &[
        "Proposed",
        "Active",
        "Rejected",
        "NeedsReview",
        "Superseded",
        "Retired",
    ],
    initial: &["Proposed", "Active"],
    in_use: &["Active"],
    transitions: &[
        t(1, NONE, "Proposed", Phrone),
        t(2, NONE, "Active", You),
        t(3, "Proposed", "Active", You),
        t(4, "Proposed", "Rejected", You),
        t(5, "Active", "NeedsReview", World),
        t(6, "NeedsReview", "Active", You),
        t(7, "Active", "Superseded", You),
        t(7, "NeedsReview", "Superseded", You),
        t(8, "Active", "Retired", You),
        t(8, "NeedsReview", "Retired", You),
    ],
};

static COMPILED_FILE: Machine = Machine {
    kind: ObjectKind::CompiledFile,
    states: &["Preview", "Written", "Stale", "Drifted"],
    initial: &["Preview"],
    in_use: &["Written"],
    transitions: &[
        t(1, NONE, "Preview", Phrone),
        t(2, "Preview", "Written", You),
        t(3, "Written", "Stale", Phrone),
        t(4, "Stale", "Preview", Phrone),
        t(5, "Written", "Drifted", World),
        t(6, "Drifted", "Preview", Phrone),
    ],
};

static REVIEW_FLAG: Machine = Machine {
    kind: ObjectKind::ReviewFlag,
    states: &["Raised", "Cleared"],
    initial: &["Raised"],
    in_use: &[],
    transitions: &[t(1, NONE, "Raised", Phrone), t(2, "Raised", "Cleared", You)],
};

/// The reference machine for `kind`.
pub fn machine(kind: ObjectKind) -> &'static Machine {
    match kind {
        ObjectKind::Decision => &DECISION,
        ObjectKind::Question => &QUESTION,
        ObjectKind::Wording => &WORDING,
        ObjectKind::Fact => &FACT,
        ObjectKind::Link => &LINK,
        ObjectKind::Principle => &PRINCIPLE,
        ObjectKind::CompiledFile => &COMPILED_FILE,
        ObjectKind::ReviewFlag => &REVIEW_FLAG,
    }
}

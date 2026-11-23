//! The seam the core implements later (specs/T4 R8). Object-safe.

use std::collections::BTreeSet;

use crate::r#gen::{Event, ObjectId};
use crate::models::ObjectKind;

/// A system that consumes the generator's events: the real core, once C1 lands.
pub trait SystemUnderTest {
    /// Append and fold one event.
    fn apply(&mut self, e: &Event) -> Result<(), String>;
    /// Digest of the folded state (I8: replay determinism).
    fn state_digest(&self) -> [u8; 32];
    /// Recompute every chain hash (I1).
    fn verify_chain(&self) -> Result<(), String>;
    /// Whether any index or store still holds this plaintext (I6).
    fn plaintext_contains(&self, needle: &str) -> bool;
    /// Decisions currently flagged for review (I7).
    fn flags(&self) -> BTreeSet<ObjectId>;
    /// Every object with its kind and state, in creation order (specs/C3 R15).
    fn objects(&self) -> Vec<(ObjectKind, String)>;
}

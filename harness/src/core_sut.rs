//! The real core behind the `SystemUnderTest` seam (specs/C1 R8).
//!
//! C1 provides the event store only: `apply` appends one event describing
//! the generator event, `verify_chain` recomputes the chain (I1) and
//! `state_digest` is the head hash (I8 at the store level). Objects, forget
//! and flags arrive with C2–C4; until then those calls fail loudly.

use std::collections::BTreeSet;
use std::path::Path;

use phrone_core::store::testing::{FixedClock, SeqIds};
use phrone_core::store::{NewEvent, Store};
use serde_json::json;

use crate::r#gen::{Event, ObjectId};
use crate::sut::SystemUnderTest;

/// An in-memory store with a fixed clock and sequential ids, so two
/// instances fed the same events hold byte-identical logs.
pub struct CoreSut {
    store: Store,
}

impl CoreSut {
    pub fn new() -> Self {
        let store = Store::open_with(
            Path::new(":memory:"),
            Box::new(FixedClock("2026-01-01T00:00:00.000Z".into())),
            Box::new(SeqIds {
                prefix: "h".into(),
                next: 1,
            }),
        )
        .unwrap_or_else(|e| panic!("cannot open the in-memory store: {e:?}"));
        CoreSut { store }
    }
}

impl Default for CoreSut {
    fn default() -> Self {
        Self::new()
    }
}

impl SystemUnderTest for CoreSut {
    fn apply(&mut self, e: &Event) -> Result<(), String> {
        self.store
            .append(NewEvent {
                kind: "harness.event".into(),
                actor: json!({"type": "system", "id": "phrone-harness"}),
                provenance: "engine".into(),
                occurred_at: None,
                body: json!({"event": format!("{e:?}")}),
            })
            .map(|_| ())
            .map_err(|err| format!("{err:?}"))
    }

    fn state_digest(&self) -> [u8; 32] {
        match self.store.verify() {
            Ok(head) => head.last_hash.unwrap_or([0; 32]),
            Err(e) => panic!("state_digest on a broken chain: {e:?}"),
        }
    }

    fn verify_chain(&self) -> Result<(), String> {
        self.store
            .verify()
            .map(|_| ())
            .map_err(|e| format!("seq {}: {}", e.seq, e.reason))
    }

    fn plaintext_contains(&self, _needle: &str) -> bool {
        panic!("pending(C2 forget): plaintext_contains is not implemented in C1")
    }

    fn flags(&self) -> BTreeSet<ObjectId> {
        panic!("pending(C4 propagator): flags is not implemented in C1")
    }
}

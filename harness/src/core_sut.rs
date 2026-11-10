//! The real core behind the `SystemUnderTest` seam (specs/C1 R8, C2 R6).
//!
//! Every generator event is appended to a file-backed store. Created
//! Wordings, Links and Decisions store their text `ModelState::plaintext(id)`
//! as encrypted content under subject `obj-<id>`. Wording #3, Link #5 and
//! Decision #8 forget that subject. The adapter mirrors the reference model
//! only to learn object ids and states. Objects and replay arrive with C3,
//! flags with C4, and those calls fail loudly until then.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use phrone_core::keys::KeyRing;
use phrone_core::keys::testing::{FixedMasterKey, SeqRandom};
use phrone_core::store::testing::{FixedClock, SeqIds};
use phrone_core::store::{NewEvent, Store};
use serde_json::json;

use crate::r#gen::{Event, ModelState, ObjectId};
use crate::models::ObjectKind;
use crate::sut::SystemUnderTest;

/// A temporary directory removed on drop.
struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        static N: AtomicU64 = AtomicU64::new(0);
        let p = std::env::temp_dir().join(format!(
            "phrone-coresut-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap_or_else(|e| panic!("temp dir {p:?}: {e}"));
        TempDir(p)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A file-backed store with a fixed clock, sequential ids, a seeded random
/// source and a test master key, so two instances fed the same events hold
/// byte-identical logs (specs/C2 R2b).
pub struct CoreSut {
    store: Store,
    mirror: ModelState,
    /// Content event seq per object.
    content_seq: BTreeMap<u32, u64>,
    _dir: TempDir,
}

impl CoreSut {
    pub fn new() -> Self {
        let dir = TempDir::new();
        let keys = KeyRing::open_with(
            &dir.0.join("keys.db"),
            Box::new(FixedMasterKey([7; 32])),
            Box::new(SeqRandom(1)),
        )
        .unwrap_or_else(|e| panic!("cannot open the key ring: {e:?}"));
        let store = Store::open_with_keys(
            &dir.0.join("events.db"),
            Box::new(FixedClock("2026-01-01T00:00:00.000Z".into())),
            Box::new(SeqIds {
                prefix: "h".into(),
                next: 1,
            }),
            keys,
        )
        .unwrap_or_else(|e| panic!("cannot open the store: {e:?}"));
        CoreSut {
            store,
            mirror: ModelState::default(),
            content_seq: BTreeMap::new(),
            _dir: dir,
        }
    }

    fn event(e: &Event) -> NewEvent {
        NewEvent {
            kind: "harness.event".into(),
            actor: json!({"type": "system", "id": "phrone-harness"}),
            provenance: "engine".into(),
            occurred_at: None,
            body: json!({"event": format!("{e:?}")}),
        }
    }
}

impl Default for CoreSut {
    fn default() -> Self {
        Self::new()
    }
}

fn has_content(kind: ObjectKind) -> bool {
    matches!(
        kind,
        ObjectKind::Wording | ObjectKind::Link | ObjectKind::Decision
    )
}

impl SystemUnderTest for CoreSut {
    fn apply(&mut self, e: &Event) -> Result<(), String> {
        let before = self.mirror.objects().len();
        self.mirror.apply(e)?;
        let err = |x| format!("{x:?}");
        let created = self.mirror.objects().get(before).copied();
        match created {
            Some(id) if self.mirror.get(id).is_some_and(|o| has_content(o.kind)) => {
                let a = self
                    .store
                    .append_content(
                        Self::event(e),
                        &format!("obj-{}", id.0),
                        &json!({"text": ModelState::plaintext(id)}),
                    )
                    .map_err(err)?;
                self.content_seq.insert(id.0, a.seq);
            }
            _ => {
                self.store.append(Self::event(e)).map_err(err)?;
            }
        }
        if let Event::Step { id, .. } = e
            && self
                .mirror
                .get(*id)
                .is_some_and(|o| matches!(o.state, "Forgotten" | "ContentGone" | "Deleted"))
        {
            self.store
                .forget(&format!("obj-{}", id.0), Self::event(e))
                .map_err(err)?;
        }
        Ok(())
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

    /// True iff `needle` is in the raw store files or in content still
    /// readable through the store (specs/C2 R6).
    fn plaintext_contains(&self, needle: &str) -> bool {
        if self
            .store
            .plaintext_in_files(needle)
            .unwrap_or_else(|e| panic!("plaintext scan: {e:?}"))
        {
            return true;
        }
        self.content_seq.values().any(|seq| {
            match self
                .store
                .content(*seq)
                .unwrap_or_else(|e| panic!("content({seq}): {e:?}"))
            {
                // Whole text value, so "phrone-plaintext-30" never counts as
                // "phrone-plaintext-3".
                Some(v) => v.to_string().contains(&format!("\"{needle}\"")),
                None => false,
            }
        })
    }

    fn flags(&self) -> BTreeSet<ObjectId> {
        panic!("pending(C4 propagator): flags is not implemented yet")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// specs/C2 R6: the I6 check can say yes. A live item's plaintext is
    /// found; an unknown one is not; after forgetting, it is gone.
    #[test]
    fn plaintext_contains_positive_control() {
        let mut sut = CoreSut::new();
        sut.apply(&Event::Create {
            kind: ObjectKind::Wording,
            n: 1,
        })
        .expect("create wording");
        let p0 = ModelState::plaintext(ObjectId(0));
        assert!(sut.plaintext_contains(&p0), "live content must be found");
        assert!(!sut.plaintext_contains("phrone-plaintext-999"));
        sut.apply(&Event::Step {
            id: ObjectId(0),
            n: 3,
        })
        .expect("forget wording");
        assert!(
            !sut.plaintext_contains(&p0),
            "forgotten content must be gone"
        );
        sut.verify_chain()
            .expect("chain still verifies after forget");
    }
}

//! The real core behind the `SystemUnderTest` seam (specs/C1 R8, C2 R6, C3 R15).
//!
//! Since C3 every generator event is translated into the ledger write of
//! decision 043 (requirements §3) and the core decides on its own whether
//! to take it; the adapter no longer mirrors the reference model. Readings
//! of spec 8b:
//! - Decision #8 is written as `decision.forgotten` (point 2).
//! - Decision #6, Question #3 and #7 name the most recently created
//!   eligible decision, question or wording other than the object itself
//!   (point 3, R21); see `CoreSut::partner` for eligibility and the fallback
//!   that lets the core refuse an ineligible partner.
//! - Every created object stores `ModelState::plaintext(id)` as its content;
//!   a link stores it as its basis quote (point 13), so I6 can find it while
//!   the link is live and must not find it once it is forgotten.
//!
//! Since C4 the core's needs-review flags are reported by generator id
//! (`flags`, specs/C4 R18).

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use phrone_core::keys::KeyRing;
use phrone_core::keys::testing::{FixedMasterKey, SeqRandom};
use phrone_core::ledger::{Ledger, Write};
use phrone_core::objects::{self, Actor, LinkType, ObjectKind as CoreKind};
use phrone_core::store::Store;
use phrone_core::store::testing::{FixedClock, SeqIds};
use serde_json::{Value, json};

use crate::r#gen::{DeleteLevel, Event, LinkKind, ModelState, ObjectId};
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

/// A ledger over a file-backed store with a fixed clock, sequential ids, a
/// seeded random source and a test master key, so two instances fed the
/// same events hold the same state (specs/C2 R2b, C3 R10).
pub struct CoreSut {
    ledger: Ledger,
    /// The core id of each generator object, in creation order.
    ids: Vec<String>,
    /// Seqs of the events whose content holds each plaintext marker.
    content: BTreeMap<String, Vec<u64>>,
    /// Each question this adapter merged and the question it named (R21:
    /// no new ledger accessor is needed for the cycle rule).
    merges: BTreeMap<String, String>,
    _dir: TempDir,
}

impl std::fmt::Debug for CoreSut {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CoreSut")
            .field("objects", &self.ids.len())
            .finish_non_exhaustive()
    }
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
        let ledger =
            Ledger::open(store).unwrap_or_else(|e| panic!("cannot open the ledger: {e:?}"));
        CoreSut {
            ledger,
            ids: Vec::new(),
            content: BTreeMap::new(),
            merges: BTreeMap::new(),
            _dir: dir,
        }
    }

    /// The ledger, for scenario steps that write and read it directly.
    pub fn ledger(&self) -> &Ledger {
        &self.ledger
    }

    /// The ledger, for scenario steps that write to it directly.
    pub fn ledger_mut(&mut self) -> &mut Ledger {
        &mut self.ledger
    }

    fn core_id(&self, id: ObjectId) -> Result<String, String> {
        self.ids
            .get(id.0 as usize)
            .cloned()
            .ok_or_else(|| format!("no object {id:?}"))
    }

    /// Whether following the merges this adapter wrote from `start`, merge
    /// after merge, reaches `goal` (R19).
    fn merges_lead_to(&self, start: &str, goal: &str) -> bool {
        let mut x = start;
        for _ in 0..=self.ids.len() {
            if x == goal {
                return true;
            }
            match self.merges.get(x) {
                Some(next) => x = next,
                None => return false,
            }
        }
        false
    }

    /// The partner to name (spec 8b point 3, R21, R22h), read from the core:
    /// the most recently created *eligible* object of `kind` other than `id`.
    /// A decision must be Active or Needs review; a question must be Open,
    /// Answered or Merged and must not lead back to `id` through merges; a
    /// wording must not be forgotten.
    ///
    /// R21 fallback: when no decision or question is eligible but another one
    /// exists, the most recent of them is named, so the core itself refuses
    /// the step (R16b reaches R19's refusals). With no other object of the
    /// kind, nothing is named and nothing is written.
    fn partner(&self, id: &str, kind: CoreKind) -> Result<String, String> {
        let objs = self.ledger.objects();
        let others = || objs.iter().rev().filter(|o| o.id != id && o.kind == kind);
        let eligible = others().find(|o| match kind {
            CoreKind::Decision => matches!(o.state, "Active" | "NeedsReview"),
            CoreKind::Question => {
                matches!(o.state, "Open" | "Answered" | "Merged") && !self.merges_lead_to(&o.id, id)
            }
            CoreKind::Wording => o.state != "Forgotten",
            _ => true,
        });
        let fallback = || {
            matches!(kind, CoreKind::Decision | CoreKind::Question)
                .then(|| others().next())
                .flatten()
        };
        eligible
            .or_else(fallback)
            .map(|o| o.id.clone())
            .ok_or_else(|| format!("no other {kind:?} to name"))
    }

    /// The ledger write for one generator event, with its provenance.
    fn translate(&self, e: &Event) -> Result<(Write, &'static str), String> {
        let next = ObjectId(self.ids.len() as u32);
        let text = |id: ObjectId| json!({"text": ModelState::plaintext(id)});
        match *e {
            Event::Create { kind, n } => {
                let w = match (kind, n) {
                    (ObjectKind::Decision, 1) => Write::DecisionProposed {
                        content: text(next),
                        origin: "harness".into(),
                    },
                    (ObjectKind::Question, 1) => Write::QuestionRecorded {
                        content: text(next),
                    },
                    (ObjectKind::Wording, 1) => Write::WordingCaptured {
                        content: text(next),
                    },
                    (ObjectKind::Fact, 1) => Write::FactRecorded {
                        content: text(next),
                    },
                    (ObjectKind::Fact, 2) => {
                        return Ok((
                            Write::FactRecorded {
                                content: text(next),
                            },
                            "human_explicit",
                        ));
                    }
                    _ => return Err(format!("C3 has no creation #{n} of {kind:?}")),
                };
                Ok((w, "engine"))
            }
            // specs/C4c R5: the exclude and retract levels of Decision #8.
            Event::Delete { id, level } => {
                let id = self.core_id(id)?;
                let w = match level {
                    DeleteLevel::Exclude => Write::DecisionExcluded { id },
                    DeleteLevel::Retract => Write::DecisionRetracted { id },
                };
                Ok((w, "human_explicit"))
            }
            Event::Link { from, to, kind } => Ok((
                Write::LinkProposed {
                    link_type: link_type(kind),
                    from: self.core_id(from)?,
                    to: self.core_id(to)?,
                    basis_quote: Some(ModelState::plaintext(next)),
                },
                "engine",
            )),
            Event::Step { id, n } => {
                let cid = self.core_id(id)?;
                let kind = self
                    .ledger
                    .object(&cid)
                    .ok_or_else(|| format!("the core has no object {cid}"))?
                    .kind;
                let w = match (kind, n) {
                    (CoreKind::Decision, 2) => Write::DecisionConfirmed { id: cid },
                    (CoreKind::Decision, 3) => Write::DecisionRejected { id: cid },
                    (CoreKind::Decision, 5) => Write::DecisionReconfirmed { id: cid },
                    (CoreKind::Decision, 6) => {
                        let by = self.partner(&cid, CoreKind::Decision)?;
                        Write::DecisionSuperseded { id: cid, by }
                    }
                    (CoreKind::Decision, 7) => Write::DecisionReversed { id: cid },
                    (CoreKind::Decision, 8) => Write::DecisionForgotten { id: cid },
                    (CoreKind::Question, 2) => Write::QuestionConfirmed { id: cid },
                    (CoreKind::Question, 3) => {
                        let into = self.partner(&cid, CoreKind::Question)?;
                        Write::QuestionMerged { id: cid, into }
                    }
                    (CoreKind::Question, 4) => Write::QuestionRejected { id: cid },
                    (CoreKind::Question, 7) => {
                        let wording = self.partner(&cid, CoreKind::Wording)?;
                        Write::QuestionAskedAgain { id: cid, wording }
                    }
                    (CoreKind::Wording, 3) => Write::WordingForgotten { id: cid },
                    (CoreKind::Fact, 3) => Write::FactConfirmed { id: cid },
                    (CoreKind::Fact, 4) => Write::FactRejected { id: cid },
                    (CoreKind::Fact, 5) => Write::FactRevised {
                        id: cid,
                        content: text(id),
                    },
                    (CoreKind::Fact, 8) => Write::FactRemoved { id: cid },
                    (CoreKind::Fact, 9) => Write::FactWithdrawn { id: cid },
                    (CoreKind::Link, 2) => Write::LinkConfirmed { id: cid },
                    (CoreKind::Link, 3) => Write::LinkRejected { id: cid },
                    _ => return Err(format!("{kind:?} #{n} has no event (decision 043)")),
                };
                let prov = match objects::actor(kind, n) {
                    Some(Actor::You | Actor::YouDelete) => "human_explicit",
                    _ => "engine",
                };
                Ok((w, prov))
            }
        }
    }
}

impl Default for CoreSut {
    fn default() -> Self {
        Self::new()
    }
}

fn link_type(k: LinkKind) -> LinkType {
    match k {
        LinkKind::SameAs => LinkType::SameAs,
        LinkKind::PartOf => LinkType::PartOf,
        LinkKind::Answers => LinkType::Answers,
        LinkKind::Raises => LinkType::Raises,
        LinkKind::Assumes => LinkType::Assumes,
        LinkKind::Supersedes => LinkType::Supersedes,
        LinkKind::Reverses => LinkType::Reverses,
        LinkKind::Follows => LinkType::Follows,
    }
}

fn model_kind(k: CoreKind) -> ObjectKind {
    match k {
        CoreKind::Decision => ObjectKind::Decision,
        CoreKind::Question => ObjectKind::Question,
        CoreKind::Wording => ObjectKind::Wording,
        CoreKind::Fact => ObjectKind::Fact,
        CoreKind::Link => ObjectKind::Link,
    }
}

/// The plaintext marker a translated write stores, if any.
fn marker(w: &Write) -> Option<String> {
    let text = |v: &Value| v["text"].as_str().map(str::to_string);
    match w {
        Write::DecisionProposed { content, .. }
        | Write::QuestionRecorded { content }
        | Write::WordingCaptured { content }
        | Write::FactRecorded { content }
        | Write::FactRevised { content, .. } => text(content),
        Write::LinkProposed { basis_quote, .. } => basis_quote.clone(),
        _ => None,
    }
}

impl SystemUnderTest for CoreSut {
    fn apply(&mut self, e: &Event) -> Result<(), String> {
        let (w, prov) = self.translate(e)?;
        let creates = matches!(e, Event::Create { .. } | Event::Link { .. });
        let mark = marker(&w);
        let merge = match &w {
            Write::QuestionMerged { id, into } => Some((id.clone(), into.clone())),
            _ => None,
        };
        let x = self
            .ledger
            .write(w, json!({"type": "system", "id": "phrone-harness"}), prov)
            .map_err(|err| format!("{err:?}"))?;
        if let Some(m) = mark {
            self.content.entry(m).or_default().push(x.seq);
        }
        if creates {
            self.ids.push(x.object_id);
        }
        if let Some((id, into)) = merge {
            self.merges.insert(id, into);
        }
        Ok(())
    }

    fn state_digest(&self) -> [u8; 32] {
        self.ledger.state_digest()
    }

    fn verify_chain(&self) -> Result<(), String> {
        self.ledger
            .store()
            .verify()
            .map(|_| ())
            .map_err(|e| format!("seq {}: {}", e.seq, e.reason))
    }

    /// True iff `needle` is in the raw store files or in content still
    /// readable through the store (specs/C2 R6). Every content this adapter
    /// wrote is indexed by its marker, so only those events are decrypted.
    fn plaintext_contains(&self, needle: &str) -> bool {
        let store = self.ledger.store();
        if store
            .plaintext_in_files(needle)
            .unwrap_or_else(|e| panic!("plaintext scan: {e:?}"))
        {
            return true;
        }
        self.content.get(needle).into_iter().flatten().any(|seq| {
            match store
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

    /// The generator ids of the decisions `Ledger::flags()` names (specs/C4
    /// R18). A flagged decision this adapter did not create is a bug.
    fn flags(&self) -> BTreeSet<ObjectId> {
        self.ledger
            .flags()
            .into_iter()
            .map(|f| {
                let i = self
                    .ids
                    .iter()
                    .position(|id| *id == f.decision)
                    .unwrap_or_else(|| {
                        panic!("flag names {} the adapter did not create", f.decision)
                    });
                ObjectId(i as u32)
            })
            .collect()
    }

    fn objects(&self) -> Vec<(ObjectKind, String)> {
        self.ledger
            .objects()
            .into_iter()
            .map(|o| (model_kind(o.kind), o.state.to_string()))
            .collect()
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

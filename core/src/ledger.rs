//! The typed layer over the event store (specs/C3; decision 043).
//!
//! A write is checked against the folded state (requirements R3–R8), then
//! appended through the store (`append_content` when it carries content,
//! `append` otherwise, `forget` for the two forgotten kinds), then applied
//! to the fold, which derives the steps of requirements §5. `open` replays
//! the stored events through the same checks (R9, R11).

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::jcs::canonical;
use crate::objects::{Ev, Flag, Fold, LinkType, ObjectKind, ObjectView, forgets};
use crate::store::{NewEvent, Store, StoreError};

/// The store's own kind for a destroyed key (C2); skipped on replay.
const FORGOTTEN_KIND: &str = "content.forgotten";

/// One write of the owner or of Phrone: one variant per event kind of
/// requirements §3. Creations get a new id from the store's id source.
#[derive(Clone, Debug)]
pub enum Write {
    DecisionProposed {
        content: Value,
        origin: String,
    },
    /// `decision.proposed` with `once` in clear in the body (specs/R1a R8,
    /// decision 062 §2): the extractor's keyed fingerprint of its item, so
    /// the once-index survives a forgotten candidate. Same event kind (043).
    DecisionProposedOnce {
        content: Value,
        origin: String,
        once: String,
    },
    DecisionConfirmed {
        id: String,
    },
    DecisionRejected {
        id: String,
    },
    /// Decision #5 (specs/C4 R7): Needs review → Active, by you.
    DecisionReconfirmed {
        id: String,
    },
    DecisionSuperseded {
        id: String,
        by: String,
    },
    DecisionReversed {
        id: String,
    },
    DecisionExcluded {
        id: String,
    },
    DecisionRetracted {
        id: String,
    },
    DecisionForgotten {
        id: String,
    },
    QuestionRecorded {
        content: Value,
    },
    QuestionConfirmed {
        id: String,
    },
    QuestionMerged {
        id: String,
        into: String,
    },
    QuestionRejected {
        id: String,
    },
    QuestionAskedAgain {
        id: String,
        wording: String,
    },
    WordingCaptured {
        content: Value,
    },
    WordingForgotten {
        id: String,
    },
    /// Fact #1 with `engine` or `mined`, Fact #2 with `human_explicit`.
    FactRecorded {
        content: Value,
    },
    FactConfirmed {
        id: String,
    },
    FactRejected {
        id: String,
    },
    FactRevised {
        id: String,
        content: Value,
    },
    /// Fact #8 (specs/C4 R10): Unused → Withdrawn, by you.
    FactRemoved {
        id: String,
    },
    FactWithdrawn {
        id: String,
    },
    LinkProposed {
        link_type: LinkType,
        from: String,
        to: String,
        basis_quote: Option<String>,
    },
    LinkConfirmed {
        id: String,
    },
    LinkRejected {
        id: String,
    },
}

/// An accepted write: the seq of its event and the object it is about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Written {
    pub seq: u64,
    pub object_id: String,
}

#[derive(Debug)]
pub enum LedgerError {
    /// The write breaks a rule; nothing was appended.
    Refused(String),
    Store(StoreError),
    /// A stored event breaks a rule (R11): replay names it.
    Replay {
        seq: u64,
        reason: String,
    },
}

impl From<StoreError> for LedgerError {
    fn from(e: StoreError) -> Self {
        LedgerError::Store(e)
    }
}

/// The ledger: a store and its folded state.
pub struct Ledger {
    store: Store,
    fold: Fold,
    /// Subjects with a `content.forgotten` event in the log.
    forgotten: BTreeSet<String>,
    /// Actor and provenance of each object's forget event: every
    /// `content.forgotten` it causes carries them (R2b).
    forgot_by: BTreeMap<String, (Value, String)>,
}

/// What a write turns into before it is checked.
struct Plan {
    ev: Ev,
    /// Creation: the kind whose id prefix the new id gets.
    creates: Option<ObjectKind>,
    content: Option<Value>,
    extra: Vec<(&'static str, Value)>,
}

fn step(kind: &str, n: u8, id: String) -> Plan {
    Plan {
        ev: Ev {
            kind: kind.into(),
            provenance: String::new(),
            object_id: id,
            transition: n,
            partner: None,
            link: None,
            has_content: false,
        },
        creates: None,
        content: None,
        extra: Vec::new(),
    }
}

fn creation(kind: &str, n: u8, of: ObjectKind, content: Option<Value>) -> Plan {
    let mut p = step(kind, n, String::new());
    p.creates = Some(of);
    p.ev.has_content = content.is_some();
    p.content = content;
    p
}

fn partner(mut p: Plan, field: &'static str, id: String) -> Plan {
    p.extra.push((field, json!(id)));
    p.ev.partner = Some(id);
    p
}

fn plan(w: Write, provenance: &str) -> Plan {
    use ObjectKind as K;
    match w {
        Write::DecisionProposed { content, origin } => {
            let mut p = creation("decision.proposed", 1, K::Decision, Some(content));
            p.extra.push(("origin", json!(origin)));
            p
        }
        Write::DecisionProposedOnce {
            content,
            origin,
            once,
        } => {
            let mut p = creation("decision.proposed", 1, K::Decision, Some(content));
            p.extra.push(("origin", json!(origin)));
            p.extra.push(("once", json!(once)));
            p
        }
        Write::DecisionConfirmed { id } => step("decision.confirmed", 2, id),
        Write::DecisionRejected { id } => step("decision.rejected", 3, id),
        Write::DecisionReconfirmed { id } => step("decision.reconfirmed", 5, id),
        Write::DecisionSuperseded { id, by } => {
            partner(step("decision.superseded", 6, id), "by", by)
        }
        Write::DecisionReversed { id } => step("decision.reversed", 7, id),
        Write::DecisionExcluded { id } => step("decision.excluded", 8, id),
        Write::DecisionRetracted { id } => step("decision.retracted", 8, id),
        Write::DecisionForgotten { id } => step("decision.forgotten", 8, id),
        Write::QuestionRecorded { content } => {
            creation("question.recorded", 1, K::Question, Some(content))
        }
        Write::QuestionConfirmed { id } => step("question.confirmed", 2, id),
        Write::QuestionMerged { id, into } => partner(step("question.merged", 3, id), "into", into),
        Write::QuestionRejected { id } => step("question.rejected", 4, id),
        Write::QuestionAskedAgain { id, wording } => {
            partner(step("question.asked_again", 7, id), "wording", wording)
        }
        Write::WordingCaptured { content } => {
            creation("wording.captured", 1, K::Wording, Some(content))
        }
        Write::WordingForgotten { id } => step("wording.forgotten", 3, id),
        Write::FactRecorded { content } => {
            let n = if provenance == "human_explicit" { 2 } else { 1 };
            creation("fact.recorded", n, K::Fact, Some(content))
        }
        Write::FactConfirmed { id } => step("fact.confirmed", 3, id),
        Write::FactRejected { id } => step("fact.rejected", 4, id),
        Write::FactRevised { id, content } => {
            let mut p = step("fact.revised", 5, id);
            p.ev.has_content = true;
            p.content = Some(content);
            p
        }
        Write::FactRemoved { id } => step("fact.removed", 8, id),
        Write::FactWithdrawn { id } => step("fact.withdrawn", 9, id),
        Write::LinkProposed {
            link_type,
            from,
            to,
            basis_quote,
        } => {
            let content = basis_quote.map(|q| json!({"basis_quote": q}));
            let mut p = creation("link.proposed", 1, K::Link, content);
            p.extra.push(("link_type", json!(link_type.as_str())));
            p.extra.push(("from", json!(from)));
            p.extra.push(("to", json!(to)));
            p.ev.link = Some((link_type, from, to));
            p
        }
        Write::LinkConfirmed { id } => step("link.confirmed", 2, id),
        Write::LinkRejected { id } => step("link.rejected", 3, id),
    }
}

/// Read a stored event back as the fold sees it.
fn parse(kind: &str, provenance: &str, body: &Value) -> Result<Ev, String> {
    let object_id = body["object_id"]
        .as_str()
        .ok_or("body has no object_id")?
        .to_string();
    let transition = body["transition"]
        .as_u64()
        .and_then(|n| u8::try_from(n).ok())
        .ok_or("body has no transition number")?;
    let partner = ["by", "into", "wording"]
        .iter()
        .find_map(|f| body[*f].as_str())
        .map(str::to_string);
    let link = if kind == "link.proposed" {
        let t = body["link_type"]
            .as_str()
            .and_then(LinkType::parse)
            .ok_or("link.proposed without a known link_type")?;
        let end = |f: &str| {
            body[f]
                .as_str()
                .map(str::to_string)
                .ok_or_else(|| format!("link.proposed without {f}"))
        };
        Some((t, end("from")?, end("to")?))
    } else {
        None
    };
    Ok(Ev {
        kind: kind.into(),
        provenance: provenance.into(),
        object_id,
        transition,
        partner,
        link,
        has_content: body["content"].is_object(),
    })
}

impl Ledger {
    /// Replay every stored event (R9). A stored event that breaks a rule
    /// fails the open, naming its seq (R11). The store's own
    /// `content.forgotten` events are skipped (spec 8b point 5).
    ///
    /// The chain is verified first; an unverified log fails, naming the
    /// first bad event, and nothing is written to it (R11b).
    ///
    /// A forget that a crash left unfinished (the ledger event is stored,
    /// a key is not destroyed yet) is finished here, as the forget's own
    /// actor and provenance (R9b, R2b). This is the only write `open` makes.
    pub fn open(store: Store) -> Result<Ledger, LedgerError> {
        if let Err(e) = store.verify() {
            return Err(LedgerError::Replay {
                seq: e.seq,
                reason: format!("the chain does not verify: {}", e.reason),
            });
        }
        let mut fold = Fold::default();
        let mut forgotten = BTreeSet::new();
        let mut forgot_by = BTreeMap::new();
        for (seq, bytes) in store.stored()? {
            let bad = |reason: String| LedgerError::Replay { seq, reason };
            let v: Value = serde_json::from_slice(&bytes)
                .map_err(|e| bad(format!("stored bytes are not JSON: {e}")))?;
            let p = &v["predicate"];
            let kind = p["header"]["kind"]
                .as_str()
                .ok_or_else(|| bad("no kind".into()))?;
            if kind == FORGOTTEN_KIND {
                if let Some(s) = p["body"]["subject"].as_str() {
                    forgotten.insert(s.to_string());
                }
                continue;
            }
            let prov = p["header"]["provenance"].as_str().unwrap_or("");
            let ev = parse(kind, prov, &p["body"]).map_err(bad)?;
            fold.check(&ev).map_err(bad)?;
            fold.apply(&ev, seq).map_err(bad)?;
            if forgets(kind) {
                forgot_by.insert(
                    ev.object_id.clone(),
                    (p["header"]["actor"].clone(), prov.to_string()),
                );
            }
        }
        let mut l = Ledger {
            store,
            fold,
            forgotten,
            forgot_by,
        };
        l.finish_forgets()?;
        Ok(l)
    }

    /// Check, append and fold one write. A refused write appends nothing.
    pub fn write(
        &mut self,
        w: Write,
        actor: Value,
        provenance: &str,
    ) -> Result<Written, LedgerError> {
        let mut p = plan(w, provenance);
        p.ev.provenance = provenance.to_string();
        if let Some(k) = p.creates {
            // Check with an id that cannot exist, then take a real one.
            p.ev.object_id = format!("{}?", k.id_prefix());
            self.fold.check(&p.ev).map_err(LedgerError::Refused)?;
            let raw = self.store.new_id();
            let suffix = raw.strip_prefix("evt_").unwrap_or(&raw);
            p.ev.object_id = format!("{}{suffix}", k.id_prefix());
        }
        self.fold.check(&p.ev).map_err(LedgerError::Refused)?;
        let mut body = serde_json::Map::new();
        body.insert("object_id".into(), json!(p.ev.object_id));
        body.insert("transition".into(), json!(p.ev.transition));
        for (k, v) in p.extra {
            body.insert(k.into(), v);
        }
        let ne = NewEvent {
            kind: p.ev.kind.clone(),
            actor: actor.clone(),
            provenance: provenance.to_string(),
            occurred_at: None,
            body: Value::Object(body),
        };
        let a = match &p.content {
            Some(c) => self.store.append_content(ne, &p.ev.object_id, c)?,
            None => self.store.append(ne)?,
        };
        self.fold
            .apply(&p.ev, a.seq)
            .map_err(|reason| LedgerError::Replay { seq: a.seq, reason })?;
        if forgets(&p.ev.kind) {
            self.forgot_by.insert(
                p.ev.object_id.clone(),
                (actor.clone(), provenance.to_string()),
            );
        }
        // Also after a link to an end that is already forgotten: its quote
        // goes with that end at once, as that end's forget (R2b).
        self.finish_forgets()?;
        Ok(Written {
            seq: a.seq,
            object_id: p.ev.object_id,
        })
    }

    /// Destroy every key that a forgotten object takes with it: its own,
    /// and the basis quote of every link with a forgotten end (§5, Link #5,
    /// [Y22.5]: whatever the link's state). Each `content.forgotten` carries
    /// the actor and provenance of the forget that caused it (R2b): the
    /// object's own, or for a link that of its first forgotten end.
    fn finish_forgets(&mut self) -> Result<(), LedgerError> {
        // (subject, the object whose forget caused it)
        let mut due: Vec<(String, String)> = Vec::new();
        for o in self.fold.objs() {
            if o.forgotten {
                due.push((o.id.clone(), o.id.clone()));
            }
            if let Some((_, from, to)) = &o.link
                && o.has_quote
                && let Some(end) = [from, to]
                    .into_iter()
                    .find(|e| self.fold.get(e).is_some_and(|x| x.forgotten))
            {
                due.push((o.id.clone(), end.clone()));
            }
        }
        for (subject, cause) in due {
            if self.forgotten.contains(&subject) {
                continue;
            }
            let (actor, provenance) = self.forgot_by.get(&cause).cloned().ok_or_else(|| {
                LedgerError::Refused(format!("no forget event recorded for {cause}"))
            })?;
            self.store.forget(
                &subject,
                NewEvent {
                    kind: FORGOTTEN_KIND.into(),
                    actor,
                    provenance,
                    occurred_at: None,
                    body: json!({}),
                },
            )?;
            self.forgotten.insert(subject);
        }
        Ok(())
    }

    /// Every object, in creation order (R12).
    pub fn objects(&self) -> Vec<ObjectView> {
        self.fold.views()
    }

    pub fn object(&self, id: &str) -> Option<ObjectView> {
        self.fold.view(id)
    }

    /// Ids of the confirmed, active decisions, in creation order (R13).
    pub fn evidence(&self) -> Vec<String> {
        self.fold.active_decisions()
    }

    /// The active answer of `question`, if any (R13). A Rejected or Merged
    /// question has none (R20).
    pub fn recall(&self, question: &str) -> Option<String> {
        match self.fold.get(question) {
            Some(q)
                if q.kind == ObjectKind::Question && !matches!(q.state, "Rejected" | "Merged") =>
            {
                self.fold.active_answers(question).into_iter().next()
            }
            _ => None,
        }
    }

    /// Every raised needs-review flag, ordered by the flagged decision's
    /// creation order, then by the change seq (specs/C4 R14).
    pub fn flags(&self) -> Vec<Flag> {
        self.fold.flags()
    }

    /// Test support (specs/C4b R2, R3): the decision ids the fold holds to
    /// rebuild flag paths. Not part of the API.
    #[doc(hidden)]
    pub fn flag_storage(&self) -> usize {
        self.fold.stored_ids()
    }

    /// SHA-256 over the objects and their states (R10) and the raised flags
    /// (specs/C4 R13).
    pub fn state_digest(&self) -> [u8; 32] {
        let rows: Vec<Value> = self
            .fold
            .views()
            .into_iter()
            .map(|o| {
                json!({
                    "id": o.id,
                    "kind": format!("{:?}", o.kind),
                    "state": o.state,
                    "in_use": o.in_use,
                    "confirmed_at": o.confirmed_at,
                    "link": o.link.map(|(t, f, to)| json!([t.as_str(), f, to])),
                })
            })
            .collect();
        let flags: Vec<Value> = self
            .fold
            .flags()
            .into_iter()
            .map(|f| json!([f.decision, f.cause, f.seq, f.path]))
            .collect();
        Sha256::digest(canonical(&json!([rows, flags]))).into()
    }

    /// specs/R1a R8: a keyed fingerprint of this ledger's store.
    pub fn fingerprint(&mut self, field: &str, value: &[u8]) -> Result<String, StoreError> {
        self.store.fingerprint(field, value)
    }

    pub fn store(&self) -> &Store {
        &self.store
    }
}

#[cfg(all(test, feature = "testing"))]
mod tests {
    use super::*;
    use crate::keys::KeyRing;
    use crate::keys::testing::FixedMasterKey;
    use crate::store::testing::{FixedClock, SeqIds};

    fn ledger(dir: &std::path::Path) -> Ledger {
        let keys = KeyRing::open(&dir.join("keys.db"), Box::new(FixedMasterKey([7; 32])))
            .expect("key ring");
        let store = Store::open_with_keys(
            &dir.join("events.db"),
            Box::new(FixedClock("2026-01-01T00:00:00.000Z".into())),
            Box::new(SeqIds {
                prefix: "u".into(),
                next: 1,
            }),
            keys,
        )
        .expect("store");
        Ledger::open(store).expect("ledger")
    }

    /// Found by the harness I6 property (a link proposed to a decision that
    /// was already forgotten): the link's basis quote goes with that end
    /// at once ([Y22.5]), not only when a later forget happens.
    #[test]
    fn quote_of_a_link_to_an_already_forgotten_end_is_forgotten() {
        let dir = tempfile::tempdir().expect("temp dir");
        let mut l = ledger(dir.path());
        let a = || json!({"type": "cli", "id": "unit"});
        let w = |l: &mut Ledger, w: Write, p: &str| l.write(w, a(), p).expect("write");
        let d = w(
            &mut l,
            Write::DecisionProposed {
                content: json!({"text": "d"}),
                origin: "unit".into(),
            },
            "engine",
        )
        .object_id;
        w(
            &mut l,
            Write::DecisionConfirmed { id: d.clone() },
            "human_explicit",
        );
        w(
            &mut l,
            Write::DecisionForgotten { id: d.clone() },
            "human_explicit",
        );
        let f = w(
            &mut l,
            Write::FactRecorded {
                content: json!({"text": "f"}),
            },
            "human_explicit",
        )
        .object_id;
        let quote = "unit-late-quote-secret";
        let x = w(
            &mut l,
            Write::LinkProposed {
                link_type: LinkType::Follows,
                from: d,
                to: f,
                basis_quote: Some(quote.into()),
            },
            "engine",
        );
        assert_eq!(l.store().content(x.seq).expect("content"), None);
        assert!(!l.store().plaintext_in_files(quote).expect("scan"));
        w(
            &mut l,
            Write::LinkConfirmed {
                id: x.object_id.clone(),
            },
            "human_explicit",
        );
        assert_eq!(l.object(&x.object_id).expect("link").state, "ContentGone");
    }
}

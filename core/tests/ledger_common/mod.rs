//! Shared helpers for the C3 ledger tests (specs/C3).
//!
//! Assumed API (specs/C3/design.md "Public API (sketch)"; names the sketch
//! leaves open were chosen by the test author and are listed in the report):
//!
//! ```ignore
//! // phrone_core::objects
//! #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
//! pub enum ObjectKind { Decision, Question, Wording, Fact, Link }
//! #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
//! pub enum LinkType { SameAs, PartOf, Answers, Raises, Assumes, Supersedes, Reverses, Follows }
//! #[derive(Clone, Debug, PartialEq, Eq)]
//! pub struct ObjectView { pub id, pub kind, pub state: &'static str, pub in_use: bool,
//!                         pub confirmed_at: Option<u64>, pub link: Option<(LinkType, String, String)> }
//! pub const NONE: &str = "∅";
//! pub fn states(kind: ObjectKind) -> &'static [&'static str];
//! pub fn in_use_states(kind: ObjectKind) -> &'static [&'static str];
//! pub fn transitions(kind: ObjectKind) -> &'static [(u8, &'static str, &'static str)];
//! pub fn event_kinds(kind: ObjectKind, n: u8) -> &'static [&'static str]; // empty = derived
//!
//! // phrone_core::ledger
//! pub enum Write { DecisionProposed { content, origin }, DecisionConfirmed { id }, ...,
//!                  LinkProposed { link_type, from, to, basis_quote }, LinkConfirmed { id }, LinkRejected { id } }
//! #[derive(Debug)] pub struct Written { pub seq: u64, pub object_id: String }
//! #[derive(Debug)] pub enum LedgerError { Refused(String), Store(StoreError), Replay { seq: u64, reason: String } }
//! impl Ledger { open, write, objects, object, evidence, recall, state_digest, store }
//! ```

#![allow(dead_code)]

use std::path::PathBuf;

use phrone_core::ledger::{Ledger, LedgerError, Write, Written};
use phrone_core::objects::{LinkType, ObjectView};
use serde_json::{Value, json};

use crate::common::{actor, keyed_store, temp_db};

pub const HUMAN: &str = "human_explicit";
pub const ENGINE: &str = "engine";
pub const MINED: &str = "mined";
/// L5 provenance: refused in C3 (requirements R4).
pub const AUTO: &str = "engine_auto_confirmed";

/// A unique plaintext marker, so a scan of the files can look for it.
pub fn secret(tag: &str) -> String {
    format!("phrone-c3-secret-{tag}-\u{00e9}")
}

pub fn text(tag: &str) -> Value {
    json!({"text": secret(tag)})
}

/// A ledger over a keyed store in its own temp dir.
pub struct Fx {
    pub dir: tempfile::TempDir,
    pub path: PathBuf,
    pub l: Ledger,
    opens: u32,
}

impl Fx {
    pub fn new() -> Fx {
        let (dir, path) = temp_db();
        let l = Ledger::open(keyed_store(&path, "a")).expect("Ledger::open on a new store");
        Fx {
            dir,
            path,
            l,
            opens: 1,
        }
    }

    /// Drop the ledger and replay the same files (fresh event-id prefix).
    pub fn try_reopen(self) -> (Result<Ledger, LedgerError>, tempfile::TempDir, PathBuf, u32) {
        let Fx {
            dir,
            path,
            l,
            opens,
        } = self;
        drop(l);
        let store = keyed_store(&path, &format!("r{opens}x"));
        (Ledger::open(store), dir, path, opens + 1)
    }

    pub fn reopen(self) -> Fx {
        let (r, dir, path, opens) = self.try_reopen();
        let l = r.unwrap_or_else(|e| panic!("replay failed: {e:?}"));
        Fx {
            dir,
            path,
            l,
            opens,
        }
    }

    /// Number of stored events (the chain is verified on the way).
    pub fn count(&self) -> u64 {
        match self.l.store().verify() {
            Ok(h) => h.count,
            Err(e) => panic!("chain broken at seq {}: {}", e.seq, e.reason),
        }
    }

    pub fn write(&mut self, w: Write, provenance: &str) -> Result<Written, LedgerError> {
        self.l.write(w, actor(), provenance)
    }

    /// A write that must be accepted.
    pub fn ok(&mut self, w: Write, provenance: &str) -> Written {
        self.write(w, provenance)
            .unwrap_or_else(|e| panic!("write refused: {e:?}"))
    }

    /// A write that must be refused, appending nothing and changing no state.
    /// Returns the refusal text.
    pub fn refused(&mut self, w: Write, provenance: &str) -> String {
        let before_count = self.count();
        let before = self.l.objects();
        let digest = self.l.state_digest();
        let r = self.write(w, provenance);
        let msg = match r {
            Err(LedgerError::Refused(m)) => m,
            Err(e) => panic!("expected LedgerError::Refused, got {e:?}"),
            Ok(w) => panic!("expected a refusal, got {w:?}"),
        };
        assert_eq!(
            self.count(),
            before_count,
            "a refused write appended ({msg})"
        );
        assert_eq!(
            self.l.objects(),
            before,
            "a refused write changed objects ({msg})"
        );
        assert_eq!(
            self.l.state_digest(),
            digest,
            "a refused write changed the digest"
        );
        msg
    }

    pub fn view(&self, id: &str) -> ObjectView {
        self.l
            .object(id)
            .unwrap_or_else(|| panic!("no object {id}"))
    }

    pub fn state(&self, id: &str) -> &'static str {
        self.view(id).state
    }

    /// Decrypted content of event `seq` through C2 (`None` once forgotten).
    pub fn content(&self, seq: u64) -> Option<Value> {
        self.l
            .store()
            .content(seq)
            .unwrap_or_else(|e| panic!("content({seq}): {e:?}"))
    }

    pub fn in_files(&self, needle: &str) -> bool {
        self.l
            .store()
            .plaintext_in_files(needle)
            .unwrap_or_else(|e| panic!("plaintext scan: {e:?}"))
    }

    // ------------------------------------------------------------ builders

    pub fn decision_w(&mut self, tag: &str) -> Written {
        self.ok(
            Write::DecisionProposed {
                content: text(tag),
                origin: "test".into(),
            },
            ENGINE,
        )
    }
    /// A proposed decision (Decision #1).
    pub fn decision(&mut self) -> String {
        let n = self.l.objects().len();
        self.decision_w(&format!("d{n}")).object_id
    }
    /// A decision proposed and confirmed (#1, #2).
    pub fn active_decision(&mut self) -> String {
        let d = self.decision();
        self.confirm_decision(&d);
        d
    }
    pub fn confirm_decision(&mut self, id: &str) -> Written {
        self.ok(Write::DecisionConfirmed { id: id.into() }, HUMAN)
    }

    /// A proposed question (Question #1).
    pub fn question(&mut self) -> String {
        let n = self.l.objects().len();
        self.ok(
            Write::QuestionRecorded {
                content: text(&format!("q{n}")),
            },
            ENGINE,
        )
        .object_id
    }
    /// A question recorded and confirmed (#1, #2).
    pub fn open_question(&mut self) -> String {
        let q = self.question();
        self.ok(Write::QuestionConfirmed { id: q.clone() }, HUMAN);
        q
    }

    pub fn wording_w(&mut self, tag: &str) -> Written {
        self.ok(Write::WordingCaptured { content: text(tag) }, ENGINE)
    }
    /// A captured wording (Wording #1).
    pub fn wording(&mut self) -> String {
        let n = self.l.objects().len();
        self.wording_w(&format!("w{n}")).object_id
    }

    /// A fact Phrone proposes (Fact #1).
    pub fn fact_proposed(&mut self) -> String {
        let n = self.l.objects().len();
        self.ok(
            Write::FactRecorded {
                content: text(&format!("f{n}")),
            },
            ENGINE,
        )
        .object_id
    }
    /// A fact the owner adds (Fact #2, Current).
    pub fn fact_current(&mut self) -> String {
        let n = self.l.objects().len();
        self.ok(
            Write::FactRecorded {
                content: text(&format!("f{n}")),
            },
            HUMAN,
        )
        .object_id
    }

    pub fn link_write(t: LinkType, from: &str, to: &str, quote: Option<String>) -> Write {
        Write::LinkProposed {
            link_type: t,
            from: from.into(),
            to: to.into(),
            basis_quote: quote,
        }
    }
    /// A proposed link without a basis quote (Link #1).
    pub fn link(&mut self, t: LinkType, from: &str, to: &str) -> String {
        self.ok(Self::link_write(t, from, to, None), ENGINE)
            .object_id
    }
    /// A proposed link with a basis quote; returns the write (its seq holds the quote).
    pub fn link_quoted(&mut self, t: LinkType, from: &str, to: &str, tag: &str) -> Written {
        self.ok(Self::link_write(t, from, to, Some(secret(tag))), ENGINE)
    }
    pub fn confirm_link(&mut self, id: &str) {
        self.ok(Write::LinkConfirmed { id: id.into() }, HUMAN);
    }
    pub fn reject_link(&mut self, id: &str) {
        self.ok(Write::LinkRejected { id: id.into() }, HUMAN);
    }
    /// A link proposed and confirmed.
    pub fn confirmed_link(&mut self, t: LinkType, from: &str, to: &str) -> String {
        let l = self.link(t, from, to);
        self.confirm_link(&l);
        l
    }
}

/// The parsed stored statement of `seq`.
pub fn statement(l: &Ledger, seq: u64) -> Value {
    let all = l.store().stored().expect("stored");
    let (_, b) = all
        .iter()
        .find(|(n, _)| *n == seq)
        .unwrap_or_else(|| panic!("no stored seq {seq}"));
    serde_json::from_slice(b).expect("stored bytes are JSON")
}

//! specs/C3 §8e (owner answer to Y24): R22, a named partner must already be
//! confirmed. `decision.superseded` is accepted only when `by` is Active or
//! Needs review; `question.merged` only when `into` is Open, Answered or
//! Merged (a chain). Replay (R11) applies the same rule.
//!
//! Not reachable here: Needs review (as in `ledger_y23.rs`, nothing derives
//! Decision #4 in C3), so `by` = Needs review is not tested in the core.

mod common;
mod ledger_common;

use std::path::Path;

use common::{hex, keyed_store, raw, sha256};
use ledger_common::*;
use phrone_core::ledger::{Ledger, LedgerError, Write};
use phrone_core::objects::LinkType;
use serde_json::{Value, json};

fn owner() -> Value {
    json!({"type": "human", "id": "owner-y24"})
}

fn supersede(id: &str, by: &str) -> Write {
    Write::DecisionSuperseded {
        id: id.into(),
        by: by.into(),
    }
}

fn merge(id: &str, into: &str) -> Write {
    Write::QuestionMerged {
        id: id.into(),
        into: into.into(),
    }
}

/// A decision brought to `start` with accepted writes only (R22 holds for
/// the setup itself: a Superseded decision is superseded by an Active one).
fn decision_in(fx: &mut Fx, start: &str) -> String {
    let d = fx.decision();
    match start {
        "Proposed" => {}
        "Active" => {
            fx.confirm_decision(&d);
        }
        "Rejected" => {
            fx.ok(Write::DecisionRejected { id: d.clone() }, HUMAN);
        }
        "Superseded" => {
            fx.confirm_decision(&d);
            let by = fx.active_decision();
            fx.ok(supersede(&d, &by), HUMAN);
        }
        "Reversed" => {
            fx.confirm_decision(&d);
            fx.ok(Write::DecisionReversed { id: d.clone() }, HUMAN);
        }
        "Excluded" => {
            fx.confirm_decision(&d);
            fx.ok(Write::DecisionExcluded { id: d.clone() }, HUMAN);
        }
        "Retracted" => {
            fx.confirm_decision(&d);
            fx.ok(Write::DecisionRetracted { id: d.clone() }, HUMAN);
        }
        "Forgotten" => {
            fx.ok(Write::DecisionForgotten { id: d.clone() }, HUMAN);
        }
        other => panic!("no start state {other}"),
    }
    let want = match start {
        "Reversed" => "Superseded",
        "Excluded" | "Retracted" | "Forgotten" => "Deleted",
        s => s,
    };
    assert_eq!(fx.state(&d), want, "setup: {start}");
    d
}

/// A question brought to `start` with accepted writes only.
fn question_in(fx: &mut Fx, start: &str) -> String {
    match start {
        "Proposed" => fx.question(),
        "Open" => fx.open_question(),
        "Answered" => {
            let q = fx.open_question();
            let d = fx.active_decision();
            fx.confirmed_link(LinkType::Answers, &d, &q);
            assert_eq!(fx.state(&q), "Answered", "setup");
            q
        }
        "Rejected" => {
            let q = fx.question();
            fx.ok(Write::QuestionRejected { id: q.clone() }, HUMAN);
            q
        }
        "Merged" => {
            // A chain of one: merged into an Open question.
            let end = fx.open_question();
            let q = fx.question();
            fx.ok(merge(&q, &end), HUMAN);
            assert_eq!(fx.state(&q), "Merged", "setup");
            q
        }
        other => panic!("no start state {other}"),
    }
}

// ---------------------------------------------------------------------------
// R22, decision.superseded.
// ---------------------------------------------------------------------------

/// R22 first point: `by` Proposed or Superseded (also through Decision #7)
/// is refused; nothing is appended and no state changes (`Fx::refused`).
/// Fails before R22: R19 accepted both.
// covers: Decision#6
#[test]
fn r22_supersede_by_a_proposed_or_superseded_decision_is_refused() {
    for by_state in ["Proposed", "Superseded", "Reversed"] {
        let mut fx = Fx::new();
        let d = fx.active_decision();
        let by = decision_in(&mut fx, by_state);
        let msg = fx.refused(supersede(&d, &by), HUMAN);
        assert!(!msg.is_empty(), "{by_state}: a reason");
        assert_eq!(fx.state(&d), "Active", "{by_state}");
    }
}

/// R22 first point, the states R19 already refused (pin): Rejected and
/// Deleted at every level.
// covers: Decision#6
#[test]
fn r22_supersede_by_a_rejected_or_deleted_decision_stays_refused() {
    for by_state in ["Rejected", "Excluded", "Retracted", "Forgotten"] {
        let mut fx = Fx::new();
        let d = fx.active_decision();
        let by = decision_in(&mut fx, by_state);
        fx.refused(supersede(&d, &by), HUMAN);
        assert_eq!(fx.state(&d), "Active", "{by_state}");
    }
}

/// §8e fourth point (decision 046): forgetting a named partner stays
/// possible; the decision it superseded stays Superseded. The partner is
/// Deleted and its content is gone, also after reopen.
// covers: Decision#6, Decision#8
#[test]
fn r22_forgetting_a_named_partner_stays_possible() {
    let mut fx = Fx::new();
    let d = fx.active_decision();
    let bw = fx.decision_w("y24-partner");
    let b = bw.object_id.clone();
    fx.confirm_decision(&b);
    fx.ok(supersede(&d, &b), HUMAN);
    assert_eq!(fx.content(bw.seq), Some(text("y24-partner")), "control");
    fx.write(Write::DecisionForgotten { id: b.clone() }, HUMAN)
        .unwrap_or_else(|e| panic!("forget of a named partner refused: {e:?}"));
    assert_eq!(fx.state(&d), "Superseded", "d stays superseded");
    assert_eq!(fx.state(&b), "Deleted");
    assert_eq!(fx.content(bw.seq), None, "partner content gone");
    assert!(!fx.in_files(&secret("y24-partner")), "plaintext in files");
    let fx = fx.reopen();
    assert_eq!(fx.state(&d), "Superseded", "after reopen");
    assert_eq!(fx.state(&b), "Deleted", "after reopen");
    assert_eq!(fx.content(bw.seq), None, "after reopen");
}

/// R22 first point: `by` Active is accepted (pin). The partner stays Active
/// and the stored body names it.
// covers: Decision#6
#[test]
fn r22_supersede_by_an_active_decision_is_accepted() {
    let mut fx = Fx::new();
    let d = fx.active_decision();
    let by = fx.active_decision();
    let before = fx.count();
    let w = fx
        .write(supersede(&d, &by), HUMAN)
        .unwrap_or_else(|e| panic!("refused: {e:?}"));
    assert_eq!(w.object_id, d);
    assert_eq!(fx.count(), before + 1, "one event");
    assert_eq!(fx.state(&d), "Superseded");
    assert_eq!(fx.state(&by), "Active", "the partner is untouched");
    let st = statement(&fx.l, w.seq);
    assert_eq!(st["predicate"]["body"]["by"], json!(by));
    let objs = fx.l.objects();
    let fx = fx.reopen();
    assert_eq!(fx.l.objects(), objs, "replays");
}

// ---------------------------------------------------------------------------
// R22, question.merged.
// ---------------------------------------------------------------------------

/// R22 second point: `into` Proposed is refused. Fails before R22: R19
/// accepted it.
// covers: Question#3
#[test]
fn r22_merge_into_a_proposed_question_is_refused() {
    let mut fx = Fx::new();
    let q = fx.question();
    let into = fx.question();
    let msg = fx.refused(merge(&q, &into), HUMAN);
    assert!(!msg.is_empty(), "a reason");
    assert_eq!(fx.state(&q), "Proposed");
    assert_eq!(fx.state(&into), "Proposed");
}

/// R22 second point, kept from R19 (pin): `into` Rejected is refused.
// covers: Question#3
#[test]
fn r22_merge_into_a_rejected_question_stays_refused() {
    let mut fx = Fx::new();
    let q = fx.question();
    let into = question_in(&mut fx, "Rejected");
    fx.refused(merge(&q, &into), HUMAN);
    assert_eq!(fx.state(&q), "Proposed");
}

/// R22 second point: `into` Open or Answered is accepted (pin).
// covers: Question#3
#[test]
fn r22_merge_into_an_open_or_answered_question_is_accepted() {
    for into_state in ["Open", "Answered"] {
        let mut fx = Fx::new();
        let into = question_in(&mut fx, into_state);
        let q = fx.question();
        fx.write(merge(&q, &into), HUMAN)
            .unwrap_or_else(|e| panic!("{into_state}: refused: {e:?}"));
        assert_eq!(fx.state(&q), "Merged", "{into_state}");
        assert_eq!(fx.state(&into), into_state, "{into_state}: partner kept");
    }
}

/// R22 second point: `into` Merged, whose chain ends at an Open question, is
/// accepted (pin); also a chain of two, and the chain replays.
// covers: Question#3
#[test]
fn r22_merge_into_a_merged_question_whose_chain_ends_open_is_accepted() {
    let mut fx = Fx::new();
    let end = fx.open_question();
    let a = fx.question();
    fx.ok(merge(&a, &end), HUMAN);
    let b = fx.question();
    fx.write(merge(&b, &a), HUMAN)
        .unwrap_or_else(|e| panic!("chain of one: refused: {e:?}"));
    let c = fx.question();
    fx.write(merge(&c, &b), HUMAN)
        .unwrap_or_else(|e| panic!("chain of two: refused: {e:?}"));
    for x in [&a, &b, &c] {
        assert_eq!(fx.state(x), "Merged");
    }
    assert_eq!(fx.state(&end), "Open");
    let objs = fx.l.objects();
    let fx = fx.reopen();
    assert_eq!(fx.l.objects(), objs, "the chain replays");
}

// ---------------------------------------------------------------------------
// The review's two-step scenario (Y24): name a partner, then reject it.
// ---------------------------------------------------------------------------

/// Step one of the scenario is refused: a Proposed decision cannot be named
/// as `by`, so it is never a partner and can still be rejected on its own.
/// Fails before R22.
// covers: Decision#6, Decision#3
#[test]
fn r22_two_step_decision_a_proposed_partner_cannot_be_named() {
    let mut fx = Fx::new();
    let d = fx.active_decision();
    let p = fx.decision();
    fx.refused(supersede(&d, &p), HUMAN);
    assert_eq!(fx.state(&d), "Active", "d is not superseded");
    // Step two of the old scenario now rejects a decision that names no one
    // and is named by no one; d stays Active, never superseded by a
    // rejected decision.
    fx.ok(Write::DecisionRejected { id: p.clone() }, HUMAN);
    assert_eq!(fx.state(&d), "Active");
    assert!(fx.l.evidence().contains(&d), "d is still evidence");
}

/// Step two of the scenario is refused once the partner is eligible: an
/// Active partner cannot be rejected (Decision #3 starts only from Proposed).
/// Pin.
// covers: Decision#6, Decision#3
#[test]
fn r22_two_step_decision_a_named_partner_cannot_be_rejected() {
    let mut fx = Fx::new();
    let d = fx.active_decision();
    let by = fx.active_decision();
    fx.ok(supersede(&d, &by), HUMAN);
    fx.refused(Write::DecisionRejected { id: by.clone() }, HUMAN);
    assert_eq!(fx.state(&by), "Active");
    assert_eq!(fx.state(&d), "Superseded");
    let mut fx = fx.reopen();
    fx.refused(Write::DecisionRejected { id: by }, HUMAN);
}

/// Step one for questions is refused: a Proposed question cannot be named as
/// `into`, also not at the end of a would-be chain. Fails before R22.
// covers: Question#3, Question#4
#[test]
fn r22_two_step_question_a_proposed_partner_cannot_be_named() {
    let mut fx = Fx::new();
    let q = fx.question();
    let p = fx.question();
    fx.refused(merge(&q, &p), HUMAN);
    assert_eq!(fx.state(&q), "Proposed");
    // The old scenario's step two rejects a question no merge points to.
    fx.ok(Write::QuestionRejected { id: p }, HUMAN);
    assert_eq!(
        fx.state(&q),
        "Proposed",
        "q is not merged into a rejected one"
    );
    // The chain form of the scenario: r Proposed, then s into r, then t into
    // s. The first link of that chain is refused.
    let r = fx.question();
    let s = fx.question();
    fx.refused(merge(&s, &r), HUMAN);
}

/// Step two for questions is refused once the partner is eligible: neither
/// an Open (or Answered) `into` nor a Merged question in the chain can be
/// rejected (Question #4 starts only from Proposed). Pin.
// covers: Question#3, Question#4
#[test]
fn r22_two_step_question_a_named_partner_cannot_be_rejected() {
    for end_state in ["Open", "Answered"] {
        let mut fx = Fx::new();
        let end = question_in(&mut fx, end_state);
        let m = fx.question();
        fx.ok(merge(&m, &end), HUMAN);
        let n = fx.question();
        fx.ok(merge(&n, &m), HUMAN);
        for x in [&end, &m] {
            fx.refused(Write::QuestionRejected { id: x.clone() }, HUMAN);
        }
        assert_eq!(fx.state(&end), end_state, "{end_state}");
        assert_eq!(fx.state(&m), "Merged", "{end_state}");
        assert_eq!(fx.state(&n), "Merged", "{end_state}");
        let mut fx = fx.reopen();
        fx.refused(Write::QuestionRejected { id: end }, HUMAN);
    }
}

// ---------------------------------------------------------------------------
// R22 with R11: replay applies the same rule.
// ---------------------------------------------------------------------------

fn rows(path: &Path) -> i64 {
    raw(path)
        .query_row("SELECT COUNT(*) FROM events", [], |r| r.get(0))
        .expect("count")
}

fn close(fx: Fx) -> (tempfile::TempDir, std::path::PathBuf) {
    let (r, dir, path, _) = fx.try_reopen();
    drop(r.expect("the log replays before it is touched"));
    (dir, path)
}

/// Append a crafted, chain-valid statement (as in `ledger_y23.rs`).
fn craft(path: &Path, kind: &str, body: Value) -> u64 {
    let conn = raw(path);
    let (last_seq, last_bytes): (i64, Vec<u8>) = conn
        .query_row(
            "SELECT seq, bytes FROM events ORDER BY seq DESC LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .expect("last row");
    let mut st: Value = serde_json::from_slice(&last_bytes).expect("json");
    let h = &mut st["predicate"]["header"];
    h["event_id"] = json!("evt_y24");
    h["kind"] = json!(kind);
    h["provenance"] = json!(HUMAN);
    h["actor"] = owner();
    h["prev"] = json!(hex(&sha256(&last_bytes)));
    h["payload_key_id"] = Value::Null;
    st["predicate"]["body"] = body;
    st["subject"][0]["name"] = json!("evt_y24");
    let digest = hex(&sha256(&phrone_core::jcs::canonical(&st["predicate"])));
    st["subject"][0]["digest"]["sha256"] = Value::String(digest);
    let bytes = phrone_core::jcs::canonical(&st);
    let seq = last_seq + 1;
    conn.execute(
        "INSERT INTO events (seq, event_id, bytes, hash) VALUES (?1, ?2, ?3, ?4)",
        rusqlite::params![seq, "evt_y24", bytes, sha256(&bytes).to_vec()],
    )
    .expect("insert crafted");
    u64::try_from(seq).expect("seq")
}

/// R22 with R11: a stored `decision.superseded` whose `by` is Proposed is
/// refused on `open`, naming the event; nothing is appended. Control: the
/// same craft naming an Active decision replays and gives Superseded.
/// The refused half fails before R22.
// covers: Decision#6
#[test]
fn r22_r11_supersede_by_proposed_is_refused_on_replay() {
    for partner_active in [true, false] {
        let mut fx = Fx::new();
        let d = fx.active_decision();
        let by = if partner_active {
            fx.active_decision()
        } else {
            fx.decision()
        };
        let (_dir, path) = close(fx);
        let body = json!({"object_id": d, "transition": 6, "by": by});
        let seq = craft(&path, "decision.superseded", body);
        let before = rows(&path);
        assert!(
            keyed_store(&path, "v").verify().is_ok(),
            "crafted log is chain-valid"
        );
        match (partner_active, Ledger::open(keyed_store(&path, "z"))) {
            (true, Ok(l)) => {
                assert_eq!(l.object(&d).expect("d").state, "Superseded", "control");
                assert_eq!(l.object(&by).expect("by").state, "Active", "control");
            }
            (true, Err(e)) => panic!("control: an Active partner was refused: {e:?}"),
            (false, Err(LedgerError::Replay { seq: s, reason })) => {
                assert_eq!(s, seq, "names the supersede ({reason})");
            }
            (false, Err(e)) => panic!("expected LedgerError::Replay, got {e:?}"),
            (false, Ok(_)) => {
                panic!("a supersede by a Proposed decision was replayed as trusted")
            }
        }
        if !partner_active {
            assert_eq!(rows(&path), before, "nothing appended");
        }
    }
}

/// R22 with R11: a stored `decision.superseded` whose `by` is Superseded is
/// refused on `open` too. Fails before R22.
// covers: Decision#6
#[test]
fn r22_r11_supersede_by_superseded_is_refused_on_replay() {
    let mut fx = Fx::new();
    let d = fx.active_decision();
    let by = decision_in(&mut fx, "Reversed");
    let (_dir, path) = close(fx);
    let body = json!({"object_id": d, "transition": 6, "by": by});
    let seq = craft(&path, "decision.superseded", body);
    let before = rows(&path);
    match Ledger::open(keyed_store(&path, "z")) {
        Err(LedgerError::Replay { seq: s, reason }) => {
            assert_eq!(s, seq, "names the supersede ({reason})");
        }
        Err(e) => panic!("expected LedgerError::Replay, got {e:?}"),
        Ok(_) => panic!("a supersede by a Superseded decision was replayed as trusted"),
    }
    assert_eq!(rows(&path), before, "nothing appended");
}

/// R22 with R11: a stored `question.merged` into a Proposed question is
/// refused on `open`, naming the event; nothing is appended. Control: the
/// same craft into an Open question replays and gives Merged. The refused
/// half fails before R22.
// covers: Question#3
#[test]
fn r22_r11_merge_into_proposed_is_refused_on_replay() {
    for partner_open in [true, false] {
        let mut fx = Fx::new();
        let q = fx.question();
        let into = if partner_open {
            fx.open_question()
        } else {
            fx.question()
        };
        let (_dir, path) = close(fx);
        let body = json!({"object_id": q, "transition": 3, "into": into});
        let seq = craft(&path, "question.merged", body);
        let before = rows(&path);
        match (partner_open, Ledger::open(keyed_store(&path, "z"))) {
            (true, Ok(l)) => {
                assert_eq!(l.object(&q).expect("q").state, "Merged", "control");
            }
            (true, Err(e)) => panic!("control: an Open partner was refused: {e:?}"),
            (false, Err(LedgerError::Replay { seq: s, reason })) => {
                assert_eq!(s, seq, "names the merge ({reason})");
            }
            (false, Err(e)) => panic!("expected LedgerError::Replay, got {e:?}"),
            (false, Ok(_)) => panic!("a merge into a Proposed question was replayed as trusted"),
        }
        if !partner_open {
            assert_eq!(rows(&path), before, "nothing appended");
        }
    }
}

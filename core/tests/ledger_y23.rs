//! specs/C3 §8d (owner answers to Y23, decision 046):
//! R18 (forget reaches every decision state), R19 (named partners are live;
//! merges never close a cycle), R20 (no recall for a rejected or merged
//! question). R18m (the two new machine rows) is checked by
//! `ledger_tables.rs` against `tests/models/mod.rs`.
//!
//! Not reachable here: Needs review. In C3 nothing derives Decision #4 and
//! `decision.reconfirmed` is refused ([Y22.2]), so the core cannot be put in
//! Needs review; forget from Needs review is a table row only (R18m).

mod common;
mod ledger_common;

use std::path::Path;

use common::{hex, keyed_store, raw, sha256};
use ledger_common::*;
use phrone_core::ledger::{Ledger, LedgerError, Write};
use phrone_core::objects::LinkType;
use serde_json::{Value, json};

/// The owner's actor for forgets, distinct from `common::actor()`.
fn owner() -> Value {
    json!({"type": "human", "id": "owner-forgets-y23"})
}

fn forget(id: &str) -> Write {
    Write::DecisionForgotten { id: id.into() }
}
fn exclude(id: &str) -> Write {
    Write::DecisionExcluded { id: id.into() }
}
fn retract(id: &str) -> Write {
    Write::DecisionRetracted { id: id.into() }
}

/// A decision with content `tag`, brought to `start`; returns (id, seq of
/// its content event).
fn decision_in(fx: &mut Fx, start: &str, tag: &str) -> (String, u64) {
    let w = fx.decision_w(tag);
    let d = w.object_id.clone();
    match start {
        "Proposed" => {}
        "Rejected" => {
            fx.ok(Write::DecisionRejected { id: d.clone() }, HUMAN);
        }
        "Active" => {
            fx.confirm_decision(&d);
        }
        "Superseded" => {
            fx.confirm_decision(&d);
            // R22: the partner must be Active (or Needs review).
            let by = fx.active_decision();
            fx.ok(Write::DecisionSuperseded { id: d.clone(), by }, HUMAN);
        }
        "Excluded" => {
            fx.confirm_decision(&d);
            fx.ok(exclude(&d), HUMAN);
        }
        "Retracted" => {
            fx.confirm_decision(&d);
            fx.ok(retract(&d), HUMAN);
        }
        "Forgotten" => {
            fx.confirm_decision(&d);
            fx.ok(forget(&d), HUMAN);
        }
        other => panic!("no start state {other}"),
    }
    let want = match start {
        "Excluded" | "Retracted" | "Forgotten" => "Deleted",
        s => s,
    };
    assert_eq!(fx.state(&d), want, "setup: {start}");
    (d, w.seq)
}

// ---------------------------------------------------------------------------
// R18: forget from every decision state.
// ---------------------------------------------------------------------------

/// R18 first point: `decision.forgotten` is accepted from Proposed, Rejected,
/// Active and Superseded; the decision becomes Deleted and its content is
/// gone (R2), also after replay.
// covers: Decision#8
#[test]
fn r18_forget_from_every_live_state_gives_deleted_and_destroys_content() {
    for start in ["Proposed", "Rejected", "Active", "Superseded"] {
        let mut fx = Fx::new();
        let tag = format!("y23-forget-{start}");
        let (d, seq) = decision_in(&mut fx, start, &tag);
        assert_eq!(fx.content(seq), Some(text(&tag)), "{start}: control");
        let w = fx
            .write(forget(&d), HUMAN)
            .unwrap_or_else(|e| panic!("{start}: forget refused: {e:?}"));
        assert_eq!(w.object_id, d);
        let st = statement(&fx.l, w.seq);
        assert_eq!(
            st["predicate"]["header"]["kind"],
            json!("decision.forgotten")
        );
        assert_eq!(st["predicate"]["body"]["transition"], json!(8), "{start}");
        assert_eq!(fx.state(&d), "Deleted", "{start}");
        assert!(!fx.view(&d).in_use, "{start}");
        assert_eq!(fx.content(seq), None, "{start}: content forgotten");
        assert!(!fx.in_files(&secret(&tag)), "{start}: plaintext in files");
        assert!(!fx.l.evidence().contains(&d), "{start}: not evidence");
        let fx = fx.reopen();
        assert_eq!(fx.state(&d), "Deleted", "{start}: after replay");
        assert_eq!(fx.content(seq), None, "{start}: after replay");
    }
}

/// R18: a forget from Proposed or Rejected applies Link #5 and the [Y22.5]
/// reading as any forget does: Confirmed → Content gone, Proposed and
/// Rejected links keep their state; every quote is forgotten.
// covers: Decision#8, Link#5
#[test]
fn r18_forget_from_proposed_or_rejected_reaches_its_links() {
    for start in ["Proposed", "Rejected"] {
        let mut fx = Fx::new();
        let q = fx.open_question();
        let f = fx.fact_current();
        let (d, _) = decision_in(&mut fx, "Proposed", &format!("y23-pl-{start}"));
        let conf = fx.link_quoted(LinkType::Follows, &f, &d, "y23-pl-conf");
        fx.confirm_link(&conf.object_id);
        let prop = fx.link_quoted(LinkType::Raises, &d, &q, "y23-pl-prop");
        let rej = fx.link_quoted(LinkType::Follows, &d, &f, "y23-pl-rej");
        fx.reject_link(&rej.object_id);
        if start == "Rejected" {
            fx.ok(Write::DecisionRejected { id: d.clone() }, HUMAN);
        }
        fx.ok(forget(&d), HUMAN);
        assert_eq!(fx.state(&d), "Deleted", "{start}");
        assert_eq!(fx.state(&conf.object_id), "ContentGone", "{start}");
        assert_eq!(fx.state(&prop.object_id), "Proposed", "{start}");
        assert_eq!(fx.state(&rej.object_id), "Rejected", "{start}");
        for (l, tag) in [
            (&conf, "y23-pl-conf"),
            (&prop, "y23-pl-prop"),
            (&rej, "y23-pl-rej"),
        ] {
            assert_eq!(fx.content(l.seq), None, "{start}: {tag}");
            assert!(!fx.in_files(&secret(tag)), "{start}: {tag} in files");
        }
    }
}

/// R18 second and fifth points: a forget after an exclude or a retract is
/// accepted; the state stays Deleted, the content is gone, Confirmed and
/// History links go to Content gone, every link quote is forgotten, and
/// Proposed and Rejected links keep their state.
// covers: Decision#8, Link#5
#[test]
fn r18_forget_after_exclude_or_retract() {
    for level in ["Excluded", "Retracted"] {
        for via_superseded in [false, true] {
            let what = format!("{level} (via Superseded: {via_superseded})");
            let mut fx = Fx::new();
            let q = fx.open_question();
            let f = fx.fact_current();
            let dw = fx.decision_w("y23-xr-d");
            let d = dw.object_id.clone();
            fx.confirm_decision(&d);
            let ans = fx.link_quoted(LinkType::Answers, &d, &q, "y23-xr-ans");
            fx.confirm_link(&ans.object_id);
            let fol = fx.link_quoted(LinkType::Follows, &f, &d, "y23-xr-fol");
            fx.confirm_link(&fol.object_id);
            let prop = fx.link_quoted(LinkType::Raises, &d, &q, "y23-xr-prop");
            let rej = fx.link_quoted(LinkType::Follows, &d, &f, "y23-xr-rej");
            fx.reject_link(&rej.object_id);
            let linked_state = if via_superseded {
                // R22: the partner must be Active.
                let by = fx.active_decision();
                fx.ok(Write::DecisionSuperseded { id: d.clone(), by }, HUMAN);
                "History"
            } else {
                "Confirmed"
            };
            fx.ok(
                if level == "Excluded" {
                    exclude(&d)
                } else {
                    retract(&d)
                },
                HUMAN,
            );
            assert_eq!(fx.state(&d), "Deleted", "{what}: setup");
            // Control: exclude and retract keep links and content ([Y22.5]).
            assert_eq!(fx.state(&ans.object_id), linked_state, "{what}: control");
            assert!(fx.content(dw.seq).is_some(), "{what}: control content");
            assert!(fx.content(ans.seq).is_some(), "{what}: control quote");

            let w = fx
                .write(forget(&d), HUMAN)
                .unwrap_or_else(|e| panic!("{what}: forget refused: {e:?}"));
            assert_eq!(w.object_id, d);
            assert_eq!(fx.state(&d), "Deleted", "{what}: stays Deleted");
            assert_eq!(fx.content(dw.seq), None, "{what}: content gone");
            assert!(!fx.in_files(&secret("y23-xr-d")), "{what}");
            for l in [&ans, &fol] {
                assert_eq!(fx.state(&l.object_id), "ContentGone", "{what}");
            }
            assert_eq!(fx.state(&prop.object_id), "Proposed", "{what}");
            assert_eq!(fx.state(&rej.object_id), "Rejected", "{what}");
            for (l, tag) in [
                (&ans, "y23-xr-ans"),
                (&fol, "y23-xr-fol"),
                (&prop, "y23-xr-prop"),
                (&rej, "y23-xr-rej"),
            ] {
                assert_eq!(fx.content(l.seq), None, "{what}: quote {tag}");
                assert!(!fx.in_files(&secret(tag)), "{what}: {tag} in files");
            }
            // Replay gives the same state.
            let objs = fx.l.objects();
            let digest = fx.l.state_digest();
            let fx = fx.reopen();
            assert_eq!(fx.l.objects(), objs, "{what}: replay");
            assert_eq!(fx.l.state_digest(), digest, "{what}: replay digest");
            assert_eq!(fx.content(dw.seq), None, "{what}: after replay");
        }
    }
}

/// R18 third point: a decision is forgotten once. A second forget is
/// refused, and so is every step after a forget.
// covers: Decision#8
#[test]
fn r18_a_decision_is_forgotten_once() {
    for start in [
        "Proposed",
        "Rejected",
        "Active",
        "Superseded",
        "Excluded",
        "Retracted",
    ] {
        let mut fx = Fx::new();
        let (d, _) = decision_in(&mut fx, start, &format!("y23-once-{start}"));
        fx.ok(forget(&d), HUMAN);
        fx.refused(forget(&d), HUMAN);
        fx.refused(exclude(&d), HUMAN);
        fx.refused(retract(&d), HUMAN);
        fx.refused(Write::DecisionConfirmed { id: d.clone() }, HUMAN);
        fx.refused(Write::DecisionReversed { id: d.clone() }, HUMAN);
        // A forget after a forget-then-anything is refused too.
        fx.refused(forget(&d), HUMAN);
        assert_eq!(fx.state(&d), "Deleted", "{start}");
        // Also after replay.
        let mut fx = fx.reopen();
        fx.refused(forget(&d), HUMAN);
    }
}

/// R18 fourth point: exclude and retract keep their paths (Active, Needs
/// review, Superseded only); they are refused from Proposed, Rejected and
/// Deleted (any level).
// covers: Decision#8
#[test]
fn r18_exclude_and_retract_refused_from_proposed_rejected_and_deleted() {
    for start in ["Proposed", "Rejected", "Excluded", "Retracted", "Forgotten"] {
        let mut fx = Fx::new();
        let (d, seq) = decision_in(&mut fx, start, &format!("y23-xr-{start}"));
        let before = fx.content(seq);
        fx.refused(exclude(&d), HUMAN);
        fx.refused(retract(&d), HUMAN);
        assert_eq!(fx.content(seq), before, "{start}: content unchanged");
    }
    // Controls: accepted from Active and Superseded.
    for start in ["Active", "Superseded"] {
        for x in [true, false] {
            let mut fx = Fx::new();
            let (d, _) = decision_in(&mut fx, start, "y23-xr-ok");
            fx.ok(if x { exclude(&d) } else { retract(&d) }, HUMAN);
            assert_eq!(fx.state(&d), "Deleted");
        }
    }
}

/// R18 sixth point: the human gate (R4) is unchanged; a forget from the new
/// start states needs `human_explicit`.
// covers: Decision#8, I5
#[test]
fn r18_forget_needs_human_explicit_from_every_start() {
    for start in ["Proposed", "Rejected", "Excluded", "Retracted"] {
        for bad in [ENGINE, MINED, AUTO, "human_observed", "platform"] {
            let mut fx = Fx::new();
            let (d, seq) = decision_in(&mut fx, start, "y23-gate");
            let msg = fx.refused(forget(&d), bad);
            assert!(!msg.is_empty(), "{start} with {bad}: a reason");
            assert!(fx.content(seq).is_some(), "{start} with {bad}: content");
        }
        let mut fx = Fx::new();
        let (d, _) = decision_in(&mut fx, start, "y23-gate");
        fx.ok(forget(&d), HUMAN);
    }
}

// ---------------------------------------------------------------------------
// R18 with R2b: the follow-up writes of these forgets are the owner's.
// ---------------------------------------------------------------------------

/// Every `content.forgotten` stored after `from_seq`: (subject, actor, provenance).
fn forgets_after(fx: &Fx, from_seq: u64) -> Vec<(String, Value, String)> {
    fx.l.store()
        .stored()
        .expect("stored")
        .into_iter()
        .filter(|(s, _)| *s > from_seq)
        .map(|(s, _)| statement(&fx.l, s))
        .filter(|v| v["predicate"]["header"]["kind"] == json!("content.forgotten"))
        .map(|v| {
            let h = &v["predicate"]["header"];
            (
                v["predicate"]["body"]["subject"]
                    .as_str()
                    .unwrap_or("")
                    .to_string(),
                h["actor"].clone(),
                h["provenance"].as_str().unwrap_or("").to_string(),
            )
        })
        .collect()
}

/// R2b on a forget from Proposed, from Rejected and after an exclude or a
/// retract: the decision's own key and every link quote, each forgotten as
/// the owner's.
// covers: Decision#8
#[test]
fn r18_r2b_follow_ups_are_the_owners_from_every_start() {
    for start in ["Proposed", "Rejected", "Excluded", "Retracted"] {
        let mut fx = Fx::new();
        let q = fx.open_question();
        let f = fx.fact_current();
        let (d, _) = decision_in(&mut fx, "Proposed", "y23-r2b");
        let a = fx.link_quoted(LinkType::Follows, &f, &d, "y23-r2b-a");
        fx.confirm_link(&a.object_id);
        let p = fx.link_quoted(LinkType::Raises, &d, &q, "y23-r2b-p");
        match start {
            "Rejected" => {
                fx.ok(Write::DecisionRejected { id: d.clone() }, HUMAN);
            }
            "Excluded" => {
                fx.confirm_decision(&d);
                fx.ok(exclude(&d), HUMAN);
            }
            "Retracted" => {
                fx.confirm_decision(&d);
                fx.ok(retract(&d), HUMAN);
            }
            _ => {}
        }
        let w =
            fx.l.write(forget(&d), owner(), HUMAN)
                .unwrap_or_else(|e| panic!("{start}: forget refused: {e:?}"));
        let got = forgets_after(&fx, w.seq);
        for s in [&d, &a.object_id, &p.object_id] {
            assert!(
                got.iter().any(|(subject, _, _)| subject == s),
                "{start}: no content.forgotten for {s}: {got:?}"
            );
        }
        for (subject, actor, prov) in &got {
            assert_eq!(actor, &owner(), "{start}: actor of the forget of {subject}");
            assert_eq!(
                prov, HUMAN,
                "{start}: provenance of the forget of {subject}"
            );
        }
    }
}

/// R2b: a link proposed later to a decision forgotten from Proposed has its
/// quote forgotten at once, as the owner's forget.
// covers: Decision#8
#[test]
fn r18_r2b_later_link_to_a_decision_forgotten_from_proposed() {
    let mut fx = Fx::new();
    let q = fx.question();
    let (d, _) = decision_in(&mut fx, "Proposed", "y23-late-d");
    fx.l.write(forget(&d), owner(), HUMAN)
        .expect("forget from Proposed");
    let l = fx.ok(
        Fx::link_write(LinkType::Follows, &d, &q, Some(secret("y23-late"))),
        ENGINE,
    );
    assert_eq!(fx.content(l.seq), None, "quote forgotten at once");
    assert!(!fx.in_files(&secret("y23-late")));
    let got = forgets_after(&fx, l.seq);
    assert!(
        got.iter().any(|(s, _, _)| s == &l.object_id),
        "no content.forgotten for the late link: {got:?}"
    );
    for (subject, actor, prov) in &got {
        assert_eq!(actor, &owner(), "actor of the forget of {subject}");
        assert_eq!(prov, HUMAN);
    }
}

// ---------------------------------------------------------------------------
// R18 with R9b (crash recovery) and R11 (replay).
// ---------------------------------------------------------------------------

fn rows(path: &Path) -> i64 {
    raw(path)
        .query_row("SELECT COUNT(*) FROM events", [], |r| r.get(0))
        .expect("count")
}

/// Close the ledger of `fx`, keeping its files; returns (dir, db path).
fn close(fx: Fx) -> (tempfile::TempDir, std::path::PathBuf) {
    let (r, dir, path, _) = fx.try_reopen();
    drop(r.expect("the log replays before it is touched"));
    (dir, path)
}

/// Append a crafted, chain-valid statement (as in `ledger_review.rs`).
fn craft_as(
    path: &Path,
    event_id: &str,
    kind: &str,
    provenance: &str,
    actor: Value,
    body: Value,
) -> u64 {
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
    h["event_id"] = json!(event_id);
    h["kind"] = json!(kind);
    h["provenance"] = json!(provenance);
    h["actor"] = actor;
    h["prev"] = json!(hex(&sha256(&last_bytes)));
    h["payload_key_id"] = Value::Null;
    st["predicate"]["body"] = body;
    st["subject"][0]["name"] = json!(event_id);
    let digest = hex(&sha256(&phrone_core::jcs::canonical(&st["predicate"])));
    st["subject"][0]["digest"]["sha256"] = Value::String(digest);
    let bytes = phrone_core::jcs::canonical(&st);
    let seq = last_seq + 1;
    conn.execute(
        "INSERT INTO events (seq, event_id, bytes, hash) VALUES (?1, ?2, ?3, ?4)",
        rusqlite::params![seq, event_id, bytes, sha256(&bytes).to_vec()],
    )
    .expect("insert crafted");
    u64::try_from(seq).expect("seq")
}

/// The log before the forget: (fixture, decision id, seq of its content).
fn r9b_setup(start: &str) -> (Fx, String, u64) {
    let mut fx = Fx::new();
    let q = fx.open_question();
    let f = fx.fact_current();
    let (d, seq) = decision_in(&mut fx, start, "y23-r9b");
    fx.link(LinkType::Follows, &f, &q);
    (fx, d, seq)
}

/// R9b on the new paths: a `decision.forgotten` from Proposed, from Rejected
/// and after an exclude or a retract, stored without its `content.forgotten`,
/// is finished by `open` with the forget's actor and provenance; the state
/// and digest equal the normal path, and a second open appends nothing.
// covers: Decision#8
#[test]
fn r18_r9b_crash_recovery_on_the_new_forget_paths() {
    for start in ["Proposed", "Rejected", "Excluded", "Retracted"] {
        // Normal path.
        let (mut normal, d, _) = r9b_setup(start);
        let fw = normal
            .l
            .write(forget(&d), owner(), HUMAN)
            .unwrap_or_else(|e| panic!("{start}: forget refused: {e:?}"));
        let forget_st = statement(&normal.l, fw.seq);
        let want_objects = normal.l.objects();
        let want_digest = normal.l.state_digest();

        // Crash path: the forget event alone, key still live.
        let (crash, d2, content_seq) = r9b_setup(start);
        assert_eq!(d2, d, "{start}: deterministic ids");
        let (_dir, path) = close(crash);
        let body = forget_st["predicate"]["body"].clone();
        let forget_seq = craft_as(&path, "evt_x1", "decision.forgotten", HUMAN, owner(), body);
        let before = rows(&path);
        assert!(
            keyed_store(&path, "c1")
                .content(content_seq)
                .expect("content")
                .is_some(),
            "{start}: control, key live before open"
        );
        let l = Ledger::open(keyed_store(&path, "c2"))
            .unwrap_or_else(|e| panic!("{start}: recovery open failed: {e:?}"));
        assert_eq!(
            l.store().content(content_seq).expect("content"),
            None,
            "{start}: key destroyed"
        );
        let after = rows(&path);
        assert_eq!(after, before + 1, "{start}: exactly one recovery write");
        let rec = common::statement(&raw(&path), after);
        let h = &rec["predicate"]["header"];
        assert_eq!(h["kind"], json!("content.forgotten"), "{start}");
        assert_eq!(rec["predicate"]["body"]["subject"], json!(d), "{start}");
        assert_eq!(h["actor"], owner(), "{start}: R2b actor");
        assert_eq!(h["provenance"], json!(HUMAN), "{start}");
        assert!(u64::try_from(after).expect("seq") > forget_seq);
        assert_eq!(l.objects(), want_objects, "{start}: same objects");
        assert_eq!(l.state_digest(), want_digest, "{start}: same digest");
        drop(l);
        let l = Ledger::open(keyed_store(&path, "c3")).expect("second open");
        assert_eq!(rows(&path), after, "{start}: second open appended");
        assert_eq!(l.objects(), want_objects);
        assert_eq!(l.state_digest(), want_digest);
    }
}

/// R9: incremental state equals the state after reopening, with forgets from
/// every start state in one log.
#[test]
fn r18_replay_equals_incremental() {
    let mut fx = Fx::new();
    let q = fx.open_question();
    let mut ids = Vec::new();
    for start in [
        "Proposed",
        "Rejected",
        "Active",
        "Superseded",
        "Excluded",
        "Retracted",
    ] {
        let (d, seq) = decision_in(&mut fx, start, &format!("y23-replay-{start}"));
        let l = fx.link_quoted(LinkType::Raises, &d, &q, &format!("y23-rq-{start}"));
        fx.confirm_link(&l.object_id);
        ids.push((d, seq, l));
    }
    for (d, _, _) in &ids {
        fx.ok(forget(d), HUMAN);
    }
    let objs = fx.l.objects();
    let digest = fx.l.state_digest();
    let evidence = fx.l.evidence();
    let fx = fx.reopen();
    assert_eq!(fx.l.objects(), objs);
    assert_eq!(fx.l.state_digest(), digest);
    assert_eq!(fx.l.evidence(), evidence);
    for (d, seq, l) in &ids {
        assert_eq!(fx.state(d), "Deleted");
        assert_eq!(fx.content(*seq), None, "{d}");
        assert_eq!(fx.state(&l.object_id), "ContentGone", "{d}");
        assert_eq!(fx.content(l.seq), None, "{d}");
    }
}

/// R18 last point with R11: a stored forget of an already forgotten decision
/// is refused on replay, naming the event; nothing is appended.
#[test]
fn r18_r11_second_forget_is_refused_on_replay() {
    for start in ["Proposed", "Rejected", "Active", "Excluded"] {
        let mut fx = Fx::new();
        let (d, _) = decision_in(&mut fx, start, "y23-r11");
        fx.ok(forget(&d), HUMAN);
        fx.question();
        let (_dir, path) = close(fx);
        let body = json!({"object_id": d, "transition": 8});
        let seq = craft_as(&path, "evt_x1", "decision.forgotten", HUMAN, owner(), body);
        let before = rows(&path);
        let store = keyed_store(&path, "z");
        assert!(
            store.verify().is_ok(),
            "{start}: crafted log is chain-valid"
        );
        match Ledger::open(store) {
            Err(LedgerError::Replay { seq: s, reason }) => {
                assert_eq!(s, seq, "{start}: names the second forget ({reason})");
            }
            Err(e) => panic!("{start}: expected LedgerError::Replay, got {e:?}"),
            Ok(_) => panic!("{start}: a second forget was replayed as trusted"),
        }
        assert_eq!(rows(&path), before, "{start}: nothing appended");
    }
}

/// Control for the replay test above: a stored forget from Proposed, from
/// Rejected or after an exclude is accepted on replay (with its follow-up,
/// as the normal path writes it).
#[test]
fn r18_r11_first_forget_from_new_states_replays() {
    for start in ["Proposed", "Rejected", "Excluded", "Retracted"] {
        let mut fx = Fx::new();
        let (d, seq) = decision_in(&mut fx, start, "y23-r11ok");
        fx.ok(forget(&d), HUMAN);
        let (r, _dir, _path, _) = fx.try_reopen();
        let l = r.unwrap_or_else(|e| panic!("{start}: replay failed: {e:?}"));
        assert_eq!(l.object(&d).expect("d").state, "Deleted");
        assert_eq!(l.store().content(seq).expect("content"), None);
    }
}

/// R18 third point with R9 and R11: the "already forgotten" fact is rebuilt
/// by replay. A forget after an exclude, after a retract, or from Proposed;
/// close and reopen with no step in between; a second `decision.forgotten` is
/// then refused and appends nothing.
// covers: Decision#8
#[test]
fn r18_r9_forgotten_once_survives_reopen() {
    for start in ["Excluded", "Retracted", "Proposed"] {
        // Control: after an exclude or retract alone, replay does not mark
        // the decision as forgotten; a forget is still accepted after open.
        if start != "Proposed" {
            let mut fx = Fx::new();
            let (d, seq) = decision_in(&mut fx, start, "y23-once-ctl");
            let mut fx = fx.reopen();
            assert_eq!(fx.state(&d), "Deleted", "{start}: control state");
            assert!(fx.content(seq).is_some(), "{start}: control content");
            fx.write(forget(&d), HUMAN)
                .unwrap_or_else(|e| panic!("{start}: control forget refused: {e:?}"));
            assert_eq!(fx.content(seq), None, "{start}: control forgotten");
        }

        let mut fx = Fx::new();
        let (d, seq) = decision_in(&mut fx, start, "y23-once-replay");
        fx.ok(forget(&d), HUMAN);
        let mut fx = fx.reopen();
        assert_eq!(fx.state(&d), "Deleted", "{start}: after replay");
        assert_eq!(fx.content(seq), None, "{start}: after replay");
        let msg = fx.refused(forget(&d), HUMAN);
        assert!(!msg.is_empty(), "{start}: a reason");
        assert_eq!(fx.state(&d), "Deleted", "{start}");
    }
}

/// R18 with §5 Link #5 and R7/R13: forgetting a Proposed decision that has a
/// confirmed `answers` link to an Open question. The link goes to Content
/// gone and its quote is forgotten; the question is never Answered (the
/// decision was never active), and recall and evidence are not touched.
// covers: Decision#8, Link#5
#[test]
fn r18_forget_proposed_decision_with_confirmed_answers_link() {
    let mut fx = Fx::new();
    let q = fx.open_question();
    let (d, seq) = decision_in(&mut fx, "Proposed", "y23-ans-d");
    let ans = fx.link_quoted(LinkType::Answers, &d, &q, "y23-ans-q");
    fx.confirm_link(&ans.object_id);
    assert_eq!(fx.state(&ans.object_id), "Confirmed", "setup");
    assert_eq!(fx.state(&q), "Open", "not Answered before: d is Proposed");
    assert_eq!(fx.l.recall(&q), None, "no recall before");
    assert!(fx.content(ans.seq).is_some(), "control: quote readable");
    assert!(fx.content(seq).is_some(), "control: content readable");
    let evidence = fx.l.evidence();
    assert!(
        !evidence.contains(&d),
        "a Proposed decision is not evidence"
    );

    fx.ok(forget(&d), HUMAN);
    assert_eq!(fx.state(&d), "Deleted");
    assert_eq!(fx.state(&ans.object_id), "ContentGone");
    assert_eq!(fx.content(ans.seq), None, "quote forgotten");
    assert!(!fx.in_files(&secret("y23-ans-q")), "quote in files");
    assert_eq!(fx.content(seq), None, "content forgotten");
    assert_eq!(fx.state(&q), "Open", "not Answered after");
    assert_eq!(fx.l.recall(&q), None, "no recall after");
    assert_eq!(fx.l.evidence(), evidence, "evidence unchanged");

    let fx = fx.reopen();
    assert_eq!(fx.state(&ans.object_id), "ContentGone", "after replay");
    assert_eq!(fx.state(&q), "Open", "after replay");
    assert_eq!(fx.l.recall(&q), None, "after replay");
    assert_eq!(fx.l.evidence(), evidence, "after replay");
}

// ---------------------------------------------------------------------------
// R19: named partners are live; merges never close a cycle.
// ---------------------------------------------------------------------------

/// R19 first point: `decision.superseded` is refused when `by` is Rejected
/// or Deleted (excluded, retracted or forgotten).
// covers: Decision#6
#[test]
fn r19_supersede_by_a_rejected_or_deleted_decision_is_refused() {
    for by_state in ["Rejected", "Excluded", "Retracted", "Forgotten"] {
        let mut fx = Fx::new();
        let d = fx.active_decision();
        let (by, _) = decision_in(&mut fx, by_state, "y23-by");
        let msg = fx.refused(Write::DecisionSuperseded { id: d.clone(), by }, HUMAN);
        assert!(!msg.is_empty(), "{by_state}: a reason");
        assert_eq!(fx.state(&d), "Active", "{by_state}");
    }
}

/// R19 reading, replaced by R22 (§8e, Y24): only an Active (or Needs
/// review) decision may be named; a Proposed or Superseded one is refused.
// covers: Decision#6
#[test]
fn r19_r22_supersede_by_an_active_decision_only() {
    for by_state in ["Proposed", "Superseded"] {
        let mut fx = Fx::new();
        let d = fx.active_decision();
        let (by, _) = decision_in(&mut fx, by_state, "y23-by-ok");
        fx.refused(Write::DecisionSuperseded { id: d.clone(), by }, HUMAN);
        assert_eq!(fx.state(&d), "Active", "{by_state}");
    }
    let mut fx = Fx::new();
    let d = fx.active_decision();
    let (by, _) = decision_in(&mut fx, "Active", "y23-by-ok");
    fx.write(Write::DecisionSuperseded { id: d.clone(), by }, HUMAN)
        .unwrap_or_else(|e| panic!("Active: refused: {e:?}"));
    assert_eq!(fx.state(&d), "Superseded", "Active");
}

fn merge(id: &str, into: &str) -> Write {
    Write::QuestionMerged {
        id: id.into(),
        into: into.into(),
    }
}

/// R19 second point: `question.merged` is refused when `into` is Rejected.
// covers: Question#3
#[test]
fn r19_merge_into_a_rejected_question_is_refused() {
    let mut fx = Fx::new();
    let q = fx.question();
    let r = fx.question();
    fx.ok(Write::QuestionRejected { id: r.clone() }, HUMAN);
    fx.refused(merge(&q, &r), HUMAN);
    assert_eq!(fx.state(&q), "Proposed");
    // Control: into a confirmed question (R22: Open).
    let live = fx.open_question();
    fx.ok(merge(&q, &live), HUMAN);
    assert_eq!(fx.state(&q), "Merged");
}

/// R8 (kept): a merge into itself is refused.
// covers: Question#3
#[test]
fn r19_merge_into_itself_is_refused() {
    let mut fx = Fx::new();
    let q = fx.question();
    fx.refused(merge(&q, &q), HUMAN);
    assert_eq!(fx.state(&q), "Proposed");
}

/// R19 third point: a merge that would close a cycle is refused (two steps).
///
/// With R22 (§8e "Consequence") the cycle cannot be built through accepted
/// writes, so this test tries it both ways and names the rule that refuses:
/// - both questions Proposed: the first merge of the cycle is refused by R22
///   (`into` Proposed), in either direction;
/// - `b` confirmed so `a` can join it: closing the cycle (`b` into `a`) is
///   refused, first by R3 (Question #3 starts only from Proposed, and `b` is
///   Open); R19's cycle check stays as a guard behind it.
// covers: Question#3
#[test]
fn r19_r22_two_step_cycle_attempt_is_refused_by_r22_and_the_machine() {
    let mut fx = Fx::new();
    let a = fx.question();
    let b = fx.question();
    fx.refused(merge(&a, &b), HUMAN);
    fx.refused(merge(&b, &a), HUMAN);
    fx.ok(Write::QuestionConfirmed { id: b.clone() }, HUMAN);
    fx.ok(merge(&a, &b), HUMAN);
    assert_eq!(fx.state(&a), "Merged");
    fx.refused(merge(&b, &a), HUMAN);
    assert_eq!(fx.state(&b), "Open");
    // Replay keeps the merge partner: the cycle is still refused after open.
    let mut fx = fx.reopen();
    fx.refused(merge(&b, &a), HUMAN);
    // Control: the same merge target from a question that does not close a
    // cycle (a new Proposed `e` into the Merged `a`) is accepted.
    let e = fx.question();
    fx.ok(merge(&e, &a), HUMAN);
    assert_eq!(fx.state(&e), "Merged");
}

/// R19 third point: a three-step cycle is refused too. Under R22 the chain
/// is built end first (`b` into the Open `c`, then `a` into the Merged `b`);
/// closing the cycle (`c` into `a` or into `b`) is refused by R3, since `c`
/// is Open (see the two-step test).
// covers: Question#3
#[test]
fn r19_r22_three_step_cycle_attempt_is_refused_by_the_machine() {
    let mut fx = Fx::new();
    let a = fx.question();
    let b = fx.question();
    let c = fx.open_question();
    fx.ok(merge(&b, &c), HUMAN);
    fx.ok(merge(&a, &b), HUMAN);
    fx.refused(merge(&c, &a), HUMAN);
    fx.refused(merge(&c, &b), HUMAN);
    assert_eq!(fx.state(&c), "Open");
    // Controls: merges that do not close a cycle are accepted: a new
    // question joins the chain at its start, another merges into the chain's
    // end `c` (outside the chain's members).
    let d = fx.question();
    fx.ok(merge(&d, &a), HUMAN);
    let e = fx.question();
    fx.ok(merge(&e, &c), HUMAN);
}

/// R19 third point: merging into a Merged question that does not lead back
/// is allowed (a chain). R22: the chain ends at a confirmed question.
// covers: Question#3
#[test]
fn r19_merge_chain_without_cycle_is_accepted() {
    let mut fx = Fx::new();
    let a = fx.question();
    let b = fx.open_question();
    let c = fx.question();
    fx.ok(merge(&a, &b), HUMAN);
    assert_eq!(fx.state(&a), "Merged");
    fx.ok(merge(&c, &a), HUMAN);
    assert_eq!(fx.state(&c), "Merged");
    let objs = fx.l.objects();
    let fx = fx.reopen();
    assert_eq!(fx.l.objects(), objs, "the chain replays");
}

/// R19 with R11: a stored merge that closes a cycle is refused on replay.
/// Under R22 `b` must be confirmed for `a` to join it, so the crafted
/// `b` into `a` is refused on replay by R3 first (`b` is Open); the cycle
/// check stays as a guard (§8e "Consequence"). Control: the same craft
/// from a Proposed `e` into `a` (no cycle) replays and gives Merged.
#[test]
fn r19_r22_r11_cycle_attempt_is_refused_on_replay_by_the_machine() {
    // The same log, built twice (ids are deterministic).
    let build = || {
        let mut fx = Fx::new();
        let a = fx.question();
        let b = fx.open_question();
        let e = fx.question();
        fx.ok(merge(&a, &b), HUMAN);
        let (dir, path) = close(fx);
        (dir, path, a, b, e)
    };
    {
        // Control: `e` into `a`, no cycle, replays as Merged.
        let (_dir, cpath, a, _, e) = build();
        let body = json!({"object_id": e, "transition": 3, "into": a});
        craft_as(&cpath, "evt_x1", "question.merged", HUMAN, owner(), body);
        let l = Ledger::open(keyed_store(&cpath, "zc"))
            .unwrap_or_else(|err| panic!("control: a merge without a cycle was refused: {err:?}"));
        assert_eq!(l.object(&e).expect("e").state, "Merged", "control");
    }
    let (_dir, path, a, b, _) = build();
    let body = json!({"object_id": b, "transition": 3, "into": a});
    let seq = craft_as(&path, "evt_x1", "question.merged", HUMAN, owner(), body);
    // Control: the crafted body has the shape of a stored merge.
    let stored_merge = {
        let conn = raw(&path);
        (1..i64::try_from(seq).expect("seq"))
            .map(|s| common::statement(&conn, s))
            .find(|v| v["predicate"]["header"]["kind"] == json!("question.merged"))
            .expect("the stored merge")
    };
    let keys: Vec<String> = stored_merge["predicate"]["body"]
        .as_object()
        .expect("body")
        .keys()
        .cloned()
        .collect();
    let mut want = vec![
        "into".to_string(),
        "object_id".to_string(),
        "transition".to_string(),
    ];
    want.sort();
    let mut got = keys.clone();
    got.sort();
    if got != want {
        // The stored body names the partner under another field; the
        // crafted event would then fail for the wrong reason.
        panic!("stored question.merged body has fields {got:?}; update this test's craft");
    }
    match Ledger::open(keyed_store(&path, "z")) {
        Err(LedgerError::Replay { seq: s, reason }) => {
            assert_eq!(s, seq, "names the cyclic merge ({reason})");
        }
        Err(e) => panic!("expected LedgerError::Replay, got {e:?}"),
        Ok(_) => panic!("a cyclic merge was replayed as trusted"),
    }
}

/// R19 with R11: a stored `decision.superseded` whose `by` is Rejected is
/// refused on replay, naming the event; nothing is appended. Control: the
/// same crafted event naming an Active decision (R22; was a Proposed one)
/// replays and gives Superseded, so the craft has the stored shape.
// covers: Decision#6
#[test]
fn r19_r11_supersede_by_rejected_is_refused_on_replay() {
    for partner_rejected in [false, true] {
        let mut fx = Fx::new();
        let d = fx.active_decision();
        let by = fx.decision();
        if partner_rejected {
            fx.ok(Write::DecisionRejected { id: by.clone() }, HUMAN);
        } else {
            fx.confirm_decision(&by);
        }
        let (_dir, path) = close(fx);
        let body = json!({"object_id": d, "transition": 6, "by": by});
        let seq = craft_as(&path, "evt_x1", "decision.superseded", HUMAN, owner(), body);
        let before = rows(&path);
        match (partner_rejected, Ledger::open(keyed_store(&path, "z"))) {
            (false, Ok(l)) => {
                assert_eq!(l.object(&d).expect("d").state, "Superseded", "control");
            }
            (false, Err(e)) => panic!("control: a live partner was refused: {e:?}"),
            (true, Err(LedgerError::Replay { seq: s, reason })) => {
                assert_eq!(s, seq, "names the supersede ({reason})");
            }
            (true, Err(e)) => panic!("expected LedgerError::Replay, got {e:?}"),
            (true, Ok(_)) => panic!("a supersede by a Rejected decision was replayed as trusted"),
        }
        if partner_rejected {
            assert_eq!(rows(&path), before, "nothing appended");
        }
    }
}

/// R19 with R11: a stored `question.merged` into a Rejected question is
/// refused on replay, naming the event; nothing is appended. Control: the
/// same crafted event into an Open question (R22; was a Proposed one)
/// replays and gives Merged.
// covers: Question#3
#[test]
fn r19_r11_merge_into_rejected_is_refused_on_replay() {
    for partner_rejected in [false, true] {
        let mut fx = Fx::new();
        let q = fx.question();
        let into = fx.question();
        if partner_rejected {
            fx.ok(Write::QuestionRejected { id: into.clone() }, HUMAN);
        } else {
            fx.ok(Write::QuestionConfirmed { id: into.clone() }, HUMAN);
        }
        let (_dir, path) = close(fx);
        let body = json!({"object_id": q, "transition": 3, "into": into});
        let seq = craft_as(&path, "evt_x1", "question.merged", HUMAN, owner(), body);
        let before = rows(&path);
        match (partner_rejected, Ledger::open(keyed_store(&path, "z"))) {
            (false, Ok(l)) => {
                assert_eq!(l.object(&q).expect("q").state, "Merged", "control");
            }
            (false, Err(e)) => panic!("control: a live partner was refused: {e:?}"),
            (true, Err(LedgerError::Replay { seq: s, reason })) => {
                assert_eq!(s, seq, "names the merge ({reason})");
            }
            (true, Err(e)) => panic!("expected LedgerError::Replay, got {e:?}"),
            (true, Ok(_)) => panic!("a merge into a Rejected question was replayed as trusted"),
        }
        if partner_rejected {
            assert_eq!(rows(&path), before, "nothing appended");
        }
    }
}

// ---------------------------------------------------------------------------
// R20: no recall for a rejected or merged question.
// ---------------------------------------------------------------------------

/// R20: recall of a Rejected question is `None`, also with a confirmed
/// `answers` link from an active decision; `evidence()` is unchanged.
#[test]
fn r20_rejected_question_has_no_recall() {
    let mut fx = Fx::new();
    let q = fx.question();
    let d = fx.active_decision();
    fx.confirmed_link(LinkType::Answers, &d, &q);
    let evidence = fx.l.evidence();
    assert!(evidence.contains(&d), "control: d is evidence");
    // Positive control. Only a Proposed question can be rejected (Question
    // #4), and a question becomes Answered only from Open (§5), so `q` is
    // Proposed, not Answered, here. R13 defines recall as "the active answer
    // of a question, if any", and `d` is an active decision with a confirmed
    // `answers` link to `q`, so recall gives `d` before the reject.
    assert_eq!(fx.state(&q), "Proposed", "setup");
    assert_eq!(
        fx.l.recall(&q),
        Some(d.clone()),
        "control: recall before the reject"
    );
    fx.ok(Write::QuestionRejected { id: q.clone() }, HUMAN);
    assert_eq!(fx.state(&q), "Rejected");
    assert_eq!(fx.l.recall(&q), None, "a rejected question has no recall");
    assert_eq!(fx.l.evidence(), evidence, "evidence unchanged");
    let fx = fx.reopen();
    assert_eq!(fx.l.recall(&q), None, "after replay");
    assert_eq!(fx.l.evidence(), evidence);
}

/// R20: recall of a Merged question is `None`, also with a confirmed
/// `answers` link from an active decision; `evidence()` is unchanged.
#[test]
fn r20_merged_question_has_no_recall() {
    let mut fx = Fx::new();
    let q = fx.question();
    let target = fx.open_question();
    let d = fx.active_decision();
    fx.confirmed_link(LinkType::Answers, &d, &q);
    let evidence = fx.l.evidence();
    // Positive control, as in the rejected case: only a Proposed question can
    // be merged (Question #3), so `q` is Proposed, not Answered; its active
    // answer is still `d` (R13) until the merge.
    assert_eq!(fx.state(&q), "Proposed", "setup");
    assert_eq!(
        fx.l.recall(&q),
        Some(d.clone()),
        "control: recall before the merge"
    );
    fx.ok(merge(&q, &target), HUMAN);
    assert_eq!(fx.state(&q), "Merged");
    assert_eq!(fx.l.recall(&q), None, "a merged question has no recall");
    assert_eq!(fx.l.evidence(), evidence, "evidence unchanged");
    let fx = fx.reopen();
    assert_eq!(fx.l.recall(&q), None, "after replay");
}

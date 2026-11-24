//! specs/D1 R13 (per-session cap; decisions 040, 051 §3, 052 Q4, T17):
//! after 200 `human_observed` owner turns in a `(host, session_id)`, each
//! further owner turn is stored `over_cap`, never dropped, counted, shown in
//! health, across restarts. Agent and unverified turns do not count.

mod common;

use common::*;
use phrone_core::turnlog::Standing;

fn owner(id: &str, host: &str, session: &str) -> serde_json::Value {
    turn_body(id, host, session, "owner", &format!("{id} text"))
}

#[test]
fn turn_201_is_over_cap_never_dropped() {
    let mut fx = Fx::with_cap(CAP);
    assert_eq!(CAP, 200, "decision 052 Q4");
    let mut c = fx.conn();
    for i in 1..=200 {
        let r = c.stored(&owner(&format!("t{i}"), "cc", "s1"));
        assert_eq!(r["standing"], "human_observed", "turn {i}");
    }
    for i in 201..=205 {
        let r = c.stored(&owner(&format!("t{i}"), "cc", "s1"));
        assert_eq!(r["standing"], "over_cap", "turn {i}");
    }
    c.close();
    let h = fx.health();
    assert_eq!(h.turns.human_observed, 200);
    assert_eq!(h.turns.over_cap, 5);
    assert_eq!(
        h.sessions_at_cap,
        vec![("cc".to_string(), "s1".to_string())]
    );
    let ts = fx.stored_turns();
    assert_eq!(ts.len(), 205, "over-cap turns are stored");
    assert!(
        ts[..200]
            .iter()
            .all(|t| t.standing == Standing::HumanObserved)
    );
    assert!(ts[200..].iter().all(|t| t.standing == Standing::OverCap));
    assert_eq!(ts[204].text, "t205 text");
    let st = statements(&fx.path("turns.db"));
    assert_eq!(st[200]["predicate"]["header"]["provenance"], "platform");
}

#[test]
fn session_reaching_cap_is_shown_at_cap() {
    let fx = Fx::with_cap(3);
    let mut c = fx.conn();
    for i in 1..=2 {
        c.stored(&owner(&format!("t{i}"), "cc", "s1"));
    }
    assert!(fx.health().sessions_at_cap.is_empty(), "below the cap");
    c.stored(&owner("t3", "cc", "s1"));
    // "at or over the cap" (R19).
    assert_eq!(
        fx.health().sessions_at_cap,
        vec![("cc".to_string(), "s1".to_string())]
    );
    c.close();
}

#[test]
fn cap_counts_survive_restart() {
    let mut fx = Fx::with_cap(5);
    let mut c = fx.conn();
    for i in 1..=4 {
        c.stored(&owner(&format!("t{i}"), "cc", "s1"));
    }
    c.close();
    fx.restart();
    let mut c = fx.conn();
    assert_eq!(
        c.stored(&owner("t5", "cc", "s1"))["standing"],
        "human_observed"
    );
    assert_eq!(c.stored(&owner("t6", "cc", "s1"))["standing"], "over_cap");
    c.close();
    fx.restart();
    assert_eq!(fx.health().turns.over_cap, 1, "counted across restarts");
    assert_eq!(fx.health().turns.human_observed, 5);
    let mut c = fx.conn();
    assert_eq!(c.stored(&owner("t7", "cc", "s1"))["standing"], "over_cap");
    c.close();
}

#[test]
fn agent_and_unverified_turns_not_counted() {
    let mut fx = Fx::with_cap(2);
    let mut a = fx.conn();
    for i in 1..=5 {
        let r = a.stored(&turn_body(&format!("ag{i}"), "cc", "s1", "agent", "x"));
        assert_eq!(r["standing"], "agent");
    }
    a.close();
    let mut u = fx.conn_other();
    for i in 1..=5 {
        let r = u.stored(&owner(&format!("u{i}"), "cc", "s1"));
        assert_eq!(
            r["standing"], "unverified",
            "unverified stays unverified, not over_cap"
        );
    }
    u.close();
    let mut c = fx.conn();
    assert_eq!(
        c.stored(&owner("h1", "cc", "s1"))["standing"],
        "human_observed"
    );
    assert_eq!(
        c.stored(&owner("h2", "cc", "s1"))["standing"],
        "human_observed"
    );
    assert_eq!(c.stored(&owner("h3", "cc", "s1"))["standing"], "over_cap");
    // Over the cap, agent turns are still agent turns.
    assert_eq!(
        c.stored(&turn_body("ag6", "cc", "s1", "agent", "x"))["standing"],
        "agent"
    );
    c.close();
    let h = fx.health();
    assert_eq!(
        h.turns,
        phroned::TurnCounts {
            human_observed: 2,
            unverified: 5,
            over_cap: 1,
            agent: 6
        }
    );
    assert_eq!(fx.stored_turns().len(), 14);
}

#[test]
fn cap_is_per_host_and_session() {
    let fx = Fx::with_cap(2);
    let mut c = fx.conn();
    c.stored(&owner("a1", "cc", "s1"));
    c.stored(&owner("a2", "cc", "s1"));
    assert_eq!(
        c.stored(&owner("b1", "cc", "s2"))["standing"],
        "human_observed"
    );
    // Same session id, other host: another session.
    assert_eq!(
        c.stored(&owner("c1", "kiro", "s1"))["standing"],
        "human_observed"
    );
    assert_eq!(
        c.stored(&owner("c2", "kiro", "s1"))["standing"],
        "human_observed"
    );
    assert_eq!(c.stored(&owner("a3", "cc", "s1"))["standing"], "over_cap");
    assert_eq!(
        c.stored(&owner("b2", "cc", "s2"))["standing"],
        "human_observed"
    );
    c.close();
    let mut at = fx.health().sessions_at_cap;
    at.sort();
    assert_eq!(
        at,
        vec![
            ("cc".to_string(), "s1".to_string()),
            ("cc".to_string(), "s2".to_string()),
            ("kiro".to_string(), "s1".to_string()),
        ]
    );
}

//! specs/D1 R12 (duplicate turn ids; decision 051 §3, T17, api-v0 §2
//! Idempotency): a stored turn id, on any connection and across restarts,
//! gets `409 duplicate-turn` naming the stored event id; nothing is written.

mod common;

use common::*;

fn names_event(r: &Resp, event_id: &str) {
    r.assert_problem(409, "duplicate-turn");
    let body = String::from_utf8_lossy(&r.body);
    assert!(
        body.contains(event_id),
        "the refusal does not name the stored event {event_id}: {body}"
    );
}

#[test]
fn same_connection_duplicate_turn_names_event() {
    let mut fx = Fx::new();
    let mut c = fx.conn();
    let first = c.stored(&turn_body("t1", "cc", "s1", "owner", "original"));
    let ev = first["event_id"].as_str().expect("event_id").to_string();
    // Same id, other text and session: still the same turn id.
    names_event(
        &c.turn(&turn_body("t1", "kiro", "s9", "agent", "changed")),
        &ev,
    );
    c.close();
    let ts = fx.stored_turns();
    assert_eq!(ts.len(), 1);
    assert_eq!(ts[0].text, "original");
    assert_eq!(ts[0].event_id, ev);
}

#[test]
fn other_connection_duplicate_turn_names_event() {
    let mut fx = Fx::new();
    let mut a = fx.conn();
    let ev = a.stored(&turn_body("t1", "cc", "s1", "owner", "x"))["event_id"]
        .as_str()
        .expect("event_id")
        .to_string();
    let mut b = fx.conn_other();
    names_event(&b.turn(&turn_body("t1", "cc", "s1", "owner", "x")), &ev);
    a.close();
    b.close();
    let h = fx.health();
    assert_eq!(refused(&h, "duplicate-turn"), 1, "{:?}", h.refused);
    assert_eq!(fx.stored_turns().len(), 1);
}

#[test]
fn after_restart_duplicate_turn_names_event() {
    let mut fx = Fx::new();
    let mut a = fx.conn();
    let ev = a.stored(&turn_body("t1", "cc", "s1", "owner", "x"))["event_id"]
        .as_str()
        .expect("event_id")
        .to_string();
    a.stored(&turn_body("t2", "cc", "s1", "owner", "y"));
    a.close();
    fx.restart();
    let mut b = fx.conn();
    names_event(&b.turn(&turn_body("t1", "cc", "s1", "owner", "x")), &ev);
    // The refusal did not take sequence number 1.
    assert_eq!(
        b.turn_seq(Some(1), &turn_body("t3", "cc", "s1", "owner", "z"))
            .status,
        201
    );
    b.close();
    let ids: Vec<String> = fx.stored_turns().into_iter().map(|t| t.turn_id).collect();
    assert_eq!(ids, vec!["t1", "t2", "t3"]);
}

#[test]
fn concurrent_duplicates_store_once() {
    // Many connections race the same turn id: exactly one 201, the rest
    // duplicate-turn naming the same event.
    let mut fx = Fx::new();
    let conns: Vec<Conn> = (0..8).map(|_| fx.conn()).collect();
    let results: Vec<Resp> = std::thread::scope(|s| {
        let hs: Vec<_> = conns
            .into_iter()
            .map(|mut c| {
                s.spawn(move || {
                    let r = c.turn(&turn_body("race", "cc", "s1", "owner", "x"));
                    c.close();
                    r
                })
            })
            .collect();
        hs.into_iter().map(|h| h.join().expect("thread")).collect()
    });
    let ok: Vec<&Resp> = results.iter().filter(|r| r.status == 201).collect();
    assert_eq!(
        ok.len(),
        1,
        "{:?}",
        results.iter().map(|r| r.text()).collect::<Vec<_>>()
    );
    let ev = ok[0].json()["event_id"]
        .as_str()
        .expect("event_id")
        .to_string();
    for r in results.iter().filter(|r| r.status != 201) {
        names_event(r, &ev);
    }
    assert_eq!(fx.stored_turns().len(), 1);
}

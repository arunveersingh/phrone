//! specs/D1 R11 (per-connection sequence numbers; decision 051 §3, T17):
//! `Phrone-Seq` starts at 1 and goes up by 1 per write on a connection; any
//! other value, or none, is `409 bad-sequence`, writes nothing, and leaves
//! the expected value where it was. Reads carry none.

mod common;

use common::*;

fn t(id: &str) -> serde_json::Value {
    turn_body(id, "cc", "s1", "owner", &format!("text of {id}"))
}

#[test]
fn first_is_one() {
    let mut fx = Fx::new();
    let mut c = fx.conn();
    c.turn_seq(Some(0), &t("t0"))
        .assert_problem(409, "bad-sequence");
    c.turn_seq(Some(2), &t("t0"))
        .assert_problem(409, "bad-sequence");
    assert_eq!(c.turn_seq(Some(1), &t("t1")).status, 201);
    c.close();
    assert_eq!(fx.stored_turns().len(), 1);
}

#[test]
fn gap_refused() {
    let mut fx = Fx::new();
    let mut c = fx.conn();
    assert_eq!(c.turn_seq(Some(1), &t("t1")).status, 201);
    c.turn_seq(Some(3), &t("t3"))
        .assert_problem(409, "bad-sequence");
    c.turn_seq(Some(u64::MAX), &t("t3"))
        .assert_problem(409, "bad-sequence");
    assert_eq!(c.turn_seq(Some(2), &t("t2")).status, 201);
    c.close();
    let ids: Vec<String> = fx.stored_turns().into_iter().map(|t| t.turn_id).collect();
    assert_eq!(ids, vec!["t1", "t2"]);
}

#[test]
fn repeat_refused() {
    let mut fx = Fx::new();
    let mut c = fx.conn();
    assert_eq!(c.turn_seq(Some(1), &t("t1")).status, 201);
    // A replay of the same sequence number, even with a new turn id.
    c.turn_seq(Some(1), &t("t2"))
        .assert_problem(409, "bad-sequence");
    assert_eq!(c.turn_seq(Some(2), &t("t2")).status, 201);
    c.turn_seq(Some(1), &t("t3"))
        .assert_problem(409, "bad-sequence");
    c.close();
    assert_eq!(fx.stored_turns().len(), 2);
}

#[test]
fn missing_refused() {
    let mut fx = Fx::new();
    let mut c = fx.conn();
    c.turn_seq(None, &t("t1"))
        .assert_problem(409, "bad-sequence");
    // Malformed values are "any other value".
    for v in ["", "one", "-1", "1.0", " 1x", "0x1"] {
        let r = c.send(&request(
            "POST",
            "/v0/turns",
            &[("Phrone-Seq", v.to_string())],
            Some(&t("t1")),
        ));
        r.assert_problem(409, "bad-sequence");
    }
    c.close();
    assert!(fx.turn_statements().is_empty());
}

#[test]
fn refused_does_not_advance() {
    let mut fx = Fx::new();
    let mut c = fx.conn();
    assert_eq!(c.turn_seq(Some(1), &t("t1")).status, 201);
    c.turn_seq(Some(5), &t("t2"))
        .assert_problem(409, "bad-sequence");
    c.turn_seq(None, &t("t2"))
        .assert_problem(409, "bad-sequence");
    // Expected is still 2, not 3 or 6.
    c.turn_seq(Some(3), &t("t2"))
        .assert_problem(409, "bad-sequence");
    c.turn_seq(Some(6), &t("t2"))
        .assert_problem(409, "bad-sequence");
    assert_eq!(c.turn_seq(Some(2), &t("t2")).status, 201);
    // A read in between does not take a number.
    assert_eq!(c.get("/v0/health").status, 200);
    assert_eq!(c.turn_seq(Some(3), &t("t3")).status, 201);
    let h = fx.health();
    assert_eq!(refused(&h, "bad-sequence"), 4, "{:?}", h.refused);
    c.close();
    let ids: Vec<String> = fx.stored_turns().into_iter().map(|t| t.turn_id).collect();
    assert_eq!(ids, vec!["t1", "t2", "t3"]);
}

#[test]
fn new_connection_restarts_at_one() {
    let mut fx = Fx::new();
    let mut a = fx.conn();
    assert_eq!(a.turn_seq(Some(1), &t("a1")).status, 201);
    assert_eq!(a.turn_seq(Some(2), &t("a2")).status, 201);
    let mut b = fx.conn();
    b.turn_seq(Some(3), &t("b1"))
        .assert_problem(409, "bad-sequence");
    assert_eq!(b.turn_seq(Some(1), &t("b1")).status, 201);
    // Interleaved: each connection keeps its own count.
    assert_eq!(a.turn_seq(Some(3), &t("a3")).status, 201);
    assert_eq!(b.turn_seq(Some(2), &t("b2")).status, 201);
    a.close();
    b.close();
    let mut c = fx.conn();
    assert_eq!(c.turn_seq(Some(1), &t("c1")).status, 201);
    c.close();
    assert_eq!(fx.stored_turns().len(), 6);
}

#[test]
fn health_needs_no_sequence() {
    let fx = Fx::new();
    let mut c = fx.conn();
    for _ in 0..3 {
        assert_eq!(c.get("/v0/health").status, 200);
    }
    // Reads do not consume numbers: the first write is still 1.
    assert_eq!(c.turn_seq(Some(1), &t("t1")).status, 201);
    c.close();
}

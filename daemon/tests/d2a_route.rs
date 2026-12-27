//! specs/D2a design §1.4, decision 074 §2: `GET /v0/anchor`, read-only,
//! on the ordinary socket; and the `anchor` object in `GET /v0/health`.
//!
//! Written by the test author from the spec only (tests first). Fixture:
//! `d2a_support/mod.rs`.
//!
//! Assumed (the spec leaves these open):
//! - "Verified `phrone` peers only, like the other routes": a connection
//!   from another binary gets 403 (as `GET /v0/decisions`); only the
//!   status is asserted.
//! - The `stores` list holds every open store (global.db, turns.db and
//!   each open project db); other stores in it are not asserted against.
//! - With `?store&seq`, an event that exists answers without
//!   `result: "no-event"` (no `result`, or another value).
//! - An unknown store is 404; its problem type is not asserted.

mod common;
mod d2a_support;

use std::time::Duration;

use common::*;
use d2a_support::*;
use serde_json::Value;

const HOUR: Duration = Duration::from_secs(3600);
const UNKNOWN: &str = "st_0193f2a4-7b1c-7d2e-8f3a-0123456789ab";

fn store_entry<'a>(answer: &'a Value, id: &str) -> &'a Value {
    answer["stores"]
        .as_array()
        .unwrap_or_else(|| panic!("no stores list in {answer}"))
        .iter()
        .find(|s| s["store"] == id)
        .unwrap_or_else(|| panic!("no store {id} in {answer}"))
}

/// A running daemon (anchoring off) with 2 turns and a project of 3.
fn setup() -> (AFx, std::path::PathBuf) {
    let mut a = AFx::bare(HOUR);
    let proj = project_db(&a.fx, "p1", 3);
    a.start_with(None);
    a.turns("route", 2);
    (a, proj)
}

#[test]
fn d2a_074_anchor_route_lists_every_store_with_fingerprint() {
    let (a, proj) = setup();
    let r = a.get("/v0/anchor");
    assert_eq!(r.status, 200, "{}", r.text());
    let v = r.json();
    assert!(v["anchor"].is_object(), "{v}");
    assert!(v["anchor"]["state"].is_string(), "{v}");

    let tid = a.store_id(&a.turns_db());
    let pid = a.store_id(&proj);
    let gid = a.store_id(&a.global_db());

    let (ts, th) = last_head(&a.turns_db());
    let t = store_entry(&v, &tid);
    assert_eq!(t["seq"], ts);
    assert_eq!(t["fingerprint"], fp(&th).as_str());

    let (ps, ph) = last_head(&proj);
    let p = store_entry(&v, &pid);
    assert_eq!(p["seq"], ps);
    assert_eq!(p["fingerprint"], fp(&ph).as_str());

    let g = store_entry(&v, &gid);
    assert_eq!(g["seq"], 0, "an empty store is listed with seq 0");
    assert!(g["fingerprint"].is_null(), "and fingerprint null: {g}");
}

#[test]
fn d2a_074_anchor_route_fingerprint_at_seq() {
    let (a, _proj) = setup();
    let tid = a.store_id(&a.turns_db());
    let hs = heads(&a.turns_db());
    for (seq, h) in &hs {
        let r = a.get(&format!("/v0/anchor?store={tid}&seq={seq}"));
        assert_eq!(r.status, 200, "{}", r.text());
        let v = r.json();
        assert_eq!(v["store"], tid.as_str());
        assert_eq!(v["seq"], *seq);
        assert_eq!(v["fingerprint"], fp(h).as_str());
        assert_ne!(v["result"], "no-event", "{v}");
    }
}

#[test]
fn d2a_074_anchor_route_no_event() {
    let (a, _proj) = setup();
    let tid = a.store_id(&a.turns_db());
    let r = a.get(&format!("/v0/anchor?store={tid}&seq=99"));
    assert_eq!(r.status, 200, "{}", r.text());
    let v = r.json();
    assert_eq!(v["store"], tid.as_str());
    assert_eq!(v["seq"], 99);
    assert!(v["fingerprint"].is_null(), "{v}");
    assert_eq!(v["result"], "no-event");

    // An empty store has no event at seq 1.
    let gid = a.store_id(&a.global_db());
    let v = a.get(&format!("/v0/anchor?store={gid}&seq=1")).json();
    assert!(v["fingerprint"].is_null(), "{v}");
    assert_eq!(v["result"], "no-event");
}

#[test]
fn d2a_074_anchor_route_unknown_store_is_404() {
    let (a, _proj) = setup();
    let r = a.get(&format!("/v0/anchor?store={UNKNOWN}&seq=1"));
    assert_eq!(r.status, 404, "{}", r.text());
}

#[test]
fn d2a_074_anchor_route_agrees_with_health() {
    let (a, _proj) = setup();
    let route = a.get("/v0/anchor").json();
    let health = a.anchor();
    assert_eq!(route["anchor"]["state"], health["state"]);
    assert_eq!(route["anchor"]["last_ack_at"], health["last_ack_at"]);
}

#[test]
fn d2a_074_anchor_route_refuses_unverified_callers() {
    let (a, _proj) = setup();
    let mut c = a.fx.conn_other();
    let r = c.get("/v0/anchor");
    c.close();
    assert_eq!(r.status, 403, "{}", r.text());
}

#[test]
fn d2a_074_anchor_route_reads_only() {
    let (a, proj) = setup();
    let before_t = rows(&a.turns_db());
    let before_p = rows(&proj);
    let tid = a.store_id(&a.turns_db());
    for _ in 0..3 {
        assert_eq!(a.get("/v0/anchor").status, 200);
        assert_eq!(a.get(&format!("/v0/anchor?store={tid}&seq=1")).status, 200);
    }
    assert_eq!(rows(&a.turns_db()), before_t, "no event written");
    assert_eq!(rows(&proj), before_p, "no event written");
}

#[cfg(target_os = "macos")]
#[test]
fn d2a_r12_health_and_route_show_off_without_anchor_config() {
    let (a, _proj) = setup();
    assert_eq!(state(&a.anchor()), "off");
    assert_eq!(a.get("/v0/anchor").json()["anchor"]["state"], "off");
}

#[cfg(not(target_os = "macos"))]
#[test]
fn d2a_r18_health_and_route_show_unsupported() {
    let (a, _proj) = setup();
    assert_eq!(state(&a.anchor()), "unsupported");
    assert_eq!(a.get("/v0/anchor").json()["anchor"]["state"], "unsupported");
}

//! specs/D1 R4 (transport; decision 010, api-v0 §2): HTTP/1.1, JSON,
//! `/v0/`, `Phrone-Api-Version: 0`, problem+json, `Content-Length` only,
//! 16 KiB head, 1 MiB body, 5 s idle timeout, keep-alive. Plus the fuzz of
//! design §7 (`malformed_requests_never_write`, R4 and R7).

mod common;

use std::io::Write;
use std::time::{Duration, Instant};

use common::*;
use proptest::prelude::*;

#[test]
fn api_version_header() {
    let fx = Fx::new();
    let mut c = fx.conn();
    let rs = vec![
        c.get("/v0/health"),
        c.turn(&turn_body("t1", "cc", "s1", "owner", "x")),
        c.turn_seq(Some(99), &turn_body("t2", "cc", "s1", "owner", "x")),
        // V1 R1 ships GET /v0/decisions; a route still not in the subset.
        c.get("/v0/decisions/d1"),
        c.send(&request(
            "POST",
            "/v0/principles",
            &[("Phrone-Seq", "2".into())],
            Some(&serde_json::json!({})),
        )),
    ];
    let statuses: Vec<u16> = rs.iter().map(|r| r.status).collect();
    assert_eq!(statuses, vec![200, 201, 409, 404, 403]);
    for r in &rs {
        assert_eq!(
            r.header("Phrone-Api-Version"),
            Some("0"),
            "missing Phrone-Api-Version on {}",
            r.text()
        );
    }
    c.close();
}

#[test]
fn problem_json_types() {
    let fx = Fx::new();
    let mut c = fx.conn();
    c.get("/v0/nope").assert_problem(404, "not-in-subset");
    c.send(&request(
        "POST",
        "/v0/principles",
        &[("Phrone-Seq", "1".into())],
        Some(&serde_json::json!({})),
    ))
    .assert_problem(403, "owner-only");
    c.turn_seq(None, &turn_body("t1", "cc", "s1", "owner", "x"))
        .assert_problem(409, "bad-sequence");
    c.stored(&turn_body("t1", "cc", "s1", "owner", "x"));
    c.turn(&turn_body("t1", "cc", "s1", "owner", "x"))
        .assert_problem(409, "duplicate-turn");
    let mut bad = turn_body("t9", "cc", "s1", "owner", "x");
    bad["provenance"] = serde_json::json!("human_explicit");
    let r = c.turn(&bad);
    // spec question: R7 names `core-owned-field` but no status; any 4xx.
    assert!((400..500).contains(&r.status), "{}", r.text());
    let t = r.problem_type();
    assert!(
        t == "core-owned-field" || t.ends_with("/core-owned-field"),
        "{t}"
    );
    c.close();
}

#[test]
fn chunked_411() {
    let fx = Fx::new();
    let before = refused_total(&fx.health());
    let mut c = fx.conn();
    let body = serde_json::to_vec(&turn_body("t1", "cc", "s1", "owner", "x")).expect("json");
    let mut req = b"POST /v0/turns HTTP/1.1\r\nHost: phrone\r\nPhrone-Seq: 1\r\nContent-Type: application/json\r\nTransfer-Encoding: chunked\r\n\r\n".to_vec();
    req.extend_from_slice(format!("{:x}\r\n", body.len()).as_bytes());
    req.extend_from_slice(&body);
    req.extend_from_slice(b"\r\n0\r\n\r\n");
    let r = c.send(&req);
    assert_eq!(r.status, 411, "{}", r.text());
    c.close();
    // No Content-Length at all: 411 too.
    let mut c = fx.conn();
    let r = c.send(b"POST /v0/turns HTTP/1.1\r\nHost: phrone\r\nPhrone-Seq: 1\r\n\r\n");
    assert_eq!(r.status, 411, "{}", r.text());
    c.close();
    let h = fx.health();
    assert_eq!(
        refused_total(&h),
        before + 2,
        "each refusal counted: {:?}",
        h.refused
    );
    assert_eq!(h.turns, Default::default(), "nothing stored");
}

#[test]
fn head_431() {
    let fx = Fx::new();
    let mut c = fx.conn();
    let mut req = b"POST /v0/turns HTTP/1.1\r\nHost: phrone\r\nPhrone-Seq: 1\r\nX-Pad: ".to_vec();
    req.extend(std::iter::repeat_n(b'a', 17 * 1024));
    req.extend_from_slice(b"\r\nContent-Length: 2\r\n\r\n{}");
    // The daemon may answer before reading all of it; ignore a broken pipe.
    let _ = c.s.write_all(&req);
    let r = read_response(&mut c.s).expect("response");
    assert_eq!(r.status, 431, "{}", r.text());
    drop(c);
    let h = fx.health();
    assert_eq!(refused_total(&h), 1, "{:?}", h.refused);
    assert_eq!(h.turns, Default::default());
}

#[test]
fn head_under_16k_accepted() {
    let fx = Fx::new();
    let mut c = fx.conn();
    let body = serde_json::to_vec(&turn_body("t1", "cc", "s1", "owner", "x")).expect("json");
    let mut req = b"POST /v0/turns HTTP/1.1\r\nHost: phrone\r\nPhrone-Seq: 1\r\nX-Pad: ".to_vec();
    req.extend(std::iter::repeat_n(b'a', 15 * 1024));
    req.extend_from_slice(format!("\r\nContent-Length: {}\r\n\r\n", body.len()).as_bytes());
    req.extend_from_slice(&body);
    assert_eq!(c.send(&req).status, 201);
    c.close();
}

#[test]
fn body_413() {
    let fx = Fx::new();
    let mut c = fx.conn();
    // Only the head is sent: the refusal must come before the body is read.
    let head = format!(
        "POST /v0/turns HTTP/1.1\r\nHost: phrone\r\nPhrone-Seq: 1\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
        1024 * 1024 + 1
    );
    c.s.set_read_timeout(Some(Duration::from_secs(4)))
        .expect("timeout");
    c.s.write_all(head.as_bytes()).expect("write head");
    let r = read_response(&mut c.s).expect("413 before the body is sent");
    assert_eq!(r.status, 413, "{}", r.text());
    drop(c);
    let h = fx.health();
    assert_eq!(refused_total(&h), 1, "{:?}", h.refused);
    assert_eq!(h.turns, Default::default());
}

#[test]
fn body_of_exactly_1mib_is_not_413() {
    let fx = Fx::new();
    let mut c = fx.conn();
    let mut b = turn_body("t1", "cc", "s1", "owner", "");
    let base = serde_json::to_vec(&b).expect("json").len();
    b["text"] = serde_json::json!("y".repeat(1024 * 1024 - base));
    let bytes = serde_json::to_vec(&b).expect("json");
    assert_eq!(bytes.len(), 1024 * 1024);
    let r = c.turn(&b);
    assert_eq!(
        r.status,
        201,
        "a 1 MiB body is within the limit: {}",
        r.text()
    );
    c.close();
}

#[test]
fn idle_timeout_closes() {
    let fx = Fx::new();
    let mut c = fx.conn();
    let t0 = Instant::now();
    assert!(
        c.closed_within(Duration::from_secs(15)),
        "an idle connection was not closed within 15 s"
    );
    let waited = t0.elapsed();
    assert!(
        waited >= Duration::from_secs(4),
        "closed after {waited:?}, before the 5 s idle timeout"
    );
    // Also after one request: idle again for 5 s closes.
    let mut c = fx.conn();
    assert_eq!(c.get("/v0/health").status, 200);
    let t0 = Instant::now();
    assert!(c.closed_within(Duration::from_secs(15)));
    assert!(t0.elapsed() >= Duration::from_secs(4));
}

#[test]
fn keep_alive_two_writes() {
    let mut fx = Fx::new();
    let mut c = fx.conn();
    let a = c.stored(&turn_body("t1", "cc", "s1", "owner", "one"));
    let b = c.stored(&turn_body("t2", "cc", "s1", "owner", "two"));
    assert_ne!(a["event_id"], b["event_id"]);
    assert_eq!(c.get("/v0/health").status, 200);
    c.close();
    let ts = fx.stored_turns();
    assert_eq!(ts.len(), 2);
}

#[test]
fn turn_201_body_names_event_standing_head() {
    let fx = Fx::new();
    let mut c = fx.conn();
    let r = c.turn(&turn_body("t1", "cc", "s1", "owner", "x"));
    assert_eq!(r.status, 201, "{}", r.text());
    assert!(
        r.header("content-type")
            .unwrap_or("")
            .starts_with("application/json"),
        "{:?}",
        r.headers
    );
    let v = r.json();
    assert!(v["event_id"].as_str().is_some_and(|s| !s.is_empty()), "{v}");
    assert_eq!(v["standing"], "human_observed", "{v}");
    assert!(!v["head"].is_null(), "{v}");
    c.close();
}

// ---------------------------------------------------------------- fuzz

fn junk() -> impl Strategy<Value = Vec<u8>> {
    prop_oneof![
        proptest::collection::vec(any::<u8>(), 0..600),
        // A plausible head, then random bytes.
        (
            prop::sample::select(vec![
                "POST /v0/turns HTTP/1.1\r\n",
                "POST /v0/turns HTTP/1.1\r\nPhrone-Seq: 1\r\n",
                "POST /v0/turns HTTP/1.1\r\nPhrone-Seq: 1\r\nContent-Length: 40\r\n\r\n",
                "GET /v0/health HTTP/1.1\r\n",
                "POST /v0/events HTTP/1.1\r\nContent-Length: 2\r\n\r\n",
            ]),
            proptest::collection::vec(any::<u8>(), 0..400)
        )
            .prop_map(|(h, t)| {
                let mut v = h.as_bytes().to_vec();
                v.extend(t);
                v
            }),
    ]
}

#[test]
fn malformed_requests_never_write() {
    let mut fx = Fx::new();
    let global_before = rows(&fx.path("global.db"));
    let mut runner = proptest::test_runner::TestRunner::new(proptest_config(64));
    let fx_ref = &fx;
    runner
        .run(&junk(), |bytes| {
            let mut c = fx_ref.conn();
            let _ = c.s.write_all(&bytes);
            let _ = c.s.shutdown(std::net::Shutdown::Write);
            // Whatever the daemon answers, it ends the connection.
            prop_assert!(
                c.closed_within(Duration::from_secs(10)),
                "connection not closed after EOF"
            );
            drop(c);
            let h = fx_ref.health();
            prop_assert_eq!(
                h.turns.clone(),
                Default::default(),
                "a malformed request stored a turn"
            );
            Ok(())
        })
        .unwrap_or_else(|e| panic!("{e}"));
    fx.stop();
    assert!(rows(&fx.path("turns.db")).is_empty(), "turns.db has events");
    assert_eq!(
        rows(&fx.path("global.db")),
        global_before,
        "global.db changed"
    );
}

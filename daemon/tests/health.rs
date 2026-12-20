//! specs/D1 R19 (health; api-v0 §4.9, decisions 040 §2, 051 §5): version
//! and start time, stores, turn counts by standing, sessions at the cap,
//! refusals by type, lost turns (0); no turn text, no secret. Plus Q8 A:
//! a turn naming an unregistered project is stored and counted.

mod common;

use common::*;

#[test]
fn reports_counts_by_standing_refusals_by_type_no_text() {
    let mut fx = Fx::with_cap(1);
    let text = "phrone-d1-health-secret-text";
    let mut c = fx.conn();
    c.stored(&turn_body("h1", "cc", "s1", "owner", text)); // human_observed
    c.stored(&turn_body("h2", "cc", "s1", "owner", text)); // over_cap
    c.stored(&turn_body("a1", "cc", "s1", "agent", text)); // agent
    c.send(&request(
        "POST",
        "/v0/principles",
        &[("Phrone-Seq", "4".into())],
        Some(&serde_json::json!({})),
    ))
    .assert_problem(403, "owner-only");
    // V1 R1 ships GET /v0/decisions; GET /v0/decisions/{id} is still not in the subset.
    c.get("/v0/decisions/d1")
        .assert_problem(404, "not-in-subset");
    c.turn_seq(Some(9), &turn_body("x", "cc", "s1", "owner", text))
        .assert_problem(409, "bad-sequence");
    c.turn(&turn_body("h1", "cc", "s1", "owner", text))
        .assert_problem(409, "duplicate-turn");
    let r = c.get("/v0/health");
    c.close();
    let mut u = fx.conn_other();
    u.stored(&turn_body("u1", "cc", "s2", "owner", text)); // unverified
    u.close();

    let h = fx.health();
    assert_eq!(h.version, env!("CARGO_PKG_VERSION"));
    assert!(!h.started_at.is_empty());
    assert_eq!(
        h.turns,
        phroned::TurnCounts {
            human_observed: 1,
            unverified: 1,
            over_cap: 1,
            agent: 1
        }
    );
    assert_eq!(
        h.sessions_at_cap,
        vec![("cc".to_string(), "s1".to_string())]
    );
    for k in [
        "owner-only",
        "not-in-subset",
        "bad-sequence",
        "duplicate-turn",
    ] {
        assert_eq!(refused(&h, k), 1, "{k}: {:?}", h.refused);
    }
    assert_eq!(h.lost_turns, 0);
    let turns = store_health(&h, &fx.path("turns.db"));
    assert!(turns.open);
    assert_eq!(turns.count, 4);
    let global = store_health(&h, &fx.path("global.db"));
    assert!(global.open);
    assert_eq!(global.count, 0);
    assert!(global.store_id.is_some());
    assert_ne!(global.store_id, turns.store_id);
    assert!(format!("{h:?}").find(text).is_none(), "turn text in health");

    // Over HTTP: JSON, no text.
    assert_eq!(r.status, 200, "{}", r.text());
    assert!(
        r.header("content-type")
            .unwrap_or("")
            .starts_with("application/json"),
        "{:?}",
        r.headers
    );
    let _ = r.json();
    assert!(
        !String::from_utf8_lossy(&r.raw).contains(text),
        "turn text in GET /v0/health"
    );
    fx.stop();
}

#[test]
fn turn_for_unregistered_project_stored_and_counted() {
    let mut fx = Fx::bare();
    fx.start();
    fx.stop();
    let p = project_db(&fx, "known", 1);
    fx.start();
    let known_project = p
        .parent()
        .and_then(|d| d.parent())
        .expect("project dir")
        .to_string_lossy()
        .into_owned();
    let mut c = fx.conn();
    let mut b = turn_body("t1", "cc", "s1", "owner", "x");
    b["project"] = serde_json::json!("/nowhere/unregistered");
    c.stored(&b);
    let mut b = turn_body("t2", "cc", "s1", "owner", "y");
    b["project"] = serde_json::json!(known_project);
    c.stored(&b);
    c.close();
    // spec question: Q8 A says the unregistered one is "counted in health";
    // a project is matched by its directory (the registry holds the db path
    // `<dir>/.phrone/phrone.db`). The test author's reading.
    assert_eq!(fx.health().unregistered_project_turns, 1);
    let ts = fx.stored_turns();
    assert_eq!(ts.len(), 2, "both stored (turns live in turns.db)");
    assert_eq!(ts[0].project, "/nowhere/unregistered");
    // Nothing was created for the unregistered project.
    assert!(!std::path::Path::new("/nowhere/unregistered/.phrone").exists());
}

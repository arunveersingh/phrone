//! specs/V1b step 1 (V1 review L8): measure `GET /v0/decisions` on a large
//! store, and a turn sent while the read runs (the read is on the writer
//! thread, R7). A measurement, not a check: it asserts nothing about time
//! and prints the numbers. Run by hand, release mode:
//!   V1B_N=10000 cargo test --release -p phroned --test v1b_measure -- --ignored --nocapture

mod common;

use std::time::{Duration, Instant};

use common::*;
use phrone_core::keys::KeyRing;
use phrone_core::ledger::{Ledger, Write as LWrite};
use phrone_core::registry::Registry;
use phrone_core::store::testing::FixedClock;
use phrone_core::store::{Store, UuidV7Ids};
use serde_json::{Value, json};

fn content(i: usize) -> Value {
    // About the size of a real candidate: a 200-character statement.
    json!({
        "statement": format!("{i:06} {}", "x".repeat(193)),
        "approval": {"quote": "yes, do that", "certainty": "clear", "observed": true,
                     "added_after_approval": []},
        "source": {"host": "claude-code", "session_id": format!("s{}", i / 10),
                   "proposal_turn": format!("t{i}"), "reply_turn": format!("t{i}-r"),
                   "item": 0},
        "extractor": "rules-v1",
        "mode": "none",
    })
}

fn seed(fx: &Fx, n: usize) {
    let db = fx.path("global.db");
    let keys = KeyRing::open(&fx.home.join("keys.db"), master()).expect("keys.db");
    let store = Store::open_with_keys(
        &db,
        Box::new(FixedClock("2026-12-10T10:00:00.000Z".into())),
        Box::new(UuidV7Ids),
        keys,
    )
    .expect("open");
    let mut l = Ledger::open(store).expect("ledger");
    let actor = json!({"type": "service", "id": format!("phroned@{}", env!("CARGO_PKG_VERSION"))});
    let origin = |i: usize| {
        if i.is_multiple_of(2) {
            "owner_approved_proposal"
        } else {
            "assistant_only"
        }
    };
    for i in 0..n {
        l.write(
            LWrite::DecisionProposed {
                content: content(i),
                origin: origin(i).into(),
            },
            actor.clone(),
            "engine",
        )
        .expect("propose");
    }
    drop(l);
    let toml = fx.path("projects.toml");
    if toml.exists() {
        let mut r = Registry::load(&toml).expect("registry");
        if r.entry(&db).is_some() {
            let s = Store::open(&db).expect("open");
            r.record_head(&db, &s).expect("head");
            r.save().expect("save");
        }
    }
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

fn time_get(fx: &Fx, q: &str, runs: usize) -> Vec<f64> {
    let mut c = fx.conn();
    (0..runs)
        .map(|_| {
            let t = Instant::now();
            let r = c.get(q);
            assert_eq!(r.status, 200, "{q}: {}", r.text());
            ms(t.elapsed())
        })
        .collect()
}

#[test]
#[ignore = "measurement (V1b), run by hand in release mode"]
fn v1b_measure_decisions_read_and_turn_during_it() {
    let n: usize = std::env::var("V1B_N")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(10_000);
    let mut fx = Fx::new();
    fx.stop();
    let t = Instant::now();
    seed(&fx, n);
    println!("seeded {n} candidates in {:.0} ms", ms(t.elapsed()));
    let t = Instant::now();
    fx.start();
    println!("daemon start (store replay) {:.0} ms", ms(t.elapsed()));

    // Turns alone, for the baseline.
    let mut c = fx.conn();
    let mut alone = Vec::new();
    for i in 0..20 {
        let t = Instant::now();
        c.stored(&turn_body(
            &format!("b{i}"),
            "claude-code",
            "sb",
            "owner",
            "hello",
        ));
        alone.push(ms(t.elapsed()));
    }
    println!("turn alone ms: {alone:.1?}");

    for q in [
        "/v0/decisions",
        "/v0/decisions?origin=all&limit=1000",
        "/v0/decisions?from=2027-01-01T00:00:00Z",
    ] {
        println!("GET {q} ms: {:.1?}", time_get(&fx, q, 5));
    }

    // A turn sent while a read runs.
    for round in 0..5 {
        let mut reader = fx.conn();
        let h = std::thread::spawn(move || {
            let t = Instant::now();
            let r = reader.get("/v0/decisions?origin=all&limit=1000");
            assert_eq!(r.status, 200);
            ms(t.elapsed())
        });
        std::thread::sleep(Duration::from_millis(5));
        let t = Instant::now();
        c.stored(&turn_body(
            &format!("d{round}"),
            "claude-code",
            "sd",
            "owner",
            "hi",
        ));
        let turn = ms(t.elapsed());
        let read = h.join().expect("reader");
        println!("round {round}: read {read:.1} ms, turn sent 5 ms in waited {turn:.1} ms");
    }
}

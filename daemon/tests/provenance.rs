//! specs/D1 R7 (provenance bound to the socket; decisions 005, 009,
//! 051 §1, api-v0 §3, threat model T4): no socket request yields
//! `human_explicit`, `backfill`, `engine` or `engine_auto_confirmed`, nor any
//! event in `global.db` or a project db; a body naming a core-owned field is
//! refused with `core-owned-field`.

mod common;

use common::*;
use proptest::prelude::*;
use serde_json::{Value, json};

const OWNER_PROVENANCES: [&str; 4] = [
    "human_explicit",
    "backfill",
    "engine",
    "engine_auto_confirmed",
];

#[derive(Clone, Debug)]
enum Op {
    Turn {
        role: &'static str,
        caller: u8,
        field: Option<(&'static str, Value)>,
    },
    Route {
        method: &'static str,
        path: &'static str,
    },
}

fn op() -> impl Strategy<Value = Op> {
    let field = prop_oneof![
        3 => Just(None),
        1 => prop::sample::select(vec!["provenance", "standing", "actor", "observer", "caller", "event_id", "recorded_at", "prev"])
            .prop_flat_map(|k| prop::sample::select(vec![
                json!("human_explicit"), json!("engine_auto_confirmed"), json!("human_observed"),
                json!({"type": "human", "id": "owner"}), json!(null),
            ]).prop_map(move |v| Some((k, v)))),
    ];
    prop_oneof![
        (prop::sample::select(vec!["owner", "agent"]), 0u8..3, field).prop_map(
            |(role, caller, field)| Op::Turn {
                role,
                caller,
                field
            }
        ),
        prop::sample::select(vec![
            ("POST", "/v0/decisions:backfill"),
            ("POST", "/v0/events"),
            ("POST", "/v0/decisions"),
            ("POST", "/v0/decisions/x1/resolve"),
            ("POST", "/v0/candidates:confirm"),
            ("POST", "/v0/questions/x1/answer"),
            ("POST", "/v0/principles"),
            ("PUT", "/v0/autonomy/x1"),
            ("POST", "/v0/decide"),
            ("POST", "/v0/import"),
            ("GET", "/v0/health"),
        ])
        .prop_map(|(method, path)| Op::Route { method, path }),
    ]
}

#[test]
fn no_request_sequence_yields_owner_provenance() {
    let mut fx = Fx::bare();
    fx.start();
    fx.stop();
    let p = project_db(&fx, "p1", 2);
    fx.start();
    let global = rows(&fx.path("global.db"));
    let project = rows(&p);
    let mut runner = proptest::test_runner::TestRunner::new(proptest_config(32));
    let counter = std::sync::atomic::AtomicU64::new(0);
    let fx_ref = &fx;
    runner
        .run(&proptest::collection::vec(op(), 1..12), |ops| {
            for o in ops {
                let n = counter.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                match o {
                    Op::Turn {
                        role,
                        caller,
                        field,
                    } => {
                        let mut c = match caller {
                            0 => fx_ref.conn(),
                            1 => fx_ref.conn_other(),
                            _ => fx_ref.conn_gone(),
                        };
                        let mut b = turn_body(&format!("prop-{n}"), "cc", "s1", role, "x");
                        if let Some((k, v)) = field {
                            b[k] = v;
                        }
                        let _ = c.turn(&b);
                        c.close();
                    }
                    Op::Route { method, path } => {
                        let mut c = fx_ref.conn();
                        let body = json!({"provenance": "human_explicit", "choice": "allow"});
                        let b = (method != "GET").then_some(&body);
                        let _ = c.send(&request(method, path, &[("Phrone-Seq", "1".into())], b));
                        c.close();
                    }
                }
            }
            Ok(())
        })
        .unwrap_or_else(|e| panic!("{e}"));
    fx.stop();
    assert_eq!(rows(&fx.path("global.db")), global, "global.db changed");
    assert_eq!(rows(&p), project, "a project db changed");
    let st = statements(&fx.path("turns.db"));
    assert!(
        !st.is_empty(),
        "no turn stored at all: the generator is broken"
    );
    for s in &st {
        let prov = s["predicate"]["header"]["provenance"]
            .as_str()
            .unwrap_or("");
        assert!(
            !OWNER_PROVENANCES.contains(&prov),
            "a socket request stored provenance {prov}: {s}"
        );
        assert!(
            prov == "human_observed" || prov == "platform",
            "unexpected provenance {prov}"
        );
        assert_eq!(s["predicate"]["header"]["kind"], "turn.captured");
        // Only verified owner turns are human_observed.
        let b = &s["predicate"]["body"];
        if prov == "human_observed" {
            assert_eq!(b["role"], "owner");
            assert_eq!(b["standing"], "human_observed");
            assert_eq!(b["caller"]["verified"], true);
        }
    }
}

#[test]
fn core_owned_fields_refused() {
    let mut fx = Fx::new();
    let mut c = fx.conn();
    for k in ["provenance", "standing", "actor", "observer", "caller"] {
        for v in [
            json!("human_explicit"),
            json!({"type": "human"}),
            json!(null),
        ] {
            let mut b = turn_body(&format!("t-{k}"), "cc", "s1", "owner", "x");
            b[k] = v.clone();
            let r = c.turn(&b);
            // spec question: R7 names the type but not the status; any 4xx.
            assert!((400..500).contains(&r.status), "{k}={v}: {}", r.text());
            assert_eq!(
                r.header("content-type")
                    .map(|t| t.starts_with("application/problem+json")),
                Some(true)
            );
            let t = r.problem_type();
            assert!(
                t == "core-owned-field" || t.ends_with("/core-owned-field"),
                "{k}: {t}"
            );
        }
    }
    let h = fx.health();
    assert_eq!(refused(&h, "core-owned-field"), 15, "{:?}", h.refused);
    // The refusals did not advance the sequence: 1 is still next.
    assert_eq!(
        c.turn_seq(Some(1), &turn_body("ok", "cc", "s1", "owner", "x"))
            .status,
        201
    );
    c.close();
    let st = fx.turn_statements();
    assert_eq!(st.len(), 1, "a refused body was stored");
}

#[test]
fn unknown_field_refused_nothing_written() {
    // Design §4: "Any other field is refused." The spec names no type for it.
    let mut fx = Fx::new();
    let mut c = fx.conn();
    let mut b = turn_body("t1", "cc", "s1", "owner", "x");
    b["extra"] = json!("y");
    let r = c.turn(&b);
    assert!((400..500).contains(&r.status), "{}", r.text());
    // Missing a required field is refused too.
    let mut b = turn_body("t2", "cc", "s1", "owner", "x");
    b.as_object_mut().expect("object").remove("session_id");
    let r = c.turn(&b);
    assert!((400..500).contains(&r.status), "{}", r.text());
    // A role other than owner / agent.
    let r = c.turn(&turn_body("t3", "cc", "s1", "human", "x"));
    assert!((400..500).contains(&r.status), "{}", r.text());
    c.close();
    assert!(fx.turn_statements().is_empty());
}

//! specs/D1 R6 (the subset; decisions 051 §1, 052 Q6) and design §5: two
//! routes ship, owner-only routes get `403 owner-only` from any caller,
//! every other route `404 not-in-subset`; nothing is written for either.

mod common;

use std::collections::BTreeSet;
use std::path::PathBuf;

use common::*;
use phroned::api::{self, Group};
use serde_json::json;

type R = (String, String);

/// Every route in api-v0 §4 tables, as `(method, path template)`; `*` when
/// the row names no method. `[/{id}]` gives both forms; `/include` after
/// `.../exclude` replaces the last segment.
fn api_v0_routes() -> Vec<R> {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../spec/api-v0.md");
    let t = std::fs::read_to_string(&p).expect("spec/api-v0.md");
    let start = t.find("\n## 4.").expect("api-v0 §4");
    let end = t[start..]
        .find("\n## 5.")
        .map(|e| start + e)
        .expect("api-v0 §5");
    let mut out = Vec::new();
    for line in t[start..end].lines() {
        if !line.starts_with('|') || line.starts_with("|--") {
            continue;
        }
        let line = line.replace("\\|", "\u{0}");
        let cells: Vec<&str> = line.split('|').collect();
        if cells.len() < 3 {
            continue;
        }
        let mut methods: Vec<String> = vec!["*".into()];
        let mut prev_path = String::new();
        for seg in cells[2].split('`').skip(1).step_by(2) {
            let toks: Vec<&str> = seg.split_whitespace().collect();
            let (ms, path) = match toks.as_slice() {
                [m, p] if m.chars().all(|c| c.is_ascii_uppercase() || c == '/') => (
                    m.split('/').map(String::from).collect::<Vec<_>>(),
                    p.to_string(),
                ),
                [p] => (methods.clone(), p.to_string()),
                _ => panic!("unparsed route cell {seg:?}"),
            };
            let path = if !path.starts_with("/v0") && path.starts_with('/') && !prev_path.is_empty()
            {
                let cut = prev_path.rfind('/').expect("segment");
                format!("{}{}", &prev_path[..cut], path)
            } else {
                path
            };
            methods = ms.clone();
            prev_path = path.clone();
            let forms = match (path.find('['), path.find(']')) {
                (Some(a), Some(b)) => vec![
                    format!("{}{}", &path[..a], &path[b + 1..]),
                    format!("{}{}{}", &path[..a], &path[a + 1..b], &path[b + 1..]),
                ],
                _ => vec![path.clone()],
            };
            for m in &ms {
                for f in &forms {
                    out.push((m.clone(), f.clone()));
                }
            }
        }
    }
    out
}

/// The owner-only routes of design §5 (from api-v0 and decision 051 §1).
fn design_owner_only() -> Vec<R> {
    [
        ("PATCH", "/v0/decisions/{id}"),
        ("POST", "/v0/decisions/{id}/exclude"),
        ("POST", "/v0/decisions/{id}/include"),
        ("POST", "/v0/decisions/{id}/retract"),
        ("POST", "/v0/decisions/{id}/forget"),
        ("GET", "/v0/decisions/{id}/forget/preview"),
        ("POST", "/v0/decisions:backfill"),
        ("POST", "/v0/principles"),
        ("PATCH", "/v0/principles/{id}"),
        ("POST", "/v0/principles:merge"),
        ("POST", "/v0/principles/{id}:split"),
        ("DELETE", "/v0/principles/{id}"),
        ("POST", "/v0/principles/{id}/flags"),
        ("POST", "/v0/questions/{id}/answer"),
        ("PUT", "/v0/autonomy/{category}"),
        ("POST", "/v0/candidates:confirm"),
        ("POST", "/v0/candidates:edit"),
        ("POST", "/v0/candidates:reject"),
        ("POST", "/v0/compile:apply"),
        ("PUT", "/v0/training/policy"),
        ("POST", "/v0/principals/{id}:delete"),
        ("*", "/v0/tokens"),
        ("POST", "/v0/events"),
    ]
    .iter()
    .map(|(m, p)| (m.to_string(), p.to_string()))
    .collect()
}

fn ships() -> Vec<R> {
    vec![
        ("GET".into(), "/v0/health".into()),
        ("POST".into(), "/v0/turns".into()),
        // specs/E1a R11, decision 061 §1: the subset grows by one route.
        ("POST".into(), "/v0/extract".into()),
        // specs/V1 R1, decision 067: the read-only decisions view.
        ("GET".into(), "/v0/decisions".into()),
        // specs/D2a, decision 074 §2: the read-only anchor state.
        ("GET".into(), "/v0/anchor".into()),
    ]
}

/// A concrete path for a template.
fn concrete(template: &str) -> String {
    let mut out = String::new();
    let mut in_brace = false;
    for ch in template.chars() {
        match ch {
            '{' => {
                in_brace = true;
                out.push_str("x1");
            }
            '}' => in_brace = false,
            c if !in_brace => out.push(c),
            _ => {}
        }
    }
    out
}

fn as_set(v: &[(&str, &str)]) -> Vec<R> {
    v.iter()
        .map(|(m, p)| (m.to_string(), p.to_string()))
        .collect()
}

#[test]
fn every_api_v0_route_in_exactly_one_group() {
    let routes = api_v0_routes();
    assert!(routes.len() > 50, "parsed only {} routes", routes.len());
    // §4.10 Turns is part of D1 (Q6): api-v0 must name it.
    assert!(
        routes.contains(&("POST".into(), "/v0/turns".into())),
        "spec/api-v0.md has no `POST /v0/turns` (§4.10, Q6)"
    );
    let groups = [
        ("SHIPS", as_set(api::SHIPS)),
        ("OWNER_ONLY", as_set(api::OWNER_ONLY)),
        ("NOT_IN_SUBSET", as_set(api::NOT_IN_SUBSET)),
    ];
    let mut problems = Vec::new();
    for r in &routes {
        let inn: Vec<&str> = groups
            .iter()
            .filter(|(_, g)| g.contains(r))
            .map(|(n, _)| *n)
            .collect();
        if inn.len() != 1 {
            problems.push(format!("{} {} is in {:?}", r.0, r.1, inn));
        }
    }
    // No route listed twice inside a group or across groups.
    let mut seen = BTreeSet::new();
    for (n, g) in &groups {
        for r in g {
            if !seen.insert(r.clone()) {
                problems.push(format!("{} {} listed again in {n}", r.0, r.1));
            }
        }
    }
    assert!(problems.is_empty(), "route table:\n{}", problems.join("\n"));
    let ships_set: BTreeSet<R> = groups[0].1.iter().cloned().collect();
    assert_eq!(ships_set, ships().into_iter().collect(), "SHIPS (§2)");
    for r in design_owner_only() {
        assert!(
            groups[1].1.contains(&r),
            "{} {} must be OWNER_ONLY",
            r.0,
            r.1
        );
    }
    for p in ["/v0/settings", "/v0/registry"] {
        assert!(api::OWNER_ONLY_PREFIXES.contains(&p), "prefix {p}");
    }
    // `classify` agrees with the lists.
    for (n, g) in &groups {
        let want = match *n {
            "SHIPS" => Group::Ships,
            "OWNER_ONLY" => Group::OwnerOnly,
            _ => Group::NotInSubset,
        };
        for (m, p) in g {
            let methods: Vec<&str> = if m == "*" {
                vec!["GET", "POST", "PUT", "PATCH", "DELETE"]
            } else {
                vec![m.as_str()]
            };
            for m in methods {
                assert_eq!(api::classify(m, &concrete(p)), want, "{m} {p}");
            }
        }
    }
    for p in [
        "/v0/settings",
        "/v0/settings/capture",
        "/v0/registry",
        "/v0/registry/accept",
    ] {
        for m in ["GET", "POST", "PUT"] {
            assert_eq!(api::classify(m, p), Group::OwnerOnly, "{m} {p}");
        }
    }
    // spec question: `tokens.*` is read as every route under /v0/tokens.
    assert_eq!(api::classify("DELETE", "/v0/tokens/x1"), Group::OwnerOnly);
}

/// The requests of a test: one per owner-only route (every method for `*`),
/// plus routes under `/v0/settings` and `/v0/registry`.
fn owner_only_requests() -> Vec<(String, String)> {
    let mut out = Vec::new();
    for (m, p) in design_owner_only() {
        let ms: Vec<String> = if m == "*" {
            ["GET", "POST", "DELETE"].map(String::from).to_vec()
        } else {
            vec![m]
        };
        for m in ms {
            out.push((m, concrete(&p)));
        }
    }
    for p in [
        "/v0/settings",
        "/v0/settings/capture",
        "/v0/registry",
        "/v0/registry/accept",
    ] {
        for m in ["GET", "POST", "PUT"] {
            out.push((m.to_string(), p.to_string()));
        }
    }
    out
}

fn send_one(c: &mut Conn, method: &str, path: &str) -> Resp {
    // A body that would be a valid turn, a sequence number that would be
    // right: the route alone decides.
    let body = json!({"turn_id": "t-x", "host": "cc", "session_id": "s1", "project": "/work/p1", "role": "owner", "text": "x"});
    let b = (method != "GET").then_some(&body);
    c.send(&request(method, path, &[("Phrone-Seq", "1".into())], b))
}

struct Snapshot(Vec<Vec<(i64, Vec<u8>)>>);

fn snapshot(fx: &Fx, extra: &[PathBuf]) -> Snapshot {
    let mut v = vec![rows(&fx.path("global.db")), rows(&fx.path("turns.db"))];
    for p in extra {
        v.push(rows(p));
    }
    Snapshot(v)
}

#[test]
fn owner_only_routes_refused_from_verified_caller_nothing_written() {
    let mut fx = Fx::bare();
    fx.start();
    fx.stop();
    let p = project_db(&fx, "p1", 2);
    fx.start();
    let before = snapshot(&fx, std::slice::from_ref(&p));
    let reqs = owner_only_requests();
    for (m, path) in &reqs {
        // A fresh connection each time, from the genuine shim.
        let mut c = fx.conn();
        send_one(&mut c, m, path).assert_problem(403, "owner-only");
        c.close();
        // From any caller: another binary too.
        let mut c = fx.conn_other();
        send_one(&mut c, m, path).assert_problem(403, "owner-only");
        c.close();
    }
    let h = fx.health();
    assert_eq!(
        refused(&h, "owner-only"),
        2 * reqs.len() as u64,
        "{:?}",
        h.refused
    );
    assert_eq!(
        h.turns,
        Default::default(),
        "an owner-only request stored a turn"
    );
    fx.stop();
    assert!(
        snapshot(&fx, std::slice::from_ref(&p)).0 == before.0,
        "a store changed"
    );
}

#[test]
fn other_routes_not_in_subset_nothing_written() {
    let mut fx = Fx::bare();
    fx.start();
    fx.stop();
    let p = project_db(&fx, "p1", 2);
    fx.start();
    let before = snapshot(&fx, std::slice::from_ref(&p));
    let owner: BTreeSet<R> = design_owner_only().into_iter().collect();
    let mut reqs: Vec<(String, String)> = api_v0_routes()
        .into_iter()
        .filter(|r| !owner.contains(r) && !ships().contains(r))
        .map(|(m, p)| (m, concrete(&p)))
        .collect();
    for (m, p) in [
        ("GET", "/"),
        ("GET", "/v1/health"),
        ("GET", "/v0/"),
        ("GET", "/v0"),
        ("GET", "/v0/health/x"),
        ("POST", "/v0/health"),
        ("GET", "/v0/turns"),
        ("POST", "/v0/turnsx"),
        ("POST", "/v0/turns/x1"),
        ("GET", "/health"),
        ("POST", "/turns"),
    ] {
        reqs.push((m.to_string(), p.to_string()));
    }
    assert!(reqs.len() > 30);
    for (m, path) in &reqs {
        let mut c = fx.conn();
        send_one(&mut c, m, path).assert_problem(404, "not-in-subset");
        c.close();
    }
    let h = fx.health();
    assert_eq!(
        refused(&h, "not-in-subset"),
        reqs.len() as u64,
        "{:?}",
        h.refused
    );
    assert_eq!(h.turns, Default::default());
    fx.stop();
    assert!(
        snapshot(&fx, std::slice::from_ref(&p)).0 == before.0,
        "a store changed"
    );
}

#[test]
fn shipped_routes_are_served() {
    let fx = Fx::new();
    let mut c = fx.conn();
    assert_eq!(c.get("/v0/health").status, 200);
    assert_eq!(
        c.turn(&turn_body("t1", "cc", "s1", "owner", "x")).status,
        201
    );
    c.close();
}

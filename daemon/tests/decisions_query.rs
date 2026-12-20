//! specs/V1 R3 (decision 067): `phroned::decisions::parse_query`, the
//! query string of `GET /v0/decisions` (design: "Pure, unit-tested").
//!
//! Written by the test author from the spec only.
//!
//! Assumed:
//! - `parse_query` takes the whole request target (path and query, as the
//!   daemon's HTTP layer keeps it, e.g. `/v0/decisions?limit=5`), as its
//!   parameter name `target` and its doc ("the request target's query
//!   string") say.
//! - "The error names the parameter" is read as: the `Err` text contains
//!   the parameter's name.
//! - `from` is kept as sent after percent-decoding (the skeleton's doc:
//!   "as sent"); `Query::from` is not normalised.
//! - "the form E1a reads" for `from` is `YYYY-MM-DDTHH:MM:SS[.fff]Z`; a
//!   time with a numeric offset (`+01:00`) is not that form.
//!
//! Not asserted (the spec leaves them open): `+` as a space, a
//! percent-encoded parameter name, an empty `host=`, a leading zero or
//! `+` sign in `limit`, an empty query (`/v0/decisions?`).

use std::path::PathBuf;

use phroned::decisions::{ProjectSel, Query, parse_query};

const PATH: &str = "/v0/decisions";

fn q(query: &str) -> Result<Query, String> {
    parse_query(&format!("{PATH}?{query}"))
}

fn ok(query: &str) -> Query {
    q(query).unwrap_or_else(|e| panic!("{query:?} refused: {e}"))
}

/// The query is refused, and the error names `param`.
fn refused(query: &str, param: &str) {
    match q(query) {
        Ok(v) => panic!("{query:?} accepted: {v:?}"),
        Err(e) => assert!(
            e.contains(param),
            "{query:?}: the error {e:?} does not name {param:?}"
        ),
    }
}

fn defaults() -> Query {
    Query {
        all: false,
        from: None,
        project: None,
        host: None,
        limit: 100,
    }
}

// ---------------------------------------------------------------- defaults

/// R3: no query string: origin `owner_approved_proposal`, no filter,
/// limit 100.
#[test]
fn r3_no_query_gives_the_defaults() {
    assert_eq!(parse_query(PATH), Ok(defaults()));
}

/// R3: every parameter at once, in any order.
#[test]
fn r3_every_parameter() {
    let want = Query {
        all: true,
        from: Some("2026-12-10T14:02:00Z".into()),
        project: Some(ProjectSel::Dir(PathBuf::from("/work/p1"))),
        host: Some("cc".into()),
        limit: 7,
    };
    assert_eq!(
        ok("origin=all&from=2026-12-10T14:02:00Z&project=/work/p1&host=cc&limit=7"),
        want
    );
    assert_eq!(
        ok("limit=7&host=cc&project=/work/p1&from=2026-12-10T14:02:00Z&origin=all"),
        want,
        "order does not matter"
    );
}

// ---------------------------------------------------------------- origin

/// R3: `origin` is `owner_approved_proposal` (the default) or `all`.
#[test]
fn r3_origin_values() {
    assert!(ok("origin=all").all);
    assert_eq!(ok("origin=owner_approved_proposal"), defaults());
}

/// R3: any other `origin` is a bad value, naming `origin`.
#[test]
fn r3_origin_bad_values() {
    for v in [
        "origin=assistant_only",
        "origin=ALL",
        "origin=All",
        "origin=",
        "origin",
        "origin=all%20",
        "origin=owner",
    ] {
        refused(v, "origin");
    }
}

// ---------------------------------------------------------------- from

/// R3: `from` is an RFC 3339 UTC time in the form E1a reads (`…Z`, with or
/// without fraction), percent-decoded.
#[test]
fn r3_from_valid() {
    for t in [
        "2026-12-10T14:02:00Z",
        "2026-12-10T14:02:00.123Z",
        "1970-01-01T00:00:00Z",
    ] {
        assert_eq!(ok(&format!("from={t}")).from.as_deref(), Some(t), "{t}");
    }
    assert_eq!(
        ok("from=2026-12-10T14%3A02%3A00Z").from.as_deref(),
        Some("2026-12-10T14:02:00Z"),
        "percent-decoded"
    );
}

/// R3: a bad `from` is refused, naming `from`.
#[test]
fn r3_from_bad_values() {
    for v in [
        "from=",
        "from=yesterday",
        "from=2026-12-10",
        "from=2026-12-10 14:02:00Z",
        "from=2026-12-10T14:02:00",
        "from=2026-12-10T14:02:00%2B01:00",
        "from=2026-13-10T14:02:00Z",
        "from=2026-12-10T25:02:00Z",
        "from=7d",
    ] {
        refused(v, "from");
    }
}

// ---------------------------------------------------------------- project

/// R3: `project` is an absolute directory, percent-decoded; `global`
/// selects `global.db`.
#[test]
fn r3_project_dir_and_global() {
    assert_eq!(
        ok("project=/work/p1").project,
        Some(ProjectSel::Dir(PathBuf::from("/work/p1")))
    );
    assert_eq!(
        ok("project=%2Fwork%2Fmy%20project").project,
        Some(ProjectSel::Dir(PathBuf::from("/work/my project"))),
        "percent-decoded"
    );
    assert_eq!(
        ok("project=/w/%C3%A9t%C3%A9").project,
        Some(ProjectSel::Dir(PathBuf::from("/w/été"))),
        "UTF-8 after decoding"
    );
    assert_eq!(ok("project=global").project, Some(ProjectSel::Global));
}

/// R3: a relative (or empty) project is refused, naming `project`.
#[test]
fn r3_project_relative_refused() {
    for v in [
        "project=work/p1",
        "project=./p1",
        "project=p1",
        "project=~/p1",
        "project=",
        "project",
    ] {
        refused(v, "project");
    }
}

// ---------------------------------------------------------------- host

/// R3: `host`, percent-decoded.
#[test]
fn r3_host() {
    assert_eq!(ok("host=cc").host.as_deref(), Some("cc"));
    assert_eq!(
        ok("host=claude%2Dcode").host.as_deref(),
        Some("claude-code")
    );
    assert_eq!(ok("host=a%20b").host.as_deref(), Some("a b"));
}

// ---------------------------------------------------------------- limit

/// R3: `limit` 1 to 1000; the bounds are kept.
#[test]
fn r3_limit_bounds_kept() {
    assert_eq!(ok("limit=1").limit, 1);
    assert_eq!(ok("limit=1000").limit, 1000);
    assert_eq!(ok("limit=100").limit, 100);
    assert_eq!(ok("limit=999").limit, 999);
    assert_eq!(ok("limit=2").limit, 2);
}

/// R3: 0, 1001 and anything that is not a number in range are refused,
/// naming `limit`.
#[test]
fn r3_limit_out_of_bounds_refused() {
    for v in [
        "limit=0",
        "limit=1001",
        "limit=-1",
        "limit=abc",
        "limit=1.5",
        "limit=",
        "limit",
        "limit=99999999999999999999999",
        "limit=10%20",
    ] {
        refused(v, "limit");
    }
}

// ---------------------------------------------------------------- general rules

/// R3: each parameter at most once; a repeat is refused, naming it, also
/// when both values are the same.
#[test]
fn r3_repeated_parameter_refused() {
    for (v, p) in [
        ("limit=1&limit=2", "limit"),
        ("limit=5&limit=5", "limit"),
        ("host=a&host=a", "host"),
        ("host=a&host=b", "host"),
        ("origin=all&origin=all", "origin"),
        (
            "from=2026-12-10T14:02:00Z&from=2026-12-10T14:02:00Z",
            "from",
        ),
        ("project=global&project=/w", "project"),
        ("host=a&limit=3&host=a", "host"),
    ] {
        refused(v, p);
    }
}

/// R3: any other parameter is refused, naming it (also next to good ones).
#[test]
fn r3_unknown_parameter_refused() {
    for (v, p) in [
        ("zzparam=1", "zzparam"),
        ("sort=newest", "sort"),
        ("cursor=abc", "cursor"),
        ("limit=5&zzother=x", "zzother"),
        ("session_id=s1", "session_id"),
    ] {
        refused(v, p);
    }
}

/// R3: bad percent-encoding is refused, naming the parameter.
#[test]
fn r3_bad_percent_encoding_refused() {
    for (v, p) in [
        ("host=%zz", "host"),
        ("host=a%2", "host"),
        ("host=%", "host"),
        ("host=%G1", "host"),
        ("project=%2Fw%2", "project"),
        ("from=2026-12-10T14%3G02:00Z", "from"),
    ] {
        refused(v, p);
    }
}

/// R3: a value that is not UTF-8 once decoded is refused, naming the
/// parameter.
#[test]
fn r3_invalid_utf8_after_decoding_refused() {
    for (v, p) in [
        ("host=%FF", "host"),
        ("host=a%C3", "host"),
        ("host=%C3%28", "host"),
        ("project=%2Fw%2F%80", "project"),
    ] {
        refused(v, p);
    }
}

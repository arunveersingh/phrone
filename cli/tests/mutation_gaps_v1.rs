//! specs/V1: behaviours the V1 mutation run found unpinned by
//! `cli/tests/decisions.rs` (specs/V1/mutation.md). Written from the spec
//! (R3, R8, C3, C5, C7), not from the code.
//!
//! - `--since` gives the exact RFC 3339 UTC string (R8, C3): the round trip
//!   in `decisions.rs` parsed the string with its own inverse, which also
//!   accepted a month of `-1`, so wrong dates passed.
//! - The text form's layout (R8, C7): the first line is the first header,
//!   a blank line only between decisions and before the footer; an empty
//!   list prints the footer alone.
//! - The request target (R3, C3): the filters reach the query string,
//!   percent-encoded, in a fixed order; no filter gives `/v0/decisions`.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use phrone_cli::decisions::{Args, render, since_to_from, target};
use serde_json::{Value, json};

fn at_ms(ms: i64) -> SystemTime {
    if ms >= 0 {
        UNIX_EPOCH + Duration::from_millis(ms as u64)
    } else {
        UNIX_EPOCH - Duration::from_millis(ms.unsigned_abs())
    }
}

const HOUR_MS: i64 = 3_600_000;

/// R8, C3: `--since 1h` one hour after each instant gives that instant,
/// written `YYYY-MM-DDTHH:MM:SS.mmmZ`. The instants cross the edges of the
/// civil-date arithmetic: January and February (counted in the year
/// before), a leap day that ends a 400-year cycle (2000-02-29), the first
/// day of a cycle, a date more than a century into a cycle (1999), a
/// century that is not a leap year (2100), month ends, and the epoch.
#[test]
fn v1_mut_since_gives_the_exact_utc_string() {
    for (expected, ms) in [
        ("2000-02-29T12:34:56.789Z", 951_827_696_789i64),
        ("2000-03-01T00:00:00.000Z", 951_868_800_000),
        ("1999-12-31T23:59:59.999Z", 946_684_799_999),
        ("2024-01-15T08:05:09.007Z", 1_705_305_909_007),
        ("2024-02-29T00:00:00.000Z", 1_709_164_800_000),
        ("2026-10-31T10:00:00.000Z", 1_793_440_800_000),
        ("2026-11-01T10:00:00.000Z", 1_793_527_200_000),
        ("2026-12-20T09:59:00.000Z", 1_797_760_740_000),
        ("2100-03-01T00:00:00.001Z", 4_107_542_400_001),
        ("1970-01-01T00:00:00.000Z", 0),
        ("1969-12-31T23:00:00.000Z", -HOUR_MS),
    ] {
        let now = at_ms(ms + HOUR_MS);
        assert_eq!(
            since_to_from("1h", now).as_deref(),
            Ok(expected),
            "--since 1h at {ms} + 1h"
        );
    }
}

/// R8, C3: days count back whole days, across a month and a year.
#[test]
fn v1_mut_since_days_cross_month_and_year() {
    // 2026-12-20T09:59:00.000Z
    let now = at_ms(1_797_760_740_000);
    assert_eq!(
        since_to_from("20d", now).as_deref(),
        Ok("2026-11-30T09:59:00.000Z")
    );
    assert_eq!(
        since_to_from("365d", now).as_deref(),
        Ok("2025-12-20T09:59:00.000Z")
    );
    assert_eq!(
        since_to_from("3650d", now).as_deref(),
        Ok("2016-12-22T09:59:00.000Z")
    );
}

fn approved(statement: &str) -> Value {
    json!({
        "id": "dec_1",
        "store": "global",
        "recorded_at": "2026-12-10T14:02:00.000Z",
        "origin": "owner_approved_proposal",
        "state": "Proposed",
        "statement": statement,
        "approval": {"quote": "yes", "certainty": "clear", "observed": true,
                     "added_after_approval": []},
        "source": {"host": "claude-code", "session_id": "sess-9",
                   "proposal_turn": "turn-a", "reply_turn": "turn-b", "item": 0},
    })
}

fn answer(items: Vec<Value>) -> Value {
    json!({
        "decisions": items,
        "more": false,
        "left_out": {"forgotten": 0, "unreadable": 0},
        "stores_not_open": [],
    })
}

/// R8, C5, C7: one decision, every line exactly; the list starts with the
/// header and a blank line sets the footer apart.
#[test]
fn v1_mut_render_one_decision_exact_lines() {
    assert_eq!(
        render(&answer(vec![approved("x")])),
        vec![
            "2026-12-10 14:02 UTC  approved (clear)  claude-code  global",
            "  Decision: x",
            "  You said: \"yes\"",
            "  Session sess-9, turn turn-a",
            "",
            "1 decision",
        ]
    );
}

/// R8, C7: two decisions: no blank line before the first, one between
/// them, one before the footer.
#[test]
fn v1_mut_render_two_decisions_exact_lines() {
    assert_eq!(
        render(&answer(vec![approved("a"), approved("b")])),
        vec![
            "2026-12-10 14:02 UTC  approved (clear)  claude-code  global",
            "  Decision: a",
            "  You said: \"yes\"",
            "  Session sess-9, turn turn-a",
            "",
            "2026-12-10 14:02 UTC  approved (clear)  claude-code  global",
            "  Decision: b",
            "  You said: \"yes\"",
            "  Session sess-9, turn turn-a",
            "",
            "2 decisions",
        ]
    );
}

/// R8, C7: an empty list prints the footer line alone.
#[test]
fn v1_mut_render_empty_is_the_footer_alone() {
    assert_eq!(render(&answer(vec![])), vec!["0 decisions"]);
}

fn now() -> SystemTime {
    // 2026-12-20T09:59:00.000Z
    at_ms(1_797_760_740_000)
}

/// R3, C3: no filter is the bare route (all defaults).
#[test]
fn v1_mut_target_without_filters_is_the_bare_route() {
    assert_eq!(
        target(&Args::default(), now()).as_deref(),
        Ok("/v0/decisions")
    );
    let json_only = Args {
        json: true,
        ..Args::default()
    };
    assert_eq!(target(&json_only, now()).as_deref(), Ok("/v0/decisions"));
}

/// R3: every filter reaches the query; values are percent-encoded so that
/// `&`, `=`, `%`, a space and non-ASCII stay inside their parameter, while
/// unreserved characters, `/` and `:` are kept as they are.
#[test]
fn v1_mut_target_carries_every_filter_percent_encoded() {
    let a = Args {
        all: true,
        since: Some("2026-12-10T14:02:00Z".into()),
        project: Some("/work/a b&c=d%é-_.~".into()),
        host: Some("h&x=y".into()),
        limit: Some(5),
        json: false,
    };
    assert_eq!(
        target(&a, now()).as_deref(),
        Ok("/v0/decisions?origin=all&from=2026-12-10T14:02:00Z\
             &project=/work/a%20b%26c%3Dd%25%C3%A9-_.~&host=h%26x%3Dy&limit=5")
    );
}

/// R8, R3: `--since 1h` is sent as the `from` instant it counts back to;
/// `project=global` passes through.
#[test]
fn v1_mut_target_since_and_global() {
    let a = Args {
        since: Some("1h".into()),
        project: Some("global".into()),
        ..Args::default()
    };
    assert_eq!(
        target(&a, now()).as_deref(),
        Ok("/v0/decisions?from=2026-12-20T08:59:00.000Z&project=global")
    );
}

/// R8: a bad `--since` is an error, not a request.
#[test]
fn v1_mut_target_bad_since_is_an_error() {
    let a = Args {
        since: Some("7w".into()),
        ..Args::default()
    };
    assert!(target(&a, now()).is_err());
}

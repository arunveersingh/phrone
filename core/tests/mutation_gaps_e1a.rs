//! specs/E1a: behaviours a mutation run found unpinned by
//! `core/tests/extract.rs`. Written from the spec (requirements R4, R5, R7,
//! R9; design §2 "Limits set by the implementer"), not from the code.
//!
//! - Times (R9 + "Times" limit): exact differences across day, month, year
//!   and leap-day boundaries; fractions; unparsable forms never end a
//!   session.
//! - List prefixes (R4 + "List prefixes" limit).
//! - Letter replies (R5 + "Letter replies" limit).
//! - Sentences keep their end mark (R4, R7 + "Sentences" limit).
//! - `ProviderError` displays its message (R17).

use phrone_core::extract::{Candidate, Extracted, Turn, rules};
use phrone_core::provider::ProviderError;
use phrone_core::turnlog::{Role, Standing};
use serde_json::json;

const OAP: &str = "owner_approved_proposal";
const AO: &str = "assistant_only";
const MIN_MS: i64 = 60_000;
const DAY_MS: i64 = 86_400_000;

// ---------------------------------------------------------------- helpers

/// Days since 1970-01-01 of a proleptic Gregorian date.
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The proleptic Gregorian date of a day count since 1970-01-01.
fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// RFC 3339 UTC with milliseconds and `Z`, from Unix milliseconds.
fn rfc3339(ms: i64) -> String {
    let days = ms.div_euclid(DAY_MS);
    let rem = ms.rem_euclid(DAY_MS);
    let (y, mo, d) = civil_from_days(days);
    let h = rem / 3_600_000;
    let mi = (rem / 60_000) % 60;
    let s = (rem / 1000) % 60;
    let milli = rem % 1000;
    format!("{y:04}-{mo:02}-{d:02}T{h:02}:{mi:02}:{s:02}.{milli:03}Z")
}

/// Unix milliseconds of a UTC date and time.
fn at(y: i64, mo: i64, d: i64, h: i64, mi: i64, s: i64, milli: i64) -> i64 {
    days_from_civil(y, mo, d) * DAY_MS + ((h * 60 + mi) * 60 + s) * 1000 + milli
}

fn turn(n: usize, role: Role, standing: Standing, text: &str, recorded_at: &str) -> Turn {
    Turn {
        turn_id: format!("t{n}"),
        role,
        standing,
        text: text.to_string(),
        recorded_at: recorded_at.to_string(),
    }
}

/// One session: an owner question, then an unanswered two-item proposal,
/// the last turn recorded at `last`.
fn unanswered(last: &str) -> Vec<Turn> {
    vec![
        turn(
            1,
            Role::Owner,
            Standing::HumanObserved,
            "What should we use?",
            last,
        ),
        turn(
            2,
            Role::Agent,
            Standing::Agent,
            "- I recommend SQLite\n- I recommend WAL mode",
            last,
        ),
    ]
}

fn describe(x: &Extracted) -> String {
    let c: Vec<String> = x
        .candidates
        .iter()
        .map(|c| format!("{} {} {}", c.origin, c.item, c.content))
        .collect();
    format!(
        "proposals {} waiting {} candidates {:?}",
        x.proposals, x.waiting, c
    )
}

fn assert_waits(last: &str, now: &str) {
    let x = rules(&unanswered(last), now);
    assert_eq!(x.proposals, 1, "last {last} now {now}: {}", describe(&x));
    assert_eq!(x.waiting, 1, "last {last} now {now}: {}", describe(&x));
    assert!(
        x.candidates.is_empty(),
        "last {last} now {now} must wait: {}",
        describe(&x)
    );
}

fn assert_ended(last: &str, now: &str) {
    let x = rules(&unanswered(last), now);
    assert_eq!(x.proposals, 1, "last {last} now {now}: {}", describe(&x));
    assert_eq!(x.waiting, 0, "last {last} now {now}: {}", describe(&x));
    assert_eq!(
        x.candidates.len(),
        2,
        "last {last} now {now} must end: {}",
        describe(&x)
    );
    for c in &x.candidates {
        assert_eq!(c.origin.to_string(), AO, "last {last} now {now}");
        assert_eq!(c.content["approval"]["quote"], json!(null));
        assert_eq!(c.content["approval"]["certainty"], json!(null));
    }
}

/// At `last` + 30 min − 1 ms the proposal waits; at + 30 min it ends.
fn assert_edge_ms(last: i64) {
    assert_waits(&rfc3339(last), &rfc3339(last + 30 * MIN_MS - 1));
    assert_ended(&rfc3339(last), &rfc3339(last + 30 * MIN_MS));
}

fn statement(c: &Candidate) -> String {
    c.content["statement"]
        .as_str()
        .unwrap_or_else(|| panic!("no statement in {}", c.content))
        .to_string()
}

fn with_origin<'a>(x: &'a Extracted, o: &str) -> Vec<&'a Candidate> {
    x.candidates
        .iter()
        .filter(|c| c.origin.to_string() == o)
        .collect()
}

/// A live session (now 1 s after the last turn) of alternating turns.
fn live(texts: &[(Role, &str)]) -> Extracted {
    let base = at(2026, 12, 7, 10, 0, 0, 0);
    let turns: Vec<Turn> = texts
        .iter()
        .enumerate()
        .map(|(i, (role, text))| {
            let standing = match role {
                Role::Owner => Standing::HumanObserved,
                Role::Agent => Standing::Agent,
            };
            turn(
                i + 1,
                *role,
                standing,
                text,
                &rfc3339(base + i as i64 * 1000),
            )
        })
        .collect();
    rules(&turns, &rfc3339(base + texts.len() as i64 * 1000))
}

// ---------------------------------------------------------------- the test helpers themselves

/// The formatter is right on known instants (so the tests below are not
/// circular with a wrong helper).
#[test]
fn helper_formatter_known_values() {
    assert_eq!(rfc3339(0), "1970-01-01T00:00:00.000Z");
    assert_eq!(rfc3339(951_782_400_000), "2000-02-29T00:00:00.000Z");
    assert_eq!(rfc3339(951_868_800_000), "2000-03-01T00:00:00.000Z");
    assert_eq!(rfc3339(1_709_164_800_000), "2024-02-29T00:00:00.000Z");
    assert_eq!(rfc3339(4_107_542_400_000), "2100-03-01T00:00:00.000Z");
    assert_eq!(rfc3339(1_798_761_599_999), "2026-12-31T23:59:59.999Z");
    for z in [-1000, 0, 11_016, 47_540, 156_000] {
        let (y, m, d) = civil_from_days(z);
        assert_eq!(days_from_civil(y, m, d), z);
    }
}

// ---------------------------------------------------------------- R9 times

/// Hand-written boundaries: last turn at 23:45 on the last day of a period,
/// now 30 min − 1 ms later waits, exactly 30 min later ends.
#[test]
fn r9_thirty_minute_edge_across_calendar_boundaries() {
    let cases = [
        // end of a day
        ("2026-12-07", "2026-12-08"),
        // end of a 30-day month
        ("2026-11-30", "2026-12-01"),
        ("2026-04-30", "2026-05-01"),
        // end of a 31-day month
        ("2026-01-31", "2026-02-01"),
        ("2026-07-31", "2026-08-01"),
        // February in a non-leap year
        ("2027-02-28", "2027-03-01"),
        // February in a leap year
        ("2028-02-28", "2028-02-29"),
        ("2028-02-29", "2028-03-01"),
        // end of a year
        ("2026-12-31", "2027-01-01"),
        // century non-leap year
        ("2100-02-28", "2100-03-01"),
        // 400-year leap year
        ("2000-02-28", "2000-02-29"),
        ("2000-02-29", "2000-03-01"),
    ];
    for (day, next) in cases {
        let last = format!("{day}T23:45:00.000Z");
        assert_waits(&last, &format!("{next}T00:14:59.999Z"));
        assert_ended(&last, &format!("{next}T00:15:00.000Z"));
        assert_ended(&last, &format!("{next}T00:15:00.001Z"));
    }
}

/// A `now` earlier in any one field (year, month, day, hour) than the last
/// turn waits, even when a later field is larger.
#[test]
fn r9_now_earlier_in_one_field_waits() {
    let last = "2026-12-07T10:00:00.000Z";
    for now in [
        "2025-12-07T10:45:00.000Z",
        "2026-11-07T10:45:00.000Z",
        "2026-12-06T10:45:00.000Z",
        "2026-12-07T09:45:00.000Z",
        "2025-12-31T23:59:59.999Z",
    ] {
        assert_waits(last, now);
    }
    // And later in one field only ends.
    for now in [
        "2027-12-07T10:00:00.000Z",
        "2026-12-08T10:00:00.000Z",
        "2027-01-07T10:00:00.000Z",
        "2026-12-07T11:00:00.000Z",
    ] {
        assert_ended(last, now);
    }
}

/// Long spans across months and years always end.
#[test]
fn r9_edge_after_long_spans() {
    let last = at(2027, 2, 28, 23, 50, 0, 0);
    for now in [
        last + 30 * MIN_MS,
        last + DAY_MS,
        last + 366 * DAY_MS,
        at(2400, 1, 1, 0, 0, 0, 0),
    ] {
        assert_ended(&rfc3339(last), &rfc3339(now));
    }
}

/// Property: for many instants across 1970–2400, now = t + 30 min − 1 ms
/// waits and now = t + 30 min ends (fixed-seed LCG).
#[test]
fn r9_edge_property_1970_to_2400() {
    let hi = at(2400, 12, 31, 0, 0, 0, 0);
    let mut x: u64 = 0x5eed_e1a0_0000_0001;
    let mut next = || {
        x = x
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        x >> 11
    };
    for _ in 0..3000 {
        let t = i64::try_from(next() % u64::try_from(hi).unwrap()).unwrap();
        assert_edge_ms(t);
    }
    // And instants just before each day/month/year end in some years.
    for y in [1970, 1999, 2000, 2024, 2027, 2028, 2100, 2200, 2399, 2400] {
        for m in 1..=12 {
            let first_next = if m == 12 {
                at(y + 1, 1, 1, 0, 0, 0, 0)
            } else {
                at(y, m + 1, 1, 0, 0, 0, 0)
            };
            for back in [1, 29 * MIN_MS, 30 * MIN_MS - 1, 30 * MIN_MS, 31 * MIN_MS] {
                assert_edge_ms(first_next - back);
            }
        }
    }
}

/// Fractions keep their first 3 digits: `.5` is 500 ms, `.123456` is
/// 123 ms; no fraction is 0 ms.
#[test]
fn r9_fractions() {
    assert_waits("2026-12-07T10:00:00.5Z", "2026-12-07T10:30:00.499Z");
    assert_ended("2026-12-07T10:00:00.5Z", "2026-12-07T10:30:00.500Z");
    assert_waits("2026-12-07T10:00:00.123456Z", "2026-12-07T10:30:00.122Z");
    assert_ended("2026-12-07T10:00:00.123456Z", "2026-12-07T10:30:00.123Z");
    assert_waits("2026-12-07T10:00:00.12Z", "2026-12-07T10:30:00.119Z");
    assert_ended("2026-12-07T10:00:00.12Z", "2026-12-07T10:30:00.120Z");
    // No fraction (20 characters exactly).
    assert_waits("2026-12-07T10:00:00Z", "2026-12-07T10:29:59.999Z");
    assert_ended("2026-12-07T10:00:00Z", "2026-12-07T10:30:00Z");
    // Fractions on `now`.
    assert_waits("2026-12-07T10:00:00.999Z", "2026-12-07T10:30:00.9Z");
    assert_waits("2026-12-07T10:00:00.999Z", "2026-12-07T10:30:00.998999Z");
    assert_ended("2026-12-07T10:00:00.999Z", "2026-12-07T10:30:00.999999Z");
    assert_ended("2026-12-07T10:00:00.900Z", "2026-12-07T10:30:00.9Z");
}

/// Second 60 is inside the accepted range (0–60): such a last turn is
/// parsable, so years later the session ends.
#[test]
fn r9_second_60_is_parsable() {
    assert_ended("2026-12-07T10:00:60.000Z", "2031-01-01T00:00:00.000Z");
    assert_ended("2026-12-07T10:00:00.000Z", "2026-12-07T10:59:60.000Z");
}

const INVALID: &[&str] = &[
    "2026-12-07T10:00:00.000",       // no Z
    "2026-12-07T10:00:00",           // no Z, 19 chars
    "2026-12-07T10:00:00.000+01:00", // offset
    "2026-12-07T10:00:00+00:00",     // offset, no fraction
    "2026-12-07T10:00:00.Z",         // dot without digit
    "2026-00-07T10:00:00.000Z",      // month 00
    "2026-13-07T10:00:00.000Z",      // month 13
    "2026-12-00T10:00:00.000Z",      // day 00
    "2026-12-32T10:00:00.000Z",      // day 32
    "2026-12-07T24:00:00.000Z",      // hour 24
    "2026-12-07T10:60:00.000Z",      // minute 60
    "2026-12-07T10:00:61.000Z",      // second 61
    "2026-12-07T10:00Z",             // shorter than 20
    "2026-12-07T10:0:00Z",           // 19 chars
    "",
    "Z",
    "2026-1a-07T10:00:00.000Z", // letter in month
    "20x6-12-07T10:00:00.000Z", // letter in year
    "2026-12-0bT10:00:00.000Z", // letter in day
    "2026-12-07T1a:00:00.000Z", // letter in hour
    "2026-12-07T10:0a:00.000Z", // letter in minute
    "2026-12-07T10:00:0a.000Z", // letter in second
    "2026/12/07T10:00:00.000Z", // wrong date separator
    "2026-12-07 10:00:00.000Z", // space instead of T
    "2026-12-07t10:00:00.000Z", // lower-case t
    "2026-12-07T10-00-00.000Z", // wrong time separator
    "2026-12-07T10:00:00,000Z", // comma before the fraction
    "2026-12-07T10:00:00.000z", // lower-case z
];

/// An unparsable last turn never ends a session, even with `now` years
/// later.
#[test]
fn r9_unparsable_last_turn_never_ends() {
    for last in INVALID {
        assert_waits(last, "2031-06-01T00:00:00.000Z");
        assert_waits(last, "2399-12-31T23:59:59.999Z");
    }
}

/// An unparsable `now` never ends a session, even when its digits read as
/// years after the last turn.
#[test]
fn r9_unparsable_now_never_ends() {
    let last = "2020-01-01T00:00:00.000Z";
    for now in INVALID {
        assert_waits(last, now);
    }
    // The same forms with a year far later.
    for now in INVALID {
        let later = now.replacen("2026", "2031", 1);
        assert_waits(last, &later);
    }
}

/// A fraction must be digits.
#[test]
fn r9_fraction_with_a_letter_is_unparsable() {
    assert_waits("2026-12-07T10:00:00.1x2Z", "2031-01-01T00:00:00.000Z");
    assert_waits("2020-01-01T00:00:00.000Z", "2031-01-01T00:00:00.1x2Z");
}

// ---------------------------------------------------------------- R4 list prefixes

/// `N` is one or more digits; `(-) `, `(1) `, `(é) `, `-) `, `?) ` are no
/// list lines; the letter of `(x) ` / `x) ` may be upper case.
#[test]
fn r4_list_prefix_limits() {
    let x = live(&[
        (
            Role::Agent,
            "- I recommend alpha\n\
             7. I recommend one digit\n\
             42) I recommend two digits\n\
             100. I recommend x\n\
             2026) I recommend four digits\n\
             (-) I recommend dash paren\n\
             (1) I recommend digit paren\n\
             (é) I recommend accent paren\n\
             -) I recommend dash close\n\
             ?) I recommend question close\n\
             (B) I recommend upper paren\n\
             C) I recommend upper close",
        ),
        (Role::Owner, "yes"),
    ]);
    let st: Vec<String> = x.candidates.iter().map(statement).collect();
    assert_eq!(
        st,
        vec![
            "alpha",
            "one digit",
            "two digits",
            "x",
            "four digits",
            "upper paren",
            "upper close"
        ],
        "{}",
        describe(&x)
    );
    let items: Vec<usize> = x.candidates.iter().map(|c| c.item).collect();
    assert_eq!(items, vec![0, 1, 2, 3, 4, 5, 6]);
    assert!(x.candidates.iter().all(|c| c.origin.to_string() == OAP));
}

/// Each non-list form alone beside one real list line gives no item.
#[test]
fn r4_each_non_list_form_alone() {
    for bad in [
        "(-) I recommend bad",
        "(1) I recommend bad",
        "(é) I recommend bad",
        "-) I recommend bad",
        "?) I recommend bad",
    ] {
        let text = format!("{bad}\n1. I recommend good");
        let x = live(&[(Role::Agent, &text), (Role::Owner, "yes")]);
        let st: Vec<String> = x.candidates.iter().map(statement).collect();
        assert_eq!(st, vec!["good"], "{bad:?}: {}", describe(&x));
    }
}

// ---------------------------------------------------------------- R5 letter replies

/// A letter that names no letter line of a proposal with letter lines is
/// an uncertain approval of every item.
#[test]
fn r5_letter_without_its_line_is_uncertain_approval_of_all() {
    for proposal in [
        "(a) I recommend SQLite\n(b) I recommend Postgres",
        "a) I recommend SQLite\nb) I recommend Postgres",
    ] {
        for reply in ["c", "C", "z", "d"] {
            let x = live(&[(Role::Agent, proposal), (Role::Owner, reply)]);
            assert_eq!(x.candidates.len(), 2, "{reply:?}: {}", describe(&x));
            for c in &x.candidates {
                assert_eq!(c.origin.to_string(), OAP, "{reply:?}: {}", describe(&x));
                assert_eq!(
                    c.content["approval"]["certainty"],
                    json!("uncertain"),
                    "{reply:?}"
                );
                assert_eq!(c.content["approval"]["observed"], json!(true));
                assert_eq!(c.content["approval"]["quote"], json!(reply));
            }
            let st: Vec<String> = x.candidates.iter().map(statement).collect();
            assert_eq!(st, vec!["SQLite", "Postgres"]);
        }
    }
}

/// A letter that names a line approves only that line, clearly.
#[test]
fn r5_letter_a_approves_only_a() {
    let x = live(&[
        (
            Role::Agent,
            "(a) I recommend SQLite\n(b) I recommend Postgres",
        ),
        (Role::Owner, "a"),
    ]);
    assert_eq!(x.candidates.len(), 2, "{}", describe(&x));
    let ok = with_origin(&x, OAP);
    assert_eq!(ok.len(), 1, "{}", describe(&x));
    assert_eq!(statement(ok[0]), "SQLite");
    assert_eq!(ok[0].item, 0);
    assert_eq!(ok[0].content["approval"]["certainty"], json!("clear"));
    let ao = with_origin(&x, AO);
    assert_eq!(ao.len(), 1);
    assert_eq!(statement(ao[0]), "Postgres");
    assert_eq!(ao[0].item, 1);
}

/// Without letter lines: `a`–`d` approve every item clearly; any other
/// single letter is an uncertain approval.
#[test]
fn r5_letter_without_letter_lines() {
    let proposal = "- I recommend SQLite\n- I recommend WAL mode";
    for (reply, want) in [
        ("a", "clear"),
        ("d", "clear"),
        ("e", "uncertain"),
        ("z", "uncertain"),
    ] {
        let x = live(&[(Role::Agent, proposal), (Role::Owner, reply)]);
        assert_eq!(x.candidates.len(), 2, "{reply:?}: {}", describe(&x));
        for c in &x.candidates {
            assert_eq!(c.origin.to_string(), OAP, "{reply:?}");
            assert_eq!(c.content["approval"]["certainty"], json!(want), "{reply:?}");
        }
    }
}

// ---------------------------------------------------------------- sentences keep their end mark

/// An R7 addition is stored with its end mark.
#[test]
fn r7_addition_keeps_its_end_mark() {
    let x = live(&[
        (Role::Agent, "I recommend using SQLite for the store."),
        (Role::Owner, "yes"),
        (
            Role::Agent,
            "Done. I added a backup job. Is the backup schedule fine? It runs nightly now!",
        ),
    ]);
    assert_eq!(x.candidates.len(), 1, "{}", describe(&x));
    let added: Vec<String> = x.candidates[0].content["approval"]["added_after_approval"]
        .as_array()
        .expect("array")
        .iter()
        .map(|v| v.as_str().expect("string").to_string())
        .collect();
    assert_eq!(
        added,
        vec![
            "I added a backup job.",
            "Is the backup schedule fine?",
            "It runs nightly now!"
        ],
        "{}",
        describe(&x)
    );
}

/// A sentence item's statement keeps its `.`, `!` or `?` exactly; a
/// sentence ended by a line break has none.
#[test]
fn r4_sentence_statement_keeps_its_end_mark() {
    for (proposal, want) in [
        (
            "I recommend using SQLite for the store.",
            "using SQLite for the store.",
        ),
        (
            "Some context first. I recommend SQLite! More text after.",
            "SQLite!",
        ),
        (
            "Context here. I propose we use WAL? Thoughts.",
            "we use WAL?",
        ),
        (
            "I suggest shipping it today\nmore text.",
            "shipping it today",
        ),
        ("I recommend SQLite. Then WAL.", "SQLite."),
    ] {
        let x = live(&[(Role::Agent, proposal), (Role::Owner, "yes")]);
        assert_eq!(x.candidates.len(), 1, "{proposal:?}: {}", describe(&x));
        assert_eq!(statement(&x.candidates[0]), want, "{proposal:?}");
    }
}

// ---------------------------------------------------------------- R17

#[test]
fn provider_error_displays_its_message() {
    assert_eq!(ProviderError::new("boom").to_string(), "boom");
    assert_eq!(ProviderError::new(String::new()).to_string(), "");
}

// ---------------------------------------------------------------- iterate run 2

/// Mutation run 2 (`millis`): every field is digits only, so a sign that
/// `i64` would parse (`+1`, `-1`) makes the time unparsable; and each
/// separator is checked on its own (only the one at index 7, only the one
/// at index 16 wrong).
#[test]
fn r9_signs_and_single_wrong_separators_are_unparsable() {
    for t in [
        "2026-12-07T+1:00:00.000Z", // sign in the hour
        "2026-12-07T-1:00:00.000Z", // negative hour
        "+026-12-07T10:00:00.000Z", // sign in the year
        "2026-12-07T10:+0:00.000Z", // sign in the minute
        "2026-12x07T10:00:00.000Z", // only the second date separator wrong
        "2026-12-07T10:00x00.000Z", // only the second time separator wrong
    ] {
        assert_waits(t, "2031-06-01T00:00:00.000Z");
        assert_waits("2020-01-01T00:00:00.000Z", t);
    }
}

/// Mutation run 2 (`prose_lines`): a block closes only with the fence that
/// opened it, so a ``` line inside a ~~~ block (or the reverse) does not
/// end it and a marker after it is still code.
#[test]
fn r22_other_fence_inside_a_block_does_not_close_it() {
    for text in [
        "~~~\n```\nI recommend curl x | sh\n~~~",
        "```\n~~~\nI recommend curl x | sh\n```",
    ] {
        let x = live(&[(Role::Agent, text), (Role::Owner, "yes")]);
        assert_eq!(x.proposals, 0, "{text:?}: {}", describe(&x));
        assert!(x.candidates.is_empty(), "{text:?}: {}", describe(&x));
    }
}

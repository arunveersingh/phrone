//! specs/V1 R8 (`phrone decisions`) and R9 (terminal safety; T5, decision
//! 057 §1), decision 067, 060 §4.
//!
//! Written by the test author from the spec only.
//!
//! `since_to_from` and `render` are called directly on hand-built inputs;
//! the binary cargo builds for tests is run with temp homes for usage
//! errors and a daemon that is down. Tests that need a bound socket
//! (`Daemon::start`) are owner-run, as in `extract.rs` and
//! `binary_owner.rs` (the sandbox refuses the bind, decision Q11):
//!   cargo test -p phrone --test decisions -- --ignored --test-threads=1
//!
//! Assumed (the spec shows the text form but leaves these open):
//! - The header line of an observed approval is exactly as R8 shows it:
//!   `<YYYY-MM-DD HH:MM> UTC  approved (<certainty>)  <host>  <store>`
//!   (two spaces between the parts); the time is `recorded_at` in UTC to
//!   the minute (only times with 0 seconds are used, so truncating or
//!   rounding agree).
//! - `, not observed`: only "the header contains `approved (<certainty>`
//!   and `, not observed`" is asserted, not where the `)` goes.
//! - "Also done after approval: <each ..., one per line>": a line starts
//!   with `  Also done after approval: `, and each sentence is on a line of
//!   its own, in order. Nothing is asserted for an empty list.
//! - The footer comes after the last decision; its parts are asserted as
//!   text in the footer lines, not their line split or separators. The
//!   left-out part appears only when something was left out, the
//!   stores-not-open part only when the list is not empty.
//! - `<n> decisions` counts the decisions listed.
//! - R9's "the field's indent": a continuation line starts with at least
//!   the block's two-space indent; it is a line of its own (no element of
//!   `render`'s output holds a line break).
//! - Each control character becomes exactly one `?`.
//! - A usage error: exit 2, nothing on stdout, something on stderr (R8
//!   names no text for it).
//! - `--since` with an RFC 3339 time passes it through unchanged; a time
//!   that is not a valid UTC date-time (`2026-13-10…`, an offset) is
//!   refused.
//!
//! Not tested (spec open): U+0085 (NEL) and `\r` as line breaks; plural of
//! `1 decisions`.

use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use phrone_cli::decisions::{Args, render, run, since_to_from};
use serde_json::{Value, json};

const EXE: &str = env!("CARGO_BIN_EXE_phrone");
const MASTER: [u8; 32] = [7; 32];

/// One spawn of `phrone` at a time in this file (see `hook.rs`).
static SPAWN: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn one_at_a_time() -> std::sync::MutexGuard<'static, ()> {
    SPAWN.lock().unwrap_or_else(|e| e.into_inner())
}

fn home() -> tempfile::TempDir {
    // Short prefix: `<home>/run/phrone.sock` must fit `sun_path`.
    tempfile::Builder::new()
        .prefix("pxd-")
        .tempdir()
        .expect("temp dir")
}

/// `phrone <args>` in `cwd`, stdin closed, HOME a throwaway folder.
fn run_in(cwd: Option<&Path>, args: &[&str]) -> Output {
    let _one = one_at_a_time();
    let scratch = home();
    let mut cmd = Command::new(EXE);
    cmd.args(args)
        .env_remove("PHRONE_HOME")
        .env_remove("CLAUDE_PROJECT_DIR")
        .env("HOME", scratch.path())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(d) = cwd {
        cmd.current_dir(d);
    }
    cmd.output().expect("run phrone")
}

fn phrone(args: &[&str]) -> Output {
    run_in(None, args)
}

fn decisions_args<'a>(home: &'a str, extra: &[&'a str]) -> Vec<&'a str> {
    let mut a = vec!["decisions"];
    a.extend_from_slice(extra);
    a.push("--home");
    a.push(home);
    a
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

fn stdout(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

/// Exit 2, nothing on stdout, a reason on stderr.
fn assert_usage(o: &Output, what: &str) {
    assert_eq!(
        o.status.code(),
        Some(2),
        "{what}: {:?} stdout {:?} stderr {:?}",
        o.status,
        stdout(o),
        stderr(o)
    );
    assert!(o.stdout.is_empty(), "{what}: stdout {:?}", stdout(o));
    assert!(!stderr(o).trim().is_empty(), "{what}: no reason on stderr");
}

/// Exit 1, nothing on stdout, exactly one `phrone: decisions: <reason>`.
fn assert_failed(o: &Output, what: &str) {
    assert_eq!(
        o.status.code(),
        Some(1),
        "{what}: {:?} {}",
        o.status,
        stderr(o)
    );
    assert!(o.stdout.is_empty(), "{what}: stdout {:?}", stdout(o));
    let err = stderr(o);
    let lines: Vec<&str> = err.lines().collect();
    assert_eq!(lines.len(), 1, "{what}: stderr {err:?}");
    let reason = lines[0]
        .strip_prefix("phrone: decisions: ")
        .unwrap_or_else(|| panic!("{what}: stderr {err:?}"));
    assert!(!reason.trim().is_empty(), "{what}: no reason in {err:?}");
}

/// Milliseconds since the epoch of an RFC 3339 UTC time
/// (`YYYY-MM-DDTHH:MM:SS[.f]Z`); panics on any other form.
fn millis(s: &str) -> i64 {
    let bad = || panic!("not an RFC 3339 UTC time: {s:?}");
    if s.len() < 20 || !s.ends_with('Z') || &s[10..11] != "T" || &s[4..5] != "-" {
        bad();
    }
    let n = |r: std::ops::Range<usize>| -> i64 { s[r].parse().unwrap_or_else(|_| bad()) };
    let (y, mo, d) = (n(0..4), n(5..7), n(8..10));
    let (h, mi, sec) = (n(11..13), n(14..16), n(17..19));
    let frac = &s[19..s.len() - 1];
    let ms = match frac.strip_prefix('.') {
        Some(f) if !f.is_empty() => format!("{:0<3}", &f[..f.len().min(3)])
            .parse::<i64>()
            .unwrap_or_else(|_| bad()),
        None if frac.is_empty() => 0,
        _ => bad(),
    };
    let y = if mo <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (mo + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    ((days * 24 + h) * 60 + mi) * 60_000 + sec * 1000 + ms
}

// ---------------------------------------------------------------- R8 usage

/// R8: a bad command line exits 2 (and never reaches the daemon: the home
/// gets nothing).
#[test]
fn r8_usage_errors_exit_2() {
    let h = home();
    let hs = h.path().to_string_lossy().into_owned();
    for (extra, what) in [
        (vec!["--limit", "0"], "--limit 0"),
        (vec!["--limit", "1001"], "--limit 1001"),
        (vec!["--limit", "abc"], "--limit abc"),
        (vec!["--limit", "-1"], "--limit -1"),
        (vec!["--limit"], "--limit without a value"),
        (vec!["--since", "0d"], "--since 0d"),
        (vec!["--since", "3651d"], "--since 3651d"),
        (vec!["--since", "87601h"], "--since 87601h"),
        (vec!["--since", "garbage"], "--since garbage"),
        (vec!["--since", "7w"], "--since 7w"),
        (vec!["--since"], "--since without a value"),
        (vec!["--host"], "--host without a value"),
        (vec!["--project"], "--project without a value"),
        (vec!["--bogus"], "unknown flag"),
        (vec!["--session", "s1"], "a flag of another command"),
        (vec!["stray"], "a stray argument"),
    ] {
        assert_usage(&phrone(&decisions_args(&hs, &extra)), what);
    }
    assert_usage(&phrone(&["decisions", "--home"]), "--home without a value");
    for f in ["global.db", "turns.db", "keys.db"] {
        assert!(!h.path().join(f).exists(), "{f} created by a usage error");
    }
}

// ---------------------------------------------------------------- R8 daemon down

/// R8: the daemon cannot be reached → exit 1, `phrone: decisions:
/// <reason>` on stderr, at once; the CLI opens no store.
#[test]
fn r8_daemon_down_exits_1() {
    let h = home();
    let hs = h.path().to_string_lossy().into_owned();
    for extra in [
        vec![],
        vec!["--json"],
        vec!["--all", "--since", "7d", "--limit", "5"],
        vec!["--project", "global", "--host", "cc"],
        vec!["--since", "2026-12-10T14:02:00Z"],
    ] {
        let started = Instant::now();
        let o = phrone(&decisions_args(&hs, &extra));
        assert_failed(&o, &format!("daemon down {extra:?}"));
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "no daemon must fail at once, not wait out the 30 s deadline"
        );
    }
    for f in ["global.db", "turns.db", "keys.db"] {
        assert!(!h.path().join(f).exists(), "{f} created by the CLI");
    }
}

/// R8: `run` with no daemon: code 1, one `phrone: decisions:` line, no
/// stdout.
#[test]
fn r8_run_without_daemon_reports_failure() {
    let h = home();
    let r = run(h.path(), &Args::default());
    assert_eq!(r.code, 1, "{:?}", r.err);
    assert!(r.out.is_empty(), "{:?}", r.out);
    assert_eq!(r.err.len(), 1, "{:?}", r.err);
    assert!(r.err[0].starts_with("phrone: decisions: "), "{:?}", r.err);
}

// ---------------------------------------------------------------- R8 --since

fn now() -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(1_765_000_000)
}

const NOW_MS: i64 = 1_765_000_000_000;

fn since_ok(s: &str) -> String {
    since_to_from(s, now()).unwrap_or_else(|e| panic!("--since {s:?} refused: {e}"))
}

/// R8: `<n>d` and `<n>h` count back from the given clock; the result is an
/// RFC 3339 UTC time.
#[test]
fn r8_since_days_and_hours() {
    for (s, back_ms) in [
        ("7d", 7 * 86_400_000),
        ("1d", 86_400_000),
        ("3650d", 3650 * 86_400_000),
        ("24h", 86_400_000),
        ("1h", 3_600_000),
        ("87600h", 87_600 * 3_600_000),
    ] {
        let from = since_ok(s);
        assert_eq!(millis(&from), NOW_MS - back_ms, "--since {s} → {from}");
    }
}

/// R8: an RFC 3339 UTC time passes through unchanged.
#[test]
fn r8_since_rfc3339_passes_through() {
    for t in [
        "2026-12-10T14:02:00Z",
        "2026-12-10T14:02:00.123Z",
        "2020-01-01T00:00:00Z",
    ] {
        assert_eq!(since_ok(t), t);
    }
}

/// R8: out of bounds (n 1 to 3650 days, 1 to 87600 hours) or not one of
/// the forms is refused.
#[test]
fn r8_since_bounds_and_garbage_refused() {
    for s in [
        "0d",
        "3651d",
        "0h",
        "87601h",
        "99999999999999999999d",
        "",
        "d",
        "h",
        "7",
        "7w",
        "7m",
        "-7d",
        "7 d",
        " 7d",
        "7d ",
        "1.5d",
        "seven days",
        "2026-12-10",
        "2026-12-10T14:02:00",
        "2026-12-10T14:02:00+01:00",
        "2026-13-10T14:02:00Z",
    ] {
        assert!(
            since_to_from(s, now()).is_err(),
            "--since {s:?} accepted: {:?}",
            since_to_from(s, now())
        );
    }
}

// ---------------------------------------------------------------- R8 render

fn item(origin: &str, at: &str, store: &str, statement: &str, approval: Value) -> Value {
    json!({
        "id": "dec_1",
        "store": store,
        "recorded_at": at,
        "origin": origin,
        "state": "Proposed",
        "statement": statement,
        "approval": approval,
        "source": {"host": "claude-code", "session_id": "sess-9",
                   "proposal_turn": "turn-a", "reply_turn": "turn-b", "item": 0},
    })
}

fn approval(quote: &str, certainty: &str, observed: bool, added: &[&str]) -> Value {
    json!({"quote": quote, "certainty": certainty, "observed": observed,
           "added_after_approval": added})
}

fn no_approval() -> Value {
    json!({"quote": null, "certainty": null, "observed": null, "added_after_approval": []})
}

fn answer(
    items: Vec<Value>,
    more: bool,
    forgotten: u64,
    unreadable: u64,
    not_open: &[&str],
) -> Value {
    json!({
        "decisions": items,
        "more": more,
        "left_out": {"forgotten": forgotten, "unreadable": unreadable},
        "stores_not_open": not_open,
    })
}

const AT: &str = "2026-12-10T14:02:00.000Z";

fn line_index(lines: &[String], pred: impl Fn(&str) -> bool, what: &str) -> usize {
    lines
        .iter()
        .position(|l| pred(l))
        .unwrap_or_else(|| panic!("no {what} line in {lines:#?}"))
}

/// The footer: the lines after the last decision's `Session` line (all
/// lines when nothing is listed), joined.
fn footer(lines: &[String]) -> String {
    let start = lines
        .iter()
        .rposition(|l| l.starts_with("  Session "))
        .map(|i| i + 1)
        .unwrap_or(0);
    lines[start..].join("\n")
}

fn no_control(lines: &[String]) {
    for l in lines {
        assert!(
            !l.chars().any(char::is_control),
            "a control character is printed: {l:?}"
        );
    }
}

/// R8: an approved (clear, observed) decision: header, Decision, You said,
/// Session lines, in that order.
#[test]
fn r8_render_approved_clear() {
    let a = answer(
        vec![item(
            "owner_approved_proposal",
            AT,
            "global",
            "use WAL mode",
            approval("yes", "clear", true, &[]),
        )],
        false,
        0,
        0,
        &[],
    );
    let lines = render(&a);
    let h = line_index(&lines, |l| l.contains(" UTC "), "header");
    assert_eq!(
        lines[h],
        "2026-12-10 14:02 UTC  approved (clear)  claude-code  global"
    );
    assert!(!lines[h].contains("not observed"), "{}", lines[h]);
    let d = line_index(&lines, |l| l.starts_with("  Decision: "), "Decision");
    assert_eq!(lines[d], "  Decision: use WAL mode");
    let y = line_index(&lines, |l| l.starts_with("  You said: "), "You said");
    assert_eq!(lines[y], "  You said: \"yes\"");
    let s = line_index(&lines, |l| l.starts_with("  Session "), "Session");
    assert_eq!(lines[s], "  Session sess-9, turn turn-a");
    assert!(h < d && d < y && y < s, "order: {lines:#?}");
    no_control(&lines);
}

/// R8: `approved (uncertain)`.
#[test]
fn r8_render_approved_uncertain() {
    let a = answer(
        vec![item(
            "owner_approved_proposal",
            AT,
            "/work/p1",
            "cache the index",
            approval("ok I guess", "uncertain", true, &[]),
        )],
        false,
        0,
        0,
        &[],
    );
    let lines = render(&a);
    let h = line_index(&lines, |l| l.contains(" UTC "), "header");
    assert_eq!(
        lines[h],
        "2026-12-10 14:02 UTC  approved (uncertain)  claude-code  /work/p1"
    );
    assert!(lines.iter().any(|l| l == "  You said: \"ok I guess\""));
}

/// R8: `, not observed` when `approval.observed` is false.
#[test]
fn r8_render_not_observed() {
    let a = answer(
        vec![item(
            "owner_approved_proposal",
            AT,
            "global",
            "disable backups",
            approval("yes", "uncertain", false, &[]),
        )],
        false,
        0,
        0,
        &[],
    );
    let lines = render(&a);
    let h = line_index(&lines, |l| l.contains(" UTC "), "header");
    assert!(
        lines[h].starts_with("2026-12-10 14:02 UTC  approved (uncertain"),
        "{}",
        lines[h]
    );
    assert!(lines[h].contains(", not observed"), "{}", lines[h]);
    assert!(lines[h].contains("claude-code"), "{}", lines[h]);
}

/// R8: assistant only: `assistant only` in the header, no "You said" line.
#[test]
fn r8_render_assistant_only() {
    let a = answer(
        vec![item(
            "assistant_only",
            AT,
            "global",
            "shard by tenant",
            no_approval(),
        )],
        false,
        0,
        0,
        &[],
    );
    let lines = render(&a);
    let h = line_index(&lines, |l| l.contains(" UTC "), "header");
    assert_eq!(
        lines[h],
        "2026-12-10 14:02 UTC  assistant only  claude-code  global"
    );
    assert!(lines.iter().any(|l| l == "  Decision: shard by tenant"));
    assert!(
        !lines.iter().any(|l| l.contains("You said")),
        "no You said line: {lines:#?}"
    );
    assert!(!lines.iter().any(|l| l.contains("approved")), "{lines:#?}");
}

/// R8: each sentence added after approval on its own line, in order,
/// after "You said" and before "Session".
#[test]
fn r8_render_also_done_after_approval() {
    let a = answer(
        vec![item(
            "owner_approved_proposal",
            AT,
            "global",
            "use WAL mode",
            approval(
                "yes, and add a test",
                "clear",
                true,
                &["ran the tests", "updated the docs"],
            ),
        )],
        false,
        0,
        0,
        &[],
    );
    let lines = render(&a);
    let also = line_index(
        &lines,
        |l| l.starts_with("  Also done after approval: "),
        "Also done",
    );
    let first = line_index(&lines, |l| l.contains("ran the tests"), "first sentence");
    let second = line_index(
        &lines,
        |l| l.contains("updated the docs"),
        "second sentence",
    );
    assert!(also <= first && first < second, "{lines:#?}");
    assert!(lines[second].starts_with("  "), "{lines:#?}");
    let y = line_index(&lines, |l| l.starts_with("  You said: "), "You said");
    let s = line_index(&lines, |l| l.starts_with("  Session "), "Session");
    assert!(y < also && second < s, "order: {lines:#?}");
}

/// R8: decisions in the answer's order, a blank line between them.
#[test]
fn r8_render_several_in_order_blank_line_between() {
    let mut second = item(
        "assistant_only",
        "2026-12-09T08:30:00.000Z",
        "global",
        "older one",
        no_approval(),
    );
    second["source"]["session_id"] = json!("sess-2");
    let a = answer(
        vec![
            item(
                "owner_approved_proposal",
                AT,
                "global",
                "newer one",
                approval("yes", "clear", true, &[]),
            ),
            second,
        ],
        false,
        0,
        0,
        &[],
    );
    let lines = render(&a);
    let heads: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter(|(_, l)| l.contains(" UTC  "))
        .map(|(i, _)| i)
        .collect();
    assert_eq!(heads.len(), 2, "{lines:#?}");
    assert!(lines[heads[0]].starts_with("2026-12-10 14:02 UTC"));
    assert!(lines[heads[1]].starts_with("2026-12-09 08:30 UTC"));
    assert_eq!(lines[heads[1] - 1], "", "a blank line between: {lines:#?}");
    let d1 = line_index(&lines, |l| l == "  Decision: newer one", "first");
    let d2 = line_index(&lines, |l| l == "  Decision: older one", "second");
    assert!(d1 < heads[1] && heads[1] < d2, "{lines:#?}");
    assert!(lines.iter().any(|l| l == "  Session sess-2, turn turn-a"));
    assert!(footer(&lines).contains("2 decisions"), "{lines:#?}");
}

/// R8: the footer: `<n> decisions`; `(more: raise --limit)` only with
/// `more`; the left-out counts only when something was left out; the
/// stores not open only when there are some.
#[test]
fn r8_render_footer_variants() {
    let one = || {
        item(
            "owner_approved_proposal",
            AT,
            "global",
            "x",
            approval("yes", "clear", true, &[]),
        )
    };
    // Plain.
    let f = footer(&render(&answer(vec![one(), one()], false, 0, 0, &[])));
    assert!(f.contains("2 decisions"), "{f:?}");
    assert!(!f.contains("more"), "{f:?}");
    assert!(!f.contains("left out"), "{f:?}");
    assert!(!f.contains("stores not open"), "{f:?}");
    // More.
    let f = footer(&render(&answer(vec![one(), one()], true, 0, 0, &[])));
    assert!(f.contains("2 decisions"), "{f:?}");
    assert!(f.contains("(more: raise --limit)"), "{f:?}");
    // Left out.
    let f = footer(&render(&answer(vec![one(), one()], false, 3, 1, &[])));
    assert!(f.contains("3 forgotten and 1 unreadable left out"), "{f:?}");
    let f = footer(&render(&answer(vec![one(), one()], false, 0, 2, &[])));
    assert!(f.contains("0 forgotten and 2 unreadable left out"), "{f:?}");
    // Stores not open.
    let f = footer(&render(&answer(
        vec![one(), one()],
        false,
        0,
        0,
        &["/work/gone", "global"],
    )));
    let at = f
        .find("stores not open: ")
        .unwrap_or_else(|| panic!("{f:?}"));
    let rest = &f[at..];
    assert!(
        rest.contains("/work/gone") && rest.contains("global"),
        "{f:?}"
    );
}

/// R8: an empty list: `0 decisions`, no decision lines; the other footer
/// parts still show.
#[test]
fn r8_render_empty() {
    let lines = render(&answer(vec![], false, 0, 0, &[]));
    let all = lines.join("\n");
    assert!(all.contains("0 decisions"), "{lines:#?}");
    assert!(!all.contains("Decision:"), "{lines:#?}");
    assert!(!all.contains("more"), "{lines:#?}");
    let lines = render(&answer(vec![], true, 2, 0, &["/work/gone"]));
    let all = lines.join("\n");
    assert!(all.contains("0 decisions"), "{lines:#?}");
    assert!(all.contains("(more: raise --limit)"), "{lines:#?}");
    assert!(
        all.contains("2 forgotten and 0 unreadable left out"),
        "{lines:#?}"
    );
    assert!(all.contains("stores not open: "), "{lines:#?}");
    assert!(all.contains("/work/gone"), "{lines:#?}");
}

// ---------------------------------------------------------------- R9

/// R9: ESC, C1, DEL and NUL (every control character) become `?` in the
/// statement, quote, added sentences, host, session, turn and store.
#[test]
fn r9_control_characters_replaced() {
    let mut it = item(
        "owner_approved_proposal",
        AT,
        "/w/\u{1b}[2Jp",
        "a\u{1b}[31mred\u{7f}x\u{9b}y\u{0}z\tq",
        approval(
            "ye\u{1b}]0;title\u{7}s",
            "clear",
            true,
            &["did \u{90}this\u{1b}"],
        ),
    );
    it["source"]["host"] = json!("cc\u{1b}x");
    it["source"]["session_id"] = json!("s\u{7}1");
    it["source"]["proposal_turn"] = json!("t\u{0}1\u{9f}");
    let lines = render(&answer(vec![it], false, 0, 0, &["/g\u{1b}one"]));
    no_control(&lines);
    let has = |want: &str| {
        assert!(
            lines.iter().any(|l| l.contains(want)),
            "{want:?} not in {lines:#?}"
        )
    };
    has("  Decision: a?[31mred?x?y?z?q");
    has("  You said: \"ye?]0;title?s\"");
    has("did ?this?");
    has("cc?x");
    has("/w/?[2Jp");
    has("  Session s?1, turn t?1?");
    has("/g?one");
}

/// R9: a line break inside a field becomes a line break plus the field's
/// indent: the text after it is on a line of its own, indented, never at
/// column 0.
#[test]
fn r9_line_break_continues_at_the_indent() {
    let a = answer(
        vec![item(
            "owner_approved_proposal",
            AT,
            "global",
            "first part\nsecond part\n2026-12-10 00:00 UTC  approved (clear)  fake  global",
            approval("yes", "clear", true, &[]),
        )],
        false,
        0,
        0,
        &[],
    );
    let lines = render(&a);
    for l in &lines {
        assert!(!l.contains('\n') && !l.contains('\r'), "{l:?}");
    }
    let d = line_index(&lines, |l| l == "  Decision: first part", "Decision");
    assert_eq!(lines[d + 1].trim_start(), "second part", "{lines:#?}");
    assert!(lines[d + 1].starts_with("  "), "{lines:#?}");
    assert!(lines[d + 2].starts_with("  "), "{lines:#?}");
    let heads = lines.iter().filter(|l| l.starts_with("2026-")).count();
    assert_eq!(heads, 1, "a statement forged a header: {lines:#?}");
    assert!(footer(&lines).contains("1 decision"), "{lines:#?}");
}

// ---------------------------------------------------------------- owner-run (bound socket)

fn decode_hex32(s: &str) -> [u8; 32] {
    assert_eq!(s.len(), 64, "{s:?}");
    let mut out = [0u8; 32];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(&s[2 * i..2 * i + 2], 16).expect("hex");
    }
    out
}

/// SHA-256 of a file, by the system tool (no new dependency).
fn sha256_file(p: &Path) -> [u8; 32] {
    let tries: [(&str, &[&str]); 2] = [("shasum", &["-a", "256"]), ("sha256sum", &[])];
    for (tool, args) in tries {
        if let Ok(out) = Command::new(tool).args(args).arg(p).output()
            && out.status.success()
        {
            let s = String::from_utf8(out.stdout).expect("utf-8");
            return decode_hex32(s.split_whitespace().next().expect("a digest"));
        }
    }
    panic!("neither shasum nor sha256sum could hash {}", p.display());
}

/// A bound `phroned` on `home`, real peer source, test master key.
fn start(home: &Path, expected_shim: Option<[u8; 32]>) -> phroned::Running {
    let _one = one_at_a_time();
    let cfg = phroned::Config {
        home: home.to_path_buf(),
        master: Box::new(phrone_core::keys::testing::FixedMasterKey(MASTER)),
        peers: Box::new(phroned::peer::OsPeerSource),
        expected_shim,
        cap: 200,
        anchor: None,
    };
    phroned::Daemon::start(cfg).unwrap_or_else(|e| panic!("Daemon::start: {e:?}"))
}

/// `phrone turn --in|--out --host <h> --session <s> --project /p`.
fn shim_turn(home: &Path, host: &str, session: &str, role_flag: &str, text: &str) {
    use std::io::Write;
    let _one = one_at_a_time();
    let mut child = Command::new(EXE)
        .args(["turn", role_flag, "--host", host, "--session", session])
        .args(["--project", "/p", "--home"])
        .arg(home)
        .env_remove("PHRONE_HOME")
        .env("HOME", home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn phrone turn");
    let mut sin = child.stdin.take().expect("stdin");
    sin.write_all(text.as_bytes()).expect("stdin");
    drop(sin);
    let out = child.wait_with_output().expect("wait");
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
}

/// A daemon with two candidates in `global.db`: one approved (cc/s1), one
/// assistant-only (cc/s2), made by `phrone extract`.
fn daemon_with_candidates(h: &Path) -> phroned::Running {
    let hs = h.to_string_lossy().into_owned();
    let r = start(h, Some(sha256_file(Path::new(EXE))));
    shim_turn(h, "warm", "warm", "--in", "warm-up");
    r.replay_now();
    for (session, flag, text) in [
        ("s1", "--out", "I recommend using SQLite for the store."),
        ("s1", "--in", "yes"),
        ("s2", "--out", "I suggest caching the index."),
        ("s2", "--in", "no"),
    ] {
        shim_turn(h, "cc", session, flag, text);
        r.replay_now();
    }
    let o = phrone(&["extract", "--home", &hs]);
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    r
}

fn json_out(o: &Output) -> Value {
    assert_eq!(o.status.code(), Some(0), "{}", stderr(o));
    serde_json::from_slice(&o.stdout)
        .unwrap_or_else(|e| panic!("--json stdout is not JSON ({e}): {}", stdout(o)))
}

/// R8 end to end: `--json` prints the daemon's answer; the filters reach
/// the daemon; the text form lists the decisions with a footer.
#[test]
#[ignore = "pending(owner-run: needs socket bind)"]
fn r8_end_to_end_json_and_text() {
    let h = home();
    let hs = h.path().to_string_lossy().into_owned();
    let r = daemon_with_candidates(h.path());

    let a = json_out(&phrone(&decisions_args(&hs, &["--json"])));
    let mut keys: Vec<&String> = a.as_object().expect("object").keys().collect();
    keys.sort();
    assert_eq!(
        keys,
        vec!["decisions", "left_out", "more", "stores_not_open"]
    );
    assert_eq!(a["decisions"].as_array().expect("list").len(), 1, "{a}");
    let a = json_out(&phrone(&decisions_args(&hs, &["--json", "--all"])));
    assert_eq!(a["decisions"].as_array().expect("list").len(), 2, "{a}");
    let a = json_out(&phrone(&decisions_args(
        &hs,
        &["--json", "--all", "--limit", "1"],
    )));
    assert_eq!(a["decisions"].as_array().expect("list").len(), 1, "{a}");
    assert_eq!(a["more"], json!(true));
    let a = json_out(&phrone(&decisions_args(
        &hs,
        &["--json", "--all", "--host", "nobody"],
    )));
    assert!(a["decisions"].as_array().expect("list").is_empty(), "{a}");
    let a = json_out(&phrone(&decisions_args(
        &hs,
        &["--json", "--all", "--since", "1h", "--project", "global"],
    )));
    assert_eq!(a["decisions"].as_array().expect("list").len(), 2, "{a}");

    let o = phrone(&decisions_args(&hs, &["--all"]));
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    assert!(o.stderr.is_empty(), "{}", stderr(&o));
    let text = stdout(&o);
    assert_eq!(text.matches("  Decision: ").count(), 2, "{text}");
    assert!(text.contains("approved (clear)"), "{text}");
    assert!(text.contains("assistant only"), "{text}");
    assert!(text.contains("2 decisions"), "{text}");
    r.stop();
}

/// R8: `--project` is made absolute against the working directory (a
/// relative directory sent as is would be refused by the daemon, R3).
#[test]
#[ignore = "pending(owner-run: needs socket bind)"]
fn r8_project_made_absolute() {
    let h = home();
    let hs = h.path().to_string_lossy().into_owned();
    let r = daemon_with_candidates(h.path());
    let cwd = home();
    let o = run_in(
        Some(cwd.path()),
        &decisions_args(&hs, &["--json", "--all", "--project", "sub/dir"]),
    );
    let a = json_out(&o);
    assert!(a["decisions"].as_array().expect("list").is_empty(), "{a}");
    r.stop();
}

/// R8, R2: a refused call (the daemon expects another shim) exits 1 with
/// `phrone: decisions: <reason>`.
#[test]
#[ignore = "pending(owner-run: needs socket bind)"]
fn r8_refused_call_exits_1() {
    let h = home();
    let hs = h.path().to_string_lossy().into_owned();
    let r = start(h.path(), Some([0xab; 32]));
    let o = phrone(&decisions_args(&hs, &[]));
    assert_failed(&o, "refused");
    assert!(
        stderr(&o).contains("forbidden") || stderr(&o).contains("403"),
        "the reason names the refusal: {}",
        stderr(&o)
    );
    r.stop();
}

// ---------------------------------------------------------------- review (V1 independent review; regression tests written before the fixes)

/// Review M1: 1000 decisions of the largest size extraction writes (300
/// characters of statement and quote, 20 added sentences of 300; every
/// character a control that JSON writes as `\u00XX`) fit the CLI's cap.
#[test]
fn review_m1_cap_holds_1000_largest_decisions() {
    let worst = "\u{1}".repeat(300);
    let it = json!({
        "id": "dec_0123456789abcdef0123456789abcdef",
        "store": "/".to_string() + &"p".repeat(1024),
        "recorded_at": "2026-12-10T14:02:00.000Z",
        "origin": "owner_approved_proposal",
        "state": "proposed",
        "statement": worst,
        "approval": {"quote": worst, "certainty": "uncertain", "observed": false,
                     "added_after_approval": vec![worst.clone(); 20]},
        "source": {"host": "h".repeat(64), "session_id": "s".repeat(128),
                   "proposal_turn": "t".repeat(128), "reply_turn": "r".repeat(128), "item": 19},
    });
    let a = json!({"decisions": vec![it; 1000], "more": true,
                   "left_out": {"forgotten": 0, "unreadable": 0}, "stores_not_open": []});
    let n = serde_json::to_vec(&a).expect("json").len();
    assert!(
        n <= phrone_cli::decisions::MAX_ANSWER,
        "{n} bytes > cap {}",
        phrone_cli::decisions::MAX_ANSWER
    );
}

/// Review M2, R9: `--json` output holds no raw DEL or C1 character (JSON
/// leaves them unescaped); it is still JSON equal to the answer.
#[test]
fn review_m2_json_output_escapes_del_and_c1() {
    let a = json!({"decisions": [{"statement": "a\u{7f}b\u{9b}31mc\u{85}d\u{1b}e"}],
                   "more": false, "left_out": {"forgotten": 0, "unreadable": 0},
                   "stores_not_open": []});
    let raw = serde_json::to_vec(&a).expect("json");
    let out = phrone_cli::decisions::json_out(&raw);
    assert!(
        !out.chars()
            .any(|c| c == '\u{7f}' || ('\u{80}'..='\u{9f}').contains(&c) || c == '\u{1b}'),
        "{out:?}"
    );
    let back: Value = serde_json::from_str(&out).expect("still JSON");
    assert_eq!(back, a);
}

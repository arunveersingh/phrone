//! specs/D2a R10–R15, R18 and the `off` state (design §1.4): the daemon's
//! anchor thread against a fake helper (`AnchorLink`) and a temp log.
//!
//! Written by the test author from the spec only (tests first). Fixture
//! and JSON reading rules: `d2a_support/mod.rs`.
//!
//! Every state but `unsupported` exists only on macOS (R18: "the state is
//! `unsupported` whenever the build is not macOS, whatever the config"), so
//! those tests are `cfg(target_os = "macos")`.
//!
//! Assumed (the spec leaves these open):
//! - `LinkError::Missing` → `missing`; `Refused(r)` → `error <r>`;
//!   `Timeout` → `error timeout` (design §3); `Io(e)` → `error …`.
//! - The report in health is the last finished check's; with an interval
//!   of an hour only the start check runs during a test.
//! - A store with no events is not sent (R10) and nothing else is sent at
//!   start.
//!
//! Timing (decision 072): waits poll with a 60 s ceiling. Two tests assert
//! a latency bound and are timing-sensitive by nature, named so:
//! `d2a_r15_turns_served_while_a_large_check_runs` and
//! `d2a_r15_turns_flow_while_the_helper_hangs`. Negative checks ("nothing
//! more was sent") wait a fixed 10+ intervals.

mod common;
mod d2a_support;

use std::time::Duration;
#[cfg(target_os = "macos")]
use std::time::Instant;

#[allow(unused_imports)]
use common::*;
use d2a_support::*;

const HOUR: Duration = Duration::from_secs(3600);
#[cfg(target_os = "macos")]
const FAST: Duration = Duration::from_millis(50);

#[cfg(target_os = "macos")]
fn sleep_intervals(n: u32) {
    std::thread::sleep(FAST * n);
}

// ---------------------------------------------------------------- off

#[cfg(target_os = "macos")]
#[test]
fn d2a_r12_anchor_none_is_off_and_sends_nothing() {
    let mut a = AFx::bare(HOUR);
    a.start_with(None);
    a.turns("off", 2);
    let an = a.anchor();
    assert_eq!(state(&an), "off");
    assert!(an["last_ack_at"].is_null(), "{an}");
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(a.helper.calls(), 0, "anchoring off sends nothing");
    assert!(!a.log.exists(), "anchoring off touches no log");
    assert_eq!(state(&a.anchor()), "off");
}

// ---------------------------------------------------------------- R10

#[cfg(target_os = "macos")]
#[test]
fn d2a_r10_start_anchors_every_nonempty_store() {
    let mut a = AFx::bare(HOUR);
    a.start_with(None);
    a.turns("r10", 2);
    a.stop();
    let proj = project_db(&a.fx, "p1", 3);
    let turns = a.turns_db();
    let (tseq, thead) = last_head(&turns);
    let (pseq, phead) = last_head(&proj);
    assert_eq!((tseq, pseq), (2, 3));

    a.start();
    let tid = a.store_id(&turns);
    let pid = a.store_id(&proj);
    let gid = a.store_id(&a.global_db());
    wait_for("two anchors sent", || a.helper.lines().len() >= 2);
    std::thread::sleep(Duration::from_millis(300));
    let lines = a.helper.lines();
    assert_eq!(lines.len(), 2, "one line per non-empty store: {lines:?}");
    // specs/D2d R2, R4: v2, with the store's role.
    let reg = phrone_core::registry::Registry::load(&a.fx.path("projects.toml")).expect("registry");
    let prole = phrone_core::anchor::role_of_project(
        reg.entry(&proj)
            .expect("p1 registered")
            .path
            .to_str()
            .expect("utf-8"),
    );
    let want_t = format!("anchor v2 turns {tid} {tseq} {}\n", hex(&thead));
    let want_p = format!("anchor v2 {prole} {pid} {pseq} {}\n", hex(&phead));
    assert!(lines.contains(&want_t), "{lines:?} lacks {want_t:?}");
    assert!(lines.contains(&want_p), "{lines:?} lacks {want_p:?}");
    assert!(
        a.helper.sent_for(&gid).is_empty(),
        "the empty global.db is not anchored"
    );
    let an = a.wait_anchor("ok", |v| state(v) == "ok");
    assert!(
        !an["last_ack_at"].is_null(),
        "R12: last ack time shown: {an}"
    );
}

#[cfg(target_os = "macos")]
#[test]
fn d2a_r10_every_start_anchors_again() {
    let mut a = AFx::bare(HOUR);
    a.start_with(None);
    a.turns("again", 1);
    a.stop();
    a.start();
    let tid = a.store_id(&a.turns_db());
    wait_for("first start anchor", || a.helper.sent_for(&tid).len() == 1);
    a.restart();
    wait_for("second start anchor", || a.helper.sent_for(&tid).len() == 2);
    let sent = a.helper.sent_for(&tid);
    assert_eq!(sent[0], sent[1], "same head both times");
}

// ---------------------------------------------------------------- R11

#[cfg(target_os = "macos")]
#[test]
fn d2a_r11_interval_sends_only_moved_heads() {
    let mut a = AFx::bare(FAST);
    a.start_with(None);
    a.turns("r11", 2);
    a.stop();
    let proj = project_db(&a.fx, "p1", 3);
    a.start();
    let tid = a.store_id(&a.turns_db());
    let pid = a.store_id(&proj);
    wait_for("start anchors", || a.helper.lines().len() >= 2);
    sleep_intervals(12);
    assert_eq!(
        a.helper.lines().len(),
        2,
        "R11: unchanged stores send nothing: {:?}",
        a.helper.lines()
    );

    // One more turn moves only turns.db.
    a.turns("r11b", 1);
    let (seq, head) = last_head(&a.turns_db());
    assert_eq!(seq, 3);
    wait_for("moved head sent", || {
        a.helper.sent_for(&tid).iter().any(|(s, _)| *s == 3)
    });
    sleep_intervals(12);
    let t = a.helper.sent_for(&tid);
    assert_eq!(t.len(), 2, "turns.db: start + one moved head: {t:?}");
    assert_eq!(t[1], (3, hex(&head)));
    assert_eq!(
        a.helper.sent_for(&pid).len(),
        1,
        "the project did not move and is not sent again"
    );
}

// ---------------------------------------------------------------- R12

#[cfg(target_os = "macos")]
#[test]
fn d2a_r12_missing_helper_keeps_turns_flowing() {
    let mut a = AFx::bare(FAST);
    a.helper.set_mode(Mode::Missing);
    a.start_with(None);
    a.turns("m", 1);
    a.stop();
    a.start();
    wait_for("a retry at the next interval", || a.helper.calls() >= 2);
    let an = a.anchor();
    assert_eq!(state(&an), "missing", "{an}");
    assert!(an["last_ack_at"].is_null(), "nothing acknowledged: {an}");
    // The daemon keeps working.
    a.turns("m2", 3);
    assert_eq!(a.get("/v0/health").status, 200);
    assert_eq!(heads(&a.turns_db()).len(), 4);
}

#[cfg(target_os = "macos")]
#[test]
fn d2a_r12_unacknowledged_head_is_retried_until_acknowledged() {
    let mut a = AFx::bare(FAST);
    a.helper.set_mode(Mode::Missing);
    a.start_with(None);
    a.turns("retry", 2);
    a.stop();
    a.start();
    let tid = a.store_id(&a.turns_db());
    wait_for("failed sends", || a.helper.sent_for(&tid).len() >= 2);
    a.helper.set_mode(Mode::Ok);
    let an = a.wait_anchor("ok after the helper came back", |v| state(v) == "ok");
    assert!(!an["last_ack_at"].is_null(), "{an}");
    let (seq, head) = last_head(&a.turns_db());
    let log = std::fs::read_to_string(&a.log).expect("the helper wrote the log");
    assert!(
        log.lines()
            .any(|l| l.ends_with(&format!(" {tid} {seq} {}", hex(&head)))),
        "the unchanged head was anchored once the helper answered: {log}"
    );
    // Once acknowledged it is not sent again while it does not move.
    let n = a.helper.sent_for(&tid).len();
    sleep_intervals(12);
    assert_eq!(a.helper.sent_for(&tid).len(), n);
}

#[cfg(target_os = "macos")]
#[test]
fn d2a_r12_error_reply_shown() {
    let mut a = AFx::bare(FAST);
    a.helper.set_mode(Mode::Refused("store-not-allowed".into()));
    a.start_with(None);
    a.turns("e", 1);
    a.stop();
    a.start();
    let an = a.wait_anchor("error state", |v| state(v).starts_with("error"));
    let s = state(&an);
    assert!(
        s.starts_with("error ") && s.contains("store-not-allowed"),
        "R12: `error <reason>`, got {s:?}"
    );
    a.turns("e2", 1);
    wait_for("retried", || a.helper.calls() >= 2);
}

#[cfg(target_os = "macos")]
#[test]
fn d2a_r12_timeout_shown() {
    let mut a = AFx::bare(FAST);
    a.helper.set_mode(Mode::Timeout);
    a.start_with(None);
    a.turns("t", 1);
    a.stop();
    a.start();
    let an = a.wait_anchor("error state", |v| state(v).starts_with("error"));
    let s = state(&an);
    assert!(
        s.contains("timeout"),
        "design §3: `error timeout`, got {s:?}"
    );
    a.turns("t2", 1);
}

#[cfg(target_os = "macos")]
#[test]
fn d2a_r12_io_failure_is_an_error_state() {
    let mut a = AFx::bare(FAST);
    a.helper.set_mode(Mode::Io("connection reset".into()));
    a.start_with(None);
    a.turns("io", 1);
    a.stop();
    a.start();
    let an = a.wait_anchor("error state", |v| state(v).starts_with("error"));
    assert!(state(&an).starts_with("error"), "{an}");
}

#[cfg(target_os = "macos")]
#[test]
fn d2a_r12_state_is_missing_before_the_first_round() {
    // A helper that hangs on the first send: the round cannot finish.
    let mut a = AFx::bare(HOUR);
    a.start_with(None);
    a.turns("pre", 1);
    a.stop();
    a.helper.set_delay(Duration::from_secs(4));
    a.start();
    wait_for("the first send started", || a.helper.calls() >= 1);
    assert_eq!(state(&a.anchor()), "missing", "design §1.4");
}

// ---------------------------------------------------------------- R13

#[cfg(target_os = "macos")]
#[test]
fn d2a_r13_clean_store_checks_ok() {
    let mut a = AFx::bare(HOUR);
    a.start_with(None);
    a.turns("ok", 3);
    let turns = a.turns_db();
    let tid = a.store_id(&turns);
    a.stop();
    let hs = heads(&turns);
    append_log(
        &a.log,
        &hs.iter()
            .map(|(s, h)| entry(1_766_000_000 + s, &tid, *s, &hex(h)))
            .collect::<Vec<_>>(),
    );
    a.helper.set_mode(Mode::OkNoLog);
    a.start();
    let an = a.wait_anchor("ok with the check done", |v| {
        state(v) == "ok" && count(v, "checked") == 3
    });
    assert_eq!(count(&an, "good"), 3);
    assert_eq!(count(&an, "mismatches"), 0);
    assert_eq!(count(&an, "missing"), 0);
    assert!(problems(&an).is_empty());
}

#[cfg(target_os = "macos")]
#[test]
fn d2a_r13_rewritten_store_shows_mismatch_until_clean() {
    let mut a = AFx::bare(FAST);
    let proj = project_db(&a.fx, "p1", 3);
    a.start();
    let pid = a.store_id(&proj);
    a.wait_anchor("anchored and ok", |v| state(v) == "ok");
    wait_for("the project's head is in the log", || {
        std::fs::read_to_string(&a.log)
            .map(|l| l.contains(&format!(" {pid} 3 ")))
            .unwrap_or(false)
    });
    a.stop();
    let entry_time: u64 = std::fs::read_to_string(&a.log)
        .expect("log")
        .lines()
        .find(|l| l.contains(&format!(" {pid} 3 ")))
        .and_then(|l| l.split(' ').next())
        .and_then(|t| t.parse().ok())
        .expect("entry time");
    let backup = a.fx.dir.path().join("p1-original.db");
    std::fs::copy(&proj, &backup).expect("backup");

    // The attacker rewrites the history and recomputes the chain.
    rewrite_same_id(&a.fx, &proj, 3);
    rebaseline(&a.fx, &proj);
    assert_ne!(last_head(&proj), last_head(&backup));
    // The helper keeps answering, but writes nothing more, so the log
    // holds only the honest entry.
    a.helper.set_mode(Mode::OkNoLog);
    a.start();
    let an = a.wait_anchor("mismatch", |v| state(v) == "mismatch");
    assert_eq!(count(&an, "mismatches"), 1, "{an}");
    let p = problems(&an);
    assert_eq!(p.len(), 1, "{an}");
    assert_eq!(p[0]["store"], pid.as_str());
    assert_eq!(p[0]["seq"], 3);
    assert_eq!(p[0]["time"], entry_time);
    // Turns go on (detection, not prevention).
    a.turns("after", 1);
    // It stays `mismatch` at later intervals.
    sleep_intervals(12);
    assert_eq!(state(&a.anchor()), "mismatch");
    // A restart on the rewritten store still fails: the entry stays.
    a.restart();
    a.wait_anchor("still mismatch after restart", |v| state(v) == "mismatch");
    a.stop();

    // Restart on a store that checks clean: ok again.
    std::fs::copy(&backup, &proj).expect("restore");
    rebaseline(&a.fx, &proj);
    a.start();
    let an = a.wait_anchor("ok on the restored store", |v| {
        state(v) == "ok" && count(v, "checked") >= 1
    });
    assert_eq!(count(&an, "mismatches"), 0);
}

#[cfg(target_os = "macos")]
#[test]
fn d2a_r13_truncated_store_is_mismatch() {
    let mut a = AFx::bare(HOUR);
    let proj = project_db(&a.fx, "p1", 3);
    a.start();
    let pid = a.store_id(&proj);
    wait_for("anchored", || {
        std::fs::read_to_string(&a.log)
            .map(|l| l.contains(&format!(" {pid} 3 ")))
            .unwrap_or(false)
    });
    a.stop();
    truncate_store(&proj, 2);
    rebaseline(&a.fx, &proj);
    a.helper.set_mode(Mode::OkNoLog);
    a.start();
    let an = a.wait_anchor("mismatch", |v| state(v) == "mismatch");
    assert_eq!(count(&an, "missing"), 1, "a missing event: {an}");
    let p = problems(&an);
    assert!(
        p.iter()
            .any(|x| x["store"] == pid.as_str() && x["seq"] == 3),
        "{an}"
    );
}

#[cfg(target_os = "macos")]
#[test]
fn d2a_r13_lists_the_first_three_problems_and_a_count() {
    let mut a = AFx::bare(HOUR);
    a.start_with(None);
    a.turns("five", 5);
    let tid = a.store_id(&a.turns_db());
    a.stop();
    let wrong = hex(&sha256(b"forged"));
    append_log(
        &a.log,
        &(1..=5u64)
            .map(|s| entry(1_766_000_000 + s, &tid, s, &wrong))
            .collect::<Vec<_>>(),
    );
    a.helper.set_mode(Mode::OkNoLog);
    a.start();
    let an = a.wait_anchor("mismatch", |v| state(v) == "mismatch");
    assert_eq!(count(&an, "mismatches"), 5, "{an}");
    let p = problems(&an);
    assert_eq!(p.len(), 3, "the first three only: {an}");
    for (i, x) in p.iter().enumerate() {
        let seq = i as u64 + 1;
        assert_eq!(x["store"], tid.as_str());
        assert_eq!(x["seq"], seq, "log order: {an}");
        assert_eq!(x["time"], 1_766_000_000 + seq);
    }
}

#[cfg(target_os = "macos")]
#[test]
fn d2a_r13_log_is_read_again_after_each_interval() {
    // design §3: a bogus entry sent by an agent is flagged at the next check.
    let mut a = AFx::bare(FAST);
    a.start_with(None);
    a.turns("bogus", 2);
    a.stop();
    a.start();
    let tid = a.store_id(&a.turns_db());
    a.wait_anchor("ok", |v| state(v) == "ok");
    append_log(
        &a.log,
        &[entry(1_766_000_123, &tid, 1, &hex(&sha256(b"bogus")))],
    );
    let an = a.wait_anchor("mismatch at a later interval", |v| state(v) == "mismatch");
    assert!(
        problems(&an)
            .iter()
            .any(|x| x["seq"] == 1 && x["time"] == 1_766_000_123u64),
        "{an}"
    );
}

// ---------------------------------------------------------------- R14

#[cfg(target_os = "macos")]
#[test]
fn d2a_r14_other_store_entries_counted() {
    let mut a = AFx::bare(HOUR);
    a.start_with(None);
    a.turns("o", 1);
    a.stop();
    let h = hex(&sha256(b"deleted project"));
    append_log(
        &a.log,
        &[
            entry(1, "st_0193f2a4-7b1c-7d2e-8f3a-0123456789ab", 4, &h),
            entry(2, "st_0193f2a4-7b1c-7d2e-8f3a-0123456789ab", 9, &h),
            entry(3, "st_0193f2a5-0000-7000-8000-000000000001", 1, &h),
        ],
    );
    a.helper.set_mode(Mode::OkNoLog);
    a.start();
    let an = a.wait_anchor("check done", |v| {
        state(v) != "missing" && count(v, "other_stores") == 3
    });
    assert_eq!(state(&an), "ok", "R14: other stores are not flagged: {an}");
    assert_eq!(count(&an, "mismatches"), 0);
    assert_eq!(count(&an, "missing"), 0);
}

#[cfg(target_os = "macos")]
#[test]
fn d2a_r14_bad_line_is_error() {
    let mut a = AFx::bare(HOUR);
    a.start_with(None);
    a.turns("b", 1);
    let tid = a.store_id(&a.turns_db());
    a.stop();
    let (seq, head) = last_head(&a.turns_db());
    append_log(
        &a.log,
        &[
            "this is not an anchor entry\n".to_string(),
            entry(5, &tid, seq, &hex(&head)),
        ],
    );
    a.helper.set_mode(Mode::OkNoLog);
    a.start();
    let an = a.wait_anchor("error", |v| state(v).starts_with("error"));
    assert_eq!(count(&an, "bad_lines"), 1, "{an}");
    assert_eq!(
        count(&an, "good"),
        1,
        "the good line is still checked: {an}"
    );
}

// ---------------------------------------------------------------- R15

#[cfg(target_os = "macos")]
#[test]
fn d2a_r15_large_log_checks_every_entry() {
    const N: u64 = 1_500;
    let mut a = AFx::bare(HOUR);
    a.start_with(None);
    a.turns("big", 10);
    let tid = a.store_id(&a.turns_db());
    a.stop();
    let hs = heads(&a.turns_db());
    assert_eq!(hs.len(), 10);
    let lines: Vec<String> = (0..N)
        .map(|i| {
            let (s, h) = hs[(i % 10) as usize];
            entry(1_766_000_000 + i, &tid, s, &hex(&h))
        })
        .collect();
    append_log(&a.log, &lines);
    a.helper.set_mode(Mode::OkNoLog);
    a.start();
    let an = a.wait_anchor("the whole log checked", |v| {
        state(v) != "missing" && count(v, "checked") == N
    });
    assert_eq!(state(&an), "ok", "{an}");
    assert_eq!(count(&an, "good"), N, "every slice merged: {an}");
}

// decision 072: timing-sensitive.
#[cfg(target_os = "macos")]
#[test]
fn d2a_r15_turns_served_while_a_large_check_runs() {
    const N: u64 = 200_000;
    let mut a = AFx::bare(Duration::from_millis(10));
    a.start_with(None);
    a.turns("pre", 10);
    let tid = a.store_id(&a.turns_db());
    a.stop();
    let hs = heads(&a.turns_db());
    let lines: Vec<String> = (0..N)
        .map(|i| {
            let (s, h) = hs[(i % 10) as usize];
            entry(1_766_000_000 + i, &tid, s, &hex(&h))
        })
        .collect();
    append_log(&a.log, &lines);
    a.helper.set_mode(Mode::OkNoLog);
    a.start();
    // Checks of the 200,000 entries now run one after another. Each turn
    // waits at most one slice of 500 (R15), never a whole check.
    let mut c = a.fx.conn();
    let mut worst = Duration::ZERO;
    for i in 0..20 {
        let t = Instant::now();
        c.stored(&turn_body(
            &format!("during-{i}"),
            "cc",
            "during",
            "owner",
            "x",
        ));
        worst = worst.max(t.elapsed());
        std::thread::sleep(Duration::from_millis(50));
    }
    c.close();
    let an = a.wait_anchor("a whole check finished", |v| count(v, "checked") == N);
    assert_eq!(count(&an, "good"), N);
    assert!(
        worst < Duration::from_secs(2),
        "R15: a turn waited {worst:?} behind the check"
    );
}

// decision 072: timing-sensitive.
#[cfg(target_os = "macos")]
#[test]
fn d2a_r15_turns_flow_while_the_helper_hangs() {
    let mut a = AFx::bare(FAST);
    a.start_with(None);
    a.turns("hang", 1);
    a.stop();
    a.helper.set_mode(Mode::Timeout);
    a.helper.set_delay(Duration::from_secs(8));
    a.start();
    wait_for("the anchor thread is inside send", || a.helper.calls() >= 1);
    let mut c = a.fx.conn();
    for i in 0..5 {
        let t = Instant::now();
        c.stored(&turn_body(&format!("h-{i}"), "cc", "hang2", "owner", "x"));
        assert!(
            t.elapsed() < Duration::from_secs(4),
            "R15: a turn waited {:?} on the helper",
            t.elapsed()
        );
    }
    let t = Instant::now();
    assert_eq!(c.get("/v0/health").status, 200);
    assert!(
        t.elapsed() < Duration::from_secs(4),
        "health waited on the helper"
    );
    c.close();
}

// ---------------------------------------------------------------- R18

#[cfg(not(target_os = "macos"))]
#[test]
fn d2a_r18_non_macos_reports_unsupported() {
    let mut a = AFx::bare(Duration::from_millis(20));
    a.start_with(None);
    a.turns("u", 2);
    assert_eq!(state(&a.anchor()), "unsupported", "even with anchor None");
    a.stop();
    a.start();
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(state(&a.anchor()), "unsupported", "whatever the config");
    assert_eq!(a.helper.calls(), 0, "R18: sends nothing");
    assert!(!a.log.exists());
    let _ = HOUR;
}

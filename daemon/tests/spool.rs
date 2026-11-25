//! specs/D2 design §1.3, §4 (`daemon/tests/spool.rs`): replay of the spool
//! in `phroned`. R9 (once in `start_unbound`, then every 5 s; an unsafe
//! folder is not read), R10 (name order; standing of an unverified caller;
//! caller `{"via": "spool", "entry": ..}`; stored or duplicate → deleted,
//! exactly once; store closed → kept), R11 (damaged entries set aside, never
//! deleted; `.tmp-` at start, and older than 60 s while running), R12
//! (health: lost by reason, newest, spool counts). Decisions 040, 051 §6,
//! 053; threat T14.
//!
//! Written by the test author from the spec only. Entries are written as
//! raw JSON here, not with `phrone_core::spool`, so these tests do not
//! depend on the writer they check against.

mod common;

use std::collections::BTreeSet;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use common::*;
use phrone_core::turnlog::{Role, Standing, StoredTurn};
use serde_json::{Value, json};

// ---------------------------------------------------------------- helpers

fn spool(fx: &Fx) -> PathBuf {
    fx.home.join("spool")
}

/// `<home>/spool`, 0700.
fn make_spool(fx: &Fx) -> PathBuf {
    let s = spool(fx);
    std::fs::create_dir_all(&s).expect("mkdir spool");
    std::fs::set_permissions(&s, std::fs::Permissions::from_mode(0o700)).expect("chmod");
    s
}

fn name(nanos: u128, id: &str) -> String {
    format!("{nanos:020}-{id}.json")
}

fn entry(id: &str, host: &str, session: &str, role: &str, text: &str) -> Value {
    json!({
        "turn_id": id,
        "host": host,
        "session_id": session,
        "project": "/work/p1",
        "role": role,
        "text": text,
        "occurred_at": "2026-11-24T10:15:30.123Z",
        "v": 1,
        "spooled_at": "2026-11-24T10:15:30.150Z",
    })
}

fn write(s: &Path, file: &str, v: &Value) -> PathBuf {
    let p = s.join(file);
    std::fs::write(&p, serde_json::to_vec(v).expect("json")).expect("write entry");
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600)).expect("chmod");
    p
}

fn names(dir: &Path) -> BTreeSet<String> {
    match std::fs::read_dir(dir) {
        Ok(rd) => rd
            .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
            .collect(),
        Err(_) => BTreeSet::new(),
    }
}

/// Final entries and `.tmp-` files directly in the spool (not sub-folders).
fn waiting(s: &Path) -> BTreeSet<String> {
    names(s)
        .into_iter()
        .filter(|n| n != "damaged" && n != "lost")
        .collect()
}

fn set_mtime(p: &Path, t: SystemTime) {
    std::fs::File::options()
        .write(true)
        .open(p)
        .expect("open for mtime")
        .set_modified(t)
        .expect("set_modified");
}

fn lost(h: &phroned::Health, reason: &str) -> u64 {
    h.lost_by_reason.get(reason).copied().unwrap_or(0)
}

fn by_text<'a>(turns: &'a [StoredTurn], text: &str) -> Vec<&'a StoredTurn> {
    turns.iter().filter(|t| t.text == text).collect()
}

// ---------------------------------------------------------------- R9, R10: replay at start

#[test]
fn entries_are_replayed_at_start_in_name_order_and_deleted() {
    let mut fx = Fx::bare();
    let s = make_spool(&fx);
    // Written out of order; the names give the order.
    write(
        &s,
        &name(300, "t3"),
        &entry("t3", "cc", "s1", "owner", "third"),
    );
    write(
        &s,
        &name(100, "t1"),
        &entry("t1", "cc", "s1", "owner", "first"),
    );
    write(
        &s,
        &name(200, "t2"),
        &entry("t2", "cc", "s1", "agent", "second"),
    );
    fx.start();
    // Replayed before start_unbound returned (R9).
    assert!(waiting(&s).is_empty(), "left: {:?}", waiting(&s));
    let h = fx.health();
    assert_eq!(h.spool.replayed, 3);
    assert_eq!(h.spool.waiting, 0);
    assert_eq!(h.spool.unsafe_spool, None);
    assert_eq!(h.lost_turns, 0);
    let turns = fx.stored_turns();
    let ids: Vec<&str> = turns.iter().map(|t| t.turn_id.as_str()).collect();
    assert_eq!(ids, vec!["t1", "t2", "t3"], "name order");
    let texts: Vec<&str> = turns.iter().map(|t| t.text.as_str()).collect();
    assert_eq!(texts, vec!["first", "second", "third"]);
}

#[test]
fn replayed_turns_have_unverified_standing_and_the_spool_caller() {
    let mut fx = Fx::bare();
    let s = make_spool(&fx);
    let text = "  verbatim\n\twords ✓ \n";
    let n_owner = name(1, "own1");
    let n_agent = name(2, "agt1");
    write(&s, &n_owner, &entry("own1", "kiro", "k-s1", "owner", text));
    write(
        &s,
        &n_agent,
        &entry("agt1", "kiro", "k-s1", "agent", "reply"),
    );
    fx.start();
    let turns = fx.stored_turns();
    assert_eq!(turns.len(), 2, "{turns:?}");
    let o = &turns[0];
    assert_eq!(o.turn_id, "own1");
    assert_eq!(o.role, Role::Owner);
    assert_eq!(
        o.standing,
        Standing::Unverified,
        "a spooled owner turn is never human_observed (051 §6, T14)"
    );
    assert_eq!(o.text, text);
    assert_eq!(o.host, "kiro");
    assert_eq!(o.session_id, "k-s1");
    assert_eq!(o.project, "/work/p1");
    assert_eq!(o.caller, json!({"via": "spool", "entry": n_owner}));
    let a = &turns[1];
    assert_eq!(a.role, Role::Agent);
    assert_eq!(a.standing, Standing::Agent);
    assert_eq!(a.caller, json!({"via": "spool", "entry": n_agent}));
    for t in &turns {
        assert_ne!(t.standing, Standing::HumanObserved);
    }
}

#[test]
fn replay_keeps_the_turns_occurred_at() {
    let mut fx = Fx::bare();
    let s = make_spool(&fx);
    write(
        &s,
        &name(1, "when"),
        &entry("when", "cc", "s1", "owner", "x"),
    );
    fx.start();
    let st = fx.turn_statements();
    assert_eq!(st.len(), 1);
    assert_eq!(
        st[0]["predicate"]["header"]["occurred_at"],
        json!("2026-11-24T10:15:30.123Z"),
        "the spooled time, not the replay time (R3)"
    );
}

#[test]
fn a_spooled_owner_turn_does_not_count_against_the_cap() {
    // Unverified, so it is not counted as human_observed nor over_cap.
    let mut fx = Fx::bare();
    fx.cap = 1;
    let s = make_spool(&fx);
    for i in 0..3u128 {
        let id = format!("cap{i}");
        write(&s, &name(i, &id), &entry(&id, "cc", "s1", "owner", "x"));
    }
    fx.start();
    let h = fx.health();
    assert_eq!(h.turns.unverified, 3, "{:?}", h.turns);
    assert_eq!(h.turns.human_observed, 0);
    assert_eq!(h.turns.over_cap, 0);
}

// ---------------------------------------------------------------- R10: exactly once

#[test]
fn an_entry_already_stored_live_is_deleted_not_stored_twice() {
    let mut fx = Fx::new();
    let mut c = fx.conn();
    c.stored(&turn_body("dup1", "cc", "s1", "owner", "said once"));
    c.close();
    let s = make_spool(&fx);
    write(
        &s,
        &name(5, "dup1"),
        &entry("dup1", "cc", "s1", "owner", "said once"),
    );
    fx.running().replay_now();
    assert!(waiting(&s).is_empty(), "the duplicate entry was kept");
    let h = fx.health();
    assert_eq!(h.lost_turns, 0, "a duplicate is not a loss");
    let turns = fx.stored_turns();
    assert_eq!(turns.len(), 1, "{turns:?}");
    assert_eq!(
        turns[0].standing,
        Standing::HumanObserved,
        "the live copy (verified shim) is the one kept"
    );
}

#[test]
fn the_same_entry_replayed_on_two_starts_is_stored_once() {
    let mut fx = Fx::bare();
    let s = make_spool(&fx);
    let e = entry("again", "cc", "s1", "owner", "once only");
    write(&s, &name(1, "again"), &e);
    fx.start();
    fx.stop();
    // The same entry appears again (copied back by a crash or by hand).
    write(&s, &name(2, "again"), &e);
    fx.start();
    assert!(waiting(&s).is_empty());
    assert_eq!(by_text(&fx.stored_turns(), "once only").len(), 1);
}

#[test]
fn replay_now_picks_up_an_entry_written_after_start() {
    let mut fx = Fx::new();
    let s = make_spool(&fx);
    write(
        &s,
        &name(1, "late"),
        &entry("late", "ag", "a1", "owner", "late"),
    );
    fx.running().replay_now();
    assert!(waiting(&s).is_empty(), "left: {:?}", waiting(&s));
    assert_eq!(fx.health().spool.replayed, 1);
    let turns = fx.stored_turns();
    assert_eq!(turns.len(), 1);
    assert_eq!(turns[0].turn_id, "late");
}

#[test]
fn an_entry_waits_while_turns_db_is_closed_and_is_not_a_loss() {
    let mut fx = Fx::bare();
    fx.start();
    fx.stop();
    std::fs::write(
        fx.path("turns.db"),
        b"junk, not a sqlite file, so turns.db stays closed",
    )
    .expect("junk turns.db");
    let s = make_spool(&fx);
    let n = name(1, "wait1");
    write(&s, &n, &entry("wait1", "cc", "s1", "owner", "x"));
    fx.start();
    fx.running().replay_now();
    assert_eq!(waiting(&s), BTreeSet::from([n]), "the entry must stay");
    assert!(
        names(&s.join("damaged")).is_empty(),
        "set aside while the store is closed"
    );
    let h = fx.health();
    assert_eq!(h.lost_turns, 0, "nothing is lost or counted");
    assert_eq!(h.spool.waiting, 1);
    assert_eq!(h.spool.replayed, 0);
}

// ---------------------------------------------------------------- R11: damaged entries

#[test]
fn each_damage_kind_is_set_aside_unchanged_and_counted() {
    let mut fx = Fx::bare();
    let s = make_spool(&fx);
    let good = entry("ok1", "cc", "s1", "owner", "good one");
    let mut damaged: Vec<(String, Vec<u8>)> = Vec::new();
    let mut add = |id: &str, bytes: Vec<u8>| {
        damaged.push((name(10 + damaged.len() as u128, id), bytes));
    };
    add("notjson", b"{\"turn_id\": \"notjson\", ".to_vec());
    add("empty", Vec::new());
    add("array", b"[1,2]".to_vec());
    let mut v = good.clone();
    v.as_object_mut().expect("obj").remove("session_id");
    v["turn_id"] = json!("missing");
    add("missing", serde_json::to_vec(&v).expect("json"));
    let mut v = good.clone();
    v["turn_id"] = json!("wrongtype");
    v["host"] = json!(7);
    add("wrongtype", serde_json::to_vec(&v).expect("json"));
    let mut v = good.clone();
    v["turn_id"] = json!("unknown");
    v["standing"] = json!("human_observed");
    add("unknown", serde_json::to_vec(&v).expect("json"));
    let mut v = good.clone();
    v["turn_id"] = json!("v2");
    v["v"] = json!(2);
    add("v2", serde_json::to_vec(&v).expect("json"));
    let mut v = good.clone();
    v["turn_id"] = json!("colon");
    v["host"] = json!("c:c");
    add("colon", serde_json::to_vec(&v).expect("json"));
    let mut v = good.clone();
    v["turn_id"] = json!("nohost");
    v["host"] = json!("");
    add("nohost", serde_json::to_vec(&v).expect("json"));
    let mut v = good.clone();
    v["turn_id"] = json!("role");
    v["role"] = json!("system");
    add("role", serde_json::to_vec(&v).expect("json"));
    let mut v = good.clone();
    v["turn_id"] = json!("huge");
    v["text"] = json!("a".repeat(2 * 1024 * 1024 + 10));
    add("huge", serde_json::to_vec(&v).expect("json"));
    for (n, b) in &damaged {
        std::fs::write(s.join(n), b).expect("write damaged");
    }
    // A symlink with an entry's name, pointing at a valid entry elsewhere:
    // not a regular file, so damaged; its target is not read.
    let outside = fx.dir.path().join("outside.json");
    let mut v = good.clone();
    v["turn_id"] = json!("vialink");
    v["text"] = json!("through a symlink");
    std::fs::write(&outside, serde_json::to_vec(&v).expect("json")).expect("outside");
    let link = name(99, "vialink");
    std::os::unix::fs::symlink(&outside, s.join(&link)).expect("symlink");
    write(&s, &name(100, "ok1"), &good);

    fx.start();
    assert!(waiting(&s).is_empty(), "left: {:?}", waiting(&s));
    let d = s.join("damaged");
    for (n, b) in &damaged {
        assert_eq!(
            std::fs::read(d.join(n)).unwrap_or_else(|e| panic!("{n} not in damaged/: {e}")),
            *b,
            "{n} changed when set aside"
        );
    }
    assert!(
        std::fs::symlink_metadata(d.join(&link))
            .expect("the symlink is in damaged/")
            .file_type()
            .is_symlink()
    );
    let total = damaged.len() as u64 + 1;
    let h = fx.health();
    assert_eq!(h.lost_turns, total);
    assert_eq!(lost(&h, "damaged"), total);
    assert!(h.last_loss_at.is_some());
    assert_eq!(h.spool.replayed, 1, "the good entry still replays");
    let turns = fx.stored_turns();
    assert_eq!(turns.len(), 1, "only the good entry is stored: {turns:?}");
    assert_eq!(turns[0].turn_id, "ok1");
    assert_eq!(
        std::fs::read(&outside).expect("outside"),
        serde_json::to_vec(&v).expect("json"),
        "the symlink target was touched"
    );
}

#[test]
fn set_aside_files_are_never_deleted_across_restarts() {
    let mut fx = Fx::bare();
    let s = make_spool(&fx);
    std::fs::write(s.join(name(1, "bad")), b"not json").expect("bad");
    fx.start();
    fx.running().replay_now();
    fx.restart();
    fx.running().replay_now();
    let h = fx.health();
    assert_eq!(h.lost_turns, 1);
    fx.stop();
    assert_eq!(
        std::fs::read(s.join("damaged").join(name(1, "bad"))).expect("kept"),
        b"not json"
    );
}

/// R11 as restated by decision 054 §1: at start, a `.tmp-` older than 2 s is
/// set aside (here 10 s old). A fresh one stays: `spool_limits.rs`.
#[test]
fn a_tmp_file_at_start_is_set_aside_as_incomplete() {
    let mut fx = Fx::bare();
    let s = make_spool(&fx);
    std::fs::write(s.join(".tmp-0123abcd"), b"{\"turn_id\": \"half").expect("tmp");
    set_mtime(
        &s.join(".tmp-0123abcd"),
        SystemTime::now() - Duration::from_secs(10),
    );
    fx.start();
    assert!(waiting(&s).is_empty(), "left: {:?}", waiting(&s));
    assert_eq!(
        std::fs::read(s.join("damaged").join(".tmp-0123abcd")).expect("set aside"),
        b"{\"turn_id\": \"half"
    );
    let h = fx.health();
    assert_eq!(lost(&h, "incomplete"), 1);
    assert_eq!(lost(&h, "damaged"), 0);
    assert_eq!(h.lost_turns, 1);
    assert!(fx.stored_turns().is_empty());
}

#[test]
fn while_running_a_fresh_tmp_stays_and_an_old_one_is_set_aside() {
    let fx = Fx::new();
    let s = make_spool(&fx);
    let fresh = s.join(".tmp-fresh");
    let old = s.join(".tmp-old");
    std::fs::write(&fresh, b"being written").expect("fresh");
    std::fs::write(&old, b"crashed").expect("old");
    set_mtime(&old, SystemTime::now() - Duration::from_secs(61 + 30));
    // Just under 60 s: still a shim that may be writing.
    let young = s.join(".tmp-young");
    std::fs::write(&young, b"slow writer").expect("young");
    set_mtime(&young, SystemTime::now() - Duration::from_secs(45));
    fx.running().replay_now();
    assert_eq!(
        waiting(&s),
        BTreeSet::from([".tmp-fresh".to_string(), ".tmp-young".to_string()])
    );
    assert_eq!(
        std::fs::read(s.join("damaged").join(".tmp-old")).expect("set aside"),
        b"crashed"
    );
    let h = fx.health();
    assert_eq!(lost(&h, "incomplete"), 1);
    assert_eq!(h.lost_turns, 1);
}

// ---------------------------------------------------------------- R9: unsafe spool folder

#[test]
fn an_unsafe_spool_folder_is_not_read_and_the_daemon_starts() {
    for m in [0o755, 0o770, 0o707] {
        let mut fx = Fx::bare();
        let s = make_spool(&fx);
        let n = name(1, "u1");
        write(&s, &n, &entry("u1", "cc", "s1", "owner", "x"));
        std::fs::write(s.join(".tmp-x"), b"half").expect("tmp");
        std::fs::set_permissions(&s, std::fs::Permissions::from_mode(m)).expect("chmod");
        fx.start();
        fx.running().replay_now();
        let h = fx.health();
        assert!(
            h.spool.unsafe_spool.is_some(),
            "mode {m:o}: unsafe-spool not reported"
        );
        assert_eq!(h.spool.replayed, 0);
        let after = names(&s);
        assert_eq!(
            after,
            BTreeSet::from([n.clone(), ".tmp-x".to_string()]),
            "mode {m:o}: the folder was touched"
        );
        assert!(
            fx.stored_turns().is_empty(),
            "mode {m:o}: read an unsafe spool"
        );
        assert_eq!(
            std::fs::symlink_metadata(&s)
                .expect("stat")
                .permissions()
                .mode()
                & 0o777,
            m,
            "the daemon must not fix the mode"
        );
    }
}

#[test]
fn a_symlinked_or_file_spool_is_unsafe() {
    let mut fx = Fx::bare();
    let real = fx.dir.path().join("real-spool");
    std::fs::create_dir(&real).expect("mkdir");
    std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o700)).expect("chmod");
    write(
        &real,
        &name(1, "l1"),
        &entry("l1", "cc", "s1", "owner", "x"),
    );
    std::os::unix::fs::symlink(&real, spool(&fx)).expect("symlink");
    fx.start();
    assert!(fx.health().spool.unsafe_spool.is_some());
    assert!(fx.stored_turns().is_empty());
    assert_eq!(names(&real).len(), 1, "read through the symlink");

    let mut fx = Fx::bare();
    std::fs::write(spool(&fx), b"a file").expect("file");
    fx.start();
    assert!(fx.health().spool.unsafe_spool.is_some());
}

/// Design §1.2 clarification "`damaged/` unsafe": `set_aside` refuses, the
/// damaged entry stays in the spool, nothing is deleted, and health shows
/// `unsafe-spool`.
#[test]
fn an_unsafe_damaged_folder_keeps_the_entry_and_reports_unsafe_spool() {
    let mut fx = Fx::bare();
    let s = make_spool(&fx);
    let d = s.join("damaged");
    std::fs::create_dir(&d).expect("mkdir damaged");
    std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    std::fs::write(d.join("older"), b"kept from before").expect("older");
    let bad = name(1, "bad");
    std::fs::write(s.join(&bad), b"not json").expect("bad");
    fx.start();
    fx.running().replay_now();
    assert_eq!(
        waiting(&s),
        BTreeSet::from([bad.clone()]),
        "the entry must stay"
    );
    assert_eq!(std::fs::read(s.join(&bad)).expect("entry"), b"not json");
    assert_eq!(names(&d), BTreeSet::from(["older".to_string()]));
    assert_eq!(
        std::fs::read(d.join("older")).expect("older"),
        b"kept from before"
    );
    assert_eq!(
        std::fs::symlink_metadata(&d)
            .expect("stat")
            .permissions()
            .mode()
            & 0o777,
        0o755,
        "the daemon must not fix the mode"
    );
    assert!(
        fx.health().spool.unsafe_spool.is_some(),
        "unsafe-spool not reported"
    );
    assert!(fx.stored_turns().is_empty());
}

#[test]
fn no_spool_folder_is_fine() {
    let fx = Fx::new();
    fx.running().replay_now();
    let h = fx.health();
    assert_eq!(h.spool.unsafe_spool, None);
    assert_eq!(h.spool.waiting, 0);
    assert_eq!(h.lost_turns, 0);
    assert!(h.lost_by_reason.is_empty());
    assert_eq!(h.last_loss_at, None);
}

// ---------------------------------------------------------------- R12: loss marks in health

#[test]
fn loss_marks_are_counted_by_reason_with_the_newest_time() {
    let mut fx = Fx::bare();
    let s = make_spool(&fx);
    let l = s.join("lost");
    std::fs::create_dir(&l).expect("lost");
    std::fs::set_permissions(&l, std::fs::Permissions::from_mode(0o700)).expect("chmod");
    let mark = |reason: &str| {
        serde_json::to_vec(&json!({
            "reason": reason, "host": "cc", "session_id": "s1", "project": "/p",
            "role": "owner", "occurred_at": "2026-11-24T10:00:00.000Z",
        }))
        .expect("json")
    };
    let old = UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    let newest = UNIX_EPOCH + Duration::from_secs(1_800_000_000); // 2027-01-15T08:00:00Z
    let files = [
        ("00000000000000000001-a", mark("refused:invalid-field")),
        ("00000000000000000002-b", mark("refused:invalid-field")),
        (
            "00000000000000000003-c",
            mark("spool-write-failed:StorageFull"),
        ),
        ("00000000000000000004-d", mark("not-utf8")),
        ("00000000000000000005-e", b"\xffgarbled".to_vec()),
    ];
    for (n, b) in &files {
        std::fs::write(l.join(n), b).expect("mark");
        set_mtime(&l.join(n), old);
    }
    set_mtime(&l.join("00000000000000000003-c"), newest);
    fx.start();
    let h = fx.health();
    assert_eq!(h.lost_turns, 5);
    assert_eq!(lost(&h, "refused:invalid-field"), 2);
    assert_eq!(lost(&h, "spool-write-failed:StorageFull"), 1);
    assert_eq!(lost(&h, "not-utf8"), 1);
    assert_eq!(lost(&h, "lost"), 1, "an unreadable mark still counts");
    let at = h.last_loss_at.clone().expect("capture failed at …");
    assert!(at.starts_with("2027-01-15T08:00:00"), "{at:?}");
    fx.stop();
    assert_eq!(names(&l).len(), 5, "the daemon deleted a loss mark");
}

#[test]
fn health_json_carries_the_new_fields() {
    let mut fx = Fx::bare();
    let s = make_spool(&fx);
    std::fs::write(s.join(name(1, "bad")), b"not json").expect("bad");
    write(&s, &name(2, "ok"), &entry("ok", "cc", "s1", "owner", "x"));
    fx.start();
    let mut c = fx.conn();
    let r = c.get("/v0/health");
    c.close();
    assert_eq!(r.status, 200, "{}", r.text());
    let v = r.json();
    assert_eq!(v["lost_turns"], json!(1));
    assert_eq!(v["lost_by_reason"], json!({"damaged": 1}));
    assert!(v["last_loss_at"].is_string(), "{v}");
    assert_eq!(v["spool"]["waiting"], json!(0));
    assert_eq!(v["spool"]["replayed"], json!(1));
    assert!(v["spool"].get("unsafe_spool").is_some(), "{v}");
    assert_eq!(v["spool"]["unsafe_spool"], Value::Null);
}

// ---------------------------------------------------------------- R9: the 5 s timer

#[test]
fn the_timer_replays_an_entry_written_after_start() {
    let mut fx = Fx::new();
    let s = make_spool(&fx);
    let p = write(
        &s,
        &name(1, "tick"),
        &entry("tick", "cc", "s1", "owner", "x"),
    );
    let t0 = Instant::now();
    while p.exists() && t0.elapsed() < Duration::from_secs(7) {
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(!p.exists(), "not replayed within 7 s");
    let turns = fx.stored_turns();
    assert_eq!(turns.len(), 1);
    assert_eq!(turns[0].turn_id, "tick");
}

//! specs/D2 design §1.1, §4 (`core/tests/spool.rs`): the spool format and
//! every file operation on it. R3 (id and time), R4 (checks), R6 (atomic
//! entry, modes), R7 (loss mark, never the text), R11 (damage, set aside,
//! never deleted), R12 (losses by reason, newest). Decisions 040, 053.
//!
//! Written by the test author from the spec only.

use std::collections::BTreeSet;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use phrone_core::spool::{self, MAX_BODY, MAX_ENTRY, STALE_TMP, SpoolTurn, TMP_PREFIX, VERSION};
use phrone_core::turnlog::Role;
use serde_json::{Value, json};

// ---------------------------------------------------------------- helpers

fn own_uid() -> u32 {
    let f = tempfile::NamedTempFile::new().expect("temp file");
    f.as_file().metadata().expect("metadata").uid()
}

fn tmp() -> tempfile::TempDir {
    tempfile::Builder::new()
        .prefix("phsp-")
        .tempdir()
        .expect("temp dir")
}

/// A 0700 spool folder inside a temp dir.
fn spool_dir(t: &tempfile::TempDir) -> PathBuf {
    let s = t.path().join("spool");
    std::fs::create_dir(&s).expect("mkdir spool");
    std::fs::set_permissions(&s, std::fs::Permissions::from_mode(0o700)).expect("chmod");
    s
}

const TEXT: &str = "  the owner's words, verbatim:\n\t\"quoted\" — ünïcödé ✓\n\n";
const ID: &str = "0123456789abcdef0123456789abcdef";

fn turn() -> SpoolTurn {
    SpoolTurn {
        turn_id: ID.into(),
        host: "cc".into(),
        session_id: "sess-1".into(),
        project: "/work/p1".into(),
        role: Role::Owner,
        text: TEXT.into(),
        occurred_at: "2026-11-24T10:15:30.123Z".into(),
    }
}

/// The JSON an entry holds (R6): the seven body fields, `v`, `spooled_at`.
fn entry_value(t: &SpoolTurn) -> Value {
    json!({
        "turn_id": t.turn_id,
        "host": t.host,
        "session_id": t.session_id,
        "project": t.project,
        "role": t.role.as_str(),
        "text": t.text,
        "occurred_at": t.occurred_at,
        "v": 1,
        "spooled_at": "2026-11-24T10:15:30.200Z",
    })
}

fn names(dir: &Path) -> BTreeSet<String> {
    match std::fs::read_dir(dir) {
        Ok(rd) => rd
            .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
            .collect(),
        Err(_) => BTreeSet::new(),
    }
}

fn mode(p: &Path) -> u32 {
    std::fs::symlink_metadata(p).expect("stat").mode() & 0o777
}

fn is_rfc3339_millis_utc(s: &str) -> bool {
    let b = s.as_bytes();
    let digits = |r: std::ops::Range<usize>| b[r].iter().all(u8::is_ascii_digit);
    b.len() == 24
        && digits(0..4)
        && b[4] == b'-'
        && digits(5..7)
        && b[7] == b'-'
        && digits(8..10)
        && b[10] == b'T'
        && digits(11..13)
        && b[13] == b':'
        && digits(14..16)
        && b[16] == b':'
        && digits(17..19)
        && b[19] == b'.'
        && digits(20..23)
        && b[23] == b'Z'
}

fn set_mtime(p: &Path, t: SystemTime) {
    std::fs::File::options()
        .write(true)
        .open(p)
        .expect("open for mtime")
        .set_modified(t)
        .expect("set_modified");
}

// ---------------------------------------------------------------- constants

#[test]
fn constants_are_the_designed_values() {
    assert_eq!(VERSION, 1);
    assert_eq!(MAX_BODY, 1024 * 1024);
    assert_eq!(MAX_ENTRY, 2 * 1024 * 1024);
    assert_eq!(TMP_PREFIX, ".tmp-");
    assert_eq!(STALE_TMP, Duration::from_secs(60));
}

// ---------------------------------------------------------------- R3: id and time

#[test]
fn new_turn_id_is_32_lowercase_hex_and_differs_each_call() {
    let mut seen = BTreeSet::new();
    for _ in 0..200 {
        let id = spool::new_turn_id();
        assert_eq!(id.len(), 32, "{id:?}");
        assert!(
            id.bytes()
                .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c)),
            "not lowercase hex: {id:?}"
        );
        assert!(seen.insert(id.clone()), "repeated id {id:?}");
    }
}

#[test]
fn now_rfc3339_is_utc_with_milliseconds_and_now() {
    let s = spool::now_rfc3339();
    assert!(is_rfc3339_millis_utc(&s), "{s:?}");
    // The same clock as now_nanos: the year and day agree with the system clock.
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_secs();
    let year = 1970 + secs / 31_556_952; // close enough away from New Year
    assert!(
        s.starts_with(&format!("{year}-"))
            || s.starts_with(&format!("{}-", year + 1))
            || s.starts_with(&format!("{}-", year - 1)),
        "{s:?}"
    );
}

#[test]
fn now_nanos_is_the_system_clock_in_nanoseconds() {
    let before = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let n = spool::now_nanos();
    let after = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    assert!(before <= n && n <= after, "{before} <= {n} <= {after}");
}

// ---------------------------------------------------------------- entry names

#[test]
fn entry_name_is_twenty_digit_nanos_dash_id_json() {
    assert_eq!(
        spool::entry_name(42, "abc"),
        "00000000000000000042-abc.json"
    );
    let n: u128 = 1_764_000_000_123_456_789;
    assert_eq!(
        spool::entry_name(n, ID),
        format!("01764000000123456789-{ID}.json")
    );
}

#[test]
fn entry_names_sort_in_time_order() {
    // Fixed width: a lexical sort is a numeric sort (R10 replays in name order).
    let times: [u128; 5] = [9, 10, 99, 1_000_000_000, 1_764_000_000_123_456_789];
    let mut by_name: Vec<String> = times
        .iter()
        .rev()
        .map(|n| spool::entry_name(*n, "zz"))
        .collect();
    by_name.sort();
    let want: Vec<String> = times.iter().map(|n| spool::entry_name(*n, "zz")).collect();
    assert_eq!(by_name, want);
}

// ---------------------------------------------------------------- R4: check and body

#[test]
fn check_accepts_a_good_turn_and_empty_project_and_text() {
    assert_eq!(turn().check(), Ok(()));
    let mut t = turn();
    t.project = String::new();
    t.text = String::new();
    assert_eq!(t.check(), Ok(()), "project and text may be empty");
}

#[test]
fn check_names_each_rule_broken() {
    type Case = (&'static str, fn(&mut SpoolTurn));
    let cases: [Case; 4] = [
        ("empty-host", |t| t.host.clear()),
        ("empty-session", |t| t.session_id.clear()),
        ("empty-turn-id", |t| t.turn_id.clear()),
        ("host-colon", |t| t.host = "c:c".into()),
    ];
    for (want, f) in cases {
        let mut t = turn();
        f(&mut t);
        let e = t.check().expect_err(want);
        assert!(e.contains(want), "check gave {e:?}, want {want:?}");
    }
}

#[test]
fn check_body_size_bound_is_max_body_inclusive() {
    let mut t = turn();
    t.text = String::new();
    let base = t.body().len();
    assert!(base < MAX_BODY);
    t.text = "a".repeat(MAX_BODY - base);
    assert_eq!(t.body().len(), MAX_BODY, "an 'a' adds one byte to the body");
    assert_eq!(t.check(), Ok(()), "a body of exactly MAX_BODY is allowed");
    t.text.push('a');
    let e = t.check().expect_err("one byte over");
    assert!(e.contains("too-large"), "{e:?}");
}

#[test]
fn body_is_the_seven_fields_and_nothing_else() {
    for role in [Role::Owner, Role::Agent] {
        let mut t = turn();
        t.role = role;
        let v: Value = serde_json::from_slice(&t.body()).expect("body is JSON");
        let want = json!({
            "turn_id": ID,
            "host": "cc",
            "session_id": "sess-1",
            "project": "/work/p1",
            "role": role.as_str(),
            "text": TEXT,
            "occurred_at": "2026-11-24T10:15:30.123Z",
        });
        assert_eq!(v, want);
    }
}

// ---------------------------------------------------------------- ensure_dir

#[test]
fn ensure_dir_creates_0700() {
    let t = tmp();
    let d = t.path().join("spool");
    spool::ensure_dir(&d, own_uid()).expect("create");
    let m = std::fs::symlink_metadata(&d).expect("stat");
    assert!(m.is_dir());
    assert_eq!(m.mode() & 0o777, 0o700);
    // An existing safe folder is accepted again.
    spool::ensure_dir(&d, own_uid()).expect("existing 0700 folder");
}

#[test]
fn ensure_dir_refuses_a_0755_folder_and_leaves_it() {
    let t = tmp();
    let d = t.path().join("spool");
    std::fs::create_dir(&d).expect("mkdir");
    std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    assert!(spool::ensure_dir(&d, own_uid()).is_err());
    assert_eq!(mode(&d), 0o755, "ensure_dir must not fix the mode");
    for m in [0o710, 0o701, 0o750, 0o720] {
        std::fs::set_permissions(&d, std::fs::Permissions::from_mode(m)).expect("chmod");
        assert!(spool::ensure_dir(&d, own_uid()).is_err(), "mode {m:o}");
    }
}

#[test]
fn ensure_dir_refuses_a_file_a_symlink_and_another_owner() {
    let t = tmp();
    let file = t.path().join("file");
    std::fs::write(&file, b"x").expect("file");
    assert!(spool::ensure_dir(&file, own_uid()).is_err(), "a file");

    let real = t.path().join("real");
    std::fs::create_dir(&real).expect("mkdir");
    std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o700)).expect("chmod");
    let link = t.path().join("link");
    std::os::unix::fs::symlink(&real, &link).expect("symlink");
    assert!(
        spool::ensure_dir(&link, own_uid()).is_err(),
        "a symlink to a 0700 folder"
    );

    assert!(
        spool::ensure_dir(&real, own_uid().wrapping_add(1)).is_err(),
        "owned by another uid"
    );
}

// ---------------------------------------------------------------- R6: write_entry

#[test]
fn write_entry_leaves_only_the_final_file_0600_that_parses_back() {
    let t = tmp();
    let s = spool_dir(&t);
    let n: u128 = 1_764_000_000_000_000_001;
    let p = spool::write_entry(&s, &turn(), "2026-11-24T10:15:30.200Z", n).expect("write");
    assert_eq!(p, s.join(spool::entry_name(n, ID)));
    assert_eq!(
        names(&s),
        BTreeSet::from([spool::entry_name(n, ID)]),
        "only the final entry, no temp file left"
    );
    let m = std::fs::symlink_metadata(&p).expect("stat");
    assert!(m.file_type().is_file());
    assert_eq!(m.mode() & 0o777, 0o600);
    assert_eq!(mode(&s), 0o700, "the spool folder stays 0700");

    let bytes = std::fs::read(&p).expect("read");
    assert_eq!(spool::parse_entry(&bytes), Ok(turn()));
    let v: Value = serde_json::from_slice(&bytes).expect("entry is JSON");
    assert_eq!(v["v"], json!(1));
    assert_eq!(v["spooled_at"], json!("2026-11-24T10:15:30.200Z"));
    assert_eq!(v["text"], json!(TEXT), "text verbatim");
    let keys: BTreeSet<&str> = v
        .as_object()
        .expect("object")
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        keys,
        BTreeSet::from([
            "turn_id",
            "host",
            "session_id",
            "project",
            "role",
            "text",
            "occurred_at",
            "v",
            "spooled_at"
        ])
    );
}

#[test]
fn write_entry_agent_role_round_trips() {
    let t = tmp();
    let s = spool_dir(&t);
    let mut a = turn();
    a.role = Role::Agent;
    let p = spool::write_entry(&s, &a, "2026-11-24T10:15:30.200Z", 7).expect("write");
    assert_eq!(spool::parse_entry(&std::fs::read(&p).expect("read")), Ok(a));
}

#[test]
fn write_entry_into_a_read_only_folder_fails_and_leaves_nothing() {
    let t = tmp();
    let s = spool_dir(&t);
    std::fs::set_permissions(&s, std::fs::Permissions::from_mode(0o500)).expect("chmod");
    let r = spool::write_entry(&s, &turn(), "2026-11-24T10:15:30.200Z", 1);
    std::fs::set_permissions(&s, std::fs::Permissions::from_mode(0o700)).expect("chmod back");
    assert!(r.is_err(), "write into a 0500 folder succeeded: {r:?}");
    assert!(names(&s).is_empty(), "left {:?}", names(&s));
}

// ---------------------------------------------------------------- R11: parse_entry

#[test]
fn parse_entry_accepts_exactly_the_written_shape() {
    let v = entry_value(&turn());
    let bytes = serde_json::to_vec(&v).expect("json");
    assert_eq!(spool::parse_entry(&bytes), Ok(turn()));
}

#[test]
fn parse_entry_refuses_each_damage_kind() {
    let good = entry_value(&turn());
    let mut cases: Vec<(String, Vec<u8>)> = vec![
        ("empty file".into(), Vec::new()),
        ("not JSON".into(), b"{\"turn_id\": \"abc\", ".to_vec()),
        ("not UTF-8".into(), vec![0xff, 0xfe, 0x00, 0x7b]),
        ("JSON array".into(), b"[1,2,3]".to_vec()),
        ("JSON string".into(), b"\"text\"".to_vec()),
    ];
    let fields = [
        "turn_id",
        "host",
        "session_id",
        "project",
        "role",
        "text",
        "occurred_at",
        "v",
        "spooled_at",
    ];
    for f in fields {
        let mut v = good.clone();
        v.as_object_mut().expect("object").remove(f);
        cases.push((
            format!("missing {f}"),
            serde_json::to_vec(&v).expect("json"),
        ));
        let mut v = good.clone();
        v[f] = if f == "v" { json!("1") } else { json!(5) };
        cases.push((
            format!("{f} of the wrong type"),
            serde_json::to_vec(&v).expect("json"),
        ));
        let mut v = good.clone();
        v[f] = Value::Null;
        cases.push((format!("{f} null"), serde_json::to_vec(&v).expect("json")));
    }
    for (what, v) in [
        ("unknown field", {
            let mut v = good.clone();
            v["standing"] = json!("human_observed");
            v
        }),
        ("v = 2", {
            let mut v = good.clone();
            v["v"] = json!(2);
            v
        }),
        ("v = 0", {
            let mut v = good.clone();
            v["v"] = json!(0);
            v
        }),
        ("role not owner or agent", {
            let mut v = good.clone();
            v["role"] = json!("robot");
            v
        }),
    ] {
        cases.push((what.into(), serde_json::to_vec(&v).expect("json")));
    }
    for (what, bytes) in cases {
        let r = spool::parse_entry(&bytes);
        match r {
            Err(e) => assert!(!e.is_empty(), "{what}: the error names no damage"),
            Ok(t) => panic!("{what}: parsed as {t:?}"),
        }
    }
}

// ---------------------------------------------------------------- scan

#[test]
fn scan_lists_entries_in_name_order_and_tmp_with_age_ignoring_the_rest() {
    let t = tmp();
    let s = spool_dir(&t);
    let e3 = spool::entry_name(300, "c");
    let e1 = spool::entry_name(100, "a");
    let e2 = spool::entry_name(200, "b");
    for n in [&e3, &e1, &e2] {
        std::fs::write(s.join(n), b"{}").expect("entry");
    }
    std::fs::create_dir(s.join("damaged")).expect("damaged");
    std::fs::write(s.join("damaged").join(spool::entry_name(50, "x")), b"{}").expect("x");
    std::fs::create_dir(s.join("lost")).expect("lost");
    std::fs::write(s.join("notes.txt"), b"not an entry").expect("notes");
    let old = s.join(".tmp-old");
    std::fs::write(&old, b"half").expect("tmp");
    set_mtime(&old, SystemTime::now() - Duration::from_secs(120));
    let fresh = s.join(".tmp-fresh");
    std::fs::write(&fresh, b"half").expect("tmp");

    let sc = spool::scan(&s).expect("scan");
    assert_eq!(sc.entries, vec![s.join(&e1), s.join(&e2), s.join(&e3)]);
    let mut tmp: Vec<(PathBuf, Duration)> = sc.tmp;
    tmp.sort();
    assert_eq!(tmp.len(), 2, "{tmp:?}");
    let age = |p: &Path| {
        tmp.iter()
            .find(|(q, _)| q == p)
            .map(|(_, a)| *a)
            .unwrap_or_else(|| panic!("{} not listed", p.display()))
    };
    let a_old = age(&old);
    assert!(
        a_old >= Duration::from_secs(119) && a_old < Duration::from_secs(600),
        "{a_old:?}"
    );
    assert!(age(&fresh) < Duration::from_secs(30), "{:?}", age(&fresh));
}

#[test]
fn scan_of_an_empty_spool_is_empty() {
    let t = tmp();
    let s = spool_dir(&t);
    let sc = spool::scan(&s).expect("scan");
    assert!(sc.entries.is_empty());
    assert!(sc.tmp.is_empty());
}

// ---------------------------------------------------------------- R11: set_aside

#[test]
fn set_aside_moves_content_unchanged_into_damaged_0700() {
    let t = tmp();
    let s = spool_dir(&t);
    let name = spool::entry_name(1, "bad");
    let f = s.join(&name);
    let content = b"\x00\xffnot an entry\n".to_vec();
    std::fs::write(&f, &content).expect("write");
    let p = spool::set_aside(&s, &f, own_uid()).expect("set aside");
    assert_eq!(p, s.join("damaged").join(&name));
    assert!(!f.exists(), "still in the spool");
    assert_eq!(std::fs::read(&p).expect("read"), content);
    assert_eq!(mode(&s.join("damaged")), 0o700);
}

#[test]
fn set_aside_adds_a_suffix_on_a_clash_and_never_deletes() {
    let t = tmp();
    let s = spool_dir(&t);
    let name = ".tmp-0123";
    let f = s.join(name);
    std::fs::write(&f, b"first").expect("write");
    let p1 = spool::set_aside(&s, &f, own_uid()).expect("first");
    std::fs::write(&f, b"second").expect("write");
    let p2 = spool::set_aside(&s, &f, own_uid()).expect("second");
    std::fs::write(&f, b"third").expect("write");
    let p3 = spool::set_aside(&s, &f, own_uid()).expect("third");
    assert_ne!(p1, p2);
    assert_ne!(p2, p3);
    assert_ne!(p1, p3);
    for p in [&p1, &p2, &p3] {
        assert_eq!(p.parent(), Some(s.join("damaged").as_path()));
        let n = p.file_name().expect("name").to_string_lossy().into_owned();
        assert!(n.starts_with(name), "{n:?} lost the original name");
    }
    assert_eq!(std::fs::read(&p1).expect("p1"), b"first");
    assert_eq!(std::fs::read(&p2).expect("p2"), b"second");
    assert_eq!(std::fs::read(&p3).expect("p3"), b"third");
    assert_eq!(names(&s.join("damaged")).len(), 3);
}

#[test]
fn set_aside_moves_a_symlink_itself_not_its_target() {
    let t = tmp();
    let s = spool_dir(&t);
    let target = t.path().join("elsewhere.json");
    std::fs::write(&target, b"target").expect("target");
    let link = s.join(spool::entry_name(5, "link"));
    std::os::unix::fs::symlink(&target, &link).expect("symlink");
    let p = spool::set_aside(&s, &link, own_uid()).expect("set aside");
    assert!(
        std::fs::symlink_metadata(&p)
            .expect("stat")
            .file_type()
            .is_symlink()
    );
    assert_eq!(
        std::fs::read(&target).expect("target"),
        b"target",
        "target untouched"
    );
}

#[test]
fn set_aside_refuses_an_unsafe_damaged_folder() {
    let t = tmp();
    let s = spool_dir(&t);
    let d = s.join("damaged");
    std::fs::create_dir(&d).expect("mkdir");
    std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o777)).expect("chmod");
    let f = s.join(".tmp-x");
    std::fs::write(&f, b"x").expect("write");
    assert!(spool::set_aside(&s, &f, own_uid()).is_err());
    assert_eq!(
        std::fs::read(&f).expect("still there"),
        b"x",
        "never deleted"
    );
}

// ---------------------------------------------------------------- R7: loss marks

#[test]
fn loss_mark_has_reason_and_metadata_never_the_text() {
    let t = tmp();
    let s = spool_dir(&t);
    let mut lt = turn();
    lt.text = "phrone-d2-secret-words-in-the-turn".into();
    let n: u128 = 1_764_000_000_000_000_042;
    let p = spool::write_loss_mark(&s, &lt, "refused:invalid-field", n, own_uid()).expect("mark");
    assert_eq!(p, s.join("lost").join(format!("{n:020}-{ID}")));
    assert_eq!(mode(&s.join("lost")), 0o700);
    let bytes = std::fs::read(&p).expect("read");
    let raw = String::from_utf8_lossy(&bytes);
    assert!(
        !raw.contains("secret-words"),
        "the mark holds the text: {raw}"
    );
    let v: Value = serde_json::from_slice(&bytes).expect("mark is JSON");
    assert_eq!(v["reason"], json!("refused:invalid-field"));
    assert_eq!(v["host"], json!("cc"));
    assert_eq!(v["session_id"], json!("sess-1"));
    assert_eq!(v["project"], json!("/work/p1"));
    assert_eq!(v["role"], json!("owner"));
    assert_eq!(v["occurred_at"], json!("2026-11-24T10:15:30.123Z"));
    assert!(v.get("text").is_none(), "{v}");
    // No entry in the spool itself.
    assert_eq!(names(&s), BTreeSet::from(["lost".to_string()]));
}

#[test]
fn loss_mark_fails_when_the_spool_is_read_only() {
    let t = tmp();
    let s = spool_dir(&t);
    std::fs::set_permissions(&s, std::fs::Permissions::from_mode(0o500)).expect("chmod");
    let r = spool::write_loss_mark(&s, &turn(), "spool-write-failed:x", 1, own_uid());
    std::fs::set_permissions(&s, std::fs::Permissions::from_mode(0o700)).expect("chmod back");
    assert!(r.is_err(), "{r:?}");
}

// ---------------------------------------------------------------- R12: losses

#[test]
fn losses_of_a_missing_or_clean_spool_are_zero() {
    let t = tmp();
    let l = spool::losses(&t.path().join("no-such-spool"));
    assert_eq!(l.total, 0);
    assert!(l.by_reason.is_empty());
    assert_eq!(l.newest, None);
    let s = spool_dir(&t);
    std::fs::write(s.join(spool::entry_name(1, "a")), b"{}").expect("a waiting entry");
    let l = spool::losses(&s);
    assert_eq!(l.total, 0, "a waiting entry is not a loss");
    assert_eq!(l.newest, None);
}

#[test]
fn losses_count_by_reason_and_give_the_newest_time() {
    let t = tmp();
    let s = spool_dir(&t);
    let damaged = s.join("damaged");
    let lost = s.join("lost");
    for d in [&damaged, &lost] {
        std::fs::create_dir(d).expect("mkdir");
        std::fs::set_permissions(d, std::fs::Permissions::from_mode(0o700)).expect("chmod");
    }
    let old = UNIX_EPOCH + Duration::from_secs(1_700_000_000); // 2023-11-14T22:13:20Z
    let newest = UNIX_EPOCH + Duration::from_secs(1_800_000_000); // 2027-01-15T08:00:00Z
    let mut files = Vec::new();
    for (i, n) in ["a", "b"].iter().enumerate() {
        let p = damaged.join(spool::entry_name(i as u128, n));
        std::fs::write(&p, b"junk").expect("damaged");
        files.push(p);
    }
    let p = damaged.join(".tmp-abc");
    std::fs::write(&p, b"half").expect("tmp");
    files.push(p);
    let mark =
        |reason: &str| serde_json::to_vec(&json!({"reason": reason, "host": "cc"})).expect("json");
    for (i, r) in ["refused:invalid-field", "refused:invalid-field", "not-utf8"]
        .iter()
        .enumerate()
    {
        let p = lost.join(format!("{:020}-id{i}", i));
        std::fs::write(&p, mark(r)).expect("mark");
        files.push(p);
    }
    let p = lost.join(format!("{:020}-garbled", 9));
    std::fs::write(&p, b"\xff not json").expect("garbled");
    files.push(p.clone());
    for f in &files {
        set_mtime(f, old);
    }
    set_mtime(&p, newest);

    let l = spool::losses(&s);
    assert_eq!(l.total, 7);
    let want: std::collections::BTreeMap<String, u64> = [
        ("damaged", 2),
        ("incomplete", 1),
        ("refused:invalid-field", 2),
        ("not-utf8", 1),
        ("lost", 1),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v))
    .collect();
    assert_eq!(l.by_reason, want);
    let n = l.newest.expect("newest");
    assert!(n.starts_with("2027-01-15T08:00:00"), "{n:?}");
    assert!(n.ends_with('Z') || n.ends_with("+00:00"), "{n:?}");
}

#[test]
fn losses_ignore_waiting_entries_and_tmp_files_in_the_spool_itself() {
    let t = tmp();
    let s = spool_dir(&t);
    std::fs::write(s.join(".tmp-writing"), b"half").expect("tmp");
    std::fs::write(s.join(spool::entry_name(3, "w")), b"{}").expect("entry");
    std::fs::create_dir(s.join("lost")).expect("lost");
    std::fs::write(
        s.join("lost").join(format!("{:020}-x", 1)),
        br#"{"reason":"too-large"}"#,
    )
    .expect("mark");
    let l = spool::losses(&s);
    assert_eq!(l.total, 1);
    assert_eq!(l.by_reason.get("too-large"), Some(&1));
    assert!(l.newest.is_some());
}

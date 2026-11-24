//! specs/D1 mutation run 1 (`specs/D1/mutation.md`, table G): behaviour of
//! `Store::open_existing_with_keys` (review M2, re-review M2), the turn log's
//! counters (R13, R19), `check_new` (R12, R15; api-v0 §4.10 "host may not
//! contain `:`") and the registry subset (R17, design §4) that no test
//! checked before.

mod common;

use std::path::{Path, PathBuf};

use common::*;
use phrone_core::registry::{Registry, RegistryError};
use phrone_core::store::{Store, StoreError};
use phrone_core::turnlog::{NewTurn, Role, Standing, TurnLog, TurnLogError};
use serde_json::json;

// ---------------------------------------------------------------- store

fn open_existing(p: &Path) -> Result<Store, StoreError> {
    Store::open_existing_with_keys(
        p,
        fixed_clock(),
        seq_ids("ex", 1),
        keyring(&keys_path(p), 7),
    )
}

/// G `store.rs:194-197, 205`: a valid store written earlier opens, with its
/// events and its id (deleting the `!`, or `!= 1` on byte 18 or 19, refuses
/// every valid store).
#[test]
fn open_existing_opens_a_valid_store() {
    let (_d, p) = temp_db();
    store_with(&p, 3);
    let id = Store::open(&p).expect("open").store_id().expect("id");
    let s = open_existing(&p).unwrap_or_else(|e| panic!("valid store refused: {e:?}"));
    assert_eq!(s.last_seq().expect("last_seq"), 3);
    assert_eq!(s.stored().expect("stored").len(), 3);
    assert_eq!(s.store_id().expect("id"), id);
    assert!(s.verify().is_ok(), "chain verifies");
}

/// G `store.rs:194-196` (each `&&` → `||`): a file whose bytes 18 and 19 say
/// "rollback journal" but which does not start with the SQLite magic is not
/// a Phrone store; it is refused as such and left byte for byte unchanged.
#[test]
fn open_existing_refuses_a_file_without_the_sqlite_magic() {
    let (_d, p) = temp_db();
    store_with(&p, 2);
    let mut bytes = std::fs::read(&p).expect("read store");
    assert!(bytes.len() >= 100);
    assert_eq!((bytes[18], bytes[19]), (1, 1), "a rollback-journal store");
    bytes[..16].copy_from_slice(b"Not an SQLite db");
    std::fs::write(&p, &bytes).expect("write");
    match open_existing(&p) {
        Err(StoreError::Schema(_)) => {}
        Err(e) => panic!("expected the not-a-Phrone-store refusal (Schema), got {e:?}"),
        Ok(_) => panic!("a file without the SQLite magic was opened"),
    }
    assert_eq!(std::fs::read(&p).expect("reread"), bytes, "file unchanged");
}

/// Re-review M2 (bytes 18 and 19): a WAL-mode store is refused untouched;
/// no `-wal` or `-shm` file appears next to it.
#[test]
fn open_existing_refuses_a_wal_store_and_creates_no_sidecar() {
    let (_d, p) = temp_db();
    store_with(&p, 1);
    {
        let c = raw(&p);
        let mode: String = c
            .query_row("PRAGMA journal_mode=WAL", [], |r| r.get(0))
            .expect("wal");
        assert_eq!(mode, "wal");
    }
    let bytes = std::fs::read(&p).expect("read");
    assert_eq!((bytes[18], bytes[19]), (2, 2), "header says WAL");
    let side = |s: &str| PathBuf::from(format!("{}{s}", p.display()));
    let _ = std::fs::remove_file(side("-wal"));
    let _ = std::fs::remove_file(side("-shm"));
    match open_existing(&p) {
        Err(StoreError::Schema(_)) => {}
        Err(e) => panic!("expected Schema, got {e:?}"),
        Ok(_) => panic!("a WAL-mode file was opened"),
    }
    assert_eq!(std::fs::read(&p).expect("reread"), bytes, "file unchanged");
    assert!(!side("-wal").exists(), "-wal created");
    assert!(!side("-shm").exists(), "-shm created");
}

// ---------------------------------------------------------------- turn log

struct Tl {
    _dir: tempfile::TempDir,
    db: PathBuf,
    keys: PathBuf,
    opens: u32,
}

impl Tl {
    fn new() -> Tl {
        let dir = tempfile::Builder::new()
            .prefix("phrone-d1-mg-")
            .tempdir()
            .expect("temp dir");
        let db = dir.path().join("turns.db");
        let keys = dir.path().join("keys.db");
        Tl {
            _dir: dir,
            db,
            keys,
            opens: 0,
        }
    }

    fn open(&mut self) -> TurnLog {
        self.opens += 1;
        let store = keyed_store_at(&self.db, &self.keys, &format!("m{}x", self.opens));
        TurnLog::open(store).unwrap_or_else(|e| panic!("TurnLog::open: {e:?}"))
    }
}

fn new_turn(id: &str, host: &str, session: &str, role: Role, standing: Standing) -> NewTurn {
    NewTurn {
        turn_id: id.to_string(),
        host: host.to_string(),
        session_id: session.to_string(),
        project: "/work/p1".to_string(),
        role,
        text: format!("text of {id}"),
        standing,
        caller: json!({"uid": 501, "pid": 1, "verified": true, "conn_id": 1, "conn_seq": 1}),
    }
}

fn add(tl: &mut TurnLog, id: &str, host: &str, session: &str, role: Role, standing: Standing) {
    tl.append(new_turn(id, host, session, role, standing))
        .unwrap_or_else(|e| panic!("append {id}: {e:?}"));
}

fn sessions(tl: &TurnLog) -> Vec<(String, String, u64)> {
    tl.owner_sessions()
        .map(|(h, s, n)| (h.to_string(), s.to_string(), n))
        .collect()
}

/// G `turnlog.rs:74, 262, 307`: `count_of` gives each standing its own
/// count, after appends and after a reopen (R19 health counts).
#[test]
fn count_of_counts_each_standing_separately() {
    let mut fx = Tl::new();
    let mut tl = fx.open();
    for s in [
        Standing::HumanObserved,
        Standing::Unverified,
        Standing::OverCap,
        Standing::Agent,
    ] {
        assert_eq!(tl.count_of(s), 0, "{s:?} before any turn");
    }
    let mut n = 0;
    let mut put = |tl: &mut TurnLog, role: Role, s: Standing, k: u32| {
        for _ in 0..k {
            n += 1;
            add(tl, &format!("t{n}"), "h", "s", role, s);
        }
    };
    put(&mut tl, Role::Owner, Standing::HumanObserved, 1);
    put(&mut tl, Role::Owner, Standing::Unverified, 2);
    put(&mut tl, Role::Owner, Standing::OverCap, 3);
    put(&mut tl, Role::Agent, Standing::Agent, 4);
    let want = [
        (Standing::HumanObserved, 1),
        (Standing::Unverified, 2),
        (Standing::OverCap, 3),
        (Standing::Agent, 4),
    ];
    for (s, k) in want {
        assert_eq!(tl.count_of(s), k, "{s:?} after appends");
    }
    drop(tl);
    let tl = fx.open();
    for (s, k) in want {
        assert_eq!(tl.count_of(s), k, "{s:?} after reopen");
    }
}

/// G `turnlog.rs:255`: `owner_sessions` lists every session with at least
/// one `HumanObserved` owner turn, with its count, ordered by
/// `(host, session)`; sessions with only other turns are absent.
#[test]
fn owner_sessions_lists_counts_in_order() {
    let mut fx = Tl::new();
    let mut tl = fx.open();
    assert!(sessions(&tl).is_empty(), "no session yet");
    add(
        &mut tl,
        "a1",
        "h2",
        "s1",
        Role::Owner,
        Standing::HumanObserved,
    );
    add(
        &mut tl,
        "a2",
        "h1",
        "s2",
        Role::Owner,
        Standing::HumanObserved,
    );
    add(
        &mut tl,
        "a3",
        "h1",
        "s1",
        Role::Owner,
        Standing::HumanObserved,
    );
    add(
        &mut tl,
        "a4",
        "h1",
        "s1",
        Role::Owner,
        Standing::HumanObserved,
    );
    // Not counted: other standings, agent turns.
    add(&mut tl, "a5", "h1", "s1", Role::Owner, Standing::Unverified);
    add(&mut tl, "a6", "h3", "s9", Role::Owner, Standing::Unverified);
    add(&mut tl, "a7", "h3", "s9", Role::Owner, Standing::OverCap);
    add(&mut tl, "a8", "h4", "s4", Role::Agent, Standing::Agent);
    let want = vec![
        ("h1".to_string(), "s1".to_string(), 2),
        ("h1".to_string(), "s2".to_string(), 1),
        ("h2".to_string(), "s1".to_string(), 1),
    ];
    assert_eq!(sessions(&tl), want);
    drop(tl);
    assert_eq!(sessions(&fx.open()), want, "after reopen");
}

/// G `turnlog.rs:351`: `check_new` refuses an empty `turn_id`, `host` or
/// `session_id`, a host containing `:`, and a standing the role cannot have;
/// nothing is stored. A session id may contain `:`.
#[test]
fn check_new_refuses_bad_turns_and_stores_nothing() {
    let mut fx = Tl::new();
    let mut tl = fx.open();
    let bad = [
        new_turn("", "h", "s", Role::Owner, Standing::HumanObserved),
        new_turn("t1", "", "s", Role::Owner, Standing::HumanObserved),
        new_turn("t2", "h", "", Role::Owner, Standing::HumanObserved),
        new_turn("t3", "h:x", "s", Role::Owner, Standing::HumanObserved),
        new_turn("t4", "h", "s", Role::Agent, Standing::HumanObserved),
        new_turn("t5", "h", "s", Role::Owner, Standing::Agent),
    ];
    for t in bad {
        let what = format!("{:?}/{:?}/{:?}", t.turn_id, t.host, t.session_id);
        match tl.append(t) {
            Err(TurnLogError::Invalid(_)) => {}
            Err(e) => panic!("{what}: expected Invalid, got {e:?}"),
            Ok(_) => panic!("{what}: stored"),
        }
    }
    assert_eq!(
        tl.store().last_seq().expect("last_seq"),
        0,
        "nothing stored"
    );
    assert!(tl.event_of("t1").is_none() && tl.event_of("t3").is_none());
    add(
        &mut tl,
        "ok",
        "h",
        "s:with:colons",
        Role::Owner,
        Standing::HumanObserved,
    );
    assert_eq!(tl.store().last_seq().expect("last_seq"), 1);
}

// ---------------------------------------------------------------- registry

/// A temp dir with `projects.toml` and a store of `n` events at `p1/phrone.db`.
struct Reg {
    _dir: tempfile::TempDir,
    toml: PathBuf,
    db: PathBuf,
}

impl Reg {
    fn new(n: u64) -> Reg {
        let dir = tempfile::Builder::new()
            .prefix("phrone-d1-mgr-")
            .tempdir()
            .expect("temp dir");
        let toml = dir.path().join("projects.toml");
        std::fs::write(&toml, "").expect("projects.toml");
        let db = dir.path().join("p1").join("phrone.db");
        std::fs::create_dir_all(db.parent().expect("parent")).expect("mkdir");
        store_with(&db, n);
        Reg {
            _dir: dir,
            toml,
            db,
        }
    }

    fn registered(&self) -> Registry {
        let mut r = Registry::load(&self.toml).expect("load");
        r.add(&self.db, &Store::open(&self.db).expect("open"))
            .expect("add");
        r.save().expect("save");
        r
    }

    /// Append `k` events with fresh ids.
    fn append(&self, k: u64, prefix: &str) {
        let mut s = Store::open_with(&self.db, fixed_clock(), seq_ids(prefix, 1)).expect("open");
        let from = s.last_seq().expect("last_seq");
        for i in 1..=k {
            s.append(event(from + i)).expect("append");
        }
    }

    fn load_text(&self, text: &str) -> Result<Registry, RegistryError> {
        std::fs::write(&self.toml, text).expect("write projects.toml");
        Registry::load(&self.toml)
    }
}

fn parse_line(r: Result<Registry, RegistryError>) -> usize {
    match r {
        Err(RegistryError::Parse { line, .. }) => line,
        Err(e) => panic!("expected a parse error, got {e:?}"),
        Ok(_) => panic!("expected a parse error, the file loaded"),
    }
}

const HEAD: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

/// G `registry.rs:83, 85`: a non-UTF-8 byte is reported on its own line,
/// even with text before it on that line.
#[test]
fn non_utf8_error_names_its_line() {
    let fx = Reg::new(0);
    let mut bytes = b"[[store]]\npath = \"/a/phrone.db\"\nstore_id = \"st_".to_vec();
    bytes.push(0xff);
    bytes.extend_from_slice(b"\"\ncount = 0\n");
    std::fs::write(&fx.toml, &bytes).expect("write");
    assert_eq!(parse_line(Registry::load(&fx.toml)), 3);
}

/// G `registry.rs:459`: an error found when a table is finished names the
/// line of that table's `[[store]]`, also for a later table.
#[test]
fn table_error_names_its_own_store_line() {
    let fx = Reg::new(0);
    let text = "[[store]]\n\
                path = \"/a/one.db\"\n\
                store_id = \"st_1\"\n\
                count = 0\n\
                \n\
                \n\
                [[store]]\n\
                path = \"/a/two.db\"\n\
                store_id = \"st_2\"\n\
                \n\
                [[store]]\n\
                path = \"/a/three.db\"\n\
                store_id = \"st_3\"\n\
                count = 0\n";
    // The second table (line 7) has no count; found when line 11 starts
    // the third.
    assert_eq!(parse_line(fx.load_text(text)), 7);
    // The last table, finished at the end of the file.
    let text2 = "[[store]]\npath = \"/a/one.db\"\nstore_id = \"st_1\"\ncount = 0\n\n[[store]]\npath = \"/a/two.db\"\ncount = 0\n";
    assert_eq!(parse_line(fx.load_text(text2)), 6);
}

/// G `registry.rs:281, 296`: `record_pending` takes 0 or 1 only; `pending`
/// returns what was recorded, also after a reload.
#[test]
fn record_pending_takes_zero_or_one_and_pending_reports_it() {
    let fx = Reg::new(2);
    let mut r = fx.registered();
    assert_eq!(r.pending(&fx.db), 0);
    assert!(
        r.record_pending(&fx.db, 2).is_err(),
        "pending = 2 must be refused"
    );
    assert_eq!(r.pending(&fx.db), 0, "unchanged after the refusal");
    r.record_pending(&fx.db, 1).expect("pending 1");
    assert_eq!(r.pending(&fx.db), 1);
    assert_eq!(
        Registry::load(&fx.toml).expect("reload").pending(&fx.db),
        1,
        "saved"
    );
    r.record_pending(&fx.db, 0).expect("pending 0");
    assert_eq!(r.pending(&fx.db), 0);
    assert_eq!(Registry::load(&fx.toml).expect("reload").pending(&fx.db), 0);
}

/// G `registry.rs:344` (and 351): `record_own_append` moves the head only
/// over exactly one appended event that follows the recorded head.
#[test]
fn record_own_append_refuses_a_wrong_recorded_head() {
    let fx = Reg::new(2);
    let r = fx.registered();
    let e = r.entry(&fx.db).expect("entry").clone();
    assert_eq!(e.count, 2);
    // The registry records the right id and count but another head.
    let wrong = if e.head.as_deref() == Some(HEAD) {
        HEAD.replace('0', "1")
    } else {
        HEAD.to_string()
    };
    let text = format!(
        "[[store]]\npath = \"{}\"\nstore_id = \"{}\"\ncount = 2\nhead = \"{wrong}\"\n",
        fx.db.display(),
        e.store_id
    );
    let mut r = fx.load_text(&text).expect("load");
    fx.append(1, "own");
    let s = Store::open(&fx.db).expect("open");
    let appended = s.hash_at(3).expect("hash_at").expect("event 3");
    assert!(
        r.record_own_append(&fx.db, &s, 2, &appended).is_err(),
        "the event at the recorded count is not the recorded head"
    );
    let after = r.entry(&fx.db).expect("entry");
    assert_eq!(
        (after.count, after.head.as_deref()),
        (2, Some(wrong.as_str()))
    );
}

#[test]
fn record_own_append_takes_exactly_one_event() {
    let fx = Reg::new(2);
    let mut r = fx.registered();
    let before = r.entry(&fx.db).expect("entry").clone();
    // None appended.
    let s = Store::open(&fx.db).expect("open");
    let h2 = s.hash_at(2).expect("hash").expect("event 2");
    assert!(r.record_own_append(&fx.db, &s, 2, &h2).is_err(), "none");
    drop(s);
    // Two appended.
    fx.append(2, "two");
    let s = Store::open(&fx.db).expect("open");
    let h3 = s.hash_at(3).expect("hash").expect("event 3");
    assert!(r.record_own_append(&fx.db, &s, 2, &h3).is_err(), "two");
    assert_eq!(r.entry(&fx.db).expect("entry"), &before, "unchanged");

    // Exactly one: accepted.
    let fx = Reg::new(2);
    let mut r = fx.registered();
    fx.append(1, "one");
    let s = Store::open(&fx.db).expect("open");
    let h3 = s.hash_at(3).expect("hash").expect("event 3");
    r.record_own_append(&fx.db, &s, 2, &h3).expect("own append");
    let e = r.entry(&fx.db).expect("entry");
    assert_eq!(e.count, 3);
    assert_eq!(e.head.as_deref(), Some(hex(&h3).as_str()));
}

/// G `registry.rs:420`: a path with a control character cannot be written
/// to `projects.toml`, so `add` refuses it and registers nothing.
#[test]
fn add_refuses_a_path_with_a_control_character() {
    let fx = Reg::new(1);
    let mut r = Registry::load(&fx.toml).expect("load");
    let s = Store::open(&fx.db).expect("open");
    let bad = fx
        .db
        .parent()
        .expect("parent")
        .join("a\u{1}b")
        .join("phrone.db");
    assert!(r.add(&bad, &s).is_err(), "control character accepted");
    assert!(r.entries().is_empty(), "nothing registered");
}

/// G `registry.rs:577`: a control character inside a quoted string is
/// refused when parsing, on its line.
#[test]
fn control_character_in_a_string_is_refused() {
    let fx = Reg::new(0);
    let text = "[[store]]\npath = \"/a/b\u{1}c.db\"\nstore_id = \"st_1\"\ncount = 0\n";
    assert_eq!(parse_line(fx.load_text(text)), 2);
    let text = "[[store]]\npath = \"/a/b.db\"\nstore_id = \"st_\u{7f}1\"\ncount = 0\n";
    assert_eq!(parse_line(fx.load_text(text)), 3);
}

fn table(count: &str, head: Option<&str>) -> String {
    let mut t = format!("[[store]]\npath = \"/a/b.db\"\nstore_id = \"st_1\"\ncount = {count}\n");
    if let Some(h) = head {
        t.push_str(&format!("head = \"{h}\"\n"));
    }
    t
}

/// G `registry.rs:513`: `head` is exactly 64 lowercase hex digits.
#[test]
fn head_must_be_64_lowercase_hex_digits() {
    let fx = Reg::new(0);
    fx.load_text(&table("1", Some(HEAD))).expect("valid head");
    let short = &HEAD[..62];
    assert_eq!(parse_line(fx.load_text(&table("1", Some(short)))), 5);
    let long = format!("{HEAD}ab");
    assert_eq!(parse_line(fx.load_text(&table("1", Some(&long)))), 5);
    let upper = HEAD.to_uppercase();
    assert_eq!(parse_line(fx.load_text(&table("1", Some(&upper)))), 5);
}

/// G `registry.rs:541, 542`: `head` with `count = 0`, and no `head` with
/// `count >= 1`, are refused.
#[test]
fn count_and_head_must_agree() {
    let fx = Reg::new(0);
    fx.load_text(&table("0", None)).expect("count 0, no head");
    fx.load_text(&table("3", Some(HEAD)))
        .expect("count 3, head");
    assert_eq!(parse_line(fx.load_text(&table("0", Some(HEAD)))), 1);
    assert_eq!(parse_line(fx.load_text(&table("1", None))), 1);
    assert_eq!(parse_line(fx.load_text(&table("7", None))), 1);
}

/// G `registry.rs:591`: integers are decimal digits only: no sign, no
/// leading zero (`0` itself is allowed).
#[test]
fn integers_have_no_sign_and_no_leading_zero() {
    let fx = Reg::new(0);
    for bad in ["01", "00", "+1", "+0", "-1", "", "1x", "0x1"] {
        let r = fx.load_text(&table(bad, Some(HEAD)));
        assert_eq!(parse_line(r), 4, "count = {bad:?}");
    }
    let r = fx.load_text(&table("10", Some(HEAD))).expect("count 10");
    assert_eq!(r.entries()[0].count, 10);
    let pending_bad = format!("{}pending = 01\n", table("1", Some(HEAD)));
    assert_eq!(parse_line(fx.load_text(&pending_bad)), 6);
    let pending_plus = format!("{}pending = +1\n", table("1", Some(HEAD)));
    assert_eq!(parse_line(fx.load_text(&pending_plus)), 6);
}

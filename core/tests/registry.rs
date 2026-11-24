//! specs/D1 R17 (registry and store check; decisions 036 §1, 051 §5,
//! 052 Q7, Q8; threat model T3) and the `Store::hash_at` it rests on.
//! Format: design §4 (`[[store]]` tables with `path`, `store_id`, `count`,
//! `head`; strings double-quoted, escapes `\\` and `\"` only).

mod common;

use std::path::{Path, PathBuf};

use common::*;
use phrone_core::registry::{Entry, Registry, RegistryError, StoreCheck};
use phrone_core::store::Store;

/// A temp dir with an empty `projects.toml` and a store of `n` events.
struct Fx {
    _dir: tempfile::TempDir,
    toml: PathBuf,
    db: PathBuf,
}

impl Fx {
    fn new(n: u64) -> Fx {
        let dir = tempfile::Builder::new()
            .prefix("phrone-d1-reg-")
            .tempdir()
            .expect("temp dir");
        let toml = dir.path().join("projects.toml");
        // spec question: the spec does not say whether `load` of a missing
        // file gives an empty registry; an empty file is inside the subset
        // (zero `[[store]]` tables), so the tests start from one.
        std::fs::write(&toml, "").expect("empty projects.toml");
        let db = dir.path().join("p1").join("phrone.db");
        std::fs::create_dir_all(db.parent().expect("parent")).expect("mkdir");
        store_with(&db, n);
        Fx {
            _dir: dir,
            toml,
            db,
        }
    }

    fn registered(&self) -> Registry {
        let mut r = Registry::load(&self.toml).expect("load empty registry");
        let s = Store::open(&self.db).expect("open");
        r.add(&self.db, &s).expect("add");
        r.save().expect("save");
        r
    }

    fn entry(&self, r: &Registry) -> Entry {
        r.entry(&self.db).expect("entry is registered").clone()
    }

    fn check_now(&self, r: &Registry) -> StoreCheck {
        let e = self.entry(r);
        if self.db.exists() {
            let s = Store::open(&self.db).expect("open");
            r.check(&e, Some(&s))
        } else {
            r.check(&e, None)
        }
    }
}

fn load_err(text: &str) -> RegistryError {
    let dir = tempfile::tempdir().expect("temp dir");
    let p = dir.path().join("projects.toml");
    std::fs::write(&p, text).expect("write");
    match Registry::load(&p) {
        Ok(r) => panic!(
            "outside the subset but loaded ({} entries): {text:?}",
            r.entries().len()
        ),
        Err(e) => e,
    }
}

fn assert_parse_line(e: RegistryError, want_line: usize) {
    match e {
        RegistryError::Parse { line, .. } => assert_eq!(line, want_line, "line number"),
        other => panic!("expected RegistryError::Parse at line {want_line}, got {other:?}"),
    }
}

const GOOD: &str = "[[store]]\n\
path = \"/abs/path/.phrone/phrone.db\"\n\
store_id = \"st_0190aaaa-0000-7000-8000-000000000001\"\n\
count = 42\n\
head = \"9f2c000000000000000000000000000000000000000000000000000000000001\"\n";

// ---------------------------------------------------------------- hash_at

#[test]
fn hash_at_is_sha256_of_stored_bytes() {
    let (_d, path) = temp_db();
    store_with(&path, 3);
    let s = Store::open(&path).expect("open");
    for (seq, bytes) in s.stored().expect("stored") {
        assert_eq!(s.hash_at(seq).expect("hash_at"), Some(sha256(&bytes)));
    }
    assert_eq!(s.hash_at(0).expect("hash_at 0"), None);
    assert_eq!(s.hash_at(4).expect("hash_at 4"), None);
}

// ---------------------------------------------------------------- add / load / save

#[test]
fn add_records_id_count_and_head() {
    let fx = Fx::new(3);
    let r = fx.registered();
    let s = Store::open(&fx.db).expect("open");
    let e = fx.entry(&r);
    assert_eq!(e.store_id, s.store_id().expect("store_id"));
    assert_eq!(e.count, 3);
    assert_eq!(
        e.head,
        Some(hex(&s.hash_at(3).expect("hash_at").expect("event 3")))
    );
    // Round trip through the file.
    let again = Registry::load(&fx.toml).expect("reload");
    assert_eq!(again.entries(), r.entries());
}

#[test]
fn empty_store_registers_without_head() {
    let fx = Fx::new(0);
    let r = fx.registered();
    let e = fx.entry(&r);
    assert_eq!(e.count, 0);
    assert_eq!(e.head, None);
    assert_eq!(fx.check_now(&r), StoreCheck::Ok);
    let text = std::fs::read_to_string(&fx.toml).expect("read");
    assert!(
        !text.contains("head"),
        "head is absent when count = 0:\n{text}"
    );
}

#[test]
fn subset_accepts_documented_form() {
    let dir = tempfile::tempdir().expect("temp dir");
    let p = dir.path().join("projects.toml");
    let with_escapes = format!(
        "{GOOD}\n[[store]]\npath = \"/a\\\\b/\\\"q\\\".db\"\nstore_id = \"st_x\"\ncount = 0\n"
    );
    std::fs::write(&p, &with_escapes).expect("write");
    let r = Registry::load(&p).expect("documented subset loads");
    let es = r.entries();
    assert_eq!(es.len(), 2);
    assert_eq!(es[0].path, PathBuf::from("/abs/path/.phrone/phrone.db"));
    assert_eq!(es[0].count, 42);
    assert_eq!(
        es[0].head.as_deref(),
        Some("9f2c000000000000000000000000000000000000000000000000000000000001")
    );
    assert_eq!(es[1].path, PathBuf::from("/a\\b/\"q\".db"));
    assert_eq!(es[1].head, None);
}

#[test]
fn subset_refuses_unknown_key() {
    assert_parse_line(load_err(&format!("{GOOD}owner = \"me\"\n")), 6);
}

#[test]
fn subset_refuses_comment() {
    assert_parse_line(load_err(&format!("# a comment\n{GOOD}")), 1);
    // A trailing comment on a value line is a comment too.
    let trailing = GOOD.replace("count = 42", "count = 42 # trailing");
    assert_parse_line(load_err(&trailing), 4);
}

#[test]
fn subset_refuses_other_escape() {
    let bad = GOOD.replace("/abs/path/", "/abs\\npath/");
    assert_parse_line(load_err(&bad), 2);
    let bad_u = GOOD.replace("/abs/path/", "/abs\\u0041path/");
    assert_parse_line(load_err(&bad_u), 2);
}

#[test]
fn subset_refuses_table() {
    assert_parse_line(load_err(&format!("[settings]\n{GOOD}")), 1);
    assert_parse_line(load_err(&format!("{GOOD}[store.extra]\n")), 6);
}

#[test]
fn save_is_atomic() {
    use std::os::unix::fs::MetadataExt;
    let fx = Fx::new(2);
    let mut r = fx.registered();
    let before = std::fs::metadata(&fx.toml).expect("meta").ino();
    // A second store, then save again.
    let db2 = fx.db.with_file_name("second.db");
    store_with(&db2, 1);
    r.add(&db2, &Store::open(&db2).expect("open")).expect("add");
    r.save().expect("save");
    let after = std::fs::metadata(&fx.toml).expect("meta").ino();
    // Written to a temp file and renamed over: a new inode, never an
    // in-place rewrite that a crash could leave half-written.
    assert_ne!(before, after, "save rewrote projects.toml in place");
    // No temp file left behind.
    let dir = fx.toml.parent().expect("parent");
    let names: Vec<String> = std::fs::read_dir(dir)
        .expect("read_dir")
        .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
        .filter(|n| n != "p1")
        .collect();
    assert_eq!(names, vec!["projects.toml".to_string()], "stray files");
    assert_eq!(Registry::load(&fx.toml).expect("reload").entries().len(), 2);
}

// ---------------------------------------------------------------- check classes

#[test]
fn ok() {
    let fx = Fx::new(3);
    let r = fx.registered();
    assert_eq!(fx.check_now(&r), StoreCheck::Ok);
}

#[test]
fn ahead() {
    let fx = Fx::new(3);
    let r = fx.registered();
    {
        let mut s = Store::open_with(&fx.db, fixed_clock(), seq_ids("b", 1)).expect("open");
        s.append(event(4)).expect("append");
        s.append(event(5)).expect("append");
    }
    assert_eq!(fx.check_now(&r), StoreCheck::Ahead { unrecorded: 2 });
}

#[test]
fn history_differs_truncated() {
    let fx = Fx::new(3);
    let r = fx.registered();
    let c = raw(&fx.db);
    drop_triggers(&c);
    c.execute("DELETE FROM events WHERE seq = 3", [])
        .expect("truncate");
    drop(c);
    assert_eq!(fx.check_now(&r), StoreCheck::HistoryDiffers { at: 3 });
}

#[test]
fn history_differs_rewritten() {
    let fx = Fx::new(3);
    let r = fx.registered();
    let c = raw(&fx.db);
    drop_triggers(&c);
    let mut st = statement(&c, 3);
    st["predicate"]["body"]["text"] = serde_json::json!("rewritten");
    put_statement_with_fresh_digest(&c, 3, st);
    drop(c);
    assert_eq!(fx.check_now(&r), StoreCheck::HistoryDiffers { at: 3 });
}

#[test]
fn history_differs_truncated_then_regrown() {
    // Truncated and written again to the same length: the event at the
    // recorded position is a different one.
    let fx = Fx::new(3);
    let r = fx.registered();
    let c = raw(&fx.db);
    drop_triggers(&c);
    c.execute("DELETE FROM events WHERE seq >= 2", [])
        .expect("truncate");
    drop(c);
    {
        let mut s = Store::open_with(&fx.db, fixed_clock(), seq_ids("z", 1)).expect("open");
        s.append(event(20)).expect("append");
        s.append(event(30)).expect("append");
    }
    assert_eq!(fx.check_now(&r), StoreCheck::HistoryDiffers { at: 3 });
}

#[test]
fn id_differs() {
    let fx = Fx::new(3);
    let r = fx.registered();
    let recorded = fx.entry(&r).store_id;
    // A different store, with the same events, swapped in at the path.
    let other = fx.db.with_file_name("other.db");
    store_with(&other, 3);
    let found = Store::open(&other)
        .expect("open")
        .store_id()
        .expect("store_id");
    assert_ne!(recorded, found);
    std::fs::rename(&other, &fx.db).expect("swap");
    assert_eq!(fx.check_now(&r), StoreCheck::IdDiffers { recorded, found });
}

#[test]
fn missing() {
    let fx = Fx::new(3);
    let r = fx.registered();
    std::fs::remove_file(&fx.db).expect("remove");
    assert_eq!(fx.check_now(&r), StoreCheck::Missing);
}

// ---------------------------------------------------------------- never rebaselines

fn file(p: &Path) -> Vec<u8> {
    std::fs::read(p).expect("read")
}

#[test]
fn never_rebaselines_a_mismatch_on_its_own() {
    let fx = Fx::new(3);
    let mut r = fx.registered();
    let recorded = fx.entry(&r);
    let on_disk = file(&fx.toml);

    // Rewritten history: record_head refuses and changes nothing.
    let c = raw(&fx.db);
    drop_triggers(&c);
    let mut st = statement(&c, 3);
    st["predicate"]["body"]["text"] = serde_json::json!("rewritten");
    put_statement_with_fresh_digest(&c, 3, st);
    drop(c);
    let s = Store::open(&fx.db).expect("open");
    assert!(
        r.record_head(&fx.db, &s).is_err(),
        "record_head moved the head over a rewritten history"
    );
    assert_eq!(fx.entry(&r), recorded, "entry changed in memory");
    let _ = r.save();
    assert_eq!(file(&fx.toml), on_disk, "projects.toml changed");
    drop(s);

    // A swapped store: refused too.
    let other = fx.db.with_file_name("other.db");
    store_with(&other, 3);
    std::fs::rename(&other, &fx.db).expect("swap");
    let s = Store::open(&fx.db).expect("open");
    assert!(
        r.record_head(&fx.db, &s).is_err(),
        "record_head took a swapped store's id"
    );
    assert_eq!(fx.entry(&r), recorded, "entry changed in memory");
    assert!(matches!(fx.check_now(&r), StoreCheck::IdDiffers { .. }));

    // Only the owner action moves it.
    r.accept(&fx.db, &s).expect("accept");
    assert_eq!(fx.check_now(&r), StoreCheck::Ok);
    assert_eq!(fx.entry(&r).store_id, s.store_id().expect("store_id"));
}

#[test]
fn record_head_moves_on_after_own_writes() {
    let fx = Fx::new(1);
    let mut r = fx.registered();
    let mut s = Store::open_with(&fx.db, fixed_clock(), seq_ids("w", 1)).expect("open");
    s.append(event(2)).expect("append");
    assert_eq!(
        r.check(&fx.entry(&r), Some(&s)),
        StoreCheck::Ahead { unrecorded: 1 }
    );
    r.record_head(&fx.db, &s).expect("record_head when ahead");
    assert_eq!(fx.entry(&r).count, 2);
    assert_eq!(r.check(&fx.entry(&r), Some(&s)), StoreCheck::Ok);
}

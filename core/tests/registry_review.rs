//! Regression tests for the independent review of wp/D1 (a318a78), registry
//! findings: M2 (relative path refused at load), L1 (temp-file symlink must
//! not redirect `save`), L2 (a kill between a write and the registry save
//! leaves at most the pending writes, which are not reported `Ahead`).
//! specs/D1 R17, design §4 and §6; decisions 051 §5, 052 Q7.

mod common;

use std::path::{Path, PathBuf};

use common::*;
use phrone_core::registry::{Registry, RegistryError, StoreCheck};
use phrone_core::store::Store;

struct Fx {
    _dir: tempfile::TempDir,
    dir: PathBuf,
    toml: PathBuf,
    db: PathBuf,
}

impl Fx {
    fn new(n: u64) -> Fx {
        let d = tempfile::Builder::new()
            .prefix("phrone-d1-rr-")
            .tempdir()
            .expect("temp dir");
        let dir = d.path().to_path_buf();
        let toml = dir.join("projects.toml");
        std::fs::write(&toml, "").expect("empty projects.toml");
        let db = dir.join("p1").join("phrone.db");
        std::fs::create_dir_all(db.parent().expect("parent")).expect("mkdir");
        store_with(&db, n);
        Fx {
            _dir: d,
            dir,
            toml,
            db,
        }
    }

    /// As `new`, but the store is the daemon's own `turns.db` next to
    /// `projects.toml`: the only entry whose `pending` counts (re-review N1).
    fn new_turns(n: u64) -> Fx {
        let mut fx = Fx::new(0);
        fx.db = fx.dir.join("turns.db");
        store_with(&fx.db, n);
        fx
    }

    fn registered(&self) -> Registry {
        let mut r = Registry::load(&self.toml).expect("load");
        r.add(&self.db, &Store::open(&self.db).expect("open"))
            .expect("add");
        r.save().expect("save");
        r
    }

    fn check_reloaded(&self) -> StoreCheck {
        let r = Registry::load(&self.toml).expect("reload");
        let e = r.entry(&self.db).expect("entry").clone();
        r.check(&e, Some(&Store::open(&self.db).expect("open")))
    }

    fn append(&self, prefix: &str, n: u64) {
        let mut s = Store::open_with(&self.db, fixed_clock(), seq_ids(prefix, 1)).expect("open");
        for i in 0..n {
            s.append(event(100 + i)).expect("append");
        }
    }
}

// ---------------------------------------------------------------- M2

#[test]
fn m2_relative_path_refused_at_load() {
    for rel in [
        "rel/phrone.db",
        "./phrone.db",
        "../x/phrone.db",
        "phrone.db",
    ] {
        let dir = tempfile::tempdir().expect("dir");
        let p = dir.path().join("projects.toml");
        std::fs::write(
            &p,
            format!("[[store]]\npath = \"{rel}\"\nstore_id = \"st_x\"\ncount = 0\n"),
        )
        .expect("write");
        match Registry::load(&p) {
            Err(RegistryError::Parse { line, .. }) => assert_eq!(line, 2, "{rel}"),
            Err(e) => panic!("{rel}: expected Parse at line 2, got {e:?}"),
            Ok(r) => panic!("{rel}: relative path loaded as {:?}", r.entries()),
        }
    }
}

// ---------------------------------------------------------------- L1

/// Every name `save` could use for its temp file today
/// (`.projects.toml.tmp-<pid>`), planted as a symlink.
fn plant(dir: &Path, target: &Path) -> PathBuf {
    let link = dir.join(format!(".projects.toml.tmp-{}", std::process::id()));
    std::os::unix::fs::symlink(target, &link).expect("symlink");
    link
}

#[test]
fn l1_symlink_at_temp_name_does_not_truncate_target() {
    let fx = Fx::new(2);
    let victim = fx.dir.join("victim.txt");
    std::fs::write(&victim, b"precious bytes the agent wants overwritten").expect("victim");
    plant(&fx.dir, &victim);
    let mut r = Registry::load(&fx.toml).expect("load");
    r.add(&fx.db, &Store::open(&fx.db).expect("open"))
        .expect("add");
    // Whether save succeeds or refuses, the target must not be touched.
    let _ = r.save();
    assert_eq!(
        std::fs::read(&victim).expect("read victim"),
        b"precious bytes the agent wants overwritten".to_vec(),
        "save wrote through a symlink at its temp name"
    );
}

#[test]
fn l1_symlink_at_temp_name_does_not_create_target() {
    let fx = Fx::new(1);
    let target = fx.dir.join("created-by-save.txt");
    plant(&fx.dir, &target);
    let mut r = Registry::load(&fx.toml).expect("load");
    r.add(&fx.db, &Store::open(&fx.db).expect("open"))
        .expect("add");
    let _ = r.save();
    assert!(
        !target.exists(),
        "save created a file through a symlink at its temp name"
    );
}

// ---------------------------------------------------------------- L2

#[test]
fn l2_pending_write_recorded_before_kill_is_ok_at_next_start() {
    let fx = Fx::new_turns(2);
    let mut r = fx.registered();
    // The daemon records its write as pending, appends, then is killed
    // before `record_head` and `save`.
    r.record_pending(&fx.db, 1).expect("record_pending");
    fx.append("k", 1);
    drop(r);
    // Next start: a fresh load.
    assert_eq!(
        fx.check_reloaded(),
        StoreCheck::Ok,
        "the daemon's own in-flight write is reported as unrecorded"
    );
    // Later writes keep moving the head.
    let mut r = Registry::load(&fx.toml).expect("reload");
    let s = Store::open(&fx.db).expect("open");
    r.record_head(&fx.db, &s).expect("record_head");
    r.save().expect("save");
    assert_eq!(r.entry(&fx.db).expect("entry").count, 3);
    fx.append("m", 1);
    let mut r = Registry::load(&fx.toml).expect("reload");
    let s = Store::open(&fx.db).expect("open");
    assert_eq!(
        r.check(&r.entry(&fx.db).expect("entry").clone(), Some(&s)),
        StoreCheck::Ahead { unrecorded: 1 },
        "a write after the pending one was cleared is unrecorded"
    );
    r.record_head(&fx.db, &s).expect("record_head");
    assert_eq!(r.entry(&fx.db).expect("entry").count, 4);
}

#[test]
fn l2_more_than_pending_stays_ahead() {
    let fx = Fx::new_turns(2);
    let mut r = fx.registered();
    r.record_pending(&fx.db, 1).expect("record_pending");
    // One pending write, but two events appeared.
    fx.append("k", 2);
    drop(r);
    assert_eq!(fx.check_reloaded(), StoreCheck::Ahead { unrecorded: 2 });
}

#[test]
fn l2_unrecorded_event_without_pending_stays_ahead() {
    let fx = Fx::new(2);
    let r = fx.registered();
    fx.append("k", 1);
    drop(r);
    assert_eq!(fx.check_reloaded(), StoreCheck::Ahead { unrecorded: 1 });
}

//! Regression tests for the re-review of wp/D1 (d3206e1), registry part:
//! N1 (`pending` honoured only for the daemon's own `turns.db` entry, and
//! never above one write in flight) and N2b (the head moves only over
//! exactly the daemon's own append). specs/D1 R17, design §6; decision
//! 051 §5; review L2.

mod common;

use std::path::PathBuf;

use common::*;
use phrone_core::registry::{Registry, RegistryError, StoreCheck};
use phrone_core::store::Store;

struct Fx {
    _dir: tempfile::TempDir,
    toml: PathBuf,
    turns: PathBuf,
    project: PathBuf,
}

impl Fx {
    fn new() -> Fx {
        let d = tempfile::Builder::new()
            .prefix("phrone-d1-rrr-")
            .tempdir()
            .expect("temp dir");
        let toml = d.path().join("projects.toml");
        std::fs::write(&toml, "").expect("empty projects.toml");
        // The daemon's own turn log sits next to projects.toml.
        let turns = d.path().join("turns.db");
        store_with(&turns, 2);
        let project = d.path().join("p1").join(".phrone").join("phrone.db");
        std::fs::create_dir_all(project.parent().expect("parent")).expect("mkdir");
        store_with(&project, 2);
        let mut r = Registry::load(&toml).expect("load");
        r.add(&turns, &Store::open(&turns).expect("open"))
            .expect("add");
        r.add(&project, &Store::open(&project).expect("open"))
            .expect("add");
        r.save().expect("save");
        Fx {
            _dir: d,
            toml,
            turns,
            project,
        }
    }

    /// Insert `pending = n` into the block of `path` in the file, by hand
    /// (as an agent editing projects.toml would).
    fn set_pending_by_hand(&self, path: &std::path::Path, n: u64) -> usize {
        let text = std::fs::read_to_string(&self.toml).expect("read");
        let want = format!("path = \"{}\"", path.to_str().expect("utf-8"));
        let mut out = Vec::new();
        let mut in_block = false;
        let mut line_no = 0;
        for line in text.lines() {
            if line == "[[store]]" {
                in_block = false;
            }
            if line == want {
                in_block = true;
            }
            out.push(line.to_string());
            if in_block && line.starts_with("count = ") {
                out.push(format!("pending = {n}"));
                line_no = out.len();
                in_block = false;
            }
        }
        assert!(line_no > 0, "no block for {}", path.display());
        let text: String = out.iter().map(|l| format!("{l}\n")).collect();
        std::fs::write(&self.toml, text).expect("write");
        line_no
    }

    fn append(&self, path: &std::path::Path, prefix: &str, n: u64) -> Vec<[u8; 32]> {
        let mut s = Store::open_with(path, fixed_clock(), seq_ids(prefix, 1)).expect("open");
        (0..n)
            .map(|i| s.append(event(200 + i)).expect("append").hash)
            .collect()
    }

    fn check(&self, path: &std::path::Path) -> StoreCheck {
        let r = Registry::load(&self.toml).expect("load");
        let e = r.entry(path).expect("entry").clone();
        r.check(&e, Some(&Store::open(path).expect("open")))
    }
}

// ---------------------------------------------------------------- N1

#[test]
fn n1_pending_on_a_project_entry_is_not_honoured() {
    let fx = Fx::new();
    fx.set_pending_by_hand(&fx.project, 1);
    fx.append(&fx.project, "agent", 1);
    // spec question: pending belongs to the daemon's own turns.db writes
    // only. A project entry carrying it may be refused at load or ignored;
    // it must never hide an event written behind the daemon.
    match Registry::load(&fx.toml) {
        Err(RegistryError::Parse { .. }) => {}
        Err(e) => panic!("unexpected load error {e:?}"),
        Ok(r) => {
            let e = r.entry(&fx.project).expect("entry").clone();
            assert_eq!(
                r.check(&e, Some(&Store::open(&fx.project).expect("open"))),
                StoreCheck::Ahead { unrecorded: 1 },
                "pending on a project entry hid an unrecorded event"
            );
        }
    }
}

#[test]
fn n1_pending_above_one_refused_at_load() {
    // The daemon has at most one write in flight (one writer, one turn).
    // spec question: refused at load (the reviewer's suggestion), with the
    // line of the `pending` key.
    for (path_is_turns, n) in [(true, 2), (true, 5), (false, 5)] {
        let fx = Fx::new();
        let p = if path_is_turns {
            &fx.turns
        } else {
            &fx.project
        };
        let line = fx.set_pending_by_hand(p, n);
        match Registry::load(&fx.toml) {
            Err(RegistryError::Parse { line: l, .. }) => {
                assert_eq!(l, line, "pending = {n} on {}", p.display());
            }
            Err(e) => panic!("pending = {n}: unexpected {e:?}"),
            Ok(_) => panic!("pending = {n} on {} loaded", p.display()),
        }
    }
}

#[test]
fn n1_pending_one_on_turns_db_still_honoured() {
    // Control: the daemon's own in-flight write after a kill (review L2).
    let fx = Fx::new();
    fx.set_pending_by_hand(&fx.turns, 1);
    fx.append(&fx.turns, "own", 1);
    assert_eq!(fx.check(&fx.turns), StoreCheck::Ok);
    // ... but not two events.
    fx.append(&fx.turns, "more", 1);
    assert_eq!(fx.check(&fx.turns), StoreCheck::Ahead { unrecorded: 2 });
}

// ---------------------------------------------------------------- N2b

#[test]
fn n2b_head_moves_over_exactly_the_own_append() {
    let fx = Fx::new();
    let mut r = Registry::load(&fx.toml).expect("load");
    r.record_pending(&fx.turns, 1).expect("record_pending");
    let h = fx.append(&fx.turns, "own", 1);
    let s = Store::open(&fx.turns).expect("open");
    r.record_own_append(&fx.turns, &s, 2, &h[0])
        .expect("the daemon's own append");
    assert_eq!(r.entry(&fx.turns).expect("entry").count, 3);
    r.save().expect("save");
    assert_eq!(fx.check(&fx.turns), StoreCheck::Ok);
}

#[test]
fn n2b_event_slipped_in_before_own_append_is_never_absorbed() {
    let fx = Fx::new();
    let mut r = Registry::load(&fx.toml).expect("load");
    r.record_pending(&fx.turns, 1).expect("record_pending");
    // An agent's event lands between record_pending and the daemon's write.
    fx.append(&fx.turns, "agent", 1);
    let own = fx.append(&fx.turns, "own", 1);
    let s = Store::open(&fx.turns).expect("open");
    assert!(
        r.record_own_append(&fx.turns, &s, 2, &own[0]).is_err(),
        "the head moved over an event the daemon did not write"
    );
    assert_eq!(r.entry(&fx.turns).expect("entry").count, 2);
    let _ = r.save();
    assert_eq!(fx.check(&fx.turns), StoreCheck::Ahead { unrecorded: 2 });
}

#[test]
fn n2b_wrong_hash_at_before_plus_one_is_refused() {
    // The store is one ahead, but the event there is not the one the daemon
    // appended (its own write failed; another took its place).
    let fx = Fx::new();
    let mut r = Registry::load(&fx.toml).expect("load");
    r.record_pending(&fx.turns, 1).expect("record_pending");
    fx.append(&fx.turns, "agent", 1);
    let s = Store::open(&fx.turns).expect("open");
    assert!(r.record_own_append(&fx.turns, &s, 2, &[0u8; 32]).is_err());
    assert_eq!(r.entry(&fx.turns).expect("entry").count, 2);
}

// ---------------------------------------------------------------- Y28 (decision 063)

/// Decision 063: `pending` is honoured on the daemon's `global.db` next to
/// projects.toml too (a kill between a candidate append and the head
/// save), still for one write only.
#[test]
fn y28_pending_one_on_global_db_honoured() {
    let fx = Fx::new();
    let global = fx.toml.parent().expect("dir").join("global.db");
    store_with(&global, 2);
    let mut r = Registry::load(&fx.toml).expect("load");
    r.add(&global, &Store::open(&global).expect("open"))
        .expect("add");
    r.save().expect("save");
    fx.set_pending_by_hand(&global, 1);
    fx.append(&global, "own", 1);
    assert_eq!(fx.check(&global), StoreCheck::Ok);
    fx.append(&global, "more", 1);
    assert_eq!(fx.check(&global), StoreCheck::Ahead { unrecorded: 2 });
}

/// Decision 063: only the `global.db` next to projects.toml; a store named
/// `global.db` anywhere else (a project folder an agent can write) is not
/// the daemon's, and its `pending` is ignored (re-review N1 kept).
#[test]
fn y28_pending_on_another_global_db_not_honoured() {
    let fx = Fx::new();
    let other = fx.project.parent().expect("dir").join("global.db");
    store_with(&other, 2);
    let mut r = Registry::load(&fx.toml).expect("load");
    r.add(&other, &Store::open(&other).expect("open"))
        .expect("add");
    r.save().expect("save");
    fx.set_pending_by_hand(&other, 1);
    fx.append(&other, "agent", 1);
    assert_eq!(fx.check(&other), StoreCheck::Ahead { unrecorded: 1 });
}

//! specs/D2 design §6 "Limits set by the implementer": the limits stated at
//! the mutation triage, held here so a mutant that moves one is caught.
//! Spool names (R6, R7), `ensure_dir` under a race (R6), loss marks read by
//! `losses` (R12). Decision 040.
//!
//! Written by the test author from the spec only.

use std::collections::BTreeSet;
use std::io::ErrorKind;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Barrier};

use phrone_core::spool::{self, SpoolTurn};
use phrone_core::turnlog::Role;
use serde_json::json;

// ---------------------------------------------------------------- helpers

fn own_uid() -> u32 {
    let f = tempfile::NamedTempFile::new().expect("temp file");
    f.as_file().metadata().expect("metadata").uid()
}

fn tmp() -> tempfile::TempDir {
    tempfile::Builder::new()
        .prefix("phsl-")
        .tempdir()
        .expect("temp dir")
}

fn mkdir_0700(p: &Path) {
    std::fs::create_dir(p).expect("mkdir");
    std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o700)).expect("chmod");
}

/// A 0700 spool folder inside a temp dir.
fn spool_dir(t: &tempfile::TempDir) -> PathBuf {
    let s = t.path().join("spool");
    mkdir_0700(&s);
    s
}

fn turn_with_id(id: &str) -> SpoolTurn {
    SpoolTurn {
        turn_id: id.into(),
        host: "cc".into(),
        session_id: "sess-1".into(),
        project: "/work/p1".into(),
        role: Role::Owner,
        text: "words".into(),
        occurred_at: "2026-11-24T10:15:30.123Z".into(),
    }
}

fn names(dir: &Path) -> BTreeSet<String> {
    match std::fs::read_dir(dir) {
        Ok(rd) => rd
            .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
            .collect(),
        Err(_) => BTreeSet::new(),
    }
}

/// Every path under `root`, relative, recursively (symlinks not followed).
fn tree(root: &Path) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).expect("read_dir") {
            let p = e.expect("entry").path();
            out.insert(
                p.strip_prefix(root)
                    .expect("prefix")
                    .to_string_lossy()
                    .into_owned(),
            );
            if std::fs::symlink_metadata(&p).expect("stat").is_dir() {
                stack.push(p);
            }
        }
    }
    out
}

// ---------------------------------------------------------------- spool names

/// §6 "Spool names": a turn id with anything but ASCII alphanumerics, `-`,
/// `_` (or an empty one) is refused with `InvalidInput` and nothing is written.
#[test]
fn write_entry_refuses_turn_ids_with_path_or_odd_characters_and_writes_nothing() {
    for id in ["", "../x", "a/b", "a.b", "a b"] {
        let t = tmp();
        let s = spool_dir(&t);
        let r = spool::write_entry(&s, &turn_with_id(id), "2026-11-24T10:15:30.200Z", 7);
        match r {
            Err(e) => assert_eq!(e.kind(), ErrorKind::InvalidInput, "id {id:?}: {e}"),
            Ok(p) => panic!("id {id:?} accepted: {}", p.display()),
        }
        assert!(
            names(&s).is_empty(),
            "id {id:?} left files in the spool: {:?}",
            names(&s)
        );
        // Nothing escaped the spool either (e.g. "../x" next to it).
        assert_eq!(
            names(t.path()),
            BTreeSet::from(["spool".to_string()]),
            "id {id:?}"
        );
    }
}

/// §6 "Spool names": the allowed characters are accepted.
#[test]
fn write_entry_accepts_alphanumerics_dash_and_underscore() {
    let t = tmp();
    let s = spool_dir(&t);
    let id = "a-b_C9";
    let p = spool::write_entry(&s, &turn_with_id(id), "2026-11-24T10:15:30.200Z", 7)
        .expect("a-b_C9 is a valid name part");
    assert_eq!(p, s.join(spool::entry_name(7, id)));
    assert_eq!(names(&s), BTreeSet::from([spool::entry_name(7, id)]));
}

/// §6 "Spool names": a loss mark for a turn whose id cannot name a file is
/// named `<nanos>-no-id`, inside `lost/`, and nothing is written elsewhere.
#[test]
fn loss_mark_for_a_path_like_turn_id_is_named_no_id_inside_lost() {
    let t = tmp();
    let s = spool_dir(&t);
    let n: u128 = 1_764_000_000_000_000_042;
    let p = spool::write_loss_mark(&s, &turn_with_id("../x"), "empty-turn-id", n, own_uid())
        .expect("mark");
    let lost = s.join("lost");
    assert_eq!(p.parent(), Some(lost.as_path()), "{}", p.display());
    let file_name = p.file_name().expect("name").to_string_lossy().into_owned();
    assert!(file_name.ends_with("-no-id"), "{file_name}");
    assert_eq!(file_name, format!("{n:020}-no-id"));
    // Exactly one file in the whole temp tree besides the folders.
    assert_eq!(
        tree(t.path()),
        BTreeSet::from([
            "spool".to_string(),
            "spool/lost".to_string(),
            format!("spool/lost/{file_name}"),
        ])
    );
}

// ---------------------------------------------------------------- ensure_dir race

/// §6 "`ensure_dir` under a race": several callers creating the same folder at
/// once all succeed (one creates it, the others check it).
#[test]
fn ensure_dir_called_by_sixteen_threads_at_once_succeeds_for_every_caller() {
    const THREADS: usize = 16;
    let uid = own_uid();
    for round in 0..20 {
        let t = tmp();
        let dir = Arc::new(t.path().join("spool"));
        let barrier = Arc::new(Barrier::new(THREADS));
        let handles: Vec<_> = (0..THREADS)
            .map(|_| {
                let dir = Arc::clone(&dir);
                let barrier = Arc::clone(&barrier);
                std::thread::spawn(move || {
                    barrier.wait();
                    spool::ensure_dir(&dir, uid)
                })
            })
            .collect();
        for (i, h) in handles.into_iter().enumerate() {
            let r = h.join().expect("thread");
            assert!(r.is_ok(), "round {round}, caller {i}: {r:?}");
        }
        let md = std::fs::symlink_metadata(&*dir).expect("created");
        assert!(md.is_dir());
        assert_eq!(md.mode() & 0o777, 0o700, "round {round}");
    }
}

// ---------------------------------------------------------------- losses limits

/// A `lost/` folder (0700) in a fresh spool.
fn lost_dir(t: &tempfile::TempDir) -> (PathBuf, PathBuf) {
    let s = spool_dir(t);
    let lost = s.join("lost");
    mkdir_0700(&lost);
    (s, lost)
}

fn reasons_of(s: &Path) -> Vec<(String, u64)> {
    spool::losses(s).by_reason.into_iter().collect()
}

/// A valid mark padded with trailing spaces to exactly `len` bytes.
fn padded_mark(reason: &str, len: usize) -> Vec<u8> {
    let mut b = serde_json::to_vec(&json!({"reason": reason, "host": "cc"})).expect("json");
    assert!(b.len() <= len);
    b.resize(len, b' ');
    b
}

/// §6 "Loss marks read by `losses`": an extra field does not stop the reason
/// being read (a mark of about 2 KiB is well under the 64 KiB limit).
#[test]
fn losses_read_the_reason_of_a_2kib_mark_with_an_extra_field() {
    let t = tmp();
    let (s, lost) = lost_dir(&t);
    let mark = serde_json::to_vec(&json!({
        "reason": "not-utf8",
        "host": "cc",
        "padding": "p".repeat(2048),
    }))
    .expect("json");
    assert!(mark.len() > 2048);
    std::fs::write(lost.join(format!("{:020}-a", 1)), mark).expect("mark");
    assert_eq!(reasons_of(&s), vec![("not-utf8".to_string(), 1)]);
    assert_eq!(spool::losses(&s).total, 1);
}

/// §6: "at most 64 KiB": 65536 bytes is read, 65537 is `lost`.
#[test]
fn losses_read_a_mark_of_exactly_64_kib_and_not_one_byte_more() {
    let t = tmp();
    let (s, lost) = lost_dir(&t);
    let at = padded_mark("too-large", 65_536);
    assert_eq!(at.len(), 65_536);
    assert!(serde_json::from_slice::<serde_json::Value>(&at).is_ok());
    std::fs::write(lost.join(format!("{:020}-a", 1)), at).expect("mark");
    assert_eq!(reasons_of(&s), vec![("too-large".to_string(), 1)]);

    let t = tmp();
    let (s, lost) = lost_dir(&t);
    let over = padded_mark("too-large", 65_537);
    assert_eq!(over.len(), 65_537);
    assert!(serde_json::from_slice::<serde_json::Value>(&over).is_ok());
    std::fs::write(lost.join(format!("{:020}-a", 1)), over).expect("mark");
    assert_eq!(reasons_of(&s), vec![("lost".to_string(), 1)]);
}

/// §6: "a regular file (a symlink is not followed)": a symlink in `lost/` to
/// a valid mark elsewhere counts as `lost`, not the target's reason.
#[test]
fn losses_count_a_symlinked_mark_as_lost_without_following_it() {
    let t = tmp();
    let (s, lost) = lost_dir(&t);
    let target = t.path().join("elsewhere.json");
    std::fs::write(
        &target,
        serde_json::to_vec(&json!({"reason": "not-utf8"})).expect("json"),
    )
    .expect("target");
    std::os::unix::fs::symlink(&target, lost.join(format!("{:020}-link", 1))).expect("symlink");
    assert_eq!(reasons_of(&s), vec![("lost".to_string(), 1)]);
    assert_eq!(spool::losses(&s).total, 1);
}

/// §6: "`reason` is a string of 1 to 200 characters with no control
/// character; otherwise it is counted as `lost`".
#[test]
fn losses_hold_the_reason_length_and_control_character_limits() {
    let r200 = "r".repeat(200);
    let r201 = "r".repeat(201);
    let cases: [(&str, &str); 4] = [
        ("", "lost"),
        (&r200, &r200),
        (&r201, "lost"),
        ("refused:x\nsecond-line", "lost"),
    ];
    for (reason, want) in cases {
        let t = tmp();
        let (s, lost) = lost_dir(&t);
        std::fs::write(
            lost.join(format!("{:020}-a", 1)),
            serde_json::to_vec(&json!({"reason": reason, "host": "cc"})).expect("json"),
        )
        .expect("mark");
        assert_eq!(
            reasons_of(&s),
            vec![(want.to_string(), 1)],
            "reason of {} chars: {reason:?}",
            reason.chars().count()
        );
    }
}

/// §6: the limit is in bytes (UTF-8), not characters: 100 `é` (200 bytes)
/// are a valid reason, 101 `é` (202 bytes) are `lost`.
///
/// History: written by the test author against §6's first wording
/// ("200 characters"), which was the implementer's slip; §6 was corrected to
/// bytes (a byte bound caps what health reads and shows) and this test
/// restated to hold both sides of the byte limit.
#[test]
fn losses_count_reason_length_in_bytes() {
    let t = tmp();
    let (s, lost) = lost_dir(&t);
    let ok = "é".repeat(100);
    assert_eq!(ok.len(), 200);
    std::fs::write(
        lost.join(format!("{:020}-a", 1)),
        serde_json::to_vec(&json!({"reason": ok})).expect("json"),
    )
    .expect("mark");
    assert_eq!(reasons_of(&s), vec![(ok, 1)]);

    let t = tmp();
    let (s, lost) = lost_dir(&t);
    let over = "é".repeat(101);
    std::fs::write(
        lost.join(format!("{:020}-a", 1)),
        serde_json::to_vec(&json!({"reason": over})).expect("json"),
    )
    .expect("mark");
    assert_eq!(reasons_of(&s), vec![("lost".to_string(), 1)]);
}

//! Spool replay (specs/D2 R9–R12, design §1.3; decisions 040, 051 §6, 053;
//! threat T14).
//!
//! Each entry the shim left in `<home>/spool/` is appended through the
//! writer as a turn from an unverified caller, in name order, then deleted.
//! A damaged entry is moved to `spool/damaged/`, never deleted. A spool
//! folder that is not a 0700 folder of this user is not read.

use std::fs;
use std::io::{self, Read};
use std::path::Path;
use std::sync::mpsc::{self, Sender};

use phrone_core::spool::{self, MAX_ENTRY, STALE_TMP, START_GRACE, SpoolTurn};
use phrone_core::turnlog::{NewTurn, Standing};
use serde_json::json;

use crate::writer::{Job, TurnJob, TurnReply};

/// What one scan did.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct ReplayStats {
    /// Entries stored by this scan.
    pub replayed: u64,
    /// Entries still in the spool after this scan.
    pub waiting: u64,
    /// Why the spool (or its `damaged/` folder) could not be used.
    pub unsafe_spool: Option<String>,
}

/// Why an entry is not a valid turn (R11).
enum Entry {
    Turn(SpoolTurn),
    Damaged,
    /// Gone between the scan and the read (another scan took it).
    Gone,
}

/// The spool folder is a directory of `own_uid` with no group or other bits.
pub(crate) fn spool_is_safe(dir: &Path, own_uid: u32) -> Result<bool, String> {
    match fs::symlink_metadata(dir) {
        Ok(_) => spool::ensure_dir(dir, own_uid).map(|()| true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(format!("{}: {e}", dir.display())),
    }
}

/// One scan of `<home>/spool` (design §1.3). A `.tmp-` older than
/// `START_GRACE` (at start) or `STALE_TMP` (while running) is a crashed write.
pub(crate) fn replay(home: &Path, jobs: &Sender<Job>, own_uid: u32, at_start: bool) -> ReplayStats {
    let dir = home.join("spool");
    let mut st = ReplayStats::default();
    match spool_is_safe(&dir, own_uid) {
        Ok(true) => {}
        Ok(false) => return st,
        Err(e) => {
            st.unsafe_spool = Some(format!("unsafe-spool: {e}"));
            return st;
        }
    }
    let scan = match spool::scan(&dir) {
        Ok(s) => s,
        Err(e) => {
            st.unsafe_spool = Some(format!("unsafe-spool: cannot read {}: {e}", dir.display()));
            return st;
        }
    };
    // Decision 054 §1: a shim may be writing a young `.tmp-` right now, even
    // at start; only an older one is a crashed write.
    let crashed_after = if at_start { START_GRACE } else { STALE_TMP };
    for (p, age) in &scan.tmp {
        if *age >= crashed_after
            && let Err(e) = spool::set_aside(&dir, p, own_uid)
        {
            note_unsafe(&mut st, &dir, &e);
        }
    }
    let total = scan.entries.len();
    for (i, p) in scan.entries.iter().enumerate() {
        let Some(name) = p.file_name().map(|n| n.to_string_lossy().into_owned()) else {
            continue;
        };
        let t = match read_entry(p) {
            Entry::Turn(t) => t,
            Entry::Gone => continue,
            Entry::Damaged => {
                if let Err(e) = spool::set_aside(&dir, p, own_uid) {
                    // R11, design §1.2: never deleted; it waits and the
                    // folder is reported.
                    note_unsafe(&mut st, &dir, &e);
                    st.waiting += 1;
                }
                continue;
            }
        };
        let (tx, rx) = mpsc::channel();
        let job = TurnJob {
            turn: NewTurn {
                turn_id: t.turn_id,
                host: t.host,
                session_id: t.session_id,
                project: t.project,
                role: t.role,
                text: t.text,
                // Decided by the writer: never human_observed (051 §6, T14).
                standing: Standing::Unverified,
                caller: json!({"via": "spool", "entry": name}),
            },
            occurred_at: Some(t.occurred_at),
            verified: false,
        };
        let reply = jobs
            .send(Job::Turn(job, tx))
            .ok()
            .and_then(|()| rx.recv().ok());
        match reply {
            Some(TurnReply::Stored { .. }) => {
                st.replayed += 1;
                remove(p);
            }
            // Already stored (live, or by an earlier scan): exactly once.
            Some(TurnReply::Duplicate { .. }) => remove(p),
            // R10: the store is closed (or the write failed, or the writer
            // is gone): this and every later entry wait for the next scan,
            // so a session's order is kept. Nothing is lost or counted.
            Some(TurnReply::Closed(_) | TurnReply::Failed(_)) | None => {
                st.waiting += (total - i) as u64;
                break;
            }
        }
    }
    st
}

fn note_unsafe(st: &mut ReplayStats, dir: &Path, e: &io::Error) {
    st.unsafe_spool = Some(format!(
        "unsafe-spool: cannot set aside in {}: {e}",
        dir.join("damaged").display()
    ));
}

fn remove(p: &Path) {
    match fs::remove_file(p) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        // Stays; the next scan finds it stored and tries again.
        Err(e) => eprintln!("phroned: cannot remove {}: {e}", p.display()),
    }
}

/// R11: a regular file (no symlink) of at most `MAX_ENTRY` bytes that
/// parses as an entry and passes the checks of R4 and the API's time format.
fn read_entry(p: &Path) -> Entry {
    // Open first, then check the file that was opened: no gap between the
    // check and the use (review M2). A symlink is refused, never followed
    // (`O_NOFOLLOW`); a FIFO opens at once instead of waiting for a writer
    // (`O_NONBLOCK`) and is then refused as not a regular file.
    let f = match spool::open_no_follow(p) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Entry::Gone,
        Err(_) => return Entry::Damaged,
    };
    match f.metadata() {
        Ok(m) if m.is_file() && m.len() <= MAX_ENTRY => {}
        _ => return Entry::Damaged,
    }
    let mut b = Vec::new();
    if f.take(MAX_ENTRY + 1).read_to_end(&mut b).is_err() || b.len() as u64 > MAX_ENTRY {
        return Entry::Damaged;
    }
    let Ok(t) = spool::parse_entry(&b) else {
        return Entry::Damaged;
    };
    if t.check().is_err() || !crate::is_rfc3339(&t.occurred_at) {
        return Entry::Damaged;
    }
    Entry::Turn(t)
}

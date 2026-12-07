//! specs/D2 design §6 "Limits set by the implementer", *Replay*: the limits
//! stated at the mutation triage, held here so a mutant that moves one is
//! caught. R10 (store closed → entries wait), R11 (damaged: not a regular
//! file or unreadable; set aside, never deleted), R12 (`spool.waiting`), and
//! the §1.2 clarification "`damaged/` unsafe". Decision 040.
//!
//! Written by the test author from the spec only. Entries are raw JSON, as
//! in `daemon/tests/spool.rs`.

mod common;

use std::collections::BTreeSet;
use std::mem::ManuallyDrop;
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use common::*;
use phroned::Daemon;
use serde_json::{Value, json};

// ---------------------------------------------------------------- helpers

/// `<home>/spool`, 0700.
fn make_spool(fx: &Fx) -> PathBuf {
    let s = fx.home.join("spool");
    std::fs::create_dir_all(&s).expect("mkdir spool");
    std::fs::set_permissions(&s, std::fs::Permissions::from_mode(0o700)).expect("chmod");
    s
}

fn name(nanos: u128, id: &str) -> String {
    format!("{nanos:020}-{id}.json")
}

fn entry(id: &str, text: &str) -> Value {
    json!({
        "turn_id": id,
        "host": "cc",
        "session_id": "s1",
        "project": "/work/p1",
        "role": "owner",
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

fn lost(h: &phroned::Health, reason: &str) -> u64 {
    h.lost_by_reason.get(reason).copied().unwrap_or(0)
}

fn set_mtime(p: &Path, t: std::time::SystemTime) {
    std::fs::File::options()
        .write(true)
        .open(p)
        .expect("open for mtime")
        .set_modified(t)
        .expect("set_modified");
}

// ---------------------------------------------------------------- R11: grace at start (054 §1)

/// Decision 054 §1, R11: at start only a `.tmp-` older than 2 s is set
/// aside; a fresh one (a shim writing while the daemon starts) stays.
#[test]
fn a_fresh_tmp_at_start_stays() {
    let mut fx = Fx::bare();
    let s = make_spool(&fx);
    std::fs::write(s.join(".tmp-fresh"), b"being written").expect("tmp");
    fx.start();
    assert_eq!(
        waiting(&s),
        BTreeSet::from([".tmp-fresh".to_string()]),
        "the fresh temp file must stay"
    );
    assert_eq!(
        std::fs::read(s.join(".tmp-fresh")).expect("still there"),
        b"being written"
    );
    assert!(
        names(&s.join("damaged")).is_empty(),
        "damaged/: {:?}",
        names(&s.join("damaged"))
    );
    let h = fx.health();
    assert_eq!(h.lost_turns, 0, "{:?}", h.lost_by_reason);
    assert_eq!(lost(&h, "incomplete"), 0);
}

/// Decision 054 §1 boundary, with a 1 s margin each side of 2 s for mtime
/// granularity and start time: 1 s old stays, 3 s old is set aside.
#[test]
fn at_start_a_tmp_1s_old_stays_and_one_3s_old_is_set_aside() {
    let mut fx = Fx::bare();
    let s = make_spool(&fx);
    let now = std::time::SystemTime::now();
    std::fs::write(s.join(".tmp-young"), b"young").expect("young");
    set_mtime(&s.join(".tmp-young"), now - Duration::from_secs(1));
    std::fs::write(s.join(".tmp-old"), b"old").expect("old");
    set_mtime(&s.join(".tmp-old"), now - Duration::from_secs(3));
    fx.start();
    assert_eq!(waiting(&s), BTreeSet::from([".tmp-young".to_string()]));
    assert_eq!(
        names(&s.join("damaged")),
        BTreeSet::from([".tmp-old".to_string()])
    );
    assert_eq!(
        std::fs::read(s.join("damaged").join(".tmp-old")).expect("set aside"),
        b"old"
    );
    let h = fx.health();
    assert_eq!(lost(&h, "incomplete"), 1);
    assert_eq!(h.lost_turns, 1);
}

// ---------------------------------------------------------------- waiting

/// §6 *Replay*: "`waiting` counts ... an entry whose set-aside failed"; §1.2
/// "`damaged/` unsafe": the entry stays in the spool.
#[test]
fn a_damaged_entry_that_cannot_be_set_aside_is_waiting() {
    let mut fx = Fx::bare();
    let s = make_spool(&fx);
    let d = s.join("damaged");
    std::fs::create_dir(&d).expect("mkdir damaged");
    std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    let bad = name(1, "bad");
    std::fs::write(s.join(&bad), b"not json").expect("bad");
    fx.start();
    assert_eq!(fx.health().spool.waiting, 1, "after start");
    assert_eq!(waiting(&s), BTreeSet::from([bad.clone()]));
    fx.running().replay_now();
    assert_eq!(fx.health().spool.waiting, 1, "after a second scan");
    assert_eq!(std::fs::read(s.join(&bad)).expect("entry"), b"not json");
    assert!(names(&d).is_empty(), "{:?}", names(&d));
}

/// §6 *Replay*: "when the store is closed, the entries not yet tried (one set
/// aside earlier in the same scan is not waiting)". R10: the valid entry
/// waits; R11: the damaged one is still set aside.
#[test]
fn with_the_store_closed_a_damaged_entry_set_aside_first_is_not_waiting() {
    let mut fx = Fx::bare();
    fx.start();
    fx.stop();
    std::fs::write(
        fx.path("turns.db"),
        b"junk, not a sqlite file, so turns.db stays closed",
    )
    .expect("junk turns.db");
    let s = make_spool(&fx);
    let bad = name(1, "bad");
    std::fs::write(s.join(&bad), b"not json").expect("bad");
    let good = name(2, "good");
    write(&s, &good, &entry("good", "waits for the store"));
    fx.start();
    let check = |fx: &Fx, when: &str| {
        assert_eq!(
            waiting(&s),
            BTreeSet::from([good.clone()]),
            "{when}: the valid entry stays, the damaged one goes"
        );
        assert_eq!(
            std::fs::read(s.join("damaged").join(&bad)).expect("set aside"),
            b"not json",
            "{when}"
        );
        let h = fx.health();
        assert_eq!(h.spool.waiting, 1, "{when}: {:?}", h.spool);
        assert_eq!(h.spool.replayed, 0, "{when}");
        assert_eq!(lost(&h, "damaged"), 1, "{when}");
        assert_eq!(h.lost_turns, 1, "{when}");
    };
    check(&fx, "after start");
    fx.running().replay_now();
    check(&fx, "after replay_now");
}

// ---------------------------------------------------------------- not readable, not regular

/// §6 *Replay*: "an entry the daemon cannot open (e.g. mode 0000) ... is
/// damaged and set aside".
#[test]
fn an_entry_the_daemon_cannot_open_is_set_aside_and_counted() {
    let mut fx = Fx::bare();
    let s = make_spool(&fx);
    let n = name(1, "closed");
    let p = write(&s, &n, &entry("closed", "valid but unreadable"));
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o000)).expect("chmod 000");
    if std::fs::File::open(&p).is_ok() {
        // Running as root: mode 0000 does not stop a read; the case cannot be made.
        eprintln!("skipped: mode 0000 is readable here (root?)");
        return;
    }
    fx.start();
    assert!(waiting(&s).is_empty(), "left: {:?}", waiting(&s));
    let moved = s.join("damaged").join(&n);
    let md = std::fs::symlink_metadata(&moved).expect("set aside into damaged/");
    assert!(md.is_file());
    assert_eq!(md.permissions().mode() & 0o777, 0, "moved unchanged");
    let h = fx.health();
    assert_eq!(lost(&h, "damaged"), 1);
    assert_eq!(h.lost_turns, 1);
    assert_eq!(h.spool.waiting, 0);
    assert_eq!(h.spool.replayed, 0);
    assert!(fx.stored_turns().is_empty(), "no turn stored");
}

/// §6 *Replay*: "or that is not a regular file (symlink, FIFO) is damaged
/// and set aside, and the scan never blocks on it". `start_unbound` runs in a
/// thread and must return within 10 s; the entry after the FIFO still replays.
#[test]
fn a_fifo_named_like_an_entry_is_set_aside_and_start_does_not_block() {
    let mut fx = Fx::bare();
    let s = make_spool(&fx);
    let n = name(1, "fifo");
    let _spawn = common::spawn_guard();
    let st = std::process::Command::new("mkfifo")
        .arg(s.join(&n))
        .status()
        .expect("run mkfifo");
    assert!(st.success(), "mkfifo: {st:?}");
    let after = name(2, "after");
    write(&s, &after, &entry("after", "after the fifo"));

    let cfg = fx.config();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(Daemon::start_unbound(cfg));
    });
    let r = match rx.recv_timeout(Duration::from_secs(10)) {
        Ok(r) => r.unwrap_or_else(|e| panic!("start_unbound: {e:?}")),
        Err(e) => panic!("start_unbound did not return within 10 s ({e:?}): blocked on the FIFO"),
    };
    fx.running = Some(Arc::new(r));

    assert!(waiting(&s).is_empty(), "left: {:?}", waiting(&s));
    let md = std::fs::symlink_metadata(s.join("damaged").join(&n)).expect("set aside");
    assert!(md.file_type().is_fifo(), "moved as itself");
    let h = fx.health();
    assert_eq!(lost(&h, "damaged"), 1);
    assert_eq!(h.lost_turns, 1);
    assert_eq!(h.spool.replayed, 1, "the next entry still replays");
    let turns = fx.stored_turns();
    assert_eq!(turns.len(), 1, "{turns:?}");
    assert_eq!(turns[0].turn_id, "after");
}

// ---------------------------------------------------------------- R9: only while it runs

/// R9: the daemon replays every 5 s *while it runs*. Once it is stopped
/// (`Running::stop()`) or dropped, its timer replays nothing: an entry
/// written afterwards stays, unchanged, past one timer period. A new daemon
/// on the same home then replays it once, so the entry was valid all along.
/// Both ways of ending are checked in one 7 s wait, on two homes.
#[test]
fn a_stopped_or_dropped_daemon_replays_nothing() {
    let mut by_stop = Fx::bare();
    let mut by_drop = Fx::bare();
    let mut entries = Vec::new();
    for (fx, id) in [(&mut by_stop, "afterstop"), (&mut by_drop, "afterdrop")] {
        let s = make_spool(fx);
        fx.start();
        assert!(waiting(&s).is_empty());
        assert_eq!(fx.health().spool.unsafe_spool, None);
        entries.push((s, name(1, id), id));
    }

    // End one with stop(), the other by dropping the last handle.
    by_stop.stop();
    assert!(by_stop.running.is_none());
    let r = by_drop.running.take().expect("running");
    let r = Arc::try_unwrap(r).unwrap_or_else(|_| panic!("the daemon is still shared"));
    drop(r);

    let mut written = Vec::new();
    for (s, n, id) in &entries {
        let p = write(s, n, &entry(id, "written after the daemon ended"));
        written.push(std::fs::read(&p).expect("read back"));
    }

    // More than one timer period (5 s).
    std::thread::sleep(Duration::from_secs(7));

    for ((s, n, id), bytes) in entries.iter().zip(&written) {
        assert_eq!(
            waiting(s),
            BTreeSet::from([n.clone()]),
            "{id}: replayed after the daemon ended"
        );
        assert_eq!(
            std::fs::read(s.join(n)).expect("entry"),
            *bytes,
            "{id}: changed"
        );
        assert!(names(&s.join("damaged")).is_empty(), "{id}: set aside");
    }

    // A new daemon on the same home replays each entry once.
    for (fx, (s, _, id)) in [&mut by_stop, &mut by_drop].into_iter().zip(&entries) {
        fx.start();
        assert!(waiting(s).is_empty(), "{id}: left {:?}", waiting(s));
        let h = fx.health();
        assert_eq!(h.spool.replayed, 1, "{id}");
        assert_eq!(h.lost_turns, 0, "{id}");
        let turns = fx.stored_turns();
        assert_eq!(turns.len(), 1, "{id}: {turns:?}");
        assert_eq!(turns[0].turn_id, *id);
    }
}

// ---------------------------------------------------------------- never blocks, under a race

/// How long the swappers run, the guard on each call, and the swap threads.
const STRESS: Duration = Duration::from_secs(3);
const GUARD: Duration = Duration::from_secs(5);
const SWAPPERS: usize = 4;
const FIFO_BATCH: usize = 64;

/// One swap thread: renames a fresh regular file (`content`) and a fresh
/// FIFO, turn about, over `target`, until `stop`. Sources live in `src`, a
/// sibling folder on the same filesystem; FIFOs are made `FIFO_BATCH` at a
/// time with one `mkfifo` call. Returns the number of renames.
fn swapper(
    stop: Arc<AtomicBool>,
    src: PathBuf,
    target: PathBuf,
    content: Vec<u8>,
    tag: String,
) -> JoinHandle<u64> {
    std::thread::spawn(move || {
        let mut fifos: Vec<PathBuf> = Vec::new();
        let mut n: u64 = 0;
        let mut swaps: u64 = 0;
        while !stop.load(Ordering::Relaxed) {
            if fifos.is_empty() {
                let batch: Vec<PathBuf> = (0..FIFO_BATCH)
                    .map(|i| src.join(format!("{tag}-{n}-{i}.fifo")))
                    .collect();
                let _spawn = common::spawn_guard();
                let st = std::process::Command::new("mkfifo")
                    .args(&batch)
                    .status()
                    .expect("run mkfifo");
                assert!(st.success(), "mkfifo: {st:?}");
                fifos = batch;
                n += 1;
            }
            let file = src.join(format!("{tag}-{swaps}.tmpfile"));
            std::fs::write(&file, &content).expect("write source file");
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).expect("chmod");
            std::fs::rename(&file, &target).expect("rename file over target");
            swaps += 1;
            let fifo = fifos.pop().expect("a fifo");
            std::fs::rename(&fifo, &target).expect("rename fifo over target");
            swaps += 1;
        }
        swaps
    })
}

/// Runs `call` on the daemon in its own thread; Err if it has not returned
/// within `GUARD` (the thread is then left behind, never joined).
fn guarded(
    running: &Arc<phroned::Running>,
    call: fn(&phroned::Running),
) -> Result<(), mpsc::RecvTimeoutError> {
    let r = Arc::clone(running);
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        call(&r);
        // Release the daemon before saying "done": the caller may take it
        // back (`Arc::try_unwrap`) as soon as the message arrives. Sending
        // first raced that under load (D3 CI, harness gate).
        drop(r);
        let _ = tx.send(());
    });
    rx.recv_timeout(GUARD)
}

/// The shared body of the two stress tests: start a daemon on a safe spool
/// (with a 0700 `lost/`), swap files and FIFOs over `targets(spool)` for
/// `STRESS`, calling `call` under the guard the whole time; then stop the
/// swappers and the daemon (also guarded). On a block the daemon is leaked,
/// not stopped: its stuck thread would hang `stop`.
fn stress(
    what: &str,
    content: Vec<u8>,
    targets: fn(&Path) -> Vec<PathBuf>,
    call: fn(&phroned::Running),
) {
    let mut fx = Fx::bare();
    let s = make_spool(&fx);
    let lost_dir = s.join("lost");
    std::fs::create_dir(&lost_dir).expect("mkdir lost");
    std::fs::set_permissions(&lost_dir, std::fs::Permissions::from_mode(0o700))
        .expect("chmod lost");
    let src = fx.dir.path().join("swap-src");
    std::fs::create_dir(&src).expect("mkdir swap-src");
    fx.start();
    // Held outside `Fx` and never dropped implicitly: if a call blocks, the
    // daemon's own threads may be stuck too, and `stop` would hang.
    let running = ManuallyDrop::new(fx.running.take().expect("running"));

    let stop = Arc::new(AtomicBool::new(false));
    let handles: Vec<JoinHandle<u64>> = targets(&s)
        .into_iter()
        .enumerate()
        .map(|(k, t)| {
            swapper(
                Arc::clone(&stop),
                src.clone(),
                t,
                content.clone(),
                format!("w{k}"),
            )
        })
        .collect();

    let calls = AtomicU64::new(0);
    let started = Instant::now();
    while started.elapsed() < STRESS {
        if let Err(e) = guarded(&running, call) {
            stop.store(true, Ordering::Relaxed);
            panic!(
                "{what} blocked: no return within {GUARD:?} ({e:?}) after {} calls",
                calls.load(Ordering::Relaxed)
            );
        }
        calls.fetch_add(1, Ordering::Relaxed);
    }
    stop.store(true, Ordering::Relaxed);
    let swaps: u64 = handles
        .into_iter()
        .map(|h| h.join().expect("swapper"))
        .sum();
    let calls = calls.load(Ordering::Relaxed);
    eprintln!("{what}: {calls} guarded calls, {swaps} renames by {SWAPPERS} swappers");
    assert!(calls > 0 && swaps > 0, "the race did not run");

    // One more guarded call with the swappers stopped (a FIFO may be left
    // under a target name), then stop the daemon, also guarded: its 5 s
    // timer thread could be the one that is stuck.
    if let Err(e) = guarded(&running, call) {
        panic!("{what} blocked after the swappers stopped ({e:?})");
    }
    let r = Arc::try_unwrap(ManuallyDrop::into_inner(running))
        .unwrap_or_else(|_| panic!("the daemon is still shared"));
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        r.stop();
        let _ = tx.send(());
    });
    if let Err(e) = rx.recv_timeout(GUARD) {
        panic!("{what}: stopping the daemon blocked ({e:?}): its timer thread is stuck");
    }
}

/// Design §6 *Replay*: "the scan never blocks" on a FIFO — also when a FIFO
/// is renamed over an entry's name between a check and an open (review
/// finding). R11: a FIFO is not a regular file, so it is damaged.
#[test]
fn replay_never_blocks_when_an_entry_is_swapped_for_a_fifo() {
    let content = serde_json::to_vec(&entry("swapped", "a valid entry")).expect("json");
    stress(
        "replay_now",
        content,
        |s| {
            (0..SWAPPERS)
                .map(|k| s.join(name(k as u128 + 1, &format!("swap{k}"))))
                .collect()
        },
        |r| r.replay_now(),
    );
}

/// Design §6 *Loss marks read by `losses`*: "a mark is read for its reason
/// only if it is a regular file" — health (R12) never blocks, also when a
/// FIFO is renamed over a mark between a check and an open (review finding).
#[test]
fn health_never_blocks_when_a_loss_mark_is_swapped_for_a_fifo() {
    let content = serde_json::to_vec(&json!({"reason": "refused:x", "host": "cc"})).expect("json");
    stress(
        "health",
        content,
        |s| {
            (0..SWAPPERS)
                .map(|k| s.join("lost").join(format!("{:020}-swap{k}", k + 1)))
                .collect()
        },
        |r| {
            let _ = r.health();
        },
    );
}

//! D2a mutation gaps in `daemon/src/anchor.rs` and `daemon/src/lib.rs`
//! (cargo-mutants survivors). Each test names the mutant(s) it kills.
//!
//! `exchange` runs over `UnixStream::pair()` (the sandbox refuses bind);
//! the peer writes its answer before the request is sent, so nothing waits
//! on timing except the two timeout tests, whose only timing assumption is
//! a lower bound (a slower machine makes them pass more surely).
//! `Anchorer` is driven directly with this test answering the writer jobs.

mod common;
mod d2a_support;

use std::io::{Read, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use d2a_support::*;
use phroned::anchor::{
    AnchorConfig, AnchorHealth, AnchorLink, Anchorer, LinkError, SYSTEM_INTERVAL, SocketLink,
    StoreHead, exchange,
};
use phroned::writer::Job;

const STORE: &str = "st_0193f2a4-7b1c-7d2e-8f3a-0123456789ab";
const LINE: &str = "anchor v1 st_0193f2a4-7b1c-7d2e-8f3a-0123456789ab 1 3f2a91bc0d44e7a100112233445566778899aabbccddeeff0123456789abcdef\n";

/// `exchange` on one end of a pair whose other end already holds `answer`
/// (then, if `eof`, the peer's write side is shut). The peer end stays
/// open until `exchange` returns, so the request write never fails.
fn exchange_with(answer: &[u8], eof: bool) -> Result<(), LinkError> {
    let (mine, mut peer) = UnixStream::pair().expect("pair");
    peer.write_all(answer).expect("peer writes its answer");
    if eof {
        peer.shutdown(Shutdown::Write).expect("shutdown write");
    }
    let r = exchange(mine, LINE);
    let mut got = vec![0u8; LINE.len()];
    peer.read_exact(&mut got)
        .expect("the request reached the peer");
    assert_eq!(got, LINE.as_bytes());
    r
}

// ------------------------------------------------------------ exchange

// Kills daemon/src/anchor.rs:125:15 (delete `!` in the read loop), 126:28
// (`>` -> `<` on the length), 126:55 (`>` -> `<` on the elapsed time) and
// 138:18 (`==` -> `!=` on "ok"), all now in `exchange`.
#[test]
fn mg_anchor_125_exchange_ok_is_ok() {
    assert_eq!(exchange_with(b"ok\n", false), Ok(()));
}

// Kills daemon/src/anchor.rs:126:28 (`>` -> `==` and `>=` on the reply
// length): a 257-byte answer whose newline is its last byte is read whole
// (it is not cut at 256 bytes), and is neither ok nor error.
#[test]
fn mg_anchor_126_exchange_reads_past_256_bytes_to_the_newline() {
    let mut answer = vec![b'x'; 256];
    answer.push(b'\n');
    let r = exchange_with(&answer, false);
    assert_eq!(
        r,
        Err(LinkError::Io(
            "the helper's answer is not ok or error".into()
        ))
    );
}

// Kills daemon/src/anchor.rs:126:34 (`||` -> `&&`): more than 256 bytes
// without a newline is a timeout at once, not read on to end of stream.
#[test]
fn mg_anchor_126_exchange_too_long_answer_is_timeout() {
    let r = exchange_with(&[b'x'; 300], true);
    assert_eq!(r, Err(LinkError::Timeout));
}

// Kills daemon/src/anchor.rs:109:13 (delete match arm WouldBlock|TimedOut,
// now in `link_io`): a silent peer is a timeout (after the 2 s read
// timeout), not an I/O error.
#[test]
fn mg_anchor_109_exchange_silent_peer_is_timeout() {
    assert_eq!(exchange_with(b"", false), Err(LinkError::Timeout));
}

// Kills daemon/src/anchor.rs:126:55 (`>` -> `==` on the elapsed time): a
// peer that keeps sending bytes without a newline for longer than the
// 2 s limit (each gap well under the read timeout) is a timeout. Timing:
// only the total (> 2 s) matters; a slower machine makes it longer.
#[test]
fn mg_anchor_126_exchange_trickling_peer_is_cut_after_the_limit() {
    let (mine, mut peer) = UnixStream::pair().expect("pair");
    let trickle = std::thread::spawn(move || {
        for _ in 0..12 {
            std::thread::sleep(Duration::from_millis(300));
            if peer.write_all(b"x").is_err() {
                break;
            }
        }
        let _ = peer.write_all(b"\n");
        // Keep the peer open a little so a reader past the limit would
        // see the newline, not end of stream.
        std::thread::sleep(Duration::from_millis(500));
    });
    let r = exchange(mine, LINE);
    trickle.join().expect("trickle");
    assert_eq!(r, Err(LinkError::Timeout));
}

// ------------------------------------------------------------ SocketLink

// Kills daemon/src/anchor.rs:108:9 (send -> Ok(())) and 114:23 (guard
// NotFound|ConnectionRefused -> false): no socket file is `Missing`.
#[test]
fn mg_anchor_108_socket_link_without_a_socket_is_missing() {
    let d = tempfile::tempdir().expect("temp");
    let link = SocketLink {
        path: d.path().join("no-such.sock"),
    };
    assert_eq!(link.send(LINE), Err(LinkError::Missing));
}

// Kills daemon/src/anchor.rs:114:23 (guard -> true): a connect error of
// another kind (a path longer than a socket address holds: InvalidInput,
// raised before any system call) is an I/O error, not `Missing`.
#[test]
fn mg_anchor_114_socket_link_other_connect_error_is_io() {
    let link = SocketLink {
        path: PathBuf::from(format!("/{}", "a".repeat(200))),
    };
    let r = link.send(LINE);
    assert!(matches!(r, Err(LinkError::Io(_))), "{r:?}");
}

// Kills daemon/src/anchor.rs:104:9 (SocketLink::log_protected -> Ok(())):
// the real link checks the log; a user-owned file is not protected.
#[test]
fn mg_anchor_104_socket_link_checks_log_protection() {
    let d = tempfile::tempdir().expect("temp");
    let p = d.path().join("anchors.log");
    std::fs::write(&p, b"").expect("seed");
    let link = SocketLink {
        path: d.path().join("no-such.sock"),
    };
    let e = link
        .log_protected(&p)
        .expect_err("a user file is not protected");
    assert!(e.contains("root"), "{e}");
}

// ------------------------------------------------------------ log_protection

// Kills daemon/src/anchor.rs:73:18 (`!=` -> `==` on nlink) and 76:8
// (delete `!` on the flag check): a root-owned regular file with one link
// and no system append-only flag fails on the flag, not on its links (and
// does not pass). /private/etc/hosts is such a file on macOS (the real
// path: /etc is a symlink).
#[cfg(target_os = "macos")]
#[test]
fn mg_anchor_73_root_file_without_the_flag_fails_on_the_flag() {
    use std::os::unix::fs::MetadataExt;
    let p = Path::new("/private/etc/hosts");
    let m = std::fs::symlink_metadata(p).expect("stat /private/etc/hosts");
    assert!(m.file_type().is_file() && m.uid() == 0 && m.nlink() == 1);
    assert!(!phrone_sys::has_system_append_only(p).expect("flags"));
    let e = phroned::anchor::log_protection(p).expect_err("no system flag: not protected");
    assert!(e.contains("no system append-only flag"), "{e}");
}

// ------------------------------------------------------------ constants

// Kills daemon/src/anchor.rs:163:62 (`*` -> `+` and `/` in SYSTEM_INTERVAL,
// now line 175): 15 minutes.
#[test]
fn mg_anchor_163_system_interval_is_15_minutes() {
    assert_eq!(SYSTEM_INTERVAL, Duration::from_secs(900));
    assert_eq!(AnchorConfig::system().interval, Duration::from_secs(900));
}

// ------------------------------------------------------------ read_log

// Kills daemon/src/anchor.rs:262:19 (read_log guard NotFound -> true, now
// line 274): a log that exists but cannot be read (a directory) is
// "error anchor log unreadable", not "missing" (not there yet).
#[cfg(target_os = "macos")]
#[test]
fn mg_anchor_262_unreadable_log_is_an_error_not_missing() {
    let mut a = AFx::bare(Duration::from_millis(50));
    // One head to send, so a finished round shows by `last_ack_at` (the
    // state before the first round is also "missing").
    a.start_with(None);
    a.turns("mg-262", 1);
    a.stop();
    std::fs::create_dir_all(&a.log).expect("a directory where the log goes");
    a.helper.set_mode(Mode::OkNoLog);
    a.start();
    let an = a.wait_anchor("a round finished", |v| !v["last_ack_at"].is_null());
    let s = state(&an);
    assert!(s.starts_with("error anchor log unreadable"), "{s:?}");
    assert_eq!(count(&an, "bad_lines"), 0);
}

// ------------------------------------------------------------ GET /v0/anchor

fn route_setup() -> (AFx, String) {
    let mut a = AFx::bare(Duration::from_secs(3600));
    a.start_with(None);
    a.turns("mg-route", 2);
    let tid = a.store_id(&a.turns_db());
    (a, tid)
}

// Kills daemon/src/lib.rs:1263:35 (match guard `store.is_none()` -> true
// in anchor_route): `store` given twice is refused.
#[test]
fn mg_lib_1263_anchor_route_refuses_store_twice() {
    let (a, tid) = route_setup();
    let ok = a.get(&format!("/v0/anchor?store={tid}&seq=1"));
    assert_eq!(ok.status, 200, "control: {}", ok.text());
    let r = a.get(&format!("/v0/anchor?store={tid}&store={tid}&seq=1"));
    assert_eq!(r.status, 400, "{}", r.text());
}

// Kills daemon/src/lib.rs:1264:33 (match guard `seq.is_none()` -> true in
// anchor_route): `seq` given twice is refused.
#[test]
fn mg_lib_1264_anchor_route_refuses_seq_twice() {
    let (a, tid) = route_setup();
    let r = a.get(&format!("/v0/anchor?store={tid}&seq=1&seq=1"));
    assert_eq!(r.status, 400, "{}", r.text());
}

// ------------------------------------------------------------ Anchorer

/// Acknowledges every line; the first call to `send` reports itself on
/// `entered` and then waits until `gate` gets a message (or is dropped).
struct GateLink {
    entered: Mutex<Sender<()>>,
    gate: Mutex<Receiver<()>>,
}

impl AnchorLink for GateLink {
    fn send(&self, _line: &str) -> Result<(), LinkError> {
        let _ = self.entered.lock().expect("lock").send(());
        let _ = self.gate.lock().expect("lock").recv();
        Ok(())
    }
}

/// Answer the anchor thread's next writer job, which must be
/// `AnchorHeads`, with `heads`.
fn answer_heads(jobs: &Receiver<Job>, heads: Vec<StoreHead>) {
    match jobs
        .recv_timeout(Duration::from_secs(60))
        .expect("the anchor thread asks for the heads")
    {
        Job::AnchorHeads(reply) => reply.send(heads).expect("reply"),
        _ => panic!("expected Job::AnchorHeads first"),
    }
}

fn gated_anchorer(dir: &Path) -> (Anchorer, Receiver<Job>, Receiver<()>, Sender<()>) {
    let (entered_tx, entered) = mpsc::channel();
    let (open, gate) = mpsc::channel();
    let cfg = AnchorConfig {
        link: Box::new(GateLink {
            entered: Mutex::new(entered_tx),
            gate: Mutex::new(gate),
        }),
        log: dir.join("anchors.log"),
        interval: Duration::from_secs(3600),
    };
    let (jobs_tx, jobs) = mpsc::channel();
    let health = Arc::new(Mutex::new(AnchorHealth::with_state("test")));
    // specs/D2d R9: the acceptances shared with the owner route.
    let a = Anchorer::start(cfg, jobs_tx, health, Arc::default()).expect("start");
    (a, jobs, entered, open)
}

// Kills daemon/src/anchor.rs:345:9 (Anchorer::stop -> (), now line 356):
// once `stop` returns, the anchor thread has ended (its job sender is
// gone), even though its interval (an hour) has not passed.
#[test]
fn mg_anchor_345_stop_ends_the_thread() {
    let d = tempfile::tempdir().expect("temp");
    let (mut a, jobs, _entered, _open) = gated_anchorer(d.path());
    // No heads: the round sends nothing, reads no log (none there) and
    // waits out the interval.
    answer_heads(&jobs, Vec::new());
    a.stop();
    assert!(
        matches!(jobs.try_recv(), Err(TryRecvError::Disconnected)),
        "the anchor thread must have ended when stop returns"
    );
}

// Kills daemon/src/anchor.rs:355:9 (<impl Drop for Anchorer>::drop -> (),
// now line 366): dropping the Anchorer waits for its thread. The thread is
// held inside `send`; the drop (on another thread) must not return until
// `send` is released, and the thread has ended once it does.
#[test]
fn mg_anchor_355_drop_waits_for_the_thread() {
    let d = tempfile::tempdir().expect("temp");
    let (a, jobs, entered, open) = gated_anchorer(d.path());
    answer_heads(
        &jobs,
        vec![StoreHead {
            role: "global".into(),
            store: STORE.into(),
            seq: 1,
            head: Some([7u8; 32]),
        }],
    );
    entered
        .recv_timeout(Duration::from_secs(60))
        .expect("the anchor thread is inside send");
    let dropped = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&dropped);
    let dropper = std::thread::spawn(move || {
        drop(a);
        flag.store(true, Ordering::SeqCst);
    });
    // While `send` is held, the drop cannot have finished (it joins the
    // thread). The wait only gives a wrong drop time to return.
    std::thread::sleep(Duration::from_millis(500));
    assert!(
        !dropped.load(Ordering::SeqCst),
        "drop returned while the anchor thread was still running"
    );
    open.send(()).expect("release send");
    dropper.join().expect("dropper");
    assert!(dropped.load(Ordering::SeqCst));
    assert!(
        matches!(jobs.try_recv(), Err(TryRecvError::Disconnected)),
        "the anchor thread has ended once drop returns"
    );
}

//! specs/D2a R1–R4: `anchor::serve::handle`, one request per connection,
//! driven over `UnixStream::pair()` (the sandbox refuses bind; design
//! §1.1) and over an in-memory spy stream.
//!
//! Written by the test author from the spec only (tests first).
//!
//! Assumed (the spec leaves these open):
//! - `handle` returns `()`; it consumes the connection, so the client sees
//!   end of stream once it returns.
//! - The 2-second limit of R2 ("no newline within 2 seconds") is a total
//!   deadline for the request line, not a per-read idle limit. As in
//!   `main` (design §1.1 step 6), the test sets a 2-second read timeout on
//!   the server end before handing it to `handle`; a peer that trickles one
//!   byte at a time must still be cut off near 2 s. The time bounds below
//!   are generous (decision 072: timing-sensitive, listed by name).
//! - Only the shape of an `error <reason>` reply is asserted (`error `, a
//!   non-empty reason, one `\n`), not the reason text.
//! - A peer that closes before its newline gets no line appended; whether
//!   it gets an `error` reply (it is gone) is not asserted.

use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use anchor::serve::handle;

const OWNER: u32 = 501;
const STORE: &str = "st_0193f2a4-7b1c-7d2e-8f3a-0123456789ab";
const HEAD_HEX: &str = "3f2a91bc0d44e7a100112233445566778899aabbccddeeff0123456789abcdef";
const NOW: u64 = 1_766_123_456;

fn request(seq: u64) -> String {
    format!("anchor v1 {STORE} {seq} {HEAD_HEX}\n")
}

/// Runs `handle` on the server end of a pair, with `peer` as its uid.
/// `client` runs on this thread with the client end; returns what the
/// client read until end of stream, the log, and how long `handle` took.
fn run_pair(peer: u32, client: impl FnOnce(&mut UnixStream)) -> (String, Vec<u8>, Duration) {
    let (mut c, s) = UnixStream::pair().expect("pair");
    s.set_read_timeout(Some(Duration::from_secs(2)))
        .expect("server timeout");
    c.set_read_timeout(Some(Duration::from_secs(15)))
        .expect("client timeout");
    let server = thread::spawn(move || {
        let mut log: Vec<u8> = Vec::new();
        let t = Instant::now();
        handle(s, peer, OWNER, &mut log, || NOW);
        (log, t.elapsed())
    });
    client(&mut c);
    let (log, took) = server.join().expect("handle panicked");
    let mut reply = Vec::new();
    let _ = c.read_to_end(&mut reply);
    (String::from_utf8_lossy(&reply).into_owned(), log, took)
}

fn assert_error_reply(reply: &str, what: &str) {
    assert!(
        reply.starts_with("error ") && reply.ends_with('\n') && reply.trim_end().len() > 6,
        "{what}: reply {reply:?}, want `error <reason>\\n`"
    );
    assert_eq!(reply.matches('\n').count(), 1, "{what}: one reply line");
}

#[test]
fn d2a_r1_handle_appends_one_line_and_replies_ok() {
    let (reply, log, _) = run_pair(OWNER, |c| {
        c.write_all(request(9).as_bytes()).expect("write");
    });
    assert_eq!(reply, "ok\n");
    assert_eq!(
        String::from_utf8(log).expect("utf-8"),
        format!("{NOW} {STORE} 9 {HEAD_HEX}\n"),
        "R1: exactly one line, the helper's time"
    );
}

#[test]
fn d2a_r1_handle_uses_its_own_clock() {
    let (c, s) = UnixStream::pair().expect("pair");
    s.set_read_timeout(Some(Duration::from_secs(2)))
        .expect("timeout");
    let mut c = c;
    c.write_all(request(3).as_bytes()).expect("write");
    let mut log = Vec::new();
    handle(s, OWNER, OWNER, &mut log, || 77);
    assert_eq!(
        String::from_utf8(log).expect("utf-8"),
        format!("77 {STORE} 3 {HEAD_HEX}\n")
    );
}

#[test]
fn d2a_r2_handle_malformed_appends_nothing() {
    let cases = [
        ("wrong version", format!("anchor v2 {STORE} 1 {HEAD_HEX}\n")),
        ("seq 0", format!("anchor v1 {STORE} 0 {HEAD_HEX}\n")),
        (
            "short head",
            format!("anchor v1 {STORE} 1 {}\n", &HEAD_HEX[..10]),
        ),
        ("extra field", format!("anchor v1 {STORE} 1 {HEAD_HEX} x\n")),
        ("garbage", "hello\n".to_string()),
    ];
    for (what, line) in cases {
        let (reply, log, _) = run_pair(OWNER, |c| {
            c.write_all(line.as_bytes()).expect("write");
        });
        assert_error_reply(&reply, what);
        assert!(log.is_empty(), "{what}: appended {:?}", log);
    }
}

#[test]
fn d2a_r2_handle_overlong_line_appends_nothing() {
    // 1000 bytes and no newline: over the 160-byte limit.
    let (reply, log, _) = run_pair(OWNER, |c| {
        let _ = c.write_all(&[b'a'; 1000]);
    });
    assert_error_reply(&reply, "over 160 bytes");
    assert!(log.is_empty());
    // A newline after byte 160 does not make it acceptable.
    let mut long = format!("anchor v1 {STORE} 1 {HEAD_HEX}");
    long.push_str(&" ".repeat(200));
    long.push('\n');
    let (reply, log, _) = run_pair(OWNER, |c| {
        let _ = c.write_all(long.as_bytes());
    });
    assert_error_reply(&reply, "padded past 160 bytes");
    assert!(log.is_empty());
}

// decision 072: timing-sensitive (generous bound).
#[test]
fn d2a_r2_handle_silent_peer_times_out() {
    let (reply, log, took) = run_pair(OWNER, |_c| {
        // Send nothing; keep the connection open until `handle` returns.
    });
    assert_error_reply(&reply, "silent peer");
    assert!(log.is_empty());
    assert!(
        took >= Duration::from_millis(1500) && took < Duration::from_secs(6),
        "R2: no newline within 2 s ends the request; took {took:?}"
    );
}

// decision 072: timing-sensitive (generous bound).
#[test]
fn d2a_r2_handle_trickling_peer_is_cut_at_two_seconds() {
    let (c, s) = UnixStream::pair().expect("pair");
    s.set_read_timeout(Some(Duration::from_secs(2)))
        .expect("timeout");
    // Set before `handle` closes its end (macOS refuses it afterwards).
    c.set_read_timeout(Some(Duration::from_secs(5)))
        .expect("timeout");
    let mut writer = c.try_clone().expect("clone");
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stop2 = Arc::clone(&stop);
    let trickle = thread::spawn(move || {
        // One byte every 300 ms, never a newline, for at most 20 s.
        for _ in 0..66 {
            if stop2.load(Ordering::SeqCst) || writer.write_all(b"a").is_err() {
                return;
            }
            thread::sleep(Duration::from_millis(300));
        }
    });
    let mut log = Vec::new();
    let t = Instant::now();
    handle(s, OWNER, OWNER, &mut log, || NOW);
    let took = t.elapsed();
    stop.store(true, Ordering::SeqCst);
    trickle.join().expect("trickle");
    assert!(log.is_empty());
    assert!(
        took < Duration::from_millis(4500),
        "R2: no newline within 2 s must end the request even when bytes trickle in; took {took:?}"
    );
    let mut c = c;
    let mut reply = Vec::new();
    let _ = c.read_to_end(&mut reply);
    assert_error_reply(&String::from_utf8_lossy(&reply), "trickling peer");
}

#[test]
fn d2a_r4_handle_one_request_per_connection() {
    let (reply, log, _) = run_pair(OWNER, |c| {
        let two = format!("{}{}", request(1), request(2));
        c.write_all(two.as_bytes()).expect("write");
    });
    assert_eq!(reply, "ok\n", "one reply, then the connection closes");
    let log = String::from_utf8(log).expect("utf-8");
    assert_eq!(
        log,
        format!("{NOW} {STORE} 1 {HEAD_HEX}\n"),
        "only the first request is served"
    );
}

/// A stream that records how often it was read and what was written.
struct Spy {
    input: io::Cursor<Vec<u8>>,
    reads: Arc<AtomicUsize>,
    written: Arc<Mutex<Vec<u8>>>,
}

impl Read for Spy {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.reads.fetch_add(1, Ordering::SeqCst);
        self.input.read(buf)
    }
}

impl Write for Spy {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.written.lock().expect("lock").extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn spy(input: &str) -> (Spy, Arc<AtomicUsize>, Arc<Mutex<Vec<u8>>>) {
    let reads = Arc::new(AtomicUsize::new(0));
    let written = Arc::new(Mutex::new(Vec::new()));
    (
        Spy {
            input: io::Cursor::new(input.as_bytes().to_vec()),
            reads: Arc::clone(&reads),
            written: Arc::clone(&written),
        },
        reads,
        written,
    )
}

#[test]
fn d2a_r3_handle_other_uid_reads_nothing_appends_nothing() {
    for other in [0, OWNER + 1, OWNER - 1, u32::MAX] {
        let (s, reads, written) = spy(&request(1));
        let mut log = Vec::new();
        handle(s, other, OWNER, &mut log, || NOW);
        assert_eq!(
            reads.load(Ordering::SeqCst),
            0,
            "R3: peer uid {other}: the request must not be read"
        );
        assert!(log.is_empty(), "R3: peer uid {other}: appended");
        assert!(
            written.lock().expect("lock").is_empty(),
            "R3: peer uid {other}: the helper closes without a reply"
        );
    }
}

#[test]
fn d2a_r3_handle_other_uid_over_a_socket_closes() {
    let (reply, log, _) = run_pair(OWNER + 7, |c| {
        // R3: the helper closes at once without reading, so it may already
        // be closed when this write runs (EPIPE). Both outcomes are the
        // behaviour under test; any other error still fails.
        match c.write_all(request(1).as_bytes()) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => {}
            Err(e) => panic!("write: {e:?}"),
        }
    });
    assert_eq!(reply, "", "R3: no reply to another uid");
    assert!(log.is_empty());
}

#[test]
fn d2a_r1_handle_owner_over_spy_replies_ok() {
    let (s, reads, written) = spy(&request(5));
    let mut log = Vec::new();
    handle(s, OWNER, OWNER, &mut log, || NOW);
    assert!(reads.load(Ordering::SeqCst) > 0);
    assert_eq!(
        String::from_utf8(written.lock().expect("lock").clone()).expect("utf-8"),
        "ok\n"
    );
    assert_eq!(
        String::from_utf8(log).expect("utf-8"),
        format!("{NOW} {STORE} 5 {HEAD_HEX}\n")
    );
}

#[test]
fn d2a_r2_handle_eof_before_newline_appends_nothing() {
    // The peer sends a well-formed line without its newline, then closes.
    let line = request(5);
    let (s, _reads, written) = spy(line.trim_end_matches('\n'));
    let mut log = Vec::new();
    handle(s, OWNER, OWNER, &mut log, || NOW);
    assert!(log.is_empty(), "no newline: nothing appended");
    let w = String::from_utf8(written.lock().expect("lock").clone()).expect("utf-8");
    assert!(w.is_empty() || w.starts_with("error "), "reply {w:?}");
}

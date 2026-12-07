//! specs/D1 mutation run 1 (`specs/D1/mutation.md`, tables G and C): daemon
//! behaviour no test checked before. R2 (socket path limit, start errors),
//! R4 (HTTP/1.1 heads, `Connection: close`, reason phrases, refusals that
//! do not cut a client off), design §6 (64 connections, then `503 busy`),
//! api-v0 §4.10 (`occurred_at` is RFC 3339), R19 (health over the socket,
//! errors cut short), design §1 (the `phroned` arguments).
//!
//! No socket is bound: connections are `UnixStream::pair()` (Q11), and the
//! binary is only run with arguments that exit before it loads the master
//! key or binds.

mod common;

use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use common::*;
use phroned::http::{MAX_BODY, ReadError, Reader, write_response};
use phroned::{Daemon, Peer, StartError};
use serde_json::{Value, json};

const T: Duration = Duration::from_secs(5);

/// A connection served on a detached thread (never joined), so a broken
/// daemon fails the test through the read and write timeouts instead of
/// hanging it in a join.
fn detached(fx: &Fx) -> UnixStream {
    let (client, server) = UnixStream::pair().expect("socket pair");
    client.set_read_timeout(Some(T)).expect("read timeout");
    client.set_write_timeout(Some(T)).expect("write timeout");
    let r = std::sync::Arc::clone(fx.running.as_ref().expect("running"));
    std::thread::spawn(move || r.serve_stream(server));
    client
}

/// Close the client socket itself (not only `shutdown`), then join the
/// server thread. After the daemon has ended a connection it lingers until
/// the client's end of stream, up to 2 s; with `Conn::close` the client fd
/// stays open during the join, so each such join waited the whole linger.
fn hang_up(mut c: Conn) {
    let (dummy, _) = UnixStream::pair().expect("pair");
    drop(std::mem::replace(&mut c.s, dummy));
    c.close();
}

fn send(s: &mut UnixStream, bytes: &[u8]) -> Resp {
    s.write_all(bytes).expect("write request");
    read_response(s).unwrap_or_else(|e| panic!("reading response: {e}"))
}

fn status_line(r: &Resp) -> String {
    let head = String::from_utf8_lossy(&r.raw).into_owned();
    head.split("\r\n").next().unwrap_or("").to_string()
}

fn post_turn(seq: u64, body: &Value, extra: &[(&str, String)]) -> Vec<u8> {
    let mut h = vec![("Phrone-Seq", seq.to_string())];
    h.extend(extra.iter().cloned());
    request("POST", "/v0/turns", &h, Some(body))
}

// ---------------------------------------------------------------- R2

#[cfg(target_os = "macos")]
const SUN_PATH_MAX: usize = 103;
#[cfg(not(target_os = "macos"))]
const SUN_PATH_MAX: usize = 107;

/// G `lib.rs:193`: a socket path of exactly the platform's limit is
/// accepted; one byte more is refused with `socket-path-too-long`, naming
/// the path (G `lib.rs:77`: the error's text is not empty).
#[test]
fn socket_path_at_the_limit_starts_one_more_is_refused() {
    let mut fx = Fx::bare();
    let base = fx.dir.path().to_path_buf();
    let suffix = "/run/phrone.sock".len();
    let fixed = base.as_os_str().len() + 1 + suffix;
    assert!(
        fixed < SUN_PATH_MAX,
        "temp dir {} too long for this test",
        base.display()
    );
    let name = "h".repeat(SUN_PATH_MAX - fixed);
    fx.home = base.join(&name);
    assert_eq!(
        fx.home.join("run").join("phrone.sock").as_os_str().len(),
        SUN_PATH_MAX
    );
    match fx.try_start() {
        Ok(r) => r.stop(),
        Err(e) => panic!("socket path of exactly {SUN_PATH_MAX} bytes refused: {e:?}"),
    }
    fx.home = base.join(format!("{name}h"));
    let sock = fx.home.join("run").join("phrone.sock");
    match fx.try_start() {
        Err(e @ StartError::SocketPathTooLong { .. }) => {
            let msg = e.to_string();
            assert!(msg.contains("socket-path-too-long"), "{msg:?}");
            assert!(msg.contains(&sock.display().to_string()), "{msg:?}");
        }
        Err(e) => panic!("expected socket-path-too-long, got {e:?}"),
        Ok(_) => panic!("a socket path one byte over the limit was accepted"),
    }
}

/// G `lib.rs:77`: every start refusal prints its stable error name.
#[test]
fn start_errors_display_their_names() {
    // already-running
    let fx = Fx::new();
    match fx.try_start() {
        Err(e @ StartError::AlreadyRunning) => {
            assert!(e.to_string().contains("already-running"), "{e}");
        }
        Err(e) => panic!("expected already-running, got {e:?}"),
        Ok(_) => panic!("a second daemon started on the same home"),
    }
    drop(fx);

    // unsafe-permissions
    let fx = Fx::bare();
    let run = fx.home.join("run");
    std::fs::create_dir(&run).expect("run");
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&run, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    }
    match fx.try_start() {
        Err(e @ StartError::UnsafePermissions { .. }) => {
            let msg = e.to_string();
            assert!(msg.contains("unsafe-permissions"), "{msg:?}");
            assert!(msg.contains(&run.display().to_string()), "{msg:?}");
        }
        Err(e) => panic!("expected unsafe-permissions, got {e:?}"),
        Ok(_) => panic!("run/ with mode 0755 accepted"),
    }

    // wrong-master
    let mut fx = Fx::new();
    fx.stop();
    let mut cfg = fx.config();
    cfg.master = Box::new(phrone_core::keys::testing::FixedMasterKey([MASTER ^ 1; 32]));
    let started = {
        let _spawn = common::spawn_guard();
        Daemon::start_unbound(cfg)
    };
    match started {
        Err(e @ StartError::WrongMaster) => {
            assert!(e.to_string().contains("wrong-master"), "{e}");
        }
        Err(e) => panic!("expected wrong-master, got {e:?}"),
        Ok(_) => panic!("a wrong master was accepted"),
    }
}

// ---------------------------------------------------------------- design §6

/// G `lib.rs:443, 448, 451` (and the `ConnSlot` drop timeout): exactly 64
/// open connections are served, the 65th gets `503 busy`, and closing one
/// makes room for a new one.
#[test]
fn sixty_four_connections_served_the_next_is_busy() {
    let fx = Fx::new();
    let max = phroned::limits::MAX_CONNECTIONS;
    assert_eq!(max, 64);
    let mut open = Vec::new();
    for i in 0..max {
        let mut c = fx.conn();
        c.s.set_read_timeout(Some(T)).expect("timeout");
        let r = c.get("/v0/health");
        assert_eq!(r.status, 200, "connection {} of {max}: {}", i + 1, r.text());
        open.push(c);
    }
    let mut extra = fx.conn();
    extra.s.set_read_timeout(Some(T)).expect("timeout");
    let r = extra.get("/v0/health");
    r.assert_problem(503, "busy");
    assert_eq!(status_line(&r), "HTTP/1.1 503 Service Unavailable");
    assert!(extra.closed_within(T), "busy connection is closed");
    hang_up(extra);
    assert_eq!(refused(&fx.health(), "busy"), 1);

    // Room again after one closes (its thread has ended: `close` joins it).
    hang_up(open.pop().expect("one"));
    let mut again = fx.conn();
    again.s.set_read_timeout(Some(T)).expect("timeout");
    let r = again.get("/v0/health");
    assert_eq!(r.status, 200, "after a close: {}", r.text());
    assert_eq!(refused(&fx.health(), "busy"), 1);
    hang_up(again);
    for c in open {
        hang_up(c);
    }
}

// ---------------------------------------------------------------- R4

/// G `lib.rs:509`, `http.rs:39`: `Connection: close` from the client: the
/// response says so and the daemon ends the connection right after it (well
/// before the 5 s idle close), on reads, writes and wrong-user connections.
#[test]
fn client_connection_close_ends_the_connection() {
    let fx = Fx::new();
    let close = [("Connection", "close".to_string())];
    let quick = Duration::from_millis(1500);

    let mut c = fx.conn();
    let r = c.send(&request("GET", "/v0/health", &close, None));
    assert_eq!(r.status, 200, "{}", r.text());
    assert_eq!(r.header("connection"), Some("close"));
    assert!(c.closed_within(quick), "not closed after GET");
    hang_up(c);

    let mut c = fx.conn();
    let body = turn_body("cc-1", "h", "s", "owner", "close me");
    let r = c.send(&post_turn(1, &body, &close));
    assert_eq!(r.status, 201, "{}", r.text());
    assert_eq!(r.header("connection"), Some("close"));
    assert!(c.closed_within(quick), "not closed after POST");
    hang_up(c);

    // A token list, any case.
    let mut c = fx.conn();
    let r = c.send(&request(
        "GET",
        "/v0/health",
        &[("Connection", "keep-alive, Close".to_string())],
        None,
    ));
    assert_eq!(r.status, 200, "{}", r.text());
    assert!(
        c.closed_within(quick),
        "not closed after `keep-alive, Close`"
    );
    hang_up(c);

    let mut c = fx.conn_as(Some(Peer {
        uid: own_uid().wrapping_add(1),
        pid: SHIM_PID,
    }));
    let r = c.send(&request("GET", "/v0/health", &close, None));
    r.assert_problem(403, "wrong-user");
    assert!(c.closed_within(quick), "wrong-user not closed");
    hang_up(c);

    // Without it the connection stays open for the next request.
    let mut c = fx.conn();
    assert_eq!(c.get("/v0/health").status, 200);
    assert_eq!(c.get("/v0/health").status, 200);
    hang_up(c);
}

/// G `lib.rs:552`. The served routes need method and path both. (The
/// `&&` → `||` mutant is equivalent: `classify` already sends any other
/// method or path to `not-in-subset` before this guard; see the report.)
#[test]
fn served_routes_need_method_and_path() {
    let fx = Fx::new();
    let mut s = detached(&fx);
    let r = send(&mut s, &request("POST", "/v0/health", &[], None));
    r.assert_problem(404, "not-in-subset");
    let r = send(&mut s, &request("GET", "/v0/turns", &[], None));
    r.assert_problem(404, "not-in-subset");
    let r = send(&mut s, &request("GET", "/v0/health", &[], None));
    assert_eq!(r.status, 200);
}

/// G `http.rs:181, 184, 199, 203`: each malformed part of a request head,
/// alone, gets `400 bad-request`.
#[test]
fn malformed_heads_are_bad_requests() {
    let fx = Fx::new();
    let cases: [(&str, &[u8]); 8] = [
        ("empty method", b" /v0/health HTTP/1.1\r\n\r\n"),
        ("lower-case method", b"get /v0/health HTTP/1.1\r\n\r\n"),
        ("mixed-case method", b"Get /v0/health HTTP/1.1\r\n\r\n"),
        ("target without /", b"GET v0/health HTTP/1.1\r\n\r\n"),
        ("control in target", b"GET /v0/h\x7fealth HTTP/1.1\r\n\r\n"),
        (
            "empty header name",
            b"GET /v0/health HTTP/1.1\r\n: x\r\n\r\n",
        ),
        (
            "space in header name",
            b"GET /v0/health HTTP/1.1\r\nBad Name: x\r\n\r\n",
        ),
        (
            "control in header value",
            b"GET /v0/health HTTP/1.1\r\nX-A: a\x01b\r\n\r\n",
        ),
    ];
    for (what, bytes) in cases {
        let mut s = detached(&fx);
        let r = send(&mut s, bytes);
        assert_eq!(r.status, 400, "{what}: {}", r.text());
        r.assert_problem(400, "bad-request");
    }
    // A tab inside a header value is allowed (RFC 9110 field-value).
    let mut s = detached(&fx);
    let r = send(&mut s, b"GET /v0/health HTTP/1.1\r\nX-A: a\tb\r\n\r\n");
    assert_eq!(r.status, 200, "tab in a header value: {}", r.text());
}

/// G `http.rs:252-263` (and the reason timeouts): each status the daemon
/// sends has its RFC 9110 reason phrase.
#[test]
fn status_lines_carry_the_reason_phrase() {
    let want = [
        (200, "OK"),
        (201, "Created"),
        (400, "Bad Request"),
        (403, "Forbidden"),
        (404, "Not Found"),
        (409, "Conflict"),
        (411, "Length Required"),
        (413, "Content Too Large"),
        (422, "Unprocessable Content"),
        (431, "Request Header Fields Too Large"),
        (500, "Internal Server Error"),
        (503, "Service Unavailable"),
    ];
    for (status, phrase) in want {
        let mut out = Vec::new();
        write_response(&mut out, status, "application/json", b"{}", false).expect("write");
        let text = String::from_utf8(out).expect("utf8");
        let line = text.split("\r\n").next().unwrap_or("");
        assert_eq!(line, format!("HTTP/1.1 {status} {phrase}"));
    }
    // And on the wire, for a few real responses.
    let fx = Fx::new();
    let mut s = detached(&fx);
    let r = send(&mut s, &request("GET", "/v0/health", &[], None));
    assert_eq!(status_line(&r), "HTTP/1.1 200 OK");
    let r = send(&mut s, &request("GET", "/v0/nothing", &[], None));
    assert_eq!(status_line(&r), "HTTP/1.1 404 Not Found");
    let r = send(
        &mut s,
        &request("POST", "/v0/events", &[], Some(&json!({}))),
    );
    assert_eq!(status_line(&r), "HTTP/1.1 403 Forbidden");
    let body = turn_body("rp-1", "h", "s", "owner", "x");
    let r = send(&mut s, &post_turn(9, &body, &[]));
    assert_eq!(status_line(&r), "HTTP/1.1 409 Conflict");
    let r = send(&mut s, &post_turn(1, &body, &[]));
    assert_eq!(status_line(&r), "HTTP/1.1 201 Created");
    let r = send(&mut s, &post_turn(2, &json!({"turn_id": "x"}), &[]));
    assert_eq!(status_line(&r), "HTTP/1.1 422 Unprocessable Content");
}

/// C `http.rs:100` (and `http.rs:98`, listed under E): the public `Reader`
/// reports a read timeout as `Idle`, any other read error as `Broken`, and
/// retries an interrupted read.
#[test]
fn reader_tells_idle_from_broken_and_retries_interrupted() {
    struct Fails(io::ErrorKind);
    impl Read for Fails {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::from(self.0))
        }
    }
    for k in [io::ErrorKind::WouldBlock, io::ErrorKind::TimedOut] {
        match Reader::new(Fails(k)).read_request() {
            Err(ReadError::Idle) => {}
            other => panic!("{k:?}: expected Idle, got {other:?}"),
        }
    }
    for k in [
        io::ErrorKind::ConnectionReset,
        io::ErrorKind::BrokenPipe,
        io::ErrorKind::Other,
    ] {
        match Reader::new(Fails(k)).read_request() {
            Err(ReadError::Broken(_)) => {}
            other => panic!("{k:?}: expected Broken, got {other:?}"),
        }
    }

    struct InterruptedOnce {
        interrupted: bool,
        data: io::Cursor<&'static [u8]>,
    }
    impl Read for InterruptedOnce {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if !self.interrupted {
                self.interrupted = true;
                return Err(io::Error::from(io::ErrorKind::Interrupted));
            }
            self.data.read(buf)
        }
    }
    let r = Reader::new(InterruptedOnce {
        interrupted: false,
        data: io::Cursor::new(b"GET /v0/health HTTP/1.1\r\n\r\n"),
    })
    .read_request()
    .unwrap_or_else(|e| panic!("an interrupted read is retried: {e:?}"));
    assert_eq!((r.method.as_str(), r.path()), ("GET", "/v0/health"));
}

/// G `lib.rs:418, 425, 428` (part 1): after a `413` refused before the
/// body, a client still writing a body of 1.5 × MAX_BODY can finish it: the
/// daemon reads and drops it, then ends the stream; no broken pipe.
#[test]
fn refused_client_can_finish_writing_its_body() {
    let fx = Fx::new();
    let mut s = detached(&fx);
    let len = MAX_BODY * 3 / 2;
    let head = format!("POST /v0/turns HTTP/1.1\r\nHost: phrone\r\nContent-Length: {len}\r\n\r\n");
    s.write_all(head.as_bytes()).expect("head");
    let mut w = s.try_clone().expect("clone");
    let writer = std::thread::spawn(move || {
        let chunk = vec![b'x'; 64 * 1024];
        let mut sent = 0;
        while sent < len {
            let n = chunk.len().min(len - sent);
            if let Err(e) = w.write_all(&chunk[..n]) {
                return Err((sent, e));
            }
            sent += n;
        }
        let _ = w.shutdown(std::net::Shutdown::Write);
        Ok(sent)
    });
    let r = read_response(&mut s).expect("response");
    r.assert_problem(413, "body-too-large");
    match writer.join().expect("writer thread") {
        Ok(n) => assert_eq!(n, len),
        Err((sent, e)) => panic!("cut off after {sent} of {len} bytes: {e}"),
    }
    let mut rest = Vec::new();
    s.read_to_end(&mut rest)
        .expect("end of stream, not an error");
    assert!(rest.is_empty(), "nothing after the response");
}

/// G `lib.rs:418, 425, 428` (part 2): the linger is bounded by bytes too: a
/// client that keeps writing far past 2 × MAX_BODY is cut off (a broken
/// pipe), and only after the daemon has read at least 2 × MAX_BODY.
///
/// D1f (owner OK 2026-12-02): on macOS the cut-off write sometimes fails
/// with ENOTCONN instead of EPIPE, depending on whether it lands between the
/// daemon's `shutdown(Write)` and its close (7 of 20 runs alone). Both mean
/// the daemon cut the client off; the byte bound below is the real check.
#[test]
fn refused_client_writing_without_end_is_cut_off() {
    let fx = Fx::new();
    let mut s = detached(&fx);
    let len = MAX_BODY * 8;
    let head = format!("POST /v0/turns HTTP/1.1\r\nHost: phrone\r\nContent-Length: {len}\r\n\r\n");
    s.write_all(head.as_bytes()).expect("head");
    let mut w = s.try_clone().expect("clone");
    let writer = std::thread::spawn(move || {
        let chunk = vec![b'x'; 64 * 1024];
        let mut sent = 0;
        while sent < len {
            if let Err(e) = w.write_all(&chunk) {
                return Err((sent, e));
            }
            sent += chunk.len();
        }
        Ok(sent)
    });
    let r = read_response(&mut s).expect("response");
    r.assert_problem(413, "body-too-large");
    match writer.join().expect("writer thread") {
        Ok(n) => panic!("all {n} bytes were taken; the linger has no byte bound"),
        Err((sent, e)) => {
            assert!(
                matches!(
                    e.kind(),
                    io::ErrorKind::BrokenPipe
                        | io::ErrorKind::ConnectionReset
                        | io::ErrorKind::NotConnected
                ),
                "expected a cut-off error after the bound, got {e:?} after {sent} bytes"
            );
            assert!(
                sent >= 2 * MAX_BODY - 64 * 1024,
                "cut off after only {sent} bytes"
            );
        }
    }
}

// ---------------------------------------------------------------- api-v0 §4.10

/// G `lib.rs:670, 797`: `occurred_at` accepted in each RFC 3339 form,
/// refused when a field of the offset is out of range or extra text follows.
#[test]
fn occurred_at_rfc3339_accepted_and_refused() {
    let fx = Fx::new();
    let mut s = detached(&fx);
    let mut seq = 1;
    let mut n = 0;
    let mut post = |s: &mut UnixStream, at: &str| {
        n += 1;
        let mut body = turn_body(&format!("oa-{n}"), "h", "s", "agent", "t");
        body["occurred_at"] = json!(at);
        let r = send(s, &post_turn(seq, &body, &[]));
        if r.status == 201 {
            seq += 1;
        }
        r
    };
    for ok in [
        "2026-11-23T10:15:30Z",
        "2026-11-23T10:15:30.5Z",
        "2026-11-23t10:15:30z",
        "2026-11-23T10:15:30+01:00",
        "2026-11-23T10:15:30.123-08:30",
        "2026-11-23T23:59:60+23:59",
    ] {
        let r = post(&mut s, ok);
        assert_eq!(r.status, 201, "{ok}: {}", r.text());
    }
    for bad in [
        "2026-11-23T10:15:30+24:00",
        "2026-11-23T10:15:30+01:60",
        "2026-11-23T10:15:30+01-00",
        "2026-11-23T10:15:30+01:00x",
        "2026-11-23T10:15:30+01:00:00",
        "2026-11-23T10:15:30+1:00",
        "2026-11-23T10:15:30",
        "2026-11-23",
        "yesterday",
    ] {
        let r = post(&mut s, bad);
        assert_eq!(r.status, 422, "{bad}: {}", r.text());
        r.assert_problem(422, "invalid-field");
    }
    let mut body = turn_body("oa-num", "h", "s", "agent", "t");
    body["occurred_at"] = json!(20261123);
    send(&mut s, &post_turn(seq, &body, &[])).assert_problem(422, "invalid-field");
}

// ---------------------------------------------------------------- R19

fn health_over_socket(fx: &Fx) -> Value {
    let mut s = detached(fx);
    let r = send(&mut s, &request("GET", "/v0/health", &[], None));
    assert_eq!(r.status, 200, "{}", r.text());
    assert_eq!(
        r.header("content-type").unwrap_or(""),
        "application/json",
        "health content type"
    );
    r.json()
}

/// G `lib.rs:805`: the health report over the socket carries the R19
/// fields with the daemon's counts.
#[test]
fn health_json_over_the_socket() {
    let fx = Fx::new();
    let mut s = detached(&fx);
    for (seq, (id, role)) in [("hj-1", "owner"), ("hj-2", "agent"), ("hj-3", "agent")]
        .into_iter()
        .enumerate()
    {
        let r = send(
            &mut s,
            &post_turn(seq as u64 + 1, &turn_body(id, "h", "s", role, "x"), &[]),
        );
        assert_eq!(r.status, 201, "{}", r.text());
    }
    send(
        &mut s,
        &post_turn(9, &turn_body("hj-4", "h", "s", "agent", "x"), &[]),
    )
    .assert_problem(409, "bad-sequence");
    let h = health_over_socket(&fx);
    assert_eq!(h["version"], json!(env!("CARGO_PKG_VERSION")));
    assert!(h["started_at"].as_str().is_some_and(|t| !t.is_empty()));
    assert_eq!(
        h["turns"],
        json!({"human_observed": 1, "unverified": 0, "over_cap": 0, "agent": 2})
    );
    assert_eq!(h["refused"]["bad-sequence"], json!(1));
    assert_eq!(h["lost_turns"], json!(0));
    // `/work/p1` is not registered: every stored turn counts.
    assert_eq!(h["unregistered_project_turns"], json!(3));
    assert_eq!(h["sessions_at_cap"], json!([]));
    let stores = h["stores"].as_array().expect("stores");
    let turns = stores
        .iter()
        .find(|s| s["path"].as_str().is_some_and(|p| p.ends_with("turns.db")))
        .unwrap_or_else(|| panic!("no turns.db in {stores:?}"));
    assert_eq!(turns["open"], json!(true));
    assert_eq!(turns["count"], json!(3));
    assert!(
        turns["store_id"]
            .as_str()
            .is_some_and(|i| i.starts_with("st_"))
    );
    assert_eq!(turns["check"]["class"], json!("ok"));
}

/// C `lib.rs:754`: errors in the health report are cut to 200 characters
/// (a prefix of the full message), and a closed store's error is there.
#[test]
fn health_errors_are_cut_short_but_present() {
    // A registry error far over 200 characters.
    let mut fx = Fx::bare();
    let key = "k".repeat(400);
    std::fs::write(
        fx.home.join("projects.toml"),
        format!("[[store]]\n{key} = 1\n"),
    )
    .expect("projects.toml");
    fx.start();
    let full = fx.health().registry_error.expect("registry error");
    assert!(full.chars().count() > 200, "full message: {full:?}");
    let h = health_over_socket(&fx);
    let cut = h["registry_error"].as_str().expect("registry_error string");
    assert_eq!(cut.chars().count(), 200, "{cut:?}");
    assert!(full.starts_with(cut), "not a prefix: {cut:?}");
    assert!(cut.starts_with("registry-unreadable"), "{cut:?}");
    drop(fx);

    // A registered store that is not a Phrone store: closed, with its error.
    let mut fx = Fx::bare();
    let db = project_db(&fx, "p", 1);
    std::fs::write(&db, vec![b'z'; 300]).expect("overwrite");
    fx.start();
    let h = health_over_socket(&fx);
    let stores = h["stores"].as_array().expect("stores");
    let want = Path::new("p").join(".phrone").join("phrone.db");
    let s = stores
        .iter()
        .find(|s| {
            s["path"]
                .as_str()
                .is_some_and(|p| Path::new(p).ends_with(&want))
        })
        .unwrap_or_else(|| panic!("no project store in {stores:?}"));
    assert_eq!(s["open"], json!(false));
    let err = s["error"].as_str().expect("error string");
    assert!(err.contains("not a Phrone store"), "{err:?}");
    assert!(err.chars().count() <= 200, "{err:?}");
}

// ---------------------------------------------------------------- the binary

fn phroned(args: &[&str]) -> std::process::Output {
    let tmp = tempfile::tempdir().expect("temp dir");
    let _spawn = common::spawn_guard();
    Command::new(env!("CARGO_BIN_EXE_phroned"))
        .args(args)
        .env("PHRONE_HOME", tmp.path().join("never-used"))
        .output()
        .expect("run phroned")
}

fn usage_error(args: &[&str]) {
    let o = phroned(args);
    assert_eq!(o.status.code(), Some(2), "{args:?}: {o:?}");
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(err.contains("usage: phroned"), "{args:?}: stderr {err:?}");
    assert!(o.stdout.is_empty(), "{args:?}: stdout {:?}", o.stdout);
}

fn help_ok(args: &[&str]) {
    let o = phroned(args);
    assert_eq!(o.status.code(), Some(0), "{args:?}: {o:?}");
    let out = String::from_utf8_lossy(&o.stdout);
    assert!(out.contains("usage: phroned"), "{args:?}: stdout {out:?}");
}

/// G `main.rs` (arguments that exit before the keystore or the socket).
#[test]
fn binary_arguments() {
    help_ok(&["--help"]);
    help_ok(&["-h"]);
    help_ok(&["--home", "/nowhere/phrone", "--help"]);
    help_ok(&["--keystore-account", "throwaway", "--help"]);
    usage_error(&["--bogus"]);
    usage_error(&["--home"]);
    usage_error(&["--keystore-account"]);
    usage_error(&["--keystore-account", "", "--help"]);
}

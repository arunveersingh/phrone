//! specs/D2 design §6 "Limits set by the implementer": the limits stated at
//! the mutation triage, held here so a mutant that moves one is caught.
//! Home resolution (R1), the shim reading the daemon's answer (R5, api-v0
//! §4.10), and the binary's usage line naming the reason (R2).
//!
//! Written by the test author from the spec only. `deliver` runs over an
//! in-memory stream whose reads are scripted; no socket, no network.

use std::collections::VecDeque;
use std::io::{self, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use phrone_cli::{Delivery, deliver, parse_args};
use serde_json::json;

// ---------------------------------------------------------------- helpers

fn sv(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

const BASE: [&str; 8] = [
    "turn",
    "--in",
    "--host",
    "cc",
    "--session",
    "s1",
    "--project",
    "/p",
];

/// One scripted read result.
enum Ev {
    Data(Vec<u8>),
    Err(ErrorKind),
}

/// Where the mock's bytes come from.
enum Source {
    /// Scripted events; when they run out, every read is `Ok(0)`.
    Script(VecDeque<Ev>),
    /// A status line, then `a` bytes forever (never a blank line), handed
    /// out `chunk` bytes per read, up to `limit` bytes, then `Ok(0)`.
    Endless {
        prefix: Vec<u8>,
        chunk: usize,
        limit: usize,
    },
}

/// A stream for `deliver`: reads scripted, writes swallowed.
struct Mock {
    src: Source,
    /// Bytes handed out by `read` so far.
    served: usize,
    /// Calls to `read`.
    reads: usize,
}

impl Mock {
    fn script(evs: Vec<Ev>) -> Mock {
        Mock {
            src: Source::Script(evs.into()),
            served: 0,
            reads: 0,
        }
    }

    /// `bytes` served in reads of at most `chunk` bytes.
    fn chunked(bytes: &[u8], chunk: usize) -> Mock {
        Mock::script(bytes.chunks(chunk).map(|c| Ev::Data(c.to_vec())).collect())
    }
}

impl Read for Mock {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.reads += 1;
        assert!(
            self.reads < 1_000_000,
            "deliver keeps reading a stream that answers Ok(0)"
        );
        if buf.is_empty() {
            return Ok(0);
        }
        match &mut self.src {
            Source::Script(q) => match q.pop_front() {
                None => Ok(0),
                Some(Ev::Err(k)) => Err(io::Error::from(k)),
                Some(Ev::Data(mut d)) => {
                    let n = d.len().min(buf.len());
                    buf[..n].copy_from_slice(&d[..n]);
                    if n < d.len() {
                        q.push_front(Ev::Data(d.split_off(n)));
                    }
                    self.served += n;
                    Ok(n)
                }
            },
            Source::Endless {
                prefix,
                chunk,
                limit,
            } => {
                let left = limit.saturating_sub(self.served);
                let n = (*chunk).min(buf.len()).min(left);
                for (i, b) in buf[..n].iter_mut().enumerate() {
                    let at = self.served + i;
                    *b = prefix.get(at).copied().unwrap_or(b'a');
                }
                self.served += n;
                Ok(n)
            }
        }
    }
}

impl Write for Mock {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

const BODY: &[u8] = br#"{"turn_id":"0123456789abcdef0123456789abcdef"}"#;

fn kind(d: &Delivery) -> &'static str {
    match d {
        Delivery::Stored => "stored",
        Delivery::Refused(_) => "refused",
        Delivery::Unreachable(_) => "unreachable",
    }
}

fn run(m: &mut Mock) -> Delivery {
    deliver(m, BODY)
}

/// A JSON object of exactly `len` bytes: `{"p":"aaa…"}`.
fn json_of_len(len: usize) -> Vec<u8> {
    assert!(len >= 8);
    let mut b = br#"{"p":""#.to_vec();
    b.resize(len - 2, b'a');
    b.extend_from_slice(br#""}"#);
    assert_eq!(b.len(), len);
    assert!(serde_json::from_slice::<serde_json::Value>(&b).is_ok());
    b
}

/// A head (status line, headers, blank line) and a body, apart.
fn head(status_line: &str, extra: &[String], content_type: &str, len: usize) -> Vec<u8> {
    let mut h = format!("{status_line}\r\nContent-Type: {content_type}\r\n");
    for e in extra {
        h.push_str(e);
        h.push_str("\r\n");
    }
    h.push_str(&format!(
        "Content-Length: {len}\r\nConnection: close\r\n\r\n"
    ));
    h.into_bytes()
}

fn created(body: &[u8]) -> Vec<u8> {
    let mut out = head("HTTP/1.1 201 Created", &[], "application/json", body.len());
    out.extend_from_slice(body);
    out
}

/// The daemon's problem body (api-v0 §4.10), as the existing fake servers write it.
fn problem_body(status: u16, kind: &str) -> Vec<u8> {
    serde_json::to_vec(&json!({"type": kind, "title": kind, "status": status})).expect("json")
}

// ---------------------------------------------------------------- home (§6 "Home")

/// §6 "Home": `PHRONE_HOME` set but empty counts as unset.
#[test]
fn parse_args_empty_phrone_home_falls_back_to_home() {
    let a = parse_args(&sv(&BASE), Some(""), Some("/h")).expect("HOME is used");
    assert_eq!(a.home, PathBuf::from("/h/.phrone"));
}

/// §6 "Home": `HOME` empty counts as unset (then no home: usage).
#[test]
fn parse_args_empty_home_with_no_phrone_home_is_usage() {
    for ph in [None, Some("")] {
        let r = parse_args(&sv(&BASE), ph, Some(""));
        match r {
            Err(e) => assert!(!e.is_empty(), "PHRONE_HOME {ph:?}: empty usage message"),
            Ok(a) => panic!(
                "PHRONE_HOME {ph:?}, HOME \"\": accepted with home {}",
                a.home.display()
            ),
        }
    }
}

// ---------------------------------------------------------------- deliver: the head

/// §6: "the head may arrive in any number of reads" — 8 KiB of extra headers
/// (under the 16 KiB head limit) served 100 bytes per read.
#[test]
fn deliver_reads_an_8kib_head_served_100_bytes_at_a_time() {
    let extra: Vec<String> = (0..128)
        .map(|i| format!("X-Pad-{i:03}: {}", "h".repeat(52)))
        .collect();
    let body = br#"{"event_id":"evt_1"}"#;
    let mut answer = head(
        "HTTP/1.1 201 Created",
        &extra,
        "application/json",
        body.len(),
    );
    let head_len = answer.len();
    assert!(
        (8 * 1024..16 * 1024).contains(&head_len),
        "head of {head_len} bytes"
    );
    answer.extend_from_slice(body);
    let mut m = Mock::chunked(&answer, 100);
    let d = run(&mut m);
    assert_eq!(kind(&d), "stored", "{d:?}");
}

/// §6: "the shim stops and treats the daemon as unreachable once more than
/// 16 KiB arrive without [the blank line]" — it does not read on.
#[test]
fn deliver_stops_early_on_an_endless_head() {
    let mut m = Mock {
        src: Source::Endless {
            prefix: b"HTTP/1.1 201 Created\r\nX-Pad: ".to_vec(),
            chunk: 1000,
            limit: 4 * 1024 * 1024,
        },
        served: 0,
        reads: 0,
    };
    let d = run(&mut m);
    assert_eq!(kind(&d), "unreachable", "{d:?}");
    assert!(
        m.served <= 64 * 1024,
        "the shim read {} bytes of a head that never ends (limit is 16 KiB)",
        m.served
    );
    assert!(
        m.served > 16 * 1024,
        "the shim gave up after {} bytes, before the 16 KiB limit",
        m.served
    );
}

/// §6: "a read interrupted by a signal (`Interrupted`) is retried, not an
/// error" — before any answer byte.
#[test]
fn deliver_retries_an_interrupted_read_before_the_answer() {
    let mut m = Mock::script(vec![
        Ev::Err(ErrorKind::Interrupted),
        Ev::Data(created(br#"{"event_id":"evt_1"}"#)),
    ]);
    let d = run(&mut m);
    assert_eq!(kind(&d), "stored", "{d:?}");
}

/// A full 201 answer split at `at`, with an `Err(err)` read between the parts.
fn split_with(answer: &[u8], at: usize, err: ErrorKind) -> Mock {
    Mock::script(vec![
        Ev::Data(answer[..at].to_vec()),
        Ev::Err(err),
        Ev::Data(answer[at..].to_vec()),
    ])
}

/// §6: only an `Interrupted` read is retried; any other read error is an
/// I/O error, so the daemon is unreachable (R5) — even when the rest of the
/// answer would follow. Here the error comes inside the body.
#[test]
fn deliver_a_read_error_other_than_interrupted_in_the_body_is_unreachable() {
    let body = json_of_len(64);
    let answer = created(&body);
    let head_len = answer.len() - body.len();
    let at = head_len + body.len() / 2;

    let mut m = split_with(&answer, at, ErrorKind::ConnectionReset);
    let d = run(&mut m);
    assert_eq!(
        kind(&d),
        "unreachable",
        "ConnectionReset in the body: {d:?}"
    );

    // Control: the same split with `Interrupted` is retried and stored.
    let mut m = split_with(&answer, at, ErrorKind::Interrupted);
    let d = run(&mut m);
    assert_eq!(kind(&d), "stored", "Interrupted in the body: {d:?}");
}

/// §6: as above, with the error inside the head.
#[test]
fn deliver_a_read_error_other_than_interrupted_in_the_head_is_unreachable() {
    let answer = created(br#"{"event_id":"evt_1"}"#);
    // Mid-way through the status line and headers, before the blank line.
    let at = 30;
    assert!(!answer[..at].windows(4).any(|w| w == b"\r\n\r\n"));

    let mut m = split_with(&answer, at, ErrorKind::ConnectionReset);
    let d = run(&mut m);
    assert_eq!(
        kind(&d),
        "unreachable",
        "ConnectionReset in the head: {d:?}"
    );

    // Control: the same split with `Interrupted` is retried and stored.
    let mut m = split_with(&answer, at, ErrorKind::Interrupted);
    let d = run(&mut m);
    assert_eq!(kind(&d), "stored", "Interrupted in the head: {d:?}");
}

/// §6: "the body may arrive in later reads than the head", and an
/// `Interrupted` between them is retried: a 409 `duplicate-turn` is Stored
/// (R5) only if its body is read.
#[test]
fn deliver_reads_a_409_body_after_the_head_and_an_interrupted_read() {
    let body = problem_body(409, "duplicate-turn");
    let h = head(
        "HTTP/1.1 409 Conflict",
        &[],
        "application/problem+json",
        body.len(),
    );

    let mut m = Mock::script(vec![
        Ev::Data(h.clone()),
        Ev::Err(ErrorKind::Interrupted),
        Ev::Data(body.clone()),
    ]);
    let d = run(&mut m);
    assert_eq!(kind(&d), "stored", "head, Interrupted, body: {d:?}");

    let mut m = Mock::script(vec![Ev::Data(h), Ev::Data(body)]);
    let d = run(&mut m);
    assert_eq!(kind(&d), "stored", "head, then body in a later read: {d:?}");
}

/// §6: "the status line must start `HTTP/1.` and have a three-digit code,
/// else unreachable".
#[test]
fn deliver_refuses_a_status_line_not_http1_or_not_three_digits() {
    let body = br#"{"event_id":"evt_1"}"#;
    for line in ["XTTP/1.1 201 Created", "HTTP/1.1 2010 Created"] {
        let mut a = head(line, &[], "application/json", body.len());
        a.extend_from_slice(body);
        let mut m = Mock::chunked(&a, 4096);
        let d = run(&mut m);
        assert_eq!(kind(&d), "unreachable", "{line:?}: {d:?}");
    }
    // Control: the same answer with a good status line is stored.
    let mut m = Mock::chunked(&created(body), 4096);
    assert_eq!(kind(&run(&mut m)), "stored");
}

/// §6: "two `Content-Length` headers with different values → unreachable
/// (equal values are fine)".
#[test]
fn deliver_two_content_lengths_differing_is_unreachable_equal_is_fine() {
    let body = br#"{"event_id":"evt_1"}"#;
    let n = body.len();

    let mut a = head(
        "HTTP/1.1 201 Created",
        &[format!("Content-Length: {}", n + 5)],
        "application/json",
        n,
    );
    a.extend_from_slice(body);
    a.extend_from_slice(b"zzzzz");
    let mut m = Mock::chunked(&a, 4096);
    let d = run(&mut m);
    assert_eq!(kind(&d), "unreachable", "different values: {d:?}");

    let mut a = head(
        "HTTP/1.1 201 Created",
        &[format!("Content-Length: {n}")],
        "application/json",
        n,
    );
    a.extend_from_slice(body);
    let mut m = Mock::chunked(&a, 4096);
    let d = run(&mut m);
    assert_eq!(kind(&d), "stored", "equal values: {d:?}");
}

// ---------------------------------------------------------------- deliver: the body

/// §6: "the body is at most 64 KiB (`Content-Length` larger → unreachable)".
#[test]
fn deliver_takes_a_body_of_exactly_64_kib_and_not_one_byte_more() {
    for (len, want) in [
        (10 * 1024, "stored"),
        (64 * 1024, "stored"),
        (64 * 1024 + 1, "unreachable"),
    ] {
        let body = json_of_len(len);
        let mut m = Mock::chunked(&created(&body), 4096);
        let d = run(&mut m);
        assert_eq!(kind(&d), want, "body of {len} bytes: {d:?}");
    }
}

// ---------------------------------------------------------------- binary: usage (R2)

/// R2: a wrong command line is one stderr line, starting `phrone:`, that
/// names the reason; exit 0, nothing on stdout.
#[test]
fn an_unknown_flag_is_one_stderr_line_naming_it() {
    let home = tempfile::Builder::new()
        .prefix("phl-")
        .tempdir()
        .expect("temp dir");
    let mut args = sv(&BASE);
    args.extend([
        "--home".to_string(),
        home.path().to_string_lossy().into_owned(),
        "--bogus-flag".to_string(),
    ]);
    let out = Command::new(env!("CARGO_BIN_EXE_phrone"))
        .args(&args)
        .env_remove("PHRONE_HOME")
        .env("HOME", home.path())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .expect("run phrone");
    assert_eq!(out.status.code(), Some(0), "exit status {:?}", out.status);
    assert!(
        out.stdout.is_empty(),
        "stdout {:?}",
        String::from_utf8_lossy(&out.stdout)
    );
    let err = String::from_utf8(out.stderr).expect("stderr is UTF-8");
    let lines: Vec<&str> = err.lines().collect();
    assert_eq!(lines.len(), 1, "exactly one stderr line: {err:?}");
    assert!(lines[0].starts_with("phrone:"), "{err:?}");
    assert!(
        lines[0].contains("bogus-flag"),
        "the line names it: {err:?}"
    );
}

// ---------------------------------------------------------------- binary: stdin bound (054 §2)

const STDIN_TEXT: &str = "phrone-054-distinctive-words-never-in-a-mark";

/// Every regular file under `root`, recursively (symlinks not followed).
fn files_under(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in rd {
            let p = e.expect("entry").path();
            let md = std::fs::symlink_metadata(&p).expect("stat");
            if md.is_dir() {
                stack.push(p);
            } else if md.is_file() {
                out.push(p);
            }
        }
    }
    out
}

/// Final entries directly in `<home>/spool`.
fn spool_entries(home: &Path) -> Vec<PathBuf> {
    files_under(&home.join("spool"))
        .into_iter()
        .filter(|p| {
            p.parent() == Some(home.join("spool").as_path())
                && p.file_name()
                    .map(|n| {
                        let n = n.to_string_lossy();
                        n.ends_with(".json") && !n.starts_with('.')
                    })
                    .unwrap_or(false)
        })
        .collect()
}

struct StdinRun {
    out: std::process::Output,
    /// From spawn to exit.
    took: Duration,
}

/// Run `phrone turn --in` with no daemon under `home`, write `STDIN_TEXT`,
/// then close stdin at once (`hold` None) or hold it open for `hold`.
/// One `run_stdin` at a time. On macOS a pipe is made close-on-exec only
/// after it is created, so a child spawned by one test at that moment can
/// inherit another test's stdin pipe and hold it open (up to the 1 s bound
/// of the held-open test), delaying that test's end of stdin. Seen once in
/// D3's CI: the control run took 1.017 s.
static SPAWN: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn run_stdin(home: &Path, hold: Option<Duration>) -> StdinRun {
    let _one = SPAWN.lock().unwrap_or_else(|e| e.into_inner());
    let mut args = sv(&BASE);
    args.extend(["--home".to_string(), home.to_string_lossy().into_owned()]);
    let started = Instant::now();
    let mut child = Command::new(env!("CARGO_BIN_EXE_phrone"))
        .args(&args)
        .env_remove("PHRONE_HOME")
        .env("HOME", home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn phrone");
    let mut sin = child.stdin.take().expect("stdin");
    let writer = std::thread::spawn(move || {
        // The shim may have exited already: a broken pipe is fine.
        let _ = sin.write_all(STDIN_TEXT.as_bytes());
        let _ = sin.flush();
        if let Some(h) = hold {
            std::thread::sleep(h);
        }
        drop(sin);
    });
    let out = child.wait_with_output().expect("wait");
    let took = started.elapsed();
    writer.join().expect("writer");
    StdinRun { out, took }
}

/// Decision 054 §2, R7, R2: stdin not ended within 1 s of start → lost as
/// `stdin-timeout`: exit 0 well before the host closes stdin, nothing on
/// stdout, one stderr line, one loss mark without the text, no entry.
#[test]
fn stdin_held_open_is_lost_as_stdin_timeout_within_the_bound() {
    let home = tempfile::Builder::new()
        .prefix("phst-")
        .tempdir()
        .expect("temp dir");
    let r = run_stdin(home.path(), Some(Duration::from_secs(5)));
    assert!(
        r.took <= Duration::from_millis(2500),
        "the shim exited {:?} after spawn; stdin was held open for 5 s",
        r.took
    );
    assert_eq!(r.out.status.code(), Some(0), "{:?}", r.out.status);
    assert!(
        r.out.stdout.is_empty(),
        "stdout {:?}",
        String::from_utf8_lossy(&r.out.stdout)
    );
    let err = String::from_utf8(r.out.stderr.clone()).expect("stderr is UTF-8");
    let lines: Vec<&str> = err.lines().collect();
    assert_eq!(lines.len(), 1, "exactly one stderr line: {err:?}");
    assert!(lines[0].starts_with("phrone:"), "{err:?}");
    assert!(lines[0].contains("stdin-timeout"), "{err:?}");

    let lost = home.path().join("spool").join("lost");
    let marks = files_under(&lost);
    assert_eq!(marks.len(), 1, "one loss mark: {marks:?}");
    let v: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&marks[0]).expect("read mark")).expect("JSON");
    assert_eq!(v["reason"], json!("stdin-timeout"), "{v}");
    assert_eq!(v["host"], json!("cc"), "{v}");
    assert_eq!(v["session_id"], json!("s1"), "{v}");
    assert_eq!(v["project"], json!("/p"), "{v}");
    assert_eq!(v["role"], json!("owner"), "{v}");
    assert!(v.get("text").is_none(), "{v}");

    assert!(
        spool_entries(home.path()).is_empty(),
        "{:?}",
        spool_entries(home.path())
    );
    for f in files_under(home.path()) {
        let b = std::fs::read(&f).expect("read");
        assert!(
            !String::from_utf8_lossy(&b).contains(STDIN_TEXT),
            "the text is in {}",
            f.display()
        );
    }
}

/// Control for the test above: the same run with stdin closed right after
/// the write is spooled (no daemon), silently, within the usual time.
#[test]
fn stdin_closed_after_the_write_is_spooled_quietly() {
    let home = tempfile::Builder::new()
        .prefix("phsc-")
        .tempdir()
        .expect("temp dir");
    let r = run_stdin(home.path(), None);
    assert!(
        r.took < Duration::from_secs(1),
        "took {:?}, under the 1 s stdin bound",
        r.took
    );
    assert_eq!(r.out.status.code(), Some(0), "{:?}", r.out.status);
    assert!(r.out.stdout.is_empty());
    assert!(
        r.out.stderr.is_empty(),
        "stderr {:?}",
        String::from_utf8_lossy(&r.out.stderr)
    );
    let entries = spool_entries(home.path());
    assert_eq!(entries.len(), 1, "{entries:?}");
    let v: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&entries[0]).expect("read")).expect("JSON");
    assert_eq!(v["text"], json!(STDIN_TEXT));
    assert!(files_under(&home.path().join("spool").join("lost")).is_empty());
}

//! The `phrone turn` hook shim (specs/D2 design §1.2; R1–R8; decisions 033,
//! 034 §3, 040, 053).
//!
//! A hook runs `phrone turn (--in|--out) --host <h> --session <s> --project
//! <p>` with the turn's text on stdin. The shim sends the turn to `phroned`
//! once, within `DEADLINE`; when the daemon cannot take it, the turn goes to
//! the spool, which the daemon replays. A turn is lost only in the cases of
//! R7, and then never silently: one stderr line and a loss mark.
#![forbid(unsafe_code)]

pub mod anchor;
pub mod decisions;
pub mod extract;
pub mod fixtures;
pub mod hook;
pub mod hooks;
pub mod review;

use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use phrone_core::spool::{self, MAX_BODY, SpoolTurn};
use phrone_core::turnlog::Role;

pub struct TurnArgs {
    pub role: Role,
    pub host: String,
    pub session_id: String,
    pub project: String,
    pub home: PathBuf,
}

/// The one-line usage text.
pub const USAGE: &str =
    "phrone turn (--in | --out) --host <h> --session <s> --project <p> [--home <dir>]";

/// R1: args after the program name (["turn", "--in", "--host", ...]);
/// home from --home, else env PHRONE_HOME, else HOME/.phrone. Err: usage.
pub fn parse_args(
    args: &[String],
    phrone_home: Option<&str>,
    home: Option<&str>,
) -> Result<TurnArgs, String> {
    let Some((cmd, rest)) = args.split_first() else {
        return Err("no command".into());
    };
    if cmd != "turn" {
        return Err(format!("unknown command {cmd:?}"));
    }
    let mut role: Option<Role> = None;
    let mut host: Option<String> = None;
    let mut session: Option<String> = None;
    let mut project: Option<String> = None;
    let mut home_flag: Option<String> = None;
    let mut it = rest.iter();
    while let Some(a) = it.next() {
        let slot = match a.as_str() {
            "--in" | "--out" => {
                if role.is_some() {
                    return Err("give exactly one of --in and --out".into());
                }
                role = Some(if a == "--in" {
                    Role::Owner
                } else {
                    Role::Agent
                });
                continue;
            }
            "--host" => &mut host,
            "--session" => &mut session,
            "--project" => &mut project,
            "--home" => &mut home_flag,
            other if other.starts_with("--") => return Err(format!("unknown flag {other:?}")),
            other => return Err(format!("unexpected word {other:?}")),
        };
        if slot.is_some() {
            return Err(format!("{a} given twice"));
        }
        let v = it.next().ok_or_else(|| format!("{a} needs a value"))?;
        *slot = Some(v.clone());
    }
    let role = role.ok_or("give one of --in and --out")?;
    let host = host.ok_or("--host is required")?;
    let session_id = session.ok_or("--session is required")?;
    let project = project.ok_or("--project is required")?;
    let home = find_home(home_flag, phrone_home, home)?;
    Ok(TurnArgs {
        role,
        host,
        session_id,
        project,
        home,
    })
}

/// D2 R1: home from `--home`, else `PHRONE_HOME`, else `HOME/.phrone`.
pub fn find_home(
    flag: Option<String>,
    phrone_home: Option<&str>,
    home: Option<&str>,
) -> Result<PathBuf, String> {
    match (flag, phrone_home, home) {
        (Some(h), _, _) => Ok(PathBuf::from(h)),
        (None, Some(p), _) if !p.is_empty() => Ok(PathBuf::from(p)),
        (None, _, Some(h)) if !h.is_empty() => Ok(Path::new(h).join(".phrone")),
        _ => Err("no home: give --home, or set PHRONE_HOME or HOME".into()),
    }
}

#[derive(Debug)]
pub enum Delivery {
    Stored,
    Refused(String /* problem type, e.g. "invalid-field" */),
    Unreachable(String),
}

/// Longest answer head the shim reads.
const MAX_HEAD: usize = 16 * 1024;
/// Longest answer body the shim reads.
const MAX_ANSWER: usize = 64 * 1024;

/// R5 over any stream: one POST /v0/turns, Phrone-Seq 1, read one answer.
/// 201 or 409 duplicate-turn -> Stored; other 4xx -> Refused(type); 5xx,
/// broken or unreadable answer, I/O error or timeout -> Unreachable.
pub fn deliver<S: Read + Write>(stream: &mut S, body: &[u8]) -> Delivery {
    let head = format!(
        "POST /v0/turns HTTP/1.1\r\nHost: phroned\r\nContent-Type: application/json\r\nContent-Length: {}\r\nPhrone-Seq: 1\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let mut req = head.into_bytes();
    req.extend_from_slice(body);
    if let Err(e) = stream.write_all(&req).and_then(|()| stream.flush()) {
        return Delivery::Unreachable(format!("send: {}", kind(&e)));
    }
    let (status, ptype) = match read_answer(stream) {
        Ok(a) => a,
        Err(why) => return Delivery::Unreachable(why),
    };
    match status {
        201 => Delivery::Stored,
        409 if ptype.as_deref() == Some("duplicate-turn") => Delivery::Stored,
        400..=499 => Delivery::Refused(ptype.unwrap_or_else(|| format!("status-{status}"))),
        _ => Delivery::Unreachable(format!("status {status}")),
    }
}

fn kind(e: &io::Error) -> String {
    format!("{:?}", e.kind())
}

/// Read one answer: status line, headers, `Content-Length` bytes of body.
/// Returns the status and, for a problem answer, its `type` name.
fn read_answer<S: Read>(s: &mut S) -> Result<(u16, Option<String>), String> {
    read_full_answer(s).map(|(status, ptype, _)| (status, ptype))
}

/// As `read_answer`, with the body too (specs/E1a R15).
pub(crate) fn read_full_answer<S: Read>(
    s: &mut S,
) -> Result<(u16, Option<String>, Vec<u8>), String> {
    read_answer_capped(s, MAX_ANSWER)
}

/// As `read_full_answer`, with the body capped at `max` bytes (specs/V1:
/// a decisions list is larger than any other answer).
pub(crate) fn read_answer_capped<S: Read>(
    s: &mut S,
    max: usize,
) -> Result<(u16, Option<String>, Vec<u8>), String> {
    let mut buf: Vec<u8> = Vec::with_capacity(1024);
    let mut chunk = [0u8; 4096];
    let head_end = loop {
        if let Some(i) = find(&buf, b"\r\n\r\n") {
            break i;
        }
        if buf.len() > MAX_HEAD {
            return Err("answer head too long".into());
        }
        match s.read(&mut chunk) {
            Ok(0) => return Err("closed before the answer".into()),
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(format!("read: {}", kind(&e))),
        }
    };
    let head = std::str::from_utf8(&buf[..head_end]).map_err(|_| "answer head not UTF-8")?;
    let mut lines = head.split("\r\n");
    let status_line = lines.next().unwrap_or_default();
    let mut parts = status_line.splitn(3, ' ');
    let version = parts.next().unwrap_or_default();
    let code = parts.next().unwrap_or_default();
    if !version.starts_with("HTTP/1.") || code.len() != 3 {
        return Err("not an HTTP answer".into());
    }
    let status: u16 = code.parse().map_err(|_| "bad status code")?;
    let mut len: Option<usize> = None;
    for l in lines {
        let Some((k, v)) = l.split_once(':') else {
            return Err("bad header line".into());
        };
        if k.trim().eq_ignore_ascii_case("content-length") {
            let n: usize = v.trim().parse().map_err(|_| "bad Content-Length")?;
            if len.is_some_and(|m| m != n) {
                return Err("two Content-Length values".into());
            }
            len = Some(n);
        }
    }
    let len = len.unwrap_or(0);
    if len > max {
        return Err("answer body too long".into());
    }
    let mut body = buf[head_end + 4..].to_vec();
    while body.len() < len {
        match s.read(&mut chunk) {
            Ok(0) => return Err("closed inside the answer body".into()),
            Ok(n) => body.extend_from_slice(&chunk[..n]),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(format!("read: {}", kind(&e))),
        }
    }
    body.truncate(len);
    let ptype = serde_json::from_slice::<serde_json::Value>(&body)
        .ok()
        .and_then(|v| v.get("type").and_then(|t| t.as_str()).map(problem_name));
    Ok((status, ptype, body))
}

/// `/problems/<name>` (or a bare `<name>`) -> `<name>`, cut to characters
/// that are safe in one stderr line and a loss mark.
fn problem_name(t: &str) -> String {
    let name = t.rsplit('/').next().unwrap_or(t);
    let clean: String = name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        .take(64)
        .collect();
    if clean.is_empty() {
        "unnamed".into()
    } else {
        clean
    }
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

/// A stream whose every read and write ends at one deadline (R5; and
/// specs/V1c R4 for the admin calls).
pub(crate) struct Deadlined {
    s: UnixStream,
    until: Instant,
    /// specs/V1c review L2, L3: a read or write ended by the deadline (the
    /// budget was spent, or the socket's timeout fired).
    timed_out: bool,
}

impl Deadlined {
    pub(crate) fn new(s: UnixStream, until: Instant) -> Deadlined {
        Deadlined {
            s,
            until,
            timed_out: false,
        }
    }

    /// specs/V1c R2: a failed exchange that a timeout ended says so; any
    /// other failure keeps its text.
    pub(crate) fn name_timeout<T>(&self, r: Result<T, String>) -> Result<T, String> {
        match r {
            Err(why) if self.timed_out => Err(format!("timed out: the deadline passed ({why})")),
            other => other,
        }
    }

    fn left(&mut self) -> io::Result<Duration> {
        let left = self.until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            self.timed_out = true;
            Err(io::Error::new(io::ErrorKind::TimedOut, "deadline"))
        } else {
            Ok(left)
        }
    }

    fn seen<R>(&mut self, r: io::Result<R>) -> io::Result<R> {
        if let Err(e) = &r
            && matches!(
                e.kind(),
                io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
            )
        {
            self.timed_out = true;
        }
        r
    }
}

/// specs/V1d R1, R2: a socket whose peer closed refuses a timeout (macOS
/// gives EINVAL, `InvalidInput`); it cannot block, so the read or write goes
/// on without one. Any other error is returned (R3).
fn settle(r: io::Result<()>) -> io::Result<()> {
    match r {
        Err(e) if e.kind() == io::ErrorKind::InvalidInput => Ok(()),
        other => other,
    }
}

impl Read for Deadlined {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let left = self.left()?;
        settle(self.s.set_read_timeout(Some(left)))?;
        let r = self.s.read(buf);
        self.seen(r)
    }
}

impl Write for Deadlined {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let left = self.left()?;
        settle(self.s.set_write_timeout(Some(left)))?;
        let r = self.s.write(buf);
        self.seen(r)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.s.flush()
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Stored,
    Spooled(PathBuf),
    Lost { reason: String },
}

pub(crate) fn own_uid() -> u32 {
    nix::unistd::geteuid().as_raw()
}

/// R3–R7: build the turn (new id and time), check it, deliver through
/// `connect` (None = no daemon), spool or mark the loss. Never panics.
pub fn capture(
    args: &TurnArgs,
    text: &[u8],
    connect: Option<&mut dyn FnMut() -> io::Result<UnixStream>>,
) -> Outcome {
    let until = Instant::now() + DEADLINE;
    // R3: the id and time are fixed now; a spooled copy keeps them.
    let mut turn = new_turn(args);
    // R4: checked here, never sent or spooled when they fail.
    if text.len() > MAX_BODY {
        return lose(args, &turn, "too-large");
    }
    match std::str::from_utf8(text) {
        Ok(t) => turn.text = t.to_string(),
        Err(_) => return lose(args, &turn, "not-utf8"),
    }
    if let Err(reason) = turn.check() {
        let mut marked = turn.clone();
        marked.text.clear();
        return lose(args, &marked, &reason);
    }
    // R5: one try, within the deadline.
    // A connect error (no socket, refused) is unreachable: spooled.
    if let Some(connect) = connect
        && let Ok(s) = connect()
    {
        let mut d = Deadlined::new(s, until);
        match deliver(&mut d, &turn.body()) {
            Delivery::Stored => return Outcome::Stored,
            Delivery::Refused(t) => {
                turn.text.clear();
                return lose(args, &turn, &format!("refused:{t}"));
            }
            Delivery::Unreachable(_) => {}
        }
    }
    // R6: the spool.
    let spool_dir = args.home.join("spool");
    if ensure_home(&args.home).is_err() || spool::ensure_dir(&spool_dir, own_uid()).is_err() {
        // Not our folder to write into: no mark either (design §1.2).
        return Outcome::Lost {
            reason: "unsafe-spool".into(),
        };
    }
    match spool::write_entry(&spool_dir, &turn, &spool::now_rfc3339(), spool::now_nanos()) {
        Ok(p) => Outcome::Spooled(p),
        Err(e) => {
            turn.text.clear();
            lose(args, &turn, &format!("spool-write-failed:{:?}", e.kind()))
        }
    }
}

/// A turn with a fresh id and time (R3) and no text yet.
fn new_turn(args: &TurnArgs) -> SpoolTurn {
    SpoolTurn {
        turn_id: spool::new_turn_id(),
        host: args.host.clone(),
        session_id: args.session_id.clone(),
        project: args.project.clone(),
        role: args.role,
        text: String::new(),
        occurred_at: spool::now_rfc3339(),
    }
}

/// R7: the turn is lost before its text was read (e.g. `stdin-timeout`,
/// decision 054 §2): a loss mark with a fresh id, never any text.
pub fn lost_before_text(args: &TurnArgs, reason: &str) -> Outcome {
    lose(args, &new_turn(args), reason)
}

/// Decision 054 §2: stdin must reach its end within this time of start.
pub const STDIN_LIMIT: Duration = Duration::from_secs(1);

/// Design §1.2 "Missing home": created 0700 when absent; an existing home
/// is neither checked nor changed.
pub(crate) fn ensure_home(home: &Path) -> io::Result<()> {
    match std::fs::symlink_metadata(home) {
        Ok(_) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            std::fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(home)?;
            std::fs::set_permissions(home, std::fs::Permissions::from_mode(0o700))
        }
        Err(e) => Err(e),
    }
}

/// R7: the turn is lost; try once to leave a loss mark (never the text).
fn lose(args: &TurnArgs, t: &SpoolTurn, reason: &str) -> Outcome {
    let spool_dir = args.home.join("spool");
    if ensure_home(&args.home).is_ok() && spool::ensure_dir(&spool_dir, own_uid()).is_ok() {
        let mut meta = t.clone();
        meta.text.clear();
        // A full disk may refuse the mark too: the stderr line is then the
        // only report (040 §5).
        let _ = spool::write_loss_mark(&spool_dir, &meta, reason, spool::now_nanos(), own_uid());
    }
    Outcome::Lost {
        reason: reason.to_string(),
    }
}

/// `capture` with the real socket `<home>/run/phrone.sock` and the deadline.
pub fn capture_default(args: &TurnArgs, text: &[u8]) -> Outcome {
    let sock = args.home.join("run").join("phrone.sock");
    let mut connect = || UnixStream::connect(&sock);
    capture(args, text, Some(&mut connect))
}

/// The line for stderr, or None when nothing is printed (R2).
pub fn report_line(o: &Outcome) -> Option<String> {
    match o {
        Outcome::Stored | Outcome::Spooled(_) => None,
        Outcome::Lost { reason } => {
            let r: String = reason
                .chars()
                .map(|c| if c.is_control() { ' ' } else { c })
                .collect();
            Some(format!("phrone: turn lost ({r})"))
        }
    }
}

pub const DEADLINE: Duration = Duration::from_millis(35);

/// specs/V1c review L2, L3: a failure is labelled a timeout by what the
/// stream saw, not by the clock alone.
#[cfg(test)]
mod v1c_review {
    use super::*;

    /// L3: a failure that is not a timeout, decided after the deadline (no
    /// read or write timed out), keeps its own text.
    #[test]
    fn l3_non_timeout_failure_past_the_deadline_is_not_labelled() {
        let (a, _b) = UnixStream::pair().expect("pair");
        let d = Deadlined::new(a, Instant::now());
        std::thread::sleep(Duration::from_millis(5));
        assert_eq!(
            d.name_timeout::<()>(Err("refused: 403 forbidden".into())),
            Err("refused: 403 forbidden".to_string())
        );
    }

    /// L2: a read the socket ends with `WouldBlock` (its timeout fired) is a
    /// timeout, even when the clock has not reached the deadline.
    #[test]
    fn l2_would_block_before_the_deadline_is_labelled() {
        let (a, _b) = UnixStream::pair().expect("pair");
        a.set_nonblocking(true).expect("nonblocking");
        let mut d = Deadlined::new(a, Instant::now() + Duration::from_secs(10));
        let mut buf = [0u8; 8];
        let e = d.read(&mut buf).expect_err("nothing to read");
        assert_eq!(e.kind(), io::ErrorKind::WouldBlock);
        let r = d.name_timeout::<()>(Err(format!("read: {}", kind(&e))));
        assert!(
            r.as_ref().is_err_and(|t| t.starts_with("timed out")),
            "{r:?}"
        );
    }

    /// The budget spent before a read counts as a timeout.
    #[test]
    fn spent_budget_is_labelled() {
        let (a, _b) = UnixStream::pair().expect("pair");
        let mut d = Deadlined::new(a, Instant::now());
        std::thread::sleep(Duration::from_millis(2));
        let e = d.read(&mut [0u8; 1]).expect_err("deadline");
        assert_eq!(e.kind(), io::ErrorKind::TimedOut);
        let r = d.name_timeout::<()>(Err("read: TimedOut".into()));
        assert!(
            r.as_ref().is_err_and(|t| t.starts_with("timed out")),
            "{r:?}"
        );
    }
}

/// specs/V1d: a peer that wrote its answer and closed does not fail a
/// deadlined read or write with `InvalidInput` (macOS refuses a socket
/// timeout once the peer has closed). Deterministic: the peer writes and is
/// dropped before the call under test; no sleeps.
#[cfg(test)]
mod v1d_tests {
    use super::*;

    const FAR: Duration = Duration::from_secs(10);

    /// R1: one read with the peer open (the timeout is set); then the peer
    /// writes the rest of its answer and closes; the reads return every
    /// buffered byte, then `Ok(0)`.
    #[test]
    fn v1d_r1_read_after_peer_closed_returns_the_buffered_answer() {
        let (a, mut b) = UnixStream::pair().expect("pair");
        let mut d = Deadlined::new(a, Instant::now() + FAR);
        b.write_all(b"HTTP/1.1 ")
            .expect("peer writes the first part");
        let mut first = [0u8; 9];
        d.read_exact(&mut first)
            .expect("read with the peer open sets the timeout and reads");
        assert_eq!(&first, b"HTTP/1.1 ");
        b.write_all(b"403 Forbidden\r\n\r\n")
            .expect("peer writes the rest");
        drop(b);
        let mut rest = Vec::new();
        let mut chunk = [0u8; 4];
        loop {
            match d.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => rest.extend_from_slice(&chunk[..n]),
                Err(e) => panic!("read after the peer closed: {:?} ({e})", e.kind()),
            }
        }
        assert_eq!(rest, b"403 Forbidden\r\n\r\n");
        assert_eq!(d.read(&mut chunk).expect("end of stream stays Ok(0)"), 0);
        assert!(!d.timed_out, "no read timed out");
    }

    /// R1 through `read_full_answer`: the peer writes a whole `403` answer
    /// and closes before the first read; the answer is parsed.
    #[test]
    fn v1d_r1_read_full_answer_after_peer_closed() {
        let (a, mut b) = UnixStream::pair().expect("pair");
        let body =
            r#"{"type":"https://phrone.dev/problems/forbidden","title":"forbidden","status":403}"#;
        let answer = format!(
            "HTTP/1.1 403 Forbidden\r\nContent-Type: application/problem+json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        b.write_all(answer.as_bytes()).expect("peer writes");
        drop(b);
        let mut d = Deadlined::new(a, Instant::now() + FAR);
        let r = read_full_answer(&mut d);
        let (status, _ptype, got) = r.unwrap_or_else(|e| panic!("answer not read: {e}"));
        assert_eq!(status, 403);
        assert_eq!(got, body.as_bytes());
        assert!(!d.timed_out, "no read timed out");
    }

    /// R2: one write with the peer open (the timeout is set); the peer
    /// closes; a write gives `BrokenPipe`, not `InvalidInput`.
    #[test]
    fn v1d_r2_write_after_peer_closed_is_broken_pipe() {
        let (a, b) = UnixStream::pair().expect("pair");
        let mut d = Deadlined::new(a, Instant::now() + FAR);
        d.write_all(b"GET / HTTP/1.1\r\n")
            .expect("write with the peer open");
        drop(b);
        let e = d
            .write(b"Host: phrone\r\n\r\n")
            .expect_err("the peer is gone");
        assert_eq!(e.kind(), io::ErrorKind::BrokenPipe, "{e}");
        assert!(!d.timed_out, "a broken pipe is not a timeout");
    }

    /// R3: a deadline already in the past still gives `TimedOut` and marks
    /// the stream as timed out, for a read and for a write.
    #[test]
    fn v1d_r3_spent_deadline_still_times_out() {
        let past = Instant::now()
            .checked_sub(Duration::from_secs(1))
            .expect("a past instant");
        let (a, _b) = UnixStream::pair().expect("pair");
        let mut d = Deadlined::new(a, past);
        let e = d.read(&mut [0u8; 1]).expect_err("deadline spent");
        assert_eq!(e.kind(), io::ErrorKind::TimedOut);
        assert!(d.timed_out);
        let r = d.name_timeout::<()>(Err("read: TimedOut".into()));
        assert!(
            r.as_ref().is_err_and(|t| t.starts_with("timed out")),
            "{r:?}"
        );

        let (a, _b) = UnixStream::pair().expect("pair");
        let mut d = Deadlined::new(a, past);
        let e = d.write(b"x").expect_err("deadline spent");
        assert_eq!(e.kind(), io::ErrorKind::TimedOut);
        assert!(d.timed_out);
    }

    /// R3 (mutation survivors 305, 306): only `InvalidInput` from setting
    /// the timeout is let through; any other error is returned as it is.
    #[test]
    fn v1d_r3_settle_returns_other_errors() {
        assert!(super::settle(Ok(())).is_ok());
        assert!(
            super::settle(Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "shut down"
            )))
            .is_ok()
        );
        for kind in [
            io::ErrorKind::PermissionDenied,
            io::ErrorKind::Other,
            io::ErrorKind::TimedOut,
        ] {
            let e = super::settle(Err(io::Error::new(kind, "x"))).expect_err("returned");
            assert_eq!(e.kind(), kind);
        }
    }
}

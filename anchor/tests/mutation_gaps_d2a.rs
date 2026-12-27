//! D2a mutation gaps in `anchor/src/lib.rs` (cargo-mutants survivors).
//! Each test names the mutant(s) it kills. `serve::handle` is driven over a
//! scripted in-memory stream, so read errors (Interrupted, WouldBlock,
//! TimedOut, others) and chunk boundaries are chosen by the test, with no
//! timing.

use std::collections::VecDeque;
use std::io::{self, ErrorKind, Read, Write};

use anchor::request::{MAX_LINE, parse};
use anchor::serve::handle;

const OWNER: u32 = 501;
const STORE: &str = "st_0193f2a4-7b1c-7d2e-8f3a-0123456789ab";
const HEAD_HEX: &str = "3f2a91bc0d44e7a100112233445566778899aabbccddeeff0123456789abcdef";

/// A valid request of exactly `len` bytes (newline included), padded with
/// leading zeros in the seq (digits only, so R2 accepts it), seq value 7.
fn request_of_len(len: usize) -> Vec<u8> {
    let fixed = format!("anchor v1 {STORE}  {HEAD_HEX}\n").len();
    let digits = len - fixed;
    let seq = format!("{}7", "0".repeat(digits - 1));
    let line = format!("anchor v1 {STORE} {seq} {HEAD_HEX}\n");
    assert_eq!(line.len(), len);
    line.into_bytes()
}

fn request() -> Vec<u8> {
    format!("anchor v1 {STORE} 7 {HEAD_HEX}\n").into_bytes()
}

/// A stream whose reads come from a script: each step is a chunk or an
/// error; after the script, reads return 0 (end of stream).
struct Scripted {
    steps: VecDeque<Result<Vec<u8>, ErrorKind>>,
    written: Vec<u8>,
}

impl Scripted {
    fn new(steps: Vec<Result<Vec<u8>, ErrorKind>>) -> Scripted {
        Scripted {
            steps: steps.into(),
            written: Vec::new(),
        }
    }
}

impl Read for Scripted {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self.steps.pop_front() {
            None => Ok(0),
            Some(Err(k)) => Err(io::Error::new(k, "scripted")),
            Some(Ok(mut chunk)) => {
                let n = chunk.len().min(buf.len());
                buf[..n].copy_from_slice(&chunk[..n]);
                if n < chunk.len() {
                    self.steps.push_front(Ok(chunk.split_off(n)));
                }
                Ok(n)
            }
        }
    }
}

impl Write for Scripted {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.written.extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Run `handle` on a script; the reply and the log.
fn serve(steps: Vec<Result<Vec<u8>, ErrorKind>>) -> (String, String) {
    let mut conn = Scripted::new(steps);
    let mut log: Vec<u8> = Vec::new();
    handle(&mut conn, OWNER, OWNER, &mut log, || 42);
    (
        String::from_utf8_lossy(&conn.written).into_owned(),
        String::from_utf8_lossy(&log).into_owned(),
    )
}

// ------------------------------------------------------------ request::parse

// Kills anchor/src/lib.rs:61:23 (`>` -> `>=` in request::parse): a valid
// line of exactly MAX_LINE bytes is accepted.
#[test]
fn mg_lib_61_parse_accepts_exactly_max_line() {
    let r = parse(&request_of_len(MAX_LINE)).expect("160 bytes is allowed (R2)");
    assert_eq!(r.seq, 7);
}

// Kills anchor/src/lib.rs:61:23 (`>` -> `==` in request::parse): a line
// of MAX_LINE + 1 bytes that is otherwise valid is refused as too long.
#[test]
fn mg_lib_61_parse_refuses_max_line_plus_one() {
    let e = parse(&request_of_len(MAX_LINE + 1)).expect_err("161 bytes is too long");
    assert_eq!(e.0, "line too long");
}

// ------------------------------------------------------------ serve::read_line

// Kills anchor/src/lib.rs:301:38 (`>` -> `==` and `>=` in read_line): a
// 160-byte line arriving in one chunk is served.
#[test]
fn mg_lib_301_handle_serves_a_line_of_exactly_max_line() {
    let line = request_of_len(MAX_LINE);
    let (reply, log) = serve(vec![Ok(line)]);
    assert_eq!(reply, "ok\n");
    assert_eq!(log.lines().count(), 1, "{log}");
}

// Kills anchor/src/lib.rs:308:27 (`>=` -> `<` in read_line): a line that
// arrives in two chunks is served.
#[test]
fn mg_lib_308_handle_serves_a_line_in_two_chunks() {
    let mut first = request();
    let second = first.split_off(10);
    let (reply, log) = serve(vec![Ok(first), Ok(second)]);
    assert_eq!(reply, "ok\n");
    assert_eq!(log.lines().count(), 1, "{log}");
}

// Kills anchor/src/lib.rs:292:27 (Interrupted guard -> false) and 292:36
// (`==` -> `!=`): an interrupted read is retried.
#[test]
fn mg_lib_292_handle_retries_an_interrupted_read() {
    let (reply, log) = serve(vec![Err(ErrorKind::Interrupted), Ok(request())]);
    assert_eq!(reply, "ok\n");
    assert_eq!(log.lines().count(), 1, "{log}");
}

// Kills anchor/src/lib.rs:292:27 (Interrupted guard -> true), 292:36
// (`==` -> `!=`) and 293:27 (WouldBlock|TimedOut guard -> true): another
// read error is "read failed", not retried and not a timeout.
#[test]
fn mg_lib_292_handle_other_read_error_is_read_failed() {
    let (reply, log) = serve(vec![Err(ErrorKind::ConnectionReset), Ok(request())]);
    assert_eq!(reply, "error read failed\n");
    assert!(log.is_empty());
}

// Kills anchor/src/lib.rs:293:27 (WouldBlock|TimedOut guard -> false):
// the stream's read timeout is answered "timeout".
#[test]
fn mg_lib_293_handle_read_timeout_is_timeout() {
    for k in [ErrorKind::WouldBlock, ErrorKind::TimedOut] {
        let (reply, log) = serve(vec![Err(k), Ok(request())]);
        assert_eq!(reply, "error timeout\n", "{k:?}");
        assert!(log.is_empty());
    }
}

// ------------------------------------------------------------ log

#[cfg(target_os = "macos")]
mod macos {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    use anchor::log::{ensure_dirs, open_log};

    fn temp_dir(tag: &str) -> PathBuf {
        use std::sync::atomic::{AtomicU64, Ordering};
        static N: AtomicU64 = AtomicU64::new(0);
        let d = std::env::temp_dir().join(format!(
            "pha-mg-{tag}-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).expect("temp dir");
        std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        d
    }

    fn chflags(flag: &str, p: &Path) {
        let st = Command::new("chflags")
            .arg(flag)
            .arg(p)
            .status()
            .expect("chflags");
        assert!(st.success(), "chflags {flag}");
    }

    /// Clears `uappnd` and removes the directory when dropped (also when
    /// an assertion fails).
    struct Cleanup {
        dir: PathBuf,
        flagged: Vec<PathBuf>,
    }

    impl Drop for Cleanup {
        fn drop(&mut self) {
            for f in &self.flagged {
                let _ = Command::new("chflags").arg("nouappnd").arg(f).status();
            }
            let _ = std::fs::set_permissions(&self.dir, std::fs::Permissions::from_mode(0o755));
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn ids() -> (u32, u32) {
        (
            nix::unistd::geteuid().as_raw(),
            nix::unistd::getegid().as_raw(),
        )
    }

    /// The owner and group the file really has (on macOS a new file takes
    /// its directory's group, not the process's).
    fn owner_of(p: &Path) -> (u32, u32) {
        use std::os::unix::fs::MetadataExt;
        let m = std::fs::metadata(p).expect("meta");
        (m.uid(), m.gid())
    }

    fn mode(p: &Path) -> u32 {
        std::fs::metadata(p).expect("meta").permissions().mode() & 0o777
    }

    // Kills anchor/src/lib.rs:123:9 (append_only -> true), 128:26 (`&` ->
    // `|` and `^`): an existing log without a flag and with mode 0600 is
    // opened and set to 0644 (it is not taken for a flagged log).
    #[test]
    fn mg_lib_123_open_log_fixes_the_mode_of_an_unflagged_log() {
        let d = temp_dir("mode");
        let _c = Cleanup {
            dir: d.clone(),
            flagged: vec![],
        };
        let p = d.join("anchors.log");
        std::fs::write(&p, b"").expect("seed");
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600)).expect("chmod");
        open_log(&p, None).expect("an unflagged log is fixed, not refused");
        assert_eq!(mode(&p), 0o644);
    }

    // Kills anchor/src/lib.rs:167:58 and 167:74 (`==` -> `!=` in owner_ok):
    // a flagged 0644 log with the right owner and group opens.
    #[test]
    fn mg_lib_167_flagged_log_with_the_right_owner_opens() {
        let d = temp_dir("own");
        let p = d.join("anchors.log");
        let _c = Cleanup {
            dir: d.clone(),
            flagged: vec![p.clone()],
        };
        std::fs::write(&p, b"").expect("seed");
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o644)).expect("chmod");
        chflags("uappnd", &p);
        open_log(&p, Some(owner_of(&p))).expect("right owner and group: opens");
    }

    // Kills anchor/src/lib.rs:167:63 (`&&` -> `||` in owner_ok): a flagged
    // 0644 log with the right owner but another group is refused.
    #[test]
    fn mg_lib_167_flagged_log_with_another_group_is_refused() {
        let d = temp_dir("grp");
        let p = d.join("anchors.log");
        let _c = Cleanup {
            dir: d.clone(),
            flagged: vec![p.clone()],
        };
        std::fs::write(&p, b"").expect("seed");
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o644)).expect("chmod");
        chflags("uappnd", &p);
        let (u, g) = owner_of(&p);
        assert_eq!(u, ids().0);
        let e = open_log(&p, Some((u, g.wrapping_add(1)))).expect_err("wrong group: refused");
        assert!(e.to_string().contains("append-only"), "{e}");
    }

    // Kills anchor/src/lib.rs:195:43 (`||` -> `&&` in ensure_dirs): a
    // regular file on the way is not a directory.
    #[test]
    fn mg_lib_195_ensure_dirs_refuses_a_regular_file() {
        let base = temp_dir("file");
        let _c = Cleanup {
            dir: base.clone(),
            flagged: vec![],
        };
        let f = base.join("Phrone");
        std::fs::write(&f, b"").expect("seed");
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o644)).expect("chmod");
        let e = ensure_dirs(&base, &f, ids().0).expect_err("a file is not a directory");
        assert!(e.to_string().contains("not a real directory"), "{e}");
    }

    // Kills anchor/src/lib.rs:217:27 (AlreadyExists guard -> true): a
    // directory that cannot be created is that error (permission denied),
    // not ignored.
    #[test]
    fn mg_lib_217_ensure_dirs_reports_a_create_error() {
        let base = temp_dir("ro");
        let _c = Cleanup {
            dir: base.clone(),
            flagged: vec![],
        };
        // 0555: owned by this user, closed to group and others, but not
        // writable, so creating a child fails with EACCES.
        std::fs::set_permissions(&base, std::fs::Permissions::from_mode(0o555)).expect("chmod");
        let e = ensure_dirs(&base, &base.join("Phrone"), ids().0)
            .expect_err("cannot create in a read-only directory");
        assert_eq!(e.kind(), ErrorKind::PermissionDenied, "{e}");
        assert!(!base.join("Phrone").exists());
    }
}

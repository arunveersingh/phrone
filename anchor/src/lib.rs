//! The anchor helper `phrone-anchord` (specs/D2a, decisions 069, 074): a
//! small privileged program that appends store heads to a root-owned,
//! append-only log. It parses one plain-text request per connection, never
//! reads the log back, never reads a Phrone store and makes no network
//! call (R4).

pub mod request {
    //! The wire request (R1, R2): `anchor v1 <store> <seq> <head-hex>\n`,
    //! or (specs/D2d R2) `anchor v2 <role> <store> <seq> <head-hex>\n`.

    /// The longest accepted request line, newline included (R2).
    pub const MAX_LINE: usize = 160;

    /// A well-formed request.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Request {
        /// specs/D2d R2: `None` for a v1 request.
        pub role: Option<String>,
        pub store: String,
        pub seq: u64,
        pub head: [u8; 32],
    }

    /// Why a request was refused; the reason goes into `error <reason>`.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Refusal(pub String);

    fn refuse(r: &str) -> Refusal {
        Refusal(r.to_string())
    }

    /// specs/D2d R1: `global`, `turns`, or `p-` and 16 lowercase hex.
    fn is_role(s: &str) -> bool {
        match s {
            "global" | "turns" => true,
            _ => s.strip_prefix("p-").is_some_and(|h| {
                h.len() == 16
                    && h.bytes()
                        .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
            }),
        }
    }

    /// `st_` + a lowercase UUID in the 8-4-4-4-12 form.
    fn is_store_id(s: &str) -> bool {
        let Some(u) = s.strip_prefix("st_") else {
            return false;
        };
        let b = u.as_bytes();
        b.len() == 36
            && b.iter().enumerate().all(|(i, &c)| match i {
                8 | 13 | 18 | 23 => c == b'-',
                _ => c.is_ascii_digit() || (b'a'..=b'f').contains(&c),
            })
    }

    fn parse_head(s: &str) -> Option<[u8; 32]> {
        let b = s.as_bytes();
        if b.len() != 64 {
            return None;
        }
        let nib = |c: u8| match c {
            b'0'..=b'9' => Some(c - b'0'),
            b'a'..=b'f' => Some(c - b'a' + 10),
            _ => None,
        };
        let mut out = [0u8; 32];
        for (i, o) in out.iter_mut().enumerate() {
            *o = (nib(b[2 * i])? << 4) | nib(b[2 * i + 1])?;
        }
        Some(out)
    }

    /// Parse one whole request line, its final `\n` included. Strict (R2).
    pub fn parse(line: &[u8]) -> Result<Request, Refusal> {
        if line.len() > MAX_LINE {
            return Err(refuse("line too long"));
        }
        let Some(body) = line.strip_suffix(b"\n") else {
            return Err(refuse("no newline"));
        };
        let body = std::str::from_utf8(body).map_err(|_| refuse("not utf-8"))?;
        let all: Vec<&str> = body.split(' ').collect();
        if all.first() != Some(&"anchor") {
            return Err(refuse("unknown verb or version"));
        }
        // specs/D2d R2: v2 carries a role before the store.
        let (role, f) = match (all.get(1), all.len()) {
            (Some(&"v1"), 5) => (None, all),
            (Some(&"v2"), 6) => {
                if !is_role(all[2]) {
                    return Err(refuse("bad role"));
                }
                let mut f = all.clone();
                let r = f.remove(2);
                (Some(r.to_string()), f)
            }
            (Some(&"v1"), _) | (Some(&"v2"), _) => {
                return Err(refuse("wrong number of fields"));
            }
            _ => return Err(refuse("unknown verb or version")),
        };
        if !is_store_id(f[2]) {
            return Err(refuse("bad store"));
        }
        let seq = f[3];
        if seq.is_empty() || !seq.bytes().all(|c| c.is_ascii_digit()) {
            return Err(refuse("bad seq"));
        }
        let seq = match seq.parse::<u64>() {
            Ok(n) if n > 0 => n,
            _ => return Err(refuse("bad seq")),
        };
        let head = parse_head(f[4]).ok_or_else(|| refuse("bad head"))?;
        Ok(Request {
            role,
            store: f[2].to_string(),
            seq,
            head,
        })
    }
}

pub mod log {
    //! The anchor log (R1, R4, R5): one line per entry, opened for
    //! appending only.

    use std::fs::{File, OpenOptions};
    use std::io;
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
    use std::path::{Component, Path};

    use crate::request::Request;

    /// `<unix-seconds> <store> <seq> <head-hex>\n` for a v1 request,
    /// `<unix-seconds> <role> <store> <seq> <head-hex>\n` for v2 (specs/D2d
    /// R2); the time is the helper's own (R1).
    pub fn entry_line(now_unix: u64, r: &Request) -> String {
        let hex: String = r.head.iter().map(|b| format!("{b:02x}")).collect();
        match &r.role {
            Some(role) => format!("{now_unix} {role} {} {} {hex}\n", r.store, r.seq),
            None => format!("{now_unix} {} {} {hex}\n", r.store, r.seq),
        }
    }

    /// Open (creating it) the log for appending only, mode 0644; see
    /// [`open_log`]. Never truncates; the handle cannot read (R4).
    pub fn open_append(path: &Path) -> io::Result<File> {
        open_log(path, None)
    }

    /// Whether `m` has an append-only flag (user `uappnd` or system
    /// `sappnd`). The kernel refuses a mode or owner change on such a file,
    /// even for root (review H2).
    fn append_only(m: &std::fs::Metadata) -> bool {
        #[cfg(target_os = "macos")]
        {
            use std::os::macos::fs::MetadataExt as _;
            const UF_APPEND: u32 = 0x0000_0004;
            const SF_APPEND: u32 = 0x0004_0000;
            m.st_flags() & (UF_APPEND | SF_APPEND) != 0
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = m;
            false
        }
    }

    fn refuse(path: &Path, why: &str) -> io::Error {
        io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("{}: {why}", path.display()),
        )
    }

    /// Open the log write-only for appending (R4, R5; review H2, M1):
    /// - never through a symlink (`O_NOFOLLOW`), and only a regular file
    ///   with one link, so root never writes to, chmods or flags another
    ///   file;
    /// - a log without an append-only flag gets owner `owner` (when given:
    ///   root:wheel in the helper) and mode 0644 on the open handle;
    /// - a log that already has the flag (every start after the first) is
    ///   left as it is when its mode (and owner) are right, and refused
    ///   otherwise: neither can be changed while the flag holds.
    pub fn open_log(path: &Path, owner: Option<(u32, u32)>) -> io::Result<File> {
        let f = OpenOptions::new()
            .append(true)
            .create(true)
            .mode(0o644)
            .custom_flags(nix::libc::O_NOFOLLOW)
            .open(path)?;
        let m = f.metadata()?;
        if !m.file_type().is_file() {
            return Err(refuse(path, "not a regular file"));
        }
        if m.nlink() != 1 {
            return Err(refuse(path, "has more than one link"));
        }
        let owner_ok = owner.is_none_or(|(u, g)| m.uid() == u && m.gid() == g);
        if append_only(&m) {
            if m.permissions().mode() & 0o777 != 0o644 || !owner_ok {
                return Err(refuse(
                    path,
                    "append-only, but not mode 0644 with the right owner (cannot be fixed while the flag holds)",
                ));
            }
            return Ok(f);
        }
        if let Some((u, g)) = owner {
            std::os::unix::fs::fchown(&f, Some(u), Some(g))?;
        }
        f.set_permissions(std::fs::Permissions::from_mode(0o644))?;
        Ok(f)
    }

    /// Make sure every directory from `base` down to `dir` is safe for root
    /// to write in (review M1): each exists or is created with mode 0755,
    /// and is a real directory (not a symlink), owned by `owner_uid`, with
    /// no group or other write bit. `dir` must be under `base`, with no
    /// `..`. The helper calls it with base `/` and owner root.
    pub fn ensure_dirs(base: &Path, dir: &Path, owner_uid: u32) -> io::Result<()> {
        let rel = dir
            .strip_prefix(base)
            .map_err(|_| refuse(dir, "not under the base directory"))?;
        let check = |p: &Path| -> io::Result<()> {
            let m = std::fs::symlink_metadata(p)?;
            if m.file_type().is_symlink() || !m.is_dir() {
                return Err(refuse(p, "not a real directory"));
            }
            if m.uid() != owner_uid {
                return Err(refuse(p, "owned by another user"));
            }
            if m.permissions().mode() & 0o022 != 0 {
                return Err(refuse(p, "writable by group or others"));
            }
            Ok(())
        };
        check(base)?;
        let mut at = base.to_path_buf();
        for c in rel.components() {
            let Component::Normal(name) = c else {
                return Err(refuse(dir, "only plain names below the base"));
            };
            at.push(name);
            match std::fs::DirBuilder::new().mode(0o755).create(&at) {
                Ok(()) => {
                    std::fs::set_permissions(&at, std::fs::Permissions::from_mode(0o755))?;
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e),
            }
            check(&at)?;
        }
        Ok(())
    }

    /// Give the log the system append-only flag (R5). Fails without root.
    pub fn ensure_flag(path: &Path) -> io::Result<()> {
        phrone_sys::set_system_append_only(path)
    }
}

pub mod serve {
    //! One connection, one request (R1–R4).

    use std::io::{ErrorKind, Read, Write};
    use std::time::{Duration, Instant};

    use crate::log::entry_line;
    use crate::request::{MAX_LINE, parse};

    /// The whole request line must arrive within this time (R2).
    pub const LINE_DEADLINE: Duration = Duration::from_secs(2);

    /// Serve one request on `conn` from a peer with uid `peer_uid`.
    ///
    /// Another uid: nothing is read, written or appended (R3). Otherwise
    /// one line is read (at most [`MAX_LINE`] bytes, within
    /// [`LINE_DEADLINE`]; the caller sets a read timeout on the stream so a
    /// silent peer cannot hold a read longer). A well-formed request is
    /// appended to `log` with `now()` and answered `ok\n`; anything else is
    /// answered `error <reason>\n` and appends nothing. The connection is
    /// dropped on return.
    pub fn handle(
        mut conn: impl Read + Write,
        peer_uid: u32,
        owner_uid: u32,
        log: &mut impl Write,
        now: impl Fn() -> u64,
    ) {
        if peer_uid != owner_uid {
            return;
        }
        let reply = match read_line(&mut conn) {
            Err(reason) => format!("error {reason}\n"),
            Ok(line) => match parse(&line) {
                Err(r) => format!("error {}\n", r.0),
                Ok(req) => {
                    let entry = entry_line(now(), &req);
                    match log.write_all(entry.as_bytes()).and_then(|()| log.flush()) {
                        Ok(()) => "ok\n".to_string(),
                        Err(_) => "error log write failed\n".to_string(),
                    }
                }
            },
        };
        let _ = conn.write_all(reply.as_bytes());
        let _ = conn.flush();
    }

    /// Read up to and including the first `\n`; bytes after it are ignored
    /// (one request per connection, R4).
    fn read_line(conn: &mut impl Read) -> Result<Vec<u8>, &'static str> {
        let started = Instant::now();
        let mut line = Vec::with_capacity(MAX_LINE + 1);
        let mut buf = [0u8; MAX_LINE + 1];
        loop {
            if started.elapsed() >= LINE_DEADLINE {
                return Err("timeout");
            }
            let n = match conn.read(&mut buf) {
                Ok(0) => return Err("closed before newline"),
                Ok(n) => n,
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                    return Err("timeout");
                }
                Err(_) => return Err("read failed"),
            };
            let chunk = &buf[..n];
            if let Some(i) = chunk.iter().position(|&c| c == b'\n') {
                line.extend_from_slice(&chunk[..=i]);
                return if line.len() > MAX_LINE {
                    Err("line too long")
                } else {
                    Ok(line)
                };
            }
            line.extend_from_slice(chunk);
            if line.len() >= MAX_LINE {
                return Err("line too long");
            }
        }
    }
}

pub mod plist {
    //! The launchd job (R7).

    pub const LABEL: &str = "dev.phrone.anchor";
    pub const PROGRAM: &str = "/Library/PrivilegedHelperTools/phrone-anchord";
    pub const SOCKET: &str = "/var/run/phrone-anchor.sock";
    pub const LOG: &str = "/Library/Application Support/Phrone/anchors/anchors.log";

    /// The plist for `/Library/LaunchDaemons/dev.phrone.anchor.plist`.
    pub fn render(owner_uid: u32) -> String {
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>{LABEL}</string>
    <key>Program</key>
    <string>{PROGRAM}</string>
    <key>ProgramArguments</key>
    <array>
        <string>{PROGRAM}</string>
        <string>--owner-uid</string>
        <string>{owner_uid}</string>
        <string>--socket</string>
        <string>{SOCKET}</string>
        <string>--log</string>
        <string>{LOG}</string>
    </array>
    <key>RunAtLoad</key>
    <true/>
    <key>KeepAlive</key>
    <true/>
</dict>
</plist>
"#
        )
    }
}

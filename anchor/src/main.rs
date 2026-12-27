//! `phrone-anchord`: the anchor helper (specs/D2a R1–R8, R18).
//!
//! `phrone-anchord --print-plist --owner-uid <N>` prints the launchd plist
//! (no root, writes nothing). `phrone-anchord --owner-uid <N> --socket <P>
//! --log <P>` serves, as root, on macOS only.

use std::path::PathBuf;
use std::process::ExitCode;

struct Args {
    print_plist: bool,
    owner_uid: Option<u32>,
    socket: Option<PathBuf>,
    log: Option<PathBuf>,
}

fn parse_args() -> Result<Args, String> {
    let mut a = Args {
        print_plist: false,
        owner_uid: None,
        socket: None,
        log: None,
    };
    let mut it = std::env::args_os().skip(1);
    while let Some(arg) = it.next() {
        let arg = arg.to_string_lossy().into_owned();
        let mut value = |name: &str| {
            it.next()
                .ok_or_else(|| format!("{name} needs a value"))
                .map(PathBuf::from)
        };
        match arg.as_str() {
            "--print-plist" => a.print_plist = true,
            "--owner-uid" => {
                let v = value("--owner-uid")?;
                let n = v
                    .to_str()
                    .and_then(|s| s.parse::<u32>().ok())
                    .ok_or_else(|| "--owner-uid needs a number".to_string())?;
                a.owner_uid = Some(n);
            }
            "--socket" => a.socket = Some(value("--socket")?),
            "--log" => a.log = Some(value("--log")?),
            other => return Err(format!("unknown argument {other:?}")),
        }
    }
    Ok(a)
}

fn main() -> ExitCode {
    let args = match parse_args() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("phrone-anchord: {e}");
            return ExitCode::from(2);
        }
    };
    let Some(owner_uid) = args.owner_uid else {
        eprintln!("phrone-anchord: --owner-uid is required");
        return ExitCode::from(2);
    };
    if args.print_plist {
        print!("{}", anchor::plist::render(owner_uid));
        return ExitCode::SUCCESS;
    }
    let (Some(socket), Some(log)) = (args.socket, args.log) else {
        eprintln!("phrone-anchord: serving needs --socket and --log");
        return ExitCode::from(2);
    };
    match serve::run(owner_uid, &socket, &log) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("phrone-anchord: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(target_os = "macos")]
mod serve {
    use std::io::{self, Write};
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::UnixListener;
    use std::path::Path;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    use nix::unistd::{Gid, Uid, chown, geteuid, getpeereid};

    /// At most this many connections are served at once (design §1.1).
    const MAX_CONNECTIONS: usize = 8;

    /// The log, shared by connection threads; each entry is one write.
    struct SharedLog(Arc<Mutex<std::fs::File>>);

    impl Write for SharedLog {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            let mut f = self
                .0
                .lock()
                .map_err(|_| io::Error::other("log lock poisoned"))?;
            f.write_all(buf)?;
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    pub fn run(owner_uid: u32, socket: &Path, log: &Path) -> Result<(), String> {
        // R6: refuse before touching anything.
        if !geteuid().is_root() {
            return Err(
                "must run as root (euid 0); install it with scripts/anchor-helper.sh".into(),
            );
        }
        // R5: directory root:wheel 0755, log root:wheel 0644 + sappnd.
        // Review M1: every directory from `/` is a real, root-owned
        // directory nobody else can write; the log is opened without
        // following a symlink, must have one link, and is fixed on the
        // handle. Review H2: a log that already has the flag is left as it
        // is (its mode and owner cannot change while the flag holds).
        let dir = log
            .parent()
            .ok_or_else(|| format!("log path {} has no directory", log.display()))?;
        anchor::log::ensure_dirs(Path::new("/"), dir, 0)
            .map_err(|e| format!("unsafe log directory: {e}"))?;
        chown(dir, Some(Uid::from_raw(0)), Some(Gid::from_raw(0)))
            .map_err(|e| format!("chown {}: {e}", dir.display()))?;
        let file = anchor::log::open_log(log, Some((0, 0)))
            .map_err(|e| format!("open {}: {e}", log.display()))?;
        anchor::log::ensure_flag(log)
            .map_err(|e| format!("cannot set the append-only flag on {}: {e}", log.display()))?;
        // R8: clear a stale socket, bind, hand it to the owner with 0600.
        match std::fs::remove_file(socket) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("remove stale {}: {e}", socket.display())),
        }
        let listener =
            UnixListener::bind(socket).map_err(|e| format!("bind {}: {e}", socket.display()))?;
        chown(socket, Some(Uid::from_raw(owner_uid)), None)
            .map_err(|e| format!("chown {}: {e}", socket.display()))?;
        std::fs::set_permissions(socket, std::fs::Permissions::from_mode(0o600))
            .map_err(|e| format!("chmod {}: {e}", socket.display()))?;

        let log = Arc::new(Mutex::new(file));
        let live = Arc::new(AtomicUsize::new(0));
        for conn in listener.incoming() {
            let Ok(conn) = conn else {
                // Review L4: no busy loop as root on EMFILE and the like.
                std::thread::sleep(Duration::from_millis(50));
                continue;
            };
            if live.load(Ordering::SeqCst) >= MAX_CONNECTIONS {
                continue; // dropped: the daemon retries next interval
            }
            let Ok((uid, _)) = getpeereid(&conn) else {
                continue;
            };
            if conn
                .set_read_timeout(Some(anchor::serve::LINE_DEADLINE))
                .is_err()
                || conn
                    .set_write_timeout(Some(Duration::from_secs(2)))
                    .is_err()
            {
                continue;
            }
            live.fetch_add(1, Ordering::SeqCst);
            let live2 = Arc::clone(&live);
            let mut shared = SharedLog(Arc::clone(&log));
            std::thread::spawn(move || {
                anchor::serve::handle(conn, uid.as_raw(), owner_uid, &mut shared, || {
                    SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .map_or(0, |d| d.as_secs())
                });
                live2.fetch_sub(1, Ordering::SeqCst);
            });
        }
        Ok(())
    }
}

#[cfg(not(target_os = "macos"))]
mod serve {
    use std::path::Path;

    pub fn run(_owner_uid: u32, _socket: &Path, _log: &Path) -> Result<(), String> {
        Err("serving is macOS only for now (decision 069 §5)".into())
    }
}

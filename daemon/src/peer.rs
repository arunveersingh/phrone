//! Peer credentials and the caller's binary (specs/D1 R8, R9; decisions
//! 026, 051 §4, 052 Q1–Q2; review H1).
//!
//! The executable is opened once, without blocking (`O_NONBLOCK`, so a FIFO
//! or device cannot stall the connection), its metadata read from the open
//! handle, and anything but a regular file refused before a byte is read.
//! The bytes hashed are those of that same handle. On Linux the handle is
//! `/proc/<pid>/exe` itself, the program the process runs even if its path
//! was unlinked or replaced; the resolved path is recorded for display only.
//! On macOS the handle is opened from the `proc_pidpath` path (a limit,
//! design §8).

use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use sha2::{Digest, Sha256};

/// The peer of a connection, read before any request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Peer {
    pub uid: u32,
    pub pid: u32,
}

/// Where the daemon reads peer identity; injected so tests can fake it.
pub trait PeerSource: Send + Sync {
    fn peer(&self, s: &UnixStream) -> io::Result<Peer>;
    fn exe(&self, pid: u32) -> io::Result<PathBuf>;

    /// The executable of `pid`, opened for hashing. The default opens the
    /// path `exe` gives; the OS source overrides it (Linux: `/proc`).
    fn open_exe(&self, pid: u32) -> io::Result<OpenedExe> {
        let path = self.exe(pid)?;
        OpenedExe::open(&path, path.clone())
    }
}

/// The real peer source: `nix` for uid and pid, `exe_of` for the binary.
pub struct OsPeerSource;

impl PeerSource for OsPeerSource {
    fn peer(&self, s: &UnixStream) -> io::Result<Peer> {
        os_peer(s)
    }

    fn exe(&self, pid: u32) -> io::Result<PathBuf> {
        exe_of(pid)
    }

    fn open_exe(&self, pid: u32) -> io::Result<OpenedExe> {
        open_exe_of_pid(pid)
    }
}

#[cfg(target_os = "macos")]
fn os_peer(s: &UnixStream) -> io::Result<Peer> {
    use nix::sys::socket::{getsockopt, sockopt};
    let cred = getsockopt(s, sockopt::LocalPeerCred).map_err(io::Error::from)?;
    let pid = getsockopt(s, sockopt::LocalPeerPid).map_err(io::Error::from)?;
    Ok(Peer {
        uid: cred.uid(),
        pid: u32::try_from(pid)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "negative peer pid"))?,
    })
}

#[cfg(target_os = "linux")]
fn os_peer(s: &UnixStream) -> io::Result<Peer> {
    use nix::sys::socket::{getsockopt, sockopt};
    let c = getsockopt(s, sockopt::PeerCredentials).map_err(io::Error::from)?;
    Ok(Peer {
        uid: c.uid(),
        pid: u32::try_from(c.pid())
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "negative peer pid"))?,
    })
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn os_peer(_s: &UnixStream) -> io::Result<Peer> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "peer credentials: macOS and Linux only (D1, Q9)",
    ))
}

/// The executable path of `pid` (Linux `/proc/<pid>/exe`, macOS via
/// `phrone-sys`), for display.
pub fn exe_of(pid: u32) -> io::Result<PathBuf> {
    phrone_sys::exe_path(pid)
}

/// The executable of `pid`, opened from the process itself where the OS
/// allows it (Linux `/proc/<pid>/exe`), else from its path (macOS).
pub fn open_exe_of_pid(pid: u32) -> io::Result<OpenedExe> {
    if pid == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "pid 0 has no executable",
        ));
    }
    #[cfg(target_os = "linux")]
    {
        let handle = PathBuf::from(format!("/proc/{pid}/exe"));
        let display = std::fs::read_link(&handle).unwrap_or_else(|_| handle.clone());
        OpenedExe::open(&handle, display)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let path = exe_of(pid)?;
        OpenedExe::open(&path, path.clone())
    }
}

/// The executable `pid` is running and its SHA-256, read from the process
/// itself (Linux: `/proc/<pid>/exe` opened directly, so an unlinked or
/// replaced path cannot change what is hashed; Q2). A file that is not a
/// regular file is an error, never hashed (review H1).
pub fn exe_identity(hasher: &mut ExeHasher, pid: u32) -> io::Result<(PathBuf, [u8; 32])> {
    let mut o = open_exe_of_pid(pid)?;
    let h = match hasher.cached(&o) {
        Some(h) => h,
        None => {
            let h = o.digest()?;
            hasher.remember(&o, h);
            h
        }
    };
    Ok((o.display, h))
}

/// What identifies one version of a file for the cache (Q2).
type FileKey = (u64, u64, u64, i64, i64, i64, i64);

fn file_key(m: &std::fs::Metadata) -> FileKey {
    (
        m.dev(),
        m.ino(),
        m.size(),
        m.mtime(),
        m.mtime_nsec(),
        m.ctime(),
        m.ctime_nsec(),
    )
}

/// An executable opened for hashing: a regular file, its metadata read
/// from the open handle.
pub struct OpenedExe {
    /// The path recorded on the turn (display only).
    pub display: PathBuf,
    file: File,
    key: FileKey,
}

impl OpenedExe {
    /// Open `handle` without blocking and keep it only if it is a regular
    /// file; `display` is what the turn records as the path.
    pub fn open(handle: &Path, display: PathBuf) -> io::Result<OpenedExe> {
        let file = std::fs::OpenOptions::new()
            .read(true)
            // O_NOCTTY: a terminal device never becomes our controlling
            // terminal (re-review N3); it is refused below anyway.
            .custom_flags(nix::libc::O_NONBLOCK | nix::libc::O_NOCTTY)
            .open(handle)?;
        let m = file.metadata()?;
        if !m.file_type().is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("{} is not a regular file", handle.display()),
            ));
        }
        Ok(OpenedExe {
            display,
            key: file_key(&m),
            file,
        })
    }

    /// SHA-256 of the open file's bytes.
    fn digest(&mut self) -> io::Result<[u8; 32]> {
        let mut hasher = Sha256::new();
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            match self.file.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => hasher.update(&buf[..n]),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
        Ok(hasher.finalize().into())
    }

    /// Whether the file changed while it was read.
    fn unchanged(&self) -> bool {
        self.file.metadata().is_ok_and(|m| file_key(&m) == self.key)
    }
}

/// Cached entries at most; the cache is emptied when full.
const CACHE_MAX: usize = 1024;

/// SHA-256 of executables, cached by (device, inode, size, mtime, ctime);
/// any change to those re-hashes (Q2).
pub struct ExeHasher {
    cache: HashMap<FileKey, [u8; 32]>,
    reads: u64,
}

impl ExeHasher {
    pub fn new() -> ExeHasher {
        ExeHasher {
            cache: HashMap::new(),
            reads: 0,
        }
    }

    /// The hash of the regular file at `path` (anything else is an error,
    /// never read).
    pub fn hash(&mut self, path: &Path) -> io::Result<[u8; 32]> {
        let mut o = OpenedExe::open(path, path.to_path_buf())?;
        if let Some(h) = self.cached(&o) {
            return Ok(h);
        }
        let h = o.digest()?;
        self.remember(&o, h);
        Ok(h)
    }

    /// Number of times a file was read and hashed (cache misses).
    pub fn reads(&self) -> u64 {
        self.reads
    }

    fn cached(&self, o: &OpenedExe) -> Option<[u8; 32]> {
        self.cache.get(&o.key).copied()
    }

    /// Count a read; cache its hash unless the file changed meanwhile.
    fn remember(&mut self, o: &OpenedExe, h: [u8; 32]) {
        self.reads += 1;
        if o.unchanged() {
            if self.cache.len() >= CACHE_MAX {
                self.cache.clear();
            }
            self.cache.insert(o.key, h);
        }
    }
}

impl Default for ExeHasher {
    fn default() -> Self {
        ExeHasher::new()
    }
}

/// Hash `o` with a shared cache, holding the lock only for the lookup and
/// the insert, never while reading the file (review H1).
pub fn hash_shared(cache: &Mutex<ExeHasher>, mut o: OpenedExe) -> io::Result<[u8; 32]> {
    if let Some(h) = cache.lock().ok().and_then(|c| c.cached(&o)) {
        return Ok(h);
    }
    let h = o.digest()?;
    if let Ok(mut c) = cache.lock() {
        c.remember(&o, h);
    }
    Ok(h)
}

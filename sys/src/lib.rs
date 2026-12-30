//! OS calls that need `unsafe` (specs/D1 design "Dependencies", decision 052).
//!
//! The only crate allowed `unsafe`; every block gets a `// SAFETY:` comment
//! (enforced by clippy's `undocumented_unsafe_blocks`).
#![deny(unsafe_op_in_unsafe_fn)]

pub mod presence;
pub mod signals;

use std::io;
use std::path::PathBuf;

/// The executable file the process `pid` is running: `proc_pidpath` on
/// macOS, `/proc/<pid>/exe` on Linux. An error for a pid that does not exist
/// (or cannot be read), and for pid 0.
pub fn exe_path(pid: u32) -> io::Result<PathBuf> {
    if pid == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "pid 0 has no executable",
        ));
    }
    imp::exe_path(pid)
}

#[cfg(target_os = "macos")]
mod imp {
    use std::ffi::OsString;
    use std::io;
    use std::os::unix::ffi::OsStringExt;
    use std::path::PathBuf;

    pub fn exe_path(pid: u32) -> io::Result<PathBuf> {
        let pid = libc::c_int::try_from(pid)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "pid out of range"))?;
        let size = usize::try_from(libc::PROC_PIDPATHINFO_MAXSIZE).unwrap_or(4096);
        let mut buf = vec![0u8; size];
        let len = u32::try_from(buf.len()).unwrap_or(u32::MAX);
        // SAFETY: `buf` is a live, exclusively borrowed allocation of
        // `buf.len()` bytes, and `len` is at most `buf.len()`. `proc_pidpath`
        // writes at most `len` bytes into it and keeps no pointer after it
        // returns. `pid` is a plain integer; an unknown pid is an error return.
        let n = unsafe { libc::proc_pidpath(pid, buf.as_mut_ptr().cast(), len) };
        if n <= 0 {
            let e = io::Error::last_os_error();
            return Err(if e.raw_os_error() == Some(0) {
                io::Error::new(
                    io::ErrorKind::NotFound,
                    format!("no executable for pid {pid}"),
                )
            } else {
                e
            });
        }
        let n = usize::try_from(n).unwrap_or(0).min(buf.len());
        buf.truncate(n);
        Ok(PathBuf::from(OsString::from_vec(buf)))
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use std::io;
    use std::path::PathBuf;

    pub fn exe_path(pid: u32) -> io::Result<PathBuf> {
        std::fs::read_link(format!("/proc/{pid}/exe"))
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
mod imp {
    use std::io;
    use std::path::PathBuf;

    pub fn exe_path(_pid: u32) -> io::Result<PathBuf> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "exe_path: macOS and Linux only (D1, Q9)",
        ))
    }
}

/// Set the system append-only flag (`SF_APPEND`, `chflags sappnd`) on
/// `path`, keeping its other flags (specs/D2a R5). Only root can set it; a
/// non-root caller gets the OS error (EPERM). Not macOS: `Unsupported`.
pub fn set_system_append_only(path: &std::path::Path) -> io::Result<()> {
    flags::set_system_append_only(path)
}

/// Whether `path` has the system append-only flag (`SF_APPEND`). The user
/// flag `uappnd` does not count. An error when `path` cannot be read.
pub fn has_system_append_only(path: &std::path::Path) -> io::Result<bool> {
    flags::has_system_append_only(path)
}

#[cfg(target_os = "macos")]
mod flags {
    use std::ffi::CString;
    use std::io;
    use std::os::macos::fs::MetadataExt;
    use std::os::unix::ffi::OsStrExt;
    use std::path::Path;

    pub fn has_system_append_only(path: &Path) -> io::Result<bool> {
        let flags = std::fs::metadata(path)?.st_flags();
        Ok(flags & libc::SF_APPEND != 0)
    }

    pub fn set_system_append_only(path: &Path) -> io::Result<()> {
        let flags = std::fs::metadata(path)?.st_flags();
        let c = CString::new(path.as_os_str().as_bytes())
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "path has a NUL byte"))?;
        // SAFETY: `c` is a valid NUL-terminated C string that outlives the
        // call; `chflags` only reads it and keeps no pointer after returning.
        // The flags are a plain integer: the file's current flags plus
        // SF_APPEND.
        let r = unsafe { libc::chflags(c.as_ptr(), flags | libc::SF_APPEND) };
        if r == 0 {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod flags {
    use std::io;
    use std::path::Path;

    pub fn has_system_append_only(path: &Path) -> io::Result<bool> {
        std::fs::metadata(path)?;
        Ok(false)
    }

    pub fn set_system_append_only(path: &Path) -> io::Result<()> {
        std::fs::metadata(path)?;
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "system append-only flag: macOS only for now (D2a R18)",
        ))
    }
}

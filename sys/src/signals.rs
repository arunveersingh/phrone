//! specs/D1s R14-R16 (decision 079): wait for SIGTERM or SIGINT with
//! `sigwait`, soundly.
//!
//! `nix` 0.29's `SigSet::wait` treats only -1 as an error, but `sigwait`
//! returns the error number itself, so on an error it reads a signal number
//! that was never written (review finding 1). Here the number is initialised
//! before each call, EINTR and a number outside the set mean "wait again",
//! and any other error is returned.
//!
//! The caller blocks both signals first (in `phroned`, with `nix`); a signal
//! that is not blocked takes its default action instead of reaching `sigwait`.

use std::io;

/// A signal that asks the daemon to stop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StopSignal {
    /// SIGTERM (`kill`, a service manager).
    Term,
    /// SIGINT (Ctrl-C).
    Int,
}

impl StopSignal {
    /// `SIGTERM` or `SIGINT`.
    pub fn name(self) -> &'static str {
        match self {
            StopSignal::Term => "SIGTERM",
            StopSignal::Int => "SIGINT",
        }
    }
}

/// R14-R16: block until SIGTERM or SIGINT (blocked by the caller) arrives.
pub fn wait_stop_signal() -> io::Result<StopSignal> {
    imp::wait_stop_signal()
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
mod imp {
    use super::StopSignal;
    use std::io;

    fn stop_set() -> libc::sigset_t {
        // SAFETY: `sigset_t` is a plain C value (an integer or an array of
        // integers); all-zero bytes are a valid value, and `sigemptyset`
        // below gives it its defined empty state before any use.
        let mut set: libc::sigset_t = unsafe { std::mem::zeroed() };
        // SAFETY: `set` is a live, exclusively borrowed `sigset_t`;
        // `sigemptyset` and `sigaddset` only write within it. SIGTERM and
        // SIGINT are valid signal numbers, so neither call can fail.
        unsafe {
            libc::sigemptyset(&mut set);
            libc::sigaddset(&mut set, libc::SIGTERM);
            libc::sigaddset(&mut set, libc::SIGINT);
        }
        set
    }

    pub fn wait_stop_signal() -> io::Result<StopSignal> {
        let set = stop_set();
        loop {
            // R15: initialised, so a return that does not write it is read
            // as "no signal" (0 is not a signal number).
            let mut sig: libc::c_int = 0;
            // SAFETY: `set` is an initialised `sigset_t` that outlives the
            // call, and `sig` is a live, exclusively borrowed `c_int`.
            // `sigwait` reads `set`, writes at most `sig`, and keeps no
            // pointer after it returns.
            let r = unsafe { libc::sigwait(&set, &mut sig) };
            match r {
                0 if sig == libc::SIGTERM => return Ok(StopSignal::Term),
                0 if sig == libc::SIGINT => return Ok(StopSignal::Int),
                // R15: nothing that is ours came; wait again.
                0 => continue,
                libc::EINTR => continue,
                // R16: a lasting error is returned, never spun on.
                e => return Err(io::Error::from_raw_os_error(e)),
            }
        }
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
mod imp {
    use super::StopSignal;
    use std::io;

    pub fn wait_stop_signal() -> io::Result<StopSignal> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "wait_stop_signal: macOS and Linux only (D1, Q9)",
        ))
    }
}

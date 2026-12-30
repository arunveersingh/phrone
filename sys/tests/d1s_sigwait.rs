//! specs/D1s design §7 (decision 079): `phrone_sys::signals::wait_stop_signal`
//! with real signals (R14).
//!
//! `harness = false` (sys/Cargo.toml): `main` blocks SIGTERM and SIGINT
//! while it is the only thread, so every later thread inherits the block and
//! a process-directed signal stays pending for `sigwait` instead of taking
//! its default action. The checks run in order; the first failure prints why
//! and exits 1. Command-line arguments (cargo's filters, `--list`) are
//! ignored.
//!
//! R15 / R16 cannot be forced from a test (no portable way to make `sigwait`
//! return EINTR, a foreign signal number, or EINVAL): design §7 leaves them
//! to review and the mutation run.

#[cfg(any(target_os = "macos", target_os = "linux"))]
mod unix {
    use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
    use std::thread;
    use std::time::Duration;

    use phrone_sys::signals::{StopSignal, wait_stop_signal};

    const WAIT: Duration = Duration::from_secs(5);
    const QUIET: Duration = Duration::from_millis(300);

    fn fail(check: &str, why: String) -> ! {
        println!("{check}: FAILED: {why}");
        eprintln!("d1s_sigwait: {check}: {why}");
        std::process::exit(1);
    }

    fn ok(check: &str) {
        println!("{check}: ok");
    }

    /// Blocks SIGTERM and SIGINT in the calling thread (and so in every
    /// thread it starts later).
    fn block_stop_signals() {
        // SAFETY: `sigset_t` is a plain C type for which all-zero bytes are a
        // valid value; it is fully initialised by `sigemptyset` below before
        // any other use.
        let mut set: libc::sigset_t = unsafe { std::mem::zeroed() };
        // SAFETY: `set` is a valid, writable `sigset_t` owned by this frame;
        // SIGTERM and SIGINT are valid signal numbers. The calls only write
        // to `set`.
        let r = unsafe {
            libc::sigemptyset(&mut set);
            let a = libc::sigaddset(&mut set, libc::SIGTERM);
            let b = libc::sigaddset(&mut set, libc::SIGINT);
            a | b
        };
        if r != 0 {
            fail(
                "block",
                format!("sigaddset: {}", std::io::Error::last_os_error()),
            );
        }
        // SAFETY: `set` is an initialised `sigset_t`; a null old-set pointer
        // is allowed by POSIX. `main` is the only thread at this point, so
        // no other thread can observe a half-changed mask.
        let r = unsafe { libc::pthread_sigmask(libc::SIG_BLOCK, &set, std::ptr::null_mut()) };
        if r != 0 {
            fail(
                "block",
                format!("pthread_sigmask: {}", std::io::Error::from_raw_os_error(r)),
            );
        }
        // Review note 1: a parent that ignores SIGINT or SIGTERM (a shell
        // running the test in the background, `nohup`) passes SIG_IGN on, and
        // POSIX discards an ignored signal even while it is blocked, so it
        // would never reach `sigwait`. Both are blocked now, so setting their
        // disposition back to the default cannot terminate the process.
        for sig in [libc::SIGTERM, libc::SIGINT] {
            // SAFETY: `sig` is a valid signal number and SIG_DFL a valid
            // disposition; `signal` installs no Rust code as a handler.
            let prev = unsafe { libc::signal(sig, libc::SIG_DFL) };
            if prev == libc::SIG_ERR {
                fail(
                    "block",
                    format!(
                        "signal({sig}, SIG_DFL): {}",
                        std::io::Error::last_os_error()
                    ),
                );
            }
        }
    }

    /// Sends `sig` to the whole process (process-directed, as `kill` from a
    /// service manager would).
    fn send(check: &str, sig: libc::c_int) {
        // SAFETY: `getpid` has no preconditions; `kill` with our own pid and
        // a valid signal number only queues the signal, which every thread
        // has blocked, so no default action runs.
        let r = unsafe { libc::kill(libc::getpid(), sig) };
        if r != 0 {
            fail(
                check,
                format!("kill({sig}): {}", std::io::Error::last_os_error()),
            );
        }
    }

    /// Runs one `wait_stop_signal()` on a helper thread; the result arrives
    /// on the returned receiver.
    fn wait_on_thread() -> Receiver<std::io::Result<StopSignal>> {
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let _ = tx.send(wait_stop_signal());
        });
        rx
    }

    fn expect_one(check: &str, rx: &Receiver<std::io::Result<StopSignal>>) -> StopSignal {
        match rx.recv_timeout(WAIT) {
            Ok(Ok(s)) => s,
            Ok(Err(e)) => fail(check, format!("wait_stop_signal returned Err: {e}")),
            Err(RecvTimeoutError::Timeout) => fail(check, format!("no return within {WAIT:?}")),
            Err(RecvTimeoutError::Disconnected) => {
                fail(check, "the waiting thread ended without a result".into())
            }
        }
    }

    fn expect_signal(check: &str, rx: &Receiver<std::io::Result<StopSignal>>, want: StopSignal) {
        let got = expect_one(check, rx);
        if got != want {
            fail(check, format!("got {got:?}, want {want:?}"));
        }
    }

    pub fn run() {
        // First: no other thread exists yet.
        block_stop_signals();
        ok("block");

        // R14: the type moved here from phroned, its names with it (the
        // mutation run of phrone-sys runs only phrone-sys's tests).
        let c = "names";
        for (s, want) in [(StopSignal::Term, "SIGTERM"), (StopSignal::Int, "SIGINT")] {
            if s.name() != want {
                fail(c, format!("{s:?}.name() = {:?}, want {want:?}", s.name()));
            }
        }
        ok(c);

        // SIGTERM to the process → Ok(Term).
        let c = "sigterm gives Term";
        send(c, libc::SIGTERM);
        expect_signal(c, &wait_on_thread(), StopSignal::Term);
        ok(c);

        // SIGINT to the process → Ok(Int).
        let c = "sigint gives Int";
        send(c, libc::SIGINT);
        expect_signal(c, &wait_on_thread(), StopSignal::Int);
        ok(c);

        // Two signals pending before the first call → two calls return both,
        // in either order; nothing lost.
        let c = "two pending signals both returned";
        send(c, libc::SIGTERM);
        send(c, libc::SIGINT);
        let first = expect_one(c, &wait_on_thread());
        let second = expect_one(c, &wait_on_thread());
        let both = matches!(
            (first, second),
            (StopSignal::Term, StopSignal::Int) | (StopSignal::Int, StopSignal::Term)
        );
        if !both {
            fail(
                c,
                format!("got {first:?} then {second:?}, want Term and Int in either order"),
            );
        }
        ok(c);

        // Returns only after a signal: nothing is pending now, so the call
        // must still be waiting after 300 ms; then SIGTERM releases it.
        let c = "returns only after a signal";
        let rx = wait_on_thread();
        match rx.recv_timeout(QUIET) {
            Err(RecvTimeoutError::Timeout) => {}
            Ok(v) => fail(c, format!("returned {v:?} before any signal was sent")),
            Err(RecvTimeoutError::Disconnected) => {
                fail(c, "the waiting thread ended without a result".into())
            }
        }
        send(c, libc::SIGTERM);
        expect_signal(c, &rx, StopSignal::Term);
        ok(c);
    }
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn main() {
    unix::run();
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn main() {
    println!("d1s_sigwait: skipped (macOS and Linux only; design §7)");
}

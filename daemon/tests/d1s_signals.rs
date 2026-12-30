//! specs/D1s design §4: `signals::install` with real signals (R1, R2).
//!
//! `harness = false` (daemon/Cargo.toml): `main` must be the only thread
//! when it calls `install`, so every later thread inherits the block and a
//! process-directed SIGTERM cannot take its default action. The checks run
//! in order; the first failure prints why and exits 1. Command-line
//! arguments (cargo's filters, `--skip`, `--list`) are ignored.
//!
//! R3 (the error paths) cannot be forced without failing `pthread_sigmask`
//! or `thread::spawn`; design §4 leaves it to review.

use std::sync::Mutex;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::Duration;

use nix::sys::signal::{SigSet, Signal, kill};
use nix::unistd::getpid;
use phroned::signals::{self, StopSignal};

const WAIT: Duration = Duration::from_secs(2);

fn fail(check: &str, why: String) -> ! {
    println!("{check}: FAILED: {why}");
    eprintln!("d1s_signals: {check}: {why}");
    std::process::exit(1);
}

fn ok(check: &str) {
    println!("{check}: ok");
}

fn send(check: &str, s: Signal) {
    if let Err(e) = kill(getpid(), s) {
        fail(check, format!("kill({s:?}): {e}"));
    }
}

/// Nothing more arrives on `rx` within `d`.
fn quiet<T: std::fmt::Debug>(check: &str, what: &str, rx: &Receiver<T>, d: Duration) {
    match rx.recv_timeout(d) {
        Err(RecvTimeoutError::Timeout) => {}
        Ok(v) => fail(check, format!("unexpected {v:?} on {what}")),
        Err(RecvTimeoutError::Disconnected) => fail(check, format!("{what} closed")),
    }
}

fn main() {
    // First statement: no other thread exists yet (R1).
    let (later_tx, later_rx) = mpsc::channel::<StopSignal>();
    let later_tx = Mutex::new(later_tx);
    let stop = match signals::install(Box::new(move |s| {
        if let Ok(tx) = later_tx.lock() {
            let _ = tx.send(s);
        }
    })) {
        Ok(rx) => rx,
        Err(e) => fail("install", format!("install returned an error: {e}")),
    };
    ok("install returns");

    // R1: the calling thread and a thread started afterwards have SIGTERM
    // and SIGINT blocked.
    let check = "r1_mask_inherited_by_later_thread";
    let blocked = |m: &SigSet| m.contains(Signal::SIGTERM) && m.contains(Signal::SIGINT);
    match SigSet::thread_get_mask() {
        Ok(m) if blocked(&m) => {}
        Ok(_) => fail(check, "the calling thread does not block both".into()),
        Err(e) => fail(check, format!("thread_get_mask on main: {e}")),
    }
    let later = std::thread::spawn(move || {
        SigSet::thread_get_mask()
            .map(|m| blocked(&m))
            .map_err(|e| e.to_string())
    })
    .join();
    match later {
        Ok(Ok(true)) => ok(check),
        Ok(Ok(false)) => fail(
            check,
            "a thread started after install does not block SIGTERM and SIGINT".into(),
        ),
        Ok(Err(e)) => fail(check, format!("thread_get_mask in the later thread: {e}")),
        Err(_) => fail(check, "the later thread panicked".into()),
    }

    // R1, R2: the first SIGTERM is sent on the receiver; the process lives.
    let check = "r2_first_sigterm_on_receiver";
    send(check, Signal::SIGTERM);
    match stop.recv_timeout(WAIT) {
        Ok(StopSignal::Term) => {}
        Ok(other) => fail(check, format!("got {other:?}, want Term")),
        Err(e) => fail(
            check,
            format!("no signal on the receiver within {WAIT:?}: {e:?}"),
        ),
    }
    // The first signal does not also go to `on_later`.
    quiet(check, "on_later", &later_rx, Duration::from_millis(300));
    ok(check);

    // R2: every later signal calls `on_later` and is not sent. SIGINT is
    // sent only after `on_later` saw SIGTERM, so the order is fixed.
    let check = "r2_later_signals_call_on_later";
    send(check, Signal::SIGTERM);
    match later_rx.recv_timeout(WAIT) {
        Ok(StopSignal::Term) => {}
        Ok(other) => fail(check, format!("on_later got {other:?}, want Term")),
        Err(e) => fail(check, format!("on_later not called within {WAIT:?}: {e:?}")),
    }
    send(check, Signal::SIGINT);
    match later_rx.recv_timeout(WAIT) {
        Ok(StopSignal::Int) => {}
        Ok(other) => fail(check, format!("on_later got {other:?}, want Int")),
        Err(e) => fail(check, format!("on_later not called within {WAIT:?}: {e:?}")),
    }
    quiet(check, "the receiver", &stop, Duration::from_millis(500));
    quiet(check, "on_later", &later_rx, Duration::from_millis(100));
    ok(check);

    // StopSignal::name (design §1), used in the binary's messages (R9, R10).
    let check = "stop_signal_names";
    if StopSignal::Term.name() != "SIGTERM" || StopSignal::Int.name() != "SIGINT" {
        fail(
            check,
            format!(
                "names {:?} / {:?}",
                StopSignal::Term.name(),
                StopSignal::Int.name()
            ),
        );
    }
    ok(check);

    println!("d1s_signals: all checks ok");
}

//! specs/D1s design §4: `Running::run_until` (R4-R7), in process.
//!
//! No socket is bound (`Daemon::start_unbound`) and no real signal is sent:
//! a plain `mpsc` channel of `StopSignal` stands in for the signal thread
//! (design §3: the default harness must never call `signals::install`).

mod common;

use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::time::{Duration, Instant};

use common::*;
use phroned::signals::StopSignal;
use phroned::{Ended, Running, StartError};

/// Generous: a correct `run_until` returns in well under a second.
const LIMIT: Duration = Duration::from_secs(10);

/// Take the daemon out of the fixture (every `Conn` closed first).
fn take(fx: &mut Fx) -> Running {
    let r = fx.running.take().expect("daemon is running");
    Arc::try_unwrap(r).unwrap_or_else(|_| panic!("a connection thread still holds the daemon"))
}

/// Run `run_until` on its own thread; the result arrives on the receiver,
/// so a hang fails the test instead of hanging it.
fn run_in_thread(r: Running, stop: Receiver<StopSignal>) -> Receiver<Ended> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let ended = r.run_until(&stop);
        let _ = tx.send(ended);
    });
    rx
}

fn ended_within(rx: &Receiver<Ended>, d: Duration) -> Ended {
    match rx.recv_timeout(d) {
        Ok(e) => e,
        Err(e) => panic!("run_until did not return within {d:?}: {e:?}"),
    }
}

/// Asserts `run_until` has not returned yet.
fn still_running(rx: &Receiver<Ended>, what: &str) {
    match rx.try_recv() {
        Err(TryRecvError::Empty) => {}
        Ok(e) => panic!("{what}: run_until returned early with {e:?}"),
        Err(TryRecvError::Disconnected) => panic!("{what}: the run_until thread panicked"),
    }
}

fn signal_channel() -> (Sender<StopSignal>, Receiver<StopSignal>) {
    mpsc::channel()
}

// R4: a signal on the channel ends `run_until` with `Ended::Signal`, only
// after the signal, and the clean stop has run (the lock is free).
#[test]
fn d1s_r4_signal_on_channel_ends_with_signal() {
    let mut fx = Fx::new();
    let r = take(&mut fx);
    let (tx, stop) = signal_channel();
    let ended = run_in_thread(r, stop);
    std::thread::sleep(Duration::from_millis(300));
    still_running(&ended, "no signal sent yet");
    tx.send(StopSignal::Term).expect("send");
    assert_eq!(ended_within(&ended, LIMIT), Ended::Signal(StopSignal::Term));
    // The clean stop released the lock before returning.
    match fx.try_start() {
        Ok(r) => r.stop(),
        Err(e) => panic!("the lock is still held after run_until returned: {e:?}"),
    }
}

// R4: SIGINT is reported as `Int`, not folded into `Term`.
#[test]
fn d1s_r4_int_is_reported_as_int() {
    let mut fx = Fx::new();
    let r = take(&mut fx);
    let (tx, stop) = signal_channel();
    let ended = run_in_thread(r, stop);
    tx.send(StopSignal::Int).expect("send");
    assert_eq!(ended_within(&ended, LIMIT), Ended::Signal(StopSignal::Int));
}

// R5: a signal already waiting when `run_until` is called is seen at once
// (R5 allows 200 ms; asserted within 1 s, clean stop included, so the test
// is not load-sensitive).
#[test]
fn d1s_r5_signal_already_waiting_is_seen_at_once() {
    let mut fx = Fx::new();
    let r = take(&mut fx);
    let (tx, stop) = signal_channel();
    tx.send(StopSignal::Term).expect("send");
    let t0 = Instant::now();
    let ended = run_in_thread(r, stop);
    let got = ended_within(&ended, LIMIT);
    let took = t0.elapsed();
    assert_eq!(got, Ended::Signal(StopSignal::Term));
    assert!(
        took < Duration::from_secs(1),
        "a waiting signal took {took:?} to end run_until"
    );
    drop(tx);
}

// R4: the writer ending on its own ends `run_until` with `WriterStopped`
// while the signal channel is open and silent.
#[test]
fn d1s_r4_writer_ending_ends_with_writer_stopped() {
    let mut fx = Fx::new();
    let r = take(&mut fx);
    let (tx, stop) = signal_channel();
    r.stop_writer();
    let ended = run_in_thread(r, stop);
    assert_eq!(ended_within(&ended, LIMIT), Ended::WriterStopped);
    drop(tx);
    match fx.try_start() {
        Ok(r) => r.stop(),
        Err(e) => panic!("the lock is still held after WriterStopped: {e:?}"),
    }
}

// R6: with the sender gone, `run_until` does not return (no `Signal`)
// while the writer runs; it returns `WriterStopped` once the writer ends.
// The `testing` seam `writer_stop` (design §4, amended) is taken before
// `run_until`, which consumes the `Running`.
#[test]
fn d1s_r6_closed_sender_waits_for_the_writer() {
    let mut fx = Fx::new();
    let r = take(&mut fx);
    let writer = r.writer_stop();
    let (tx, stop) = signal_channel();
    drop(tx);
    let ended = run_in_thread(r, stop);
    std::thread::sleep(Duration::from_millis(300));
    still_running(&ended, "sender gone, writer alive");
    writer.stop();
    assert_eq!(ended_within(&ended, LIMIT), Ended::WriterStopped);
}

// R7: while `run_until` runs the lock is held (a second daemon gets
// `AlreadyRunning`); after it returns a second daemon starts.
#[test]
fn d1s_r7_lock_free_after_run_until() {
    let mut fx = Fx::new();
    let r = take(&mut fx);
    let (tx, stop) = signal_channel();
    let ended = run_in_thread(r, stop);
    match fx.try_start() {
        Err(StartError::AlreadyRunning) => {}
        Err(e) => panic!("expected AlreadyRunning while run_until runs, got {e:?}"),
        Ok(_) => panic!("a second daemon started while run_until runs"),
    }
    still_running(&ended, "before the signal");
    tx.send(StopSignal::Term).expect("send");
    assert_eq!(ended_within(&ended, LIMIT), Ended::Signal(StopSignal::Term));
    match fx.try_start() {
        Ok(r) => r.stop(),
        Err(e) => panic!("second daemon refused after run_until returned: {e:?}"),
    }
}

// R7: every turn answered 201 before the stop is in turns.db, and the
// chain verifies.
#[test]
fn d1s_r7_answered_turns_are_in_turns_db() {
    let mut fx = Fx::new();
    {
        let mut c = fx.conn();
        c.stored(&turn_body("d1s-t1", "cc", "s1", "owner", "first"));
        c.stored(&turn_body("d1s-t2", "cc", "s1", "owner", "second"));
        c.close();
    }
    let r = take(&mut fx);
    let (tx, stop) = signal_channel();
    let ended = run_in_thread(r, stop);
    tx.send(StopSignal::Term).expect("send");
    assert_eq!(ended_within(&ended, LIMIT), Ended::Signal(StopSignal::Term));

    let tl = open_turnlog(&fx.home);
    tl.store()
        .verify()
        .unwrap_or_else(|e| panic!("turns.db chain does not verify: {e:?}"));
    let ids: Vec<String> = tl
        .turns()
        .unwrap_or_else(|e| panic!("turns: {e:?}"))
        .into_iter()
        .map(|t| t.turn_id)
        .collect();
    assert_eq!(ids, vec!["d1s-t1".to_string(), "d1s-t2".to_string()]);
}

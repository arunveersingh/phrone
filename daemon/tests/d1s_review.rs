//! specs/D1s review regression tests.

mod common;

use std::sync::Arc;
use std::sync::mpsc;
use std::time::Duration;

use common::*;
use phroned::signals::StopSignal;
use phroned::{Ended, Running};

fn take(fx: &mut Fx) -> Running {
    let r = fx.running.take().expect("daemon is running");
    Arc::try_unwrap(r).unwrap_or_else(|_| panic!("a connection thread still holds the daemon"))
}

// Review finding 2: a writer that has already ended outranks a signal
// waiting at the same time, so the binary exits 1 (R11) and a writer
// panic is never reported as a clean stop.
#[test]
fn d1s_review2_ended_writer_outranks_a_waiting_signal() {
    let mut fx = Fx::new();
    let r = take(&mut fx);
    r.writer_stop().stop();
    // The writer ends on its Stop job; give it ample time.
    std::thread::sleep(Duration::from_millis(1500));
    let (tx, stop) = mpsc::channel();
    tx.send(StopSignal::Term).expect("send");
    let (done_tx, done) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = done_tx.send(r.run_until(&stop));
    });
    let ended = done
        .recv_timeout(Duration::from_secs(10))
        .expect("run_until returns");
    assert_eq!(ended, Ended::WriterStopped);
}

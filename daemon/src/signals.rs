//! specs/D1s R1-R3: SIGTERM and SIGINT, taken synchronously.
//!
//! No signal handler runs. [`install`] blocks both signals on the calling
//! thread (every thread started later inherits the block) and starts one
//! thread, `phroned-signals`, that waits for them with `sigwait`. The first
//! one is sent on the returned channel; every later one goes to `on_later`.
//! Call it before any other thread of the process starts.

use std::sync::mpsc::{self, Receiver};

use nix::sys::signal::{SigSet, SigmaskHow, Signal};
use phrone_sys::signals::wait_stop_signal;

/// specs/D1s R14 (decision 079): defined in `phrone-sys`, re-exported here.
pub use phrone_sys::signals::StopSignal;

fn stop_set() -> SigSet {
    let mut set = SigSet::empty();
    set.add(Signal::SIGTERM);
    set.add(Signal::SIGINT);
    set
}

/// R1-R3: block SIGTERM and SIGINT here and start the signal thread.
pub fn install(on_later: Box<dyn Fn(StopSignal) + Send>) -> Result<Receiver<StopSignal>, String> {
    let set = stop_set();
    let old = set
        .thread_swap_mask(SigmaskHow::SIG_BLOCK)
        .map_err(|e| format!("block SIGTERM and SIGINT: {e}"))?;
    let (tx, rx) = mpsc::channel();
    let spawned = std::thread::Builder::new()
        .name("phroned-signals".into())
        .spawn(move || {
            let mut first = true;
            loop {
                // R17: the sound wait in phrone-sys, never nix's
                // `SigSet::wait` (review finding 1).
                let s = match wait_stop_signal() {
                    Ok(s) => s,
                    Err(e) => {
                        eprintln!("phroned: the signal thread stopped: sigwait: {e}");
                        return;
                    }
                };
                if first {
                    first = false;
                    // A receiver that is gone only means nobody waits.
                    let _ = tx.send(s);
                } else {
                    on_later(s);
                }
            }
        });
    match spawned {
        Ok(_) => Ok(rx),
        Err(e) => {
            // R3: nothing is left blocked by a failed install.
            let _ = old.thread_set_mask();
            Err(format!("start the signal thread: {e}"))
        }
    }
}

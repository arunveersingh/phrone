//! `phrone`: the hook shim binary (specs/D2 design §1.2, `main.rs`).
//!
//! R2: whatever happens, exit status 0 and nothing on stdout (a host may
//! hand stdout to the agent); one `phrone:` line on stderr exactly when the
//! turn is lost or the command line is wrong.
#![forbid(unsafe_code)]

use std::io::{Read, Write};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Instant;

use phrone_cli::{
    Outcome, STDIN_LIMIT, USAGE, capture_default, lost_before_text, parse_args, report_line,
};
use phrone_core::spool::MAX_BODY;

fn say(line: &str) {
    // A closed stderr must not fail the hook either.
    let _ = writeln!(std::io::stderr(), "{line}");
}

/// Up to MAX_BODY + 1 bytes of stdin (more is `too-large` without reading
/// on), ended within `STDIN_LIMIT` of `started` (decision 054 §2). The read
/// runs on a helper thread; if it has not ended in time, the process exits
/// with that thread still blocked.
fn read_stdin(started: Instant) -> Result<Vec<u8>, StdinFail> {
    let read = || {
        let mut text = Vec::new();
        std::io::stdin()
            .lock()
            .take(MAX_BODY as u64 + 1)
            .read_to_end(&mut text)
            .map(|_| text)
    };
    let (tx, rx) = mpsc::channel();
    let spawned = std::thread::Builder::new()
        .name("stdin".into())
        .spawn(move || {
            let _ = tx.send(read());
        });
    if spawned.is_err() {
        // No thread: read here, without the bound, rather than lose the turn.
        return read().map_err(StdinFail::Unreadable);
    }
    match rx.recv_timeout(STDIN_LIMIT.saturating_sub(started.elapsed())) {
        Ok(r) => r.map_err(StdinFail::Unreadable),
        Err(RecvTimeoutError::Timeout) => Err(StdinFail::Timeout),
        // The reader thread panicked.
        Err(RecvTimeoutError::Disconnected) => Err(StdinFail::Unreadable(std::io::Error::other(
            "reader thread ended",
        ))),
    }
}

enum StdinFail {
    Unreadable(std::io::Error),
    Timeout,
}

fn run(started: Instant) {
    let mut args = Vec::new();
    for a in std::env::args_os().skip(1) {
        match a.into_string() {
            Ok(s) => args.push(s),
            Err(_) => {
                say(&format!("phrone: usage: an argument is not UTF-8; {USAGE}"));
                return;
            }
        }
    }
    let phrone_home = std::env::var("PHRONE_HOME").ok();
    let home = std::env::var("HOME").ok();
    let a = match parse_args(&args, phrone_home.as_deref(), home.as_deref()) {
        Ok(a) => a,
        Err(e) => {
            let e: String = e.chars().filter(|c| !c.is_control()).collect();
            say(&format!("phrone: usage: {e}; {USAGE}"));
            return;
        }
    };
    let text = match read_stdin(started) {
        Ok(t) => t,
        Err(fail) => {
            let o = match fail {
                // No mark (design §6): as before the bound.
                StdinFail::Unreadable(e) => Outcome::Lost {
                    reason: format!("stdin-unreadable:{:?}", e.kind()),
                },
                // Decision 054 §2: a loss mark, never any text.
                StdinFail::Timeout => lost_before_text(&a, "stdin-timeout"),
            };
            if let Some(l) = report_line(&o) {
                say(&l);
            }
            return;
        }
    };
    let o = capture_default(&a, &text);
    if let Some(l) = report_line(&o) {
        say(&l);
    }
}

fn main() {
    let started = Instant::now();
    // A panic must neither change the exit status nor print more than one
    // line (R2); capture is written not to panic, this is the backstop.
    std::panic::set_hook(Box::new(|_| {
        say("phrone: internal error; the turn may be lost")
    }));
    let _ = std::panic::catch_unwind(|| run(started));
    std::process::exit(0);
}

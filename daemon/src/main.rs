//! `phroned [--home <dir>] [--keystore-account <name>]` (specs/D1 design §1).
//!
//! The master key comes from the OS keystore (C2b; D1 supports no other
//! master, passphrase mode is follow-up D1p), service `phrone`, account
//! `master` unless `--keystore-account` names another (the simulator uses a
//! throwaway account so it never touches the owner's). Peers are read from
//! the OS. The expected shim is the `phrone` binary next to this one (Q2);
//! without it every caller is `unverified`.
#![forbid(unsafe_code)]

use std::path::PathBuf;
use std::process::ExitCode;

use phrone_core::keys::OsKeystoreMaster;
use phroned::peer::{ExeHasher, OsPeerSource};
use phroned::signals::{self, StopSignal};
use phroned::{Config, Daemon, Ended, StartError};

const USAGE: &str = "usage: phroned [--home <dir>] [--keystore-account <name>]";

fn main() -> ExitCode {
    let mut home: Option<PathBuf> = None;
    let mut account = String::from("master");
    let mut args = std::env::args_os().skip(1);
    while let Some(a) = args.next() {
        match a.to_str() {
            Some("--home") => match args.next() {
                Some(v) => home = Some(PathBuf::from(v)),
                None => return usage(),
            },
            Some("--keystore-account") => match args.next().and_then(|v| v.into_string().ok()) {
                Some(v) if !v.is_empty() => account = v,
                _ => return usage(),
            },
            Some("--help" | "-h") => {
                println!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            _ => return usage(),
        }
    }
    let home = match home
        .or_else(|| std::env::var_os("PHRONE_HOME").map(PathBuf::from))
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".phrone")))
    {
        Some(h) => h,
        None => {
            eprintln!("phroned: no --home, $PHRONE_HOME or $HOME");
            return ExitCode::from(2);
        }
    };
    // specs/D1s R8: before anything that may start a thread, so every
    // thread inherits the blocked SIGTERM and SIGINT.
    let stop = match signals::install(Box::new(|s: StopSignal| {
        // R10: a second signal, while the clean stop runs or while the
        // daemon is still starting (review finding 3).
        eprintln!("phroned: second {}: exiting now", s.name());
        std::process::exit(1)
    })) {
        Ok(rx) => rx,
        Err(e) => {
            eprintln!("phroned: cannot install the signal thread: {e}");
            return ExitCode::from(1);
        }
    };
    let master = match OsKeystoreMaster::load_or_create("phrone", &account) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("phroned: cannot load the master key from the OS keystore: {e:?}");
            return ExitCode::from(1);
        }
    };
    let expected_shim = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("phrone")))
        .filter(|p| p.is_file())
        .and_then(|p| ExeHasher::new().hash(&p).ok());
    if expected_shim.is_none() {
        eprintln!("phroned: no `phrone` shim next to this binary: every caller is unverified");
    }
    let cfg = Config {
        home,
        master: Box::new(master),
        peers: Box::new(OsPeerSource),
        expected_shim,
        cap: phroned::limits::DEFAULT_CAP,
        // specs/D2a: the system helper on macOS; elsewhere `unsupported`.
        anchor: if cfg!(target_os = "macos") {
            Some(phroned::anchor::AnchorConfig::system())
        } else {
            None
        },
    };
    match Daemon::start(cfg) {
        Ok(running) => {
            eprintln!("phroned: serving");
            match running.run_until(&stop) {
                // R9: a clean stop.
                Ended::Signal(s) => {
                    eprintln!("phroned: stopped on {}", s.name());
                    ExitCode::SUCCESS
                }
                // R11: the writer only ends by panicking (D1 design §6):
                // no half state, the next start replays.
                Ended::WriterStopped => {
                    eprintln!("phroned: the writer stopped");
                    ExitCode::from(1)
                }
            }
        }
        Err(e) => {
            eprintln!("phroned: {e}");
            match e {
                StartError::AlreadyRunning => ExitCode::from(3),
                _ => ExitCode::from(1),
            }
        }
    }
}

fn usage() -> ExitCode {
    eprintln!("{USAGE}");
    ExitCode::from(2)
}

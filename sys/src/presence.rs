//! The presence check (specs/R1a R9, R10; decisions 066, 068):
//! LocalAuthentication, policy `deviceOwnerAuthentication` (Touch ID, the
//! login password as fallback), through the objc2 crates. Only a system
//! reply with `ok = YES` passes; cancel, a wrong password, an error, no
//! reply within the limit all refuse. Other systems have no check.

use std::time::Duration;

/// The answer of one presence check.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Presence {
    Passed,
    Refused(String),
    Unavailable(String),
}

/// Whether the check can run here (R11): `Err` with the system's reason.
pub fn available() -> Result<(), String> {
    imp::available()
}

/// Ask the person at the machine (R9). `reason` is shown by the system;
/// after `limit` the request is invalidated and refused ("timeout").
pub fn check(reason: &str, limit: Duration) -> Presence {
    imp::check(reason, limit)
}

#[cfg(target_os = "macos")]
mod imp {
    use std::sync::mpsc;
    use std::time::Duration;

    use block2::RcBlock;
    use objc2::runtime::Bool;
    use objc2_foundation::{NSError, NSString};
    use objc2_local_authentication::{LAContext, LAPolicy};

    use super::Presence;

    const POLICY: LAPolicy = LAPolicy::DeviceOwnerAuthentication;

    pub fn available() -> Result<(), String> {
        // SAFETY: `+[LAContext new]` has no preconditions; it returns an
        // owned (retained) context.
        let ctx = unsafe { LAContext::new() };
        // SAFETY: `ctx` is a live context and `POLICY` a defined policy
        // value; the call only reads them.
        unsafe { ctx.canEvaluatePolicy_error(POLICY) }
            .map_err(|e| e.localizedDescription().to_string())
    }

    pub fn check(reason: &str, limit: Duration) -> Presence {
        // SAFETY: as in `available`.
        let ctx = unsafe { LAContext::new() };
        // SAFETY: as in `available`.
        if let Err(e) = unsafe { ctx.canEvaluatePolicy_error(POLICY) } {
            return Presence::Unavailable(e.localizedDescription().to_string());
        }
        let (tx, rx) = mpsc::channel::<(bool, String)>();
        let reply = RcBlock::new(move |ok: Bool, err: *mut NSError| {
            let why = if err.is_null() {
                String::new()
            } else {
                // SAFETY: a non-null `error` handed to the reply block is a
                // valid NSError for the block's duration (LocalAuthentication
                // contract); it is only read here.
                unsafe { (*err).localizedDescription() }.to_string()
            };
            let _ = tx.send((ok.as_bool(), why));
        });
        let text = NSString::from_str(reason);
        // SAFETY: `ctx`, `text` and `reply` are live for the call; the
        // framework retains the block for as long as it needs it, and the
        // block only sends on a channel (no borrowed state).
        unsafe { ctx.evaluatePolicy_localizedReason_reply(POLICY, &text, &reply) };
        match rx.recv_timeout(limit) {
            Ok((true, _)) => Presence::Passed,
            Ok((false, why)) if why.is_empty() => Presence::Refused("refused".into()),
            Ok((false, why)) => Presence::Refused(why),
            Err(_) => {
                // SAFETY: `ctx` is live; `invalidate` cancels its pending
                // evaluation (R1s: the probe's timeout path).
                unsafe { ctx.invalidate() };
                Presence::Refused("timeout".into())
            }
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    use std::time::Duration;

    use super::Presence;

    const NONE: &str = "no presence check on this system";

    pub fn available() -> Result<(), String> {
        Err(NONE.into())
    }

    pub fn check(_reason: &str, _limit: Duration) -> Presence {
        Presence::Unavailable(NONE.into())
    }
}

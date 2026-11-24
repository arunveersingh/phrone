//! Per-connection `SeqCheck`, the standing rule, and the fixed limits
//! (specs/D1 R4, R11, R13; design §6). The turn-id set and the per-session
//! counts live in `phrone_core::turnlog::TurnLog`, rebuilt at every open, so
//! they hold across restarts (R12, R13).

use std::time::Duration;

use phrone_core::turnlog::{Role, Standing};

/// A connection that sends nothing for this long is closed (R4).
pub const IDLE: Duration = Duration::from_secs(5);
/// Open connections at most; the next is answered `503 busy` (design §6).
pub const MAX_CONNECTIONS: usize = 64;
/// The decided per-session cap (decision 052 Q4).
pub const DEFAULT_CAP: u64 = 200;

/// The `Phrone-Seq` a connection expects next (R11).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SeqCheck {
    next: u64,
}

impl Default for SeqCheck {
    fn default() -> Self {
        SeqCheck::new()
    }
}

impl SeqCheck {
    /// A new connection expects 1.
    pub fn new() -> SeqCheck {
        SeqCheck { next: 1 }
    }

    pub fn expected(&self) -> u64 {
        self.next
    }

    /// Whether the `Phrone-Seq` values of a request are exactly one
    /// canonical decimal equal to the expected number. Changes nothing.
    pub fn accepts(&self, values: &[&str]) -> bool {
        let [v] = values else {
            return false;
        };
        let canonical = !v.is_empty()
            && v.bytes().all(|b| b.is_ascii_digit())
            && (v.len() == 1 || !v.starts_with('0'));
        canonical && v.parse::<u64>().is_ok_and(|n| n == self.next)
    }

    /// Move on after a stored write (only then, R11).
    pub fn advance(&mut self) {
        self.next = self.next.saturating_add(1);
    }
}

/// The standing of a new turn (design §3 step 6): agent turns are `Agent`;
/// an owner turn from a caller that is not verified is `Unverified`; an
/// owner turn in a session that already has `cap` `HumanObserved` owner
/// turns is `OverCap`; else `HumanObserved`.
pub fn standing_for(role: Role, verified: bool, owner_turns: u64, cap: u64) -> Standing {
    match role {
        Role::Agent => Standing::Agent,
        Role::Owner if !verified => Standing::Unverified,
        Role::Owner if owner_turns >= cap => Standing::OverCap,
        Role::Owner => Standing::HumanObserved,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seq_values() {
        let mut s = SeqCheck::new();
        assert!(s.accepts(&["1"]));
        for bad in [
            &[][..],
            &["0"],
            &["2"],
            &["01"],
            &["+1"],
            &["1", "1"],
            &[""],
            &["1 "],
        ] {
            assert!(!s.accepts(bad), "{bad:?}");
        }
        s.advance();
        assert_eq!(s.expected(), 2);
        assert!(!s.accepts(&["1"]));
        assert!(s.accepts(&["2"]));
    }

    #[test]
    fn standings() {
        assert_eq!(standing_for(Role::Agent, false, 999, 1), Standing::Agent);
        assert_eq!(standing_for(Role::Owner, false, 0, 1), Standing::Unverified);
        assert_eq!(standing_for(Role::Owner, false, 5, 1), Standing::Unverified);
        assert_eq!(
            standing_for(Role::Owner, true, 0, 1),
            Standing::HumanObserved
        );
        assert_eq!(standing_for(Role::Owner, true, 1, 1), Standing::OverCap);
        assert_eq!(
            standing_for(Role::Owner, true, 199, 200),
            Standing::HumanObserved
        );
        assert_eq!(standing_for(Role::Owner, true, 200, 200), Standing::OverCap);
    }
}

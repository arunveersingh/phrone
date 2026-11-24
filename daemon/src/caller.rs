//! Who is calling (specs/D1 R9, R10, R14; decisions 026, 051 §3–4).
//! The unit tests below are the test author's.

use std::path::PathBuf;

pub use phrone_core::turnlog::Standing;
use serde_json::{Value, json};

/// The caller of one connection, read at accept (R8, R9).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Caller {
    pub uid: u32,
    pub pid: u32,
    pub exe: Option<PathBuf>,
    pub exe_sha256: Option<[u8; 32]>,
    pub verified: bool,
    pub conn_id: u64,
}

/// A point opened and resolved by the same caller is self-asserted (R14):
/// same connection, or same pid (Q5 A).
pub fn same_caller(a: &Caller, b: &Caller) -> bool {
    a.conn_id == b.conn_id || a.pid == b.pid
}

impl Caller {
    /// The caller record stored on a turn (R10): uid, pid, executable path
    /// and its SHA-256 (lowercase hex; `null` when unknown), `verified`,
    /// the connection id and the connection sequence number.
    pub fn record(&self, conn_seq: u64) -> Value {
        json!({
            "uid": self.uid,
            "pid": self.pid,
            "exe": self.exe.as_ref().map(|p| p.to_string_lossy().into_owned()),
            "exe_sha256": self.exe_sha256.map(|h| hex(&h)),
            "verified": self.verified,
            "conn_id": self.conn_id,
            "conn_seq": conn_seq,
        })
    }
}

/// Lowercase hex.
pub(crate) fn hex(b: &[u8]) -> String {
    const D: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(b.len() * 2);
    for x in b {
        s.push(char::from(D[usize::from(x >> 4)]));
        s.push(char::from(D[usize::from(x & 0xf)]));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(pid: u32, conn_id: u64) -> Caller {
        Caller {
            uid: 501,
            pid,
            exe: Some(PathBuf::from("/opt/phrone/phrone")),
            exe_sha256: Some([1; 32]),
            verified: true,
            conn_id,
        }
    }

    #[test]
    fn same_caller_same_conn() {
        // Same connection: the same caller even if the pid read differs.
        assert!(same_caller(&c(10, 7), &c(11, 7)));
        assert!(same_caller(&c(10, 7), &c(10, 7)));
    }

    #[test]
    fn same_caller_same_pid() {
        // Same pid on another connection: the same caller.
        assert!(same_caller(&c(10, 7), &c(10, 8)));
    }

    #[test]
    fn same_caller_different() {
        // Same binary, same uid, other pid, other connection: different
        // (Q5 A: not "same binary", so normal hook-resolved points stay human).
        assert!(!same_caller(&c(10, 7), &c(11, 8)));
        let mut other = c(11, 8);
        other.exe_sha256 = Some([2; 32]);
        other.verified = false;
        assert!(!same_caller(&c(10, 7), &other));
    }

    #[test]
    fn same_caller_is_symmetric() {
        for (a, b) in [
            (c(10, 7), c(11, 7)),
            (c(10, 7), c(10, 8)),
            (c(10, 7), c(11, 8)),
        ] {
            assert_eq!(same_caller(&a, &b), same_caller(&b, &a));
        }
    }
}

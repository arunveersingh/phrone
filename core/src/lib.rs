//! Phrone core: event store and hash chain (C1); replay and propagation follow in WP1.
#![forbid(unsafe_code)]

pub mod adapter;
pub mod anchor;
pub mod bound;
pub mod extract;
pub mod fingerprint;
pub mod hookcfg;
pub mod jcs;
pub mod keys;
pub mod ledger;
pub mod model;
pub mod objects;
pub mod provider;
pub mod quote;
pub mod registry;
pub mod review;
pub mod spool;
pub mod store;
pub mod turnlog;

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

/// Inverse of `hex` (lowercase only).
pub(crate) fn unhex(s: &str) -> Option<Vec<u8>> {
    let v = |c: u8| match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        _ => None,
    };
    let b = s.as_bytes();
    if !b.len().is_multiple_of(2) {
        return None;
    }
    b.chunks(2)
        .map(|p| Some(v(p[0])? << 4 | v(p[1])?))
        .collect()
}

/// Crate version, as compiled.
pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

#[cfg(test)]
mod tests {
    #[test]
    fn version_matches_manifest() {
        assert_eq!(super::version(), "0.0.0");
    }
}

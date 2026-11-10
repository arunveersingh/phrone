//! Phrone core: event store and hash chain (C1); replay and propagation follow in WP1.
#![forbid(unsafe_code)]

pub mod jcs;
pub mod store;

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

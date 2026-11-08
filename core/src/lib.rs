//! Phrone core. Real modules (event store, replay, propagator) arrive in WP1.
#![forbid(unsafe_code)]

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

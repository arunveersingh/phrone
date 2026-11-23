//! Shared proptest configuration for the L1 property tests (specs/T4 R5, R9).
//!
//! - Default: a FIXED seed, so CI is reproducible.
//! - `PHRONE_PROPTEST_RANDOM=1`: a fresh random seed per test, printed to
//!   stderr (shown by `cargo test` when the test fails) so it can be replayed.
//! - `PHRONE_PROPTEST_SEED=<u64>`: replay a specific seed (wins over RANDOM).
//! - `PROPTEST_CASES` is honoured by proptest itself; the default here is 64
//!   cases to keep CI fast. Sequence length comes from `gen::max_events()`.

#![allow(dead_code)]

use proptest::test_runner::{Config as ProptestConfig, RngSeed};

/// The fixed CI seed ("PHRONE" in ASCII).
pub const FIXED_SEED: u64 = 0x5048_524F_4E45;

/// Modest default case count for CI speed.
pub const DEFAULT_CASES: u32 = 64;

pub fn seed() -> u64 {
    if let Some(s) = std::env::var("PHRONE_PROPTEST_SEED")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
    {
        return s;
    }
    if std::env::var("PHRONE_PROPTEST_RANDOM").as_deref() == Ok("1") {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(FIXED_SEED);
        // Mix in the thread id so parallel tests get different seeds.
        let tid = format!("{:?}", std::thread::current().id());
        let mix = tid
            .bytes()
            .fold(nanos, |a, b| a.rotate_left(5) ^ u64::from(b));
        return mix;
    }
    FIXED_SEED
}

/// Checks whose cost grows with the log (I1 chain, I6 forgotten text) run
/// at sampled points (velocity proposal A, owner OK 2026-11-23): the first
/// `EARLY` events, every `STRIDE`th event with an offset taken from the seed
/// (so random runs move the points), and always the last event.
/// `PHRONE_PROPTEST_FULL=1` checks after every event.
pub const EARLY: usize = 16;
pub const STRIDE: usize = 16;

pub fn full_checks() -> bool {
    std::env::var("PHRONE_PROPTEST_FULL").as_deref() == Ok("1")
}

/// Whether to run the expensive check after event `i` of `n`.
pub fn check_after(i: usize, n: usize, offset: usize) -> bool {
    full_checks() || i < EARLY || i % STRIDE == offset % STRIDE || i + 1 == n
}

pub fn config() -> ProptestConfig {
    let seed = seed();
    eprintln!("proptest seed: PHRONE_PROPTEST_SEED={seed}");
    let cases = std::env::var("PROPTEST_CASES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(DEFAULT_CASES);
    ProptestConfig {
        cases,
        rng_seed: RngSeed::Fixed(seed),
        // Seeds are explicit and printed; no regression files written into tests/.
        failure_persistence: None,
        ..ProptestConfig::default()
    }
}

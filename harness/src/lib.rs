//! Phrone test harness (decision 035, spec/test-harness-v0.md).
#![forbid(unsafe_code)]

pub mod scenario;

/// Reference lifecycle machines (specs/T4). The source lives under
/// `tests/models/` (harness §1) so the test guard protects it.
#[path = "../../tests/models/mod.rs"]
pub mod models;

pub mod bench;
pub mod core_sut;
pub mod eval;
pub mod extract_steps;
pub mod fake_runtime;
pub mod r#gen;
pub mod owner;
pub mod review_steps;
pub mod sim;
pub mod steps;
pub mod sut;

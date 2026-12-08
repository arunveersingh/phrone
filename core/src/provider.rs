//! The LLM provider interface (specs/E1a R17; decision 014). E1b (local)
//! and E1c (cloud) implement `Provider` and add their `Mode`. Mode `none`
//! has no provider: extraction in mode none never builds or calls one.

use std::fmt;

/// The LLM mode. E1a ships only `None`; there is no setting yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Rules only (`extract::rules`), no model.
    None,
}

/// Why a provider call failed.
#[derive(Debug)]
pub struct ProviderError(pub String);

impl fmt::Display for ProviderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ProviderError {}

/// A model that completes a prompt.
pub trait Provider {
    fn complete(&self, prompt: &str) -> Result<String, ProviderError>;
}

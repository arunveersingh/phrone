//! The LLM provider interface (specs/E1a R17; decision 014). E1b adds mode
//! `local` (specs/E1b; decision 071), whose provider lives in the daemon
//! (`daemon/src/local.rs`); E1c (cloud) adds its own. Mode `none` has no
//! provider: extraction in mode none never builds or calls one.

use std::fmt;

/// The LLM mode, chosen per run (decision 071 §5); there is no stored
/// setting yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Rules only (`extract::rules`), no model.
    None,
    /// The rules, then a local model on loopback (specs/E1b).
    Local,
}

/// What kind of failure a provider call had (specs/E1b R6–R8, R12).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorKind {
    /// The call's time limit passed.
    Timeout,
    /// The address check refused the call; no socket was opened.
    Refused,
    /// The runtime answered with a status other than 200, or bad HTTP.
    Http,
    /// The answer was larger than the cap.
    TooLarge,
    Other,
}

/// Why a provider call failed.
#[derive(Debug)]
pub struct ProviderError {
    pub kind: ErrorKind,
    pub message: String,
}

impl ProviderError {
    /// A failure of kind `Other`.
    pub fn new(message: impl Into<String>) -> ProviderError {
        ProviderError::of(ErrorKind::Other, message)
    }

    pub fn of(kind: ErrorKind, message: impl Into<String>) -> ProviderError {
        ProviderError {
            kind,
            message: message.into(),
        }
    }

    pub fn kind(&self) -> ErrorKind {
        self.kind
    }
}

impl fmt::Display for ProviderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ProviderError {}

/// A model that completes a prompt.
pub trait Provider {
    fn complete(&self, prompt: &str) -> Result<String, ProviderError>;
}

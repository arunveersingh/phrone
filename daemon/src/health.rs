//! The health report (specs/D1 R19; api-v0 §4.9; decisions 040 §2, 051 §5).
//! Test-author skeleton: field names are the test author's (the spec lists
//! what the report holds, not its field names).

use std::collections::BTreeMap;
use std::path::PathBuf;

use phrone_core::registry::StoreCheck;

/// What `GET /v0/health` reports.
#[derive(Clone, Debug)]
pub struct Health {
    /// `phroned` version.
    pub version: String,
    /// RFC 3339.
    pub started_at: String,
    /// Every store the daemon knows: `global.db`, `turns.db`, project dbs.
    pub stores: Vec<StoreHealth>,
    pub turns: TurnCounts,
    /// `(host, session_id)` at or over the cap.
    pub sessions_at_cap: Vec<(String, String)>,
    /// Refused requests by error type (`owner-only`, `bad-sequence`, ...).
    pub refused: BTreeMap<String, u64>,
    /// Always 0 in D1; the field exists for D2.
    pub lost_turns: u64,
    /// Turns naming a project that is not registered (Q8 A).
    pub unregistered_project_turns: u64,
    /// `registry-unreadable` and its reason, when `projects.toml` is damaged.
    pub registry_error: Option<String>,
}

/// One store in the report.
#[derive(Clone, Debug)]
pub struct StoreHealth {
    pub path: PathBuf,
    pub store_id: Option<String>,
    pub count: u64,
    pub open: bool,
    /// Why it is closed.
    pub error: Option<String>,
    /// Its R17 class; `None` when it is not in the registry.
    pub check: Option<StoreCheck>,
}

/// Stored turns by standing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TurnCounts {
    pub human_observed: u64,
    pub unverified: u64,
    pub over_cap: u64,
    pub agent: u64,
}

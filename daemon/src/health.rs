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
    /// specs/D2 R12: files in `spool/damaged/` plus `spool/lost/`.
    pub lost_turns: u64,
    /// specs/D2 R12: losses by reason (`damaged`, `incomplete`, each
    /// loss-mark reason).
    pub lost_by_reason: BTreeMap<String, u64>,
    /// specs/D2 R12: the newest loss, RFC 3339 ("capture failed at …").
    pub last_loss_at: Option<String>,
    /// specs/D2 R12: the spool.
    pub spool: SpoolHealth,
    /// Turns naming a project that is not registered (Q8 A).
    pub unregistered_project_turns: u64,
    /// `registry-unreadable` and its reason, when `projects.toml` is damaged.
    pub registry_error: Option<String>,
    /// specs/D3 R15: the hook check made at start.
    pub hooks: Vec<HookEntry>,
    /// specs/D3d review M1: why the managed settings file was not checked.
    pub hooks_managed: Option<String>,
    /// specs/D3 R16: each host with turns → `full` / `owner_only` / `unknown`.
    pub capture: BTreeMap<String, &'static str>,
    /// specs/E1a R16.
    pub extract: ExtractHealth,
    /// specs/R1a R11: `on`, or `off (<reason>)`.
    pub owner_route: String,
    /// specs/R1a R18: Proposed decisions waiting for review (a count).
    pub review_waiting: u64,
    /// specs/D2a R12–R14.
    pub anchor: crate::anchor::AnchorHealth,
}

/// specs/E1a R16: extraction since the daemon started.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExtractHealth {
    pub last_run_at: Option<String>,
    /// Candidates written.
    pub candidates: u64,
    /// Sessions skipped because their store is not open (R12).
    pub skipped_sessions: u64,
    /// Turn events the last run could not read and left out (R14b,
    /// decision 064); not a total since the start.
    pub unreadable_turns: u64,
    /// specs/E1b R12: model calls made since the start.
    pub model_calls: u64,
    /// specs/E1b R12: sessions whose model call failed or timed out, or
    /// whose answer did not parse, since the start.
    pub model_failed: u64,
    /// specs/E1b R12: the mode of the last run (`none` or `local`).
    pub last_mode: Option<&'static str>,
}

/// One install record and event, as checked at start (specs/D3 R15).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HookEntry {
    pub host: String,
    pub settings: PathBuf,
    pub event: String,
    pub state: &'static str,
    /// specs/D3d R5: `Some` for a project whose state differs from the record line.
    pub project: Option<PathBuf>,
}

/// specs/D2 R12: the spool in the report.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SpoolHealth {
    /// Entries left in the spool after the last scan.
    pub waiting: u64,
    /// Entries stored by replay since the daemon started.
    pub replayed: u64,
    /// `unsafe-spool` and why, when the last scan could not use the spool
    /// folder or its `damaged/` folder (R9, design §1.2).
    pub unsafe_spool: Option<String>,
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

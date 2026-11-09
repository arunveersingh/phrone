//! T7 R10–R11: checks against the real daemon and the undecided disk/spool chaos.
//!
//! Every test here is `#[ignore = "pending(...)"]` so it is listed by
//! `cargo test --test sim_daemon -- --ignored --list` and never passes silently: run
//! with `--ignored`, each one panics until its blocker is resolved and the body is
//! replaced by the real check.

use phrone_harness::sim::{self, Chaos, ChaosKind, SimConfig, Step};

/// Fails loudly: a pending test must never pass vacuously.
fn pending(blocker: &str, what: &str) -> ! {
    panic!("pending({blocker}): {what} — not implemented yet");
}

// ---------------------------------------------------------------- R10 (real daemon)

/// S12: daemon down for a whole session; every turn reaches the store after restart.
#[test]
#[ignore = "pending(D1 phroned)"]
fn r10_s12_daemon_down_whole_session_against_phroned() {
    pending(
        "D1 phroned",
        "SimTarget for the real phroned; run S12 schedule + check_no_loss",
    )
}

/// S13: three hosts busy at once; attribution and per-session order hold.
#[test]
#[ignore = "pending(D1 phroned)"]
fn r10_s13_three_hosts_busy_against_phroned() {
    pending(
        "D1 phroned",
        "SimTarget for the real phroned; run S13 + check_attribution/order",
    )
}

/// I1: the chain verifies after kill/start chaos against the real store.
#[test]
#[ignore = "pending(D1 phroned)"]
fn r10_chain_verifies_under_kill_chaos_against_phroned() {
    pending(
        "D1 phroned",
        "verify_chain on the real store after kill/start schedules",
    )
}

/// Hooks return within 50 ms (p99) while the daemon is down (S12).
#[test]
#[ignore = "pending(D2 spool)"]
fn r10_hook_p99_under_50ms_while_daemon_down() {
    pending(
        "D2 spool",
        "measure wall-clock hook latency against the real spool",
    )
}

/// Spool replay after restart against the real spool file.
#[test]
#[ignore = "pending(D2 spool)"]
fn r10_real_spool_replays_in_order_exactly_once() {
    pending(
        "D2 spool",
        "real spool replay: exactly-once, per-session order",
    )
}

// ---------------------------------------------------------------- R11 (owner Y6)

/// Expected outcome of FillDisk is undecided (needs_you Y6). The hook is injectable now.
#[test]
#[ignore = "pending(owner Y6)"]
fn r11_fill_disk_expected_outcome() {
    let steps = sim::schedule(
        1,
        &SimConfig::default(),
        &[ChaosKind::FillDisk, ChaosKind::FreeDisk],
    );
    let injected = steps
        .iter()
        .any(|s| matches!(s, Step::Chaos(Chaos::FillDisk)));
    eprintln!("FillDisk injected in seed-1 schedule: {injected}");
    pending(
        "owner Y6",
        "decide whether a full disk may lose a turn, then check it",
    )
}

/// Expected outcome of CorruptSpool is undecided (needs_you Y6). The hook is injectable now.
#[test]
#[ignore = "pending(owner Y6)"]
fn r11_corrupt_spool_expected_outcome() {
    let steps = sim::schedule(
        1,
        &SimConfig::default(),
        &[ChaosKind::KillDaemon, ChaosKind::CorruptSpool],
    );
    let injected = steps
        .iter()
        .any(|s| matches!(s, Step::Chaos(Chaos::CorruptSpool { .. })));
    eprintln!("CorruptSpool injected in seed-1 schedule: {injected}");
    pending(
        "owner Y6",
        "decide whether a corrupt spool entry may lose a turn, then check it",
    )
}

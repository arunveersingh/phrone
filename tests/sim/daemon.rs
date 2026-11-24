//! T7 R10–R11: checks against the real daemon and the undecided disk/spool chaos.
//!
//! Every test here is `#[ignore = "pending(...)"]` so it is listed by
//! `cargo test --test sim_daemon -- --ignored --list` and never passes silently: run
//! with `--ignored`, each one panics until its blocker is resolved and the body is
//! replaced by the real check.

use phrone_harness::sim::{self, Chaos, ChaosKind, PhronedTarget, SimConfig, SimTarget, Step};

/// A fresh `$PHRONE_HOME` under the temp dir (short, so the socket path fits).
fn sim_home(tag: &str) -> std::path::PathBuf {
    let n = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let p = std::env::temp_dir().join(format!(
        "phs-{tag}-{}-{}",
        std::process::id(),
        n % 1_000_000
    ));
    std::fs::create_dir_all(&p).expect("sim home");
    p
}

/// Fails loudly: a pending test must never pass vacuously.
fn pending(blocker: &str, what: &str) -> ! {
    panic!("pending({blocker}): {what} — not implemented yet");
}

// ---------------------------------------------------------------- R10 (real daemon)

/// S12: daemon down for a whole session; every turn reaches the store after restart.
#[test]
#[ignore = "pending(D2 spool)"]
fn r10_s12_daemon_down_whole_session_against_phroned() {
    pending(
        "D2 spool",
        "SimTarget for the real phroned; run S12 schedule + check_no_loss",
    )
}

/// S13 checks of one seed's run on its own target: none lost or
/// duplicated, right host / session / project / text, per-session order
/// kept, chain verifies.
fn s13_checks(log: &sim::RunLog, t: &dyn SimTarget, seed: u64) {
    sim::check_no_loss(log, t).unwrap_or_else(|e| panic!("seed {seed}: {e}"));
    sim::check_attribution(log, t).unwrap_or_else(|e| panic!("seed {seed}: {e}"));
    sim::check_session_order(t).unwrap_or_else(|e| panic!("seed {seed}: {e}"));
    t.verify_chain()
        .unwrap_or_else(|e| panic!("seed {seed}: I1: {e}"));
}

/// S13: three hosts busy at once; attribution and per-session order hold
/// (specs/D1 R21). Owner-run: the daemon binds its socket (Q11).
/// One target per seed: every seed reuses the same session ids with `seq`
/// starting at 1 again, so seeds cannot share a store.
#[test]
#[ignore = "pending(owner-run: needs socket bind)"]
fn r10_s13_three_hosts_busy_against_phroned() {
    let cfg = SimConfig::default();
    assert_eq!(cfg.hosts.len(), 3, "S13 is three hosts");
    for seed in [13, 14, 15] {
        let home = sim_home(&format!("s13-{seed}"));
        let mut t = PhronedTarget::in_process(&home).unwrap_or_else(|e| panic!("phroned: {e}"));
        let steps: Vec<Step> = sim::turns(seed, &cfg).into_iter().map(Step::Turn).collect();
        let log = sim::run(&mut t, &steps);
        assert_eq!(log.submit_errors, 0, "seed {seed}: a turn was refused");
        s13_checks(&log, &t, seed);
    }
}

/// The same S13 setup against the in-memory reference target: shows the
/// checks can pass, so a failure against phroned is phroned's.
#[test]
fn r10_s13_setup_passes_against_ref_target() {
    let cfg = SimConfig::default();
    for seed in [13, 14, 15] {
        let mut t = sim::RefTarget::default();
        let steps: Vec<Step> = sim::turns(seed, &cfg).into_iter().map(Step::Turn).collect();
        let log = sim::run(&mut t, &steps);
        assert_eq!(log.submit_errors, 0, "seed {seed}: a turn was refused");
        s13_checks(&log, &t, seed);
    }
}

/// I1: the chain verifies after kill/start chaos against the real store;
/// no half-written turn; every acknowledged turn is stored; turns sent while
/// the daemon is down fail at the client (the spool is D2's) (specs/D1 R21).
/// Owner-run: the daemon binds its socket (Q11).
#[test]
#[ignore = "pending(owner-run: needs socket bind)"]
fn r10_chain_verifies_under_kill_chaos_against_phroned() {
    let cfg = SimConfig::default();
    let mut kills = 0;
    for seed in 1..=5u64 {
        let home = sim_home(&format!("kill{seed}"));
        let mut t = PhronedTarget::binary(&home)
            .unwrap_or_else(|e| panic!("phroned binary (run `cargo build -p phroned` first): {e}"));
        let steps = sim::schedule(seed, &cfg, &[ChaosKind::KillDaemon, ChaosKind::StartDaemon]);
        // What the client should see: a turn sent while up is acknowledged,
        // one sent while down fails.
        let mut up = true;
        let mut acked = Vec::new();
        let mut down = 0usize;
        for s in &steps {
            match s {
                Step::Chaos(Chaos::KillDaemon) => {
                    up = false;
                    kills += 1;
                }
                Step::Chaos(Chaos::StartDaemon) => up = true,
                Step::Turn(turn) if up => acked.push(turn.clone()),
                Step::Turn(_) => down += 1,
                Step::Chaos(_) => {}
            }
        }
        let log = sim::run(&mut t, &steps);
        assert_eq!(
            log.submit_errors, down,
            "seed {seed}: turns sent while down"
        );
        t.verify_chain()
            .unwrap_or_else(|e| panic!("seed {seed}: I1: {e}"));
        // Exactly the acknowledged turns, once each, whole.
        let only_acked = sim::RunLog {
            submitted: acked,
            ..sim::RunLog::default()
        };
        sim::check_no_loss(&only_acked, &t).unwrap_or_else(|e| panic!("seed {seed}: {e}"));
        sim::check_attribution(&only_acked, &t).unwrap_or_else(|e| panic!("seed {seed}: {e}"));
        sim::check_session_order(&t).unwrap_or_else(|e| panic!("seed {seed}: {e}"));
    }
    assert!(kills > 0, "no schedule killed the daemon");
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

//! T7 R5, R7–R9: chaos schedule, reference target and the R8 checks.
//!
//! API from specs/T7/design.md. Choices made by the test author beyond design.md:
//! - `enum ChaosKind { KillDaemon, StartDaemon, FillDisk, FreeDisk, CorruptSpool,
//!   ConcurrentAnswer }` (unit variants, `Clone + Copy + Debug + PartialEq + Eq`),
//!   one per `Chaos` variant.
//! - `fn schedule(seed: u64, cfg: &SimConfig, kinds: &[ChaosKind]) -> Vec<Step>`;
//!   it contains exactly `cfg.turns` turns. The closing `StartDaemon` that keeps
//!   "always ends with the daemon up" is allowed even when `kinds` lacks
//!   `StartDaemon` (only possible if `KillDaemon` was given).
//! - `Chaos`, `Step`, `OwnerQuestion`, `RunLog` derive `Clone + Debug`; `Chaos` also
//!   `PartialEq + Eq`; `OwnerQuestion` and `RunLog` have pub fields.
//! - `RefTarget: Default` (fields are not read by these tests; only `SimTarget`).
//! - `run` submits each `Step::Turn` (recording it in `submitted`, counting `Err`s in
//!   `submit_errors`), applies each `Step::Chaos`, and records the `question` of each
//!   `ConcurrentAnswer` in `concurrent`.
//! - `check_conflicts` requires, per concurrent question, exactly one owner question
//!   with that text naming two distinct answers.

#[path = "../properties/support/mod.rs"]
mod support;

use std::collections::BTreeMap;

use phrone_harness::sim::{
    self, Chaos, ChaosKind, OwnerQuestion, RefTarget, RunLog, SimConfig, SimTarget, Step, Turn,
};
use proptest::prelude::*;

const SEEDS: std::ops::Range<u64> = 0..40;
const KILL_START_CONCURRENT: [ChaosKind; 3] = [
    ChaosKind::KillDaemon,
    ChaosKind::StartDaemon,
    ChaosKind::ConcurrentAnswer,
];
const ALL_KINDS: [ChaosKind; 6] = [
    ChaosKind::KillDaemon,
    ChaosKind::StartDaemon,
    ChaosKind::FillDisk,
    ChaosKind::FreeDisk,
    ChaosKind::CorruptSpool,
    ChaosKind::ConcurrentAnswer,
];

fn kind_of(c: &Chaos) -> ChaosKind {
    match c {
        Chaos::KillDaemon => ChaosKind::KillDaemon,
        Chaos::StartDaemon => ChaosKind::StartDaemon,
        Chaos::FillDisk => ChaosKind::FillDisk,
        Chaos::FreeDisk => ChaosKind::FreeDisk,
        Chaos::CorruptSpool { .. } => ChaosKind::CorruptSpool,
        Chaos::ConcurrentAnswer { .. } => ChaosKind::ConcurrentAnswer,
    }
}

fn turn(host: &str, session: &str, project: &str, seq: u32, at_ms: u64) -> Turn {
    Turn {
        host: host.into(),
        session_id: session.into(),
        project: project.into(),
        seq,
        at_ms,
        text: format!("{host}/{session}#{seq}"),
    }
}

fn sorted(mut v: Vec<Turn>) -> Vec<Turn> {
    v.sort();
    v
}

fn all_checks(log: &RunLog, t: &dyn SimTarget) -> Result<(), String> {
    sim::check_no_loss(log, t).map_err(|e| format!("no_loss: {e}"))?;
    sim::check_session_order(t).map_err(|e| format!("session_order: {e}"))?;
    sim::check_attribution(log, t).map_err(|e| format!("attribution: {e}"))?;
    sim::check_conflicts(log, t).map_err(|e| format!("conflicts: {e}"))?;
    t.verify_chain().map_err(|e| format!("chain: {e}"))?;
    if log.submit_errors != 0 {
        return Err(format!(
            "{} submits failed (hooks must never fail/block)",
            log.submit_errors
        ));
    }
    Ok(())
}

// ================================================================ R5 schedule

#[test]
fn r5_schedule_always_ends_with_daemon_up() {
    for kinds in [
        &KILL_START_CONCURRENT[..],
        &[ChaosKind::KillDaemon, ChaosKind::StartDaemon][..],
        &[ChaosKind::KillDaemon][..],
        &ALL_KINDS[..],
    ] {
        for seed in SEEDS {
            let steps = sim::schedule(seed, &SimConfig::default(), kinds);
            let mut up = true;
            for s in &steps {
                match s {
                    Step::Chaos(Chaos::KillDaemon) => up = false,
                    Step::Chaos(Chaos::StartDaemon) => up = true,
                    _ => {}
                }
            }
            assert!(
                up,
                "seed {seed} kinds {kinds:?}: schedule ends with the daemon down"
            );
        }
    }
}

#[test]
fn r5_chaos_only_from_given_kinds() {
    let cases: [&[ChaosKind]; 5] = [
        &[],
        &[ChaosKind::ConcurrentAnswer],
        &[ChaosKind::FillDisk, ChaosKind::FreeDisk],
        &[ChaosKind::KillDaemon],
        &KILL_START_CONCURRENT,
    ];
    for kinds in cases {
        for seed in SEEDS {
            let steps = sim::schedule(seed, &SimConfig::default(), kinds);
            for s in &steps {
                if let Step::Chaos(c) = s {
                    let k = kind_of(c);
                    let closing_start =
                        k == ChaosKind::StartDaemon && kinds.contains(&ChaosKind::KillDaemon);
                    assert!(
                        kinds.contains(&k) || closing_start,
                        "seed {seed} kinds {kinds:?}: unexpected chaos {c:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn r5_schedule_contains_the_turn_stream_and_actually_injects_chaos() {
    let cfg = SimConfig::default();
    let mut kinds_seen = std::collections::BTreeSet::new();
    for seed in SEEDS {
        let steps = sim::schedule(seed, &cfg, &ALL_KINDS);
        let ts: Vec<&Turn> = steps
            .iter()
            .filter_map(|s| match s {
                Step::Turn(t) => Some(t),
                Step::Chaos(_) => None,
            })
            .collect();
        assert_eq!(ts.len(), cfg.turns, "seed {seed}");
        for w in ts.windows(2) {
            assert!(
                w[0].at_ms <= w[1].at_ms,
                "seed {seed}: turns out of time order"
            );
        }
        for s in &steps {
            if let Step::Chaos(c) = s {
                kinds_seen.insert(format!("{:?}", kind_of(c)));
            }
        }
    }
    assert_eq!(
        kinds_seen.len(),
        ALL_KINDS.len(),
        "over {SEEDS:?} only saw {kinds_seen:?}"
    );
}

#[test]
fn r5_schedule_is_deterministic_per_seed() {
    let cfg = SimConfig::default();
    let a = format!("{:?}", sim::schedule(5, &cfg, &KILL_START_CONCURRENT));
    let b = format!("{:?}", sim::schedule(5, &cfg, &KILL_START_CONCURRENT));
    let c = format!("{:?}", sim::schedule(6, &cfg, &KILL_START_CONCURRENT));
    assert_eq!(a, b);
    assert_ne!(a, c);
}

#[test]
fn r5_every_chaos_hook_is_injectable() {
    // R11: the hooks exist now even though their expected outcomes are pending (Y6).
    let mut t = RefTarget::default();
    for c in [
        Chaos::FillDisk,
        Chaos::FreeDisk,
        Chaos::KillDaemon,
        Chaos::CorruptSpool { entry: 0 },
        Chaos::StartDaemon,
        Chaos::ConcurrentAnswer {
            question: "q".into(),
        },
    ] {
        let _ = t.chaos(&c); // must not panic; outcome of disk/spool chaos is Y6
    }
}

// ================================================================ R7 RefTarget

#[test]
fn r7_up_target_stores_immediately() {
    let mut t = RefTarget::default();
    let a = turn("cc", "cc-1", "p0", 1, 10);
    assert_eq!(t.submit(&a), Ok(()));
    assert_eq!(t.stored(), vec![a]);
    assert!(t.owner_questions().is_empty());
    assert_eq!(t.verify_chain(), Ok(()));
}

#[test]
fn r7_down_target_spools_then_replays_in_order_on_start() {
    let mut t = RefTarget::default();
    let before = turn("ag", "ag-1", "p1", 1, 1);
    t.submit(&before).unwrap();
    t.chaos(&Chaos::KillDaemon).unwrap();
    let spooled = vec![
        turn("cc", "cc-1", "p0", 1, 10),
        turn("kiro", "kiro-1", "p1", 1, 11),
        turn("cc", "cc-1", "p0", 2, 20),
        turn("ag", "ag-1", "p1", 2, 30),
    ];
    for s in &spooled {
        assert_eq!(
            t.submit(s),
            Ok(()),
            "submit while down must return Ok at once"
        );
        assert_eq!(
            t.stored(),
            vec![before.clone()],
            "nothing stored while down"
        );
    }
    t.chaos(&Chaos::StartDaemon).unwrap();
    let mut want = vec![before];
    want.extend(spooled);
    assert_eq!(
        t.stored(),
        want,
        "spool replays in submission order after the earlier turns"
    );
    // A later turn lands after the replayed ones.
    let after = turn("kiro", "kiro-1", "p1", 2, 40);
    t.submit(&after).unwrap();
    assert_eq!(t.stored().last(), Some(&after));
    assert_eq!(t.stored().len(), 6);
}

#[test]
fn r7_restart_replays_exactly_once() {
    let mut t = RefTarget::default();
    t.chaos(&Chaos::KillDaemon).unwrap();
    t.submit(&turn("cc", "cc-1", "p0", 1, 1)).unwrap();
    t.chaos(&Chaos::StartDaemon).unwrap();
    t.chaos(&Chaos::KillDaemon).unwrap();
    t.chaos(&Chaos::StartDaemon).unwrap();
    assert_eq!(
        t.stored().len(),
        1,
        "second restart must not replay the spool again"
    );
}

// covers: I4
#[test]
fn r7_concurrent_answer_raises_exactly_one_owner_question() {
    let mut t = RefTarget::default();
    t.submit(&turn("cc", "cc-1", "p0", 1, 1)).unwrap();
    t.chaos(&Chaos::ConcurrentAnswer {
        question: "ship on friday?".into(),
    })
    .unwrap();
    let qs = t.owner_questions();
    assert_eq!(qs.len(), 1, "{qs:?}");
    assert_eq!(qs[0].question, "ship on friday?");
    assert_eq!(qs[0].answers.len(), 2, "both answers named: {qs:?}");
    assert_ne!(
        qs[0].answers[0], qs[0].answers[1],
        "two distinct (host-labelled) answers"
    );
    assert_eq!(t.stored().len(), 1, "a conflict stores no turn");
}

#[test]
fn r7_run_records_the_log() {
    let a = turn("cc", "cc-1", "p0", 1, 1);
    let b = turn("kiro", "kiro-1", "p0", 1, 2);
    let steps = vec![
        Step::Turn(a.clone()),
        Step::Chaos(Chaos::KillDaemon),
        Step::Turn(b.clone()),
        Step::Chaos(Chaos::ConcurrentAnswer {
            question: "q1".into(),
        }),
        Step::Chaos(Chaos::StartDaemon),
    ];
    let mut t = RefTarget::default();
    let log = sim::run(&mut t, &steps);
    assert_eq!(log.submitted, vec![a.clone(), b.clone()]);
    assert_eq!(log.concurrent, vec!["q1".to_string()]);
    assert_eq!(log.submit_errors, 0);
    assert_eq!(t.stored(), vec![a, b]);
}

// ================================================================ R8 accept

#[test]
fn r8_reference_target_passes_every_check_on_generated_runs() {
    let cfg = SimConfig::default();
    let mut killed_with_spool = 0;
    for seed in SEEDS {
        let steps = sim::schedule(seed, &cfg, &KILL_START_CONCURRENT);
        let mut t = RefTarget::default();
        let log = sim::run(&mut t, &steps);
        if let Err(e) = all_checks(&log, &t) {
            panic!("seed {seed}: {e}");
        }
        assert_eq!(log.submitted.len(), cfg.turns, "seed {seed}");
        // Non-vacuity: some run actually had turns sent while the daemon was down.
        let mut up = true;
        for s in &steps {
            match s {
                Step::Chaos(Chaos::KillDaemon) => up = false,
                Step::Chaos(Chaos::StartDaemon) => up = true,
                Step::Turn(_) if !up => killed_with_spool += 1,
                _ => {}
            }
        }
    }
    assert!(
        killed_with_spool > 0,
        "no generated run spooled a turn: checks are vacuous"
    );
}

// ================================================================ R8 reject

/// A hand-written target with the decision-034 semantics, plus one injected fault.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fault {
    None,
    DropSpoolOnRestart,
    ReplaySpoolTwice,
    SwapHostOnStore,
    SwapProjectOnStore,
    ReorderSessionOnReplay,
    ConflictPicksWinner,
    ConflictOneAnswer,
    ConflictDuplicateQuestion,
    ConflictWrongQuestion,
}

struct Faulty {
    fault: Fault,
    up: bool,
    stored: Vec<Turn>,
    spool: Vec<Turn>,
    questions: Vec<OwnerQuestion>,
}

impl Faulty {
    fn new(fault: Fault) -> Self {
        Self {
            fault,
            up: true,
            stored: vec![],
            spool: vec![],
            questions: vec![],
        }
    }

    fn store(&mut self, t: &Turn) {
        let mut t = t.clone();
        match self.fault {
            Fault::SwapHostOnStore => t.host = format!("not-{}", t.host),
            Fault::SwapProjectOnStore => t.project = format!("not-{}", t.project),
            _ => {}
        }
        self.stored.push(t);
    }
}

impl SimTarget for Faulty {
    fn submit(&mut self, t: &Turn) -> Result<(), String> {
        if self.up {
            self.store(t);
        } else {
            self.spool.push(t.clone());
        }
        Ok(())
    }

    fn chaos(&mut self, c: &Chaos) -> Result<(), String> {
        match c {
            Chaos::KillDaemon => self.up = false,
            Chaos::StartDaemon => {
                self.up = true;
                let mut spool = std::mem::take(&mut self.spool);
                match self.fault {
                    Fault::DropSpoolOnRestart => spool.clear(),
                    Fault::ReplaySpoolTwice => spool.extend(spool.clone()),
                    Fault::ReorderSessionOnReplay => spool.reverse(),
                    _ => {}
                }
                for t in &spool {
                    self.store(t);
                }
            }
            Chaos::ConcurrentAnswer { question } => {
                let both = vec![
                    format!("cc: yes to {question}"),
                    format!("kiro: no to {question}"),
                ];
                match self.fault {
                    Fault::ConflictPicksWinner => {}
                    Fault::ConflictOneAnswer => self.questions.push(OwnerQuestion {
                        question: question.clone(),
                        answers: vec![both[0].clone()],
                    }),
                    Fault::ConflictDuplicateQuestion => {
                        for _ in 0..2 {
                            self.questions.push(OwnerQuestion {
                                question: question.clone(),
                                answers: both.clone(),
                            });
                        }
                    }
                    Fault::ConflictWrongQuestion => self.questions.push(OwnerQuestion {
                        question: format!("{question} (other)"),
                        answers: both,
                    }),
                    _ => self.questions.push(OwnerQuestion {
                        question: question.clone(),
                        answers: both,
                    }),
                }
            }
            Chaos::FillDisk | Chaos::FreeDisk | Chaos::CorruptSpool { .. } => {}
        }
        Ok(())
    }

    fn stored(&self) -> Vec<Turn> {
        self.stored.clone()
    }

    fn owner_questions(&self) -> Vec<OwnerQuestion> {
        self.questions.clone()
    }

    fn verify_chain(&self) -> Result<(), String> {
        Ok(())
    }
}

/// Kill, two turns of one session (plus another host) while down, restart, more turns,
/// and a concurrent answer: exercises every fault above.
fn crafted_steps() -> Vec<Step> {
    vec![
        Step::Turn(turn("cc", "cc-1", "p0", 1, 1)),
        Step::Turn(turn("kiro", "kiro-1", "p1", 1, 2)),
        Step::Chaos(Chaos::KillDaemon),
        Step::Turn(turn("cc", "cc-1", "p0", 2, 10)),
        Step::Turn(turn("ag", "ag-1", "p1", 1, 11)),
        Step::Turn(turn("cc", "cc-1", "p0", 3, 12)),
        Step::Chaos(Chaos::StartDaemon),
        Step::Chaos(Chaos::ConcurrentAnswer {
            question: "use sqlite?".into(),
        }),
        Step::Turn(turn("kiro", "kiro-1", "p1", 2, 20)),
    ]
}

fn run_faulty(fault: Fault, steps: &[Step]) -> (RunLog, Faulty) {
    let mut t = Faulty::new(fault);
    let log = sim::run(&mut t, steps);
    (log, t)
}

#[test]
fn r8_control_correct_hand_model_passes_and_matches_reference() {
    let steps = crafted_steps();
    let (log, t) = run_faulty(Fault::None, &steps);
    if let Err(e) = all_checks(&log, &t) {
        panic!("correct hand model rejected: {e}");
    }
    let mut r = RefTarget::default();
    let rlog = sim::run(&mut r, &steps);
    if let Err(e) = all_checks(&rlog, &r) {
        panic!("reference rejected on crafted steps: {e}");
    }
    assert_eq!(
        r.stored(),
        t.stored(),
        "reference and hand model disagree on stored order"
    );
}

#[test]
fn r8_no_loss_rejects_target_that_drops_spool_on_restart() {
    let (log, t) = run_faulty(Fault::DropSpoolOnRestart, &crafted_steps());
    assert!(
        sim::check_no_loss(&log, &t).is_err(),
        "lost spooled turns not detected"
    );
}

#[test]
fn r8_no_loss_rejects_target_that_replays_spool_twice() {
    let (log, t) = run_faulty(Fault::ReplaySpoolTwice, &crafted_steps());
    assert_eq!(
        sorted(t.stored()).len(),
        log.submitted.len() + 3,
        "fault precondition: 3 duplicates"
    );
    assert!(
        sim::check_no_loss(&log, &t).is_err(),
        "duplicated turns not detected (exactly-once)"
    );
}

#[test]
fn r8_attribution_rejects_target_that_swaps_host() {
    let (log, t) = run_faulty(Fault::SwapHostOnStore, &crafted_steps());
    assert!(
        sim::check_attribution(&log, &t).is_err(),
        "wrong host not detected"
    );
}

#[test]
fn r8_attribution_rejects_target_that_swaps_project() {
    let (log, t) = run_faulty(Fault::SwapProjectOnStore, &crafted_steps());
    assert!(
        sim::check_attribution(&log, &t).is_err(),
        "wrong project not detected"
    );
}

#[test]
fn r8_session_order_rejects_target_that_reorders_a_session() {
    let (log, t) = run_faulty(Fault::ReorderSessionOnReplay, &crafted_steps());
    // Same multiset, so only the order check can catch it.
    assert_eq!(
        sorted(t.stored()),
        sorted(log.submitted.clone()),
        "fault precondition"
    );
    assert!(
        sim::check_session_order(&t).is_err(),
        "cc-1 stored as 1,3,2 not detected"
    );
}

// covers: I4
#[test]
fn r8_conflicts_rejects_targets_that_do_not_ask_the_owner_exactly_once() {
    for fault in [
        Fault::ConflictPicksWinner,
        Fault::ConflictOneAnswer,
        Fault::ConflictDuplicateQuestion,
        Fault::ConflictWrongQuestion,
    ] {
        let (log, t) = run_faulty(fault, &crafted_steps());
        assert_eq!(log.concurrent, vec!["use sqlite?".to_string()]);
        assert!(
            sim::check_conflicts(&log, &t).is_err(),
            "{fault:?} not detected"
        );
    }
}

#[test]
fn r8_each_check_rejects_its_fault_on_generated_runs_too() {
    // On generated schedules, whenever the fault actually fired, the matching check fails.
    let cfg = SimConfig::default();
    let mut fired = BTreeMap::new();
    for seed in SEEDS {
        let steps = sim::schedule(seed, &cfg, &KILL_START_CONCURRENT);
        for fault in [
            Fault::DropSpoolOnRestart,
            Fault::ReplaySpoolTwice,
            Fault::SwapHostOnStore,
            Fault::ConflictPicksWinner,
        ] {
            let (log, t) = run_faulty(fault, &steps);
            let (fault_fired, rejected) = match fault {
                Fault::DropSpoolOnRestart | Fault::ReplaySpoolTwice => (
                    sorted(t.stored()) != sorted(log.submitted.clone()),
                    sim::check_no_loss(&log, &t).is_err(),
                ),
                Fault::SwapHostOnStore => (
                    !t.stored().is_empty(),
                    sim::check_attribution(&log, &t).is_err(),
                ),
                _ => (
                    !log.concurrent.is_empty(),
                    sim::check_conflicts(&log, &t).is_err(),
                ),
            };
            if fault_fired {
                *fired.entry(format!("{fault:?}")).or_insert(0) += 1;
                assert!(
                    rejected,
                    "seed {seed}: {fault:?} fired but was not rejected"
                );
            }
        }
    }
    assert_eq!(
        fired.len(),
        4,
        "every fault should fire on some generated run: {fired:?}"
    );
}

// ================================================================ R9 property

fn arb_cfg() -> impl Strategy<Value = SimConfig> {
    (
        1usize..=4,
        1usize..=3,
        1usize..=3,
        1usize..=120,
        0u64..=50,
        0u64..=500,
    )
        .prop_map(
            |(h, projects, sessions_per_host, turns, min, extra)| SimConfig {
                hosts: ["cc", "kiro", "ag", "zed"][..h]
                    .iter()
                    .map(|s| s.to_string())
                    .collect(),
                projects,
                sessions_per_host,
                turns,
                min_gap_ms: min,
                max_gap_ms: min + extra,
            },
        )
}

fn arb_kinds() -> impl Strategy<Value = Vec<ChaosKind>> {
    proptest::sample::subsequence(KILL_START_CONCURRENT.to_vec(), 0..=3)
}

/// Explicit chaos schedule: the turn stream with kill/start/concurrent events inserted at
/// random positions, closed by a StartDaemon.
fn arb_explicit_steps() -> impl Strategy<Value = Vec<Step>> {
    (any::<u64>(), 1usize..=80).prop_flat_map(|(seed, n)| {
        let cfg = SimConfig {
            turns: n,
            ..SimConfig::default()
        };
        let ts = sim::turns(seed, &cfg);
        let chaos = proptest::collection::vec((0..=ts.len(), 0u8..3), 0..12);
        (Just(ts), chaos).prop_map(|(ts, chaos)| {
            let mut by_pos: BTreeMap<usize, Vec<Chaos>> = BTreeMap::new();
            for (i, (pos, k)) in chaos.into_iter().enumerate() {
                let c = match k {
                    0 => Chaos::KillDaemon,
                    1 => Chaos::StartDaemon,
                    _ => Chaos::ConcurrentAnswer {
                        question: format!("q{i}"),
                    },
                };
                by_pos.entry(pos).or_default().push(c);
            }
            let mut steps = Vec::new();
            for (i, t) in ts.into_iter().enumerate() {
                for c in by_pos.remove(&i).unwrap_or_default() {
                    steps.push(Step::Chaos(c));
                }
                steps.push(Step::Turn(t));
            }
            for c in by_pos.into_values().flatten() {
                steps.push(Step::Chaos(c));
            }
            steps.push(Step::Chaos(Chaos::StartDaemon));
            steps
        })
    })
}

proptest! {
    #![proptest_config(support::config())]

    /// R9: random seeds, configs and drawn schedules: the reference passes every R8 check.
    // covers: I4
    #[test]
    fn r9_reference_passes_checks_on_random_drawn_schedules(
        seed in any::<u64>(),
        cfg in arb_cfg(),
        kinds in arb_kinds(),
    ) {
        let steps = sim::schedule(seed, &cfg, &kinds);
        let mut t = RefTarget::default();
        let log = sim::run(&mut t, &steps);
        prop_assert_eq!(log.submitted.len(), cfg.turns);
        if let Err(e) = all_checks(&log, &t) {
            return Err(TestCaseError::fail(format!("seed {seed} cfg {cfg:?} kinds {kinds:?}: {e}")));
        }
        prop_assert_eq!(sorted(t.stored()), sorted(log.submitted.clone()));
    }

    /// R9: random explicit kill/start/concurrent schedules: every check holds.
    // covers: I4
    #[test]
    fn r9_reference_passes_checks_on_random_explicit_schedules(steps in arb_explicit_steps()) {
        let mut t = RefTarget::default();
        let log = sim::run(&mut t, &steps);
        if let Err(e) = all_checks(&log, &t) {
            return Err(TestCaseError::fail(e));
        }
        let n_concurrent = steps
            .iter()
            .filter(|s| matches!(s, Step::Chaos(Chaos::ConcurrentAnswer { .. })))
            .count();
        prop_assert_eq!(t.owner_questions().len(), n_concurrent);
        prop_assert_eq!(sorted(t.stored()), sorted(log.submitted.clone()));
    }
}

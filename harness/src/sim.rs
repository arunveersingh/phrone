//! L3 multi-host simulator skeleton (specs/T7; harness §4; decision 034).
//!
//! A seeded driver produces interleaved turns from fake hosts over virtual
//! time (no sleeping). A chaos schedule mixes in daemon kills and restarts,
//! disk and spool faults, and concurrent answers. `SimTarget` is the seam the
//! real `phroned` implements later; `RefTarget` is an in-memory model of
//! decision 034 §3 and §6 so the checks run today.

use std::collections::BTreeMap;

/// splitmix64: small, fast, deterministic; no external dependency.
#[derive(Clone, Debug)]
pub struct Rng {
    state: u64,
}

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng { state: seed }
    }

    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform-ish in `0..n` (`n > 0`; `n == 0` returns 0).
    pub fn below(&mut self, n: u64) -> u64 {
        if n == 0 { 0 } else { self.next_u64() % n }
    }

    /// In `lo..=hi` (inclusive; `hi < lo` returns `lo`).
    pub fn range(&mut self, lo: u64, hi: u64) -> u64 {
        if hi <= lo {
            return lo;
        }
        match (hi - lo).checked_add(1) {
            Some(span) => lo + self.below(span),
            None => self.next_u64(),
        }
    }
}

/// Shape of a simulated run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SimConfig {
    pub hosts: Vec<String>,
    pub projects: usize,
    pub sessions_per_host: usize,
    /// Total number of turns in the run.
    pub turns: usize,
    pub min_gap_ms: u64,
    pub max_gap_ms: u64,
}

impl Default for SimConfig {
    fn default() -> Self {
        SimConfig {
            hosts: ["cc", "kiro", "ag"].map(String::from).to_vec(),
            projects: 2,
            sessions_per_host: 2,
            turns: 60,
            min_gap_ms: 5,
            max_gap_ms: 400,
        }
    }
}

/// One host turn, as a hook would send it (decision 034 §4).
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Turn {
    pub host: String,
    pub session_id: String,
    pub project: String,
    pub seq: u32,
    pub at_ms: u64,
    pub text: String,
}

struct Session {
    host: String,
    id: String,
    project: String,
    next_at: u64,
    seq: u32,
}

/// An interleaved turn stream, ordered by virtual time.
///
/// Edge configs: a repeated host name is one host; `projects` and
/// `sessions_per_host` below 1 count as 1; no hosts gives no turns;
/// `min_gap_ms > max_gap_ms` gives the constant gap `min_gap_ms`;
/// virtual time saturates at `u64::MAX` (order is kept).
pub fn turns(seed: u64, cfg: &SimConfig) -> Vec<Turn> {
    let mut rng = Rng::new(seed);
    let projects = cfg.projects.max(1);
    let (lo, hi) = (cfg.min_gap_ms, cfg.max_gap_ms.max(cfg.min_gap_ms));
    let mut sessions: Vec<Session> = Vec::new();
    let mut hosts: Vec<&String> = Vec::new();
    for h in &cfg.hosts {
        if !hosts.contains(&h) {
            hosts.push(h);
        }
    }
    for host in hosts {
        for k in 0..cfg.sessions_per_host.max(1) {
            let i = sessions.len();
            sessions.push(Session {
                host: host.clone(),
                id: format!("{host}-s{}", k + 1),
                // Round-robin so every project appears.
                project: format!("p{}", i % projects + 1),
                next_at: rng.range(0, hi),
                seq: 0,
            });
        }
    }
    let mut out = Vec::with_capacity(cfg.turns);
    if sessions.is_empty() {
        return out;
    }
    while out.len() < cfg.turns {
        // The session whose next turn is due first (ties: lowest index).
        let s = sessions
            .iter_mut()
            .min_by_key(|s| s.next_at)
            .expect("sessions is not empty");
        s.seq += 1;
        out.push(Turn {
            host: s.host.clone(),
            session_id: s.id.clone(),
            project: s.project.clone(),
            seq: s.seq,
            at_ms: s.next_at,
            text: format!("turn {} of {}", s.seq, s.id),
        });
        s.next_at = s.next_at.saturating_add(rng.range(lo, hi));
    }
    out
}

/// Chaos kinds a schedule may draw from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ChaosKind {
    KillDaemon,
    StartDaemon,
    FillDisk,
    FreeDisk,
    CorruptSpool,
    ConcurrentAnswer,
}

/// A chaos event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Chaos {
    KillDaemon,
    StartDaemon,
    FillDisk,
    FreeDisk,
    CorruptSpool { entry: usize },
    ConcurrentAnswer { question: String },
}

/// One step of a run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    Turn(Turn),
    Chaos(Chaos),
}

/// Turns from `turns(seed, cfg)` with chaos drawn from `kinds` mixed in.
/// Always ends with the daemon up.
pub fn schedule(seed: u64, cfg: &SimConfig, kinds: &[ChaosKind]) -> Vec<Step> {
    let mut rng = Rng::new(seed ^ 0xC4A0_5C4A_05C4_A05C);
    let mut out = Vec::new();
    let mut up = true;
    let mut questions = 0usize;
    for t in turns(seed, cfg) {
        if !kinds.is_empty() && rng.below(4) == 0 {
            let kind = kinds[rng.below(kinds.len() as u64) as usize];
            let c = match kind {
                ChaosKind::KillDaemon => Chaos::KillDaemon,
                ChaosKind::StartDaemon => Chaos::StartDaemon,
                ChaosKind::FillDisk => Chaos::FillDisk,
                ChaosKind::FreeDisk => Chaos::FreeDisk,
                ChaosKind::CorruptSpool => Chaos::CorruptSpool {
                    entry: rng.below(8) as usize,
                },
                ChaosKind::ConcurrentAnswer => {
                    questions += 1;
                    Chaos::ConcurrentAnswer {
                        question: format!("q{questions} (seed {seed})"),
                    }
                }
            };
            match c {
                Chaos::KillDaemon => up = false,
                Chaos::StartDaemon => up = true,
                _ => {}
            }
            out.push(Step::Chaos(c));
        }
        out.push(Step::Turn(t));
    }
    if !up {
        out.push(Step::Chaos(Chaos::StartDaemon));
    }
    out
}

/// A question put to the owner (decision 034 §6).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnerQuestion {
    pub question: String,
    pub answers: Vec<String>,
}

/// The seam the real daemon implements (pending D1/D2).
pub trait SimTarget {
    /// Send one turn, as a hook would. Must never block.
    fn submit(&mut self, t: &Turn) -> Result<(), String>;
    /// Inject one chaos event.
    fn chaos(&mut self, c: &Chaos) -> Result<(), String>;
    /// Every turn the target has stored, in store order.
    fn stored(&self) -> Vec<Turn>;
    /// The owner-question queue.
    fn owner_questions(&self) -> Vec<OwnerQuestion>;
    /// Recompute the hash chain (I1).
    fn verify_chain(&self) -> Result<(), String>;
}

/// In-memory model of decision 034 §3 (spool while down, replay on start)
/// and §6 (a cross-host conflict becomes an owner question).
#[derive(Clone, Debug)]
pub struct RefTarget {
    up: bool,
    disk_full: bool,
    stored: Vec<Turn>,
    spool: Vec<Turn>,
    questions: Vec<OwnerQuestion>,
}

impl Default for RefTarget {
    fn default() -> Self {
        RefTarget {
            up: true,
            disk_full: false,
            stored: Vec::new(),
            spool: Vec::new(),
            questions: Vec::new(),
        }
    }
}

impl SimTarget for RefTarget {
    fn submit(&mut self, t: &Turn) -> Result<(), String> {
        if self.up {
            self.stored.push(t.clone());
        } else {
            // FillDisk / CorruptSpool outcomes are undecided (owner Y6);
            // the model keeps the turn.
            self.spool.push(t.clone());
        }
        Ok(())
    }

    fn chaos(&mut self, c: &Chaos) -> Result<(), String> {
        match c {
            Chaos::KillDaemon => self.up = false,
            Chaos::StartDaemon => {
                self.up = true;
                self.stored.append(&mut self.spool);
            }
            Chaos::FillDisk => self.disk_full = true,
            Chaos::FreeDisk => self.disk_full = false,
            Chaos::CorruptSpool { .. } => {}
            Chaos::ConcurrentAnswer { question } => self.questions.push(OwnerQuestion {
                question: question.clone(),
                answers: vec![
                    format!("cc: answer A to {question}"),
                    format!("kiro: answer B to {question}"),
                ],
            }),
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

/// What a run sent.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RunLog {
    pub submitted: Vec<Turn>,
    pub concurrent: Vec<String>,
    pub submit_errors: usize,
}

/// Drive `target` through `steps`.
pub fn run(target: &mut dyn SimTarget, steps: &[Step]) -> RunLog {
    let mut log = RunLog::default();
    for s in steps {
        match s {
            Step::Turn(t) => {
                log.submitted.push(t.clone());
                if target.submit(t).is_err() {
                    log.submit_errors += 1;
                }
            }
            Step::Chaos(c) => {
                if let Chaos::ConcurrentAnswer { question } = c {
                    log.concurrent.push(question.clone());
                }
                // A failed injection is the target's business; the checks judge the outcome.
                let _ = target.chaos(c);
            }
        }
    }
    log
}

fn count(v: &[Turn]) -> BTreeMap<&Turn, i64> {
    let mut m: BTreeMap<&Turn, i64> = BTreeMap::new();
    for t in v {
        *m.entry(t).or_default() += 1;
    }
    m
}

fn sorted(mut v: Vec<Turn>) -> Vec<Turn> {
    v.sort();
    v
}

/// Zero lost turns and exactly-once: stored equals submitted as a multiset.
pub fn check_no_loss(log: &RunLog, target: &dyn SimTarget) -> Result<(), String> {
    let want = sorted(log.submitted.clone());
    let got = sorted(target.stored());
    if want == got {
        return Ok(());
    }
    let (w, g) = (count(&want), count(&got));
    let lost = w
        .iter()
        .filter(|(t, n)| g.get(*t).copied().unwrap_or(0) < **n)
        .count();
    let extra = g
        .iter()
        .filter(|(t, n)| w.get(*t).copied().unwrap_or(0) < **n)
        .count();
    Err(format!(
        "submitted {} turns, stored {}: {lost} lost or short, {extra} duplicated or unknown",
        want.len(),
        got.len()
    ))
}

/// Stored turns of each session are in strictly increasing `seq` order.
pub fn check_session_order(target: &dyn SimTarget) -> Result<(), String> {
    let mut last: BTreeMap<String, u32> = BTreeMap::new();
    for t in target.stored() {
        if let Some(prev) = last.insert(t.session_id.clone(), t.seq)
            && t.seq <= prev
        {
            return Err(format!(
                "session {}: seq {} stored after {prev}",
                t.session_id, t.seq
            ));
        }
    }
    Ok(())
}

/// Every stored turn has the host, session and project it was sent with.
pub fn check_attribution(log: &RunLog, target: &dyn SimTarget) -> Result<(), String> {
    let sent: BTreeMap<(&str, u32), &Turn> = log
        .submitted
        .iter()
        .map(|t| ((t.session_id.as_str(), t.seq), t))
        .collect();
    for t in target.stored() {
        match sent.get(&(t.session_id.as_str(), t.seq)) {
            None => {
                return Err(format!(
                    "stored turn never sent: {} #{}",
                    t.session_id, t.seq
                ));
            }
            Some(s) if s.host != t.host || s.project != t.project || s.text != t.text => {
                return Err(format!(
                    "{} #{}: sent by {} in {}, stored as {} in {}",
                    t.session_id, t.seq, s.host, s.project, t.host, t.project
                ));
            }
            Some(_) => {}
        }
    }
    Ok(())
}

/// Each concurrent answer produced its own owner question naming two answers
/// from two different hosts (answers are written `"<host>: <answer>"`), and
/// no owner question exists without a conflict behind it (034 §6, I4).
pub fn check_conflicts(log: &RunLog, target: &dyn SimTarget) -> Result<(), String> {
    let qs = target.owner_questions();
    let mut want: BTreeMap<&str, usize> = BTreeMap::new();
    for q in &log.concurrent {
        *want.entry(q.as_str()).or_default() += 1;
    }
    let mut got: BTreeMap<&str, usize> = BTreeMap::new();
    for q in &qs {
        *got.entry(q.question.as_str()).or_default() += 1;
        let hosts: Vec<Option<&str>> = q
            .answers
            .iter()
            .map(|a| a.split_once(':').map(|(h, _)| h.trim()))
            .collect();
        match hosts.as_slice() {
            [Some(a), Some(b)] if a != b && !a.is_empty() && !b.is_empty() => {}
            _ => {
                return Err(format!(
                    "{}: owner question must name two answers from two hosts, got {:?}",
                    q.question, q.answers
                ));
            }
        }
    }
    for (q, n) in &want {
        match got.get(q).copied().unwrap_or(0) {
            0 => return Err(format!("{q}: no owner question (a silent winner)")),
            m if m != *n => return Err(format!("{q}: {n} conflict(s) but asked {m} time(s)")),
            _ => {}
        }
    }
    if let Some(q) = got.keys().find(|q| !want.contains_key(*q)) {
        return Err(format!("{q}: owner question without a conflict"));
    }
    Ok(())
}

/// Review regressions (T7 independent review).
#[cfg(test)]
mod review_tests {
    use super::*;

    fn q(question: &str, answers: &[&str]) -> OwnerQuestion {
        OwnerQuestion {
            question: question.into(),
            answers: answers.iter().map(|a| a.to_string()).collect(),
        }
    }

    struct Fixed(Vec<OwnerQuestion>);
    impl SimTarget for Fixed {
        fn submit(&mut self, _: &Turn) -> Result<(), String> {
            Ok(())
        }
        fn chaos(&mut self, _: &Chaos) -> Result<(), String> {
            Ok(())
        }
        fn stored(&self) -> Vec<Turn> {
            vec![]
        }
        fn owner_questions(&self) -> Vec<OwnerQuestion> {
            self.0.clone()
        }
        fn verify_chain(&self) -> Result<(), String> {
            Ok(())
        }
    }

    fn log(concurrent: &[&str]) -> RunLog {
        RunLog {
            concurrent: concurrent.iter().map(|s| s.to_string()).collect(),
            ..RunLog::default()
        }
    }

    /// Finding 1: two conflicts on one question need two owner questions.
    #[test]
    fn conflicts_are_counted_per_occurrence() {
        let l = log(&["q", "q"]);
        let one = Fixed(vec![q("q", &["cc: a", "kiro: b"])]);
        assert!(
            check_conflicts(&l, &one).is_err(),
            "merged two conflicts into one"
        );
        let mut r = RefTarget::default();
        let steps = [
            Step::Chaos(Chaos::ConcurrentAnswer {
                question: "q".into(),
            }),
            Step::Chaos(Chaos::ConcurrentAnswer {
                question: "q".into(),
            }),
        ];
        let rl = run(&mut r, &steps);
        check_conflicts(&rl, &r).expect("asking twice is right");
    }

    /// Finding 2: answers from two different hosts; no invented questions.
    #[test]
    fn conflict_answers_come_from_two_hosts() {
        let l = log(&["q"]);
        assert!(check_conflicts(&l, &Fixed(vec![q("q", &["cc: A", "cc: B"])])).is_err());
        assert!(check_conflicts(&l, &Fixed(vec![q("q", &["A", "B"])])).is_err());
        let extra = Fixed(vec![q("q", &["cc: A", "kiro: B"]), q("bogus", &[])]);
        assert!(
            check_conflicts(&l, &extra).is_err(),
            "question not from any conflict"
        );
        check_conflicts(&l, &Fixed(vec![q("q", &["cc: A", "kiro: B"])])).expect("good");
    }

    /// Finding 3: huge gaps must not overflow or unorder the stream.
    #[test]
    fn huge_gaps_keep_the_stream_ordered() {
        let cfg = SimConfig {
            min_gap_ms: u64::MAX / 2,
            max_gap_ms: u64::MAX,
            ..SimConfig::default()
        };
        let ts = turns(1, &cfg);
        assert_eq!(ts.len(), cfg.turns);
        assert!(ts.windows(2).all(|w| w[0].at_ms <= w[1].at_ms));
    }

    /// Finding 4: a repeated host name is one host; session ids stay unique.
    #[test]
    fn duplicate_host_names_keep_sessions_unique() {
        let cfg = SimConfig {
            hosts: ["cc", "cc", "kiro"].map(String::from).to_vec(),
            ..SimConfig::default()
        };
        let ts = turns(2, &cfg);
        let keys: std::collections::BTreeSet<_> =
            ts.iter().map(|t| (t.session_id.clone(), t.seq)).collect();
        assert_eq!(keys.len(), ts.len(), "(session_id, seq) must be unique");
        let mut r = RefTarget::default();
        let steps: Vec<Step> = ts.into_iter().map(Step::Turn).collect();
        run(&mut r, &steps);
        check_session_order(&r).expect("a correct target passes");
    }

    /// Mutation testing: drawn chaos is always followed by a turn; a step after
    /// the last turn is only the closing restart, and only when the daemon is down.
    #[test]
    fn closing_restart_only_when_down() {
        let kinds = [ChaosKind::KillDaemon, ChaosKind::StartDaemon];
        for seed in 0..60 {
            let steps = schedule(seed, &SimConfig::default(), &kinds);
            let last_turn = steps
                .iter()
                .rposition(|s| matches!(s, Step::Turn(_)))
                .expect("turns");
            let mut up = true;
            for s in &steps[..=last_turn] {
                match s {
                    Step::Chaos(Chaos::KillDaemon) => up = false,
                    Step::Chaos(Chaos::StartDaemon) => up = true,
                    _ => {}
                }
            }
            let tail = &steps[last_turn + 1..];
            if up {
                assert!(tail.is_empty(), "seed {seed}: closing restart while up");
            } else {
                assert_eq!(tail, [Step::Chaos(Chaos::StartDaemon)], "seed {seed}");
            }
        }
    }

    /// Mutation testing: every drawn conflict has its own question text.
    #[test]
    fn schedule_questions_are_unique() {
        let steps = schedule(9, &SimConfig::default(), &[ChaosKind::ConcurrentAnswer]);
        let qs: Vec<_> = steps
            .iter()
            .filter_map(|s| match s {
                Step::Chaos(Chaos::ConcurrentAnswer { question }) => Some(question.clone()),
                _ => None,
            })
            .collect();
        assert!(qs.len() > 3);
        let uniq: std::collections::BTreeSet<_> = qs.iter().collect();
        assert_eq!(uniq.len(), qs.len());
    }

    /// Mutation testing: `run` counts every refused submit.
    #[test]
    fn run_counts_submit_errors() {
        struct Refuse;
        impl SimTarget for Refuse {
            fn submit(&mut self, _: &Turn) -> Result<(), String> {
                Err("down and no spool".into())
            }
            fn chaos(&mut self, _: &Chaos) -> Result<(), String> {
                Ok(())
            }
            fn stored(&self) -> Vec<Turn> {
                vec![]
            }
            fn owner_questions(&self) -> Vec<OwnerQuestion> {
                vec![]
            }
            fn verify_chain(&self) -> Result<(), String> {
                Ok(())
            }
        }
        let steps: Vec<Step> = turns(1, &SimConfig::default())
            .into_iter()
            .take(3)
            .map(Step::Turn)
            .collect();
        assert_eq!(run(&mut Refuse, &steps).submit_errors, 3);
    }

    /// Mutation testing: the loss message counts lost and duplicated turns.
    #[test]
    fn no_loss_message_counts() {
        let ts = turns(4, &SimConfig::default());
        let log = RunLog {
            submitted: [0, 1, 2, 3, 5, 6].map(|i| ts[i].clone()).to_vec(),
            ..RunLog::default()
        };
        let mut r = RefTarget::default();
        for i in [0, 0, 1, 3, 4, 6] {
            r.submit(&ts[i]).expect("up");
        }
        // Lost: 2 and 5. Duplicated or unknown: 0 (twice) and 4 (never sent).
        let e = check_no_loss(&log, &r).expect_err("two lost, two extra");
        assert!(
            e.ends_with("2 lost or short, 2 duplicated or unknown"),
            "{e}"
        );
    }
}

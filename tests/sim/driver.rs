//! T7 R1–R4: the seeded multi-host turn driver (`phrone_harness::sim`).
//!
//! API from specs/T7/design.md. Choices made by the test author beyond design.md:
//! - `Rng::new(seed: u64) -> Rng`, `Rng::next_u64(&mut self) -> u64`,
//!   `Rng::below(&mut self, n: u64) -> u64` (in `0..n`),
//!   `Rng::range(&mut self, lo: u64, hi: u64) -> u64` (in `lo..=hi`).
//! - `Rng` is the standard splitmix64 (state += 0x9E37_79B9_7F4A_7C15, then mix),
//!   so `Rng::new(0)` yields the published splitmix64 test vector.
//! - `SimConfig` has pub fields and derives `Clone + Debug`; `turns` is the TOTAL
//!   number of turns in a run; `projects` is a count (project names are opaque).
//! - All `Turn` fields are pub.

use std::collections::{BTreeMap, BTreeSet};

use phrone_harness::sim::{self, Rng, SimConfig, Turn};

const SEEDS: std::ops::RangeInclusive<u64> = 0..=24;

fn sessions_of(turns: &[Turn]) -> BTreeMap<&str, Vec<&Turn>> {
    let mut m: BTreeMap<&str, Vec<&Turn>> = BTreeMap::new();
    for t in turns {
        m.entry(t.session_id.as_str()).or_default().push(t);
    }
    m
}

// ---------------------------------------------------------------- Rng (R3)

#[test]
fn rng_is_splitmix64() {
    let mut r = Rng::new(0);
    assert_eq!(r.next_u64(), 0xE220_A839_7B1D_CDAF);
    assert_eq!(r.next_u64(), 0x6E78_9E6A_A1B9_65F4);
    assert_eq!(r.next_u64(), 0x06C4_5D18_8009_454F);
}

#[test]
fn rng_same_seed_same_sequence_different_seed_different_sequence() {
    let a: Vec<u64> = {
        let mut r = Rng::new(42);
        (0..32).map(|_| r.next_u64()).collect()
    };
    let b: Vec<u64> = {
        let mut r = Rng::new(42);
        (0..32).map(|_| r.next_u64()).collect()
    };
    let c: Vec<u64> = {
        let mut r = Rng::new(43);
        (0..32).map(|_| r.next_u64()).collect()
    };
    assert_eq!(a, b);
    assert_ne!(a, c);
}

#[test]
fn rng_below_and_range_stay_in_bounds_and_reach_both_ends() {
    let mut r = Rng::new(7);
    let mut seen_below = BTreeSet::new();
    let mut seen_range = BTreeSet::new();
    for _ in 0..2_000 {
        let b = r.below(5);
        assert!(b < 5, "below(5) returned {b}");
        seen_below.insert(b);
        let x = r.range(10, 13);
        assert!((10..=13).contains(&x), "range(10, 13) returned {x}");
        seen_range.insert(x);
    }
    assert_eq!(seen_below, (0..5).collect::<BTreeSet<_>>());
    assert_eq!(
        seen_range,
        (10..=13).collect::<BTreeSet<_>>(),
        "range must be inclusive"
    );
    assert_eq!(r.range(9, 9), 9);
    assert_eq!(r.below(1), 0);
}

// ---------------------------------------------------------------- config

#[test]
fn default_config_matches_design() {
    let c = SimConfig::default();
    assert_eq!(c.hosts, vec!["cc".to_string(), "kiro".into(), "ag".into()]);
    assert_eq!(c.projects, 2);
    assert_eq!(c.sessions_per_host, 2);
    assert_eq!(c.turns, 60);
    assert_eq!(c.min_gap_ms, 5);
    assert_eq!(c.max_gap_ms, 400);
}

// ---------------------------------------------------------------- R1

#[test]
fn r1_turn_count_hosts_and_projects_come_from_config() {
    let cfg = SimConfig::default();
    for seed in SEEDS {
        let ts = sim::turns(seed, &cfg);
        assert_eq!(ts.len(), cfg.turns, "seed {seed}");
        for t in &ts {
            assert!(
                cfg.hosts.contains(&t.host),
                "seed {seed}: unknown host {t:?}"
            );
            assert!(
                !t.session_id.is_empty(),
                "seed {seed}: empty session_id {t:?}"
            );
            assert!(!t.project.is_empty(), "seed {seed}: empty project {t:?}");
        }
        let projects: BTreeSet<&str> = ts.iter().map(|t| t.project.as_str()).collect();
        assert!(
            projects.len() <= cfg.projects,
            "seed {seed}: {} projects > {}",
            projects.len(),
            cfg.projects
        );
    }
}

#[test]
fn r1_seq_starts_at_one_and_increases_by_one_per_session() {
    let cfg = SimConfig::default();
    for seed in SEEDS {
        let ts = sim::turns(seed, &cfg);
        for (sid, turns) in sessions_of(&ts) {
            let seqs: Vec<u32> = turns.iter().map(|t| t.seq).collect();
            let want: Vec<u32> = (1..=turns.len() as u32).collect();
            assert_eq!(seqs, want, "seed {seed}: session {sid}");
        }
    }
}

#[test]
fn r1_session_ids_are_unique_across_hosts_and_bounded_per_host() {
    let cfg = SimConfig::default();
    for seed in SEEDS {
        let ts = sim::turns(seed, &cfg);
        let mut host_of: BTreeMap<&str, &str> = BTreeMap::new();
        for t in &ts {
            let h = host_of.entry(&t.session_id).or_insert(&t.host);
            assert_eq!(
                *h, t.host,
                "seed {seed}: session {} used by two hosts",
                t.session_id
            );
        }
        let mut per_host: BTreeMap<&str, usize> = BTreeMap::new();
        for h in host_of.values() {
            *per_host.entry(h).or_default() += 1;
        }
        for (h, n) in &per_host {
            assert!(
                *n <= cfg.sessions_per_host,
                "seed {seed}: host {h} has {n} sessions > {}",
                cfg.sessions_per_host
            );
        }
        // "several sessions per host": more sessions than hosts overall.
        assert!(
            host_of.len() > cfg.hosts.len(),
            "seed {seed}: only {} sessions for {} hosts",
            host_of.len(),
            cfg.hosts.len()
        );
    }
}

#[test]
fn r1_custom_config_is_honoured() {
    let cfg = SimConfig {
        hosts: vec!["alpha".into(), "beta".into()],
        projects: 3,
        sessions_per_host: 3,
        turns: 90,
        min_gap_ms: 1,
        max_gap_ms: 50,
    };
    let ts = sim::turns(11, &cfg);
    assert_eq!(ts.len(), 90);
    let hosts: BTreeSet<&str> = ts.iter().map(|t| t.host.as_str()).collect();
    assert_eq!(hosts, BTreeSet::from(["alpha", "beta"]));
    let projects: BTreeSet<&str> = ts.iter().map(|t| t.project.as_str()).collect();
    assert!(
        projects.len() <= 3,
        "at most the 3 configured projects: {projects:?}"
    );
}

// ---------------------------------------------------------------- R2

#[test]
fn r2_stream_is_ordered_by_virtual_time() {
    let cfg = SimConfig::default();
    for seed in SEEDS {
        let ts = sim::turns(seed, &cfg);
        for w in ts.windows(2) {
            assert!(
                w[0].at_ms <= w[1].at_ms,
                "seed {seed}: out of order {:?} then {:?}",
                w[0],
                w[1]
            );
        }
    }
}

#[test]
fn r2_gap_within_a_session_lies_in_configured_range() {
    for (min, max) in [(5, 400), (10, 20), (100, 100), (0, 3)] {
        let cfg = SimConfig {
            min_gap_ms: min,
            max_gap_ms: max,
            ..SimConfig::default()
        };
        for seed in SEEDS {
            let ts = sim::turns(seed, &cfg);
            for (sid, turns) in sessions_of(&ts) {
                for w in turns.windows(2) {
                    let gap = w[1].at_ms - w[0].at_ms;
                    assert!(
                        (min..=max).contains(&gap),
                        "seed {seed} [{min},{max}]: session {sid} gap {gap}"
                    );
                }
            }
        }
    }
}

#[test]
fn r2_timing_is_jittered() {
    let cfg = SimConfig::default();
    let ts = sim::turns(3, &cfg);
    let mut gaps = BTreeSet::new();
    for turns in sessions_of(&ts).values() {
        for w in turns.windows(2) {
            gaps.insert(w[1].at_ms - w[0].at_ms);
        }
    }
    assert!(gaps.len() > 3, "gaps not jittered: {gaps:?}");
}

#[test]
fn r2_virtual_time_only_never_sleeps() {
    // An hour-long gap per turn over 5 000 turns would take years in wall time.
    let cfg = SimConfig {
        turns: 5_000,
        min_gap_ms: 3_600_000,
        max_gap_ms: 3_600_000,
        ..SimConfig::default()
    };
    let start = std::time::Instant::now();
    let ts = sim::turns(1, &cfg);
    assert_eq!(ts.len(), 5_000);
    assert!(
        start.elapsed() < std::time::Duration::from_secs(5),
        "driver took {:?}: it must not sleep",
        start.elapsed()
    );
    let span = ts.last().map(|t| t.at_ms).unwrap_or(0) - ts.first().map(|t| t.at_ms).unwrap_or(0);
    assert!(
        span >= 3_600_000,
        "virtual span {span} ms should reflect the gaps"
    );
}

// ---------------------------------------------------------------- R3

#[test]
fn r3_same_seed_same_stream() {
    let cfg = SimConfig::default();
    for seed in SEEDS {
        assert_eq!(
            sim::turns(seed, &cfg),
            sim::turns(seed, &cfg),
            "seed {seed}"
        );
    }
}

#[test]
fn r3_different_seeds_different_streams() {
    let cfg = SimConfig::default();
    let streams: Vec<Vec<Turn>> = SEEDS.map(|s| sim::turns(s, &cfg)).collect();
    for i in 0..streams.len() {
        for j in (i + 1)..streams.len() {
            assert_ne!(
                streams[i], streams[j],
                "seeds {i} and {j} gave the same stream"
            );
        }
    }
}

// ---------------------------------------------------------------- R4

#[test]
fn r4_every_host_and_project_appears_in_a_default_run() {
    let cfg = SimConfig::default();
    assert!(cfg.turns >= 60);
    for seed in SEEDS {
        let ts = sim::turns(seed, &cfg);
        let hosts: BTreeSet<&str> = ts.iter().map(|t| t.host.as_str()).collect();
        let want: BTreeSet<&str> = cfg.hosts.iter().map(String::as_str).collect();
        assert_eq!(hosts, want, "seed {seed}");
        let projects: BTreeSet<&str> = ts.iter().map(|t| t.project.as_str()).collect();
        assert_eq!(projects.len(), cfg.projects, "seed {seed}");
    }
}

#[test]
fn r4_hosts_interleave() {
    let cfg = SimConfig::default();
    for seed in SEEDS {
        let ts = sim::turns(seed, &cfg);
        // Number of maximal contiguous blocks per host; one block = no interleaving.
        let mut blocks: BTreeMap<&str, usize> = BTreeMap::new();
        let mut prev: Option<&str> = None;
        for t in &ts {
            if prev != Some(t.host.as_str()) {
                *blocks.entry(&t.host).or_default() += 1;
            }
            prev = Some(&t.host);
        }
        for (h, n) in &blocks {
            assert!(
                *n > 1,
                "seed {seed}: host {h} sent all its turns in one block"
            );
        }
    }
}

//! T7 R10–R11: checks against the real daemon and the disk/spool chaos.
//!
//! Tests that need a bound socket stay `#[ignore = "pending(owner-run: ...)"]`
//! so they are listed by `cargo test --test sim_daemon -- --ignored --list`.
//! specs/D2 R13, R15: the S12 and spool tests run in CI with the shim's own
//! library (`phrone_cli`, in process) and the real daemon started with
//! `Daemon::start_unbound` (no bound socket). Decision 040: a turn is lost
//! only when storage fails or its entry is damaged, and never silently.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use phrone_cli::{Outcome, TurnArgs, capture, capture_default, report_line};
use phrone_core::turnlog::{Role, Standing, StoredTurn};
use phrone_harness::bench;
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

// ---------------------------------------------------------------- D2 helpers

/// The in-process daemon's master key (tests only).
const MASTER: [u8; 32] = [0x2d; 32];

/// A peer source for socket pairs: this user, a fixed pid, no executable.
struct ThisUser(u32);

impl phroned::PeerSource for ThisUser {
    fn peer(&self, _s: &UnixStream) -> std::io::Result<phroned::Peer> {
        Ok(phroned::Peer {
            uid: self.0,
            pid: 4242,
        })
    }
    fn exe(&self, _pid: u32) -> std::io::Result<PathBuf> {
        Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "sim: no exe",
        ))
    }
}

/// `phroned` with every start-up step and the start-up replay, no socket.
fn start_unbound(home: &Path) -> phroned::Running {
    let uid = std::fs::metadata(home).expect("stat home").uid();
    let cfg = phroned::Config {
        home: home.to_path_buf(),
        master: Box::new(phrone_core::keys::testing::FixedMasterKey(MASTER)),
        peers: Box::new(ThisUser(uid)),
        expected_shim: None,
        cap: phroned::limits::DEFAULT_CAP,
        anchor: None,
    };
    phroned::Daemon::start_unbound(cfg).unwrap_or_else(|e| panic!("start_unbound: {e}"))
}

/// Every stored turn, decrypted (daemon stopped first).
fn stored_turns(home: &Path) -> Vec<StoredTurn> {
    let keys = phrone_core::keys::KeyRing::open(
        &home.join("keys.db"),
        Box::new(phrone_core::keys::testing::FixedMasterKey(MASTER)),
    )
    .expect("keys.db");
    let store = phrone_core::store::Store::open_with_keys(
        &home.join("turns.db"),
        Box::new(phrone_core::store::SystemClock),
        Box::new(phrone_core::store::UuidV7Ids),
        keys,
    )
    .expect("turns.db");
    phrone_core::turnlog::TurnLog::open(store)
        .expect("turn log")
        .turns()
        .expect("turns")
}

/// I1 on `turns.db`.
fn verify_turns(home: &Path) {
    let store = phrone_core::store::Store::open(&home.join("turns.db")).expect("turns.db");
    if let Err(e) = store.verify() {
        panic!("I1: turns.db event {}: {}", e.seq, e.reason);
    }
}

/// Even turns of a session are the agent's reply (`--out`).
fn role_of(t: &sim::Turn) -> Role {
    if t.seq.is_multiple_of(2) {
        Role::Agent
    } else {
        Role::Owner
    }
}

fn args_for(t: &sim::Turn, home: &Path) -> TurnArgs {
    TurnArgs {
        role: role_of(t),
        host: t.host.clone(),
        session_id: t.session_id.clone(),
        project: t.project.clone(),
        home: home.to_path_buf(),
    }
}

/// Final entries waiting in `<home>/spool`.
fn spool_entries(home: &Path) -> Vec<PathBuf> {
    let s = home.join("spool");
    let mut v: Vec<PathBuf> = match std::fs::read_dir(&s) {
        Ok(rd) => rd
            .map(|e| e.expect("entry").path())
            .filter(|p| p.is_file() && p.extension().is_some_and(|x| x == "json"))
            .collect(),
        Err(_) => Vec::new(),
    };
    v.sort();
    v
}

fn count_files(dir: &Path) -> usize {
    std::fs::read_dir(dir).map(|rd| rd.count()).unwrap_or(0)
}

/// Every sim turn in `want` is stored exactly once with its host, session,
/// project, role, text and a standing that is never `human_observed`; no
/// other turn is stored; each session's turns are in `seq` order.
fn check_stored_exactly(want: &[sim::Turn], stored: &[StoredTurn]) {
    assert_eq!(
        stored.len(),
        want.len(),
        "stored {} turns, want {}",
        stored.len(),
        want.len()
    );
    for t in want {
        let hits: Vec<&StoredTurn> = stored
            .iter()
            .filter(|s| s.host == t.host && s.session_id == t.session_id && s.text == t.text)
            .collect();
        assert_eq!(hits.len(), 1, "{t:?} stored {} times", hits.len());
        let s = hits[0];
        assert_eq!(s.project, t.project, "{t:?}");
        assert_eq!(s.role, role_of(t), "{t:?}");
        let want_standing = match role_of(t) {
            Role::Owner => Standing::Unverified,
            Role::Agent => Standing::Agent,
        };
        assert_eq!(s.standing, want_standing, "{t:?}");
        assert_eq!(s.caller["via"], serde_json::json!("spool"), "{t:?}");
    }
    let mut seqs: BTreeMap<(String, String), Vec<u32>> = BTreeMap::new();
    for s in stored {
        let t = want
            .iter()
            .find(|t| t.host == s.host && t.session_id == s.session_id && t.text == s.text)
            .unwrap_or_else(|| panic!("stored a turn the run did not send: {s:?}"));
        seqs.entry((t.host.clone(), t.session_id.clone()))
            .or_default()
            .push(t.seq);
    }
    for (k, v) in seqs {
        let mut sorted = v.clone();
        sorted.sort_unstable();
        assert_eq!(v, sorted, "session {k:?} out of order");
    }
}

fn read_head_and_body(s: &mut UnixStream) -> std::io::Result<Vec<u8>> {
    let mut raw = Vec::new();
    let mut b = [0u8; 1];
    while !raw.ends_with(b"\r\n\r\n") {
        if s.read(&mut b)? == 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "closed",
            ));
        }
        raw.push(b[0]);
    }
    let head = String::from_utf8_lossy(&raw).into_owned();
    let len: usize = head
        .split("\r\n")
        .filter_map(|l| l.split_once(':'))
        .find(|(k, _)| k.trim().eq_ignore_ascii_case("content-length"))
        .and_then(|(_, v)| v.trim().parse().ok())
        .unwrap_or(0);
    let mut body = vec![0u8; len];
    s.read_exact(&mut body)?;
    raw.extend_from_slice(&body);
    Ok(raw)
}

// ---------------------------------------------------------------- R10 (real daemon)

/// S12: daemon down for a whole session; every turn reaches the store after restart.
/// specs/D2 R13: with no daemon, a whole session's turns from three hosts
/// are captured, each within the hook budget, one entry each; then the
/// daemon starts and stores every turn once, unverified or agent; the chain
/// verifies; the spool is empty.
#[test]
fn r10_s12_daemon_down_whole_session_against_phroned() {
    let cfg = SimConfig::default();
    assert_eq!(cfg.hosts.len(), 3, "S12 runs three hosts");
    let budget = bench::budget("hook").expect("hook budget").limit;
    let home = sim_home("s12");
    let turns = sim::turns(12, &cfg);
    for t in &turns {
        let t0 = Instant::now();
        let o = capture(&args_for(t, &home), t.text.as_bytes(), None);
        let took = t0.elapsed();
        assert!(matches!(o, Outcome::Spooled(_)), "{t:?}: {o:?}");
        assert_eq!(report_line(&o), None);
        assert!(took <= budget, "{t:?}: capture took {took:?}");
    }
    assert_eq!(
        spool_entries(&home).len(),
        turns.len(),
        "one entry per turn"
    );
    let r = start_unbound(&home);
    let h = r.health();
    r.stop();
    assert_eq!(h.spool.replayed, turns.len() as u64);
    assert_eq!(h.spool.waiting, 0);
    assert_eq!(h.lost_turns, 0, "{:?}", h.lost_by_reason);
    assert!(spool_entries(&home).is_empty(), "the spool is not empty");
    check_stored_exactly(&turns, &stored_turns(&home));
    verify_turns(&home);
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
/// specs/D2 R8, R13: the shim's capture with the real socket path and no
/// daemon, 200 turns, p99 within the `hook` budget (decision 037). The
/// process-level check is `cli/tests/binary.rs`.
#[test]
fn r10_hook_p99_under_50ms_while_daemon_down() {
    let b = bench::budget("hook").expect("hook budget");
    let home = sim_home("p99");
    let cfg = SimConfig {
        turns: 200,
        ..SimConfig::default()
    };
    let turns = sim::turns(99, &cfg);
    assert_eq!(turns.len(), 200);
    assert!(!home.join("run").join("phrone.sock").exists());
    let mut samples = Vec::with_capacity(turns.len());
    for t in &turns {
        let t0 = Instant::now();
        let o = capture_default(&args_for(t, &home), t.text.as_bytes());
        samples.push(t0.elapsed());
        assert!(matches!(o, Outcome::Spooled(_)), "{t:?}: {o:?}");
    }
    assert_eq!(spool_entries(&home).len(), 200, "every turn spooled");
    let p = bench::percentile(&samples, b.percentile).expect("p99");
    eprintln!(
        "capture_default, daemon down: p99 {p:?} (budget {:?})",
        b.limit
    );
    assert!(p <= b.limit, "p99 {p:?} over {:?} ({})", b.limit, b.source);
}

/// Spool replay after restart against the real spool file.
/// specs/D2 R5, R9, R10: turns spooled while the daemon is down are
/// replayed at start; a turn whose answer comes after the deadline is both
/// stored and spooled, and replay stores it once; turns spooled during a
/// second outage are replayed at the next start. Every turn exactly once,
/// each session in order, chain verifies, spool empty.
#[test]
fn r10_real_spool_replays_in_order_exactly_once() {
    let cfg = SimConfig {
        turns: 30,
        ..SimConfig::default()
    };
    let home = sim_home("replay");
    let turns = sim::turns(10, &cfg);
    let (first, rest) = turns.split_at(20);
    let (late, second) = rest.split_at(1);

    // Down: spooled.
    for t in first {
        let o = capture(&args_for(t, &home), t.text.as_bytes(), None);
        assert!(matches!(o, Outcome::Spooled(_)), "{t:?}: {o:?}");
    }
    // Up: replayed at start.
    let running = Arc::new(start_unbound(&home));
    assert!(spool_entries(&home).is_empty(), "not replayed at start");

    // A late answer: a proxy hands the request to the daemon, which stores
    // it, and answers after the shim's deadline.
    let threads: Arc<Mutex<Vec<std::thread::JoinHandle<()>>>> = Arc::new(Mutex::new(Vec::new()));
    let mut connect = || -> std::io::Result<UnixStream> {
        let (client, mut server) = UnixStream::pair()?;
        let r = Arc::clone(&running);
        let ts = Arc::clone(&threads);
        let h = std::thread::spawn(move || {
            server
                .set_read_timeout(Some(Duration::from_secs(10)))
                .expect("timeout");
            let req = read_head_and_body(&mut server).expect("request");
            let (mut c2, s2) = UnixStream::pair().expect("pair");
            let r2 = Arc::clone(&r);
            let serve = std::thread::spawn(move || r2.serve_stream(s2));
            c2.write_all(&req).expect("forward");
            let resp = read_head_and_body(&mut c2).expect("daemon answer");
            drop(c2);
            serve.join().expect("serve");
            std::thread::sleep(phrone_cli::DEADLINE * 3);
            let _ = server.write_all(&resp);
        });
        ts.lock().expect("lock").push(h);
        Ok(client)
    };
    let t = &late[0];
    let o = capture(&args_for(t, &home), t.text.as_bytes(), Some(&mut connect));
    assert!(
        matches!(o, Outcome::Spooled(_)),
        "a late answer is spooled: {o:?}"
    );
    for h in threads.lock().expect("lock").drain(..) {
        h.join().expect("proxy");
    }
    assert_eq!(spool_entries(&home).len(), 1);
    running.replay_now();
    assert!(
        spool_entries(&home).is_empty(),
        "the duplicate entry is deleted"
    );
    assert_eq!(running.health().lost_turns, 0);
    Arc::try_unwrap(running)
        .unwrap_or_else(|_| panic!("daemon still shared"))
        .stop();

    // Down again: spooled, then replayed at the next start.
    for t in second {
        let o = capture(&args_for(t, &home), t.text.as_bytes(), None);
        assert!(matches!(o, Outcome::Spooled(_)), "{t:?}: {o:?}");
    }
    start_unbound(&home).stop();
    assert!(spool_entries(&home).is_empty());

    let stored = stored_turns(&home);
    // The late turn was stored live (caller is the connection), the rest
    // through the spool.
    let live: Vec<&StoredTurn> = stored
        .iter()
        .filter(|s| s.caller["via"] != serde_json::json!("spool"))
        .collect();
    assert_eq!(live.len(), 1, "{live:?}");
    assert_eq!(live[0].text, late[0].text);
    let spooled: Vec<sim::Turn> = first.iter().chain(second).cloned().collect();
    let via_spool: Vec<StoredTurn> = stored
        .iter()
        .filter(|s| s.caller["via"] == serde_json::json!("spool"))
        .cloned()
        .collect();
    check_stored_exactly(&spooled, &via_spool);
    assert_eq!(stored.len(), turns.len(), "every turn exactly once");
    verify_turns(&home);
}

// ---------------------------------------------------------------- R11 (owner Y6)

/// Decision 040 §1, §5 (owner Y6), specs/D2 R7, R15: while the spool
/// cannot be written (modelled as a read-only spool folder: the write fails
/// as on a full disk), a turn is lost, never silently: an stderr line, and a
/// loss mark that the daemon counts at its next start. Every other turn is
/// stored once.
#[test]
fn r11_fill_disk_expected_outcome() {
    let mut injected = 0usize;
    let mut lost_total = 0usize;
    for seed in 1..=3u64 {
        let home = sim_home(&format!("fill{seed}"));
        let spool = home.join("spool");
        let lost_dir = spool.join("lost");
        std::fs::create_dir_all(&lost_dir).expect("mkdir");
        for d in [&spool, &lost_dir] {
            std::fs::set_permissions(d, std::fs::Permissions::from_mode(0o700)).expect("chmod");
        }
        let steps = sim::schedule(
            seed,
            &SimConfig::default(),
            &[ChaosKind::FillDisk, ChaosKind::FreeDisk],
        );
        let mut full = false;
        let mut spooled = Vec::new();
        let mut lost = 0usize;
        let mut sent = 0usize;
        for s in &steps {
            match s {
                Step::Chaos(Chaos::FillDisk) => {
                    injected += 1;
                    full = true;
                    std::fs::set_permissions(&spool, std::fs::Permissions::from_mode(0o500))
                        .expect("chmod 0500");
                }
                Step::Chaos(Chaos::FreeDisk) => {
                    full = false;
                    std::fs::set_permissions(&spool, std::fs::Permissions::from_mode(0o700))
                        .expect("chmod 0700");
                }
                Step::Turn(t) => {
                    sent += 1;
                    let o = capture(&args_for(t, &home), t.text.as_bytes(), None);
                    if full {
                        match &o {
                            Outcome::Lost { reason } => assert!(
                                reason.starts_with("spool-write-failed:"),
                                "seed {seed}: {reason:?}"
                            ),
                            other => panic!("seed {seed}: disk full but {other:?}"),
                        }
                        let line = report_line(&o).expect("a loss is never silent");
                        assert!(line.starts_with("phrone:"), "{line:?}");
                        lost += 1;
                    } else {
                        assert!(matches!(o, Outcome::Spooled(_)), "seed {seed}: {o:?}");
                        spooled.push(t.clone());
                    }
                }
                Step::Chaos(_) => {}
            }
        }
        std::fs::set_permissions(&spool, std::fs::Permissions::from_mode(0o700)).expect("chmod");
        assert_eq!(spooled.len() + lost, sent, "seed {seed}: a turn vanished");
        assert_eq!(
            count_files(&lost_dir),
            lost,
            "seed {seed}: one mark per loss"
        );
        let r = start_unbound(&home);
        let h = r.health();
        r.stop();
        assert_eq!(
            h.lost_turns, lost as u64,
            "seed {seed}: {:?}",
            h.lost_by_reason
        );
        let failed: u64 = h
            .lost_by_reason
            .iter()
            .filter(|(k, _)| k.starts_with("spool-write-failed:"))
            .map(|(_, v)| *v)
            .sum();
        assert_eq!(failed, lost as u64, "seed {seed}: {:?}", h.lost_by_reason);
        if lost > 0 {
            assert!(h.last_loss_at.is_some(), "seed {seed}: capture failed at …");
        }
        check_stored_exactly(&spooled, &stored_turns(&home));
        verify_turns(&home);
        lost_total += lost;
    }
    assert!(injected > 0, "no schedule filled the disk");
    assert!(lost_total > 0, "no turn was sent while the disk was full");
}

/// Decision 040 §1, §4 (owner Y6), specs/D2 R11, R15: a corrupt spool
/// entry is set aside, kept and counted (`damaged`); every other turn is
/// stored once. The daemon is down for the whole run (Kill/Start steps are
/// not modelled here) and replays at the end; `CorruptSpool { entry }`
/// truncates the `entry`-th (mod count) still-intact waiting entry.
#[test]
fn r11_corrupt_spool_expected_outcome() {
    let steps = sim::schedule(
        1,
        &SimConfig::default(),
        &[ChaosKind::KillDaemon, ChaosKind::CorruptSpool],
    );
    let home = sim_home("corrupt");
    let mut intact: Vec<(PathBuf, sim::Turn)> = Vec::new();
    let mut corrupted: Vec<(PathBuf, Vec<u8>)> = Vec::new();
    for s in &steps {
        match s {
            Step::Turn(t) => match capture(&args_for(t, &home), t.text.as_bytes(), None) {
                Outcome::Spooled(p) => intact.push((p, t.clone())),
                other => panic!("{t:?}: {other:?}"),
            },
            Step::Chaos(Chaos::CorruptSpool { entry }) if !intact.is_empty() => {
                let (p, _) = intact.remove(entry % intact.len());
                let bytes = std::fs::read(&p).expect("read entry");
                let half = bytes[..bytes.len() / 2].to_vec();
                std::fs::write(&p, &half).expect("truncate");
                corrupted.push((p, half));
            }
            Step::Chaos(_) => {}
        }
    }
    assert!(!corrupted.is_empty(), "no entry was corrupted");
    let r = start_unbound(&home);
    let h = r.health();
    r.stop();
    let n = corrupted.len() as u64;
    assert_eq!(h.lost_turns, n, "{:?}", h.lost_by_reason);
    assert_eq!(h.lost_by_reason.get("damaged").copied(), Some(n));
    assert_eq!(h.spool.replayed, intact.len() as u64);
    assert!(spool_entries(&home).is_empty());
    let damaged = home.join("spool").join("damaged");
    for (p, half) in &corrupted {
        let kept = damaged.join(p.file_name().expect("name"));
        assert_eq!(
            std::fs::read(&kept).unwrap_or_else(|e| panic!("{} not kept: {e}", kept.display())),
            *half,
            "set aside unchanged"
        );
    }
    let want: Vec<sim::Turn> = intact.into_iter().map(|(_, t)| t).collect();
    check_stored_exactly(&want, &stored_turns(&home));
    verify_turns(&home);
}

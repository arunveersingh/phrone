//! specs/D2 design §4, owner-run line: "the shim binary against a running
//! `phroned` (stored, standing from the shim's verified hash)". R1, R2, R5
//! (201 → stored, nothing spooled); decision 052 Q2 (the expected shim is
//! `phrone`, checked by its hash) and Q11 (bind tests are owner-run);
//! decision 051 (standing).
//!
//! Every test needs a bound socket (`Daemon::start`), which the sandbox
//! refuses, so each is `#[ignore = "pending(owner-run: needs socket bind)"]`.
//! The owner runs them with:
//!   cargo test -p phrone --test binary_owner -- --ignored --test-threads=1
//!
//! Written by the test author from the spec and `phroned`'s public API.
//! `sha2` is not a dev-dependency of this package (no new dependency), so
//! the binary's SHA-256 comes from the system `shasum -a 256` (or
//! `sha256sum`), not from the daemon's own hasher.

use std::collections::BTreeSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use phrone_core::turnlog::{Role, Standing, StoredTurn};

const EXE: &str = env!("CARGO_BIN_EXE_phrone");
const MASTER: [u8; 32] = [7; 32];

fn home() -> tempfile::TempDir {
    // Short prefix: `<home>/run/phrone.sock` must fit `sun_path`.
    tempfile::Builder::new()
        .prefix("pho-")
        .tempdir()
        .expect("temp dir")
}

fn decode_hex32(s: &str) -> [u8; 32] {
    assert_eq!(s.len(), 64, "{s:?}");
    let mut out = [0u8; 32];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(&s[2 * i..2 * i + 2], 16).expect("hex");
    }
    out
}

/// SHA-256 of a file, by the system tool.
fn sha256_file(p: &Path) -> [u8; 32] {
    let tries: [(&str, &[&str]); 2] = [("shasum", &["-a", "256"]), ("sha256sum", &[])];
    for (tool, args) in tries {
        if let Ok(out) = Command::new(tool).args(args).arg(p).output()
            && out.status.success()
        {
            let s = String::from_utf8(out.stdout).expect("utf-8");
            let hex = s.split_whitespace().next().expect("a digest");
            return decode_hex32(hex);
        }
    }
    panic!("neither shasum nor sha256sum could hash {}", p.display());
}

/// A bound `phroned` on `home`, real peer source, test master key.
fn start(home: &Path, expected_shim: [u8; 32]) -> phroned::Running {
    let cfg = phroned::Config {
        home: home.to_path_buf(),
        master: Box::new(phrone_core::keys::testing::FixedMasterKey(MASTER)),
        peers: Box::new(phroned::peer::OsPeerSource),
        expected_shim: Some(expected_shim),
        cap: 200,
        anchor: None,
    };
    phroned::Daemon::start(cfg).unwrap_or_else(|e| panic!("Daemon::start: {e:?}"))
}

/// Every stored turn (daemon stopped first).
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

/// `phrone turn <role> --host cc --session s1 --project /p --home <home>`,
/// `text` on stdin, stdin closed.
fn run_shim(home: &Path, role_flag: &str, text: &str) -> Output {
    let mut child = Command::new(EXE)
        .args([
            "turn",
            role_flag,
            "--host",
            "cc",
            "--session",
            "s1",
            "--project",
            "/p",
            "--home",
        ])
        .arg(home)
        .env_remove("PHRONE_HOME")
        .env("HOME", home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn phrone");
    let mut sin = child.stdin.take().expect("stdin");
    sin.write_all(text.as_bytes()).expect("write stdin");
    drop(sin);
    child.wait_with_output().expect("wait")
}

/// Final entries in `<home>/spool` (none expected: the turn was stored live).
fn spool_entries(home: &Path) -> Vec<PathBuf> {
    match std::fs::read_dir(home.join("spool")) {
        Ok(rd) => rd
            .map(|e| e.expect("entry").path())
            .filter(|p| {
                p.file_name()
                    .map(|n| {
                        let n = n.to_string_lossy();
                        n.ends_with(".json") && !n.starts_with('.')
                    })
                    .unwrap_or(false)
            })
            .collect(),
        Err(_) => Vec::new(),
    }
}

fn assert_quiet(out: &Output, what: &str) {
    assert_eq!(out.status.code(), Some(0), "{what}: {:?}", out.status);
    assert!(
        out.stdout.is_empty(),
        "{what}: stdout {:?}",
        String::from_utf8_lossy(&out.stdout)
    );
    assert!(
        out.stderr.is_empty(),
        "{what}: stderr {:?}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn entry_names(home: &Path) -> BTreeSet<PathBuf> {
    spool_entries(home).into_iter().collect()
}

/// The standings a test expects: `live` for a copy stored over the socket,
/// `spooled` for the spool copy stored by replay (R10: never `human_observed`).
struct Want {
    role: Role,
    live: Standing,
    spooled: Standing,
}

/// One owner-run case against a bound daemon expecting `expected_shim`:
/// 1. a warm-up turn (the daemon's first request hashes the caller's binary,
///    which may pass the 35 ms deadline: stored live or spooled, recorded);
/// 2. the asserted turn, which must be stored live (no new spool entry);
/// 3. `replay_now`, then design §2's guarantee for the warm-up turn: the
///    spool is empty and the warm-up text is stored exactly once.
///
/// Returns the asserted turn.
fn live_turn_after_warm_up(
    expected_shim: [u8; 32],
    role_flag: &str,
    text: &str,
    want: &Want,
) -> StoredTurn {
    let warm_text = format!("{text} (warm-up)");
    let h = home();
    let r = start(h.path(), expected_shim);

    // 1. Warm-up.
    let out = run_shim(h.path(), role_flag, &warm_text);
    assert_quiet(&out, "warm-up");
    let before = entry_names(h.path());
    let warm_spooled = !before.is_empty();
    eprintln!(
        "warm-up turn: {}",
        if warm_spooled {
            "spooled"
        } else {
            "stored live"
        }
    );

    // 2. The asserted turn: stored live, no new spool entry.
    let out = run_shim(h.path(), role_flag, text);
    assert_quiet(&out, "asserted turn");
    let after = entry_names(h.path());
    let new: Vec<&PathBuf> = after.difference(&before).collect();
    assert!(new.is_empty(), "spooled, not stored live: {new:?}");
    for p in &after {
        let b = std::fs::read(p).unwrap_or_default();
        assert!(
            !String::from_utf8_lossy(&b).contains(&format!("\"{text}\"")),
            "the asserted turn is in the spool: {}",
            p.display()
        );
    }

    // 3. Replay, then the warm-up turn is stored exactly once.
    r.replay_now();
    assert!(
        spool_entries(h.path()).is_empty(),
        "spool not empty after replay: {:?}",
        spool_entries(h.path())
    );
    r.stop();
    let turns = stored_turns(h.path());

    let warm: Vec<&StoredTurn> = turns.iter().filter(|t| t.text == warm_text).collect();
    assert_eq!(warm.len(), 1, "the warm-up turn exactly once: {warm:?}");
    let w = warm[0];
    assert_eq!(w.role, want.role);
    let via_spool = w.caller.get("via").and_then(|v| v.as_str()) == Some("spool");
    if via_spool {
        assert!(
            warm_spooled,
            "the spool copy was stored, but step 1 saw no entry: {w:?}"
        );
        assert_eq!(
            w.standing, want.spooled,
            "warm-up stored from the spool: {w:?}"
        );
    } else {
        // Stored live, either before the deadline or after it (design §2:
        // replay then found the duplicate and deleted the entry).
        assert_eq!(w.standing, want.live, "warm-up stored live: {w:?}");
    }
    eprintln!(
        "warm-up stored copy: {}",
        if via_spool { "spool (replay)" } else { "live" }
    );

    let mine: Vec<&StoredTurn> = turns.iter().filter(|t| t.text == text).collect();
    assert_eq!(mine.len(), 1, "{mine:?}");
    let t = mine[0].clone();
    assert_ne!(
        t.caller.get("via").and_then(|v| v.as_str()),
        Some("spool"),
        "the asserted turn came from the spool: {t:?}"
    );
    assert_eq!(t.host, "cc");
    assert_eq!(t.session_id, "s1");
    assert_eq!(t.project, "/p");
    assert_eq!(t.role, want.role);
    assert_eq!(t.standing, want.live, "{t:?}");
    t
}

/// Design §4 owner-run line, 052 Q2: the shim whose binary hash is the
/// expected one is a verified caller; an owner turn stands `human_observed`.
#[test]
#[ignore = "pending(owner-run: needs socket bind)"]
fn the_shim_binary_is_stored_live_as_human_observed_when_its_hash_is_expected() {
    let text = "phrone-d2-owner-run: verified shim, owner words";
    let want = Want {
        role: Role::Owner,
        live: Standing::HumanObserved,
        spooled: Standing::Unverified,
    };
    let t = live_turn_after_warm_up(sha256_file(Path::new(EXE)), "--in", text, &want);
    assert_eq!(t.standing, Standing::HumanObserved, "{t:?}");
}

/// 052 Q2, 051: a binary whose hash is not the expected one is not a
/// verified shim; its owner turn is stored `unverified`.
#[test]
#[ignore = "pending(owner-run: needs socket bind)"]
fn the_shim_binary_with_an_unexpected_hash_is_stored_unverified() {
    let mut wrong = sha256_file(Path::new(EXE));
    wrong[0] ^= 0xff;
    let text = "phrone-d2-owner-run: unexpected hash, owner words";
    let want = Want {
        role: Role::Owner,
        live: Standing::Unverified,
        spooled: Standing::Unverified,
    };
    let t = live_turn_after_warm_up(wrong, "--in", text, &want);
    assert_eq!(t.standing, Standing::Unverified, "{t:?}");
}

/// R1: `--out` is the agent's reply; it is stored with standing `agent`.
#[test]
#[ignore = "pending(owner-run: needs socket bind)"]
fn the_shim_binary_out_turn_is_stored_as_agent() {
    let text = "phrone-d2-owner-run: verified shim, agent reply";
    let want = Want {
        role: Role::Agent,
        live: Standing::Agent,
        spooled: Standing::Agent,
    };
    let t = live_turn_after_warm_up(sha256_file(Path::new(EXE)), "--out", text, &want);
    assert_eq!(t.standing, Standing::Agent, "{t:?}");
}

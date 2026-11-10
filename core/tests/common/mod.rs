//! Shared helpers for the C1 core tests (specs/C1).
//!
//! Hashes are computed here independently of the store: SHA-256 from `sha2`,
//! canonical bytes from `phrone_core::jcs::canonical` (tested on its own in
//! `jcs.rs` against RFC 8785).

#![allow(dead_code)]

use phrone_core::store::testing::{FixedClock, SeqIds};
use phrone_core::store::{NewEvent, Store};
use proptest::test_runner::{Config as ProptestConfig, RngSeed};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

/// The injected clock value used by the deterministic tests.
pub const T0: &str = "2026-11-09T10:15:30.123Z";

pub fn sha256(bytes: &[u8]) -> [u8; 32] {
    let mut out = [0u8; 32];
    out.copy_from_slice(&Sha256::digest(bytes));
    out
}

/// Lowercase hex, as used for `prev` and the subject digest.
pub fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push(char::from(DIGITS[usize::from(b >> 4)]));
        s.push(char::from(DIGITS[usize::from(b & 0x0f)]));
    }
    s
}

/// A temp dir plus the db path inside it (the file does not exist yet).
pub fn temp_db() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::Builder::new()
        .prefix("phrone-c1-")
        .tempdir()
        .expect("temp dir");
    let path = dir.path().join("project.db");
    (dir, path)
}

pub fn seq_ids(prefix: &str, next: u64) -> Box<SeqIds> {
    Box::new(SeqIds {
        prefix: prefix.to_string(),
        next,
    })
}

pub fn fixed_clock() -> Box<FixedClock> {
    Box::new(FixedClock(T0.to_string()))
}

/// A store with the fixed clock and ids `evt_a1`, `evt_a2`, ...
pub fn det_store(path: &Path) -> Store {
    Store::open_with(path, fixed_clock(), seq_ids("a", 1)).expect("open_with")
}

pub fn actor() -> Value {
    json!({"type": "cli", "id": "phrone-tests@0.0.0"})
}

/// A simple event; `n` makes each body distinct.
pub fn event(n: u64) -> NewEvent {
    NewEvent {
        kind: "decision_point.opened".to_string(),
        actor: actor(),
        provenance: "human_explicit".to_string(),
        occurred_at: None,
        body: json!({"n": n, "text": format!("hello-{n}")}),
    }
}

/// A store at `path` holding `n` events (seq 1..=n), closed again.
pub fn store_with(path: &Path, n: u64) {
    let mut s = det_store(path);
    for i in 1..=n {
        s.append(event(i)).expect("append");
    }
}

/// A second, raw connection on the same db file.
pub fn raw(path: &Path) -> rusqlite::Connection {
    rusqlite::Connection::open(path).expect("raw connection")
}

/// Drop every trigger on `events`, so the file can be tampered with.
pub fn drop_triggers(conn: &rusqlite::Connection) {
    let names: Vec<String> = {
        let mut stmt = conn
            .prepare(
                "SELECT name FROM sqlite_master WHERE type = 'trigger' AND tbl_name = 'events'",
            )
            .expect("prepare");
        stmt.query_map([], |r| r.get::<_, String>(0))
            .expect("query")
            .map(|r| r.expect("row"))
            .collect()
    };
    assert!(!names.is_empty(), "expected append-only triggers on events");
    for n in names {
        conn.execute_batch(&format!("DROP TRIGGER \"{n}\";"))
            .expect("drop trigger");
    }
}

pub fn raw_bytes(conn: &rusqlite::Connection, seq: i64) -> Vec<u8> {
    conn.query_row("SELECT bytes FROM events WHERE seq = ?1", [seq], |r| {
        r.get::<_, Vec<u8>>(0)
    })
    .expect("bytes")
}

/// Overwrite the stored bytes of `seq` and set the `hash` column to match,
/// so the only defect left is the one in the bytes themselves.
pub fn put_bytes(conn: &rusqlite::Connection, seq: i64, bytes: &[u8]) {
    let h = sha256(bytes).to_vec();
    let n = conn
        .execute(
            "UPDATE events SET bytes = ?1, hash = ?2 WHERE seq = ?3",
            rusqlite::params![bytes, h, seq],
        )
        .expect("update");
    assert_eq!(n, 1);
}

/// Parse the stored statement of `seq`.
pub fn statement(conn: &rusqlite::Connection, seq: i64) -> Value {
    serde_json::from_slice(&raw_bytes(conn, seq)).expect("stored bytes are JSON")
}

/// Re-canonicalise a (modified) statement, recompute its subject digest, and
/// store it with a matching `hash` column.
pub fn put_statement_with_fresh_digest(conn: &rusqlite::Connection, seq: i64, mut st: Value) {
    let digest = hex(&sha256(&phrone_core::jcs::canonical(&st["predicate"])));
    st["subject"][0]["digest"]["sha256"] = Value::String(digest);
    put_bytes(conn, seq, &phrone_core::jcs::canonical(&st));
}

/// Proptest config matching the harness convention (tests/properties/support):
/// fixed seed by default, `PHRONE_PROPTEST_RANDOM=1` for a random one,
/// `PHRONE_PROPTEST_SEED=<u64>` to replay.
pub fn proptest_config(default_cases: u32) -> ProptestConfig {
    const FIXED_SEED: u64 = 0x5048_524F_4E45;
    let seed = if let Some(s) = std::env::var("PHRONE_PROPTEST_SEED")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
    {
        s
    } else if std::env::var("PHRONE_PROPTEST_RANDOM").as_deref() == Ok("1") {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(FIXED_SEED)
    } else {
        FIXED_SEED
    };
    eprintln!("proptest seed: PHRONE_PROPTEST_SEED={seed}");
    let cases = std::env::var("PROPTEST_CASES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default_cases);
    ProptestConfig {
        cases,
        rng_seed: RngSeed::Fixed(seed),
        failure_persistence: None,
        ..ProptestConfig::default()
    }
}

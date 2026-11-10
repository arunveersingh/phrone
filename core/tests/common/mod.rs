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

// ---------------------------------------------------------------------------
// C2 helpers (specs/C2): key ring, keyed store, raw file scans.
// ---------------------------------------------------------------------------

/// A fixed test master key filled with `b`.
pub fn master(b: u8) -> Box<phrone_core::keys::testing::FixedMasterKey> {
    Box::new(phrone_core::keys::testing::FixedMasterKey([b; 32]))
}

/// `keys.db` next to the event db (separate file, decision 041).
pub fn keys_path(db: &Path) -> PathBuf {
    db.with_file_name("keys.db")
}

/// Open the key ring at `path` with master key `[b; 32]`.
pub fn keyring(path: &Path, b: u8) -> phrone_core::keys::KeyRing {
    phrone_core::keys::KeyRing::open(path, master(b)).expect("KeyRing::open")
}

/// A store with keys (master `[7; 32]`), the fixed clock and ids
/// `evt_<prefix>1`, ... Use a fresh prefix on every reopen that appends.
pub fn keyed_store(db: &Path, prefix: &str) -> Store {
    let keys = keyring(&keys_path(db), 7);
    Store::open_with_keys(db, fixed_clock(), seq_ids(prefix, 1), keys).expect("open_with_keys")
}

/// Whether `needle` occurs as a contiguous byte run in `hay`.
pub fn contains_bytes(hay: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && hay.windows(needle.len()).any(|w| w == needle)
}

/// Raw bytes of `path` and its `-journal` / `-wal` side files, where present.
pub fn file_and_sidecars(path: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    for suffix in ["", "-journal", "-wal"] {
        let mut name = path.as_os_str().to_os_string();
        name.push(suffix);
        let p = PathBuf::from(name);
        if let Ok(b) = std::fs::read(&p) {
            out.push((p, b));
        }
    }
    out
}

/// The first file (of `path` and its side files) holding `needle`, if any.
pub fn file_holding(path: &Path, needle: &[u8]) -> Option<PathBuf> {
    file_and_sidecars(path)
        .into_iter()
        .find(|(_, b)| contains_bytes(b, needle))
        .map(|(p, _)| p)
}

/// The `wrapped` column of `subject` in a `keys.db`, read through rusqlite.
pub fn wrapped_of(keys_db: &Path, subject: &str) -> Vec<u8> {
    raw(keys_db)
        .query_row(
            "SELECT wrapped FROM keys WHERE subject = ?1",
            [subject],
            |r| r.get::<_, Vec<u8>>(0),
        )
        .expect("wrapped")
}

/// A lowercase hex string of `bytes` bytes.
pub fn is_lower_hex(s: &str, bytes: usize) -> bool {
    s.len() == bytes * 2
        && s.bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

// ---------------------------------------------------------------------------
// C2 review helpers (F1–F7).
// ---------------------------------------------------------------------------

/// An event db at `<dir>/project.db` and a key ring at `<dir>/keys/keys.db`,
/// in its own directory so it can be made read-only on its own.
pub fn split_paths(dir: &Path) -> (PathBuf, PathBuf) {
    let kdir = dir.join("keys");
    std::fs::create_dir_all(&kdir).expect("keys dir");
    (dir.join("project.db"), kdir.join("keys.db"))
}

/// A keyed store on explicit db and keys paths (master `[7; 32]`).
pub fn keyed_store_at(db: &Path, keys: &Path, prefix: &str) -> Store {
    Store::open_with_keys(db, fixed_clock(), seq_ids(prefix, 1), keyring(keys, 7))
        .expect("open_with_keys")
}

fn set_mode(p: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(p, std::fs::Permissions::from_mode(mode)).expect("set_permissions");
}

/// Makes `keys.db` and its directory read-only; restores them on drop (also
/// on panic, so the temp dir can be cleaned up).
pub struct ReadOnlyKeys {
    file: PathBuf,
    dir: PathBuf,
    restored: bool,
}

impl ReadOnlyKeys {
    pub fn new(keys_db: &Path) -> Self {
        let dir = keys_db.parent().expect("parent").to_path_buf();
        set_mode(keys_db, 0o444);
        set_mode(&dir, 0o555);
        ReadOnlyKeys {
            file: keys_db.to_path_buf(),
            dir,
            restored: false,
        }
    }
    pub fn restore(&mut self) {
        if !self.restored {
            set_mode(&self.dir, 0o755);
            set_mode(&self.file, 0o644);
            self.restored = true;
        }
    }
}

impl Drop for ReadOnlyKeys {
    fn drop(&mut self) {
        self.restore();
    }
}

/// Sets a file's mode to 000; restores 0644 on drop.
pub struct Unreadable(PathBuf);

impl Unreadable {
    pub fn new(p: &Path) -> Self {
        set_mode(p, 0o000);
        Unreadable(p.to_path_buf())
    }
}

impl Drop for Unreadable {
    fn drop(&mut self) {
        set_mode(&self.0, 0o644);
    }
}

/// Append a crafted, chain-valid statement straight into `events` (bypassing
/// `Store::append`): a copy of the last statement with a new event id, the
/// given kind and body, `payload_key_id: null`, `prev` linked and the digest
/// and hash recomputed. Inserts are not blocked by the append-only triggers.
pub fn insert_crafted(conn: &rusqlite::Connection, event_id: &str, kind: &str, body: Value) -> i64 {
    let (last_seq, last_bytes): (i64, Vec<u8>) = conn
        .query_row(
            "SELECT seq, bytes FROM events ORDER BY seq DESC LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .expect("last row");
    let mut st: Value = serde_json::from_slice(&last_bytes).expect("json");
    let h = &mut st["predicate"]["header"];
    h["event_id"] = Value::String(event_id.to_string());
    h["kind"] = Value::String(kind.to_string());
    h["prev"] = Value::String(hex(&sha256(&last_bytes)));
    h["payload_key_id"] = Value::Null;
    st["predicate"]["body"] = body;
    st["subject"][0]["name"] = Value::String(event_id.to_string());
    let digest = hex(&sha256(&phrone_core::jcs::canonical(&st["predicate"])));
    st["subject"][0]["digest"]["sha256"] = Value::String(digest);
    let bytes = phrone_core::jcs::canonical(&st);
    let seq = last_seq + 1;
    conn.execute(
        "INSERT INTO events (seq, event_id, bytes, hash) VALUES (?1, ?2, ?3, ?4)",
        rusqlite::params![seq, event_id, bytes, sha256(&bytes).to_vec()],
    )
    .expect("insert crafted");
    seq
}

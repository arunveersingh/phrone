//! Append-only event store with a hash chain (specs/C1; decisions 005, 036, 038).
//!
//! Each event is an in-toto Statement v1, stored as its JCS bytes.
//! `header.prev` is the lowercase hex SHA-256 of the previous stored bytes,
//! JSON `null` for the first event. `verify` recomputes everything from the
//! stored bytes and trusts no cached column.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::jcs::canonical;
use crate::keys::{KeyError, KeyRing, KeyStatus, open_sealed};
use crate::{hex, unhex};

/// Version of the SQLite layout, kept in `meta.schema_version`.
pub const SCHEMA_VERSION: i64 = 1;
const STATEMENT_TYPE: &str = "https://in-toto.io/Statement/v1";
const PREDICATE_TYPE: &str = "https://reasonfrom.com/decision-record/v0";
const RECORD_SCHEMA_VERSION: &str = "0.1.0";
const FORGOTTEN_KIND: &str = "content.forgotten";

const SCHEMA_SQL: &str = "
CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS events (
    seq INTEGER PRIMARY KEY,
    event_id TEXT UNIQUE NOT NULL,
    bytes BLOB NOT NULL,
    hash BLOB NOT NULL
);
CREATE TRIGGER IF NOT EXISTS events_no_update BEFORE UPDATE ON events
    BEGIN SELECT RAISE(ABORT, 'append-only'); END;
CREATE TRIGGER IF NOT EXISTS events_no_delete BEFORE DELETE ON events
    BEGIN SELECT RAISE(ABORT, 'append-only'); END;
";

/// Source of timestamps (RFC 3339 UTC with milliseconds and "Z").
pub trait Clock: Send {
    fn now(&mut self) -> String;
}

/// Source of event ids ("evt_...").
pub trait IdSource: Send {
    fn next_id(&mut self) -> String;
}

/// The system clock.
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&mut self) -> String {
        let d = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        rfc3339_millis(d.as_secs(), d.subsec_millis())
    }
}

/// UUIDv7 ids, prefixed `evt_`.
pub struct UuidV7Ids;

impl IdSource for UuidV7Ids {
    fn next_id(&mut self) -> String {
        format!("evt_{}", uuid::Uuid::now_v7())
    }
}

/// Deterministic sources for tests (specs/C1 R6).
pub mod testing {
    use super::{Clock, IdSource};

    /// Always returns `.0`.
    pub struct FixedClock(pub String);

    impl Clock for FixedClock {
        fn now(&mut self) -> String {
            self.0.clone()
        }
    }

    /// `evt_<prefix><next>`, then `next += 1`.
    pub struct SeqIds {
        pub prefix: String,
        pub next: u64,
    }

    impl IdSource for SeqIds {
        fn next_id(&mut self) -> String {
            let id = format!("evt_{}{}", self.prefix, self.next);
            self.next += 1;
            id
        }
    }
}

/// An event to append.
pub struct NewEvent {
    pub kind: String,
    pub actor: Value,
    pub provenance: String,
    pub occurred_at: Option<String>,
    pub body: Value,
}

/// The result of an append.
pub struct Appended {
    pub seq: u64,
    pub event_id: String,
    pub hash: [u8; 32],
}

/// The chain head after a successful verify.
pub struct Head {
    pub count: u64,
    pub last_hash: Option<[u8; 32]>,
}

/// The first place the chain does not verify.
#[derive(Debug)]
pub struct ChainError {
    pub seq: u64,
    pub reason: String,
}

/// Store-level errors.
#[derive(Debug)]
pub enum StoreError {
    Sqlite(String),
    Schema(String),
    Invalid(String),
}

impl From<rusqlite::Error> for StoreError {
    fn from(e: rusqlite::Error) -> Self {
        StoreError::Sqlite(e.to_string())
    }
}

/// One project's event log (decision 036: one db, one chain).
pub struct Store {
    conn: Connection,
    clock: Box<dyn Clock>,
    ids: Box<dyn IdSource>,
    /// Content keys (C2); `None` for a store without content.
    keys: Option<KeyRing>,
    /// Subjects whose forget event is in the log but whose key could not be
    /// destroyed yet (review F3): treated as forgotten until reconciled.
    pending_forget: BTreeSet<String>,
    path: PathBuf,
}

impl Store {
    /// Open or create with the production clock and ids.
    pub fn open(path: &Path) -> Result<Store, StoreError> {
        Store::open_with(path, Box::new(SystemClock), Box::new(UuidV7Ids))
    }

    /// Open or create with the given clock and ids.
    pub fn open_with(
        path: &Path,
        clock: Box<dyn Clock>,
        ids: Box<dyn IdSource>,
    ) -> Result<Store, StoreError> {
        Store::open_inner(path, clock, ids, false)
    }

    /// `existing_only`: open only a file that already holds a Phrone store
    /// (`meta.schema_version` present); never create the file or the schema,
    /// and refuse anything else before writing a byte (specs/D1 review M2:
    /// a registered path may name a foreign or empty file).
    fn open_inner(
        path: &Path,
        clock: Box<dyn Clock>,
        ids: Box<dyn IdSource>,
        existing_only: bool,
    ) -> Result<Store, StoreError> {
        let mut conn = if existing_only {
            use rusqlite::OpenFlags;
            // Re-review M2: look at the header before SQLite opens the file.
            // A Phrone store is an SQLite file in rollback-journal mode
            // (header bytes 18 and 19 are 1); anything else, a WAL database
            // included (SQLite would create `-wal` and `-shm` next to it just
            // to read it), is refused untouched.
            let mut head = [0u8; 100];
            let read = std::fs::File::open(path).and_then(|mut f| {
                use std::io::Read as _;
                f.read_exact(&mut head)
            });
            let rollback = read.is_ok()
                && head.starts_with(b"SQLite format 3\0")
                && head[18] == 1
                && head[19] == 1;
            if !rollback {
                return Err(StoreError::Schema(
                    "not a Phrone store (not an SQLite file in rollback-journal mode); left unchanged"
                        .into(),
                ));
            }
            Connection::open_with_flags(
                path,
                OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
            )?
        } else {
            Connection::open(path)?
        };
        // Review F3: read the version before writing anything, so a file
        // from an unknown version is refused untouched.
        let has_meta: bool = conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'meta')",
            [],
            |r| r.get(0),
        )?;
        let found: Option<String> = if has_meta {
            conn.query_row(
                "SELECT value FROM meta WHERE key = 'schema_version'",
                [],
                |r| r.get(0),
            )
            .optional()?
        } else {
            None
        };
        if let Some(v) = &found
            && *v != SCHEMA_VERSION.to_string()
        {
            return Err(StoreError::Schema(format!(
                "unknown schema_version {v:?} (this build knows {SCHEMA_VERSION})"
            )));
        }
        if existing_only && found.is_none() {
            return Err(StoreError::Schema(
                "not a Phrone store (no meta.schema_version); left unchanged".into(),
            ));
        }
        // Schema (re-creating dropped triggers) and version in one transaction.
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute_batch(SCHEMA_SQL)?;
        if found.is_none() {
            tx.execute(
                "INSERT INTO meta (key, value) VALUES ('schema_version', ?1)",
                params![SCHEMA_VERSION.to_string()],
            )?;
        }
        // specs/D1 R18: the id is created once, with the schema, or at the
        // first open of a file written before D1. Never replaced.
        tx.execute(
            "INSERT OR IGNORE INTO meta (key, value) VALUES ('store_id', ?1)",
            params![format!("st_{}", uuid::Uuid::now_v7())],
        )?;
        tx.commit()?;
        Ok(Store {
            conn,
            clock,
            ids,
            keys: None,
            pending_forget: BTreeSet::new(),
            // Review F6: fixed at open, so a later chdir cannot redirect scans.
            path: if path.as_os_str() == ":memory:" {
                path.to_path_buf()
            } else {
                std::path::absolute(path).map_err(|e| StoreError::Invalid(format!("path: {e}")))?
            },
        })
    }

    /// Open with a key ring for content (specs/C2). Finishes any forget that
    /// a crash interrupted between its event and the key destruction (R4).
    pub fn open_with_keys(
        path: &Path,
        clock: Box<dyn Clock>,
        ids: Box<dyn IdSource>,
        keys: KeyRing,
    ) -> Result<Store, StoreError> {
        Store::open_with(path, clock, ids)?.attach_keys(keys)
    }

    /// As `open_with_keys`, but only for a file that already holds a Phrone
    /// store: never creates the file or the schema, and refuses a foreign
    /// or empty file without writing to it (specs/D1 review M2).
    pub fn open_existing_with_keys(
        path: &Path,
        clock: Box<dyn Clock>,
        ids: Box<dyn IdSource>,
        keys: KeyRing,
    ) -> Result<Store, StoreError> {
        Store::open_inner(path, clock, ids, true)?.attach_keys(keys)
    }

    fn attach_keys(self, keys: KeyRing) -> Result<Store, StoreError> {
        let mut store = self;
        let mut keys = keys;
        for (_, bytes) in store.stored()? {
            let v: Value = serde_json::from_slice(&bytes)
                .map_err(|e| StoreError::Invalid(format!("stored bytes are not JSON: {e}")))?;
            let predicate = &v["predicate"];
            if predicate["header"]["kind"] != FORGOTTEN_KIND {
                continue;
            }
            let (Some(subject), Some(key_id)) = (
                predicate["body"]["subject"].as_str(),
                predicate["body"]["key_id"].as_str(),
            ) else {
                continue;
            };
            // Review F1: act only on a forget of the subject's own live key,
            // or record the tombstone of a subject that never had a key.
            match keys.live_key_id(subject).map_err(key_err)? {
                Some(live) if live == key_id => {
                    keys.destroy(subject).map_err(key_err)?;
                }
                // No live key: tombstone (a no-op if a destroyed row exists).
                None => {
                    keys.tombstone(subject, key_id).map_err(key_err)?;
                }
                _ => {}
            }
        }
        store.keys = Some(keys);
        Ok(store)
    }

    /// A fresh id from the store's id source, for a new object (specs/C3 R1).
    pub fn new_id(&mut self) -> String {
        self.ids.next_id()
    }

    /// Append one event, atomically.
    pub fn append(&mut self, ev: NewEvent) -> Result<Appended, StoreError> {
        reject_reserved(&ev)?;
        self.append_inner(ev, Value::Null)
    }

    /// Append an event whose content is encrypted under `subject`'s key
    /// (specs/C2 R2). The plaintext is never stored.
    pub fn append_content(
        &mut self,
        ev: NewEvent,
        subject: &str,
        content: &Value,
    ) -> Result<Appended, StoreError> {
        if !ev.body.is_object() {
            return Err(StoreError::Invalid("body must be a JSON object".into()));
        }
        reject_reserved(&ev)?;
        check_safe_integers(content, "content")?;
        if self.pending_forget.contains(subject) {
            return Err(StoreError::Invalid(format!("{subject} was forgotten")));
        }
        let keys = self.keys.as_mut().ok_or_else(no_keys)?;
        let (key_id, key) = match keys.key_for(subject) {
            Ok(k) => k,
            Err(KeyError::Destroyed(_)) => {
                return Err(StoreError::Invalid(format!("{subject} was forgotten")));
            }
            Err(e) => return Err(key_err(e)),
        };
        let (nonce, ct) = keys
            .seal(
                &key,
                content_aad(&key_id, subject).as_bytes(),
                &canonical(content),
            )
            .map_err(key_err)?;
        let mut ev = ev;
        if let Some(body) = ev.body.as_object_mut() {
            body.insert(
                "content".into(),
                json!({"key_id": key_id, "nonce": hex(&nonce), "ct": hex(&ct)}),
            );
        }
        self.append_inner(ev, Value::String(key_id))
    }

    /// The decrypted content of event `seq`; `None` without content or when
    /// its subject was forgotten (specs/C2 R3).
    pub fn content(&self, seq: u64) -> Result<Option<Value>, StoreError> {
        let keys = self.keys.as_ref().ok_or_else(no_keys)?;
        let seq_i =
            i64::try_from(seq).map_err(|_| StoreError::Invalid(format!("no event {seq}")))?;
        // Review F4: read one row, not the whole log.
        let bytes: Vec<u8> = self
            .conn
            .query_row(
                "SELECT bytes FROM events WHERE seq = ?1",
                params![seq_i],
                |r| r.get(0),
            )
            .optional()?
            .ok_or_else(|| StoreError::Invalid(format!("no event {seq}")))?;
        let v: Value = serde_json::from_slice(&bytes)
            .map_err(|e| StoreError::Invalid(format!("stored bytes are not JSON: {e}")))?;
        let c = &v["predicate"]["body"]["content"];
        let Some(key_id) = c["key_id"].as_str() else {
            return Ok(None);
        };
        // Review F7: the content key must be the one the header declares.
        if v["predicate"]["header"]["payload_key_id"].as_str() != Some(key_id) {
            return Err(StoreError::Invalid(format!(
                "event {seq}: content key_id differs from header.payload_key_id"
            )));
        }
        // Review F5: unknown key ids are an error, not "forgotten".
        let (subject, key) = match keys.status(key_id).map_err(key_err)? {
            KeyStatus::Live(subject, key) => (subject, key),
            KeyStatus::Destroyed => return Ok(None),
            KeyStatus::Unknown => {
                return Err(StoreError::Invalid(format!(
                    "event {seq}: unknown key {key_id} (wrong or missing keys.db?)"
                )));
            }
        };
        if self.pending_forget.contains(&subject) {
            return Ok(None);
        }
        let field = |name: &str| {
            c[name]
                .as_str()
                .and_then(unhex)
                .ok_or_else(|| StoreError::Invalid(format!("event {seq}: bad content.{name}")))
        };
        let plain = open_sealed(
            &key,
            &field("nonce")?,
            content_aad(key_id, &subject).as_bytes(),
            &field("ct")?,
        )
        .map_err(|e| StoreError::Invalid(format!("event {seq}: {e:?}")))?;
        serde_json::from_slice(&plain)
            .map(Some)
            .map_err(|e| StoreError::Invalid(format!("event {seq}: content is not JSON: {e}")))
    }

    /// Forget `subject`: append `content.forgotten`, then destroy its key
    /// (specs/C2 R4). `None` if there is nothing (left) to forget.
    pub fn forget(&mut self, subject: &str, ev: NewEvent) -> Result<Option<Appended>, StoreError> {
        let keys = self.keys.as_mut().ok_or_else(no_keys)?;
        if self.pending_forget.contains(subject) {
            // Retry the destruction a failure left behind (review F3).
            keys.destroy(subject).map_err(key_err)?;
            self.pending_forget.remove(subject);
            return Ok(None);
        }
        if keys.is_forgotten(subject).map_err(key_err)? {
            return Ok(None);
        }
        // Review F2: a subject without a key gets a tombstone key id, so the
        // forget sticks and later content is refused.
        let live = keys.live_key_id(subject).map_err(key_err)?;
        let key_id = match &live {
            Some(k) => k.clone(),
            None => keys.new_key_id(),
        };
        let mut ev = ev;
        ev.kind = FORGOTTEN_KIND.into();
        if !ev.body.is_object() {
            ev.body = json!({});
        }
        if let Some(body) = ev.body.as_object_mut() {
            body.insert("subject".into(), json!(subject));
            body.insert("key_id".into(), json!(key_id));
        }
        let appended = self.append_inner(ev, Value::Null)?;
        let keys = self.keys.as_mut().ok_or_else(no_keys)?;
        let done = match live {
            Some(_) => keys.destroy(subject).map(|_| ()),
            None => keys.tombstone(subject, &key_id),
        };
        if let Err(e) = done {
            self.pending_forget.insert(subject.to_string());
            return Err(key_err(e));
        }
        Ok(Some(appended))
    }

    /// Whether `needle` occurs in the raw bytes of the store's files
    /// (event db and key ring, with journal and WAL files) (specs/C2 R5).
    pub fn plaintext_in_files(&self, needle: &str) -> Result<bool, StoreError> {
        let mut bases = vec![self.path.clone()];
        if let Some(k) = &self.keys {
            bases.push(k.path().to_path_buf());
        }
        for base in bases {
            if base.as_os_str() == ":memory:" {
                continue;
            }
            for suffix in ["", "-journal", "-wal"] {
                let mut p = base.clone().into_os_string();
                p.push(suffix);
                // Review F6: only a missing file may be skipped.
                match std::fs::read(&p) {
                    Ok(b) if contains(&b, needle.as_bytes()) => return Ok(true),
                    Ok(_) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => {
                        return Err(StoreError::Invalid(format!(
                            "cannot scan {}: {e}",
                            std::path::Path::new(&p).display()
                        )));
                    }
                }
            }
        }
        Ok(false)
    }

    fn append_inner(
        &mut self,
        ev: NewEvent,
        payload_key_id: Value,
    ) -> Result<Appended, StoreError> {
        if !ev.body.is_object() {
            return Err(StoreError::Invalid("body must be a JSON object".into()));
        }
        // Review F1: JCS writes numbers as IEEE doubles, so a larger integer
        // would be stored as a different value. Refuse it instead.
        check_safe_integers(&ev.body, "body")?;
        check_safe_integers(&ev.actor, "actor")?;
        // Review F2: take the write lock before reading the head, so a second
        // writer waits or fails instead of racing (single writer is D1).
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let last: Option<(i64, Vec<u8>)> = tx
            .query_row(
                "SELECT seq, bytes FROM events ORDER BY seq DESC LIMIT 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let (seq, prev) = match &last {
            None => (1u64, Value::Null),
            Some((s, b)) => (seq_u64(*s)? + 1, Value::String(hex(&sha256(b)))),
        };
        let event_id = self.ids.next_id();
        let recorded_at = self.clock.now();
        let occurred_at = ev.occurred_at.unwrap_or_else(|| recorded_at.clone());
        let predicate = json!({
            "header": {
                "event_id": event_id,
                "kind": ev.kind,
                "schema_version": RECORD_SCHEMA_VERSION,
                "occurred_at": occurred_at,
                "recorded_at": recorded_at,
                "prev": prev,
                "actor": ev.actor,
                "provenance": ev.provenance,
                "payload_key_id": payload_key_id,
            },
            "body": ev.body,
        });
        let statement = json!({
            "_type": STATEMENT_TYPE,
            "subject": [{"name": event_id, "digest": {"sha256": hex(&sha256(&canonical(&predicate)))}}],
            "predicateType": PREDICATE_TYPE,
            "predicate": predicate,
        });
        let bytes = canonical(&statement);
        let hash = sha256(&bytes);
        let seq_i = i64::try_from(seq).map_err(|_| StoreError::Invalid("seq overflow".into()))?;
        tx.execute(
            "INSERT INTO events (seq, event_id, bytes, hash) VALUES (?1, ?2, ?3, ?4)",
            params![seq_i, event_id, bytes, hash.to_vec()],
        )?;
        tx.commit()?;
        Ok(Appended {
            seq,
            event_id,
            hash,
        })
    }

    /// Recompute the whole chain from the stored bytes (I1).
    pub fn verify(&self) -> Result<Head, ChainError> {
        let rows = self.rows().map_err(|e| ChainError {
            seq: 0,
            reason: format!("cannot read events: {e:?}"),
        })?;
        let mut prev: Option<[u8; 32]> = None;
        let mut expected = 1u64;
        for (seq_raw, event_id, bytes, hash_col) in rows {
            let err = |reason: String| ChainError {
                seq: expected,
                reason,
            };
            let seq = u64::try_from(seq_raw).map_err(|_| err(format!("bad seq {seq_raw}")))?;
            if seq != expected {
                return Err(err(format!("missing event: next stored seq is {seq}")));
            }
            let v: Value = serde_json::from_slice(&bytes)
                .map_err(|e| err(format!("stored bytes are not JSON: {e}")))?;
            if canonical(&v) != bytes {
                return Err(err("stored bytes are not canonical (JCS)".into()));
            }
            let h = sha256(&bytes);
            if hash_col.as_slice() != h.as_slice() {
                return Err(err("hash column does not match the stored bytes".into()));
            }
            check_statement(&v, &event_id, prev.as_ref()).map_err(err)?;
            prev = Some(h);
            expected += 1;
        }
        Ok(Head {
            count: expected - 1,
            last_hash: prev,
        })
    }

    /// Keyed fingerprint (specs/C2d R2) of `value` under `field`, for this
    /// store's own principal `store:<store id>` (specs/R1a R8, decision 062
    /// §2: the extraction once-index).
    pub fn fingerprint(&mut self, field: &str, value: &[u8]) -> Result<String, StoreError> {
        let principal = format!("store:{}", self.store_id()?);
        let keys = self.keys.as_mut().ok_or_else(no_keys)?;
        keys.fingerprint(&principal, field, value).map_err(key_err)
    }

    /// The store's id, `st_` + UUIDv7, kept in `meta.store_id`: created once
    /// with the schema (or at the first open of an older file) and the same
    /// after every reopen (specs/D1 R18).
    pub fn store_id(&self) -> Result<String, StoreError> {
        self.conn
            .query_row("SELECT value FROM meta WHERE key = 'store_id'", [], |r| {
                r.get(0)
            })
            .optional()?
            .ok_or_else(|| StoreError::Schema("meta has no store_id".into()))
    }

    /// SHA-256 of the stored bytes of event `seq`; `None` when there is no
    /// event at `seq` (specs/D1 R17). Computed from the bytes, not the
    /// cached hash column.
    pub fn hash_at(&self, seq: u64) -> Result<Option<[u8; 32]>, StoreError> {
        let Ok(seq_i) = i64::try_from(seq) else {
            return Ok(None);
        };
        let bytes: Option<Vec<u8>> = self
            .conn
            .query_row(
                "SELECT bytes FROM events WHERE seq = ?1",
                params![seq_i],
                |r| r.get(0),
            )
            .optional()?;
        Ok(bytes.map(|b| sha256(&b)))
    }

    /// The highest stored seq, 0 for an empty store (specs/D1 R17: how far
    /// a store is ahead of its registry entry). Not a chain check.
    pub fn last_seq(&self) -> Result<u64, StoreError> {
        let s: Option<i64> = self
            .conn
            .query_row("SELECT MAX(seq) FROM events", [], |r| r.get(0))?;
        s.map_or(Ok(0), seq_u64)
    }

    /// `(seq, stored bytes)` in order.
    pub fn stored(&self) -> Result<Vec<(u64, Vec<u8>)>, StoreError> {
        self.rows()?
            .into_iter()
            .map(|(s, _, b, _)| Ok((seq_u64(s)?, b)))
            .collect()
    }

    /// `(seq, stored bytes)` of the events with `after < seq <= upto`, in
    /// order, at most `max` of them (specs/V1b R5). Reads only those rows.
    pub fn stored_range(
        &self,
        after: u64,
        upto: u64,
        max: usize,
    ) -> Result<Vec<(u64, Vec<u8>)>, StoreError> {
        let to_i = |n: u64| i64::try_from(n).unwrap_or(i64::MAX);
        let max_i = i64::try_from(max).unwrap_or(i64::MAX);
        let mut st = self.conn.prepare(
            "SELECT seq, bytes FROM events WHERE seq > ?1 AND seq <= ?2 ORDER BY seq LIMIT ?3",
        )?;
        let rows = st
            .query_map(params![to_i(after), to_i(upto), max_i], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, Vec<u8>>(1)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        rows.into_iter()
            .map(|(s, b)| Ok((seq_u64(s)?, b)))
            .collect()
    }

    fn rows(&self) -> Result<Vec<Row>, StoreError> {
        let mut st = self
            .conn
            .prepare("SELECT seq, event_id, bytes, hash FROM events ORDER BY seq")?;
        let rows = st
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }
}

/// One stored row: seq, event_id, JCS bytes, cached hash.
type Row = (i64, String, Vec<u8>, Vec<u8>);

/// Envelope, subject digest, ids and the `prev` link of one statement.
fn check_statement(v: &Value, event_id_col: &str, prev: Option<&[u8; 32]>) -> Result<(), String> {
    if v.get("_type").and_then(Value::as_str) != Some(STATEMENT_TYPE) {
        return Err("wrong or missing _type".into());
    }
    if v.get("predicateType").and_then(Value::as_str) != Some(PREDICATE_TYPE) {
        return Err("wrong or missing predicateType".into());
    }
    let predicate = v.get("predicate").ok_or("missing predicate")?;
    let subject = match v.get("subject").and_then(Value::as_array) {
        Some(a) if a.len() == 1 => &a[0],
        _ => return Err("subject must hold exactly one entry".into()),
    };
    let digest = subject
        .get("digest")
        .and_then(|d| d.get("sha256"))
        .and_then(Value::as_str)
        .ok_or("missing subject digest")?;
    if digest != hex(&sha256(&canonical(predicate))) {
        return Err("subject digest does not match the predicate".into());
    }
    let header = predicate.get("header").ok_or("missing header")?;
    let header_id = header.get("event_id").and_then(Value::as_str);
    if subject.get("name").and_then(Value::as_str) != header_id || header_id != Some(event_id_col) {
        return Err("event_id differs between subject, header and store".into());
    }
    match (prev, header.get("prev")) {
        (None, Some(Value::Null)) => Ok(()),
        (None, _) => Err("genesis prev must be JSON null".into()),
        (Some(h), Some(Value::String(s))) if *s == hex(h) => Ok(()),
        (Some(_), _) => Err("prev does not match the previous event's hash".into()),
    }
}

/// Largest integer a JSON number keeps exactly as an IEEE double (2^53 - 1).
const MAX_SAFE_INTEGER: u64 = 9_007_199_254_740_991;

/// Rejects integers outside +-(2^53 - 1) anywhere in `v` (review F1).
fn check_safe_integers(v: &Value, at: &str) -> Result<(), StoreError> {
    match v {
        Value::Number(n) => {
            let too_big = match (n.as_u64(), n.as_i64()) {
                (Some(u), _) => u > MAX_SAFE_INTEGER,
                (None, Some(i)) => i.unsigned_abs() > MAX_SAFE_INTEGER,
                (None, None) => false, // a float: stored as JCS formats it
            };
            if too_big {
                return Err(StoreError::Invalid(format!(
                    "{at}: integer {n} is outside +-(2^53 - 1) and would not be stored exactly"
                )));
            }
            Ok(())
        }
        Value::Array(a) => a
            .iter()
            .enumerate()
            .try_for_each(|(i, x)| check_safe_integers(x, &format!("{at}[{i}]"))),
        Value::Object(o) => o
            .iter()
            .try_for_each(|(k, x)| check_safe_integers(x, &format!("{at}.{k}"))),
        _ => Ok(()),
    }
}

/// `content.forgotten` is written only by `forget` (review F1).
fn reject_reserved(ev: &NewEvent) -> Result<(), StoreError> {
    if ev.kind == FORGOTTEN_KIND {
        return Err(StoreError::Invalid(format!(
            "{FORGOTTEN_KIND} is reserved: use Store::forget"
        )));
    }
    Ok(())
}

fn no_keys() -> StoreError {
    StoreError::Invalid("no key ring: open the store with open_with_keys".into())
}

fn key_err(e: KeyError) -> StoreError {
    StoreError::Invalid(format!("key ring: {e:?}"))
}

fn content_aad(key_id: &str, subject: &str) -> String {
    format!("phrone-content|{key_id}|{subject}")
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && hay.windows(needle.len()).any(|w| w == needle)
}

fn seq_u64(s: i64) -> Result<u64, StoreError> {
    u64::try_from(s).map_err(|_| StoreError::Invalid(format!("negative seq {s}")))
}

fn sha256(b: &[u8]) -> [u8; 32] {
    Sha256::digest(b).into()
}

/// `YYYY-MM-DDTHH:MM:SS.mmmZ` for a Unix time (civil-from-days, H. Hinnant).
pub(crate) fn rfc3339_millis(secs: u64, millis: u32) -> String {
    let days = i64::try_from(secs / 86_400).unwrap_or(i64::MAX);
    let rem = secs % 86_400;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{millis:03}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

#[cfg(test)]
mod tests {
    use super::rfc3339_millis;

    #[test]
    fn rfc3339_known_instants() {
        assert_eq!(rfc3339_millis(0, 0), "1970-01-01T00:00:00.000Z");
        assert_eq!(rfc3339_millis(951_782_400, 5), "2000-02-29T00:00:00.005Z");
        assert_eq!(
            rfc3339_millis(1_762_683_330, 123),
            "2025-11-09T10:15:30.123Z"
        );
        assert_eq!(
            rfc3339_millis(4_107_542_399, 999),
            "2100-02-28T23:59:59.999Z"
        );
    }

    // Expected values cross-checked with Python's datetime (UTC). The cases sit
    // at century and 400-year era boundaries of the civil-from-days formula.
    // 1900-03-01 is before 1970, so it cannot be expressed with u64 seconds.
    #[test]
    fn rfc3339_century_boundaries() {
        let cases: [(u64, u32, &str); 12] = [
            (946_684_799, 0, "1999-12-31T23:59:59.000Z"),
            (946_684_800, 0, "2000-01-01T00:00:00.000Z"),
            (951_868_800, 0, "2000-03-01T00:00:00.000Z"),
            (978_220_800, 0, "2000-12-31T00:00:00.000Z"),
            (4_107_542_400, 0, "2100-03-01T00:00:00.000Z"),
            (4_133_980_799, 0, "2100-12-31T23:59:59.000Z"),
            (7_263_216_000, 0, "2200-03-01T00:00:00.000Z"),
            (10_418_889_600, 0, "2300-03-01T00:00:00.000Z"),
            (1_078_012_800, 0, "2004-02-29T00:00:00.000Z"),
            (31_535_999, 0, "1970-12-31T23:59:59.000Z"),
            (68_212_800, 0, "1972-02-29T12:00:00.000Z"),
            (2_147_483_648, 0, "2038-01-19T03:14:08.000Z"),
        ];
        for (secs, ms, want) in cases {
            assert_eq!(rfc3339_millis(secs, ms), want, "secs {secs}");
        }
    }

    #[test]
    fn rfc3339_era_boundaries() {
        let cases: [(u64, u32, &str); 6] = [
            (13_569_465_599, 999, "2399-12-31T23:59:59.999Z"),
            (13_574_563_200, 0, "2400-02-29T00:00:00.000Z"),
            (13_574_649_600, 0, "2400-03-01T00:00:00.000Z"),
            (13_601_001_600, 0, "2400-12-31T00:00:00.000Z"),
            (13_601_088_000, 1, "2401-01-01T00:00:00.001Z"),
            (253_402_300_799, 999, "9999-12-31T23:59:59.999Z"),
        ];
        for (secs, ms, want) in cases {
            assert_eq!(rfc3339_millis(secs, ms), want, "secs {secs}");
        }
    }
}

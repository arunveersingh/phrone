//! Per-subject content keys, wrapped by a master key (specs/C2 R1;
//! decisions 005, 039 §1–2, 041). Plain keys never touch disk.

use std::path::{Path, PathBuf};

use chacha20poly1305::aead::{Aead, Payload};
use chacha20poly1305::{KeyInit, XChaCha20Poly1305, XNonce};
use rusqlite::{Connection, OptionalExtension, params};

const NONCE: usize = 24;

/// Wraps and unwraps content keys. Production implementations arrive in C2b.
pub trait MasterKey: Send {
    fn wrap(&self, key_id: &str, key: &[u8; 32]) -> Result<Vec<u8>, KeyError>;
    fn unwrap(&self, key_id: &str, wrapped: &[u8]) -> Result<[u8; 32], KeyError>;
}

/// Source of randomness for keys and nonces (specs/C2 R2b).
pub trait RandomSource: Send {
    fn fill(&mut self, buf: &mut [u8]);
}

/// The operating system's random number generator (production).
pub struct OsRandom;

impl RandomSource for OsRandom {
    fn fill(&mut self, buf: &mut [u8]) {
        // An OS without randomness cannot hold secrets safely: stop.
        getrandom::fill(buf).unwrap_or_else(|e| panic!("no OS randomness: {e}"));
    }
}

/// Test-only master keys and random sources (feature `testing`; C2b R4).
#[cfg(feature = "testing")]
pub mod testing {
    use super::{KeyError, MasterKey, RandomSource, aead_unwrap, aead_wrap};

    /// A deterministic splitmix64 stream (tests only, never for real secrets).
    pub struct SeqRandom(pub u64);

    impl RandomSource for SeqRandom {
        fn fill(&mut self, buf: &mut [u8]) {
            for chunk in buf.chunks_mut(8) {
                self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
                let mut z = self.0;
                z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
                z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
                z ^= z >> 31;
                chunk.copy_from_slice(&z.to_le_bytes()[..chunk.len()]);
            }
        }
    }

    /// A master key held in memory (tests only).
    pub struct FixedMasterKey(pub [u8; 32]);

    impl MasterKey for FixedMasterKey {
        fn wrap(&self, key_id: &str, key: &[u8; 32]) -> Result<Vec<u8>, KeyError> {
            aead_wrap(&self.0, key_id, key)
        }

        fn unwrap(&self, key_id: &str, wrapped: &[u8]) -> Result<[u8; 32], KeyError> {
            aead_unwrap(&self.0, key_id, wrapped)
        }
    }
}

/// What a key id refers to.
pub(crate) enum KeyStatus {
    Live(String, [u8; 32]),
    Destroyed,
    Unknown,
}

/// Key-ring errors.
#[derive(Debug)]
pub enum KeyError {
    Sqlite(String),
    Crypto(String),
    Destroyed(String),
    /// The OS keystore is unavailable or failed (C2b R1).
    Keystore(String),
    /// The master key cannot open this key ring (C2b R3).
    WrongMaster,
}

impl From<rusqlite::Error> for KeyError {
    fn from(e: rusqlite::Error) -> Self {
        KeyError::Sqlite(e.to_string())
    }
}

/// One content key per subject, in its own SQLite file.
pub struct KeyRing {
    conn: Connection,
    master: Box<dyn MasterKey>,
    rng: Box<dyn RandomSource>,
    path: PathBuf,
}

impl KeyRing {
    /// Open or create `keys.db` at `path`.
    pub fn open(path: &Path, master: Box<dyn MasterKey>) -> Result<KeyRing, KeyError> {
        KeyRing::open_with(path, master, Box::new(OsRandom))
    }

    /// Open with an explicit random source (R2b: seeded in tests).
    pub fn open_with(
        path: &Path,
        master: Box<dyn MasterKey>,
        rng: Box<dyn RandomSource>,
    ) -> Result<KeyRing, KeyError> {
        let conn = open_conn(path)?;
        KeyRing::finish(conn, path, master, rng, None)
    }

    /// Open with a master key derived from `passphrase` (C2b R2). `params`
    /// apply only when the ring is created; an existing ring keeps its own.
    pub fn open_with_passphrase(
        path: &Path,
        passphrase: &[u8],
        params: KdfParams,
        rng: Box<dyn RandomSource>,
    ) -> Result<KeyRing, KeyError> {
        let mut rng = rng;
        let conn = open_conn(path)?;
        let stored = (meta_get(&conn, "kdf_salt")?, meta_get(&conn, "kdf_params")?);
        let (salt, params, new) = match stored {
            (Some(salt), Some(p)) => (salt, KdfParams::from_json(&p)?, false),
            _ => {
                let mut salt = vec![0u8; 16];
                rng.fill(&mut salt);
                (salt, params.checked()?, true)
            }
        };
        let key = derive(passphrase, &salt, &params)?;
        let kdf = new.then(|| (salt, params.to_json()));
        KeyRing::finish(conn, path, Box::new(PassphraseMaster(key)), rng, kdf)
    }

    /// Verify the master against the stored check value BEFORE writing
    /// anything (C2b R3), then create the schema and, for a new ring, the
    /// check value and KDF settings.
    fn finish(
        mut conn: Connection,
        path: &Path,
        master: Box<dyn MasterKey>,
        rng: Box<dyn RandomSource>,
        kdf: Option<(Vec<u8>, Vec<u8>)>,
    ) -> Result<KeyRing, KeyError> {
        let check = meta_get(&conn, "check")?;
        if let Some(w) = &check {
            match master.unwrap("check", w) {
                Ok(k) if k == CHECK => {}
                _ => return Err(KeyError::WrongMaster),
            }
        } else if let Some((id, w)) = any_wrapped(&conn)? {
            // Review F1: no check row yet, but wrapped keys exist (a ring from
            // before C2b): the master must open one of them before we bind it.
            if master.unwrap(&id, &w).is_err() {
                return Err(KeyError::WrongMaster);
            }
        }
        let tx = conn.transaction()?;
        tx.execute_batch(SCHEMA)?;
        if check.is_none() {
            let w = master.wrap("check", &CHECK)?;
            tx.execute(
                "INSERT INTO meta (key, value) VALUES ('check', ?1)",
                params![w],
            )?;
        }
        if let Some((salt, p)) = kdf {
            tx.execute(
                "INSERT OR REPLACE INTO meta (key, value) VALUES ('kdf_salt', ?1)",
                params![salt],
            )?;
            tx.execute(
                "INSERT OR REPLACE INTO meta (key, value) VALUES ('kdf_params', ?1)",
                params![p],
            )?;
        }
        tx.commit()?;
        Ok(KeyRing {
            conn,
            master,
            rng,
            // Fixed at open, like the event db (review F6).
            path: if path.as_os_str() == ":memory:" {
                path.to_path_buf()
            } else {
                std::path::absolute(path).map_err(|e| KeyError::Sqlite(format!("path: {e}")))?
            },
        })
    }

    /// The subject's key, created on first use.
    pub fn key_for(&mut self, subject: &str) -> Result<(String, [u8; 32]), KeyError> {
        let row: Option<(String, Option<Vec<u8>>, i64)> = self
            .conn
            .query_row(
                "SELECT key_id, wrapped, destroyed FROM keys WHERE subject = ?1",
                params![subject],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        match row {
            Some((_, _, d)) if d != 0 => Err(KeyError::Destroyed(subject.to_string())),
            Some((key_id, Some(w), _)) => {
                let key = self.master.unwrap(&key_id, &w)?;
                Ok((key_id, key))
            }
            Some((key_id, None, _)) => Err(KeyError::Crypto(format!("{key_id}: no wrapped key"))),
            None => {
                let mut key = [0u8; 32];
                self.rng.fill(&mut key);
                let mut id = [0u8; 16];
                self.rng.fill(&mut id);
                let key_id = format!("key_{}", crate::hex(&id));
                let wrapped = self.master.wrap(&key_id, &key)?;
                self.conn.execute(
                    "INSERT INTO keys (subject, key_id, wrapped) VALUES (?1, ?2, ?3)",
                    params![subject, key_id, wrapped],
                )?;
                Ok((key_id, key))
            }
        }
    }

    /// The key with this id; `None` if unknown or destroyed.
    pub fn key_by_id(&self, key_id: &str) -> Result<Option<[u8; 32]>, KeyError> {
        Ok(self.lookup(key_id)?.map(|(_, k)| k))
    }

    /// `(subject, key)` for a live key id.
    pub(crate) fn lookup(&self, key_id: &str) -> Result<Option<(String, [u8; 32])>, KeyError> {
        let row: Option<(String, Option<Vec<u8>>, i64)> = self
            .conn
            .query_row(
                "SELECT subject, wrapped, destroyed FROM keys WHERE key_id = ?1",
                params![key_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        match row {
            Some((subject, Some(w), 0)) => Ok(Some((subject, self.master.unwrap(key_id, &w)?))),
            _ => Ok(None),
        }
    }

    /// The live key id of a subject, if any.
    pub(crate) fn live_key_id(&self, subject: &str) -> Result<Option<String>, KeyError> {
        Ok(self
            .conn
            .query_row(
                "SELECT key_id FROM keys WHERE subject = ?1 AND destroyed = 0",
                params![subject],
                |r| r.get(0),
            )
            .optional()?)
    }

    /// Destroy the subject's key. `Some(key_id)` if a live key was destroyed.
    pub fn destroy(&mut self, subject: &str) -> Result<Option<String>, KeyError> {
        let Some(key_id) = self.live_key_id(subject)? else {
            return Ok(None);
        };
        let tx = self.conn.transaction()?;
        // Overwrite in place first, then drop the value (secure_delete zeroes freed space).
        tx.execute(
            "UPDATE keys SET wrapped = zeroblob(length(wrapped)) WHERE subject = ?1",
            params![subject],
        )?;
        tx.execute(
            "UPDATE keys SET wrapped = NULL, destroyed = 1 WHERE subject = ?1",
            params![subject],
        )?;
        tx.commit()?;
        Ok(Some(key_id))
    }

    /// Live, destroyed or unknown, for a key id (review F5).
    pub(crate) fn status(&self, key_id: &str) -> Result<KeyStatus, KeyError> {
        let row: Option<(String, Option<Vec<u8>>, i64)> = self
            .conn
            .query_row(
                "SELECT subject, wrapped, destroyed FROM keys WHERE key_id = ?1",
                params![key_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        Ok(match row {
            None => KeyStatus::Unknown,
            Some((_, _, d)) if d != 0 => KeyStatus::Destroyed,
            Some((subject, Some(w), _)) => {
                KeyStatus::Live(subject, self.master.unwrap(key_id, &w)?)
            }
            Some((_, None, _)) => KeyStatus::Destroyed,
        })
    }

    /// Keyed fingerprint of `value` for `principal` (specs/C2d R2):
    /// `"hmac-sha256:" + hex(HMAC(secret, field || 0x00 || value))`.
    pub fn fingerprint(
        &mut self,
        principal: &str,
        field: &str,
        value: &[u8],
    ) -> Result<String, KeyError> {
        if field.as_bytes().contains(&0) {
            return Err(KeyError::Crypto("field must not contain NUL".into()));
        }
        let secret = self.secret_for(principal)?;
        let mut msg = Vec::with_capacity(field.len() + 1 + value.len());
        msg.extend_from_slice(field.as_bytes());
        msg.push(0);
        msg.extend_from_slice(value);
        Ok(format!(
            "hmac-sha256:{}",
            crate::hex(&crate::fingerprint::hmac_sha256(&secret, &msg))
        ))
    }

    /// The principal's fingerprint secret, created on first use (R3).
    fn secret_for(&mut self, principal: &str) -> Result<[u8; 32], KeyError> {
        let row: Option<(String, Vec<u8>)> = self
            .conn
            .query_row(
                "SELECT secret_id, wrapped FROM secrets WHERE principal = ?1",
                params![principal],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        if let Some((secret_id, wrapped)) = row {
            return self.master.unwrap(&secret_id, &wrapped);
        }
        let mut secret = [0u8; 32];
        self.rng.fill(&mut secret);
        let mut id = [0u8; 16];
        self.rng.fill(&mut id);
        let secret_id = format!("sec_{}", crate::hex(&id));
        let wrapped = self.master.wrap(&secret_id, &secret)?;
        self.conn.execute(
            "INSERT INTO secrets (principal, secret_id, wrapped) VALUES (?1, ?2, ?3)",
            params![principal, secret_id, wrapped],
        )?;
        Ok(secret)
    }

    /// A fresh key id from this ring's random source.
    pub(crate) fn new_key_id(&mut self) -> String {
        let mut id = [0u8; 16];
        self.rng.fill(&mut id);
        format!("key_{}", crate::hex(&id))
    }

    /// Record that a subject without a key is forgotten (review F2).
    pub(crate) fn tombstone(&mut self, subject: &str, key_id: &str) -> Result<(), KeyError> {
        self.conn.execute(
            "INSERT OR IGNORE INTO keys (subject, key_id, wrapped, destroyed) VALUES (?1, ?2, NULL, 1)",
            params![subject, key_id],
        )?;
        Ok(())
    }

    /// Whether the subject's key was destroyed.
    pub fn is_forgotten(&self, subject: &str) -> Result<bool, KeyError> {
        let d: Option<i64> = self
            .conn
            .query_row(
                "SELECT destroyed FROM keys WHERE subject = ?1",
                params![subject],
                |r| r.get(0),
            )
            .optional()?;
        Ok(d.is_some_and(|d| d != 0))
    }

    /// Encrypt content with a fresh nonce from this ring's random source.
    pub(crate) fn seal(
        &mut self,
        key: &[u8; 32],
        aad: &[u8],
        msg: &[u8],
    ) -> Result<([u8; NONCE], Vec<u8>), KeyError> {
        let mut nonce = [0u8; NONCE];
        self.rng.fill(&mut nonce);
        let ct = seal_with(key, &nonce, aad, msg)?;
        Ok((nonce, ct))
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }
}

/// `N` random bytes from the OS.
pub(crate) fn random<const N: usize>() -> Result<[u8; N], KeyError> {
    let mut b = [0u8; N];
    getrandom::fill(&mut b).map_err(|e| KeyError::Crypto(format!("no randomness: {e}")))?;
    Ok(b)
}

/// XChaCha20-Poly1305 under `nonce`.
pub(crate) fn seal_with(
    key: &[u8; 32],
    nonce: &[u8; NONCE],
    aad: &[u8],
    msg: &[u8],
) -> Result<Vec<u8>, KeyError> {
    XChaCha20Poly1305::new(key.into())
        .encrypt(XNonce::from_slice(nonce), Payload { msg, aad })
        .map_err(|_| KeyError::Crypto("encryption failed".into()))
}

/// Inverse of `seal`; fails on any tampering or a wrong key.
pub(crate) fn open_sealed(
    key: &[u8; 32],
    nonce: &[u8],
    aad: &[u8],
    ct: &[u8],
) -> Result<Vec<u8>, KeyError> {
    if nonce.len() != NONCE {
        return Err(KeyError::Crypto("bad nonce length".into()));
    }
    XChaCha20Poly1305::new(key.into())
        .decrypt(XNonce::from_slice(nonce), Payload { msg: ct, aad })
        .map_err(|_| KeyError::Crypto("decryption failed".into()))
}

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value BLOB NOT NULL);
CREATE TABLE IF NOT EXISTS secrets (
    principal TEXT PRIMARY KEY,
    secret_id TEXT UNIQUE NOT NULL,
    wrapped BLOB NOT NULL
);
CREATE TABLE IF NOT EXISTS keys (
    subject TEXT PRIMARY KEY,
    key_id TEXT UNIQUE NOT NULL,
    wrapped BLOB,
    destroyed INTEGER NOT NULL DEFAULT 0
);";

/// The value wrapped under the master as `check` (C2b R3).
const CHECK: [u8; 32] = *b"phrone-master-check-v1\0\0\0\0\0\0\0\0\0\0";

/// A connection with the key ring's pragmas; writes nothing to an existing file.
fn open_conn(path: &Path) -> Result<Connection, KeyError> {
    let conn = Connection::open(path)?;
    // Freed bytes are zeroed, and no WAL keeps old pages around (C2 R5).
    conn.execute_batch("PRAGMA secure_delete = ON; PRAGMA journal_mode = DELETE;")?;
    Ok(conn)
}

/// One existing wrapped key or secret, if any (read-only; review F1).
fn any_wrapped(conn: &Connection) -> Result<Option<(String, Vec<u8>)>, KeyError> {
    for (table, id_col) in [("keys", "key_id"), ("secrets", "secret_id")] {
        let has: bool = conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1)",
            params![table],
            |r| r.get(0),
        )?;
        if !has {
            continue;
        }
        let row: Option<(String, Vec<u8>)> = conn
            .query_row(
                &format!("SELECT {id_col}, wrapped FROM {table} WHERE wrapped IS NOT NULL LIMIT 1"),
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        if row.is_some() {
            return Ok(row);
        }
    }
    Ok(None)
}

/// A `meta` value, or `None` if the table or key does not exist (read-only).
fn meta_get(conn: &Connection, key: &str) -> Result<Option<Vec<u8>>, KeyError> {
    let has: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'meta')",
        [],
        |r| r.get(0),
    )?;
    if !has {
        return Ok(None);
    }
    Ok(conn
        .query_row("SELECT value FROM meta WHERE key = ?1", params![key], |r| {
            r.get(0)
        })
        .optional()?)
}

/// XChaCha20-Poly1305 wrap of a 32-byte key under `master`, AAD bound to `id`.
pub(crate) fn aead_wrap(master: &[u8; 32], id: &str, key: &[u8; 32]) -> Result<Vec<u8>, KeyError> {
    let nonce = random()?;
    let ct = seal_with(master, &nonce, format!("phrone-wrap|{id}").as_bytes(), key)?;
    let mut out = nonce.to_vec();
    out.extend_from_slice(&ct);
    Ok(out)
}

/// Inverse of `aead_wrap`.
pub(crate) fn aead_unwrap(
    master: &[u8; 32],
    id: &str,
    wrapped: &[u8],
) -> Result<[u8; 32], KeyError> {
    if wrapped.len() <= NONCE {
        return Err(KeyError::Crypto("wrapped key too short".into()));
    }
    let (nonce, ct) = wrapped.split_at(NONCE);
    let plain = open_sealed(master, nonce, format!("phrone-wrap|{id}").as_bytes(), ct)?;
    plain
        .try_into()
        .map_err(|_| KeyError::Crypto("unwrapped key has the wrong length".into()))
}

/// Largest accepted Argon2 settings (C2b review F2).
const MAX_M_KIB: u32 = 4 * 1024 * 1024;
const MAX_T_COST: u32 = 64;
const MAX_P_COST: u32 = 16;

/// Argon2id parameters (C2b R2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KdfParams {
    pub m_kib: u32,
    pub t_cost: u32,
    pub p_cost: u32,
}

impl Default for KdfParams {
    fn default() -> Self {
        KdfParams {
            m_kib: 65_536,
            t_cost: 3,
            p_cost: 1,
        }
    }
}

impl KdfParams {
    fn to_json(self) -> Vec<u8> {
        format!(
            r#"{{"alg":"argon2id","m_kib":{},"p_cost":{},"t_cost":{}}}"#,
            self.m_kib, self.p_cost, self.t_cost
        )
        .into_bytes()
    }

    fn from_json(b: &[u8]) -> Result<KdfParams, KeyError> {
        let v: serde_json::Value = serde_json::from_slice(b)
            .map_err(|e| KeyError::Crypto(format!("bad kdf_params: {e}")))?;
        if v["alg"] != "argon2id" {
            return Err(KeyError::Crypto("unknown kdf".into()));
        }
        let n = |k: &str| {
            v[k].as_u64()
                .and_then(|x| u32::try_from(x).ok())
                .ok_or_else(|| KeyError::Crypto(format!("bad kdf_params.{k}")))
        };
        KdfParams {
            m_kib: n("m_kib")?,
            t_cost: n("t_cost")?,
            p_cost: n("p_cost")?,
        }
        .checked()
    }

    /// Bounds on stored parameters (C2b review F2): a tampered value must
    /// fail cleanly, never hang, abort on allocation or overflow in argon2.
    fn checked(self) -> Result<KdfParams, KeyError> {
        if self.m_kib > MAX_M_KIB
            || !(1..=MAX_T_COST).contains(&self.t_cost)
            || !(1..=MAX_P_COST).contains(&self.p_cost)
        {
            return Err(KeyError::Crypto(format!(
                "kdf_params out of range (m_kib <= {MAX_M_KIB}, t_cost 1..={MAX_T_COST}, p_cost 1..={MAX_P_COST})"
            )));
        }
        Ok(self)
    }
}

fn derive(passphrase: &[u8], salt: &[u8], p: &KdfParams) -> Result<[u8; 32], KeyError> {
    let params = argon2::Params::new(p.m_kib, p.t_cost, p.p_cost, Some(32))
        .map_err(|e| KeyError::Crypto(format!("kdf params: {e}")))?;
    let mut out = [0u8; 32];
    argon2::Argon2::new(argon2::Algorithm::Argon2id, argon2::Version::V0x13, params)
        .hash_password_into(passphrase, salt, &mut out)
        .map_err(|e| KeyError::Crypto(format!("kdf: {e}")))?;
    Ok(out)
}

/// A master key derived from a passphrase.
struct PassphraseMaster([u8; 32]);

impl MasterKey for PassphraseMaster {
    fn wrap(&self, key_id: &str, key: &[u8; 32]) -> Result<Vec<u8>, KeyError> {
        aead_wrap(&self.0, key_id, key)
    }
    fn unwrap(&self, key_id: &str, wrapped: &[u8]) -> Result<[u8; 32], KeyError> {
        aead_unwrap(&self.0, key_id, wrapped)
    }
}

/// The master key kept in the OS keystore (C2b R1; decision 039).
pub struct OsKeystoreMaster([u8; 32]);

impl OsKeystoreMaster {
    /// Read the master key from the OS keystore, or create and store one.
    /// Never falls back to a file.
    pub fn load_or_create(service: &str, account: &str) -> Result<OsKeystoreMaster, KeyError> {
        // Review F3: keyring falls back to an in-memory mock store on any OS
        // without a native backend; that would lose the key on restart.
        if !cfg!(any(
            target_os = "macos",
            target_os = "windows",
            target_os = "linux"
        )) {
            return Err(KeyError::Keystore(
                "no supported OS keystore on this platform; use passphrase mode".into(),
            ));
        }
        let entry =
            keyring::Entry::new(service, account).map_err(|e| KeyError::Keystore(e.to_string()))?;
        match entry.get_password() {
            Ok(hex) => crate::unhex(&hex)
                .and_then(|v| <[u8; 32]>::try_from(v).ok())
                .map(OsKeystoreMaster)
                .ok_or_else(|| KeyError::Keystore("stored master key is malformed".into())),
            Err(keyring::Error::NoEntry) => {
                let key: [u8; 32] = random()?;
                entry
                    .set_password(&crate::hex(&key))
                    .map_err(|e| KeyError::Keystore(e.to_string()))?;
                // Review F4: two first runs may race; use what the keystore
                // holds now, so every process converges on one key.
                let stored = entry
                    .get_password()
                    .map_err(|e| KeyError::Keystore(e.to_string()))?;
                crate::unhex(&stored)
                    .and_then(|v| <[u8; 32]>::try_from(v).ok())
                    .map(OsKeystoreMaster)
                    .ok_or_else(|| KeyError::Keystore("stored master key is malformed".into()))
            }
            Err(e) => Err(KeyError::Keystore(e.to_string())),
        }
    }

    /// Remove the keystore entry.
    pub fn delete(service: &str, account: &str) -> Result<(), KeyError> {
        keyring::Entry::new(service, account)
            .and_then(|e| e.delete_credential())
            .map_err(|e| KeyError::Keystore(e.to_string()))
    }
}

impl MasterKey for OsKeystoreMaster {
    fn wrap(&self, key_id: &str, key: &[u8; 32]) -> Result<Vec<u8>, KeyError> {
        aead_wrap(&self.0, key_id, key)
    }
    fn unwrap(&self, key_id: &str, wrapped: &[u8]) -> Result<[u8; 32], KeyError> {
        aead_unwrap(&self.0, key_id, wrapped)
    }
}

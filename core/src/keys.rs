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

/// Test-only master keys and random sources.
pub mod testing {
    use super::{KeyError, MasterKey, RandomSource, open_sealed, random, seal_with};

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
            let nonce = random()?;
            let ct = seal_with(
                &self.0,
                &nonce,
                format!("phrone-wrap|{key_id}").as_bytes(),
                key,
            )?;
            let mut out = nonce.to_vec();
            out.extend_from_slice(&ct);
            Ok(out)
        }

        fn unwrap(&self, key_id: &str, wrapped: &[u8]) -> Result<[u8; 32], KeyError> {
            if wrapped.len() <= super::NONCE {
                return Err(KeyError::Crypto("wrapped key too short".into()));
            }
            let (nonce, ct) = wrapped.split_at(super::NONCE);
            let plain = open_sealed(
                &self.0,
                nonce,
                format!("phrone-wrap|{key_id}").as_bytes(),
                ct,
            )?;
            plain
                .try_into()
                .map_err(|_| KeyError::Crypto("unwrapped key has the wrong length".into()))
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
        let conn = Connection::open(path)?;
        // Freed bytes are zeroed, and no WAL keeps old pages around (R5).
        conn.execute_batch(
            "PRAGMA secure_delete = ON;
             PRAGMA journal_mode = DELETE;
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
             );",
        )?;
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

//! The spool: one file per turn the shim could not deliver (specs/D2 design
//! §1.1; R3, R4, R6, R7, R11, R12; decisions 040, 053).
//!
//! Shared by the shim (`phrone turn`, which writes entries and loss marks)
//! and `phroned` (which replays entries and sets damaged ones aside). Every
//! folder here is a 0700 folder of this user; nothing in `damaged/` or
//! `lost/` is ever deleted by this module.

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{Map, Value, json};

use crate::turnlog::Role;

pub const VERSION: u64 = 1;
pub const MAX_BODY: usize = 1024 * 1024; // equals phroned's http::MAX_BODY
pub const MAX_ENTRY: u64 = 2 * 1024 * 1024; // a bigger file is damaged (R11)
pub const TMP_PREFIX: &str = ".tmp-";
pub const STALE_TMP: std::time::Duration = std::time::Duration::from_secs(60);
/// At daemon start, a `.tmp-` older than this is a crashed write; a younger
/// one may be a shim writing now (decision 054 §1).
pub const START_GRACE: std::time::Duration = std::time::Duration::from_secs(2);

/// Sub-folder for entries set aside (R11).
const DAMAGED: &str = "damaged";
/// Sub-folder for loss marks (R7).
const LOST: &str = "lost";
/// A loss mark bigger than this is not read (counted as `lost`).
const MAX_MARK: u64 = 64 * 1024;
/// A loss-mark reason longer than this is counted as `lost`.
const MAX_REASON: usize = 200;

/// The seven body fields of api-v0 §4.10, in the order they are checked.
const BODY_FIELDS: [&str; 7] = [
    "turn_id",
    "host",
    "session_id",
    "project",
    "role",
    "text",
    "occurred_at",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpoolTurn {
    pub turn_id: String,
    pub host: String,
    pub session_id: String,
    pub project: String,
    pub role: Role,
    pub text: String,
    pub occurred_at: String,
}

impl SpoolTurn {
    /// R4: turn_id, host, session_id non-empty; host without ':'; body() at most MAX_BODY.
    /// Err names the rule broken ("empty-host", "host-colon", "too-large", ...).
    pub fn check(&self) -> Result<(), String> {
        if self.turn_id.is_empty() {
            return Err("empty-turn-id".into());
        }
        if self.host.is_empty() {
            return Err("empty-host".into());
        }
        if self.session_id.is_empty() {
            return Err("empty-session".into());
        }
        if self.host.contains(':') {
            return Err("host-colon".into());
        }
        if self.body().len() > MAX_BODY {
            return Err("too-large".into());
        }
        Ok(())
    }

    /// The api-v0 §4.10 body: the seven fields, as a JSON object.
    pub fn body(&self) -> Vec<u8> {
        serde_json::to_vec(&Value::Object(self.fields())).unwrap_or_default()
    }

    fn fields(&self) -> Map<String, Value> {
        let mut m = Map::new();
        m.insert("turn_id".into(), json!(self.turn_id));
        m.insert("host".into(), json!(self.host));
        m.insert("session_id".into(), json!(self.session_id));
        m.insert("project".into(), json!(self.project));
        m.insert("role".into(), json!(self.role.as_str()));
        m.insert("text".into(), json!(self.text));
        m.insert("occurred_at".into(), json!(self.occurred_at));
        m
    }
}

/// 128 random bits as 32 lowercase hex digits (getrandom).
pub fn new_turn_id() -> String {
    let mut b = [0u8; 16];
    if getrandom::fill(&mut b).is_err() {
        // No OS randomness: the shim must still not fail (034 §3). The id
        // only needs to be unique; derive it from the clock, the pid and a
        // per-process counter.
        use sha2::{Digest, Sha256};
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let mut h = Sha256::new();
        h.update(now_nanos().to_le_bytes());
        h.update(std::process::id().to_le_bytes());
        h.update(COUNTER.fetch_add(1, Ordering::SeqCst).to_le_bytes());
        b.copy_from_slice(&h.finalize()[..16]);
    }
    hex(&b)
}

fn hex(b: &[u8]) -> String {
    const D: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(b.len() * 2);
    for x in b {
        s.push(char::from(D[usize::from(x >> 4)]));
        s.push(char::from(D[usize::from(x & 0xf)]));
    }
    s
}

/// RFC 3339 UTC with milliseconds, now (the store's clock format).
pub fn now_rfc3339() -> String {
    rfc3339_of(SystemTime::now())
}

fn rfc3339_of(t: SystemTime) -> String {
    let d = t.duration_since(UNIX_EPOCH).unwrap_or_default();
    crate::store::rfc3339_millis(d.as_secs(), d.subsec_millis())
}

/// Nanoseconds since 1970 now.
pub fn now_nanos() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos()
}

/// format!("{nanos:020}-{turn_id}.json")
pub fn entry_name(nanos: u128, turn_id: &str) -> String {
    format!("{nanos:020}-{turn_id}.json")
}

/// A turn id that is safe inside a file name: non-empty, no path parts.
fn name_safe(turn_id: &str) -> bool {
    !turn_id.is_empty()
        && turn_id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
}

/// Create `dir` with mode 0700 if absent; else it must be a directory (not a
/// symlink) owned by `own_uid` with no group or other bits. Err: why not.
pub fn ensure_dir(dir: &Path, own_uid: u32) -> Result<(), String> {
    match fs::symlink_metadata(dir) {
        Ok(m) => safe_dir(dir, &m, own_uid),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            match fs::DirBuilder::new().mode(0o700).create(dir) {
                Ok(()) => {
                    // The umask may have taken bits away; never adds any.
                    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))
                        .map_err(|e| format!("{}: chmod: {e}", dir.display()))?;
                }
                // Created by someone else meanwhile: check theirs.
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(format!("{}: create: {e}", dir.display())),
            }
            let m = fs::symlink_metadata(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            safe_dir(dir, &m, own_uid)
        }
        Err(e) => Err(format!("{}: {e}", dir.display())),
    }
}

fn safe_dir(dir: &Path, m: &fs::Metadata, own_uid: u32) -> Result<(), String> {
    if !m.file_type().is_dir() {
        return Err(format!("{} is not a directory", dir.display()));
    }
    if m.uid() != own_uid {
        return Err(format!("{} belongs to another user", dir.display()));
    }
    if m.mode() & 0o077 != 0 {
        return Err(format!(
            "{} has mode {:o}, not 0700",
            dir.display(),
            m.mode() & 0o777
        ));
    }
    Ok(())
}

/// R6: temp file `.tmp-<turn_id>` in `spool`, mode 0600, write, sync, rename
/// to entry_name(nanos, ..). Entry JSON = body fields + "v": 1 + "spooled_at".
pub fn write_entry(
    spool: &Path,
    t: &SpoolTurn,
    spooled_at: &str,
    nanos: u128,
) -> io::Result<PathBuf> {
    if !name_safe(&t.turn_id) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "the turn id cannot name a spool entry",
        ));
    }
    let mut m = t.fields();
    m.insert("v".into(), json!(VERSION));
    m.insert("spooled_at".into(), json!(spooled_at));
    let bytes = serde_json::to_vec(&Value::Object(m)).map_err(io::Error::other)?;
    let tmp = spool.join(format!("{TMP_PREFIX}{}", t.turn_id));
    let fin = spool.join(entry_name(nanos, &t.turn_id));
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&tmp)?;
    let written = f
        .write_all(&bytes)
        .and_then(|()| flush(&f))
        .and_then(|()| fs::rename(&tmp, &fin));
    drop(f);
    if let Err(e) = written {
        // Our own half-written temp file: removed, so it is not counted a
        // second time as `incomplete` (the caller reports the loss).
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(fin)
}

/// R11: Err names the damage. Accepts exactly the fields write_entry writes.
pub fn parse_entry(bytes: &[u8]) -> Result<SpoolTurn, String> {
    let v: Value = serde_json::from_slice(bytes).map_err(|e| format!("not-json: {e}"))?;
    let Value::Object(m) = v else {
        return Err("not-object".into());
    };
    if let Some(k) = m
        .keys()
        .find(|k| !BODY_FIELDS.contains(&k.as_str()) && *k != "v" && *k != "spooled_at")
    {
        return Err(format!("unknown-field: {k}"));
    }
    match m.get("v") {
        None => return Err("missing-field: v".into()),
        Some(Value::Number(n)) if n.as_u64() == Some(VERSION) => {}
        Some(Value::Number(_)) => return Err("unknown-version".into()),
        Some(_) => return Err("wrong-type: v".into()),
    }
    let s = |k: &str| -> Result<String, String> {
        match m.get(k) {
            None => Err(format!("missing-field: {k}")),
            Some(Value::String(s)) => Ok(s.clone()),
            Some(_) => Err(format!("wrong-type: {k}")),
        }
    };
    s("spooled_at")?;
    let role = s("role")?;
    let role = Role::parse(&role).ok_or_else(|| "wrong-value: role".to_string())?;
    Ok(SpoolTurn {
        turn_id: s("turn_id")?,
        host: s("host")?,
        session_id: s("session_id")?,
        project: s("project")?,
        role,
        text: s("text")?,
        occurred_at: s("occurred_at")?,
    })
}

pub struct Scan {
    pub entries: Vec<PathBuf>,
    pub tmp: Vec<(PathBuf, std::time::Duration)>,
}

/// Files directly in `spool`: final entries sorted by name, and `.tmp-` files
/// with their age. Sub-folders (damaged/, lost/) and other names are ignored.
pub fn scan(spool: &Path) -> io::Result<Scan> {
    let mut entries = Vec::new();
    let mut tmp = Vec::new();
    let now = SystemTime::now();
    for e in fs::read_dir(spool)? {
        let e = e?;
        let Ok(name) = e.file_name().into_string() else {
            continue;
        };
        // Not followed: a symlink is listed as itself (and is damaged).
        let ft = e.file_type()?;
        if ft.is_dir() {
            continue;
        }
        if name.starts_with(TMP_PREFIX) {
            let age = fs::symlink_metadata(e.path())
                .and_then(|m| m.modified())
                .ok()
                .and_then(|m| now.duration_since(m).ok())
                .unwrap_or(Duration::ZERO);
            tmp.push((e.path(), age));
        } else if name.ends_with(".json") && !name.starts_with('.') {
            entries.push(e.path());
        }
    }
    entries.sort();
    Ok(Scan { entries, tmp })
}

/// R11: move `file` into `spool/damaged/` (0700, created if absent) with its
/// content unchanged; if the name is taken, a numeric suffix is added. Never deletes.
pub fn set_aside(spool: &Path, file: &Path, own_uid: u32) -> io::Result<PathBuf> {
    let damaged = spool.join(DAMAGED);
    ensure_dir(&damaged, own_uid).map_err(io::Error::other)?;
    let name = file
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no file name"))?
        .to_string_lossy()
        .into_owned();
    let mut target = damaged.join(&name);
    let mut n = 0u64;
    while taken(&target)? {
        n += 1;
        target = damaged.join(format!("{name}.{n}"));
    }
    // `rename` moves a symlink itself, never its target.
    fs::rename(file, &target)?;
    Ok(target)
}

/// Plain fsync(2): the durability SQLite gives `turns.db` by default on
/// macOS (not F_FULLFSYNC, which `File::sync_all` uses there).
fn flush(f: &File) -> io::Result<()> {
    use std::os::fd::AsRawFd;
    nix::unistd::fsync(f.as_raw_fd()).map_err(io::Error::from)
}

fn taken(p: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(p) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

/// R7: `spool/lost/<nanos:020>-<turn_id>`, JSON {reason, host, session_id,
/// project, role, occurred_at} — never the text.
pub fn write_loss_mark(
    spool: &Path,
    t: &SpoolTurn,
    reason: &str,
    nanos: u128,
    own_uid: u32,
) -> io::Result<PathBuf> {
    let lost = spool.join(LOST);
    ensure_dir(&lost, own_uid).map_err(io::Error::other)?;
    let id = if name_safe(&t.turn_id) {
        t.turn_id.as_str()
    } else {
        "no-id"
    };
    let p = lost.join(format!("{nanos:020}-{id}"));
    let v = json!({
        "reason": reason,
        "host": t.host,
        "session_id": t.session_id,
        "project": t.project,
        "role": t.role.as_str(),
        "occurred_at": t.occurred_at,
    });
    let bytes = serde_json::to_vec(&v).map_err(io::Error::other)?;
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&p)?;
    f.write_all(&bytes)?;
    flush(&f)?;
    Ok(p)
}

pub struct Losses {
    pub total: u64,
    pub by_reason: BTreeMap<String, u64>,
    pub newest: Option<String>,
}

/// R12: files in damaged/ (reason "incomplete" if the name starts with
/// .tmp-, else "damaged") plus lost/ (its "reason" field; "lost" if unreadable).
/// newest: the latest modification time among them, RFC 3339.
pub fn losses(spool: &Path) -> Losses {
    let mut l = Losses {
        total: 0,
        by_reason: BTreeMap::new(),
        newest: None,
    };
    let mut newest: Option<SystemTime> = None;
    let mut count = |reason: String, m: &fs::Metadata| {
        l.total += 1;
        *l.by_reason.entry(reason).or_default() += 1;
        if let Ok(t) = m.modified()
            && newest.is_none_or(|n| t > n)
        {
            newest = Some(t);
        }
    };
    for (p, m) in files_in(&spool.join(DAMAGED)) {
        let incomplete = p
            .file_name()
            .is_some_and(|n| n.to_string_lossy().starts_with(TMP_PREFIX));
        let reason = if incomplete { "incomplete" } else { "damaged" };
        count(reason.to_string(), &m);
    }
    for (p, m) in files_in(&spool.join(LOST)) {
        let reason = mark_reason(&p).unwrap_or_else(|| "lost".to_string());
        count(reason, &m);
    }
    l.newest = newest.map(rfc3339_of);
    l
}

/// Every non-folder entry directly in `dir` (symlinks not followed).
fn files_in(dir: &Path) -> Vec<(PathBuf, fs::Metadata)> {
    let Ok(rd) = fs::read_dir(dir) else {
        return Vec::new();
    };
    rd.filter_map(Result::ok)
        .filter_map(|e| {
            let m = fs::symlink_metadata(e.path()).ok()?;
            (!m.is_dir()).then(|| (e.path(), m))
        })
        .collect()
}

/// Open `p` for reading without following a symlink (`O_NOFOLLOW`: a
/// symlink fails to open) and without waiting on a FIFO (`O_NONBLOCK`). The
/// caller checks the opened file's own metadata, so nothing can be swapped
/// in between a check and the open (review M2).
pub fn open_no_follow(p: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_NONBLOCK)
        .open(p)
}

/// The `reason` of a loss mark, if it is a small regular file holding a JSON
/// object with a short string reason.
fn mark_reason(p: &Path) -> Option<String> {
    let f = open_no_follow(p).ok()?;
    let m = f.metadata().ok()?;
    if !m.is_file() || m.len() > MAX_MARK {
        return None;
    }
    let mut b = Vec::new();
    f.take(MAX_MARK).read_to_end(&mut b).ok()?;
    let v: Value = serde_json::from_slice(&b).ok()?;
    let r = v.get("reason")?.as_str()?;
    (!r.is_empty() && r.len() <= MAX_REASON && !r.chars().any(char::is_control))
        .then(|| r.to_string())
}

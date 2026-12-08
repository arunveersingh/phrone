//! The store registry, `projects.toml` (specs/D1 R17; decisions 036 §1,
//! 051 §5, 052 Q7). A strict, hand-parsed TOML subset, written atomically.
//!
//! The subset (design §4): one `[[store]]` line per entry, followed by
//! `key = value` lines for exactly the keys `path` (absolute), `store_id`,
//! `count`, `head` (when `count > 0`) and the optional `pending` (the
//! daemon's writes in flight past the recorded head, review L2). Strings are
//! double-quoted with the escapes `\\` and `\"` only; `count` and `pending`
//! are decimal integers; `head` is 64 lowercase hex digits. Blank lines are
//! allowed; anything else (comments, other tables, other keys, other
//! escapes, relative paths) is refused with its 1-based line number.

use std::io::Write as _;
use std::path::{Path, PathBuf};

use crate::store::Store;
use crate::{hex, unhex};

/// One registered store: path, id, and the head the daemon last saw.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub path: PathBuf,
    pub store_id: String,
    /// Event count at the recorded head.
    pub count: u64,
    /// Lowercase hex SHA-256 of the stored bytes of event `count`;
    /// `None` when `count` is 0.
    pub head: Option<String>,
}

/// How a store compares with its entry (R17).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StoreCheck {
    Ok,
    Ahead { unrecorded: u64 },
    HistoryDiffers { at: u64 },
    IdDiffers { recorded: String, found: String },
    Missing,
}

/// Registry errors.
#[derive(Debug)]
pub enum RegistryError {
    /// The file is outside the subset; `line` is 1-based.
    Parse {
        line: usize,
        reason: String,
    },
    /// The store does not match its entry; nothing was moved (R17).
    Mismatch(StoreCheck),
    NotRegistered(PathBuf),
    Io(String),
    Store(String),
}

/// The entries of one `projects.toml`.
pub struct Registry {
    file: PathBuf,
    entries: Vec<Entry>,
    /// Per entry (same index): the daemon's writes recorded as in flight
    /// since the recorded head (review L2); 0 when none.
    pending: Vec<u64>,
}

impl Registry {
    /// A registry with no entries that will be saved at `path` (the first
    /// start, when no `projects.toml` exists yet).
    pub fn empty(path: &Path) -> Registry {
        Registry {
            file: path.to_path_buf(),
            entries: Vec::new(),
            pending: Vec::new(),
        }
    }

    /// Load `path`; anything outside the subset is refused with its line.
    /// A missing file is an `Io` error, not an empty registry: the caller
    /// decides whether a missing file is a first start.
    pub fn load(path: &Path) -> Result<Registry, RegistryError> {
        let text = std::fs::read(path)
            .map_err(|e| RegistryError::Io(format!("{}: {e}", path.display())))?;
        let text = String::from_utf8(text).map_err(|e| RegistryError::Parse {
            line: 1 + e.as_bytes()[..e.utf8_error().valid_up_to()]
                .iter()
                .filter(|b| **b == b'\n')
                .count(),
            reason: "not UTF-8".into(),
        })?;
        let (entries, pending) = parse(&text)?.into_iter().unzip();
        Ok(Registry {
            file: path.to_path_buf(),
            entries,
            pending,
        })
    }

    /// Write the file atomically (temp file + rename).
    pub fn save(&self) -> Result<(), RegistryError> {
        let mut out = String::new();
        for (i, e) in self.entries.iter().enumerate() {
            if i > 0 {
                out.push('\n');
            }
            let path = e.path.to_str().ok_or_else(|| {
                RegistryError::Store(format!("path is not UTF-8: {}", e.path.display()))
            })?;
            out.push_str("[[store]]\n");
            out.push_str(&format!("path = {}\n", quote(path)?));
            out.push_str(&format!("store_id = {}\n", quote(&e.store_id)?));
            out.push_str(&format!("count = {}\n", e.count));
            if let Some(h) = &e.head {
                out.push_str(&format!("head = {}\n", quote(h)?));
            }
            let pending = self.pending.get(i).copied().unwrap_or(0);
            if pending > 0 {
                out.push_str(&format!("pending = {pending}\n"));
            }
        }
        let io = |e: std::io::Error| RegistryError::Io(format!("{}: {e}", self.file.display()));
        let dir = match self.file.parent() {
            Some(d) if !d.as_os_str().is_empty() => d.to_path_buf(),
            _ => PathBuf::from("."),
        };
        let name = self
            .file
            .file_name()
            .ok_or_else(|| RegistryError::Io(format!("no file name: {}", self.file.display())))?;
        // Review L1: a fresh, unpredictable temp name, created with O_EXCL
        // (`create_new`), which never follows a symlink planted at the name.
        let (tmp, mut f) = {
            let mut tries = 0;
            loop {
                let mut suffix = [0u8; 8];
                getrandom::fill(&mut suffix)
                    .map_err(|e| RegistryError::Io(format!("no OS randomness: {e}")))?;
                let mut tmp_name = std::ffi::OsString::from(".");
                tmp_name.push(name);
                tmp_name.push(format!(".tmp-{}-{}", std::process::id(), hex(&suffix)));
                let tmp = dir.join(tmp_name);
                match std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&tmp)
                {
                    Ok(f) => break (tmp, f),
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && tries < 8 => {
                        tries += 1;
                    }
                    Err(e) => return Err(io(e)),
                }
            }
        };
        let written = (|| {
            f.write_all(out.as_bytes())?;
            f.sync_all()?;
            std::fs::rename(&tmp, &self.file)?;
            // The rename itself is durable once the directory is synced.
            std::fs::File::open(&dir)?.sync_all()
        })();
        if written.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        written.map_err(io)
    }

    /// Register `store` at `path` with its id and current head (library
    /// only, Q8). A path that is already registered is refused: changing an
    /// entry is `accept`, an owner action.
    pub fn add(&mut self, path: &Path, store: &Store) -> Result<(), RegistryError> {
        let path = absolute(path)?;
        if self.find(&path).is_some() {
            return Err(RegistryError::Store(format!(
                "{} is already registered",
                path.display()
            )));
        }
        let path_str = path.to_str().ok_or_else(|| {
            RegistryError::Store(format!("path is not UTF-8: {}", path.display()))
        })?;
        quote(path_str)?;
        let (count, head) = head_of(store)?;
        self.entries.push(Entry {
            path,
            store_id: store.store_id().map_err(store_err)?,
            count,
            head,
        });
        self.pending.push(0);
        Ok(())
    }

    /// Every entry, in file order.
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// The entry for `path`, if registered.
    pub fn entry(&self, path: &Path) -> Option<&Entry> {
        let path = absolute(path).ok()?;
        self.find(&path).map(|i| &self.entries[i])
    }

    /// Compare a store (`None`: no file at the path) with its entry.
    pub fn check(&self, entry: &Entry, store: Option<&Store>) -> StoreCheck {
        let Some(store) = store else {
            return StoreCheck::Missing;
        };
        let found = match store.store_id() {
            Ok(id) => id,
            Err(e) => format!("unreadable: {e:?}"),
        };
        if found != entry.store_id {
            return StoreCheck::IdDiffers {
                recorded: entry.store_id.clone(),
                found,
            };
        }
        let differs = StoreCheck::HistoryDiffers { at: entry.count };
        if entry.count > 0 {
            let at = match store.hash_at(entry.count) {
                Ok(h) => h,
                Err(_) => return differs,
            };
            match (at, &entry.head) {
                (Some(h), Some(want)) if hex(&h) == *want => {}
                _ => return differs,
            }
        } else if entry.head.is_some() {
            return differs;
        }
        // Review L2: events up to the daemon's recorded in-flight writes are
        // its own (a kill between the write and the head update).
        let pending = self
            .entries
            .iter()
            .position(|e| e == entry)
            .and_then(|i| self.pending.get(i).copied())
            .filter(|_| self.is_daemon_own(&entry.path))
            .unwrap_or(0);
        match store.last_seq() {
            Ok(last) if last >= entry.count && last - entry.count <= pending => StoreCheck::Ok,
            Ok(last) if last > entry.count => StoreCheck::Ahead {
                unrecorded: last - entry.count,
            },
            // The event at `count` exists, so `last >= count`; anything else
            // is a store that cannot be read consistently.
            _ => differs,
        }
    }

    /// Move the recorded head to the store's head; only when the check is
    /// `Ok` or `Ahead` (the daemon's own writes). Otherwise refused, nothing
    /// changed.
    pub fn record_head(&mut self, path: &Path, store: &Store) -> Result<(), RegistryError> {
        let abs = absolute(path)?;
        let i = self
            .find(&abs)
            .ok_or_else(|| RegistryError::NotRegistered(abs.clone()))?;
        match self.check(&self.entries[i], Some(store)) {
            StoreCheck::Ok | StoreCheck::Ahead { .. } => {}
            other => return Err(RegistryError::Mismatch(other)),
        }
        let (count, head) = head_of(store)?;
        let e = &mut self.entries[i];
        e.count = count;
        e.head = head;
        self.pending[i] = 0;
        Ok(())
    }

    /// Record, and save, that `n` writes by the daemon are about to be
    /// appended to the store at `path`, so a kill between such a write and
    /// the next `record_head` is not reported as `Ahead` at the next start
    /// (design §6: the gap is at most the writes in flight; review L2). A
    /// store ahead by more than the recorded pending writes stays `Ahead`.
    ///
    /// Only the daemon's own turn log (`turns.db` next to `projects.toml`)
    /// has its pending write honoured by `check`, and `n` is 0 or 1
    /// (re-review N1).
    pub fn record_pending(&mut self, path: &Path, n: u64) -> Result<(), RegistryError> {
        if n > 1 {
            return Err(RegistryError::Store(format!(
                "pending = {n}: at most 1 write is in flight"
            )));
        }
        let abs = absolute(path)?;
        let i = self
            .find(&abs)
            .ok_or_else(|| RegistryError::NotRegistered(abs.clone()))?;
        self.pending[i] = n;
        self.save()
    }

    /// The pending writes recorded for `path` (0 when none or unregistered).
    pub fn pending(&self, path: &Path) -> u64 {
        absolute(path)
            .ok()
            .and_then(|a| self.find(&a))
            .and_then(|i| self.pending.get(i).copied())
            .unwrap_or(0)
    }

    /// Whether `path` is a store only the daemon writes: `turns.db`
    /// (re-review N1) or `global.db` (decision 063) in the directory of
    /// this `projects.toml`, compared canonically.
    fn is_daemon_own(&self, path: &Path) -> bool {
        let dir = match self.file.parent() {
            Some(d) if !d.as_os_str().is_empty() => d.to_path_buf(),
            _ => PathBuf::from("."),
        };
        let Ok(a) = std::fs::canonicalize(path) else {
            return false;
        };
        ["turns.db", "global.db"]
            .iter()
            .any(|n| std::fs::canonicalize(dir.join(n)).is_ok_and(|b| a == b))
    }

    /// Move the head over exactly the daemon's own append: only when the
    /// store's last seq is `before + 1` and `hash_at(before + 1)` is
    /// `appended`. Anything else (an event slipped in before or after the
    /// daemon's write) is refused and nothing changes, so the store stays
    /// `Ahead` (re-review N2b).
    // Test-author seam stub (re-review N2b): the body is the implementer's.
    pub fn record_own_append(
        &mut self,
        path: &Path,
        store: &Store,
        before: u64,
        appended: &[u8; 32],
    ) -> Result<(), RegistryError> {
        let abs = absolute(path)?;
        let i = self
            .find(&abs)
            .ok_or_else(|| RegistryError::NotRegistered(abs.clone()))?;
        let refuse = |why: String| Err(RegistryError::Store(format!("not the own append: {why}")));
        let e = &self.entries[i];
        if e.count != before {
            return refuse(format!("recorded count {} is not {before}", e.count));
        }
        if store.store_id().map_err(store_err)? != e.store_id {
            return refuse("the store id differs".into());
        }
        if before > 0 {
            let at = store.hash_at(before).map_err(store_err)?;
            if at.map(|h| hex(&h)) != e.head {
                return refuse(format!("the event at {before} is not the recorded head"));
            }
        }
        let last = store.last_seq().map_err(store_err)?;
        if last != before + 1 {
            return refuse(format!("the store has {last} events, not {}", before + 1));
        }
        if store.hash_at(before + 1).map_err(store_err)?.as_ref() != Some(appended) {
            return refuse(format!(
                "the event at {} is not the appended one",
                before + 1
            ));
        }
        let e = &mut self.entries[i];
        e.count = before + 1;
        e.head = Some(hex(appended));
        self.pending[i] = 0;
        Ok(())
    }

    /// Owner action (Q7): take the store's current id and head as recorded.
    pub fn accept(&mut self, path: &Path, store: &Store) -> Result<(), RegistryError> {
        let abs = absolute(path)?;
        let i = self
            .find(&abs)
            .ok_or_else(|| RegistryError::NotRegistered(abs.clone()))?;
        let store_id = store.store_id().map_err(store_err)?;
        let (count, head) = head_of(store)?;
        let e = &mut self.entries[i];
        e.store_id = store_id;
        e.count = count;
        e.head = head;
        self.pending[i] = 0;
        Ok(())
    }

    fn find(&self, abs: &Path) -> Option<usize> {
        self.entries
            .iter()
            .position(|e| absolute(&e.path).is_ok_and(|p| p == abs))
    }
}

fn absolute(p: &Path) -> Result<PathBuf, RegistryError> {
    std::path::absolute(p).map_err(|e| RegistryError::Io(format!("{}: {e}", p.display())))
}

fn store_err(e: crate::store::StoreError) -> RegistryError {
    RegistryError::Store(format!("{e:?}"))
}

/// `(count, head)` of a store as it is now.
fn head_of(store: &Store) -> Result<(u64, Option<String>), RegistryError> {
    let count = store.last_seq().map_err(store_err)?;
    if count == 0 {
        return Ok((0, None));
    }
    let h = store
        .hash_at(count)
        .map_err(store_err)?
        .ok_or_else(|| RegistryError::Store(format!("no event at seq {count}")))?;
    Ok((count, Some(hex(&h))))
}

/// A double-quoted string of the subset. Characters the subset cannot
/// write (control characters) are refused rather than written raw.
fn quote(s: &str) -> Result<String, RegistryError> {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            c if c.is_control() => {
                return Err(RegistryError::Store(format!(
                    "{s:?}: control characters cannot be written to projects.toml"
                )));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    Ok(out)
}

/// A table being read: values and the line of its `[[store]]`.
#[derive(Default)]
struct Partial {
    line: usize,
    path: Option<String>,
    store_id: Option<String>,
    count: Option<u64>,
    head: Option<String>,
    pending: Option<u64>,
}

fn parse(text: &str) -> Result<Vec<(Entry, u64)>, RegistryError> {
    let mut out: Vec<(Entry, u64)> = Vec::new();
    let mut cur: Option<Partial> = None;
    for (i, raw) in text.split('\n').enumerate() {
        let line = i + 1;
        let err = |reason: String| RegistryError::Parse { line, reason };
        let l = raw.strip_suffix('\r').unwrap_or(raw);
        let t = l.trim_matches([' ', '\t']);
        if t.is_empty() {
            continue;
        }
        if t == "[[store]]" {
            if let Some(p) = cur.take() {
                out.push(finish(p, &out)?);
            }
            cur = Some(Partial {
                line,
                ..Partial::default()
            });
            continue;
        }
        if t.starts_with('[') {
            return Err(err(format!("only [[store]] tables are allowed: {t:?}")));
        }
        if t.starts_with('#') {
            return Err(err("comments are not allowed".into()));
        }
        let Some((key, value)) = t.split_once('=') else {
            return Err(err(format!("expected `key = value`: {t:?}")));
        };
        let key = key.trim_matches([' ', '\t']);
        let value = value.trim_matches([' ', '\t']);
        let Some(p) = cur.as_mut() else {
            return Err(err(format!("{key:?} outside a [[store]] table")));
        };
        let dup = || err(format!("{key:?} given twice"));
        match key {
            "path" => {
                let s = string(value).map_err(&err)?;
                // Review M2: a relative path would resolve against whatever
                // directory the reader runs in.
                if !Path::new(&s).is_absolute() {
                    return Err(err(format!("path must be absolute: {s:?}")));
                }
                if p.path.replace(s).is_some() {
                    return Err(dup());
                }
            }
            "pending" => {
                // Re-review N1: one writer, one turn in flight at most.
                let n = integer(value).map_err(&err)?;
                if n > 1 {
                    return Err(err(format!("pending = {n}: at most 1 write is in flight")));
                }
                if p.pending.replace(n).is_some() {
                    return Err(dup());
                }
            }
            "store_id" => {
                if p.store_id.replace(string(value).map_err(&err)?).is_some() {
                    return Err(dup());
                }
            }
            "count" => {
                if p.count.replace(integer(value).map_err(&err)?).is_some() {
                    return Err(dup());
                }
            }
            "head" => {
                let h = string(value).map_err(&err)?;
                if h.len() != 64 || unhex(&h).is_none() {
                    return Err(err("head must be 64 lowercase hex digits".into()));
                }
                if p.head.replace(h).is_some() {
                    return Err(dup());
                }
            }
            other => return Err(err(format!("unknown key {other:?}"))),
        }
    }
    if let Some(p) = cur.take() {
        out.push(finish(p, &out)?);
    }
    Ok(out)
}

fn finish(p: Partial, done: &[(Entry, u64)]) -> Result<(Entry, u64), RegistryError> {
    let err = |reason: String| RegistryError::Parse {
        line: p.line,
        reason,
    };
    let path = p.path.clone().ok_or_else(|| err("missing path".into()))?;
    let store_id = p
        .store_id
        .clone()
        .ok_or_else(|| err("missing store_id".into()))?;
    let count = p.count.ok_or_else(|| err("missing count".into()))?;
    match (count, &p.head) {
        (0, Some(_)) => return Err(err("head given with count = 0".into())),
        (1.., None) => return Err(err("missing head (count > 0)".into())),
        _ => {}
    }
    let path = PathBuf::from(path);
    if done.iter().any(|(e, _)| e.path == path) {
        return Err(err(format!("{} registered twice", path.display())));
    }
    Ok((
        Entry {
            path,
            store_id,
            count,
            head: p.head,
        },
        p.pending.unwrap_or(0),
    ))
}

/// A double-quoted string with `\\` and `\"` as the only escapes, and
/// nothing after the closing quote.
fn string(v: &str) -> Result<String, String> {
    let mut chars = v.chars();
    if chars.next() != Some('"') {
        return Err(format!("expected a double-quoted string: {v:?}"));
    }
    let mut out = String::new();
    loop {
        match chars.next() {
            None => return Err("unterminated string".into()),
            Some('"') => break,
            Some('\\') => match chars.next() {
                Some('\\') => out.push('\\'),
                Some('"') => out.push('"'),
                other => return Err(format!("escape \\{} is not allowed", other.unwrap_or(' '))),
            },
            Some(c) if c.is_control() => return Err("control character in a string".into()),
            Some(c) => out.push(c),
        }
    }
    let rest: String = chars.collect();
    if !rest.is_empty() {
        return Err(format!("unexpected text after the string: {rest:?}"));
    }
    Ok(out)
}

/// A decimal integer: digits only, no sign, no leading zero, fits u64.
fn integer(v: &str) -> Result<u64, String> {
    let ok =
        !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit()) && (v == "0" || !v.starts_with('0'));
    if !ok {
        return Err(format!("expected a decimal integer: {v:?}"));
    }
    v.parse().map_err(|e| format!("{v:?}: {e}"))
}

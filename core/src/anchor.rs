//! The anchor log, read side (specs/D2a R13, R14, R16; design §1.3;
//! decisions 069, 074). Pure: parses the root-owned log text and checks its
//! entries against open stores. The writer side is the helper
//! (`phrone-anchord`); the line it accepts is [`request_line`].

use std::collections::BTreeMap;

use sha2::{Digest, Sha256};

use crate::store::Store;

/// One anchor log line: v1 `<unix-seconds> <store> <seq> <head-hex>`, or
/// v2 `<unix-seconds> <role> <store> <seq> <head-hex>` (specs/D2d R2, R3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub time: u64,
    /// specs/D2d R1: `None` for a v1 line.
    pub role: Option<String>,
    pub store: String,
    pub seq: u64,
    pub head: [u8; 32],
}

/// An entry whose store is open but whose head does not check (R13).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mismatch {
    pub store: String,
    pub seq: u64,
    pub time: u64,
}

/// What [`check`] found. `checked == good + mismatches + missing +
/// unreadable`; entries
/// for stores that are not open are only counted in `other_stores` (R14).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    pub checked: u64,
    pub good: u64,
    /// A different hash at the entry's seq, in log order.
    pub mismatches: Vec<Mismatch>,
    /// No event at the entry's seq (for example a truncated chain); in log
    /// order.
    pub missing: Vec<Mismatch>,
    /// The event at the entry's seq could not be read (a store error, not
    /// evidence of a rewrite; review L1); in log order.
    pub unreadable: Vec<Mismatch>,
    pub other_stores: u64,
    /// The newest entry time among the entries for open stores.
    pub last_anchor_time: Option<u64>,
    /// specs/D2d R5: role -> (store, time) of the last entry with that
    /// role in log order, whether or not its store is open.
    pub newest_by_role: BTreeMap<String, (String, u64)>,
    /// specs/D2d R11: store that is not open -> (role of its newest v2
    /// entry, time of its newest entry).
    pub not_open: BTreeMap<String, (Option<String>, u64)>,
}

/// specs/D2d R5, R8: a role whose newest entry names another store than
/// the open one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Replaced {
    pub role: String,
    pub anchored_store: String,
    pub open_store: String,
    pub anchored_at: u64,
}

/// specs/D2d R5: the replaced roles among `open` (`(role, store)` pairs).
/// A role with no entry is not replaced; v1 entries carry no role.
pub fn replaced(
    newest_by_role: &BTreeMap<String, (String, u64)>,
    open: &[(&str, &str)],
) -> Vec<Replaced> {
    open.iter()
        .filter_map(|(role, store)| {
            let (anchored, at) = newest_by_role.get(*role)?;
            (anchored != store).then(|| Replaced {
                role: role.to_string(),
                anchored_store: anchored.clone(),
                open_store: store.to_string(),
                anchored_at: *at,
            })
        })
        .collect()
}

/// specs/D2d R1: `global`, `turns`, or `p-` and 16 lowercase hex digits.
pub fn is_role(s: &str) -> bool {
    match s {
        "global" | "turns" => true,
        _ => s.strip_prefix("p-").is_some_and(|h| {
            h.len() == 16
                && h.bytes()
                    .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
        }),
    }
}

/// specs/D2d R1: `p-` + the first 8 bytes, lowercase hex, of SHA-256 over
/// the project db path exactly as `projects.toml` holds it.
pub fn role_of_project(path: &str) -> String {
    let d = Sha256::digest(path.as_bytes());
    let hex: String = d[..8].iter().map(|b| format!("{b:02x}")).collect();
    format!("p-{hex}")
}

impl Report {
    /// Add `other`, a report on the entries that follow this one's in the
    /// log (the check runs in slices, R15).
    pub fn merge(&mut self, other: Report) {
        self.checked += other.checked;
        self.good += other.good;
        self.mismatches.extend(other.mismatches);
        self.missing.extend(other.missing);
        self.unreadable.extend(other.unreadable);
        self.other_stores += other.other_stores;
        self.last_anchor_time = match (self.last_anchor_time, other.last_anchor_time) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        };
        // specs/D2d: `other` follows in the log, so its entries are newer.
        self.newest_by_role.extend(other.newest_by_role);
        for (store, (role, time)) in other.not_open {
            let e = self.not_open.entry(store).or_insert((None, time));
            e.1 = time;
            if role.is_some() {
                e.0 = role;
            }
        }
    }
}

/// `st_` + a lowercase UUID in the 8-4-4-4-12 form (R2).
pub fn is_store_id(s: &str) -> bool {
    let Some(u) = s.strip_prefix("st_") else {
        return false;
    };
    let b = u.as_bytes();
    b.len() == 36
        && b.iter().enumerate().all(|(i, &c)| match i {
            8 | 13 | 18 | 23 => c == b'-',
            _ => c.is_ascii_digit() || (b'a'..=b'f').contains(&c),
        })
}

/// A decimal seq, 1..=u64::MAX, digits only (R2).
fn parse_seq(s: &str) -> Option<u64> {
    if s.is_empty() || !s.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    s.parse::<u64>().ok().filter(|&n| n > 0)
}

/// 64 lowercase hex characters (R2).
fn parse_head(s: &str) -> Option<[u8; 32]> {
    let b = s.as_bytes();
    if b.len() != 64 {
        return None;
    }
    let nib = |c: u8| match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        _ => None,
    };
    let mut out = [0u8; 32];
    for (i, o) in out.iter_mut().enumerate() {
        *o = (nib(b[2 * i])? << 4) | nib(b[2 * i + 1])?;
    }
    Some(out)
}

fn parse_line(l: &str) -> Option<Entry> {
    let f: Vec<&str> = l.split(' ').collect();
    // specs/D2d R3: 4 fields (v1) or 5 (v2, with a role).
    let (time, role, store, seq, head) = match f.as_slice() {
        [t, s, q, h] => (*t, None, *s, *q, *h),
        [t, r, s, q, h] if is_role(r) => (*t, Some(r.to_string()), *s, *q, *h),
        _ => return None,
    };
    if time.is_empty() || !time.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let time = time.parse::<u64>().ok()?;
    if !is_store_id(store) {
        return None;
    }
    Some(Entry {
        time,
        role,
        store: store.to_string(),
        seq: parse_seq(seq)?,
        head: parse_head(head)?,
    })
}

/// The entries of the anchor log, and how many lines were malformed (R14).
/// The empty string after a final newline is not a line.
pub fn parse_log(text: &str) -> (Vec<Entry>, u64) {
    let mut entries = Vec::new();
    let mut bad = 0u64;
    if text.is_empty() {
        return (entries, 0);
    }
    let body = text.strip_suffix('\n').unwrap_or(text);
    for l in body.split('\n') {
        match parse_line(l) {
            Some(e) => entries.push(e),
            None => bad += 1,
        }
    }
    (entries, bad)
}

/// Check each entry against the open store it names (R13, R14): good when
/// `hash_at(seq)` equals the entry's head. One `hash_at` per entry.
pub fn check(entries: &[Entry], stores: &[(&str, &Store)]) -> Report {
    let mut r = Report::default();
    for e in entries {
        if let Some(role) = &e.role {
            r.newest_by_role
                .insert(role.clone(), (e.store.clone(), e.time));
        }
        let Some((_, s)) = stores.iter().find(|(id, _)| *id == e.store) else {
            r.other_stores += 1;
            let n = r.not_open.entry(e.store.clone()).or_insert((None, e.time));
            n.1 = e.time;
            if e.role.is_some() {
                n.0 = e.role.clone();
            }
            continue;
        };
        r.checked += 1;
        r.last_anchor_time = Some(r.last_anchor_time.map_or(e.time, |t| t.max(e.time)));
        let m = || Mismatch {
            store: e.store.clone(),
            seq: e.seq,
            time: e.time,
        };
        match s.hash_at(e.seq) {
            Ok(Some(h)) if h == e.head => r.good += 1,
            Ok(Some(_)) => r.mismatches.push(m()),
            Ok(None) => r.missing.push(m()),
            Err(_) => r.unreadable.push(m()),
        }
    }
    r
}

/// specs/D2d R1 with review H2: the role of a project db, from its path
/// with repeated `/`, `.` components and a trailing `/` removed, so another
/// spelling of the same path in projects.toml keeps the role. `..` is kept
/// (it may cross a symlink).
pub fn project_role(path: &std::path::Path) -> String {
    use std::path::Component;
    let mut s = String::new();
    for c in path.components() {
        match c {
            Component::RootDir => s.push('/'),
            Component::CurDir => {}
            Component::Normal(n) => {
                if !s.is_empty() && !s.ends_with('/') {
                    s.push('/');
                }
                s.push_str(&n.to_string_lossy());
            }
            Component::ParentDir => {
                if !s.is_empty() && !s.ends_with('/') {
                    s.push('/');
                }
                s.push_str("..");
            }
            Component::Prefix(p) => s.push_str(&p.as_os_str().to_string_lossy()),
        }
    }
    role_of_project(&s)
}

/// specs/D2d R8, R11: a log time (unix seconds) as RFC 3339 UTC.
pub fn time_rfc3339(unix: u64) -> String {
    crate::store::rfc3339_millis(unix, 0)
}

/// The short head fingerprint (R16, decision 069 §2): the first 8 bytes as
/// four groups of 4 lowercase hex characters, `3f2a-91bc-0d44-e7a1`.
pub fn fingerprint(hash: &[u8; 32]) -> String {
    let hex: String = hash[..8].iter().map(|b| format!("{b:02x}")).collect();
    format!(
        "{}-{}-{}-{}",
        &hex[0..4],
        &hex[4..8],
        &hex[8..12],
        &hex[12..16]
    )
}

/// The request the daemon sends the helper (D2a R1, specs/D2d R2, R4):
/// `anchor v2 <role> <store> <seq> <head-hex>\n`. The helper's
/// `request::parse` accepts exactly this (and v1).
pub fn request_line(role: &str, store_id: &str, seq: u64, head: &[u8; 32]) -> String {
    let hex: String = head.iter().map(|b| format!("{b:02x}")).collect();
    format!("anchor v2 {role} {store_id} {seq} {hex}\n")
}

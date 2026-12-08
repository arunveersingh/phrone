//! Hook install and check for Claude Code settings (specs/D3 R13–R15;
//! decisions 051 §5, 058 §4). Pure edits of a settings value, the hook
//! command string, and the install records in `<home>/hooks.json`.
//!
//! Detection only: a missing or changed hook is reported, never blocked.
#![forbid(unsafe_code)]

use std::fs;
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use crate::adapter;

/// The events of the Claude Code mapping, in install order.
pub const EVENTS_CLAUDE_CODE: [&str; 2] = ["UserPromptSubmit", "Stop"];

/// The hook timeout written by install, in seconds (the shim itself is
/// bounded near 1 s: D2 R7, decision 054).
pub const TIMEOUT_S: u64 = 10;

/// R13: a word needs no quotes when it holds only these characters.
fn plain(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '.' | '_' | '-'))
}

/// R13: a path as one shell word: as is, or in `'...'`; a path holding `'`
/// or a control character (or not UTF-8) is refused.
fn word(p: &Path) -> Result<String, String> {
    let s = p
        .to_str()
        .ok_or_else(|| format!("path is not UTF-8: {}", p.display()))?;
    if s.chars().any(|c| c == '\'' || c.is_control()) {
        return Err(format!("path holds ' or a control character: {s:?}"));
    }
    Ok(if plain(s) {
        s.to_string()
    } else {
        format!("'{s}'")
    })
}

/// R13: `<phrone> hook --host <host>[ --home <home>][ --record-fixtures]`.
pub fn command(
    phrone: &Path,
    host: &str,
    home: Option<&Path>,
    record: bool,
) -> Result<String, String> {
    let mut c = format!("{} hook --host {host}", word(phrone)?);
    if let Some(h) = home {
        c.push_str(" --home ");
        c.push_str(&word(h)?);
    }
    if record {
        c.push_str(" --record-fixtures");
    }
    Ok(c)
}

/// The program of a command and the rest after it.
fn split(command: &str) -> Option<(&str, &str)> {
    if let Some(q) = command.strip_prefix('\'') {
        let end = q.find('\'')?;
        Some((&q[..end], &q[end + 1..]))
    } else {
        let end = command.find(' ').unwrap_or(command.len());
        Some((&command[..end], &command[end..]))
    }
}

/// Design §1.2: the first word of a command, a `'...'` word unquoted.
pub fn program(command: &str) -> Option<PathBuf> {
    match split(command) {
        Some((p, _)) if !p.is_empty() => Some(PathBuf::from(p)),
        _ => None,
    }
}

/// Why a settings value cannot be edited or checked (R13).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    NotObject,
    HooksNotObject,
    EventNotArray(String),
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refusal::NotObject => write!(f, "the settings file is not a JSON object"),
            Refusal::HooksNotObject => write!(f, "\"hooks\" is not an object"),
            Refusal::EventNotArray(e) => write!(f, "\"hooks.{e}\" is not a list"),
        }
    }
}

fn group(command: &str) -> Value {
    json!({"hooks": [{"type": "command", "command": command, "timeout": TIMEOUT_S}]})
}

/// Every command hook string in one event's list of groups.
fn commands_in(groups: &[Value]) -> impl Iterator<Item = &str> {
    groups
        .iter()
        .filter_map(|g| g.get("hooks").and_then(Value::as_array))
        .flatten()
        .filter(|h| h.get("type").and_then(Value::as_str) == Some("command"))
        .filter_map(|h| h.get("command").and_then(Value::as_str))
}

/// The `hooks` object, `None` when absent.
fn hooks_of(settings: &Value) -> Result<Option<&Map<String, Value>>, Refusal> {
    let o = settings.as_object().ok_or(Refusal::NotObject)?;
    match o.get("hooks") {
        None => Ok(None),
        Some(h) => h.as_object().map(Some).ok_or(Refusal::HooksNotObject),
    }
}

/// One event's groups, `None` when absent.
fn groups_of<'a>(
    hooks: Option<&'a Map<String, Value>>,
    event: &str,
) -> Result<Option<&'a Vec<Value>>, Refusal> {
    match hooks.and_then(|h| h.get(event)) {
        None => Ok(None),
        Some(e) => e
            .as_array()
            .map(Some)
            .ok_or_else(|| Refusal::EventNotArray(event.to_string())),
    }
}

/// R14 without file I/O: per event, whether a hook with exactly `command`
/// is there. A matcher on the group is ignored.
pub fn present(
    settings: &Value,
    command: &str,
    events: &[&str],
) -> Result<Vec<(String, bool)>, Refusal> {
    let hooks = hooks_of(settings)?;
    events
        .iter()
        .map(|e| {
            let there = groups_of(hooks, e)?.is_some_and(|g| commands_in(g).any(|c| c == command));
            Ok(((*e).to_string(), there))
        })
        .collect()
}

/// R13: settings with a group holding `command` in every event; `changed`
/// is false when nothing had to be added. A group of ours whose other values
/// the owner changed counts as there.
pub fn ensure(settings: Value, command: &str, events: &[&str]) -> Result<(Value, bool), Refusal> {
    let have = present(&settings, command, events)?;
    let mut settings = settings;
    let mut changed = false;
    let o = settings.as_object_mut().ok_or(Refusal::NotObject)?;
    let hooks = o
        .entry("hooks")
        .or_insert_with(|| Value::Object(Map::new()))
        .as_object_mut()
        .ok_or(Refusal::HooksNotObject)?;
    for (event, there) in have {
        if there {
            continue;
        }
        let list = hooks
            .entry(event.clone())
            .or_insert_with(|| Value::Array(Vec::new()))
            .as_array_mut()
            .ok_or(Refusal::EventNotArray(event))?;
        list.push(group(command));
        changed = true;
    }
    Ok((settings, changed))
}

/// R13 last point: the commands of other phrone hooks for this host
/// (`<program> hook --host <host>` with another program or flags), once each.
pub fn stale(settings: &Value, command: &str, host: &str, events: &[&str]) -> Vec<String> {
    let Ok(hooks) = hooks_of(settings) else {
        return Vec::new();
    };
    let ours = format!(" hook --host {host}");
    let mut out: Vec<String> = Vec::new();
    for e in events {
        let Ok(Some(groups)) = groups_of(hooks, e) else {
            continue;
        };
        for c in commands_in(groups) {
            let Some((_, rest)) = split(c) else { continue };
            let is_ours = rest == ours || rest.starts_with(&format!("{ours} "));
            if is_ours && c != command && !out.iter().any(|x| x == c) {
                out.push(c.to_string());
            }
        }
    }
    out
}

/// What `phrone hooks install` recorded (R13).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstallRecord {
    pub host: String,
    pub settings: PathBuf,
    pub command: String,
}

/// R14 states.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryState {
    Ok,
    Missing,
    Changed,
    Unreadable,
    /// specs/D3d R1: the managed file sets `allowManagedHooksOnly`.
    ManagedOnly,
    /// specs/D3d R1, R2: the effective `disableAllHooks` is true.
    Disabled,
    /// specs/D3d R1: our handler has an `if` field (never runs on these events).
    SkippedIf,
    /// specs/D3d R1, design §4: our handler's `timeout` is below 2 s or not a number.
    TimeoutLow,
}

impl EntryState {
    pub fn as_str(self) -> &'static str {
        match self {
            EntryState::Ok => "ok",
            EntryState::Missing => "missing",
            EntryState::Changed => "changed",
            EntryState::Unreadable => "unreadable",
            EntryState::ManagedOnly => "managed_only",
            EntryState::Disabled => "disabled",
            EntryState::SkippedIf => "skipped_if",
            EntryState::TimeoutLow => "timeout_low",
        }
    }
}

const RECORDS: &str = "hooks.json";

/// Review M1: the most a settings file or `hooks.json` may hold.
pub const MAX_CONFIG: u64 = 4 * 1024 * 1024;

/// Review M1: read a regular file (symlinks followed) without ever blocking:
/// opened non-blocking (a FIFO with no writer opens at once), the opened
/// handle must be a regular file (not a FIFO or device), and at most
/// `MAX_CONFIG` bytes are read (more is an error).
pub fn read_config(p: &Path) -> io::Result<Vec<u8>> {
    let f = fs::OpenOptions::new()
        .read(true)
        .custom_flags(nix::libc::O_NONBLOCK)
        .open(p)?;
    if !f.metadata()?.is_file() {
        return Err(io::Error::other(format!(
            "{} is not a regular file",
            p.display()
        )));
    }
    let mut buf = Vec::new();
    f.take(MAX_CONFIG + 1).read_to_end(&mut buf)?;
    if buf.len() as u64 > MAX_CONFIG {
        return Err(io::Error::other(format!(
            "{} is larger than {MAX_CONFIG} bytes",
            p.display()
        )));
    }
    Ok(buf)
}

fn parse_records(bytes: &[u8]) -> Result<Vec<InstallRecord>, String> {
    let v: Value = serde_json::from_slice(bytes).map_err(|e| format!("not JSON: {e}"))?;
    if v.get("v").and_then(Value::as_u64) != Some(1) {
        return Err("\"v\" is not 1".into());
    }
    let list = v
        .get("records")
        .and_then(Value::as_array)
        .ok_or("\"records\" is not a list")?;
    list.iter()
        .map(|r| {
            let s = |k: &str| {
                r.get(k)
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .ok_or_else(|| format!("a record has no string {k:?}"))
            };
            Ok(InstallRecord {
                host: s("host")?,
                settings: PathBuf::from(s("settings")?),
                command: s("command")?,
            })
        })
        .collect()
}

/// The install records; no `hooks.json` → none. A damaged file is an error.
pub fn read_records(home: &Path) -> Result<Vec<InstallRecord>, String> {
    match read_config(&home.join(RECORDS)) {
        Ok(b) => parse_records(&b),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(format!("cannot read {RECORDS}: {e}")),
    }
}

/// Write `bytes` to `path` through a temporary name in the same folder,
/// with `mode`, then rename.
pub fn write_atomic(path: &Path, bytes: &[u8], mode: u32) -> io::Result<()> {
    let dir = path.parent().unwrap_or(Path::new("."));
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let tmp = dir.join(format!(".tmp-{name}-{}", crate::spool::now_nanos()));
    let res = (|| {
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(mode)
            .open(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        fs::rename(&tmp, path)
    })();
    if res.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    res
}

/// R13: add or replace the record of the same host and settings path. A
/// damaged `hooks.json` is never overwritten (design §6).
pub fn write_record(home: &Path, r: InstallRecord) -> io::Result<()> {
    let mut all = read_records(home).map_err(io::Error::other)?;
    all.retain(|x| !(x.host == r.host && x.settings == r.settings));
    all.push(r);
    let records: Vec<Value> = all
        .iter()
        .map(|x| {
            json!({
                "host": x.host,
                "settings": x.settings.to_string_lossy(),
                "command": x.command,
            })
        })
        .collect();
    let body = serde_json::to_vec_pretty(&json!({"v": 1, "records": records}))
        .map_err(io::Error::other)?;
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(home)?;
    write_atomic(&home.join(RECORDS), &body, 0o600)
}

/// The SHA-256 of the regular file at `p` (following links); anything else
/// is `None`.
pub fn file_sha256(p: &Path) -> Option<[u8; 32]> {
    // Opened non-blocking and checked on the handle (review M1): a FIFO or
    // device swapped in is refused, never waited on.
    let mut f = fs::OpenOptions::new()
        .read(true)
        .custom_flags(nix::libc::O_NONBLOCK)
        .open(p)
        .ok()?;
    if !f.metadata().ok()?.is_file() {
        return None;
    }
    let mut h = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        match f.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => h.update(&buf[..n]),
            Err(_) => return None,
        }
    }
    Some(h.finalize().into())
}

/// The events a host's hooks are installed for: its built-in mapping's.
fn events_of(host: &str) -> Option<Vec<String>> {
    adapter::builtin(host).map(|m| m.events.keys().cloned().collect())
}

/// specs/D3d design §4: a `timeout` (seconds) below this cannot be trusted
/// to let the shim finish (1 s stdin bound, decision 054, plus start-up).
pub const MIN_TIMEOUT_S: f64 = 2.0;

/// specs/D3d design §1: the first `type: command` handler in
/// `hooks.<event>[*].hooks[*]` whose `command` equals `command` (a matcher
/// ignored; review L1).
pub fn handler<'a>(settings: &'a Value, command: &str, event: &str) -> Option<&'a Value> {
    settings
        .get("hooks")?
        .get(event)?
        .as_array()?
        .iter()
        .filter_map(|g| g.get("hooks").and_then(Value::as_array))
        .flatten()
        // Review L1: our handler is the `type: command` one, as `present` counts it.
        .filter(|h| h.get("type").and_then(Value::as_str) == Some("command"))
        .find(|h| h.get("command").and_then(Value::as_str) == Some(command))
}

/// specs/D3d R1: `SkippedIf` when the handler has `if`; `TimeoutLow` when
/// `timeout` is present and is not a number of at least `MIN_TIMEOUT_S`.
pub fn handler_state(handler: &Value) -> Option<EntryState> {
    if handler.get("if").is_some() {
        return Some(EntryState::SkippedIf);
    }
    match handler.get("timeout") {
        None => None,
        Some(t) => match t.as_f64() {
            Some(x) if x >= MIN_TIMEOUT_S => None,
            _ => Some(EntryState::TimeoutLow),
        },
    }
}

/// specs/D3d R2: `Some(b)` only for a boolean `disableAllHooks`.
pub fn disable_flag(settings: &Value) -> Option<bool> {
    settings.get("disableAllHooks").and_then(Value::as_bool)
}

/// specs/D3d R7: the documented managed settings file of this OS.
pub fn managed_path() -> Option<PathBuf> {
    if cfg!(target_os = "macos") {
        Some(PathBuf::from(
            "/Library/Application Support/ClaudeCode/managed-settings.json",
        ))
    } else if cfg!(target_os = "linux") {
        Some(PathBuf::from("/etc/claude-code/managed-settings.json"))
    } else {
        None
    }
}

/// A settings file as a JSON object, read without blocking; `None` when it
/// cannot be read or is not an object (that level is skipped, design §5).
fn settings_object(p: &Path) -> Option<Value> {
    let v: Value = serde_json::from_slice(&read_config(p).ok()?).ok()?;
    v.is_object().then_some(v)
}

/// specs/D3d review M1: why an existing managed settings file cannot be
/// used (not a regular file, over `MAX_CONFIG`, not a JSON object); `None`
/// when there is no path, no file, or a readable object. Never blocks.
pub fn managed_problem(path: Option<&Path>) -> Option<String> {
    let p = path?;
    match std::fs::symlink_metadata(p) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return None,
        Err(e) => return Some(format!("{}: {e}", p.display())),
        Ok(_) => {}
    }
    let bytes = match read_config(p) {
        Ok(b) => b,
        Err(e) => return Some(format!("{}: {e}", p.display())),
    };
    match serde_json::from_slice::<Value>(&bytes) {
        Ok(v) if v.is_object() => None,
        Ok(_) => Some(format!("{}: not a JSON object", p.display())),
        Err(e) => Some(format!("{}: not valid JSON: {e}", p.display())),
    }
}

/// The user-level record's state after D3's own checks passed (design §2):
/// managed-only, then the effective flag, then the handler itself.
fn later_state(
    managed: Option<&Value>,
    levels: &[Option<Value>],
    user: &Value,
    command: &str,
    event: &str,
) -> EntryState {
    if managed
        .and_then(|m| m.get("allowManagedHooksOnly"))
        .and_then(Value::as_bool)
        == Some(true)
    {
        return EntryState::ManagedOnly;
    }
    let flag = managed
        .and_then(disable_flag)
        .or_else(|| levels.iter().flatten().find_map(disable_flag))
        .or_else(|| disable_flag(user));
    if flag == Some(true) {
        return EntryState::Disabled;
    }
    handler(user, command, event)
        .and_then(handler_state)
        .unwrap_or(EntryState::Ok)
}

/// R14 / R15 with no projects and the real managed file (D3 callers).
pub fn check_all(
    home: &Path,
    expected: Option<[u8; 32]>,
) -> Vec<(InstallRecord, String, EntryState, Option<PathBuf>)> {
    check_all_with(home, expected, managed_path().as_deref(), &[])
}

/// R14 / R15 and specs/D3d R1–R2: every record, one state per event, plus
/// one entry per project whose state differs from the record line. A damaged
/// `hooks.json` is one `Unreadable` entry with host `*`. With no expected
/// shim, every present command is `Changed`.
pub fn check_all_with(
    home: &Path,
    expected: Option<[u8; 32]>,
    managed: Option<&Path>,
    projects: &[PathBuf],
) -> Vec<(InstallRecord, String, EntryState, Option<PathBuf>)> {
    let records = match read_records(home) {
        Ok(r) => r,
        Err(_) => {
            let r = InstallRecord {
                host: "*".into(),
                settings: home.join(RECORDS),
                command: String::new(),
            };
            return vec![(r, "*".into(), EntryState::Unreadable, None)];
        }
    };
    let managed: Option<Value> = managed.and_then(settings_object);
    // Per project: local first, then shared (higher level first, R2).
    let project_levels: Vec<(PathBuf, [Option<Value>; 2])> = projects
        .iter()
        .map(|p| {
            let c = p.join(".claude");
            (
                p.clone(),
                [
                    settings_object(&c.join("settings.local.json")),
                    settings_object(&c.join("settings.json")),
                ],
            )
        })
        .collect();
    let mut out = Vec::new();
    for r in records {
        let Some(events) = events_of(&r.host) else {
            out.push((r, "*".into(), EntryState::Unreadable, None));
            continue;
        };
        let evs: Vec<&str> = events.iter().map(String::as_str).collect();
        let settings: Option<Value> = read_config(&r.settings)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok());
        let found = settings.as_ref().map(|s| present(s, &r.command, &evs));
        // Review L8: hashed at most once per record, only when needed.
        let mut genuine_once: Option<bool> = None;
        let mut genuine = || {
            *genuine_once.get_or_insert_with(|| {
                let h = program(&r.command).and_then(|p| file_sha256(&p));
                matches!((h, expected), (Some(h), Some(want)) if h == want)
            })
        };
        match (found, settings.as_ref()) {
            (Some(Ok(list)), Some(user)) => {
                for (e, there) in list {
                    if !there {
                        out.push((r.clone(), e, EntryState::Missing, None));
                        continue;
                    }
                    if !genuine() {
                        out.push((r.clone(), e, EntryState::Changed, None));
                        continue;
                    }
                    let line = later_state(managed.as_ref(), &[], user, &r.command, &e);
                    out.push((r.clone(), e.clone(), line, None));
                    if line == EntryState::ManagedOnly {
                        continue;
                    }
                    for (p, levels) in &project_levels {
                        let st = later_state(managed.as_ref(), levels, user, &r.command, &e);
                        if st != line {
                            out.push((r.clone(), e.clone(), st, Some(p.clone())));
                        }
                    }
                }
            }
            _ => {
                for e in evs {
                    out.push((r.clone(), e.to_string(), EntryState::Unreadable, None));
                }
            }
        }
    }
    out
}

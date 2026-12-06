//! Host mapping files (specs/D3 R1–R4, R7–R9; decisions 033 §4–§5, 049, 058).
//!
//! A mapping says how a host's hook payload (JSON on stdin) becomes a turn:
//! which field names the event, which events are the owner's words or the
//! agent's reply, and where the text, session and project are. A new host is
//! a new mapping file in `adapters/`, never new code here.
#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::sync::OnceLock;

use serde_json::{Map, Value};

use crate::turnlog::Role;

/// One place a value may come from (R1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// A JSON pointer (RFC 6901) into the payload.
    Pointer(String),
    /// An environment variable of the hook process.
    Env(String),
}

/// One event of a mapping: whose words it carries and where the text is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventMap {
    pub role: Role,
    pub text: Vec<Source>,
}

/// A parsed, valid mapping (R1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mapping {
    pub host: String,
    /// JSON pointer to the field naming the event.
    pub event: String,
    pub session: Vec<Source>,
    pub project: Vec<Source>,
    pub events: BTreeMap<String, EventMap>,
}

/// Whether a host's sessions carry the agent's reply (R4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptureMode {
    Full,
    OwnerOnly,
    Unknown,
}

impl CaptureMode {
    pub fn as_str(self) -> &'static str {
        match self {
            CaptureMode::Full => "full",
            CaptureMode::OwnerOnly => "owner_only",
            CaptureMode::Unknown => "unknown",
        }
    }
}

const KEYS: [&str; 6] = ["v", "host", "event", "session", "project", "events"];
const EVENT_KEYS: [&str; 2] = ["role", "text"];

/// A JSON pointer this module accepts: starts with `/`, and every `~` is
/// followed by `0` or `1` (RFC 6901). The empty pointer (the whole payload)
/// is refused.
fn is_pointer(p: &str) -> bool {
    if !p.starts_with('/') {
        return false;
    }
    let b = p.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'~' {
            match b.get(i + 1) {
                Some(b'0') | Some(b'1') => i += 2,
                _ => return false,
            }
        } else {
            i += 1;
        }
    }
    true
}

fn parse_source(v: &Value) -> Result<Source, String> {
    let Some(s) = v.as_str() else {
        return Err(format!("pointer:{v}"));
    };
    if let Some(name) = s.strip_prefix("env:") {
        if name.is_empty() {
            return Err(format!("pointer:{s}"));
        }
        return Ok(Source::Env(name.to_string()));
    }
    if is_pointer(s) {
        Ok(Source::Pointer(s.to_string()))
    } else {
        Err(format!("pointer:{s}"))
    }
}

fn parse_sources(o: &Map<String, Value>, key: &str) -> Result<Vec<Source>, String> {
    let list = o
        .get(key)
        .ok_or_else(|| format!("missing:{key}"))?
        .as_array()
        .ok_or_else(|| format!("not-a-list:{key}"))?;
    if list.is_empty() {
        return Err(format!("empty:{key}"));
    }
    list.iter().map(parse_source).collect()
}

fn check_keys(o: &Map<String, Value>, allowed: &[&str]) -> Result<(), String> {
    match o.keys().find(|k| !allowed.contains(&k.as_str())) {
        Some(k) => Err(format!("unknown-key:{k}")),
        None => Ok(()),
    }
}

impl Mapping {
    /// R1: strict parse. Err names the first broken rule.
    pub fn parse(json: &str) -> Result<Mapping, String> {
        let v: Value = serde_json::from_str(json).map_err(|_| "not-json".to_string())?;
        let o = v.as_object().ok_or("not-an-object")?;
        check_keys(o, &KEYS)?;
        if o.get("v").and_then(Value::as_u64) != Some(1) {
            return Err("v: must be 1".into());
        }
        let host = o
            .get("host")
            .and_then(Value::as_str)
            .ok_or("host: missing or not a string")?;
        if host.is_empty() {
            return Err("host-empty".into());
        }
        if host.contains(':') {
            return Err("host-colon".into());
        }
        let event = o
            .get("event")
            .and_then(Value::as_str)
            .ok_or("event: missing or not a string")?;
        if !is_pointer(event) {
            return Err(format!("pointer:{event}"));
        }
        let session = parse_sources(o, "session")?;
        let project = parse_sources(o, "project")?;
        let evs = o
            .get("events")
            .ok_or("missing:events")?
            .as_object()
            .ok_or("events: not an object")?;
        let mut events = BTreeMap::new();
        let (mut owner, mut agent) = (false, false);
        for (name, e) in evs {
            let eo = e
                .as_object()
                .ok_or_else(|| format!("event-not-object:{name}"))?;
            check_keys(eo, &EVENT_KEYS)?;
            let role = eo
                .get("role")
                .and_then(Value::as_str)
                .and_then(Role::parse)
                .ok_or_else(|| format!("role:{name}"))?;
            let seen = match role {
                Role::Owner => &mut owner,
                Role::Agent => &mut agent,
            };
            if *seen {
                return Err(format!("two-{}-events", role.as_str()));
            }
            *seen = true;
            let text = parse_sources(eo, "text")?;
            events.insert(name.clone(), EventMap { role, text });
        }
        Ok(Mapping {
            host: host.to_string(),
            event: event.to_string(),
            session,
            project,
            events,
        })
    }

    /// Every `env:` name of the mapping, once each, in the order they appear
    /// (session, project, then each event's text). R11 records exactly these.
    pub fn env_names(&self) -> Vec<&str> {
        let mut out: Vec<&str> = Vec::new();
        let lists = [&self.session, &self.project]
            .into_iter()
            .chain(self.events.values().map(|e| &e.text));
        for list in lists {
            for s in list {
                if let Source::Env(n) = s
                    && !out.contains(&n.as_str())
                {
                    out.push(n);
                }
            }
        }
        out
    }

    /// R4: no agent event → `OwnerOnly`, else `Full`.
    pub fn capture_mode(&self) -> CaptureMode {
        if self.events.values().any(|e| e.role == Role::Agent) {
            CaptureMode::Full
        } else {
            CaptureMode::OwnerOnly
        }
    }
}

/// A payload read into a turn (R5).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mapped {
    pub role: Role,
    pub text: String,
    pub session_id: String,
    pub project: String,
}

/// Why a payload gave no turn (R7, R8).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unread {
    NotJson,
    NoEvent,
    /// The event's name is kept for the caller, never put in the reason.
    UnknownEvent(String),
    NoSession,
    NoProject,
    NoText,
    NoReply,
}

impl Unread {
    /// The loss reason (R7, R8).
    pub fn reason(&self) -> String {
        match self {
            Unread::NotJson => "unmapped:not-json",
            Unread::NoEvent => "unmapped:no-event",
            Unread::UnknownEvent(_) => "unmapped:unknown-event",
            Unread::NoSession => "unmapped:no-session",
            Unread::NoProject => "unmapped:no-project",
            Unread::NoText => "unmapped:no-text",
            Unread::NoReply => "no-reply",
        }
        .to_string()
    }
}

/// What was resolved before a payload failed, for the loss mark (R7).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Partial {
    pub session_id: Option<String>,
    pub project: Option<String>,
    /// The event's role once the event is known (the loss mark's role).
    pub role: Option<Role>,
}

/// R2: the first source giving a non-empty string.
fn resolve(
    list: &[Source],
    payload: &Value,
    env: &dyn Fn(&str) -> Option<String>,
) -> Option<String> {
    list.iter().find_map(|s| {
        let v = match s {
            Source::Pointer(p) => payload
                .pointer(p)
                .and_then(Value::as_str)
                .map(str::to_string),
            Source::Env(n) => env(n),
        };
        v.filter(|x| !x.is_empty())
    })
}

/// R2, R5, R7–R9: read a payload with a mapping. Checks run in order:
/// UTF-8 and JSON object → event → known event → session → project → text.
pub fn read(
    m: &Mapping,
    payload: &[u8],
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<Mapped, (Unread, Partial)> {
    let mut partial = Partial::default();
    let fail = |u: Unread, p: &Partial| Err((u, p.clone()));
    let Ok(text) = std::str::from_utf8(payload) else {
        return fail(Unread::NotJson, &partial);
    };
    let v: Value = match serde_json::from_str(text) {
        Ok(v @ Value::Object(_)) => v,
        _ => return fail(Unread::NotJson, &partial),
    };
    let Some(event) = v.pointer(&m.event).and_then(Value::as_str) else {
        return fail(Unread::NoEvent, &partial);
    };
    let Some(ev) = m.events.get(event) else {
        return fail(Unread::UnknownEvent(event.to_string()), &partial);
    };
    partial.role = Some(ev.role);
    let Some(session_id) = resolve(&m.session, &v, env) else {
        return fail(Unread::NoSession, &partial);
    };
    partial.session_id = Some(session_id.clone());
    let Some(project) = resolve(&m.project, &v, env) else {
        return fail(Unread::NoProject, &partial);
    };
    partial.project = Some(project.clone());
    let Some(text) = resolve(&ev.text, &v, env) else {
        let u = match ev.role {
            Role::Owner => Unread::NoText,
            Role::Agent => Unread::NoReply,
        };
        return fail(u, &partial);
    };
    Ok(Mapped {
        role: ev.role,
        text,
        session_id,
        project,
    })
}

/// The mapping files compiled in (R1: each must parse; a test checks it).
const BUILTIN: &[&str] = &[include_str!("../../adapters/claude-code.json")];

/// R18: a host with one owner event and no agent event, for tests only.
#[cfg(feature = "testing")]
const TEST_OWNER_ONLY: &str = r#"{
  "v": 1,
  "host": "test-owner-only",
  "event": "/event",
  "session": ["/session_id"],
  "project": ["/project"],
  "events": { "Prompt": { "role": "owner", "text": ["/prompt"] } }
}"#;

/// Every built-in mapping, parsed once, with whether it ships (a file in
/// `adapters/`) or is test-only.
fn builtins() -> &'static [(Mapping, bool)] {
    static ALL: OnceLock<Vec<(Mapping, bool)>> = OnceLock::new();
    ALL.get_or_init(|| {
        #[allow(unused_mut)]
        let mut files: Vec<(&str, bool)> = BUILTIN.iter().map(|f| (*f, true)).collect();
        #[cfg(feature = "testing")]
        files.push((TEST_OWNER_ONLY, false));
        // A built-in that does not parse is left out; the R1 test fails on it.
        files
            .into_iter()
            .filter_map(|(f, ships)| Mapping::parse(f).ok().map(|m| (m, ships)))
            .collect()
    })
}

/// The built-in mapping of `host`, parsed once (test-only ones included
/// when built with the `testing` feature).
pub fn builtin(host: &str) -> Option<&'static Mapping> {
    builtins()
        .iter()
        .find(|(m, _)| m.host == host)
        .map(|(m, _)| m)
}

/// The mapping of `host` among the files in `adapters/` only: never a
/// test-only mapping, whatever features the build has. `phrone hook` uses
/// this, so a test build cannot map a real hook to a test host.
pub fn shipped(host: &str) -> Option<&'static Mapping> {
    builtins()
        .iter()
        .find(|(m, ships)| *ships && m.host == host)
        .map(|(m, _)| m)
}

/// R4: the capture mode of a host: its built-in mapping's, else `Unknown`.
pub fn capture_mode_of(host: &str) -> CaptureMode {
    builtin(host).map_or(CaptureMode::Unknown, Mapping::capture_mode)
}

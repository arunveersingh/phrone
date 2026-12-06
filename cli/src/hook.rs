//! `phrone hook --host <h> [--home <dir>] [--record-fixtures]` (specs/D3
//! R5–R9, design §2): a host's payload, read with its built-in mapping, then
//! D2's path unchanged (`capture`, `lost_before_text`).

use std::io;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;

use phrone_core::adapter::{self, Mapping};
use phrone_core::spool::MAX_BODY;
use phrone_core::turnlog::Role;

use crate::{Outcome, TurnArgs, capture, find_home, lost_before_text};

/// R9b: the most `phrone hook` reads of a payload.
pub const MAX_PAYLOAD: usize = 2 * MAX_BODY;

pub const HOOK_USAGE: &str = "phrone hook --host <h> [--home <dir>] [--record-fixtures]";

pub struct HookArgs {
    pub host: String,
    pub home: PathBuf,
    pub record: bool,
}

/// R5, R6: args after `hook`. Err: usage.
pub fn parse_hook_args(
    args: &[String],
    phrone_home: Option<&str>,
    home: Option<&str>,
) -> Result<HookArgs, String> {
    let mut host: Option<String> = None;
    let mut home_flag: Option<String> = None;
    let mut record = false;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let slot = match a.as_str() {
            "--record-fixtures" => {
                if record {
                    return Err("--record-fixtures given twice".into());
                }
                record = true;
                continue;
            }
            "--host" => &mut host,
            "--home" => &mut home_flag,
            other if other.starts_with("--") => return Err(format!("unknown flag {other:?}")),
            other => return Err(format!("unexpected word {other:?}")),
        };
        if slot.is_some() {
            return Err(format!("{a} given twice"));
        }
        let v = it.next().ok_or_else(|| format!("{a} needs a value"))?;
        *slot = Some(v.clone());
    }
    let host = host.ok_or("--host is required")?;
    let home = find_home(home_flag, phrone_home, home)?;
    Ok(HookArgs { host, home, record })
}

/// The turn's arguments for D2's path.
pub fn turn_args(a: &HookArgs, m: &Mapping, role: Role, session: &str, project: &str) -> TurnArgs {
    TurnArgs {
        role,
        host: m.host.clone(),
        session_id: session.to_string(),
        project: project.to_string(),
        home: a.home.clone(),
    }
}

/// R5, R7, R8: map the payload and hand the turn to D2's `capture`; a
/// payload the mapping cannot read is lost with its reason and a mark
/// holding no payload text.
pub fn hook_turn(
    a: &HookArgs,
    m: &Mapping,
    payload: &[u8],
    env: &dyn Fn(&str) -> Option<String>,
    connect: Option<&mut dyn FnMut() -> io::Result<UnixStream>>,
) -> Outcome {
    // R9b: the payload may exceed the text's bound by the JSON escaping and
    // the host's other fields; the text itself is bounded by D2 R4.
    if payload.len() > MAX_PAYLOAD {
        return lost_before_text(&turn_args(a, m, Role::Owner, "", ""), "too-large");
    }
    match adapter::read(m, payload, env) {
        Ok(t) => {
            let args = turn_args(a, m, t.role, &t.session_id, &t.project);
            capture(&args, t.text.as_bytes(), connect)
        }
        Err((u, p)) => {
            let args = turn_args(
                a,
                m,
                p.role.unwrap_or(Role::Owner),
                p.session_id.as_deref().unwrap_or(""),
                p.project.as_deref().unwrap_or(""),
            );
            lost_before_text(&args, &u.reason())
        }
    }
}

/// `hook_turn` with the real socket `<home>/run/phrone.sock`.
pub fn hook_turn_default(
    a: &HookArgs,
    m: &Mapping,
    payload: &[u8],
    env: &dyn Fn(&str) -> Option<String>,
) -> Outcome {
    let sock = a.home.join("run").join("phrone.sock");
    let mut connect = || UnixStream::connect(&sock);
    hook_turn(a, m, payload, env, Some(&mut connect))
}

//! `phrone extract [--host <h>] [--session <id>] [--mode none|local]
//! [--model <name>] [--port <p>] [--home <dir>]` (specs/E1a R15, E1b R2;
//! decisions 061 §1, 071 §5, §6): ask the daemon to run the rules, and in
//! mode local a local model, over the stored turns. The CLI opens no
//! store; it speaks HTTP over the daemon's Unix socket only, with one
//! deadline for the whole call.

use std::io::Write;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::{Duration, Instant};

use phrone_core::provider::Mode;
use serde_json::{Value, json};

use crate::fixtures::Report;

/// E1a R15: in mode none the whole call must end within this.
pub const DEADLINE: Duration = Duration::from_secs(30);

/// specs/E1b R2 (decision 071 §6): in mode local the CLI waits this long.
pub const LOCAL_DEADLINE: Duration = Duration::from_secs(15 * 60);

/// specs/E1b R2: the deadline of a run in `mode`.
pub fn deadline(mode: Mode) -> Duration {
    match mode {
        Mode::None => DEADLINE,
        Mode::Local => LOCAL_DEADLINE,
    }
}

/// specs/E1b R2 with R1: the body of `POST /v0/extract`. Mode none sends
/// E1a's body (no `mode`, `model` or `port`); mode local sends `mode` and
/// the `model` and `port` given.
pub fn request_body(
    host: Option<&str>,
    session: Option<&str>,
    mode: Mode,
    model: Option<&str>,
    port: Option<u16>,
) -> Value {
    let mut body = serde_json::Map::new();
    if let Some(h) = host {
        body.insert("host".into(), json!(h));
    }
    if let Some(s) = session {
        body.insert("session_id".into(), json!(s));
    }
    if mode == Mode::Local {
        body.insert("mode".into(), json!("local"));
        if let Some(m) = model {
            body.insert("model".into(), json!(m));
        }
        if let Some(p) = port {
            body.insert("port".into(), json!(p));
        }
    }
    Value::Object(body)
}

/// Run one extraction through `<home>/run/phrone.sock`.
pub fn run(
    home: &Path,
    host: Option<&str>,
    session: Option<&str>,
    mode: Mode,
    model: Option<&str>,
    port: Option<u16>,
) -> Report {
    let body = request_body(host, session, mode, model, port).to_string();
    match call(
        &home.join("run").join("phrone.sock"),
        body.as_bytes(),
        deadline(mode),
    ) {
        Ok(v) => {
            let n = |k: &str| v[k].as_u64().unwrap_or(0);
            let mut line = format!(
                "extract: {} sessions, {} approved, {} assistant-only, {} already, {} waiting",
                n("sessions"),
                n("approved"),
                n("assistant_only"),
                n("already"),
                n("waiting"),
            );
            if mode == Mode::Local {
                line.push_str(&format!(
                    "; model: {} candidates, {} dropped, {} left to the rules, {} failed, {} not reached",
                    n("model_candidates"),
                    n("model_dropped"),
                    n("left_to_rules"),
                    n("model_failed"),
                    n("not_reached"),
                ));
            }
            Report {
                code: 0,
                out: vec![line],
                err: Vec::new(),
            }
        }
        Err(why) => Report {
            code: 1,
            out: Vec::new(),
            err: vec![format!("phrone: extract: {why}")],
        },
    }
}

/// One `POST /v0/extract`; the answer's JSON on 200, else the reason.
fn call(sock: &Path, body: &[u8], within: Duration) -> Result<Value, String> {
    let s = UnixStream::connect(sock)
        .map_err(|e| format!("the daemon is not reachable at {}: {e}", sock.display()))?;
    call_on(s, body, Instant::now() + within)
}

/// specs/V1c R1-R4: the request and the answer over a connected stream,
/// the whole exchange ending by `until`: each read and write waits at most
/// the time left.
pub fn call_on(s: UnixStream, body: &[u8], until: Instant) -> Result<Value, String> {
    let mut d = crate::Deadlined::new(s, until);
    let r = exchange(&mut d, body);
    d.name_timeout(r)
}

fn exchange(s: &mut crate::Deadlined, body: &[u8]) -> Result<Value, String> {
    let head = format!(
        "POST /v0/extract HTTP/1.1\r\nHost: phroned\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    s.write_all(head.as_bytes())
        .and_then(|()| s.write_all(body))
        .and_then(|()| s.flush())
        .map_err(|e| format!("send: {e}"))?;
    let (status, ptype, answer) = crate::read_full_answer(s)?;
    if status != 200 {
        return Err(format!(
            "refused: {status} {}",
            ptype.unwrap_or_else(|| "no problem type".into())
        ));
    }
    serde_json::from_slice(&answer).map_err(|_| "the answer is not JSON".into())
}

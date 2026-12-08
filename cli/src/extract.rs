//! `phrone extract [--host <h>] [--session <id>] [--home <dir>]` (specs/E1a
//! R15; decision 061 §1): ask the daemon to run the rules over the stored
//! turns. The CLI opens no store; it speaks HTTP over the daemon's Unix
//! socket only, with one 30 s deadline.

use std::io::Write;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

use serde_json::{Value, json};

use crate::fixtures::Report;

/// R15: the whole call must end within this.
pub const DEADLINE: Duration = Duration::from_secs(30);

/// Run one extraction through `<home>/run/phrone.sock`.
pub fn run(home: &Path, host: Option<&str>, session: Option<&str>) -> Report {
    let mut body = serde_json::Map::new();
    if let Some(h) = host {
        body.insert("host".into(), json!(h));
    }
    if let Some(s) = session {
        body.insert("session_id".into(), json!(s));
    }
    let body = Value::Object(body).to_string();
    match call(&home.join("run").join("phrone.sock"), body.as_bytes()) {
        Ok(v) => {
            let n = |k: &str| v[k].as_u64().unwrap_or(0);
            Report {
                code: 0,
                out: vec![format!(
                    "extract: {} sessions, {} approved, {} assistant-only, {} already, {} waiting",
                    n("sessions"),
                    n("approved"),
                    n("assistant_only"),
                    n("already"),
                    n("waiting"),
                )],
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
fn call(sock: &Path, body: &[u8]) -> Result<Value, String> {
    let mut s = UnixStream::connect(sock)
        .map_err(|e| format!("the daemon is not reachable at {}: {e}", sock.display()))?;
    for set in [UnixStream::set_read_timeout, UnixStream::set_write_timeout] {
        set(&s, Some(DEADLINE)).map_err(|e| format!("socket: {e}"))?;
    }
    let head = format!(
        "POST /v0/extract HTTP/1.1\r\nHost: phroned\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    s.write_all(head.as_bytes())
        .and_then(|()| s.write_all(body))
        .and_then(|()| s.flush())
        .map_err(|e| format!("send: {e}"))?;
    let (status, ptype, answer) = crate::read_full_answer(&mut s)?;
    if status != 200 {
        return Err(format!(
            "refused: {status} {}",
            ptype.unwrap_or_else(|| "no problem type".into())
        ));
    }
    serde_json::from_slice(&answer).map_err(|_| "the answer is not JSON".into())
}

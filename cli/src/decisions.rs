//! `phrone decisions` (specs/V1 R8, R9; decision 067): a read-only list of
//! extracted decisions over `GET /v0/decisions` on the daemon's Unix socket.

use std::io::Write;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use phrone_core::extract::utc_millis;
use serde_json::Value;

use crate::fixtures::Report;

/// R8: the whole call must end within this (as `phrone extract`).
pub const DEADLINE: Duration = Duration::from_secs(30);

/// The largest answer read. 1000 decisions (R3's top `limit`) of the
/// largest size extraction writes (6,600 characters each, every one a
/// control JSON writes as `\u00XX`) are about 40 MB (review M1).
pub const MAX_ANSWER: usize = 64 * 1024 * 1024;

/// The CLI's filters, already checked (R8).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Args {
    pub all: bool,
    /// `--since`, as typed.
    pub since: Option<String>,
    /// `--project`, as typed (`global` passes through).
    pub project: Option<String>,
    pub host: Option<String>,
    pub limit: Option<u64>,
    pub json: bool,
}

/// R8: `--since` (`<n>d`, `<n>h` or RFC 3339 UTC) to the `from` value,
/// counted back from `now`.
pub fn since_to_from(since: &str, now: SystemTime) -> Result<String, String> {
    if utc_millis(since).is_some() {
        return Ok(since.to_string());
    }
    let bad = || format!("--since {since:?}: use <n>d, <n>h or YYYY-MM-DDTHH:MM:SSZ");
    let (digits, unit_ms, max) = match since.as_bytes().last() {
        Some(b'd') => (&since[..since.len() - 1], 86_400_000i64, 3650),
        Some(b'h') => (&since[..since.len() - 1], 3_600_000i64, 87_600),
        _ => return Err(bad()),
    };
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err(bad());
    }
    let n: i64 = digits.parse().map_err(|_| bad())?;
    if !(1..=max).contains(&n) {
        return Err(bad());
    }
    let now_ms = now
        .duration_since(UNIX_EPOCH)
        .map_err(|_| "the clock is before 1970".to_string())?
        .as_millis();
    let now_ms = i64::try_from(now_ms).map_err(|_| "the clock is out of range".to_string())?;
    Ok(utc_string(now_ms - n * unit_ms))
}

/// `YYYY-MM-DDTHH:MM:SS.mmmZ` of milliseconds since 1970.
fn utc_string(ms: i64) -> String {
    let days = ms.div_euclid(86_400_000);
    let in_day = ms.rem_euclid(86_400_000);
    // Civil date from days (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{:03}Z",
        in_day / 3_600_000,
        in_day / 60_000 % 60,
        in_day / 1000 % 60,
        in_day % 1000
    )
}

/// R9: every control character but `\n` becomes `?` (C8).
fn safe(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_control() && c != '\n' { '?' } else { c })
        .collect()
}

/// R9: `first_prefix + text`, each line break inside `text` continuing on
/// a new line at `indent` (C8).
fn field(out: &mut Vec<String>, first_prefix: &str, indent: &str, text: &str) {
    for (i, part) in safe(text).split('\n').enumerate() {
        out.push(if i == 0 {
            format!("{first_prefix}{part}")
        } else {
            format!("{indent}{part}")
        });
    }
}

fn text_of(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// C5: `recorded_at` to the minute, `YYYY-MM-DD HH:MM UTC`.
fn minute(at: &str) -> String {
    if utc_millis(at).is_some() {
        format!("{} {} UTC", &at[..10], &at[11..16])
    } else {
        format!("{at} UTC")
    }
}

/// R8, R9: the text form of a `200` answer, one string per line, footer
/// included.
pub fn render(answer: &Value) -> Vec<String> {
    let mut out = Vec::new();
    let list = answer["decisions"].as_array().cloned().unwrap_or_default();
    for (i, d) in list.iter().enumerate() {
        if i > 0 {
            out.push(String::new());
        }
        let a = &d["approval"];
        let label = if d["origin"] == "owner_approved_proposal" {
            let c = text_of(&a["certainty"]);
            if a["observed"] == Value::Bool(false) {
                format!("approved ({c}, not observed)")
            } else {
                format!("approved ({c})")
            }
        } else {
            "assistant only".to_string()
        };
        let head = format!(
            "{}  {label}  {}  {}",
            minute(&text_of(&d["recorded_at"])),
            text_of(&d["source"]["host"]),
            text_of(&d["store"]),
        );
        // The header is one line: a line break in it is a control here.
        out.push(safe(&head).replace('\n', "?"));
        field(&mut out, "  Decision: ", "    ", &text_of(&d["statement"]));
        if d["origin"] == "owner_approved_proposal" {
            field(
                &mut out,
                "  You said: ",
                "    ",
                &format!("\"{}\"", text_of(&a["quote"])),
            );
            let added = a["added_after_approval"]
                .as_array()
                .cloned()
                .unwrap_or_default();
            for (j, s) in added.iter().enumerate() {
                let first = if j == 0 {
                    "  Also done after approval: "
                } else {
                    "    "
                };
                field(&mut out, first, "      ", &text_of(s));
            }
        }
        let session = format!(
            "  Session {}, turn {}",
            text_of(&d["source"]["session_id"]),
            text_of(&d["source"]["proposal_turn"]),
        );
        out.push(safe(&session).replace('\n', "?"));
    }
    let n = list.len();
    let mut parts = vec![format!("{n} decision{}", if n == 1 { "" } else { "s" })];
    if answer["more"] == Value::Bool(true) {
        parts.push("(more: raise --limit)".into());
    }
    let f = answer["left_out"]["forgotten"].as_u64().unwrap_or(0);
    let u = answer["left_out"]["unreadable"].as_u64().unwrap_or(0);
    if f > 0 || u > 0 {
        parts.push(format!("{f} forgotten and {u} unreadable left out"));
    }
    let not_open: Vec<String> = answer["stores_not_open"]
        .as_array()
        .map(|a| a.iter().map(text_of).collect())
        .unwrap_or_default();
    if !not_open.is_empty() {
        parts.push(format!("stores not open: {}", not_open.join(", ")));
    }
    if n > 0 {
        out.push(String::new());
    }
    out.push(safe(&parts.join("; ")).replace('\n', "?"));
    out
}

/// R3, R8: the request target for `args`, `--since` counted back from
/// `now`; `/v0/decisions` when no filter is given.
pub fn target(args: &Args, now: SystemTime) -> Result<String, String> {
    let mut q: Vec<String> = Vec::new();
    if args.all {
        q.push("origin=all".into());
    }
    if let Some(s) = &args.since {
        q.push(format!("from={}", pct(&since_to_from(s, now)?)));
    }
    if let Some(p) = &args.project {
        q.push(format!("project={}", pct(p)));
    }
    if let Some(h) = &args.host {
        q.push(format!("host={}", pct(h)));
    }
    if let Some(l) = args.limit {
        q.push(format!("limit={l}"));
    }
    Ok(if q.is_empty() {
        "/v0/decisions".to_string()
    } else {
        format!("/v0/decisions?{}", q.join("&"))
    })
}

/// R8: one call through `<home>/run/phrone.sock`.
pub fn run(home: &Path, args: &Args) -> Report {
    let failed = |why: String| Report {
        code: 1,
        out: Vec::new(),
        err: vec![format!(
            "phrone: decisions: {}",
            safe(&why).replace('\n', " ")
        )],
    };
    let target = match target(args, SystemTime::now()) {
        Ok(t) => t,
        Err(e) => return failed(e),
    };
    let body = match call(&home.join("run").join("phrone.sock"), &target) {
        Ok(b) => b,
        Err(why) => return failed(why),
    };
    if args.json {
        return Report {
            code: 0,
            out: vec![json_out(&body)],
            err: Vec::new(),
        };
    }
    match serde_json::from_slice::<Value>(&body) {
        Ok(v) => Report {
            code: 0,
            out: render(&v),
            err: Vec::new(),
        },
        Err(_) => failed("the answer is not JSON".into()),
    }
}

/// R9 (review M2): the answer as received, but with every DEL and C1
/// character (which JSON leaves unescaped) and ESC written as a `\u` escape:
/// the same JSON, with no raw control character for the terminal. Escapes
/// only occur inside strings, where they mean the same character.
pub fn json_out(body: &[u8]) -> String {
    let text = String::from_utf8_lossy(body);
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if c.is_control() && !matches!(c, '\n' | '\r' | '\t' | ' ') {
            out.push_str(&format!("\\u{:04x}", u32::from(c)));
        } else {
            out.push(c);
        }
    }
    out
}

/// Percent-encoding of everything but unreserved characters and `/`.
fn pct(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~' | b'/' | b':') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// One `GET`; the answer's body on 200, else the reason.
fn call(sock: &Path, target: &str) -> Result<Vec<u8>, String> {
    let s = UnixStream::connect(sock)
        .map_err(|e| format!("the daemon is not reachable at {}: {e}", sock.display()))?;
    call_on(s, target, Instant::now() + DEADLINE)
}

/// specs/V1c R1-R4: the request and the answer over a connected stream,
/// the whole exchange ending by `until`: each read and write waits at most
/// the time left.
pub fn call_on(s: UnixStream, target: &str, until: Instant) -> Result<Vec<u8>, String> {
    let mut d = crate::Deadlined::new(s, until);
    let r = exchange(&mut d, target);
    d.name_timeout(r)
}

fn exchange(s: &mut crate::Deadlined, target: &str) -> Result<Vec<u8>, String> {
    let head = format!("GET {target} HTTP/1.1\r\nHost: phroned\r\nConnection: close\r\n\r\n");
    s.write_all(head.as_bytes())
        .and_then(|()| s.flush())
        .map_err(|e| format!("send: {e}"))?;
    let (status, ptype, answer) = crate::read_answer_capped(s, MAX_ANSWER)?;
    if status != 200 {
        return Err(format!(
            "refused: {status} {}",
            ptype.unwrap_or_else(|| "no problem type".into())
        ));
    }
    Ok(answer)
}

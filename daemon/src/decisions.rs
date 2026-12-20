//! `GET /v0/decisions` query parsing (specs/V1 R3; decision 067).

use std::path::PathBuf;

/// The `project` filter (R3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProjectSel {
    /// `project=global`: `global.db` only.
    Global,
    /// An absolute project directory.
    Dir(PathBuf),
}

/// A parsed query (R3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Query {
    /// `origin=all`; false is the default (`owner_approved_proposal`).
    pub all: bool,
    /// `from`, as sent (RFC 3339 UTC).
    pub from: Option<String>,
    pub project: Option<ProjectSel>,
    pub host: Option<String>,
    /// 1 to 1000; 100 by default.
    pub limit: usize,
}

/// Default and largest `limit` (R3).
pub const DEFAULT_LIMIT: usize = 100;
pub const MAX_LIMIT: usize = 1000;

/// R3: parse the request target's query string. `Err` names the parameter
/// (the route answers `400 invalid-field`).
pub fn parse_query(target: &str) -> Result<Query, String> {
    let mut q = Query {
        all: false,
        from: None,
        project: None,
        host: None,
        limit: DEFAULT_LIMIT,
    };
    let Some((_, query)) = target.split_once('?') else {
        return Ok(q);
    };
    let mut seen: Vec<String> = Vec::new();
    for pair in query.split('&').filter(|p| !p.is_empty()) {
        let (raw_name, raw_value) = pair.split_once('=').unwrap_or((pair, ""));
        let name = decode(raw_name).map_err(|e| format!("a parameter name: {e}"))?;
        if seen.contains(&name) {
            return Err(format!("{name}: given more than once"));
        }
        let bad = |why: &str| format!("{name}: {why}");
        let value = decode(raw_value).map_err(|e| bad(&e))?;
        if value.is_empty() {
            return Err(bad("empty value"));
        }
        match name.as_str() {
            "origin" => {
                q.all = match value.as_str() {
                    "all" => true,
                    "owner_approved_proposal" => false,
                    _ => return Err(bad("must be owner_approved_proposal or all")),
                }
            }
            "from" => {
                if phrone_core::extract::utc_millis(&value).is_none() {
                    return Err(bad("must be YYYY-MM-DDTHH:MM:SS[.f]Z"));
                }
                q.from = Some(value);
            }
            "project" => {
                q.project = Some(if value == "global" {
                    ProjectSel::Global
                } else if value.starts_with('/') {
                    ProjectSel::Dir(PathBuf::from(value))
                } else {
                    return Err(bad("must be an absolute directory or global"));
                })
            }
            "host" => q.host = Some(value),
            "limit" => {
                q.limit = value
                    .parse::<usize>()
                    .ok()
                    .filter(|n| {
                        (1..=MAX_LIMIT).contains(n) && value.bytes().all(|b| b.is_ascii_digit())
                    })
                    .ok_or_else(|| bad("must be 1 to 1000"))?
            }
            _ => return Err(bad("unknown parameter")),
        }
        seen.push(name);
    }
    Ok(q)
}

/// Percent-decoding to UTF-8; `+` stays `+` (C3).
fn decode(s: &str) -> Result<String, String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = b
                .get(i + 1..i + 3)
                .and_then(|h| std::str::from_utf8(h).ok())
                .filter(|h| h.bytes().all(|c| c.is_ascii_hexdigit()))
                .ok_or("bad percent-encoding")?;
            out.push(u8::from_str_radix(hex, 16).map_err(|_| "bad percent-encoding")?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| "not UTF-8".to_string())
}

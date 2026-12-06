//! Fixture recording (`--record-fixtures`, specs/D3 R11) and `phrone
//! fixtures redact` (R12; decision 058 §3). Recorded payloads hold the
//! owner's words: they stay in a 0700 folder; only redacted copies are for
//! `tests/adapters/fixtures/`, after the owner reads them.

use std::fs;
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use phrone_core::adapter::Mapping;
use phrone_core::spool;
use serde_json::{Map, Value, json};

use crate::{ensure_home, own_uid};

/// R11: at most this many fixture files per host.
pub const MAX_FIXTURES: usize = 200;

pub fn fixture_dir(home: &Path, host: &str) -> PathBuf {
    home.join("fixtures").join(host)
}

/// The recorded fixture files of a folder, by name.
fn fixture_files(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let mut v: Vec<PathBuf> = fs::read_dir(dir)?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| {
            p.file_name().is_some_and(|n| {
                let n = n.to_string_lossy();
                n.ends_with(".json") && !n.starts_with('.')
            })
        })
        .collect();
    v.sort();
    Ok(v)
}

/// R11: write the payload as a fixture. Err: the one `phrone: fixture` line.
pub fn record(
    home: &Path,
    m: &Mapping,
    payload: &[u8],
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<PathBuf, String> {
    let line = |why: String| format!("phrone: fixture not recorded ({why})");
    let uid = own_uid();
    ensure_home(home).map_err(|e| line(format!("home: {}", e.kind())))?;
    let top = home.join("fixtures");
    spool::ensure_dir(&top, uid).map_err(|_| line("unsafe fixtures folder".into()))?;
    let dir = fixture_dir(home, &m.host);
    spool::ensure_dir(&dir, uid).map_err(|_| line("unsafe fixtures folder".into()))?;
    let n = fixture_files(&dir)
        .map_err(|e| line(format!("list: {}", e.kind())))?
        .len();
    if n >= MAX_FIXTURES {
        return Err(line(format!("{MAX_FIXTURES} already recorded")));
    }
    let mut envs = Map::new();
    for name in m.env_names() {
        if let Some(v) = env(name) {
            envs.insert(name.to_string(), json!(v));
        }
    }
    let mut doc = json!({
        "v": 1,
        "host": m.host,
        "recorded_at": spool::now_rfc3339(),
        "stdin": String::from_utf8_lossy(payload),
        "env": envs,
    });
    if std::str::from_utf8(payload).is_err() {
        doc["stdin_utf8"] = json!(false);
    }
    let bytes = serde_json::to_vec(&doc).map_err(|e| line(e.to_string()))?;
    let nanos = spool::now_nanos();
    let path = dir.join(format!("{nanos:020}.json"));
    let tmp = dir.join(format!(".tmp-{nanos:020}"));
    let res = (|| {
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&tmp)?;
        f.write_all(&bytes)?;
        f.sync_all()?;
        fs::rename(&tmp, &path)
    })();
    if let Err(e) = res {
        let _ = fs::remove_file(&tmp);
        return Err(line(format!("write: {}", e.kind())));
    }
    Ok(path)
}

/// R12: replace every string by `redacted-<n>`, depth-first in serde_json's
/// map order (sorted keys), except the value at `keep` and empty strings.
fn redact_value(v: &mut Value, at: &str, keep: Option<&str>, n: &mut u64) {
    match v {
        Value::String(s) => {
            if keep != Some(at) && !s.is_empty() {
                *n += 1;
                *s = format!("redacted-{n}");
            }
        }
        Value::Array(a) => {
            for (i, x) in a.iter_mut().enumerate() {
                redact_value(x, &format!("{at}/{i}"), keep, n);
            }
        }
        Value::Object(o) => {
            for (k, x) in o.iter_mut() {
                let esc = k.replace('~', "~0").replace('/', "~1");
                redact_value(x, &format!("{at}/{esc}"), keep, n);
            }
        }
        _ => {}
    }
}

/// R12: the redacted copy of one recorded fixture.
pub fn redact_one(doc: &Value, event_pointer: &str) -> Value {
    let mut n = 0u64;
    let mut out = Map::new();
    for k in ["v", "host", "recorded_at", "stdin_utf8"] {
        if let Some(x) = doc.get(k) {
            out.insert(k.to_string(), x.clone());
        }
    }
    let stdin = doc.get("stdin").and_then(Value::as_str).unwrap_or("");
    match serde_json::from_str::<Value>(stdin) {
        Ok(mut p) => {
            redact_value(&mut p, "", Some(event_pointer), &mut n);
            out.insert("stdin".into(), json!(p.to_string()));
        }
        Err(_) => {
            out.insert("stdin".into(), json!("redacted-0"));
            out.insert("stdin_json".into(), json!(false));
        }
    }
    let mut envs = Map::new();
    if let Some(e) = doc.get("env").and_then(Value::as_object) {
        for (k, v) in e {
            let mut v = v.clone();
            redact_value(&mut v, "", None, &mut n);
            envs.insert(k.clone(), v);
        }
    }
    out.insert("env".into(), Value::Object(envs));
    Value::Object(out)
}

/// What a CLI command prints and its exit status.
pub struct Report {
    pub code: i32,
    pub out: Vec<String>,
    pub err: Vec<String>,
}

/// R12: `phrone fixtures redact --host <h> --to <dir> [--home <dir>]`.
pub fn redact(home: &Path, m: &Mapping, to: &Path) -> Report {
    let mut r = Report {
        code: 0,
        out: Vec::new(),
        err: Vec::new(),
    };
    let files = match fixture_files(&fixture_dir(home, &m.host)) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => Vec::new(),
        Err(e) => {
            r.code = 1;
            r.err.push(format!("phrone: cannot list fixtures: {e}"));
            return r;
        }
    };
    if files.is_empty() {
        r.out.push(format!("no fixtures recorded for {}", m.host));
        return r;
    }
    for f in files {
        let name = f.file_name().map(|n| n.to_os_string()).unwrap_or_default();
        let shown = name.to_string_lossy().into_owned();
        let doc: Value = match fs::read(&f).map(|b| serde_json::from_slice(&b)) {
            Ok(Ok(d)) => d,
            _ => {
                r.code = 1;
                r.err
                    .push(format!("phrone: {shown}: not a fixture, skipped"));
                continue;
            }
        };
        let red = redact_one(&doc, &m.event);
        let bytes = match serde_json::to_vec_pretty(&red) {
            Ok(b) => b,
            Err(e) => {
                r.code = 1;
                r.err.push(format!("phrone: {shown}: {e}"));
                continue;
            }
        };
        let dest = to.join(&name);
        let written = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o644)
            .open(&dest)
            .and_then(|mut o| o.write_all(&bytes).and_then(|()| o.write_all(b"\n")));
        match written {
            Ok(()) => r.out.push(format!("redacted {}", dest.display())),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                r.code = 1;
                r.err
                    .push(format!("phrone: {} exists, left as it is", dest.display()));
            }
            Err(e) => {
                r.code = 1;
                r.err.push(format!("phrone: {}: {e}", dest.display()));
            }
        }
    }
    r
}

//! `phrone hooks install` and `phrone hooks check` (specs/D3 R13, R14;
//! decisions 051 §5, 058 §4): file I/O around `phrone_core::hookcfg`.
//! Everything is checked before anything is written.

use std::fs;
use std::io;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};

use phrone_core::adapter;
use phrone_core::hookcfg::{self, EVENTS_CLAUDE_CODE, EntryState, InstallRecord};
use phrone_core::spool;
use serde_json::Value;

use crate::fixtures::Report;

pub struct InstallArgs {
    pub host: String,
    /// Absolute.
    pub settings: PathBuf,
    pub home: PathBuf,
    /// `--home` as given (made absolute), to put into the hook command.
    pub home_flag: Option<PathBuf>,
    pub record: bool,
}

fn report() -> Report {
    Report {
        code: 0,
        out: Vec::new(),
        err: Vec::new(),
    }
}

fn refuse(mut r: Report, why: String) -> Report {
    r.code = 1;
    r.err.push(format!("phrone: {why}; nothing was changed"));
    r
}

/// The running `phrone`, as an absolute path.
fn this_phrone() -> io::Result<PathBuf> {
    let p = std::env::current_exe()?;
    Ok(p.canonicalize().unwrap_or(p))
}

/// R13: add the hook groups to the settings file, after a backup.
pub fn install(a: &InstallArgs) -> Report {
    let r = report();
    if a.host != "claude-code" {
        return refuse(
            r,
            format!("hooks install knows only claude-code, not {:?}", a.host),
        );
    }
    let phrone = match this_phrone() {
        Ok(p) => p,
        Err(e) => return refuse(r, format!("cannot find this phrone: {e}")),
    };
    let command = match hookcfg::command(&phrone, &a.host, a.home_flag.as_deref(), a.record) {
        Ok(c) => c,
        Err(e) => return refuse(r, e),
    };
    // A damaged hooks.json is never overwritten (design §6).
    let records = match hookcfg::read_records(&a.home) {
        Ok(x) => x,
        Err(e) => return refuse(r, format!("{}: {e}", a.home.join("hooks.json").display())),
    };
    // Decision 059 §1: a symlinked settings file is edited at its target;
    // the link stays. A link that leads nowhere is refused.
    let target = match fs::symlink_metadata(&a.settings) {
        Ok(m) if m.file_type().is_symlink() => match fs::canonicalize(&a.settings) {
            Ok(t) => t,
            Err(e) => {
                return refuse(
                    r,
                    format!("{} is a link that leads nowhere: {e}", a.settings.display()),
                );
            }
        },
        _ => a.settings.clone(),
    };
    // Review M1: never blocks on a FIFO or reads without bound.
    let existing = match hookcfg::read_config(&target) {
        Ok(b) => Some(b),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return refuse(r, format!("cannot read {}: {e}", target.display())),
    };
    let current: Value = match &existing {
        Some(b) => match serde_json::from_slice(b) {
            Ok(v) => v,
            Err(e) => return refuse(r, format!("{} is not JSON: {e}", a.settings.display())),
        },
        None => Value::Object(Default::default()),
    };
    let stale = hookcfg::stale(&current, &command, &a.host, &EVENTS_CLAUDE_CODE);
    let (new, changed) = match hookcfg::ensure(current, &command, &EVENTS_CLAUDE_CODE) {
        Ok(x) => x,
        Err(e) => return refuse(r, format!("{}: {e}", a.settings.display())),
    };
    let mut r = r;
    if changed {
        if let Err(e) = write_settings(&target, existing.is_some(), &new) {
            return refuse(r, format!("cannot write {}: {e}", target.display()));
        }
        r.out.push(format!(
            "installed: {} hooks {} in {}",
            a.host,
            EVENTS_CLAUDE_CODE.join(" and "),
            a.settings.display()
        ));
    } else {
        r.out.push(format!(
            "already installed: {} hooks in {}",
            a.host,
            a.settings.display()
        ));
    }
    let rec = InstallRecord {
        host: a.host.clone(),
        settings: a.settings.clone(),
        command,
    };
    if !records.contains(&rec)
        && let Err(e) = hookcfg::write_record(&a.home, rec)
    {
        r.code = 1;
        r.err.push(format!(
            "phrone: the hooks are in place but the install record was not written: {e}"
        ));
    }
    for c in stale {
        r.out.push(format!(
            "changed: an older phrone hook is still there, so every turn is captured twice until you remove it: {c}"
        ));
    }
    r
}

/// Backup (when the file exists), then write through a temporary name,
/// keeping the file's mode; a new file is 0600 in a 0700 folder if created.
fn write_settings(path: &Path, exists: bool, v: &Value) -> io::Result<()> {
    let mut bytes = serde_json::to_vec_pretty(v).map_err(io::Error::other)?;
    bytes.push(b'\n');
    let mode = if exists {
        let mode = fs::metadata(path)?.permissions().mode() & 0o7777;
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let backup =
            path.with_file_name(format!("{name}.phrone-backup-{:020}", spool::now_nanos()));
        fs::copy(path, &backup)?;
        fs::set_permissions(&backup, fs::Permissions::from_mode(mode))?;
        mode
    } else {
        if let Some(dir) = path.parent()
            && !dir.exists()
        {
            fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(dir)?;
        }
        0o600
    };
    hookcfg::write_atomic(path, &bytes, mode)?;
    // The umask may have taken bits away from the temporary file.
    fs::set_permissions(path, fs::Permissions::from_mode(mode))
}

/// specs/D3d R7: what the check cannot see (stderr, so D3's stdout lines stay).
pub const LIMITS_LINE: &str = "phrone: not checked: --settings on the command line, \
MDM profiles, server-managed settings, managed-settings.d drop-ins, cloud sessions";

/// R14 and specs/D3d R3: one line per record and event, plus a line per
/// `--project` whose state differs; exit 1 unless every state is ok.
pub fn check(home: &Path, projects: &[std::path::PathBuf]) -> Report {
    let mut r = report();
    let expected = this_phrone().ok().and_then(|p| hookcfg::file_sha256(&p));
    let managed = hookcfg::managed_path();
    let all = hookcfg::check_all_with(home, expected, managed.as_deref(), projects);
    if all.is_empty() {
        r.out.push("no phrone hooks installed".into());
        return r;
    }
    for (rec, event, state, project) in all {
        if state != EntryState::Ok {
            r.code = 1;
        }
        let mut line = format!(
            "{} {} {}: {}",
            rec.host,
            event,
            state.as_str(),
            rec.settings.display()
        );
        if let Some(p) = project {
            line.push_str(&format!(" project={}", p.display()));
        }
        r.out.push(line);
    }
    // Review M1: a managed file Claude Code may read but this check cannot is
    // named, and the check is not `ok` (decision 040: never silent).
    if let Some(why) = hookcfg::managed_problem(managed.as_deref()) {
        r.code = 1;
        r.err.push(format!(
            "phrone: managed settings not checked ({why}); it may switch hooks off"
        ));
    }
    r.err.push(LIMITS_LINE.into());
    r
}

/// The mapping a host's hooks are for (redact needs its event pointer).
pub fn mapping_of(host: &str) -> Result<&'static adapter::Mapping, String> {
    adapter::builtin(host).ok_or_else(|| format!("no mapping for host {host:?}"))
}

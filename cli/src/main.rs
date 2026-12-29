//! `phrone`: the hook shim binary (specs/D2 design §1.2, `main.rs`).
//!
//! R2: whatever happens, exit status 0 and nothing on stdout (a host may
//! hand stdout to the agent); one `phrone:` line on stderr exactly when the
//! turn is lost or the command line is wrong.
#![forbid(unsafe_code)]

use std::io::{Read, Write};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Instant;

use phrone_cli::fixtures::{self, Report};
use phrone_cli::hook::{self, HOOK_USAGE};
use phrone_cli::hooks::{self, InstallArgs};
use phrone_cli::{
    Outcome, STDIN_LIMIT, TurnArgs, USAGE, capture_default, find_home, lost_before_text,
    parse_args, report_line,
};
use phrone_core::spool::MAX_BODY;

fn say(line: &str) {
    // A closed stderr must not fail the hook either.
    let _ = writeln!(std::io::stderr(), "{line}");
}

/// Up to `limit` + 1 bytes of stdin (more is `too-large` without reading
/// on), ended within `STDIN_LIMIT` of `started` (decision 054 §2). The read
/// runs on a helper thread; if it has not ended in time, the process exits
/// with that thread still blocked.
fn read_stdin(started: Instant, limit: usize) -> Result<Vec<u8>, StdinFail> {
    let read = move || {
        let mut text = Vec::new();
        std::io::stdin()
            .lock()
            .take(limit as u64 + 1)
            .read_to_end(&mut text)
            .map(|_| text)
    };
    let (tx, rx) = mpsc::channel();
    let spawned = std::thread::Builder::new()
        .name("stdin".into())
        .spawn(move || {
            let _ = tx.send(read());
        });
    if spawned.is_err() {
        // No thread: read here, without the bound, rather than lose the turn.
        return read().map_err(StdinFail::Unreadable);
    }
    match rx.recv_timeout(STDIN_LIMIT.saturating_sub(started.elapsed())) {
        Ok(r) => r.map_err(StdinFail::Unreadable),
        Err(RecvTimeoutError::Timeout) => Err(StdinFail::Timeout),
        // The reader thread panicked.
        Err(RecvTimeoutError::Disconnected) => Err(StdinFail::Unreadable(std::io::Error::other(
            "reader thread ended",
        ))),
    }
}

enum StdinFail {
    Unreadable(std::io::Error),
    Timeout,
}

fn run(started: Instant) {
    let mut args = Vec::new();
    for a in std::env::args_os().skip(1) {
        match a.into_string() {
            Ok(s) => args.push(s),
            Err(_) => {
                say(&format!("phrone: usage: an argument is not UTF-8; {USAGE}"));
                return;
            }
        }
    }
    let phrone_home = std::env::var("PHRONE_HOME").ok();
    let home = std::env::var("HOME").ok();
    match args.first().map(String::as_str) {
        Some("hook") => {
            return run_hook(started, &args[1..], phrone_home.as_deref(), home.as_deref());
        }
        Some("review") | Some("forget") => {
            // specs/R1a R18, R19: interactive, so not through `admin`.
            std::process::exit(owner_cmd(&args, phrone_home.as_deref(), home.as_deref()));
        }
        // specs/D2d R9: interactive (Touch ID), so not through `admin`.
        Some("anchor") if args.get(1).map(String::as_str) == Some("accept") => {
            std::process::exit(anchor_accept_cmd(
                &args,
                phrone_home.as_deref(),
                home.as_deref(),
            ));
        }
        Some("fixtures") | Some("hooks") | Some("extract") | Some("decisions") | Some("anchor") => {
            let r = admin(&args, phrone_home.as_deref(), home.as_deref());
            for l in &r.out {
                println!("{l}");
            }
            for l in &r.err {
                say(l);
            }
            std::process::exit(r.code);
        }
        _ => {}
    }
    let a = match parse_args(&args, phrone_home.as_deref(), home.as_deref()) {
        Ok(a) => a,
        Err(e) => {
            let e: String = e.chars().filter(|c| !c.is_control()).collect();
            say(&format!("phrone: usage: {e}; {USAGE}"));
            return;
        }
    };
    let text = match read_stdin(started, MAX_BODY) {
        Ok(t) => t,
        Err(fail) => {
            let o = match fail {
                // No mark (design §6): as before the bound.
                StdinFail::Unreadable(e) => Outcome::Lost {
                    reason: format!("stdin-unreadable:{:?}", e.kind()),
                },
                // Decision 054 §2: a loss mark, never any text.
                StdinFail::Timeout => lost_before_text(&a, "stdin-timeout"),
            };
            if let Some(l) = report_line(&o) {
                say(&l);
            }
            return;
        }
    };
    let o = capture_default(&a, &text);
    if let Some(l) = report_line(&o) {
        say(&l);
    }
}

fn clean(e: &str) -> String {
    e.chars().filter(|c| !c.is_control()).collect()
}

/// specs/D3 R5–R11: `phrone hook`. Exit 0 and nothing on stdout, always.
fn run_hook(started: Instant, args: &[String], phrone_home: Option<&str>, home: Option<&str>) {
    let a = match hook::parse_hook_args(args, phrone_home, home) {
        Ok(a) => a,
        Err(e) => {
            say(&format!("phrone: usage: {}; {HOOK_USAGE}", clean(&e)));
            return;
        }
    };
    // Design §2: no mapping is not a loss (there is no turn).
    let Some(m) = phrone_core::adapter::shipped(&a.host) else {
        say(&format!("phrone: no mapping for host {:?}", clean(&a.host)));
        return;
    };
    let env = |n: &str| std::env::var(n).ok();
    let payload = match read_stdin(started, hook::MAX_PAYLOAD) {
        Ok(p) => p,
        Err(fail) => {
            let base: TurnArgs = hook::turn_args(&a, m, phrone_core::turnlog::Role::Owner, "", "");
            let o = match fail {
                StdinFail::Unreadable(e) => Outcome::Lost {
                    reason: format!("stdin-unreadable:{:?}", e.kind()),
                },
                StdinFail::Timeout => lost_before_text(&base, "stdin-timeout"),
            };
            if let Some(l) = report_line(&o) {
                say(&l);
            }
            return;
        }
    };
    if a.record
        && let Err(line) = fixtures::record(&a.home, m, &payload, &env)
    {
        say(&line);
    }
    let o = hook::hook_turn_default(&a, m, &payload, &env);
    if let Some(l) = report_line(&o) {
        say(&l);
    }
}

const ADMIN_USAGE: &str = "phrone anchor [--home <dir>] | phrone anchor verify <store> <seq> <fingerprint> [--home <dir>] | phrone anchor accept <role> [--home <dir>] | phrone extract [--host <h> [--session <id>]] [--mode none|local] [--model <name>] [--port <p>] [--home <dir>] | phrone decisions [--all] [--since <n>d|<n>h|<time>] [--project <dir>|global] [--host <h>] [--limit <1-1000>] [--json] [--home <dir>] | phrone hooks install --host claude-code [--settings <file>] [--home <dir>] [--record-fixtures] | phrone hooks check [--home <dir>] | phrone fixtures redact --host <h> --to <dir> [--home <dir>] | phrone review [--home <dir>] | phrone forget <id> [--home <dir>]";

/// specs/R1a R18–R20: `phrone review [--home <dir>]`, `phrone forget <id>
/// [--home <dir>]`. 0 done, 1 refused or failed, 2 usage.
/// specs/D2d R9: `phrone anchor accept <role> [--home <dir>]`. 0 accepted,
/// 1 refused or failed, 2 usage.
fn anchor_accept_cmd(args: &[String], phrone_home: Option<&str>, home: Option<&str>) -> i32 {
    let usage = |e: String| {
        say(&format!("phrone: usage: {}; {ADMIN_USAGE}", clean(&e)));
        2
    };
    let rest = &args[2..];
    let role = match rest.first() {
        Some(a) if !a.starts_with("--") => a.clone(),
        _ => return usage("anchor accept needs a role (global, turns or p-<16 hex>)".into()),
    };
    if !phrone_core::anchor::is_role(&role) {
        return usage(format!(
            "{role:?} is not a role (global, turns or p-<16 hex>)"
        ));
    }
    let (v, _) = match flags(&rest[1..], &["--home"], &[]) {
        Ok(x) => x,
        Err(e) => return usage(e),
    };
    let h = match find_home(v.get("--home").cloned(), phrone_home, home) {
        Ok(h) => h,
        Err(e) => return usage(e),
    };
    let mut connect = phrone_cli::review::connect_home(&h);
    let mut out = std::io::stdout();
    phrone_cli::anchor::accept_via(&mut connect, &role, &mut out)
}

fn owner_cmd(args: &[String], phrone_home: Option<&str>, home: Option<&str>) -> i32 {
    let usage = |e: String| {
        say(&format!("phrone: usage: {}; {ADMIN_USAGE}", clean(&e)));
        2
    };
    let forget = args.first().map(String::as_str) == Some("forget");
    let rest = &args[1..];
    let (id, flag_args) = if forget {
        match rest.first() {
            Some(a) if !a.starts_with("--") => (Some(a.clone()), &rest[1..]),
            _ => return usage("forget needs a decision id".into()),
        }
    } else {
        (None, rest)
    };
    let (v, _) = match flags(flag_args, &["--home"], &[]) {
        Ok(x) => x,
        Err(e) => return usage(e),
    };
    let h = match find_home(v.get("--home").cloned(), phrone_home, home) {
        Ok(h) => h,
        Err(e) => return usage(e),
    };
    let mut connect = phrone_cli::review::connect_home(&h);
    let mut input = phrone_cli::review::Stdin;
    let mut out = std::io::stdout();
    match id {
        Some(id) => phrone_cli::review::forget_via(&mut connect, &id, &mut input, &mut out),
        None => phrone_cli::review::review_via(&mut connect, &mut input, &mut out),
    }
}

/// Flags of the admin commands: values by name, and the switches seen.
fn flags(
    args: &[String],
    valued: &[&str],
    switches: &[&str],
) -> Result<(std::collections::BTreeMap<String, String>, Vec<String>), String> {
    let mut vals = std::collections::BTreeMap::new();
    let mut seen = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if switches.contains(&a.as_str()) {
            if seen.contains(a) {
                return Err(format!("{a} given twice"));
            }
            seen.push(a.clone());
        } else if valued.contains(&a.as_str()) {
            let v = it.next().ok_or_else(|| format!("{a} needs a value"))?;
            if vals.insert(a.clone(), v.clone()).is_some() {
                return Err(format!("{a} given twice"));
            }
        } else {
            return Err(format!("unexpected {a:?}"));
        }
    }
    Ok((vals, seen))
}

fn absolute(p: &str) -> Result<std::path::PathBuf, String> {
    std::path::absolute(p).map_err(|e| format!("{p:?}: {e}"))
}

/// specs/D3 R12–R14: `phrone fixtures redact`, `phrone hooks install|check`.
fn admin(args: &[String], phrone_home: Option<&str>, home: Option<&str>) -> Report {
    let usage = |e: String| Report {
        code: 2,
        out: Vec::new(),
        err: vec![format!("phrone: usage: {}; {ADMIN_USAGE}", clean(&e))],
    };
    let sub = (
        args.first().map(String::as_str),
        args.get(1).map(String::as_str),
    );
    if sub.0 == Some("extract") {
        // specs/E1a R15, E1b R2.
        let (v, _) = match flags(
            &args[1..],
            &[
                "--host",
                "--session",
                "--home",
                "--mode",
                "--model",
                "--port",
            ],
            &[],
        ) {
            Ok(x) => x,
            Err(e) => return usage(e),
        };
        if v.contains_key("--session") && !v.contains_key("--host") {
            return usage("--session needs --host".into());
        }
        let mode = match v.get("--mode").map(String::as_str) {
            None | Some("none") => phrone_core::provider::Mode::None,
            Some("local") => phrone_core::provider::Mode::Local,
            Some(m) => return usage(format!("--mode is none or local, not {m:?}")),
        };
        if mode != phrone_core::provider::Mode::Local
            && (v.contains_key("--model") || v.contains_key("--port"))
        {
            return usage("--model and --port need --mode local".into());
        }
        if mode == phrone_core::provider::Mode::Local && !v.contains_key("--model") {
            return usage("--mode local needs --model".into());
        }
        let port = match v.get("--port") {
            None => None,
            Some(p) => match p.parse::<u16>() {
                Ok(n) if n > 0 => Some(n),
                _ => return usage(format!("--port is 1 to 65535, not {p:?}")),
            },
        };
        return match find_home(v.get("--home").cloned(), phrone_home, home) {
            Ok(h) => phrone_cli::extract::run(
                &h,
                v.get("--host").map(String::as_str),
                v.get("--session").map(String::as_str),
                mode,
                v.get("--model").map(String::as_str),
                port,
            ),
            Err(e) => usage(e),
        };
    }
    if sub.0 == Some("anchor") {
        // specs/D2a R16, R17.
        let (cmd, rest) = if sub.1 == Some("verify") {
            let mut pos: Vec<&String> = Vec::new();
            let mut rest: Vec<String> = Vec::new();
            let mut it = args[2..].iter();
            while let Some(a) = it.next() {
                if a.starts_with("--") {
                    rest.push(a.clone());
                    if let Some(v) = it.next() {
                        rest.push(v.clone());
                    }
                } else {
                    pos.push(a);
                }
            }
            let [store, seq, fp] = pos.as_slice() else {
                return usage("anchor verify needs <store> <seq> <fingerprint>".into());
            };
            if !phrone_core::anchor::is_store_id(store) {
                return usage(format!("{store:?} is not a store id (st_ + UUID)"));
            }
            let Some(seq) = seq
                .parse::<u64>()
                .ok()
                .filter(|n| *n > 0 && seq.bytes().all(|b| b.is_ascii_digit()))
            else {
                return usage(format!("seq {seq:?}: a number from 1"));
            };
            let Some(fp) = phrone_cli::anchor::normal_fingerprint(fp) else {
                return usage(format!(
                    "{fp:?}: a fingerprint looks like 3f2a-91bc-0d44-e7a1"
                ));
            };
            (
                phrone_cli::anchor::Command::Verify {
                    store: store.to_string(),
                    seq,
                    fingerprint: fp,
                },
                rest,
            )
        } else {
            (phrone_cli::anchor::Command::Show, args[1..].to_vec())
        };
        let (v, _) = match flags(&rest, &["--home"], &[]) {
            Ok(x) => x,
            Err(e) => return usage(e),
        };
        return match find_home(v.get("--home").cloned(), phrone_home, home) {
            Ok(h) => phrone_cli::anchor::run(&h, &cmd),
            Err(e) => usage(e),
        };
    }
    if sub.0 == Some("decisions") {
        // specs/V1 R8.
        let (v, sw) = match flags(
            &args[1..],
            &["--since", "--project", "--host", "--limit", "--home"],
            &["--all", "--json"],
        ) {
            Ok(x) => x,
            Err(e) => return usage(e),
        };
        let limit = match v.get("--limit") {
            None => None,
            Some(l) => match l.parse::<u64>() {
                Ok(n) if (1..=1000).contains(&n) && l.bytes().all(|b| b.is_ascii_digit()) => {
                    Some(n)
                }
                _ => return usage(format!("--limit {l:?}: 1 to 1000")),
            },
        };
        if let Some(s) = v.get("--since")
            && let Err(e) = phrone_cli::decisions::since_to_from(s, std::time::SystemTime::now())
        {
            return usage(e);
        }
        let project = match v.get("--project").map(String::as_str) {
            None => None,
            Some("global") => Some("global".to_string()),
            // Review L3: resolved when it exists (symlinks, `..`).
            Some(p) => match std::fs::canonicalize(p)
                .map_err(|e| e.to_string())
                .or_else(|_| absolute(p))
            {
                Ok(a) => Some(a.to_string_lossy().into_owned()),
                Err(e) => return usage(e),
            },
        };
        let a = phrone_cli::decisions::Args {
            all: sw.iter().any(|s| s == "--all"),
            since: v.get("--since").cloned(),
            project,
            host: v.get("--host").cloned(),
            limit,
            json: sw.iter().any(|s| s == "--json"),
        };
        return match find_home(v.get("--home").cloned(), phrone_home, home) {
            Ok(h) => phrone_cli::decisions::run(&h, &a),
            Err(e) => usage(e),
        };
    }
    let rest = args.get(2..).unwrap_or(&[]);
    match sub {
        (Some("hooks"), Some("install")) => {
            let (v, sw) = match flags(
                rest,
                &["--host", "--settings", "--home"],
                &["--record-fixtures"],
            ) {
                Ok(x) => x,
                Err(e) => return usage(e),
            };
            let Some(host) = v.get("--host") else {
                return usage("--host is required".into());
            };
            // Decision 059 §2: a home from PHRONE_HOME goes into the hook
            // command too; only the default home is left out.
            let given = v
                .get("--home")
                .map(String::as_str)
                .or(phrone_home.filter(|p| !p.is_empty()));
            let home_flag = match given.map(absolute).transpose() {
                Ok(h) => h,
                Err(e) => return usage(e),
            };
            let home_dir = match find_home(
                home_flag.as_ref().map(|p| p.to_string_lossy().into_owned()),
                phrone_home,
                home,
            ) {
                Ok(h) => h,
                Err(e) => return usage(e),
            };
            let settings = match v.get("--settings") {
                Some(s) => absolute(s),
                None => match home {
                    Some(h) if !h.is_empty() => Ok(std::path::Path::new(h)
                        .join(".claude")
                        .join("settings.json")),
                    _ => Err("no --settings and no HOME".into()),
                },
            };
            let settings = match settings {
                Ok(s) => s,
                Err(e) => return usage(e),
            };
            hooks::install(&InstallArgs {
                host: host.clone(),
                settings,
                home: home_dir,
                home_flag,
                record: !sw.is_empty(),
            })
        }
        (Some("hooks"), Some("check")) => {
            // specs/D3d R3: `--project` may be given more than once.
            let (mut rest_home, mut projects) = (Vec::new(), Vec::new());
            let mut it = rest.iter();
            while let Some(a) = it.next() {
                if a == "--project" {
                    let Some(p) = it.next() else {
                        return usage("--project needs a value".into());
                    };
                    match absolute(p) {
                        // Review L2: a project that is not a directory is never "checked".
                        Ok(p) if p.is_dir() => projects.push(p),
                        Ok(p) => {
                            return usage(format!("--project {}: not a directory", p.display()));
                        }
                        Err(e) => return usage(e),
                    }
                } else {
                    rest_home.push(a.clone());
                    if a == "--home"
                        && let Some(v) = it.next()
                    {
                        rest_home.push(v.clone());
                    }
                }
            }
            let (v, _) = match flags(&rest_home, &["--home"], &[]) {
                Ok(x) => x,
                Err(e) => return usage(e),
            };
            match find_home(v.get("--home").cloned(), phrone_home, home) {
                Ok(h) => hooks::check(&h, &projects),
                Err(e) => usage(e),
            }
        }
        (Some("fixtures"), Some("redact")) => {
            let (v, _) = match flags(rest, &["--host", "--to", "--home"], &[]) {
                Ok(x) => x,
                Err(e) => return usage(e),
            };
            let (Some(host), Some(to)) = (v.get("--host"), v.get("--to")) else {
                return usage("--host and --to are required".into());
            };
            let m = match hooks::mapping_of(host) {
                Ok(m) => m,
                Err(e) => return usage(e),
            };
            match find_home(v.get("--home").cloned(), phrone_home, home) {
                Ok(h) => fixtures::redact(&h, m, std::path::Path::new(to)),
                Err(e) => usage(e),
            }
        }
        _ => usage("unknown command".into()),
    }
}

fn main() {
    let started = Instant::now();
    // A panic must neither change the exit status nor print more than one
    // line (R2); capture is written not to panic, this is the backstop.
    std::panic::set_hook(Box::new(|_| {
        say("phrone: internal error; the turn may be lost")
    }));
    let _ = std::panic::catch_unwind(|| run(started));
    std::process::exit(0);
}

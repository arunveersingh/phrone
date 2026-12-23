//! Loopback-only guard for test servers (owner request with specs/E1b R17;
//! decision 071 §3; threat model T8): a source scan over `daemon/tests`,
//! `harness/src`, `harness/tests`, `cli/tests` and the harness's test
//! sources under `tests/` finds every socket `bind` and fails unless its
//! address is the literal `"127.0.0.1:0"` or `"[::1]:0"`. A bind on an
//! address built at run time is a failure too: the scan cannot prove it
//! stays on loopback. Unix-domain sockets (`UnixListener`, `UnixDatagram`)
//! are files, not network, and are not counted.
//!
//! Written by the test author. It names no implementation function; it
//! constrains how tests and the harness's fake runtime
//! (`harness/src/fake_runtime.rs`) open listening sockets.
//!
//! What counts as a bind: `bind` called or named as an associated function
//! or method (`X::bind(...)`, `x.bind(...)`, `.map(X::bind)`), in a line
//! that is not a `//` comment. The argument is read up to its closing
//! parenthesis, across lines.

use std::fs;
use std::path::{Path, PathBuf};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("harness has a parent dir")
        .to_path_buf()
}

/// The directories scanned, from the repository root.
const DIRS: [&str; 5] = [
    "daemon/tests",
    "harness/src",
    "harness/tests",
    "cli/tests",
    "tests",
];

/// The only addresses a test server may bind.
const ALLOWED: [&str; 2] = ["\"127.0.0.1:0\"", "\"[::1]:0\""];

/// Socket types that are files, not network.
const UNIX: [&str; 2] = ["UnixListener", "UnixDatagram"];

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<PathBuf> = entries.filter_map(|e| e.ok().map(|e| e.path())).collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            rust_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// The identifier that ends `s`.
fn last_ident(s: &str) -> &str {
    let start = s
        .char_indices()
        .rev()
        .take_while(|(_, c)| is_ident(*c))
        .last()
        .map_or(s.len(), |(i, _)| i);
    &s[start..]
}

/// The argument text after an opening parenthesis at `lines[li][col..]`,
/// up to the matching `)`, across lines; whitespace at the ends trimmed.
fn argument(lines: &[&str], li: usize, col: usize) -> String {
    let mut depth = 1usize;
    let mut out = String::new();
    let mut in_str = false;
    let mut escaped = false;
    let mut first = true;
    for line in &lines[li..] {
        let text = if first { &line[col..] } else { line };
        first = false;
        for c in text.chars() {
            if in_str {
                if escaped {
                    escaped = false;
                } else if c == '\\' {
                    escaped = true;
                } else if c == '"' {
                    in_str = false;
                }
            } else if c == '"' {
                in_str = true;
            } else if c == '(' {
                depth += 1;
            } else if c == ')' {
                depth -= 1;
                if depth == 0 {
                    return out.trim().to_string();
                }
            }
            out.push(c);
        }
        out.push('\n');
    }
    out.trim().to_string()
}

/// Every non-compliant bind in `text`, as `(line number, the line)`.
fn violations(text: &str) -> Vec<(usize, String)> {
    let needle = "bind";
    let lines: Vec<&str> = text.lines().collect();
    let mut out = Vec::new();
    for (li, line) in lines.iter().enumerate() {
        if line.trim_start().starts_with("//") {
            continue;
        }
        let mut from = 0;
        while let Some(off) = line[from..].find(needle) {
            let at = from + off;
            let end = at + needle.len();
            from = end;
            let before = &line[..at];
            let after = &line[end..];
            // A whole word.
            if after.chars().next().is_some_and(is_ident) {
                continue;
            }
            let receiver = if let Some(b) = before.strip_suffix("::") {
                last_ident(b)
            } else if before.ends_with('.') {
                ""
            } else {
                continue;
            };
            if UNIX.contains(&receiver) {
                continue;
            }
            // rustfmt ends a one-argument call spread over lines with a comma.
            let arg = argument(&lines, li, end + 1);
            let arg = arg.strip_suffix(',').unwrap_or(&arg).trim();
            let ok = after.starts_with('(') && ALLOWED.contains(&arg);
            if !ok {
                out.push((li + 1, line.trim().to_string()));
            }
        }
    }
    out
}

/// Every socket bind in the scanned directories binds `127.0.0.1:0` or
/// `[::1]:0`, as a literal. The failure lists each hit as `file:line`.
#[test]
fn test_servers_bind_only_literal_loopback_port_zero() {
    let root = repo_root();
    let mut files = Vec::new();
    for d in DIRS {
        rust_files(&root.join(d), &mut files);
    }
    assert!(
        files.len() > 20,
        "the scan found only {} Rust files: wrong root?",
        files.len()
    );
    let mut hits = Vec::new();
    for f in &files {
        let text = fs::read_to_string(f).unwrap_or_else(|e| panic!("{}: {e}", f.display()));
        for (n, line) in violations(&text) {
            let rel = f.strip_prefix(&root).unwrap_or(f);
            hits.push(format!("{}:{n}: {line}", rel.display()));
        }
    }
    assert!(
        hits.is_empty(),
        "socket binds that are not the literal \"127.0.0.1:0\" or \"[::1]:0\" (E1b R17, T8):\n{}",
        hits.join("\n")
    );
}

/// The scan itself: what it flags and what it lets through. The bind
/// lines are built at run time so this file holds none.
#[test]
fn the_scan_flags_what_it_should() {
    let b = "bind";
    let flagged = [
        format!("let l = TcpListener::{b}(&addr)?;"),
        format!("let l = std::net::TcpListener::{b}(\"0.0.0.0:0\").unwrap();"),
        format!("let l = TcpListener::{b}(\"127.0.0.1:8080\").unwrap();"),
        format!("let l = TcpListener::{b}(\"localhost:0\").unwrap();"),
        format!("let s = UdpSocket::{b}(\"127.0.0.1:0\".to_string()).unwrap();"),
        format!("let l = TcpListener::{b}((\"127.0.0.1\", 0)).unwrap();"),
        format!("let l = [\"127.0.0.1:0\"].map(TcpListener::{b});"),
        format!("sock.{b}(&addr)?;"),
    ];
    for line in &flagged {
        assert_eq!(violations(line).len(), 1, "must be flagged: {line}");
    }
    let allowed = [
        format!("let l = TcpListener::{b}(\"127.0.0.1:0\").expect(\"{b}\");"),
        format!("let l = std::net::TcpListener::{b}(\"[::1]:0\")?;"),
        format!("let l = TcpListener::{b}(\n    \"127.0.0.1:0\",\n)?;"),
        format!("drop(UnixListener::{b}(&sock).expect(\"stale\"));"),
        format!("let d = std::os::unix::net::UnixDatagram::{b}(&p)?;"),
        format!("// TcpListener::{b}(&addr) in a comment"),
        format!("fn re{b}(x: u8) {{}} re{b}(3);"),
        format!("let {b}ing = 1; let x = {b}ing;"),
        format!("// the sandbox refuses the {b}"),
    ];
    for text in &allowed {
        assert_eq!(violations(text), Vec::new(), "must pass: {text}");
    }
}

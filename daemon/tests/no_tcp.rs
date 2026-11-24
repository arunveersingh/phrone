//! specs/D1 R5 (no TCP; decision 051 §2, threat model T8): `phroned`
//! opens no TCP or UDP socket. Source scan of `daemon/src`, `core/src` and
//! `sys/src`, and the dependency tree has no HTTP server or async runtime.
//!
//! These are guards: they pass on the skeleton and must keep passing.

use std::path::{Path, PathBuf};

fn rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap_or_else(|e| panic!("read_dir {}: {e}", dir.display())) {
        let p = e.expect("entry").path();
        if p.is_dir() {
            rs_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

#[test]
fn source_has_no_tcp_or_udp() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut files = Vec::new();
    for d in ["daemon/src", "core/src", "sys/src"] {
        rs_files(&root.join(d), &mut files);
    }
    assert!(files.len() >= 10, "scanned too few files: {files:?}");
    // Review L5: also nix INET use (`AddressFamily::Inet` / `Inet6`,
    // `SockaddrIn` / `SockaddrIn6`, an inet family passed to `socket(`).
    let banned = [
        "TcpListener",
        "TcpStream",
        "UdpSocket",
        "std::net::",
        "AddressFamily::Inet",
        "SockaddrIn",
        "AF_INET",
        "PF_INET",
        "SocketAddrV4",
        "SocketAddrV6",
        "Ipv4Addr",
        "Ipv6Addr",
    ];
    let mut hits = Vec::new();
    for f in &files {
        let text = std::fs::read_to_string(f).expect("read");
        for (n, line) in text.lines().enumerate() {
            // `std::net::Shutdown` is not a socket; it is the only
            // `std::net` item a Unix-socket program needs. Only that
            // occurrence is exempt, not the rest of its line (review L5).
            let line_rest = line.replace("std::net::Shutdown", "");
            for b in banned {
                if line_rest.contains(b) {
                    hits.push(format!("{}:{}: {}", f.display(), n + 1, line.trim()));
                }
            }
        }
        // A `socket(` call whose (possibly multi-line) arguments name an
        // inet family.
        let flat: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let mut at = 0;
        while let Some(i) = flat[at..].find("socket(") {
            let start = at + i;
            let window: String = flat[start..].chars().take(200).collect();
            if window.contains("Inet") || window.contains("INET") {
                hits.push(format!("{}: inet socket( call: {window}", f.display()));
            }
            at = start + "socket(".len();
        }
    }
    assert!(
        hits.is_empty(),
        "TCP/UDP in the daemon or core:\n{}",
        hits.join("\n")
    );
}

#[test]
fn dependency_tree_has_no_http_server() {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
    let out = std::process::Command::new(cargo)
        .args([
            "tree",
            "-p",
            "phroned",
            "--offline",
            "-e",
            "normal,build",
            "--prefix",
            "none",
            "--manifest-path",
        ])
        .arg(&manifest)
        .output()
        .expect("run cargo tree");
    assert!(
        out.status.success(),
        "cargo tree failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let tree = String::from_utf8_lossy(&out.stdout);
    assert!(
        tree.contains("phroned"),
        "unexpected cargo tree output:\n{tree}"
    );
    let banned = [
        "hyper",
        "tokio",
        "axum",
        "tiny_http",
        "mio",
        "actix",
        "warp",
        "async-std",
        "reqwest",
        "ureq",
    ];
    let mut hits = Vec::new();
    for line in tree.lines() {
        let name = line.split_whitespace().next().unwrap_or("");
        if banned.contains(&name) {
            hits.push(line.to_string());
        }
    }
    assert!(
        hits.is_empty(),
        "network crates in phroned's tree: {hits:?}"
    );
}

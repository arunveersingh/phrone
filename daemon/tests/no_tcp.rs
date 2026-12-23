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
        // specs/E1b R15: the local model client, by name, and nothing else.
        if tcp_exempt(&root, f) {
            continue;
        }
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

// ---------------------------------------------------------------- specs/E1b R15

// specs/E1b R15 (decision 071 §3): `source_has_no_tcp_or_udp` exempts one
// file, the local model client, by its path from the workspace root. The
// implementer wires `tcp_exempt` into that scan (skip a file when
// `tcp_exempt(&root, f)`); every other file keeps every ban, and no
// assertion of the scan is removed. Added by the E1b test author.
const TCP_EXEMPT: &[&str] = &["daemon/src/local.rs"];

/// Whether `file` (found under `root`) is the R15 exemption.
fn tcp_exempt(root: &Path, file: &Path) -> bool {
    file.strip_prefix(root)
        .ok()
        .and_then(|r| r.to_str())
        .is_some_and(|r| TCP_EXEMPT.contains(&r))
}

/// specs/E1b R15: the exemption names exactly `daemon/src/local.rs`, by
/// its full path: no other file, no look-alike.
#[test]
fn e1b_r15_exemption_names_exactly_the_local_client() {
    assert_eq!(TCP_EXEMPT, &["daemon/src/local.rs"]);
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    assert!(tcp_exempt(&root, &root.join("daemon/src/local.rs")));
    for other in [
        "daemon/src/lib.rs",
        "daemon/src/writer.rs",
        "daemon/src/local_extra.rs",
        "daemon/src/sub/local.rs",
        "daemon/tests/local.rs",
        "core/src/local.rs",
        "core/src/model.rs",
        "core/src/provider.rs",
        "sys/src/local.rs",
    ] {
        assert!(
            !tcp_exempt(&root, &root.join(other)),
            "{other} is not exempt"
        );
    }
}

/// specs/E1b R15: the scan of `source_has_no_tcp_or_udp` uses the named
/// exemption (and so still scans every other file).
#[test]
fn e1b_r15_scan_uses_the_named_exemption() {
    let me = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/no_tcp.rs"))
        .expect("read no_tcp.rs");
    let start = me
        .find("fn source_has_no_tcp_or_udp")
        .expect("the scan test");
    let body = &me[start..];
    let end = body.find("\n}\n").expect("end of the scan test");
    let body = &body[..end];
    assert!(
        body.contains("tcp_exempt("),
        "the scan must skip files only through `tcp_exempt`"
    );
    for d in ["\"daemon/src\"", "\"core/src\"", "\"sys/src\""] {
        assert!(body.contains(d), "the scan still covers {d}");
    }
}

/// specs/E1b R15, R6, R7: the exempt file opens TCP only as R6's client:
/// one connect, in a function that calls `loopback(` first; no listener,
/// no UDP, no name resolution, no environment variable read.
#[test]
fn e1b_r15_local_client_connects_only_through_loopback() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/local.rs");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("R15: {} must exist: {e}", path.display()));
    assert!(text.contains("fn loopback("), "R6's check lives here");
    for banned in [
        "TcpListener",
        "UdpSocket",
        "ToSocketAddrs",
        "to_socket_addrs",
        "lookup_host",
        "std::env",
        "env::var",
        "unsafe",
    ] {
        assert!(!text.contains(banned), "{banned} in daemon/src/local.rs");
    }
    let connects: Vec<usize> = text
        .match_indices("TcpStream::connect")
        .map(|(i, _)| i)
        .collect();
    assert_eq!(connects.len(), 1, "exactly one place connects");
    let at = connects[0];
    let f = text[..at].rfind("fn ").expect("the connecting function");
    assert!(
        text[f..at].contains("loopback("),
        "the connect must come after R6's `loopback(` check in its function:\n{}",
        &text[f..at]
    );
}

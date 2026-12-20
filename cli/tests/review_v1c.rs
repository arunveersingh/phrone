//! specs/V1c review M1 (regression test written before the fix): a prompt
//! refusal keeps its text (R3); it is never labelled a timeout.
//!
//! One failure of `m1_decisions_refusal_is_not_a_timeout` was seen in the
//! first full-package run after the fix; its message was not kept, and 28
//! full-package and 33 single runs did not repeat it. The fake daemon was
//! then hardened (retries an interrupted read; reads the body before it
//! closes), the two weaknesses that could close the socket early.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

fn refusing_daemon(mut s: UnixStream) {
    std::thread::spawn(move || {
        s.set_read_timeout(Some(Duration::from_secs(5))).ok();
        let mut got = Vec::new();
        let mut b = [0u8; 1024];
        // The request head, then its body (by Content-Length), so the
        // socket closes with nothing unread; an interrupted read is retried.
        let need = loop {
            if let Some(i) = got.windows(4).position(|w| w == b"\r\n\r\n") {
                let head = String::from_utf8_lossy(&got[..i]).to_ascii_lowercase();
                let len = head
                    .lines()
                    .find_map(|l| l.strip_prefix("content-length:"))
                    .and_then(|v| v.trim().parse::<usize>().ok())
                    .unwrap_or(0);
                break i + 4 + len;
            }
            match s.read(&mut b) {
                Ok(0) => return,
                Ok(n) => got.extend_from_slice(&b[..n]),
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(_) => return,
            }
        };
        while got.len() < need {
            match s.read(&mut b) {
                Ok(0) => return,
                Ok(n) => got.extend_from_slice(&b[..n]),
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(_) => return,
            }
        }
        let body =
            r#"{"type":"https://phrone.dev/problems/forbidden","title":"forbidden","status":403}"#;
        let a = format!(
            "HTTP/1.1 403 Forbidden\r\nContent-Type: application/problem+json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let _ = s.write_all(a.as_bytes());
    });
}

#[test]
fn m1_decisions_refusal_is_not_a_timeout() {
    let (c, d) = UnixStream::pair().expect("pair");
    refusing_daemon(d);
    let e =
        phrone_cli::decisions::call_on(c, "/v0/decisions", Instant::now() + Duration::from_secs(5))
            .expect_err("refused");
    assert!(e.starts_with("refused: 403"), "{e:?}");
    assert!(!e.contains("timed out"), "{e:?}");
}

#[test]
fn m1_extract_refusal_is_not_a_timeout() {
    let (c, d) = UnixStream::pair().expect("pair");
    refusing_daemon(d);
    let e = phrone_cli::extract::call_on(c, b"{}", Instant::now() + Duration::from_secs(5))
        .expect_err("refused");
    assert!(e.starts_with("refused: 403"), "{e:?}");
    assert!(!e.contains("timed out"), "{e:?}");
}

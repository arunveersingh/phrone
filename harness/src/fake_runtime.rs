//! A fake local model runtime on loopback (specs/E1b R17): it answers
//! `POST /v1/chat/completions` with a canned completion, so the harness
//! runs mode local without a model. It binds only `127.0.0.1:0`
//! (`tests/loopback_only.rs` checks the literal) and reads nothing but the
//! requests sent to it.

use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

use serde_json::{Value, json};

/// The answer function: the prompt (`messages[0].content`) in, the
/// completion's content out.
type Answer = dyn Fn(&str) -> String + Send + Sync;

/// A running fake runtime. Dropped, it stops.
pub struct FakeRuntime {
    addr: SocketAddr,
    requests: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl FakeRuntime {
    /// Start on `127.0.0.1:0`, answering each request with `answer`.
    pub fn start(
        answer: impl Fn(&str) -> String + Send + Sync + 'static,
    ) -> io::Result<FakeRuntime> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let addr = listener.local_addr()?;
        let requests = Arc::new(AtomicUsize::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let answer: Arc<Answer> = Arc::new(answer);
        let (n, halt) = (Arc::clone(&requests), Arc::clone(&stop));
        let thread = std::thread::Builder::new()
            .name("fake-runtime".into())
            .spawn(move || {
                for conn in listener.incoming() {
                    if halt.load(Ordering::SeqCst) {
                        break;
                    }
                    let Ok(s) = conn else { continue };
                    if serve(s, answer.as_ref()) {
                        n.fetch_add(1, Ordering::SeqCst);
                    }
                }
            })?;
        Ok(FakeRuntime {
            addr,
            requests,
            stop,
            thread: Some(thread),
        })
    }

    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// Requests answered so far.
    pub fn requests(&self) -> usize {
        self.requests.load(Ordering::SeqCst)
    }
}

impl Drop for FakeRuntime {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Wake the blocking accept so it sees the flag.
        let _ = TcpStream::connect(self.addr);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Serve one connection; true when a request was read and answered.
fn serve(mut s: TcpStream, answer: &Answer) -> bool {
    let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
    let Some(body) = read_request(&mut s) else {
        return false;
    };
    let prompt = serde_json::from_slice::<Value>(&body)
        .ok()
        .and_then(|v| v["messages"][0]["content"].as_str().map(str::to_string))
        .unwrap_or_default();
    let reply =
        json!({"choices": [{"message": {"role": "assistant", "content": answer(&prompt)}}]})
            .to_string();
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        reply.len()
    );
    s.write_all(head.as_bytes())
        .and_then(|()| s.write_all(reply.as_bytes()))
        .is_ok()
}

/// The body of one request with a `Content-Length` head.
fn read_request(s: &mut TcpStream) -> Option<Vec<u8>> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 8192];
    let head_end = loop {
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i + 4;
        }
        let n = s.read(&mut chunk).ok()?;
        if n == 0 || buf.len() > 64 * 1024 {
            return None;
        }
        buf.extend_from_slice(&chunk[..n]);
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).to_ascii_lowercase();
    let len: usize = head
        .lines()
        .find_map(|l| l.strip_prefix("content-length:"))
        .and_then(|v| v.trim().parse().ok())?;
    while buf.len() < head_end + len {
        let n = s.read(&mut chunk).ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&chunk[..n]);
    }
    Some(buf[head_end..head_end + len].to_vec())
}

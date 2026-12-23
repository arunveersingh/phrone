//! A fake model runtime for the E1b tests (specs/E1b R17; design "fake
//! runtime"): a loopback HTTP server on `127.0.0.1:0` (or `[::1]:0`) that
//! answers `POST /v1/chat/completions` with canned replies, as Ollama or the
//! llama.cpp server would. It records every request and every accepted
//! connection. Tests may use `std::net` (the no_tcp scan covers `src/`
//! only); nothing here reaches beyond loopback.
//!
//! Written by the test author (tests first). Not the harness's
//! `fake_runtime.rs` (design), which the implementer writes for S19.

#![allow(dead_code)]

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

/// One request the fake received.
#[derive(Clone, Debug)]
pub struct Seen {
    /// Request line and headers, as sent (CRLF kept).
    pub head: String,
    pub body: Vec<u8>,
}

impl Seen {
    pub fn request_line(&self) -> &str {
        self.head.split("\r\n").next().unwrap_or("")
    }
    /// Header value, name compared case-insensitively.
    pub fn header(&self, name: &str) -> Option<String> {
        self.head.split("\r\n").skip(1).find_map(|l| {
            let (k, v) = l.split_once(':')?;
            k.trim()
                .eq_ignore_ascii_case(name)
                .then(|| v.trim().to_string())
        })
    }
    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or_else(|e| {
            panic!(
                "request body is not JSON ({e}): {}",
                String::from_utf8_lossy(&self.body)
            )
        })
    }
    /// `messages[0].content`, the prompt.
    pub fn prompt(&self) -> String {
        self.json()["messages"][0]["content"]
            .as_str()
            .unwrap_or("")
            .to_string()
    }
}

/// How the fake answers one request.
#[derive(Clone, Debug)]
pub struct Reply {
    pub status: u16,
    pub body: Vec<u8>,
    /// `Some(n)`: `Transfer-Encoding: chunked`, chunks of `n` bytes.
    pub chunked: Option<usize>,
    /// Wait this long before answering.
    pub delay: Duration,
    /// Wait until `Fake::release` (at most 30 s) before answering.
    pub held: bool,
    /// Write the answer bytes this far apart (head and body).
    pub drip: Option<Duration>,
    pub headers: Vec<String>,
    /// Announce this `Content-Length` instead of the body's length.
    pub claimed_length: Option<usize>,
    /// Neither `Content-Length` nor chunked: the body runs to the close.
    pub to_close: bool,
    /// `Some(bytes)`: send exactly these bytes (status line, headers and
    /// body as given), ignoring every framing field above.
    pub whole: Option<Vec<u8>>,
    /// `Some((n, d))`: write the first `n` bytes, wait `d`, then the rest.
    pub pause_after: Option<(usize, Duration)>,
}

impl Reply {
    /// `200` with an OpenAI-shaped completion whose message is `content`.
    pub fn content(content: &str) -> Reply {
        Reply::raw(200, completion(content))
    }
    pub fn raw(status: u16, body: Vec<u8>) -> Reply {
        Reply {
            status,
            body,
            chunked: None,
            delay: Duration::ZERO,
            held: false,
            drip: None,
            headers: Vec::new(),
            claimed_length: None,
            to_close: false,
            whole: None,
            pause_after: None,
        }
    }
    /// An answer of exactly these bytes, written as given.
    pub fn bytes(whole: Vec<u8>) -> Reply {
        let mut r = Reply::raw(200, Vec::new());
        r.whole = Some(whole);
        r
    }
    pub fn pause_after(mut self, n: usize, d: Duration) -> Reply {
        self.pause_after = Some((n, d));
        self
    }
    pub fn until_close(mut self) -> Reply {
        self.to_close = true;
        self
    }
    pub fn chunked(mut self, n: usize) -> Reply {
        self.chunked = Some(n);
        self
    }
    pub fn delay(mut self, d: Duration) -> Reply {
        self.delay = d;
        self
    }
    pub fn held(mut self) -> Reply {
        self.held = true;
        self
    }
    pub fn drip(mut self, d: Duration) -> Reply {
        self.drip = Some(d);
        self
    }
    pub fn header(mut self, h: &str) -> Reply {
        self.headers.push(h.to_string());
        self
    }
}

/// An OpenAI chat-completions answer body whose message is `content`.
pub fn completion(content: &str) -> Vec<u8> {
    serde_json::to_vec(&json!({
        "id": "chatcmpl-fake",
        "object": "chat.completion",
        "created": 0,
        "model": "fake",
        "choices": [{
            "index": 0,
            "message": {"role": "assistant", "content": content},
            "finish_reason": "stop"
        }],
        "usage": {"prompt_tokens": 1, "completion_tokens": 1, "total_tokens": 2}
    }))
    .expect("json")
}

type Script = dyn Fn(&Seen) -> Reply + Send + Sync;

struct Inner {
    seen: Mutex<Vec<Seen>>,
    conns: AtomicUsize,
    stop: AtomicBool,
    gate: (Mutex<bool>, Condvar),
    script: Box<Script>,
}

/// A running fake runtime. Dropping it releases held answers and stops it.
pub struct Fake {
    pub port: u16,
    pub host: &'static str,
    inner: Arc<Inner>,
}

impl Fake {
    /// On `127.0.0.1:0`; each request is answered with `script(request)`.
    /// A refused bind fails the test with the reason (never a silent pass):
    /// a sandbox that refuses local binds (EPERM) must allow them for these
    /// tests (`sandbox.network.allowLocalBinding`), or they run outside it.
    pub fn start(script: impl Fn(&Seen) -> Reply + Send + Sync + 'static) -> Fake {
        Fake::start_on("127.0.0.1", script).unwrap_or_else(|e| {
            panic!(
                "the fake runtime cannot bind 127.0.0.1:0: {e} (kind {:?}); a sandbox that \
                 refuses local binds must allow them for the E1b tests (specs/E1b R17)",
                e.kind()
            )
        })
    }

    /// On `<host>:0`, `host` being `127.0.0.1` or `::1`. Only those two
    /// literal addresses are ever bound (`harness/tests/loopback_only.rs`).
    pub fn start_on(
        host: &'static str,
        script: impl Fn(&Seen) -> Reply + Send + Sync + 'static,
    ) -> std::io::Result<Fake> {
        let listener = match host {
            "127.0.0.1" => TcpListener::bind("127.0.0.1:0")?,
            "::1" => TcpListener::bind("[::1]:0")?,
            other => {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    format!("the fake runtime binds only 127.0.0.1 or ::1, not {other:?}"),
                ));
            }
        };
        let port = listener.local_addr()?.port();
        let inner = Arc::new(Inner {
            seen: Mutex::new(Vec::new()),
            conns: AtomicUsize::new(0),
            stop: AtomicBool::new(false),
            gate: (Mutex::new(false), Condvar::new()),
            script: Box::new(script),
        });
        let i = Arc::clone(&inner);
        std::thread::spawn(move || {
            for conn in listener.incoming() {
                if i.stop.load(Ordering::SeqCst) {
                    break;
                }
                let Ok(s) = conn else { continue };
                i.conns.fetch_add(1, Ordering::SeqCst);
                let i2 = Arc::clone(&i);
                std::thread::spawn(move || serve(&i2, s));
            }
        });
        Ok(Fake { port, host, inner })
    }

    /// Every request received so far.
    pub fn seen(&self) -> Vec<Seen> {
        self.inner.seen.lock().expect("lock").clone()
    }

    /// Connections accepted so far.
    pub fn connections(&self) -> usize {
        self.inner.conns.load(Ordering::SeqCst)
    }

    /// Wait until `n` requests have been received (false after `limit`).
    pub fn wait_requests(&self, n: usize, limit: Duration) -> bool {
        let end = Instant::now() + limit;
        while Instant::now() < end {
            if self.seen().len() >= n {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        self.seen().len() >= n
    }

    /// Let held answers go.
    pub fn release(&self) {
        let (m, c) = &self.inner.gate;
        *m.lock().expect("gate") = true;
        c.notify_all();
    }
}

impl Drop for Fake {
    fn drop(&mut self) {
        self.release();
        self.inner.stop.store(true, Ordering::SeqCst);
        let addr = if self.host.contains(':') {
            format!("[{}]:{}", self.host, self.port)
        } else {
            format!("{}:{}", self.host, self.port)
        };
        let _ = TcpStream::connect(addr);
    }
}

fn serve(i: &Inner, mut s: TcpStream) {
    let _ = s.set_read_timeout(Some(Duration::from_secs(10)));
    let mut raw = Vec::new();
    let mut b = [0u8; 1];
    while !raw.ends_with(b"\r\n\r\n") {
        match s.read(&mut b) {
            Ok(1) => raw.push(b[0]),
            _ => return,
        }
        if raw.len() > 64 * 1024 {
            return;
        }
    }
    let head = String::from_utf8_lossy(&raw).into_owned();
    let seen0 = Seen {
        head: head.clone(),
        body: Vec::new(),
    };
    let len: usize = seen0
        .header("content-length")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let mut body = vec![0u8; len];
    if s.read_exact(&mut body).is_err() {
        return;
    }
    let seen = Seen { head, body };
    i.seen.lock().expect("lock").push(seen.clone());
    let reply = (i.script)(&seen);
    if reply.held {
        let (m, c) = &i.gate;
        let g = m.lock().expect("gate");
        let _ = c
            .wait_timeout_while(g, Duration::from_secs(30), |open| !*open)
            .expect("gate");
    }
    if !reply.delay.is_zero() {
        std::thread::sleep(reply.delay);
    }
    let bytes = reply.whole.clone().unwrap_or_else(|| encode(&reply));
    if let (None, Some((n, d))) = (reply.drip, reply.pause_after) {
        let _ = s.set_nodelay(true);
        let n = n.min(bytes.len());
        if s.write_all(&bytes[..n]).and_then(|()| s.flush()).is_err() {
            return;
        }
        std::thread::sleep(d);
        let _ = s.write_all(&bytes[n..]);
    } else {
        match reply.drip {
            Some(d) => {
                for x in bytes {
                    if s.write_all(&[x]).is_err() {
                        return;
                    }
                    std::thread::sleep(d);
                }
            }
            None => {
                let _ = s.write_all(&bytes);
            }
        }
    }
    let _ = s.flush();
    let _ = s.shutdown(std::net::Shutdown::Write);
    // Let the client read to the end before the socket goes.
    let mut sink = [0u8; 256];
    let _ = s.set_read_timeout(Some(Duration::from_millis(500)));
    while let Ok(n) = s.read(&mut sink) {
        if n == 0 {
            break;
        }
    }
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        301 => "Moved Permanently",
        404 => "Not Found",
        500 => "Internal Server Error",
        503 => "Service Unavailable",
        _ => "Status",
    }
}

fn encode(r: &Reply) -> Vec<u8> {
    let mut head = format!("HTTP/1.1 {} {}\r\n", r.status, reason(r.status));
    head.push_str("Content-Type: application/json\r\n");
    head.push_str("Connection: close\r\n");
    for h in &r.headers {
        head.push_str(h);
        head.push_str("\r\n");
    }
    let mut out;
    match r.chunked {
        Some(n) => {
            head.push_str("Transfer-Encoding: chunked\r\n\r\n");
            out = head.into_bytes();
            for c in r.body.chunks(n.max(1)) {
                out.extend_from_slice(format!("{:x}\r\n", c.len()).as_bytes());
                out.extend_from_slice(c);
                out.extend_from_slice(b"\r\n");
            }
            out.extend_from_slice(b"0\r\n\r\n");
        }
        None if r.to_close => {
            head.push_str("\r\n");
            out = head.into_bytes();
            out.extend_from_slice(&r.body);
        }
        None => {
            let len = r.claimed_length.unwrap_or(r.body.len());
            head.push_str(&format!("Content-Length: {len}\r\n\r\n"));
            out = head.into_bytes();
            out.extend_from_slice(&r.body);
        }
    }
    out
}

/// The turns of a prompt: `(N, ROLE, text)` for every `[turn N] OWNER:` or
/// `[turn N] AGENT:` tag (R14), the text running to the next tag.
fn segments(p: &str) -> Vec<(u64, String, String)> {
    let mut tags: Vec<(usize, usize, u64, String)> = Vec::new();
    for (at, _) in p.match_indices("[turn ") {
        let rest = &p[at + "[turn ".len()..];
        let Some(close) = rest.find(']') else {
            continue;
        };
        let Ok(n) = rest[..close].trim().parse::<u64>() else {
            continue;
        };
        let after = &rest[close + 1..];
        let Some(colon) = after.find(':') else {
            continue;
        };
        let role = after[..colon].trim();
        if role != "OWNER" && role != "AGENT" {
            continue;
        }
        let text_at = at + "[turn ".len() + close + 1 + colon + 1;
        tags.push((at, text_at, n, role.to_string()));
    }
    let mut out = Vec::new();
    for (k, (_, text_at, n, role)) in tags.iter().enumerate() {
        let end = tags.get(k + 1).map_or(p.len(), |t| t.0);
        out.push((*n, role.clone(), p[*text_at..end].trim().to_string()));
    }
    out
}

/// The `[turn N]` number of the last turn of the prompt whose text starts
/// with `needle` (R14). Read back from the prompt, so the tests do not fix
/// how N is counted.
pub fn turn_no(prompt: &str, needle: &str) -> u64 {
    segments(prompt)
        .into_iter()
        .rev()
        .find(|(_, _, text)| text.starts_with(needle))
        .map(|(n, _, _)| n)
        .unwrap_or_else(|| panic!("no turn starting with {needle:?} in the prompt:\n{prompt}"))
}

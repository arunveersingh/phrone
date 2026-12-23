//! The loopback client for a local model runtime (specs/E1b R6–R8;
//! decision 071 §1–§3, §6; threat model T8).
//!
//! The one file `daemon/tests/no_tcp.rs` exempts (R15): it opens a TCP
//! connection, and only to `127.0.0.1` or `::1` (R6) at the configured
//! port. Hand-written HTTP/1.1 (decision 071 §1: no new dependency): one
//! `POST /v1/chat/completions` per call, a `Content-Length` request body,
//! `Connection: close`; no TLS, no redirects, no proxy, no environment
//! variable. The answer is read with `Content-Length`, chunked framing or
//! up to the close, at most `MAX_ANSWER` bytes of body.

use std::io::{self, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream};
use std::time::{Duration, Instant};

use phrone_core::provider::{ErrorKind, Provider, ProviderError};
use serde_json::{Value, json};

/// R8: each call ends within this (connect, send and receive together).
pub const CALL_LIMIT: Duration = Duration::from_secs(120);
/// R8: no call starts after this much of a run.
pub const LAST_START: Duration = Duration::from_secs(12 * 60 + 30);
/// R7: the answer body cap.
pub const MAX_ANSWER: usize = 1024 * 1024;
/// The answer's status line and headers together.
const MAX_HEAD: usize = 16 * 1024;

/// R6: the only addresses the client connects to: the literal `127.0.0.1`
/// or `::1`. No name is resolved; every other spelling is refused.
pub fn loopback(addr: &str) -> Option<IpAddr> {
    match addr {
        "127.0.0.1" => Some(IpAddr::V4(Ipv4Addr::LOCALHOST)),
        "::1" => Some(IpAddr::V6(Ipv6Addr::LOCALHOST)),
        _ => None,
    }
}

/// A local runtime serving the OpenAI-compatible chat completions API.
#[derive(Clone, Debug)]
pub struct LocalProvider {
    pub addr: String,
    pub port: u16,
    pub model: String,
    /// The whole call's time; production uses `CALL_LIMIT`.
    pub limit: Duration,
}

#[cfg(feature = "testing")]
static CONNECTED: std::sync::Mutex<Vec<SocketAddr>> = std::sync::Mutex::new(Vec::new());

/// Testing only (S19 case 2, R16): every address this process connected
/// to through the client, in order.
#[cfg(feature = "testing")]
pub fn connected() -> Vec<SocketAddr> {
    CONNECTED.lock().map(|v| v.clone()).unwrap_or_default()
}

fn err(kind: ErrorKind, m: impl Into<String>) -> ProviderError {
    ProviderError::of(kind, m)
}

fn timeout() -> ProviderError {
    err(ErrorKind::Timeout, "the local model did not answer in time")
}

/// An I/O error from the socket, as a provider error: a timed-out read or
/// write is `Timeout`.
fn io_err(what: &str, e: &io::Error) -> ProviderError {
    match e.kind() {
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut => timeout(),
        _ => err(ErrorKind::Other, format!("{what}: {e}")),
    }
}

/// specs/V1d: macOS refuses a socket timeout once the peer has closed
/// (EINVAL); such a socket cannot block, so the call goes on.
fn settle(r: io::Result<()>) -> io::Result<()> {
    match r {
        Err(e) if e.kind() == io::ErrorKind::InvalidInput => Ok(()),
        other => other,
    }
}

/// A socket with one deadline for every read and write.
struct Call {
    s: TcpStream,
    deadline: Instant,
}

impl Call {
    fn left(&self) -> Result<Duration, ProviderError> {
        let left = self.deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            Err(timeout())
        } else {
            Ok(left)
        }
    }

    fn send(&mut self, bytes: &[u8]) -> Result<(), ProviderError> {
        let mut done = 0;
        while done < bytes.len() {
            let left = self.left()?;
            settle(self.s.set_write_timeout(Some(left))).map_err(|e| io_err("send", &e))?;
            match self.s.write(&bytes[done..]) {
                Ok(0) => return Err(err(ErrorKind::Other, "send: connection closed")),
                Ok(n) => done += n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(io_err("send", &e)),
            }
        }
        Ok(())
    }

    /// One read into `buf`; `Ok(0)` at the close.
    fn recv(&mut self, buf: &mut [u8]) -> Result<usize, ProviderError> {
        loop {
            let left = self.left()?;
            settle(self.s.set_read_timeout(Some(left))).map_err(|e| io_err("receive", &e))?;
            match self.s.read(buf) {
                Ok(n) => return Ok(n),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(io_err("receive", &e)),
            }
        }
    }
}

/// Bytes read from the socket and not yet consumed.
struct Reader {
    call: Call,
    buf: Vec<u8>,
    eof: bool,
}

impl Reader {
    /// Read more; false at the close.
    fn fill(&mut self) -> Result<bool, ProviderError> {
        if self.eof {
            return Ok(false);
        }
        let mut chunk = [0u8; 8192];
        let n = self.call.recv(&mut chunk)?;
        if n == 0 {
            self.eof = true;
            return Ok(false);
        }
        self.buf.extend_from_slice(&chunk[..n]);
        Ok(true)
    }

    /// One line ending in CRLF, without it; `max` bounds its length.
    fn line(&mut self, max: usize, what: &str) -> Result<String, ProviderError> {
        loop {
            if let Some(i) = self.buf.windows(2).position(|w| w == b"\r\n") {
                let line: Vec<u8> = self.buf.drain(..i + 2).take(i).collect();
                return String::from_utf8(line)
                    .map_err(|_| err(ErrorKind::Other, format!("{what}: not text")));
            }
            if self.buf.len() > max {
                return Err(err(ErrorKind::Other, format!("{what}: line too long")));
            }
            if !self.fill()? {
                return Err(err(ErrorKind::Other, format!("{what}: connection closed")));
            }
        }
    }

    /// Exactly `n` more bytes.
    fn exact(&mut self, n: usize, what: &str) -> Result<Vec<u8>, ProviderError> {
        while self.buf.len() < n {
            if !self.fill()? {
                return Err(err(
                    ErrorKind::Other,
                    format!("{what}: connection closed early"),
                ));
            }
        }
        Ok(self.buf.drain(..n).collect())
    }
}

fn too_large() -> ProviderError {
    err(
        ErrorKind::TooLarge,
        "the local model's answer is over 1 MiB",
    )
}

/// The status and the headers (names lower-cased).
fn read_head(r: &mut Reader) -> Result<(u16, Vec<(String, String)>), ProviderError> {
    let status_line = r.line(MAX_HEAD, "status line")?;
    let mut parts = status_line.splitn(3, ' ');
    let version = parts.next().unwrap_or("");
    let code = parts.next().unwrap_or("");
    if !version.starts_with("HTTP/1.") || code.len() != 3 {
        return Err(err(
            ErrorKind::Other,
            format!("not an HTTP answer: {status_line:?}"),
        ));
    }
    let status: u16 = code
        .parse()
        .map_err(|_| err(ErrorKind::Other, format!("bad status: {status_line:?}")))?;
    let mut headers = Vec::new();
    let mut size = status_line.len();
    loop {
        let line = r.line(MAX_HEAD, "header")?;
        if line.is_empty() {
            break;
        }
        size += line.len() + 2;
        if size > MAX_HEAD {
            return Err(err(ErrorKind::Other, "the answer's headers are too large"));
        }
        let (name, value) = line
            .split_once(':')
            .ok_or_else(|| err(ErrorKind::Other, format!("bad header: {line:?}")))?;
        headers.push((name.trim().to_ascii_lowercase(), value.trim().to_string()));
    }
    Ok((status, headers))
}

fn header<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(n, _)| n == name)
        .map(|(_, v)| v.as_str())
}

/// The body, by its framing, at most `MAX_ANSWER` bytes.
fn read_body(r: &mut Reader, headers: &[(String, String)]) -> Result<Vec<u8>, ProviderError> {
    if let Some(te) = header(headers, "transfer-encoding") {
        if !te.eq_ignore_ascii_case("chunked") {
            return Err(err(
                ErrorKind::Other,
                format!("unsupported transfer-encoding {te:?}"),
            ));
        }
        let mut body = Vec::new();
        loop {
            let size_line = r.line(1024, "chunk size")?;
            let hex = size_line.split(';').next().unwrap_or("").trim();
            let n = usize::from_str_radix(hex, 16)
                .map_err(|_| err(ErrorKind::Other, format!("bad chunk size {size_line:?}")))?;
            if n == 0 {
                // Trailers, up to the empty line.
                while !r.line(MAX_HEAD, "trailer")?.is_empty() {}
                return Ok(body);
            }
            if body.len().saturating_add(n) > MAX_ANSWER {
                return Err(too_large());
            }
            body.extend(r.exact(n, "chunk")?);
            if !r.exact(2, "chunk end")?.eq(b"\r\n") {
                return Err(err(ErrorKind::Other, "chunk not followed by CRLF"));
            }
        }
    }
    if let Some(cl) = header(headers, "content-length") {
        let n: usize = cl
            .parse()
            .map_err(|_| err(ErrorKind::Other, format!("bad content-length {cl:?}")))?;
        if n > MAX_ANSWER {
            return Err(too_large());
        }
        return r.exact(n, "body");
    }
    // Neither: the body runs to the close.
    loop {
        if r.buf.len() > MAX_ANSWER {
            return Err(too_large());
        }
        if !r.fill()? {
            return Ok(std::mem::take(&mut r.buf));
        }
    }
}

/// `choices[0].message.content` of a completion.
fn content_of(body: &[u8]) -> Result<String, ProviderError> {
    let v: Value = serde_json::from_slice(body)
        .map_err(|e| err(ErrorKind::Other, format!("the answer is not JSON: {e}")))?;
    v.get("choices")
        .and_then(|c| c.get(0))
        .and_then(|c| c.get("message"))
        .and_then(|m| m.get("content"))
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| {
            err(
                ErrorKind::Other,
                "the answer has no choices[0].message.content",
            )
        })
}

impl Provider for LocalProvider {
    fn complete(&self, prompt: &str) -> Result<String, ProviderError> {
        let deadline = Instant::now() + self.limit;
        let Some(ip) = loopback(&self.addr) else {
            return Err(err(
                ErrorKind::Refused,
                format!("{:?} is not 127.0.0.1 or ::1", self.addr),
            ));
        };
        let to = SocketAddr::new(ip, self.port);
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(timeout());
        }
        #[cfg(feature = "testing")]
        if let Ok(mut v) = CONNECTED.lock() {
            v.push(to);
        }
        let s = TcpStream::connect_timeout(&to, left).map_err(|e| io_err("connect", &e))?;
        let mut call = Call { s, deadline };

        let body = json!({
            "model": self.model,
            "messages": [{"role": "user", "content": prompt}],
            "temperature": 0,
            "stream": false,
        })
        .to_string();
        let host = match ip {
            IpAddr::V4(_) => format!("127.0.0.1:{}", self.port),
            IpAddr::V6(_) => format!("[::1]:{}", self.port),
        };
        let head = format!(
            "POST /v1/chat/completions HTTP/1.1\r\nHost: {host}\r\nContent-Type: application/json\r\nAccept: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        let mut request = head.into_bytes();
        request.extend_from_slice(body.as_bytes());
        call.send(&request)?;

        let mut r = Reader {
            call,
            buf: Vec::new(),
            eof: false,
        };
        let (status, headers) = read_head(&mut r)?;
        if status != 200 {
            return Err(err(
                ErrorKind::Http,
                format!("the local model answered HTTP {status}"),
            ));
        }
        let body = read_body(&mut r, &headers)?;
        content_of(&body)
    }
}

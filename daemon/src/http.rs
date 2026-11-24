//! Minimal HTTP/1.1 request reader and response writer (specs/D1 R4,
//! design §1). Bodies need `Content-Length`; chunked bodies, a head over
//! 16 KiB and a body over 1 MiB are refused before the body is read.

use std::io::{self, Read, Write};

/// Largest request head, request line and headers with the blank line (R4).
pub const MAX_HEAD: usize = 16 * 1024;
/// Largest request body (R4).
pub const MAX_BODY: usize = 1024 * 1024;

/// One request.
#[derive(Clone, Debug)]
pub struct Request {
    pub method: String,
    /// The request target as sent (path and query).
    pub target: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Request {
    /// The path, without the query.
    pub fn path(&self) -> &str {
        self.target.split('?').next().unwrap_or("")
    }

    /// Every value of the header `name` (case-insensitive).
    pub fn values(&self, name: &str) -> Vec<&str> {
        self.headers
            .iter()
            .filter(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
            .collect()
    }

    /// The client asked to close the connection after this response.
    pub fn wants_close(&self) -> bool {
        self.values("connection")
            .iter()
            .any(|v| v.split(',').any(|t| t.trim().eq_ignore_ascii_case("close")))
    }
}

/// A request refused while reading it; the connection closes after the
/// response, since the next request's start is unknown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    pub status: u16,
    /// The problem type (and the `health` counter).
    pub kind: &'static str,
    pub detail: String,
}

/// Why no request was read.
#[derive(Debug)]
pub enum ReadError {
    /// End of stream before any byte of a request.
    Closed,
    /// Nothing arrived within the read timeout (R4 idle).
    Idle,
    /// End of stream or an error in the middle of a request.
    Broken(io::Error),
    Refused(Refusal),
}

fn refuse(status: u16, kind: &'static str, detail: impl Into<String>) -> ReadError {
    ReadError::Refused(Refusal {
        status,
        kind,
        detail: detail.into(),
    })
}

/// Reads requests one after another from one connection (keep-alive).
pub struct Reader<R> {
    inner: R,
    buf: Vec<u8>,
}

impl<R: Read> Reader<R> {
    pub fn new(inner: R) -> Reader<R> {
        Reader {
            inner,
            buf: Vec::new(),
        }
    }

    /// Read more bytes into the buffer; `Ok(0)` at end of stream.
    fn fill(&mut self) -> Result<usize, ReadError> {
        let mut chunk = [0u8; 8192];
        loop {
            match self.inner.read(&mut chunk) {
                Ok(n) => {
                    self.buf.extend_from_slice(&chunk[..n]);
                    return Ok(n);
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    ) =>
                {
                    return Err(ReadError::Idle);
                }
                Err(e) => return Err(ReadError::Broken(e)),
            }
        }
    }

    /// The next request, or why there is none.
    pub fn read_request(&mut self) -> Result<Request, ReadError> {
        let head_len = loop {
            if let Some(i) = find(&self.buf, b"\r\n\r\n") {
                let len = i + 4;
                if len > MAX_HEAD {
                    return Err(head_too_large());
                }
                break len;
            }
            if self.buf.len() >= MAX_HEAD {
                return Err(head_too_large());
            }
            let was_empty = self.buf.is_empty();
            if self.fill()? == 0 {
                return Err(if was_empty {
                    ReadError::Closed
                } else {
                    ReadError::Broken(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "end of stream inside a request head",
                    ))
                });
            }
        };
        let head: Vec<u8> = self.buf.drain(..head_len).collect();
        let (method, target, headers) = parse_head(&head[..head_len - 4])?;
        let len = body_length(&method, &headers)?;
        while self.buf.len() < len {
            if self.fill()? == 0 {
                return Err(ReadError::Broken(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "end of stream inside a request body",
                )));
            }
        }
        let body: Vec<u8> = self.buf.drain(..len).collect();
        Ok(Request {
            method,
            target,
            headers,
            body,
        })
    }
}

fn head_too_large() -> ReadError {
    refuse(
        431,
        "head-too-large",
        format!("the request head is over {MAX_HEAD} bytes"),
    )
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

type Head = (String, String, Vec<(String, String)>);

fn parse_head(head: &[u8]) -> Result<Head, ReadError> {
    let bad = |d: &str| refuse(400, "bad-request", d.to_string());
    let text = std::str::from_utf8(head).map_err(|_| bad("the request head is not UTF-8"))?;
    let mut lines = text.split("\r\n");
    let line = lines.next().unwrap_or("");
    let parts: Vec<&str> = line.split(' ').collect();
    let [method, target, version] = parts.as_slice() else {
        return Err(bad("malformed request line"));
    };
    if method.is_empty() || !method.bytes().all(|b| b.is_ascii_uppercase()) {
        return Err(bad("malformed method"));
    }
    if !target.starts_with('/') || !target.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(bad("malformed request target"));
    }
    if *version != "HTTP/1.1" {
        return Err(bad("only HTTP/1.1 is served"));
    }
    let mut headers = Vec::new();
    for l in lines {
        if l.starts_with([' ', '\t']) {
            return Err(bad("folded header lines are not accepted"));
        }
        let Some((name, value)) = l.split_once(':') else {
            return Err(bad("malformed header line"));
        };
        let token = |b: u8| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b);
        if name.is_empty() || !name.bytes().all(token) {
            return Err(bad("malformed header name"));
        }
        let value = value.trim_matches([' ', '\t']);
        if value.chars().any(|c| c.is_control() && c != '\t') {
            return Err(bad("control character in a header value"));
        }
        headers.push((name.to_string(), value.to_string()));
    }
    Ok((method.to_string(), target.to_string(), headers))
}

/// The body length from `Content-Length` (R4): required for requests that
/// carry a body, refused when chunked or over the limit.
fn body_length(method: &str, headers: &[(String, String)]) -> Result<usize, ReadError> {
    let named = |n: &str| -> Vec<&str> {
        headers
            .iter()
            .filter(|(k, _)| k.eq_ignore_ascii_case(n))
            .map(|(_, v)| v.as_str())
            .collect()
    };
    if !named("transfer-encoding").is_empty() {
        return Err(refuse(
            411,
            "length-required",
            "Transfer-Encoding is not accepted; send Content-Length",
        ));
    }
    let cl = named("content-length");
    match cl.as_slice() {
        [] if matches!(method, "GET" | "HEAD" | "DELETE" | "OPTIONS") => Ok(0),
        [] => Err(refuse(411, "length-required", "Content-Length is required")),
        [v] => {
            if v.is_empty() || !v.bytes().all(|b| b.is_ascii_digit()) {
                return Err(refuse(400, "bad-request", "malformed Content-Length"));
            }
            // Digits only, so a parse failure is an overflow: too large.
            match v.parse::<u64>() {
                Ok(n) if n <= MAX_BODY as u64 => Ok(n as usize),
                _ => Err(refuse(
                    413,
                    "body-too-large",
                    format!("the body is over {MAX_BODY} bytes"),
                )),
            }
        }
        _ => Err(refuse(400, "bad-request", "more than one Content-Length")),
    }
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        201 => "Created",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        409 => "Conflict",
        411 => "Length Required",
        413 => "Content Too Large",
        422 => "Unprocessable Content",
        431 => "Request Header Fields Too Large",
        500 => "Internal Server Error",
        503 => "Service Unavailable",
        _ => "Unknown",
    }
}

/// Write one response; every response carries `Phrone-Api-Version: 0` (R4).
pub fn write_response(
    w: &mut impl Write,
    status: u16,
    content_type: &str,
    body: &[u8],
    close: bool,
) -> io::Result<()> {
    let mut out = format!(
        "HTTP/1.1 {status} {}\r\nPhrone-Api-Version: 0\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\n",
        reason(status),
        body.len()
    );
    if close {
        out.push_str("Connection: close\r\n");
    }
    out.push_str("\r\n");
    let mut bytes = out.into_bytes();
    bytes.extend_from_slice(body);
    w.write_all(&bytes)?;
    w.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(bytes: &[u8]) -> Result<Request, ReadError> {
        Reader::new(bytes).read_request()
    }

    fn refused(bytes: &[u8]) -> (u16, &'static str) {
        match read(bytes) {
            Err(ReadError::Refused(r)) => (r.status, r.kind),
            other => panic!("expected a refusal, got {other:?}"),
        }
    }

    #[test]
    fn two_requests_on_one_stream() {
        let mut r = Reader::new(
            &b"GET /v0/health?x=1 HTTP/1.1\r\nHost: a\r\n\r\nPOST /v0/turns HTTP/1.1\r\nContent-Length: 2\r\n\r\n{}"[..],
        );
        let a = r.read_request().expect("first");
        assert_eq!((a.method.as_str(), a.path()), ("GET", "/v0/health"));
        let b = r.read_request().expect("second");
        assert_eq!(b.body, b"{}");
        assert!(matches!(r.read_request(), Err(ReadError::Closed)));
    }

    #[test]
    fn refusals() {
        assert_eq!(
            refused(b"POST / HTTP/1.1\r\n\r\n"),
            (411, "length-required")
        );
        assert_eq!(
            refused(b"POST / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n"),
            (411, "length-required")
        );
        assert_eq!(
            refused(b"POST / HTTP/1.1\r\nContent-Length: 1048577\r\n\r\n"),
            (413, "body-too-large")
        );
        assert_eq!(
            refused(b"POST / HTTP/1.1\r\nContent-Length: 99999999999999999999999\r\n\r\n"),
            (413, "body-too-large")
        );
        assert_eq!(
            refused(b"POST / HTTP/1.1\r\nContent-Length: 1\r\nContent-Length: 1\r\n\r\n"),
            (400, "bad-request")
        );
        assert_eq!(refused(b"GET / HTTP/1.0\r\n\r\n"), (400, "bad-request"));
        assert_eq!(
            refused(b"GET / HTTP/1.1\r\n folded\r\n\r\n"),
            (400, "bad-request")
        );
        let mut big = b"GET / HTTP/1.1\r\nX: ".to_vec();
        big.extend(std::iter::repeat_n(b'a', MAX_HEAD));
        big.extend_from_slice(b"\r\n\r\n");
        assert_eq!(refused(&big), (431, "head-too-large"));
    }

    #[test]
    fn head_of_exactly_the_limit_is_read() {
        let mut h = b"GET / HTTP/1.1\r\nX: ".to_vec();
        let pad = MAX_HEAD - h.len() - 4;
        h.extend(std::iter::repeat_n(b'a', pad));
        h.extend_from_slice(b"\r\n\r\n");
        assert_eq!(h.len(), MAX_HEAD);
        assert!(read(&h).is_ok());
        h.insert(20, b'a');
        assert_eq!(refused(&h), (431, "head-too-large"));
    }
}

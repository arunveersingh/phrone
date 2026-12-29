//! The owner route (specs/R1a R11–R17; decisions 051 §1, 065 §1, 068;
//! threat T4): a Unix socket apart from the API socket, where one presence
//! check opens one session for one purpose. Requests are one JSON object
//! per line each way; every operation runs on the writer (R16).

use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use phrone_core::review::{Choice, QuestionChoice};
use phrone_sys::presence::Presence;
use serde_json::{Value, json};

use crate::writer::{Job, OwnerOp};

/// R9, R1s: the presence check waits at most this long.
pub const PRESENCE_LIMIT: Duration = Duration::from_secs(120);
/// R14: a session closes after this long without a request.
pub const IDLE_LIMIT: Duration = Duration::from_secs(5 * 60);
/// R14: and after this long in all.
pub const TOTAL_LIMIT: Duration = Duration::from_secs(60 * 60);
/// R7: a forget token lives this long.
pub const TOKEN_LIFE: Duration = Duration::from_secs(120);
/// R15: the longest line, in bytes, newline excluded.
pub const MAX_LINE: usize = 64 * 1024;

/// A session's limits (R7, R14).
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub idle: Duration,
    pub total: Duration,
    pub token: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            idle: IDLE_LIMIT,
            total: TOTAL_LIMIT,
            token: TOKEN_LIFE,
        }
    }
}

/// The presence check the route uses: the real one, or a fake in tests
/// (R22).
pub trait Check: Send + Sync {
    fn available(&self) -> Result<(), String>;
    fn check(&self, reason: &str, limit: Duration) -> Presence;
}

/// LocalAuthentication through `phrone-sys` (R9).
pub struct RealCheck;

impl Check for RealCheck {
    fn available(&self) -> Result<(), String> {
        phrone_sys::presence::available()
    }

    fn check(&self, reason: &str, limit: Duration) -> Presence {
        phrone_sys::presence::check(reason, limit)
    }
}

/// No presence check: the route stays off with this reason (R11, R22).
pub struct NoCheck(pub &'static str);

impl Check for NoCheck {
    fn available(&self) -> Result<(), String> {
        Err(self.0.to_string())
    }

    fn check(&self, _reason: &str, _limit: Duration) -> Presence {
        Presence::Unavailable(self.0.to_string())
    }
}

/// What the route shares between connections.
pub(crate) struct Route {
    check: Arc<dyn Check>,
    /// `Ok` when the check was available at start (R11).
    on: Result<(), String>,
    limits: Mutex<Limits>,
    /// R12: one presence check at a time.
    asking: AtomicBool,
}

impl Route {
    pub(crate) fn new(check: Arc<dyn Check>) -> Route {
        let on = check.available();
        Route {
            check,
            on,
            limits: Mutex::new(Limits::default()),
            asking: AtomicBool::new(false),
        }
    }

    pub(crate) fn is_on(&self) -> bool {
        self.on.is_ok()
    }

    /// Health's `owner_route` (R11).
    pub(crate) fn health(&self) -> String {
        match &self.on {
            Ok(()) => "on".into(),
            Err(why) => format!("off ({why})"),
        }
    }

    #[cfg(feature = "testing")]
    pub(crate) fn set_limits(&self, l: Limits) {
        if let Ok(mut g) = self.limits.lock() {
            *g = l;
        }
    }

    fn limits(&self) -> Limits {
        self.limits.lock().map(|g| *g).unwrap_or_default()
    }
}

/// A session's purpose (R12, R13).
enum Purpose {
    Review,
    Forget {
        id: String,
    },
    /// specs/D2d R9.
    AnchorAccept {
        role: String,
    },
}

/// One connection, line in and line out.
struct Conn {
    r: BufReader<UnixStream>,
    w: UnixStream,
}

enum Line {
    Text(String),
    /// Over `MAX_LINE`.
    TooLong,
    /// Closed, timed out or failed.
    Gone,
}

impl Conn {
    fn send(&mut self, v: &Value) -> bool {
        let mut s = v.to_string();
        s.push('\n');
        self.w
            .write_all(s.as_bytes())
            .and_then(|()| self.w.flush())
            .is_ok()
    }

    /// One line, waiting at most `wait` (R14).
    /// One line, all of it within `wait` (R14; review finding 3: the
    /// limit is per line, not per read, so trickled bytes do not extend
    /// it).
    fn line(&mut self, wait: Duration) -> Line {
        let deadline = Instant::now() + wait;
        let mut buf: Vec<u8> = Vec::new();
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Line::Gone;
            }
            if self.r.get_ref().set_read_timeout(Some(left)).is_err() {
                return Line::Gone;
            }
            let (used, done) = match self.r.fill_buf() {
                Ok([]) | Err(_) => return Line::Gone,
                Ok(avail) => {
                    let room = MAX_LINE + 1 - buf.len();
                    match avail.iter().take(room).position(|&b| b == b'\n') {
                        Some(i) => {
                            buf.extend_from_slice(&avail[..i]);
                            (i + 1, true)
                        }
                        None => {
                            let n = avail.len().min(room);
                            buf.extend_from_slice(&avail[..n]);
                            (n, false)
                        }
                    }
                }
            };
            self.r.consume(used);
            if done {
                return match String::from_utf8(buf) {
                    Ok(s) => Line::Text(s),
                    Err(_) => Line::Text(String::new()),
                };
            }
            if buf.len() > MAX_LINE {
                return Line::TooLong;
            }
        }
    }
}

fn error(kind: &str, detail: &str) -> Value {
    json!({"error": {"type": kind, "detail": detail}})
}

/// Send `op` to the writer and wait for its answer; `None` when the writer
/// has stopped.
fn run(jobs: &Sender<Job>, op: OwnerOp) -> Option<Value> {
    let (tx, rx) = mpsc::channel();
    jobs.send(Job::Owner { op, reply: tx }).ok()?;
    rx.recv().ok()
}

/// Review finding 4: the busy flag, cleared on drop (also on a panic).
struct Asking<'a>(&'a AtomicBool);

impl<'a> Asking<'a> {
    fn take(flag: &'a AtomicBool) -> Option<Asking<'a>> {
        flag.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .ok()
            .map(|_| Asking(flag))
    }
}

impl Drop for Asking<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

/// Review finding 1: every control character (line breaks included)
/// becomes a space, so transcript text cannot reshape the sheet's reason.
fn clean(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

/// The first 60 characters of a statement, for the reason (R12).
fn first60(s: &str) -> String {
    s.chars().take(60).collect()
}

/// Serve one owner connection until it closes (R12–R15).
pub(crate) fn serve(
    route: &Route,
    jobs: &Sender<Job>,
    anchor: &Mutex<crate::anchor::AnchorHealth>,
    accepts: &crate::anchor::Accepts,
    s: UnixStream,
) {
    if !route.is_on() {
        // R11: no route; nothing is read.
        let _ = s.shutdown(std::net::Shutdown::Both);
        return;
    }
    let Ok(w) = s.try_clone() else {
        return;
    };
    let mut c = Conn {
        r: BufReader::new(s),
        w,
    };
    let limits = route.limits();
    // Review finding 3: a client that stops reading is dropped.
    if c.w.set_write_timeout(Some(limits.idle)).is_err() {
        return;
    }
    let started = Instant::now();
    // R12: the first line names the purpose.
    let Line::Text(first) = c.line(limits.idle) else {
        return;
    };
    let Some(purpose) = purpose_of(&first) else {
        return;
    };
    let reason = match &purpose {
        Purpose::Review => "Phrone: review decisions".to_string(),
        Purpose::Forget { id } => match run(jobs, OwnerOp::Statement { id: id.clone() }) {
            Some(a) if a.get("ok").is_some() => {
                let st = a["ok"]["statement"].as_str().unwrap_or("[no text]");
                format!("Phrone: forget decision \"{}\"", clean(&first60(st)))
            }
            Some(a) => {
                let why = a["error"]["detail"].as_str().unwrap_or("not found");
                c.send(&json!({"open": false, "why": why}));
                return;
            }
            None => return,
        },
        // specs/D2d R9: refused before any check when not replaced.
        Purpose::AnchorAccept { role } => {
            if replaced_store(anchor, role).is_none() {
                c.send(&json!({"open": false, "why": format!("not replaced: {role}")}));
                return;
            }
            format!("Phrone: accept the replaced {role} store")
        }
    };
    // R12: one check at a time; a second opening is refused at once.
    let Some(asking) = Asking::take(&route.asking) else {
        c.send(&json!({"open": false, "why": "busy: another presence check is waiting"}));
        return;
    };
    // Review finding 1 (R12 corrected): the client is told what is asked
    // without the decision's text; only the system sheet shows it.
    let told = match &purpose {
        Purpose::Review | Purpose::AnchorAccept { .. } => reason.clone(),
        Purpose::Forget { .. } => "Phrone: forget decision".to_string(),
    };
    let answer = if c.send(&json!({"asking": told})) {
        Some(route.check.check(&reason, PRESENCE_LIMIT))
    } else {
        None
    };
    drop(asking);
    match answer {
        Some(Presence::Passed) => {
            if !c.send(&json!({"open": true})) {
                return;
            }
        }
        Some(Presence::Refused(why)) | Some(Presence::Unavailable(why)) => {
            c.send(&json!({"open": false, "why": why}));
            return;
        }
        None => return,
    }
    // R13: the passed check lives only in this loop, for this connection.
    let mut tokens: Vec<(String, Instant)> = Vec::new();
    loop {
        let left = limits.total.saturating_sub(started.elapsed());
        if left.is_zero() {
            return;
        }
        let text = match c.line(limits.idle.min(left)) {
            Line::Text(t) => t,
            Line::TooLong => {
                c.send(&error("too-long", "a line is at most 65536 bytes"));
                return;
            }
            Line::Gone => return,
        };
        if started.elapsed() >= limits.total {
            return;
        }
        let answer = match serde_json::from_str::<Value>(&text) {
            Ok(v) if v.is_object() => match &purpose {
                Purpose::Review => review_request(jobs, &v),
                Purpose::Forget { id } => forget_request(jobs, &v, id, &mut tokens, limits.token),
                Purpose::AnchorAccept { role } => Some(accept_request(anchor, accepts, &v, role)),
            },
            _ => Some(error("bad-request", "a request is one JSON object")),
        };
        match answer {
            Some(a) => {
                if !c.send(&a) {
                    return;
                }
            }
            None => return,
        }
    }
}

/// specs/D2d R9: the open store id of a replaced role, from the anchor
/// thread's last published health.
fn replaced_store(anchor: &Mutex<crate::anchor::AnchorHealth>, role: &str) -> Option<String> {
    let h = anchor.lock().ok()?;
    h.replaced
        .iter()
        .find(|r| r.role == role)
        .map(|r| r.open_store.clone())
}

/// specs/D2d R9: `{"op": "accept"}` in an anchor-accept session.
fn accept_request(
    anchor: &Mutex<crate::anchor::AnchorHealth>,
    accepts: &crate::anchor::Accepts,
    v: &Value,
    role: &str,
) -> Value {
    match v.get("op").and_then(Value::as_str) {
        Some("accept") => match replaced_store(anchor, role) {
            Some(store) => {
                accepts.accept(role, &store);
                json!({"ok": {"role": role, "store": store}})
            }
            None => error("not-replaced", &format!("not replaced: {role}")),
        },
        Some(_) => error(
            "wrong-session",
            "an anchor-accept session takes only accept",
        ),
        None => error("bad-request", "op must be a string"),
    }
}

fn purpose_of(first: &str) -> Option<Purpose> {
    let v: Value = serde_json::from_str(first).ok()?;
    match v.get("open")?.as_str()? {
        "review" => Some(Purpose::Review),
        "forget" => Some(Purpose::Forget {
            id: v.get("id")?.as_str()?.to_string(),
        }),
        // specs/D2d R9: a role that is not a role gets no check.
        "anchor-accept" => {
            let role = v.get("role")?.as_str()?;
            phrone_core::anchor::is_role(role).then(|| Purpose::AnchorAccept {
                role: role.to_string(),
            })
        }
        _ => None,
    }
}

fn question_of(v: &Value) -> Result<QuestionChoice, Value> {
    match (v.get("question"), v.get("new_question")) {
        (Some(Value::String(q)), None) => Ok(QuestionChoice::Existing(q.clone())),
        (None, Some(Value::String(t))) => Ok(QuestionChoice::New(t.clone())),
        _ => Err(error(
            "invalid-field",
            "give exactly one of question or new_question, a string",
        )),
    }
}

fn string(v: &Value, k: &str) -> Result<String, Value> {
    v.get(k)
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| error("invalid-field", &format!("{k} must be a string")))
}

/// A request of a `review` session (R15). `None` when the writer stopped.
fn review_request(jobs: &Sender<Job>, v: &Value) -> Option<Value> {
    let op = match v.get("op").and_then(Value::as_str) {
        Some(op) => op,
        None => return Some(error("bad-request", "op must be a string")),
    };
    let parsed: Result<OwnerOp, Value> = (|| {
        Ok(match op {
            "queue" => OwnerOp::Queue,
            "questions" => OwnerOp::Questions {
                store: string(v, "store")?,
            },
            "confirm" => OwnerOp::Confirm {
                id: string(v, "id")?,
                question: question_of(v)?,
            },
            "resolve" => OwnerOp::Resolve {
                id: string(v, "id")?,
                choice: match string(v, "choice")?.as_str() {
                    "keep" => Choice::Keep,
                    "replace" => Choice::Replace,
                    "later" => Choice::Later,
                    _ => return Err(error("invalid-field", "choice: keep, replace or later")),
                },
                against: string(v, "against")?,
                question: question_of(v)?,
            },
            "reject" => OwnerOp::Reject {
                ids: v
                    .get("ids")
                    .and_then(Value::as_array)
                    .and_then(|a| a.iter().map(|x| x.as_str().map(str::to_string)).collect())
                    .ok_or_else(|| error("invalid-field", "ids must be a list of strings"))?,
            },
            "edit" => OwnerOp::Edit {
                id: string(v, "id")?,
                statement: string(v, "statement")?,
                question: question_of(v)?,
            },
            "preview" | "forget" => {
                return Err(error(
                    "wrong-session",
                    "forget needs its own session: open it with {\"open\": \"forget\", \"id\": ..}",
                ));
            }
            other => return Err(error("unknown-op", &format!("no op {other:?}"))),
        })
    })();
    match parsed {
        Ok(op) => run(jobs, op),
        Err(e) => Some(e),
    }
}

/// A request of a `forget` session (R7, R13): preview and forget of its
/// own object only.
fn forget_request(
    jobs: &Sender<Job>,
    v: &Value,
    id: &str,
    tokens: &mut Vec<(String, Instant)>,
    life: Duration,
) -> Option<Value> {
    match v.get("op").and_then(Value::as_str) {
        Some("preview") => {
            if let Some(other) = v.get("id")
                && other.as_str() != Some(id)
            {
                return Some(error(
                    "wrong-session",
                    "this session forgets only the decision it was opened for",
                ));
            }
            let mut a = run(jobs, OwnerOp::Preview { id: id.to_string() })?;
            if let Some(ok) = a.get_mut("ok").and_then(Value::as_object_mut) {
                let Some(token) = new_token() else {
                    return Some(error("no-random", "no random source for a token"));
                };
                tokens.push((token.clone(), Instant::now()));
                ok.insert("token".into(), json!(token));
            }
            Some(a)
        }
        Some("forget") => {
            let Some(t) = v.get("token").and_then(Value::as_str) else {
                return Some(error("invalid-field", "token must be a string"));
            };
            let Some(at) = tokens.iter().position(|(k, _)| k == t) else {
                return Some(error("bad-token", "unknown or used token"));
            };
            let (_, made) = tokens.remove(at);
            if made.elapsed() > life {
                return Some(error("bad-token", "the token has expired; preview again"));
            }
            run(jobs, OwnerOp::Forget { id: id.to_string() })
        }
        Some(_) => Some(error(
            "wrong-session",
            "a forget session takes only preview and forget",
        )),
        None => Some(error("bad-request", "op must be a string")),
    }
}

/// 128 random bits from the OS, as 32 hex digits (R7); `None` when the
/// OS gives none (then no token is issued).
fn new_token() -> Option<String> {
    let mut b = [0u8; 16];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut b))
        .ok()?;
    Some(b.iter().map(|x| format!("{x:02x}")).collect())
}

#[cfg(feature = "testing")]
pub mod testing {
    //! A fake presence check (R22): no test touches LocalAuthentication.
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use phrone_sys::presence::Presence;

    use super::Check;

    #[derive(Clone, Debug)]
    pub enum Answer {
        Pass,
        Cancel,
        /// Answers Refused("timeout") at once.
        Timeout,
        /// The check is not available (R11): no route.
        Unavailable(String),
        /// Waits, then passes.
        Slow(Duration),
        /// Panics inside the check (review finding 4).
        Panic,
    }

    type Hook = Arc<dyn Fn(&str) + Send + Sync>;

    #[derive(Default)]
    struct State {
        answer: Option<Answer>,
        reasons: Vec<String>,
        limits: Vec<Duration>,
        on_ask: Option<Hook>,
    }

    /// Clones share their state.
    #[derive(Clone)]
    pub struct FakePresence(Arc<Mutex<State>>);

    impl FakePresence {
        pub fn new(a: Answer) -> FakePresence {
            FakePresence(Arc::new(Mutex::new(State {
                answer: Some(a),
                ..State::default()
            })))
        }

        pub fn set(&self, a: Answer) {
            if let Ok(mut s) = self.0.lock() {
                s.answer = Some(a);
            }
        }

        pub fn reasons(&self) -> Vec<String> {
            self.0.lock().map(|s| s.reasons.clone()).unwrap_or_default()
        }

        pub fn limits(&self) -> Vec<Duration> {
            self.0.lock().map(|s| s.limits.clone()).unwrap_or_default()
        }

        pub fn on_ask(&self, f: impl Fn(&str) + Send + Sync + 'static) {
            if let Ok(mut s) = self.0.lock() {
                s.on_ask = Some(Arc::new(f));
            }
        }

        fn answer(&self) -> Answer {
            self.0
                .lock()
                .ok()
                .and_then(|s| s.answer.clone())
                .unwrap_or(Answer::Cancel)
        }
    }

    impl Check for FakePresence {
        fn available(&self) -> Result<(), String> {
            match self.answer() {
                Answer::Unavailable(why) => Err(why),
                _ => Ok(()),
            }
        }

        fn check(&self, reason: &str, limit: Duration) -> Presence {
            let hook = {
                let Ok(mut s) = self.0.lock() else {
                    return Presence::Refused("fake poisoned".into());
                };
                s.reasons.push(reason.to_string());
                s.limits.push(limit);
                s.on_ask.clone()
            };
            if let Some(h) = hook {
                h(reason);
            }
            match self.answer() {
                Answer::Pass => Presence::Passed,
                Answer::Cancel => Presence::Refused("canceled by the user".into()),
                Answer::Timeout => Presence::Refused("timeout".into()),
                Answer::Unavailable(why) => Presence::Unavailable(why),
                Answer::Slow(d) => {
                    std::thread::sleep(d);
                    Presence::Passed
                }
                Answer::Panic => panic!("fake presence check panicked"),
            }
        }
    }
}

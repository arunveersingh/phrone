//! `phrone review` and `phrone forget <id>` (specs/R1a R18–R20; decision
//! 065 §1, §3): the owner route's client. One presence check per run, held
//! by the daemon for this connection only; the CLI never caches or forwards
//! it (065 consequences).

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

/// One answer typed by the owner, without the line end; `None` at end of
/// input.
pub trait Input {
    fn line(&mut self) -> Option<String>;
}

/// Lines of standard input.
pub struct Stdin;

impl Input for Stdin {
    fn line(&mut self) -> Option<String> {
        let mut s = String::new();
        match std::io::stdin().lock().read_line(&mut s) {
            Ok(0) | Err(_) => None,
            Ok(_) => Some(s.trim_end_matches(['\n', '\r']).to_string()),
        }
    }
}

/// Which socket of `phroned` to reach.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    /// `<home>/run/owner.sock` (R11).
    Owner,
    /// `<home>/run/phrone.sock`.
    Api,
}

/// How long one owner-route answer may take: the presence check waits up
/// to 120 s (R9); an operation can wait behind a decisions read (R16).
const ANSWER_WAIT: Duration = Duration::from_secs(300);
/// The API calls (count, health) end within this.
const API_WAIT: Duration = Duration::from_secs(30);

type Connect<'a> = dyn FnMut(Route) -> std::io::Result<UnixStream> + 'a;

/// The binary's connector: the two sockets under `<home>/run`.
pub fn connect_home(home: &Path) -> impl FnMut(Route) -> std::io::Result<UnixStream> + '_ {
    move |r| {
        let name = match r {
            Route::Owner => "owner.sock",
            Route::Api => "phrone.sock",
        };
        UnixStream::connect(home.join("run").join(name))
    }
}

/// Every control character but `\n` becomes `?` (C8): text from the store
/// is never printed raw.
fn safe(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_control() && c != '\n' { '?' } else { c })
        .collect()
}

fn text(v: &Value) -> String {
    match v {
        Value::String(s) => safe(s),
        Value::Null => String::new(),
        other => safe(&other.to_string()),
    }
}

/// One owner-route connection, a line each way (R15).
struct Session {
    r: BufReader<UnixStream>,
    w: UnixStream,
}

impl Session {
    fn open(s: UnixStream) -> std::io::Result<Session> {
        s.set_read_timeout(Some(ANSWER_WAIT))?;
        let w = s.try_clone()?;
        Ok(Session {
            r: BufReader::new(s),
            w,
        })
    }

    fn send(&mut self, v: &Value) -> Result<(), String> {
        let mut line = v.to_string();
        line.push('\n');
        self.w
            .write_all(line.as_bytes())
            .and_then(|()| self.w.flush())
            .map_err(|e| format!("the daemon closed the route: {e}"))
    }

    fn recv(&mut self) -> Result<Value, String> {
        let mut line = String::new();
        match self.r.read_line(&mut line) {
            Ok(0) => Err("the daemon closed the route".into()),
            Ok(_) => serde_json::from_str(&line).map_err(|e| format!("a bad answer: {e}")),
            Err(e) => Err(format!("no answer from the daemon: {e}")),
        }
    }

    fn ask(&mut self, v: &Value) -> Result<Value, String> {
        self.send(v)?;
        self.recv()
    }
}

/// One `GET` on the API socket; the answer's JSON on 200.
fn api_get(connect: &mut Connect<'_>, target: &str) -> Result<Value, String> {
    let s = connect(Route::Api).map_err(|e| format!("the daemon is not running ({e})"))?;
    let body = crate::decisions::call_on(s, target, Instant::now() + API_WAIT)?;
    serde_json::from_slice(&body).map_err(|e| format!("a bad answer: {e}"))
}

/// R20: why there is no owner route, from health's `owner_route`.
fn why_no_route(connect: &mut Connect<'_>, out: &mut dyn Write, e: &str) -> i32 {
    match api_get(connect, "/v0/health") {
        Ok(h) => {
            let why = h["owner_route"].as_str().unwrap_or("unknown");
            let _ = writeln!(out, "phrone: no owner route: {}", safe(why));
        }
        Err(api) => {
            let _ = writeln!(out, "phrone: no owner route ({e}); {api}");
        }
    }
    1
}

/// The owner route, or R20's answer.
fn owner(connect: &mut Connect<'_>, out: &mut dyn Write) -> Result<Session, i32> {
    match connect(Route::Owner).and_then(Session::open) {
        Ok(s) => Ok(s),
        Err(e) => Err(why_no_route(connect, out, &e.to_string())),
    }
}

/// The opening exchange (R12): `asking`, then `open`. `Err` with the exit
/// code once the reason is printed.
fn opened(
    s: &mut Session,
    first: &Value,
    connect: &mut Connect<'_>,
    out: &mut dyn Write,
    say_asking: bool,
) -> Result<(), i32> {
    if s.send(first).is_err() {
        return Err(why_no_route(connect, out, "closed"));
    }
    loop {
        let v = match s.recv() {
            Ok(v) => v,
            // R11: a route that is off closes without an answer.
            Err(e) => return Err(why_no_route(connect, out, &e)),
        };
        if let Some(reason) = v.get("asking") {
            if say_asking {
                let _ = writeln!(out, "Touch ID: {}", text(reason));
                let _ = out.flush();
            }
            continue;
        }
        return match v.get("open") {
            Some(Value::Bool(true)) => Ok(()),
            _ => {
                let _ = writeln!(out, "phrone: refused: {}", text(&v["why"]));
                Err(1)
            }
        };
    }
}

/// R18: the queue's size before the check, from health's
/// `review_waiting` (health serves any caller of the owner's uid).
fn queue_size(connect: &mut Connect<'_>) -> Option<u64> {
    api_get(connect, "/v0/health").ok()?["review_waiting"].as_u64()
}

fn prompt(out: &mut dyn Write, q: &str) {
    let _ = write!(out, "{q}");
    let _ = out.flush();
}

/// `phrone review` (R18): 0 done, 1 refused or failed.
pub fn review_via(connect: &mut Connect<'_>, input: &mut dyn Input, out: &mut dyn Write) -> i32 {
    let size = queue_size(connect);
    let mut s = match owner(connect, out) {
        Ok(s) => s,
        Err(code) => return code,
    };
    match size {
        Some(n) => {
            let _ = writeln!(out, "{n} decision(s) waiting for review.");
        }
        None => {
            let _ = writeln!(out, "The number of decisions waiting is not known.");
        }
    }
    let _ = writeln!(out, "Touch ID: Phrone: review decisions");
    let _ = out.flush();
    if let Err(code) = opened(&mut s, &json!({"open": "review"}), connect, out, false) {
        return code;
    }
    match session(&mut s, input, out) {
        Ok(true) => 0,
        Ok(false) => 1,
        Err(e) => {
            let _ = writeln!(out, "phrone: {e}");
            1
        }
    }
}

/// The open session; `Ok(false)` when an operation failed.
fn session(s: &mut Session, input: &mut dyn Input, out: &mut dyn Write) -> Result<bool, String> {
    let q = s.ask(&json!({"op": "queue"}))?;
    let Some(items) = q["ok"].as_array() else {
        return Err(format!("the queue: {}", text(&q["error"]["detail"])));
    };
    let mut items = items.clone();
    // R1: oldest first.
    items.sort_by(|a, b| {
        a["recorded_at"]
            .as_str()
            .unwrap_or("")
            .cmp(b["recorded_at"].as_str().unwrap_or(""))
    });
    if items.is_empty() {
        let _ = writeln!(out, "Nothing to review.");
        return Ok(true);
    }
    let mut all_ok = true;
    for (i, item) in items.iter().enumerate() {
        show(out, i + 1, items.len(), item);
        let done = loop {
            prompt(out, "confirm, reject, edit, skip or quit? ");
            let Some(word) = input.line() else {
                break Step::Quit;
            };
            match word.trim() {
                "confirm" => break confirm(s, input, out, item, None)?,
                "reject" => break reject(s, out, item)?,
                "edit" => {
                    prompt(out, "New statement: ");
                    let Some(st) = input.line() else {
                        break Step::Quit;
                    };
                    break confirm(s, input, out, item, Some(st))?;
                }
                "skip" => break Step::Done,
                "quit" => break Step::Quit,
                other => {
                    let _ = writeln!(
                        out,
                        "{:?}: type confirm, reject, edit, skip or quit.",
                        safe(other)
                    );
                }
            }
        };
        match done {
            Step::Done => {}
            Step::Failed => all_ok = false,
            Step::Quit => break,
        }
    }
    Ok(all_ok)
}

enum Step {
    Done,
    Failed,
    Quit,
}

/// One item (R18): statement, origin, approval quote and certainty, host,
/// store.
fn show(out: &mut dyn Write, n: usize, of: usize, item: &Value) {
    let _ = writeln!(out);
    let _ = writeln!(out, "[{n}/{of}] {}", text(&item["id"]));
    let statement = match item["content"].as_str() {
        Some("forgotten") => "[forgotten]".to_string(),
        Some("unreadable") => "[unreadable]".to_string(),
        _ => text(&item["statement"]),
    };
    let _ = writeln!(out, "  Decision: {statement}");
    let _ = writeln!(out, "  Origin:   {}", text(&item["origin"]));
    let a = &item["approval"];
    if a.is_object() {
        let _ = writeln!(
            out,
            "  Approval: \"{}\" ({})",
            text(&a["quote"]),
            text(&a["certainty"])
        );
    }
    let _ = writeln!(out, "  Host:     {}", text(&item["source"]["host"]));
    let _ = writeln!(out, "  Store:    {}", text(&item["store"]));
}

/// The question line (R18): a number from the store's list, or a new
/// question's text. `None` at end of input.
fn question(
    s: &mut Session,
    input: &mut dyn Input,
    out: &mut dyn Write,
    store: &str,
) -> Result<Option<Value>, String> {
    let qs = s.ask(&json!({"op": "questions", "store": store}))?;
    let list = qs["ok"].as_array().cloned().unwrap_or_default();
    if list.is_empty() {
        let _ = writeln!(out, "No questions in {} yet.", safe(store));
    } else {
        let _ = writeln!(out, "Questions in {}:", safe(store));
        for (i, q) in list.iter().enumerate() {
            let answered = match q["answer"]["statement"].as_str() {
                Some(a) => format!(" (answered: {})", safe(a)),
                None => String::new(),
            };
            let _ = writeln!(out, "  {}. {}{answered}", i + 1, text(&q["text"]));
        }
    }
    loop {
        prompt(out, "Question number, or a new question: ");
        let Some(l) = input.line() else {
            return Ok(None);
        };
        let l = l.trim().to_string();
        if l.is_empty() {
            continue;
        }
        if let Ok(n) = l.parse::<usize>() {
            if (1..=list.len()).contains(&n) {
                return Ok(Some(json!({"question": list[n - 1]["id"]})));
            }
            let _ = writeln!(out, "No question {n}.");
            continue;
        }
        return Ok(Some(json!({"new_question": l})));
    }
}

/// Confirm (or, with `statement`, edit) `item`, with R4's choice on a
/// conflict.
fn confirm(
    s: &mut Session,
    input: &mut dyn Input,
    out: &mut dyn Write,
    item: &Value,
    statement: Option<String>,
) -> Result<Step, String> {
    let id = item["id"].as_str().unwrap_or("").to_string();
    let store = item["store"].as_str().unwrap_or("global").to_string();
    let Some(q) = question(s, input, out, &store)? else {
        return Ok(Step::Quit);
    };
    let mut req = match &statement {
        Some(st) => json!({"op": "edit", "id": id, "statement": st}),
        None => json!({"op": "confirm", "id": id}),
    };
    if let (Some(r), Some(qo)) = (req.as_object_mut(), q.as_object()) {
        for (k, v) in qo {
            r.insert(k.clone(), v.clone());
        }
    }
    let a = s.ask(&req)?;
    if a.get("ok").is_some() {
        let _ = writeln!(out, "Confirmed.");
        return Ok(Step::Done);
    }
    let e = &a["error"];
    if e["type"] != "conflict" {
        let _ = writeln!(out, "phrone: {}: {}", text(&e["type"]), text(&e["detail"]));
        return Ok(Step::Failed);
    }
    // R4: both decisions, then the owner's choice.
    let active = &e["active"];
    let mine = statement
        .clone()
        .map_or_else(|| text(&item["statement"]), |s| safe(&s));
    let _ = writeln!(out, "Conflict: the question already has an active answer.");
    let _ = writeln!(
        out,
        "  Active: {} ({}, {})",
        text(&active["statement"]),
        text(&active["host"]),
        text(&active["store"])
    );
    let _ = writeln!(
        out,
        "  This:   {mine} ({}, {})",
        text(&item["source"]["host"]),
        text(&item["store"])
    );
    let choice = loop {
        prompt(out, "keep, replace or later? ");
        let Some(c) = input.line() else {
            return Ok(Step::Quit);
        };
        match c.trim() {
            "keep" | "replace" | "later" => break c.trim().to_string(),
            other => {
                let _ = writeln!(out, "{:?}: type keep, replace or later.", safe(other));
            }
        }
    };
    // An edit's conflict names the edited proposal; the choice is on it.
    let on = match (&statement, e["edited"].as_str()) {
        (Some(_), Some(edited)) => edited.to_string(),
        _ => id,
    };
    let mut req = json!({"op": "resolve", "id": on, "choice": choice, "against": active["id"]});
    if let (Some(r), Some(qo)) = (req.as_object_mut(), q.as_object()) {
        for (k, v) in qo {
            r.insert(k.clone(), v.clone());
        }
    }
    let a = s.ask(&req)?;
    if a.get("ok").is_some() {
        let _ = writeln!(
            out,
            "{}",
            match choice.as_str() {
                "keep" => "Kept the active answer.",
                "replace" => "Replaced the active answer.",
                _ => "Left for later.",
            }
        );
        Ok(Step::Done)
    } else {
        let _ = writeln!(
            out,
            "phrone: {}: {}",
            text(&a["error"]["type"]),
            text(&a["error"]["detail"])
        );
        Ok(Step::Failed)
    }
}

fn reject(s: &mut Session, out: &mut dyn Write, item: &Value) -> Result<Step, String> {
    let a = s.ask(&json!({"op": "reject", "ids": [item["id"]]}))?;
    let one = &a["ok"][0]["result"];
    if one.get("ok").is_some() {
        let _ = writeln!(out, "Rejected.");
        Ok(Step::Done)
    } else {
        let e = if one.is_null() {
            &a["error"]
        } else {
            &one["error"]
        };
        let _ = writeln!(out, "phrone: {}: {}", text(&e["type"]), text(&e["detail"]));
        Ok(Step::Failed)
    }
}

/// `phrone forget <id>` (R19): 0 forgotten, 1 refused, not confirmed or
/// failed.
/// specs/D2d R9: `phrone anchor accept <role>` over the owner route: 0
/// accepted, 1 refused or failed.
pub fn accept_via(connect: &mut Connect<'_>, role: &str, out: &mut dyn Write) -> i32 {
    let mut s = match owner(connect, out) {
        Ok(s) => s,
        Err(code) => return code,
    };
    if let Err(code) = opened(
        &mut s,
        &json!({"open": "anchor-accept", "role": role}),
        connect,
        out,
        true,
    ) {
        return code;
    }
    match s.ask(&json!({"op": "accept"})) {
        Ok(a) => match a.get("ok") {
            Some(ok) => {
                let _ = writeln!(
                    out,
                    "Accepted the {} store {}: it is anchored at once, and the role reads ok after the helper's answer.",
                    text(&ok["role"]),
                    text(&ok["store"])
                );
                0
            }
            None => {
                let _ = writeln!(
                    out,
                    "phrone: {}: {}",
                    text(&a["error"]["type"]),
                    text(&a["error"]["detail"])
                );
                1
            }
        },
        Err(e) => {
            let _ = writeln!(out, "phrone: {e}");
            1
        }
    }
}

pub fn forget_via(
    connect: &mut Connect<'_>,
    id: &str,
    input: &mut dyn Input,
    out: &mut dyn Write,
) -> i32 {
    let mut s = match owner(connect, out) {
        Ok(s) => s,
        Err(code) => return code,
    };
    if let Err(code) = opened(
        &mut s,
        &json!({"open": "forget", "id": id}),
        connect,
        out,
        true,
    ) {
        return code;
    }
    let p = match s.ask(&json!({"op": "preview"})) {
        Ok(p) => p,
        Err(e) => {
            let _ = writeln!(out, "phrone: {e}");
            return 1;
        }
    };
    let Some(ok) = p.get("ok") else {
        let _ = writeln!(
            out,
            "phrone: {}: {}",
            text(&p["error"]["type"]),
            text(&p["error"]["detail"])
        );
        return 1;
    };
    let _ = writeln!(out, "Forget {}:", text(&ok["id"]));
    let _ = writeln!(out, "  Decision: {}", text(&ok["statement"]));
    let _ = writeln!(out, "  State:    {}", text(&ok["state"]));
    if let Some(links) = ok["links"].as_array()
        && !links.is_empty()
    {
        let _ = writeln!(out, "  Links:    {}", links.len());
    }
    if let Some(q) = ok["question_reopens"].as_str() {
        let _ = writeln!(out, "  Its question opens again: {}", safe(q));
    }
    let _ = writeln!(
        out,
        "The content is erased for good; the ledger keeps that it existed."
    );
    prompt(out, "Type forget to forget it: ");
    let word = input.line().unwrap_or_default();
    if word.trim() != "forget" {
        let _ = writeln!(out, "Nothing forgotten.");
        return 1;
    }
    let token = ok["token"].clone();
    match s.ask(&json!({"op": "forget", "token": token})) {
        Ok(a) if a.get("ok").is_some() => {
            let _ = writeln!(out, "Forgotten.");
            0
        }
        Ok(a) => {
            let _ = writeln!(
                out,
                "phrone: {}: {}",
                text(&a["error"]["type"]),
                text(&a["error"]["detail"])
            );
            1
        }
        Err(e) => {
            let _ = writeln!(out, "phrone: {e}");
            1
        }
    }
}

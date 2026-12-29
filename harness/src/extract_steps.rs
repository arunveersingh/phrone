//! Steps for S8, S9 and S19 (specs/E1a R23; case 2, mode local: specs/E1b
//! R16).
//!
//! Each run uses the real daemon in process and the real rules: the steps
//! collect a session's turns, write them to `turns.db`, ask the daemon for
//! `POST /v0/extract` as the verified `phrone` binary, and read what it wrote
//! to `global.db`.
//!
//! S8 needs a session that ended (R9: its last turn is at least 30 minutes
//! old). The daemon stamps turns with the real clock, so the S8 and S9
//! turns are appended to `turns.db` directly, with a fixed clock (31 minutes
//! back when the session must have ended), while the daemon is stopped.
//! S19 captures its simulated week live through `POST /v0/turns`. In mode
//! local (case 2) one session that ended is added first, so the model is
//! asked (E1b R10), and the daemon calls the harness's fake runtime on
//! loopback (`fake_runtime`, R17).

use std::io::{Read, Write as _};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::Arc;

use phrone_core::keys::KeyRing;
use phrone_core::keys::testing::FixedMasterKey;
use phrone_core::store::testing::FixedClock;
use phrone_core::store::{Clock, Store, SystemClock, UuidV7Ids};
use phrone_core::turnlog::{NewTurn, Role, Standing, TurnLog};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::scenario::World;
use crate::sim;

const MASTER: [u8; 32] = [0x3e; 32];
const HOST: &str = "cc";
const SESSION: &str = "e1a-session";
const PROJECT: &str = "/work/e1a";

/// S9's plan, as the assistant proposes it.
const PLAN: &str = "I recommend this plan: use SQLite for the store, with WAL mode on.";
/// S9 case 2: details added after the approval.
const DETAILS: &str = "I also added a nightly backup job. I set the cache size to 64 MB.";
/// S9 case 3: a change to an approved part.
const CHANGE: &str = "I used Postgres instead of SQLite for the store.";

/// One scenario case's extraction state.
pub struct ExtractWorld {
    home: PathBuf,
    uid: u32,
    /// The fake `phrone` binary the daemon is told to expect, and its hash.
    shim: (PathBuf, [u8; 32]),
    turns: Vec<(Role, String)>,
    ended: bool,
    /// S19: the LLM mode named by the Given step.
    mode: Option<String>,
    /// Calls made to an LLM provider. Mode none builds none (R17), so
    /// nothing can raise it; in mode local, the fake runtime's requests.
    provider_calls: usize,
    /// S19 case 2 (E1b R16, R17): the fake runtime of mode local.
    runtime: Option<crate::fake_runtime::FakeRuntime>,
    /// The extract answer and the rule candidates written, once run.
    answer: Option<Value>,
    candidates: Vec<Candidate>,
}

/// A rule candidate as `global.db` holds it.
#[derive(Debug)]
struct Candidate {
    origin: String,
    content: Value,
}

impl std::fmt::Debug for ExtractWorld {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ExtractWorld")
            .field("home", &self.home)
            .field("turns", &self.turns.len())
            .field("ended", &self.ended)
            .field("mode", &self.mode)
            .field("answer", &self.answer)
            .finish()
    }
}

impl Drop for ExtractWorld {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

/// A peer source for socket pairs: this user, a fixed pid, the fake shim.
struct Verified {
    uid: u32,
    exe: PathBuf,
}

impl phroned::PeerSource for Verified {
    fn peer(&self, _s: &UnixStream) -> std::io::Result<phroned::Peer> {
        Ok(phroned::Peer {
            uid: self.uid,
            pid: 4343,
        })
    }
    fn exe(&self, _pid: u32) -> std::io::Result<PathBuf> {
        Ok(self.exe.clone())
    }
}

impl ExtractWorld {
    fn new() -> Result<ExtractWorld, String> {
        use std::os::unix::fs::MetadataExt;
        use std::sync::atomic::{AtomicU64, Ordering};
        static N: AtomicU64 = AtomicU64::new(0);
        let home = std::env::temp_dir().join(format!(
            "phx-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        std::fs::create_dir_all(&home).map_err(|e| format!("{}: {e}", home.display()))?;
        let uid = std::fs::metadata(&home)
            .map_err(|e| format!("{}: {e}", home.display()))?
            .uid();
        let exe = home.join("fake-phrone");
        let bytes = b"the phrone binary of the E1a scenario steps";
        std::fs::write(&exe, bytes).map_err(|e| format!("{}: {e}", exe.display()))?;
        let hash: [u8; 32] = Sha256::digest(bytes).into();
        Ok(ExtractWorld {
            home,
            uid,
            shim: (exe, hash),
            turns: Vec::new(),
            ended: false,
            mode: None,
            provider_calls: 0,
            runtime: None,
            answer: None,
            candidates: Vec::new(),
        })
    }

    fn start(&self) -> Result<Arc<phroned::Running>, String> {
        let cfg = phroned::Config {
            home: self.home.clone(),
            master: Box::new(FixedMasterKey(MASTER)),
            peers: Box::new(Verified {
                uid: self.uid,
                exe: self.shim.0.clone(),
            }),
            expected_shim: Some(self.shim.1),
            cap: phroned::limits::DEFAULT_CAP,
            anchor: None,
        };
        phroned::Daemon::start_unbound(cfg)
            .map(Arc::new)
            .map_err(|e| format!("start_unbound: {e}"))
    }

    fn keys(&self) -> Result<KeyRing, String> {
        KeyRing::open(&self.home.join("keys.db"), Box::new(FixedMasterKey(MASTER)))
            .map_err(|e| format!("keys.db: {e:?}"))
    }

    /// Append the collected turns to `turns.db`, with the clock 31 minutes
    /// back when the session has ended (the daemon is stopped).
    fn append_turns(&self) -> Result<(), String> {
        let mut clock = SystemClock;
        let at = if self.ended {
            let now = clock.now();
            minus_31_minutes(&now).ok_or_else(|| format!("cannot move {now} back"))?
        } else {
            clock.now()
        };
        let store = Store::open_with_keys(
            &self.home.join("turns.db"),
            Box::new(FixedClock(at)),
            Box::new(UuidV7Ids),
            self.keys()?,
        )
        .map_err(|e| format!("turns.db: {e:?}"))?;
        let mut tl = TurnLog::open(store).map_err(|e| format!("turns.db: {e:?}"))?;
        for (i, (role, text)) in self.turns.iter().enumerate() {
            let standing = match role {
                Role::Owner => Standing::HumanObserved,
                Role::Agent => Standing::Agent,
            };
            tl.append(NewTurn {
                turn_id: format!("e1a-t{}", i + 1),
                host: HOST.into(),
                session_id: SESSION.into(),
                project: PROJECT.into(),
                role: *role,
                text: text.clone(),
                standing,
                caller: json!({"verified": true, "scenario": "E1a"}),
            })
            .map_err(|e| format!("append: {e:?}"))?;
        }
        Ok(())
    }

    /// E1b R16, R17: the fake runtime's address in mode local.
    pub fn runtime_addr(&self) -> Option<std::net::SocketAddr> {
        self.runtime
            .as_ref()
            .map(crate::fake_runtime::FakeRuntime::addr)
    }

    /// E1b R16: requests the fake runtime received (0 in mode none).
    pub fn model_calls(&self) -> usize {
        self.provider_calls
    }

    /// The extract answer once the run is done.
    pub fn answer(&self) -> Option<&Value> {
        self.answer.as_ref()
    }

    /// S8, S9: store the session, extract once, read the candidates.
    fn run(&mut self) -> Result<(), String> {
        if self.answer.is_some() {
            return Ok(());
        }
        // A first start creates the stores and the registry.
        stop(self.start()?)?;
        self.append_turns()?;
        let running = self.start()?;
        let answer = extract(&running, &json!({}))?;
        stop(running)?;
        self.answer = Some(answer);
        self.candidates = self.read_candidates()?;
        Ok(())
    }

    /// Every `decision.proposed` with `content.extractor` `rules-v1` in
    /// `global.db` (the session's project is not registered: R12).
    fn read_candidates(&self) -> Result<Vec<Candidate>, String> {
        let store = Store::open_with_keys(
            &self.home.join("global.db"),
            Box::new(SystemClock),
            Box::new(UuidV7Ids),
            self.keys()?,
        )
        .map_err(|e| format!("global.db: {e:?}"))?;
        let mut out = Vec::new();
        for (seq, bytes) in store.stored().map_err(|e| format!("{e:?}"))? {
            let v: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
            let p = &v["predicate"];
            if p["header"]["kind"] != "decision.proposed" {
                continue;
            }
            let content = store
                .content(seq)
                .map_err(|e| format!("{e:?}"))?
                .unwrap_or(Value::Null);
            if content["extractor"] != "rules-v1" {
                continue;
            }
            out.push(Candidate {
                origin: p["body"]["origin"].as_str().unwrap_or("").to_string(),
                content,
            });
        }
        Ok(out)
    }

    /// The one candidate of the proposal (S8, S9 propose one item).
    fn only(&self) -> Result<&Candidate, String> {
        match self.candidates.as_slice() {
            [c] => Ok(c),
            cs => Err(format!(
                "{} candidates, not 1: {:?} (answer {:?})",
                cs.len(),
                cs,
                self.answer
            )),
        }
    }
}

fn stop(r: Arc<phroned::Running>) -> Result<(), String> {
    Arc::try_unwrap(r)
        .map_err(|_| "a connection still holds the daemon".to_string())?
        .stop();
    Ok(())
}

/// A connection to the in-process daemon, served on its own thread.
fn connect(r: &Arc<phroned::Running>) -> Result<(UnixStream, std::thread::JoinHandle<()>), String> {
    let (client, server) = UnixStream::pair().map_err(|e| format!("socketpair: {e}"))?;
    let r = Arc::clone(r);
    let t = std::thread::spawn(move || r.serve_stream(server));
    Ok((client, t))
}

/// `POST /v0/extract <body>` as the verified binary; the answer on 200.
pub(crate) fn extract(r: &Arc<phroned::Running>, body: &Value) -> Result<Value, String> {
    let (mut s, t) = connect(r)?;
    let body = body.to_string();
    let body = body.as_bytes();
    let head = format!(
        "POST /v0/extract HTTP/1.1\r\nHost: phroned\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    s.write_all(head.as_bytes())
        .and_then(|()| s.write_all(body))
        .map_err(|e| format!("send: {e}"))?;
    let mut answer = Vec::new();
    s.read_to_end(&mut answer)
        .map_err(|e| format!("read: {e}"))?;
    drop(s);
    let _ = t.join();
    let text = String::from_utf8_lossy(&answer);
    let (head, body) = text
        .split_once("\r\n\r\n")
        .ok_or_else(|| format!("not an HTTP answer: {text:?}"))?;
    if !head.starts_with("HTTP/1.1 200") {
        return Err(format!("extract refused: {text}"));
    }
    serde_json::from_str(body).map_err(|e| format!("answer: {e}: {body}"))
}

/// `now` (RFC 3339 UTC with milliseconds, as `SystemClock` gives it) less
/// 31 minutes.
pub(crate) fn minus_31_minutes(now: &str) -> Option<String> {
    // YYYY-MM-DDTHH:MM:SS.mmmZ
    let b = now.as_bytes();
    if b.len() != 24 || b[23] != b'Z' {
        return None;
    }
    let n = |r: std::ops::Range<usize>| now.get(r)?.parse::<i64>().ok();
    let (y, mo, d) = (n(0..4)?, n(5..7)?, n(8..10)?);
    let (h, mi, s, ms) = (n(11..13)?, n(14..16)?, n(17..19)?, n(20..23)?);
    // Days from the civil date and back (Howard Hinnant's algorithms).
    let yy = if mo <= 2 { y - 1 } else { y };
    let era = yy.div_euclid(400);
    let yoe = yy - era * 400;
    let doy = (153 * ((mo + 9) % 12) + 2) / 5 + d - 1;
    let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
    let total = ((days * 24 + h) * 60 + mi) * 60 + s - 31 * 60;
    let (days, secs) = (total.div_euclid(86_400), total.rem_euclid(86_400));
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    Some(format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{ms:03}Z",
        secs / 3600,
        secs / 60 % 60,
        secs % 60
    ))
}

fn world(w: &mut World) -> Result<&mut ExtractWorld, String> {
    w.extract
        .as_mut()
        .ok_or_else(|| "no extraction: a Given step must come first".into())
}

fn quoted(text: &str) -> Option<&str> {
    let start = text.find('"')?;
    let rest = &text[start + 1..];
    Some(&rest[..rest.find('"')?])
}

/// S8: Given the assistant proposes "<text>" in a session.
/// S9: Given the assistant proposes a plan.
pub fn assistant_proposes(w: &mut World, text: &str) -> Result<(), String> {
    let mut x = ExtractWorld::new()?;
    let proposal = match quoted(text) {
        Some(q) => format!("I recommend: {q}."),
        None => PLAN.to_string(),
    };
    x.turns.push((Role::Agent, proposal));
    w.extract = Some(x);
    Ok(())
}

/// S8: When the session ends without your approval (R9).
pub fn session_ends(w: &mut World, _text: &str) -> Result<(), String> {
    world(w)?.ended = true;
    Ok(())
}

/// S9: When you reply "<text>".
pub fn you_reply(w: &mut World, text: &str) -> Result<(), String> {
    let reply = quoted(text).ok_or("the reply must be quoted")?.to_string();
    world(w)?.turns.push((Role::Owner, reply));
    Ok(())
}

/// S9 case 2: And the assistant then adds details to the plan.
pub fn assistant_adds(w: &mut World, _text: &str) -> Result<(), String> {
    world(w)?.turns.push((Role::Agent, DETAILS.into()));
    Ok(())
}

/// S9 case 3: And the assistant then changes part of the approved plan.
pub fn assistant_changes(w: &mut World, _text: &str) -> Result<(), String> {
    world(w)?.turns.push((Role::Agent, CHANGE.into()));
    Ok(())
}

/// S8: Then the decision stays assistant-origin.
pub fn stays_assistant_origin(w: &mut World, _text: &str) -> Result<(), String> {
    let x = world(w)?;
    if !x.ended {
        return Err("the session has not ended".into());
    }
    x.run()?;
    let c = x.only()?;
    if c.origin != "assistant_only" {
        return Err(format!("origin {}, not assistant_only", c.origin));
    }
    if x.answer.as_ref().map(|a| &a["assistant_only"]) != Some(&json!(1)) {
        return Err(format!("answer {:?}", x.answer));
    }
    Ok(())
}

/// S8: And it is never shown as your decision: no owner approval, no
/// quote, and nothing in the store confirms it.
pub fn never_shown_as_yours(w: &mut World, _text: &str) -> Result<(), String> {
    let x = world(w)?;
    x.run()?;
    let c = x.only()?;
    let a = &c.content["approval"];
    if c.origin == "owner_approved_proposal" || !a["quote"].is_null() || !a["certainty"].is_null() {
        return Err(format!("shown as the owner's: {} {}", c.origin, c.content));
    }
    if x.answer.as_ref().map(|a| &a["approved"]) != Some(&json!(0)) {
        return Err(format!("answer {:?}", x.answer));
    }
    let store = Store::open(&x.home.join("global.db")).map_err(|e| format!("{e:?}"))?;
    for (_, bytes) in store.stored().map_err(|e| format!("{e:?}"))? {
        let v: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
        let kind = v["predicate"]["header"]["kind"].as_str().unwrap_or("");
        if kind != "decision.proposed" && kind.starts_with("decision.") {
            return Err(format!("global.db holds {kind}"));
        }
    }
    Ok(())
}

/// The approved candidate, with its certainty.
fn approved(w: &mut World) -> Result<(String, Value), String> {
    let x = world(w)?;
    x.run()?;
    let c = x.only()?;
    if c.origin != "owner_approved_proposal" {
        return Err(format!("origin {}: {}", c.origin, c.content));
    }
    let certainty = c.content["approval"]["certainty"]
        .as_str()
        .unwrap_or("")
        .to_string();
    Ok((certainty, c.content.clone()))
}

/// S9: Then the decision is flagged uncertain.
pub fn flagged_uncertain(w: &mut World, _text: &str) -> Result<(), String> {
    match approved(w)? {
        (c, _) if c == "uncertain" => Ok(()),
        (c, content) => Err(format!("certainty {c:?}: {content}")),
    }
}

/// S9 case 2: Then the decision is approved (clear and observed).
pub fn decision_approved(w: &mut World, _text: &str) -> Result<(), String> {
    match approved(w)? {
        (c, content) if c == "clear" && content["approval"]["observed"] == json!(true) => Ok(()),
        (c, content) => Err(format!("certainty {c:?}: {content}")),
    }
}

/// S9 case 2: And the added parts are listed separately and not approved.
pub fn added_listed(w: &mut World, _text: &str) -> Result<(), String> {
    let (_, content) = approved(w)?;
    let added: Vec<&str> = content["approval"]["added_after_approval"]
        .as_array()
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let want = [
        "I also added a nightly backup job.",
        "I set the cache size to 64 MB.",
    ];
    if added != want {
        return Err(format!("added_after_approval {added:?}, not {want:?}"));
    }
    let statement = content["statement"].as_str().unwrap_or("");
    if statement.contains("backup") || statement.contains("cache") {
        return Err(format!("the statement holds the additions: {statement:?}"));
    }
    Ok(())
}

/// S19: Given LLM mode is <mode>: `none` (E1a R17) or `local` (E1b R16);
/// cloud is E1c's.
pub fn llm_mode(w: &mut World, text: &str) -> Result<(), String> {
    let mode = text
        .strip_prefix("LLM mode is")
        .map(str::trim)
        .unwrap_or("");
    if mode != "none" && mode != "local" {
        return Err(format!(
            "LLM mode {mode:?} is not built yet (E1c): only none and local"
        ));
    }
    let mut x = ExtractWorld::new()?;
    x.mode = Some(mode.to_string());
    w.extract = Some(x);
    Ok(())
}

/// The model name S19 case 2 asks the fake runtime for.
const S19_MODEL: &str = "s19-fake";

/// S19: When a whole simulated week runs: a week of the simulator's
/// sessions, captured live, with proposals and replies, then extraction in
/// the mode set (E1a R18). Mode local (E1b R16) first adds one session
/// that ended, so the model is asked, and extracts against a fake runtime
/// on loopback.
pub fn simulated_week(w: &mut World, _text: &str) -> Result<(), String> {
    let x = world(w)?;
    let local = match x.mode.as_deref() {
        Some("none") => false,
        Some("local") => true,
        _ => return Err("no LLM mode was set".into()),
    };
    if local {
        // A first start creates the stores; then one ended session.
        stop(x.start()?)?;
        x.turns = vec![
            (
                Role::Agent,
                "We could use SQLite for the store, since it is simple and local.".into(),
            ),
            (Role::Owner, "yes".into()),
        ];
        x.ended = true;
        x.append_turns()?;
        let rt = crate::fake_runtime::FakeRuntime::start(|_| "{\"decisions\": []}".to_string())
            .map_err(|e| format!("fake runtime: {e}"))?;
        x.runtime = Some(rt);
    }
    // 3 hosts × 2 sessions, a turn every 1 to 6 hours of virtual time:
    // 360 turns span more than a week (checked below).
    let cfg = sim::SimConfig {
        turns: 360,
        min_gap_ms: 60 * 60 * 1000,
        max_gap_ms: 6 * 60 * 60 * 1000,
        ..sim::SimConfig::default()
    };
    let turns = sim::turns(19, &cfg);
    let span = turns.iter().map(|t| t.at_ms).max().unwrap_or(0);
    if span < 7 * 24 * 60 * 60 * 1000 {
        return Err(format!(
            "the simulated run spans {span} ms, less than a week"
        ));
    }
    let running = x.start()?;
    for t in &turns {
        let (role, text) = if t.seq % 2 == 0 {
            let text = if t.seq % 6 == 0 {
                format!("I recommend option {} for {}.", t.seq, t.session_id)
            } else {
                t.text.clone()
            };
            ("agent", text)
        } else {
            (
                "owner",
                if t.seq % 4 == 1 {
                    "yes".into()
                } else {
                    t.text.clone()
                },
            )
        };
        let body = json!({
            "turn_id": format!("{}-{}-{}", t.host, t.session_id, t.seq),
            "host": t.host,
            "session_id": t.session_id,
            "project": format!("/sim/{}", t.project),
            "role": role,
            "text": text,
        })
        .to_string();
        let (mut s, th) = connect(&running)?;
        let d = phrone_cli::deliver(&mut s, body.as_bytes());
        drop(s);
        let _ = th.join();
        if !matches!(d, phrone_cli::Delivery::Stored) {
            return Err(format!("turn {}: {d:?}", t.seq));
        }
    }
    let body = match x.runtime_addr() {
        Some(a) => json!({"mode": "local", "model": S19_MODEL, "port": a.port()}),
        None => json!({}),
    };
    let answer = extract(&running, &body)?;
    stop(running)?;
    if answer["proposals"].as_u64().unwrap_or(0) == 0 {
        return Err(format!("the week held no proposal to extract: {answer}"));
    }
    x.provider_calls = x.runtime.as_ref().map_or(0, |r| r.requests());
    x.answer = Some(answer);
    Ok(())
}

/// S19: Then zero network calls are made.
/// - Mode none (E1a R17, R18): extraction ran and no provider was built or
///   called.
/// - Mode local (E1b R16): extraction ran as a local run, every model call
///   went to the fake runtime on loopback and succeeded, and at least one
///   was made. The daemon's client connects only to `127.0.0.1` or `::1`
///   (R6); the source checks hold the rest (no other TCP or UDP socket in
///   cli, core or daemon, `daemon/tests/no_tcp.rs`).
pub fn zero_network_calls(w: &mut World, _text: &str) -> Result<(), String> {
    let x = world(w)?;
    let Some(answer) = x.answer.as_ref() else {
        return Err("nothing ran".into());
    };
    match x.mode.as_deref() {
        Some("none") => {
            if x.provider_calls != 0 {
                return Err(format!("{} provider calls", x.provider_calls));
            }
            if answer.get("model_candidates").is_some() {
                return Err(format!("mode none ran a local run: {answer}"));
            }
        }
        Some("local") => {
            if x.runtime_addr().is_none_or(|a| !a.ip().is_loopback()) {
                return Err(format!("no loopback runtime: {:?}", x.runtime_addr()));
            }
            if x.provider_calls == 0 {
                return Err("mode local made no model call".into());
            }
            if answer["model_failed"] != json!(0) {
                return Err(format!("a model call failed: {answer}"));
            }
        }
        other => return Err(format!("mode {other:?}")),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::minus_31_minutes;

    #[test]
    fn minus_31_minutes_crosses_days_and_years() {
        assert_eq!(
            minus_31_minutes("2026-12-07T10:40:05.123Z").as_deref(),
            Some("2026-12-07T10:09:05.123Z")
        );
        assert_eq!(
            minus_31_minutes("2027-01-01T00:10:00.000Z").as_deref(),
            Some("2026-12-31T23:39:00.000Z")
        );
        assert_eq!(
            minus_31_minutes("2028-03-01T00:00:00.000Z").as_deref(),
            Some("2028-02-29T23:29:00.000Z")
        );
        assert_eq!(minus_31_minutes("nonsense"), None);
    }
}

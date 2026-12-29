//! S14 steps (specs/R1a R21; decisions 034, 065 §5; invariant I4): two
//! sessions on two hosts answer one question differently; both answers are
//! extracted by the real daemon, then reviewed over the owner route with a
//! fake presence check (R22). Confirming the second gives the conflict and
//! the owner's choice is asked; neither answer becomes active without it.

use std::io::{BufRead, BufReader, Write as _};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::Arc;

use phrone_core::keys::KeyRing;
use phrone_core::keys::testing::FixedMasterKey;
use phrone_core::ledger::Ledger;
use phrone_core::store::testing::FixedClock;
use phrone_core::store::{Store, SystemClock, UuidV7Ids};
use phrone_core::turnlog::{NewTurn, Role, Standing, TurnLog};
use phroned::owner::testing::{Answer, FakePresence};
use serde_json::{Value, json};

use crate::scenario::World;

const MASTER: [u8; 32] = [0x14; 32];
const PROJECT: &str = "/work/s14";

/// One session's answer: host, question, answer.
#[derive(Debug, Clone)]
struct Said {
    host: String,
    question: String,
    answer: String,
}

/// The S14 world: the home, the sessions, and what the review saw.
#[derive(Debug)]
pub struct ReviewWorld {
    home: PathBuf,
    uid: u32,
    said: Vec<Said>,
    /// The answer of confirming the second proposal (the conflict, if any).
    second: Option<Value>,
    /// Proposal ids by answer text.
    ids: std::collections::BTreeMap<String, String>,
    /// The question the first answer was confirmed into.
    question: Option<String>,
}

impl Drop for ReviewWorld {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

/// Every connection is this user's, from the expected `phrone` binary
/// (extraction needs it, E1a R11; the owner route's gate is the presence
/// check, R13).
struct Peers {
    uid: u32,
    exe: PathBuf,
}

impl phroned::PeerSource for Peers {
    fn peer(&self, _s: &UnixStream) -> std::io::Result<phroned::Peer> {
        Ok(phroned::Peer {
            uid: self.uid,
            pid: 4314,
        })
    }
    fn exe(&self, _pid: u32) -> std::io::Result<PathBuf> {
        Ok(self.exe.clone())
    }
}

const SHIM: &[u8] = b"the phrone binary of the S14 scenario steps";

/// `answers "<question>" with "<answer>"` → (question, answer).
fn two_quoted(text: &str) -> Option<(String, String)> {
    let parts: Vec<&str> = text.split('"').collect();
    // a "q" with "a"  →  ["a ", q, " with ", a, ""]
    if parts.len() < 5 {
        return None;
    }
    Some((parts[1].to_string(), parts[3].to_string()))
}

/// The host named at the start of the step ("a Claude Code session", "a
/// Kiro session").
fn host_of(text: &str) -> String {
    let t = text.trim_start_matches("a ").trim_start_matches("an ");
    let name = t.split(" session").next().unwrap_or(t);
    match name {
        "Claude Code" => "claude-code".into(),
        other => other.to_lowercase().replace(' ', "-"),
    }
}

impl ReviewWorld {
    fn new() -> Result<ReviewWorld, String> {
        use std::os::unix::fs::MetadataExt;
        use std::sync::atomic::{AtomicU64, Ordering};
        static N: AtomicU64 = AtomicU64::new(0);
        let home = std::env::temp_dir().join(format!(
            "phs14-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        std::fs::create_dir_all(&home).map_err(|e| format!("{}: {e}", home.display()))?;
        let uid = std::fs::metadata(&home)
            .map_err(|e| format!("{}: {e}", home.display()))?
            .uid();
        std::fs::write(home.join("fake-phrone"), SHIM).map_err(|e| format!("shim: {e}"))?;
        Ok(ReviewWorld {
            home,
            uid,
            said: Vec::new(),
            second: None,
            ids: Default::default(),
            question: None,
        })
    }

    fn start(&self) -> Result<Arc<phroned::Running>, String> {
        let cfg = phroned::Config {
            home: self.home.clone(),
            master: Box::new(FixedMasterKey(MASTER)),
            peers: Box::new(Peers {
                uid: self.uid,
                exe: self.home.join("fake-phrone"),
            }),
            expected_shim: Some(
                sha2::Digest::finalize(sha2::Digest::chain_update(
                    <sha2::Sha256 as sha2::Digest>::new(),
                    SHIM,
                ))
                .into(),
            ),
            cap: phroned::limits::DEFAULT_CAP,
            anchor: None,
        };
        phroned::Daemon::start_unbound_with_presence(cfg, FakePresence::new(Answer::Pass))
            .map(Arc::new)
            .map_err(|e| format!("start: {e}"))
    }

    fn keys(&self) -> Result<KeyRing, String> {
        KeyRing::open(&self.home.join("keys.db"), Box::new(FixedMasterKey(MASTER)))
            .map_err(|e| format!("keys.db: {e:?}"))
    }

    /// Each session: the assistant proposes the answer, the owner approves;
    /// ended 31 minutes ago so extraction reads it (E1a R9).
    fn append_sessions(&self) -> Result<(), String> {
        let now = phrone_core::store::Clock::now(&mut SystemClock);
        let at = crate::extract_steps::minus_31_minutes(&now)
            .ok_or_else(|| format!("cannot move {now} back"))?;
        let store = Store::open_with_keys(
            &self.home.join("turns.db"),
            Box::new(FixedClock(at)),
            Box::new(UuidV7Ids),
            self.keys()?,
        )
        .map_err(|e| format!("turns.db: {e:?}"))?;
        let mut tl = TurnLog::open(store).map_err(|e| format!("turns.db: {e:?}"))?;
        for (i, s) in self.said.iter().enumerate() {
            let session = format!("s14-session-{i}");
            let turns = [
                (
                    Role::Agent,
                    format!("For \"{}\" I recommend: {}.", s.question, s.answer),
                ),
                (Role::Owner, "Yes, go with that.".to_string()),
            ];
            for (j, (role, text)) in turns.into_iter().enumerate() {
                tl.append(NewTurn {
                    turn_id: format!("s14-{i}-{j}"),
                    host: s.host.clone(),
                    session_id: session.clone(),
                    project: PROJECT.into(),
                    role,
                    text,
                    standing: match role {
                        Role::Owner => Standing::HumanObserved,
                        Role::Agent => Standing::Agent,
                    },
                    caller: json!({"verified": true, "scenario": "S14"}),
                })
                .map_err(|e| format!("append: {e:?}"))?;
            }
        }
        Ok(())
    }

    /// Extract with the real daemon; the proposals' ids by answer text.
    fn extract(&mut self, r: &Arc<phroned::Running>) -> Result<(), String> {
        crate::extract_steps::extract(r, &serde_json::json!({}))?;
        let l = self.ledger()?;
        let queue = phrone_core::review::queue(&l, "global");
        for s in &self.said {
            let found = queue.iter().find(|i| {
                // The answer ends the statement; the question (quoted in
                // it) may contain another answer's words.
                i.statement
                    .as_deref()
                    .is_some_and(|st| st.trim_end_matches(['.', ' ']).ends_with(s.answer.as_str()))
            });
            match found {
                Some(i) => {
                    self.ids.insert(s.answer.clone(), i.id.clone());
                }
                None => {
                    return Err(format!(
                        "no proposal extracted for {:?}; queue: {:?}",
                        s.answer,
                        queue.iter().map(|i| &i.statement).collect::<Vec<_>>()
                    ));
                }
            }
        }
        let distinct: std::collections::BTreeSet<&String> = self.ids.values().collect();
        if distinct.len() != self.said.len() {
            return Err(format!("the answers share a proposal: {:?}", self.ids));
        }
        Ok(())
    }

    fn ledger(&self) -> Result<Ledger, String> {
        let store = Store::open_with_keys(
            &self.home.join("global.db"),
            Box::new(SystemClock),
            Box::new(UuidV7Ids),
            self.keys()?,
        )
        .map_err(|e| format!("global.db: {e:?}"))?;
        Ledger::open(store).map_err(|e| format!("global.db: {e:?}"))
    }
}

/// One owner-route session over a socket pair: open `review`, pass.
struct Route {
    r: BufReader<UnixStream>,
    w: UnixStream,
    t: Option<std::thread::JoinHandle<()>>,
}

impl Route {
    fn open(run: &Arc<phroned::Running>) -> Result<Route, String> {
        let (client, server) = UnixStream::pair().map_err(|e| format!("socketpair: {e}"))?;
        let run = Arc::clone(run);
        let t = std::thread::spawn(move || run.serve_owner_stream(server));
        let w = client.try_clone().map_err(|e| e.to_string())?;
        let mut route = Route {
            r: BufReader::new(client),
            w,
            t: Some(t),
        };
        route.send(&json!({"open": "review"}))?;
        loop {
            let v = route.recv()?;
            if v.get("asking").is_some() {
                continue;
            }
            return if v["open"] == json!(true) {
                Ok(route)
            } else {
                Err(format!("the session did not open: {v}"))
            };
        }
    }

    fn send(&mut self, v: &Value) -> Result<(), String> {
        let mut l = v.to_string();
        l.push('\n');
        self.w
            .write_all(l.as_bytes())
            .map_err(|e| format!("send: {e}"))
    }

    fn recv(&mut self) -> Result<Value, String> {
        let mut l = String::new();
        self.r.read_line(&mut l).map_err(|e| format!("read: {e}"))?;
        serde_json::from_str(&l).map_err(|e| format!("answer {l:?}: {e}"))
    }

    fn ask(&mut self, v: &Value) -> Result<Value, String> {
        self.send(v)?;
        self.recv()
    }

    fn close(mut self) {
        let _ = self.w.shutdown(std::net::Shutdown::Both);
        if let Some(t) = self.t.take() {
            let _ = t.join();
        }
    }
}

fn world(w: &mut World) -> Result<&mut ReviewWorld, String> {
    w.review
        .as_mut()
        .ok_or_else(|| "no S14 world: a Given step must come first".into())
}

/// Given a <host> session answers "<question>" with "<answer>".
pub fn session_answers(w: &mut World, text: &str) -> Result<(), String> {
    let (question, answer) = two_quoted(text).ok_or("a question and an answer, quoted")?;
    if w.review.is_none() {
        w.review = Some(ReviewWorld::new()?);
    }
    world(w)?.said.push(Said {
        host: host_of(text),
        question,
        answer,
    });
    Ok(())
}

/// Then you are asked to choose: extract both, confirm the first into the
/// question (your explicit act), confirm the second: the answer is the
/// conflict naming the first, and nothing of the second is written.
pub fn asked_to_choose(w: &mut World, _text: &str) -> Result<(), String> {
    let x = world(w)?;
    let [first, second] = x.said.as_slice() else {
        return Err(format!("two sessions, not {}", x.said.len()));
    };
    let (first, second) = (first.clone(), second.clone());
    if first.question != second.question || first.answer == second.answer {
        return Err("the sessions must answer one question differently".into());
    }
    // A first start creates the stores and the registry.
    let r = x.start()?;
    stop(r)?;
    x.append_sessions()?;
    let r = x.start()?;
    x.extract(&r)?;
    let a = x.ids[&first.answer].clone();
    let b = x.ids[&second.answer].clone();
    let mut route = Route::open(&r)?;
    let one = route.ask(&json!({"op": "confirm", "id": a, "new_question": first.question}))?;
    if one.get("ok").is_none() {
        route.close();
        return Err(format!("confirming the first answer: {one}"));
    }
    let qid = one["ok"]["question"].clone();
    x.question = qid.as_str().map(str::to_string);
    let two = route.ask(&json!({"op": "confirm", "id": b, "question": qid}))?;
    route.close();
    stop(r)?;
    if two["error"]["type"] != "conflict" || two["error"]["active"]["id"] != json!(a) {
        return Err(format!(
            "confirming the second answer gave {two}, not the conflict"
        ));
    }
    x.second = Some(two);
    Ok(())
}

/// And neither answer wins silently: the second answer is still Proposed,
/// and the only active answer is the one you confirmed (I4).
pub fn neither_wins_silently(w: &mut World, _text: &str) -> Result<(), String> {
    let x = world(w)?;
    if x.second.is_none() {
        return Err("the choice was not asked".into());
    }
    let l = x.ledger()?;
    let a = &x.ids[&x.said[0].answer];
    let b = &x.ids[&x.said[1].answer];
    let state = |id: &str| l.object(id).map(|o| o.state).unwrap_or("missing");
    if state(b) != "Proposed" {
        return Err(format!("the second answer is {}, not Proposed", state(b)));
    }
    if state(a) != "Active" {
        return Err(format!("the answer you confirmed is {}", state(a)));
    }
    if l.evidence().iter().any(|id| id == b) {
        return Err("the second answer became active without your choice".into());
    }
    let q = x
        .question
        .as_deref()
        .ok_or("no question was confirmed into")?;
    if l.recall(q).as_deref() != Some(a.as_str()) {
        return Err(format!("the question's active answer is {:?}", l.recall(q)));
    }
    Ok(())
}

fn stop(r: Arc<phroned::Running>) -> Result<(), String> {
    Arc::try_unwrap(r)
        .map_err(|_| "a connection still holds the daemon".to_string())?
        .stop();
    Ok(())
}

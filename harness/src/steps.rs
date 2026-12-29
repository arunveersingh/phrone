//! Scenario step definitions (specs/T3; the first ones come with C3).
//!
//! Every step works on the real core through `World::core`, or (S12, S13)
//! on the real shim and daemon through `World::hooks`. A scenario whose
//! work package has not landed stays `pending(...)` and binds no steps.

use std::collections::BTreeMap;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use phrone_core::ledger::Write;
use phrone_core::objects::LinkType;
use phrone_core::turnlog::{Role, Standing, StoredTurn};
use serde_json::{Value, json};

use crate::core_sut::CoreSut;
use crate::scenario::{Registry, World};
use crate::sim;

/// Every step definition known so far.
pub fn registry() -> Registry {
    let mut r = Registry::new();
    // S10 (C3 requirements R13)
    r.register("a candidate decision", s10_candidate_waits);
    r.register("you reject the candidate", s10_reject);
    r.register("it is never counted as evidence", s10_never_evidence);
    r.register("it is never recalled", s10_never_recalled);
    // S6 and S7 (specs/C4 R21)
    r.register("fact", c4_fact);
    r.register("active decision", c4_active_decision);
    r.register("decisions", c4_decisions_flagged);
    r.register("decision", c4_decision);
    r.register("no other decision is flagged", c4_no_other_flagged);
    r.register("question", c4_question_answered_by);
    // S12 (specs/D2 R13)
    r.register("the daemon is down", s12_daemon_down);
    r.register("a whole session of turns runs", s12_session_runs);
    r.register(
        "every hook returned in 50 ms or less",
        s12_every_hook_in_budget,
    );
    r.register("every turn is spooled", s12_every_turn_spooled);
    r.register("the daemon starts again", s12_daemon_starts);
    r.register("the spooled turns are replayed", s12_replayed);
    r.register("no turn is lost", s12_none_lost);
    // S13 (specs/D2 R14)
    r.register(
        "Claude Code, Kiro and Antigravity sessions are open at the same time",
        s13_three_hosts_open,
    );
    r.register("all three send turns at once", s13_send_at_once);
    r.register("the chain is valid", s13_chain_valid);
    r.register(
        "every turn has the right host and session",
        s13_right_host_and_session,
    );
    // S15 (specs/D3 R18)
    r.register(
        "a host whose hooks do not pass the agent's reply",
        s15_owner_only_host,
    );
    r.register(
        "you work in a session on that host and approve a proposal",
        s15_work_and_approve,
    );
    r.register(
        "the session is labelled owner_only",
        s15_labelled_owner_only,
    );
    r.register("your approval is still captured", s15_approval_captured);
    // S8, S9 and S19 (specs/E1a R23; S19 case 2: specs/E1b R16)
    use crate::extract_steps as e;
    r.register("the assistant proposes", e::assistant_proposes);
    r.register("the session ends without your approval", e::session_ends);
    r.register("you reply", e::you_reply);
    r.register(
        "the assistant then adds details to the plan",
        e::assistant_adds,
    );
    r.register(
        "the assistant then changes part of the approved plan",
        e::assistant_changes,
    );
    r.register(
        "the decision stays assistant-origin",
        e::stays_assistant_origin,
    );
    r.register(
        "it is never shown as your decision",
        e::never_shown_as_yours,
    );
    r.register("the decision is flagged uncertain", e::flagged_uncertain);
    r.register("the decision is approved", e::decision_approved);
    r.register(
        "the added parts are listed separately and not approved",
        e::added_listed,
    );
    r.register("LLM mode is", e::llm_mode);
    r.register("a whole simulated week runs", e::simulated_week);
    r.register("zero network calls are made", e::zero_network_calls);
    // S14 (specs/R1a R21)
    use crate::review_steps as rv;
    r.register("a Claude Code session answers", rv::session_answers);
    r.register("a Kiro session answers", rv::session_answers);
    r.register("you are asked to choose", rv::asked_to_choose);
    r.register("neither answer wins silently", rv::neither_wins_silently);
    r
}

fn engine() -> Value {
    json!({"type": "system", "id": "phrone-engine"})
}

fn owner() -> Value {
    json!({"type": "human", "id": "owner"})
}

fn quoted(text: &str) -> Result<&str, String> {
    let start = text.find('"').ok_or("no quoted text")?;
    let rest = &text[start + 1..];
    let end = rest.find('"').ok_or("unterminated quote")?;
    Ok(&rest[..end])
}

fn write(w: &mut World, write: Write, actor: Value, prov: &str) -> Result<String, String> {
    let core = w
        .core
        .as_mut()
        .ok_or("no core: a Given step must come first")?;
    core.ledger_mut()
        .write(write, actor, prov)
        .map(|written| written.object_id)
        .map_err(|e| format!("{e:?}"))
}

fn named(w: &World, name: &str) -> Result<String, String> {
    w.names
        .get(name)
        .cloned()
        .ok_or_else(|| format!("nothing called {name:?} was set up"))
}

/// Given a candidate decision "<statement>" waits for your review.
/// The candidate answers a confirmed question through a confirmed `answers`
/// link, so "never recalled" has something it could wrongly recall.
fn s10_candidate_waits(w: &mut World, text: &str) -> Result<(), String> {
    if !text.ends_with("waits for your review") {
        return Err(format!("unknown step: {text}"));
    }
    let statement = quoted(text)?.to_string();
    w.core = Some(CoreSut::new());
    let q = write(
        w,
        Write::QuestionRecorded {
            content: json!({"text": format!("Which choice for: {statement}?")}),
        },
        engine(),
        "engine",
    )?;
    write(
        w,
        Write::QuestionConfirmed { id: q.clone() },
        owner(),
        "human_explicit",
    )?;
    let d = write(
        w,
        Write::DecisionProposed {
            content: json!({"statement": statement}),
            origin: "assistant".into(),
        },
        engine(),
        "engine",
    )?;
    let l = write(
        w,
        Write::LinkProposed {
            link_type: LinkType::Answers,
            from: d.clone(),
            to: q.clone(),
            basis_quote: None,
        },
        engine(),
        "engine",
    )?;
    write(w, Write::LinkConfirmed { id: l }, owner(), "human_explicit")?;
    w.names.insert("candidate".into(), d);
    w.names.insert("question".into(), q);
    Ok(())
}

/// When you reject the candidate.
fn s10_reject(w: &mut World, _text: &str) -> Result<(), String> {
    let d = named(w, "candidate")?;
    write(
        w,
        Write::DecisionRejected { id: d },
        owner(),
        "human_explicit",
    )?;
    Ok(())
}

fn ledger(w: &World) -> Result<&phrone_core::ledger::Ledger, String> {
    Ok(w.core.as_ref().ok_or("no core")?.ledger())
}

/// Then it is never counted as evidence.
fn s10_never_evidence(w: &mut World, _text: &str) -> Result<(), String> {
    let d = named(w, "candidate")?;
    let l = ledger(w)?;
    let state = l
        .object(&d)
        .map(|o| o.state)
        .ok_or("the candidate is gone")?;
    if state != "Rejected" {
        return Err(format!("the candidate is {state}, not Rejected"));
    }
    if l.evidence().contains(&d) {
        return Err("a rejected candidate is counted as evidence".into());
    }
    Ok(())
}

/// And it is never recalled.
fn s10_never_recalled(w: &mut World, _text: &str) -> Result<(), String> {
    let d = named(w, "candidate")?;
    let q = named(w, "question")?;
    match ledger(w)?.recall(&q) {
        Some(x) if x == d => Err("a rejected candidate is recalled".into()),
        Some(x) => Err(format!("{q} recalls {x}, but nothing was confirmed")),
        None => Ok(()),
    }
}

// ---------------------------------------------------------------- S6, S7
// specs/C4 R21: only `Ledger` writes and the reads `objects()`, `flags()`,
// `recall()`. Names: decisions and questions by their scenario name ("D1",
// "Q"), facts as `fact:<text>`. Each decision a Then step finds flagged is
// noted in `World::log` as `flagged <id>`, for "no other decision is flagged".

/// The core, created by the first Given step that needs one.
fn ensure_core(w: &mut World) {
    if w.core.is_none() {
        w.core = Some(CoreSut::new());
    }
}

fn fact_key(text: &str) -> Result<String, String> {
    Ok(format!("fact:{}", quoted(text)?))
}

/// The first word of `rest` and what follows it.
fn word(rest: &str) -> Result<(&str, &str), String> {
    let rest = rest.trim_start();
    let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
    if end == 0 {
        return Err("a name is missing".into());
    }
    Ok((&rest[..end], rest[end..].trim_start()))
}

/// Propose and confirm a link of type `t` from `from` to `to`.
fn confirmed_link(w: &mut World, t: LinkType, from: &str, to: &str) -> Result<String, String> {
    let l = write(
        w,
        Write::LinkProposed {
            link_type: t,
            from: from.to_string(),
            to: to.to_string(),
            basis_quote: None,
        },
        engine(),
        "engine",
    )?;
    write(
        w,
        Write::LinkConfirmed { id: l.clone() },
        owner(),
        "human_explicit",
    )?;
    Ok(l)
}

/// A decision proposed by Phrone and confirmed by you, named `name`.
fn new_active_decision(w: &mut World, name: &str) -> Result<String, String> {
    let d = write(
        w,
        Write::DecisionProposed {
            content: json!({"statement": format!("decision {name}")}),
            origin: "assistant".into(),
        },
        engine(),
        "engine",
    )?;
    write(
        w,
        Write::DecisionConfirmed { id: d.clone() },
        owner(),
        "human_explicit",
    )?;
    w.names.insert(name.to_string(), d.clone());
    Ok(d)
}

/// Given fact "<text>" is active. / When fact "<text>" is revised.
fn c4_fact(w: &mut World, text: &str) -> Result<(), String> {
    let key = fact_key(text)?;
    if text.ends_with("is active") {
        ensure_core(w);
        let f = write(
            w,
            Write::FactRecorded {
                content: json!({"text": quoted(text)?}),
            },
            owner(),
            "human_explicit",
        )?;
        w.names.insert(key, f);
        Ok(())
    } else if text.ends_with("is revised") {
        let f = named(w, &key)?;
        write(
            w,
            Write::FactRevised {
                id: f,
                content: json!({"text": format!("{} (revised)", quoted(text)?)}),
            },
            owner(),
            "human_explicit",
        )?;
        Ok(())
    } else {
        Err(format!("unknown step: {text}"))
    }
}

/// Given active decision <D> assumes fact "<text>" (confirmed link).
/// And active decision <D> assumes decision <E> (confirmed link).
/// And active decision <D> is linked to decision <E> by follows only (confirmed link).
/// Given active decision <D> answers question <Q>.
fn c4_active_decision(w: &mut World, text: &str) -> Result<(), String> {
    let rest = text
        .strip_prefix("active decision")
        .ok_or_else(|| format!("unknown step: {text}"))?;
    let (name, rest) = word(rest)?;
    ensure_core(w);
    if let Some(r) = rest.strip_prefix("assumes fact") {
        let f = named(w, &fact_key(r)?)?;
        let d = new_active_decision(w, name)?;
        confirmed_link(w, LinkType::Assumes, &d, &f)?;
    } else if let Some(r) = rest.strip_prefix("assumes decision") {
        let (other, tail) = word(r)?;
        if tail != "(confirmed link)" {
            return Err(format!("unknown step: {text}"));
        }
        let e = named(w, other)?;
        let d = new_active_decision(w, name)?;
        confirmed_link(w, LinkType::Assumes, &d, &e)?;
    } else if let Some(r) = rest.strip_prefix("is linked to decision") {
        let (other, tail) = word(r)?;
        if tail != "by follows only (confirmed link)" {
            return Err(format!("unknown step: {text}"));
        }
        let e = named(w, other)?;
        let d = new_active_decision(w, name)?;
        confirmed_link(w, LinkType::Follows, &d, &e)?;
    } else if let Some(r) = rest.strip_prefix("answers question") {
        let (qname, tail) = word(r)?;
        if !tail.is_empty() {
            return Err(format!("unknown step: {text}"));
        }
        let q = write(
            w,
            Write::QuestionRecorded {
                content: json!({"text": format!("question {qname}")}),
            },
            engine(),
            "engine",
        )?;
        write(
            w,
            Write::QuestionConfirmed { id: q.clone() },
            owner(),
            "human_explicit",
        )?;
        w.names.insert(qname.to_string(), q.clone());
        let d = new_active_decision(w, name)?;
        confirmed_link(w, LinkType::Answers, &d, &q)?;
    } else {
        return Err(format!("unknown step: {text}"));
    }
    Ok(())
}

/// Whether decision `id` has a raised flag; fails if it is flagged but not
/// in Needs review, or the reverse (specs/C4 R15 last bullet).
fn is_flagged(w: &World, id: &str) -> Result<bool, String> {
    let l = ledger(w)?;
    let flagged = l.flags().iter().any(|f| f.decision == id);
    let state = l
        .objects()
        .into_iter()
        .find(|o| o.id == id)
        .map(|o| o.state)
        .ok_or_else(|| format!("{id} is not listed"))?;
    if flagged != (state == "NeedsReview") {
        return Err(format!("{id} is {state}, flagged: {flagged}"));
    }
    Ok(flagged)
}

/// Check that the decision named `name` is flagged and note it.
fn expect_flagged(w: &mut World, name: &str) -> Result<(), String> {
    let id = named(w, name)?;
    if !is_flagged(w, &id)? {
        return Err(format!("decision {name} is not flagged"));
    }
    w.log.push(format!("flagged {id}"));
    Ok(())
}

/// Then decisions <D> and <E> are flagged needs review.
fn c4_decisions_flagged(w: &mut World, text: &str) -> Result<(), String> {
    let names = text
        .strip_prefix("decisions ")
        .and_then(|r| r.strip_suffix(" are flagged needs review"))
        .ok_or_else(|| format!("unknown step: {text}"))?;
    for name in names.split(" and ") {
        expect_flagged(w, name.trim())?;
    }
    Ok(())
}

/// Then decision <D> is not flagged. / decision <D> is flagged needs review.
/// / decision <D> is kept as history. / When decision <D> supersedes
/// decision <E> as the answer to <Q>.
fn c4_decision(w: &mut World, text: &str) -> Result<(), String> {
    let rest = text
        .strip_prefix("decision")
        .ok_or_else(|| format!("unknown step: {text}"))?;
    let (name, rest) = word(rest)?;
    match rest {
        "is not flagged" => {
            let id = named(w, name)?;
            if is_flagged(w, &id)? {
                return Err(format!("decision {name} is flagged"));
            }
            Ok(())
        }
        "is flagged needs review" => expect_flagged(w, name),
        "is kept as history" => {
            let id = named(w, name)?;
            match ledger(w)?.objects().into_iter().find(|o| o.id == id) {
                Some(o) if o.state == "Superseded" => Ok(()),
                Some(o) => Err(format!("decision {name} is {}, not Superseded", o.state)),
                None => Err(format!("decision {name} is no longer listed")),
            }
        }
        _ => {
            // <D> supersedes decision <E> as the answer to <Q>
            let r = rest
                .strip_prefix("supersedes decision")
                .ok_or_else(|| format!("unknown step: {text}"))?;
            let (old, r) = word(r)?;
            let qname = r
                .strip_prefix("as the answer to ")
                .ok_or_else(|| format!("unknown step: {text}"))?
                .trim();
            let old = named(w, old)?;
            let q = named(w, qname)?;
            let d = new_active_decision(w, name)?;
            write(
                w,
                Write::DecisionSuperseded {
                    id: old,
                    by: d.clone(),
                },
                owner(),
                "human_explicit",
            )?;
            // C3 R7 refuses this link while the old answer is active.
            confirmed_link(w, LinkType::Answers, &d, &q)?;
            Ok(())
        }
    }
}

/// Then no other decision is flagged (than the ones the steps before found).
fn c4_no_other_flagged(w: &mut World, _text: &str) -> Result<(), String> {
    let others: Vec<String> = ledger(w)?
        .flags()
        .into_iter()
        .map(|f| f.decision)
        .filter(|d| !w.log.contains(&format!("flagged {d}")))
        .collect();
    if others.is_empty() {
        Ok(())
    } else {
        Err(format!("also flagged: {others:?}"))
    }
}

/// Then question <Q> is answered by decision <D>.
fn c4_question_answered_by(w: &mut World, text: &str) -> Result<(), String> {
    let rest = text
        .strip_prefix("question")
        .ok_or_else(|| format!("unknown step: {text}"))?;
    let (qname, rest) = word(rest)?;
    let dname = rest
        .strip_prefix("is answered by decision ")
        .ok_or_else(|| format!("unknown step: {text}"))?
        .trim();
    let q = named(w, qname)?;
    let d = named(w, dname)?;
    match ledger(w)?.recall(&q) {
        Some(x) if x == d => Ok(()),
        Some(x) => Err(format!("question {qname} is answered by {x}, not {dname}")),
        None => Err(format!("question {qname} has no active answer")),
    }
}

// ---------------------------------------------------------------- S12, S13
// specs/D2 R13, R14: the shim's own library (`phrone_cli`, in process) and
// the real daemon (`Daemon::start_unbound`, no bound socket), in a fresh
// `$PHRONE_HOME` under the temp dir. A sim turn with an odd `seq` is the
// owner's (`--in`), an even one the agent's reply (`--out`).

/// The in-process daemon's master key (scenario runs only).
const HOOKS_MASTER: [u8; 32] = [0x5c; 32];

/// What the S12 and S13 steps share: a home, the daemon when it is up, and
/// every turn sent with what the shim did and how long it took.
pub struct Hooks {
    home: PathBuf,
    uid: u32,
    daemon: Option<Arc<phroned::Running>>,
    sent: Vec<(sim::Turn, phrone_cli::Outcome, Duration)>,
}

impl std::fmt::Debug for Hooks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Hooks")
            .field("home", &self.home)
            .field("daemon_up", &self.daemon.is_some())
            .field("sent", &self.sent.len())
            .finish()
    }
}

impl Hooks {
    fn new(tag: &str) -> Result<Hooks, String> {
        use std::os::unix::fs::MetadataExt;
        use std::sync::atomic::{AtomicU64, Ordering};
        static N: AtomicU64 = AtomicU64::new(0);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.subsec_nanos())
            .unwrap_or(0);
        // Short: `<home>/run/phrone.sock` must fit a socket path.
        let home = std::env::temp_dir().join(format!(
            "phh-{tag}-{}-{nanos}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        std::fs::create_dir_all(&home).map_err(|e| format!("{}: {e}", home.display()))?;
        let uid = std::fs::metadata(&home)
            .map_err(|e| format!("{}: {e}", home.display()))?
            .uid();
        Ok(Hooks {
            home,
            uid,
            daemon: None,
            sent: Vec::new(),
        })
    }

    fn start(&mut self) -> Result<(), String> {
        if self.daemon.is_some() {
            return Err("the daemon is already up".into());
        }
        let cfg = phroned::Config {
            home: self.home.clone(),
            master: Box::new(phrone_core::keys::testing::FixedMasterKey(HOOKS_MASTER)),
            peers: Box::new(ThisUser(self.uid)),
            expected_shim: None,
            cap: phroned::limits::DEFAULT_CAP,
            anchor: None,
        };
        let r = phroned::Daemon::start_unbound(cfg).map_err(|e| format!("start_unbound: {e}"))?;
        self.daemon = Some(Arc::new(r));
        Ok(())
    }

    fn running(&self) -> Result<&Arc<phroned::Running>, String> {
        self.daemon
            .as_ref()
            .ok_or_else(|| "the daemon is not up".into())
    }

    /// Stop the daemon if it is up (every connection must be done).
    fn stop(&mut self) -> Result<(), String> {
        if let Some(r) = self.daemon.take() {
            Arc::try_unwrap(r)
                .map_err(|_| "a connection still holds the daemon".to_string())?
                .stop();
        }
        Ok(())
    }

    fn args(&self, t: &sim::Turn) -> phrone_cli::TurnArgs {
        phrone_cli::TurnArgs {
            role: role_of(t),
            host: t.host.clone(),
            session_id: t.session_id.clone(),
            project: t.project.clone(),
            home: self.home.clone(),
        }
    }

    /// Final entries waiting in `<home>/spool`.
    fn entries(&self) -> Result<Vec<PathBuf>, String> {
        let s = self.home.join("spool");
        if !s.exists() {
            return Ok(Vec::new());
        }
        phrone_core::spool::scan(&s)
            .map(|sc| sc.entries)
            .map_err(|e| format!("{}: {e}", s.display()))
    }

    /// Every stored turn (the daemon is stopped first).
    fn stored(&mut self) -> Result<Vec<StoredTurn>, String> {
        self.stop()?;
        let keys = phrone_core::keys::KeyRing::open(
            &self.home.join("keys.db"),
            Box::new(phrone_core::keys::testing::FixedMasterKey(HOOKS_MASTER)),
        )
        .map_err(|e| format!("keys.db: {e:?}"))?;
        let store = phrone_core::store::Store::open_with_keys(
            &self.home.join("turns.db"),
            Box::new(phrone_core::store::SystemClock),
            Box::new(phrone_core::store::UuidV7Ids),
            keys,
        )
        .map_err(|e| format!("turns.db: {e:?}"))?;
        phrone_core::turnlog::TurnLog::open(store)
            .and_then(|tl| tl.turns())
            .map_err(|e| format!("turns.db: {e:?}"))
    }

    /// I1 on `turns.db` (the daemon is stopped first).
    fn verify(&mut self) -> Result<(), String> {
        self.stop()?;
        let store = phrone_core::store::Store::open(&self.home.join("turns.db"))
            .map_err(|e| format!("turns.db: {e:?}"))?;
        store
            .verify()
            .map(|_| ())
            .map_err(|e| format!("I1: turns.db event {}: {}", e.seq, e.reason))
    }
}

impl Drop for Hooks {
    fn drop(&mut self) {
        let _ = self.stop();
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

/// A peer source for socket pairs: this user, a fixed pid, no executable.
struct ThisUser(u32);

impl phroned::PeerSource for ThisUser {
    fn peer(&self, _s: &UnixStream) -> std::io::Result<phroned::Peer> {
        Ok(phroned::Peer {
            uid: self.0,
            pid: 4242,
        })
    }
    fn exe(&self, _pid: u32) -> std::io::Result<PathBuf> {
        Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "scenario: no exe",
        ))
    }
}

fn role_of(t: &sim::Turn) -> Role {
    if t.seq.is_multiple_of(2) {
        Role::Agent
    } else {
        Role::Owner
    }
}

fn hooks(w: &mut World) -> Result<&mut Hooks, String> {
    w.hooks
        .as_mut()
        .ok_or_else(|| "no hooks: a Given step must come first".into())
}

/// Every turn sent is stored exactly once with its host, session, project,
/// role and text; nothing else is stored. Returns them in `sent` order.
fn match_stored<'a>(
    sent: &[(sim::Turn, phrone_cli::Outcome, Duration)],
    stored: &'a [StoredTurn],
) -> Result<Vec<&'a StoredTurn>, String> {
    if stored.len() != sent.len() {
        return Err(format!(
            "stored {} turns, sent {}",
            stored.len(),
            sent.len()
        ));
    }
    let mut out = Vec::with_capacity(sent.len());
    for (t, _, _) in sent {
        let hits: Vec<&StoredTurn> = stored.iter().filter(|s| s.text == t.text).collect();
        let [s] = hits.as_slice() else {
            return Err(format!("{:?} stored {} times", t.text, hits.len()));
        };
        if s.host != t.host || s.session_id != t.session_id {
            return Err(format!(
                "{:?} stored as {}/{}, sent by {}/{}",
                t.text, s.host, s.session_id, t.host, t.session_id
            ));
        }
        if s.project != t.project || s.role != role_of(t) {
            return Err(format!(
                "{:?} stored with project {:?} role {:?}, sent {:?} {:?}",
                t.text,
                s.project,
                s.role,
                t.project,
                role_of(t)
            ));
        }
        out.push(*s);
    }
    Ok(out)
}

/// S12: Given the daemon is down.
fn s12_daemon_down(w: &mut World, _text: &str) -> Result<(), String> {
    w.hooks = Some(Hooks::new("s12")?);
    Ok(())
}

/// S12: When a whole session of turns runs (three hosts, no daemon).
fn s12_session_runs(w: &mut World, _text: &str) -> Result<(), String> {
    let h = hooks(w)?;
    if h.daemon.is_some() {
        return Err("the daemon is up".into());
    }
    let cfg = sim::SimConfig::default();
    if cfg.hosts.len() != 3 {
        return Err(format!("S12 runs three hosts, not {}", cfg.hosts.len()));
    }
    for t in sim::turns(12, &cfg) {
        let a = h.args(&t);
        let t0 = Instant::now();
        let o = phrone_cli::capture(&a, t.text.as_bytes(), None);
        let took = t0.elapsed();
        h.sent.push((t, o, took));
    }
    Ok(())
}

/// S12: Then every hook returned in 50 ms or less (the `hook` budget).
fn s12_every_hook_in_budget(w: &mut World, _text: &str) -> Result<(), String> {
    let limit = crate::bench::budget("hook")?.limit;
    let h = hooks(w)?;
    if h.sent.is_empty() {
        return Err("no hook ran".into());
    }
    let slow: Vec<String> = h
        .sent
        .iter()
        .filter(|(_, _, d)| *d > limit)
        .map(|(t, _, d)| format!("{:?} took {d:?}", t.text))
        .collect();
    if slow.is_empty() {
        Ok(())
    } else {
        Err(format!("over {limit:?}: {}", slow.join("; ")))
    }
}

/// S12: And every turn is spooled (one entry each, nothing printed).
fn s12_every_turn_spooled(w: &mut World, _text: &str) -> Result<(), String> {
    let h = hooks(w)?;
    if h.sent.is_empty() {
        return Err("no turn was sent".into());
    }
    for (t, o, _) in &h.sent {
        match o {
            phrone_cli::Outcome::Spooled(p) if p.is_file() => {}
            other => return Err(format!("{:?}: {other:?}", t.text)),
        }
        if let Some(line) = phrone_cli::report_line(o) {
            return Err(format!("{:?}: printed {line:?}", t.text));
        }
    }
    let n = h.entries()?.len();
    if n != h.sent.len() {
        return Err(format!("{n} entries for {} turns", h.sent.len()));
    }
    Ok(())
}

/// S12: When the daemon starts again (start-up replay).
fn s12_daemon_starts(w: &mut World, _text: &str) -> Result<(), String> {
    hooks(w)?.start()
}

/// S12: Then the spooled turns are replayed (the spool is empty).
fn s12_replayed(w: &mut World, _text: &str) -> Result<(), String> {
    let h = hooks(w)?;
    let health = h.running()?.health();
    if health.spool.replayed != h.sent.len() as u64 || h.sent.is_empty() {
        return Err(format!(
            "replayed {} of {} turns",
            health.spool.replayed,
            h.sent.len()
        ));
    }
    if health.spool.waiting != 0 || !h.entries()?.is_empty() {
        return Err(format!("{} entries still wait", health.spool.waiting));
    }
    Ok(())
}

/// S12: And no turn is lost: none counted lost, every turn stored once
/// with its host, session, project, role and text, as an unverified caller
/// (`unverified` or `agent`, never `human_observed`), and the chain verifies.
fn s12_none_lost(w: &mut World, _text: &str) -> Result<(), String> {
    let h = hooks(w)?;
    let health = h.running()?.health();
    if health.lost_turns != 0 {
        return Err(format!(
            "{} turns lost: {:?}",
            health.lost_turns, health.lost_by_reason
        ));
    }
    let stored = h.stored()?;
    let matched = match_stored(&h.sent, &stored)?;
    for s in matched {
        let want = match s.role {
            Role::Owner => Standing::Unverified,
            Role::Agent => Standing::Agent,
        };
        if s.standing != want {
            return Err(format!("{:?} stored as {:?}", s.text, s.standing));
        }
        if s.caller["via"] != json!("spool") {
            return Err(format!(
                "{:?} not stored from the spool: {}",
                s.text, s.caller
            ));
        }
    }
    h.verify()
}

/// S13: Given Claude Code, Kiro and Antigravity sessions are open at the
/// same time (`cc`, `kiro`, `ag`; one daemon up).
fn s13_three_hosts_open(w: &mut World, _text: &str) -> Result<(), String> {
    let mut h = Hooks::new("s13")?;
    h.start()?;
    w.hooks = Some(h);
    Ok(())
}

/// S13: When all three send turns at once: one thread per host, each
/// through `phrone_cli::capture` over socket pairs served by the daemon.
/// A turn whose answer is late is spooled (R5) and then replayed.
fn s13_send_at_once(w: &mut World, _text: &str) -> Result<(), String> {
    let h = hooks(w)?;
    let running = Arc::clone(h.running()?);
    let cfg = sim::SimConfig::default();
    let turns = sim::turns(13, &cfg);
    let mut per_host: BTreeMap<String, Vec<sim::Turn>> = BTreeMap::new();
    for t in turns {
        per_host.entry(t.host.clone()).or_default().push(t);
    }
    if per_host.len() != 3 {
        return Err(format!("{} hosts, not three", per_host.len()));
    }
    let start = Arc::new(std::sync::Barrier::new(per_host.len()));
    let mut threads = Vec::new();
    for (_, ts) in per_host {
        let args: Vec<phrone_cli::TurnArgs> = ts.iter().map(|t| h.args(t)).collect();
        let r = Arc::clone(&running);
        let go = Arc::clone(&start);
        threads.push(std::thread::spawn(move || {
            go.wait();
            let mut serves = Vec::new();
            let mut out = Vec::new();
            for (t, a) in ts.into_iter().zip(args) {
                let mut connect = || -> std::io::Result<UnixStream> {
                    let (client, server) = UnixStream::pair()?;
                    let r = Arc::clone(&r);
                    serves.push(std::thread::spawn(move || r.serve_stream(server)));
                    Ok(client)
                };
                let t0 = Instant::now();
                let o = phrone_cli::capture(&a, t.text.as_bytes(), Some(&mut connect));
                out.push((t, o, t0.elapsed()));
            }
            for s in serves {
                let _ = s.join();
            }
            out
        }));
    }
    drop(running);
    for th in threads {
        let sent = th.join().map_err(|_| "a host thread panicked")?;
        h.sent.extend(sent);
    }
    if let Some((t, o, _)) = h
        .sent
        .iter()
        .find(|(_, o, _)| matches!(o, phrone_cli::Outcome::Lost { .. }))
    {
        return Err(format!("{:?}: {o:?}", t.text));
    }
    // S13 is about delivery through the daemon: replay alone must not make
    // it pass (review L2). Under load a late answer may be spooled, so at
    // least one turn, not all, must have been stored live.
    if !h
        .sent
        .iter()
        .any(|(_, o, _)| matches!(o, phrone_cli::Outcome::Stored))
    {
        return Err("no turn was stored live; all went through the spool".into());
    }
    // Late answers were spooled: replayed now, stored once.
    h.running()?.replay_now();
    let left = h.entries()?.len();
    if left != 0 {
        return Err(format!("{left} spooled turns were not replayed"));
    }
    Ok(())
}

/// S13: Then the chain is valid (I1 on turns.db).
fn s13_chain_valid(w: &mut World, _text: &str) -> Result<(), String> {
    let h = hooks(w)?;
    if h.sent.is_empty() {
        return Err("no turn was sent".into());
    }
    h.verify()
}

/// S13: And every turn has the right host and session (each stored once).
fn s13_right_host_and_session(w: &mut World, _text: &str) -> Result<(), String> {
    let h = hooks(w)?;
    if h.sent.is_empty() {
        return Err("no turn was sent".into());
    }
    let stored = h.stored()?;
    match_stored(&h.sent, &stored).map(|_| ())
}

// ---------------------------------------------------------------- S15
// specs/D3 R18: the test-only mapping `test-owner-only` (no agent event,
// `phrone-core/testing`), the hook's own path (`phrone_cli::hook::hook_turn`:
// `adapter::read`, then D2's `capture`) and the real daemon
// (`start_unbound`, socket pairs).

const S15_HOST: &str = "test-owner-only";
const S15_SESSION: &str = "s15-session";
const S15_PROJECT: &str = "/work/s15";
/// The owner's turns of the session; the last is the approval.
const S15_TURNS: [&str; 3] = [
    "Should the API use HTTP and JSON or gRPC?",
    "Explain the trade-off for browser clients.",
    "Approved: use HTTP and JSON for the public API.",
];

/// S15: Given a host whose hooks do not pass the agent's reply.
fn s15_owner_only_host(w: &mut World, _text: &str) -> Result<(), String> {
    let m = phrone_core::adapter::builtin(S15_HOST)
        .ok_or("no test-owner-only mapping (phrone-core `testing`)")?;
    if m.capture_mode() != phrone_core::adapter::CaptureMode::OwnerOnly {
        return Err(format!("{S15_HOST} has an agent event"));
    }
    let mut h = Hooks::new("s15")?;
    h.start()?;
    w.hooks = Some(h);
    Ok(())
}

/// S15: When you work in a session on that host and approve a proposal:
/// each owner turn goes through the hook's path as the host's payload.
fn s15_work_and_approve(w: &mut World, _text: &str) -> Result<(), String> {
    let m = phrone_core::adapter::builtin(S15_HOST).ok_or("no test-owner-only mapping")?;
    let h = hooks(w)?;
    let running = Arc::clone(h.running()?);
    let args = phrone_cli::hook::HookArgs {
        host: S15_HOST.into(),
        home: h.home.clone(),
        record: false,
    };
    let no_env = |_: &str| None;
    for (i, text) in S15_TURNS.iter().enumerate() {
        // The payload as the mapping reads it (event, session, project, text).
        let payload = serde_json::json!({
            "event": "Prompt",
            "session_id": S15_SESSION,
            "project": S15_PROJECT,
            "prompt": text,
            "unrelated": {"ignored": true},
        })
        .to_string();
        let mut serve = None;
        let mut connect = || -> std::io::Result<UnixStream> {
            let (client, server) = UnixStream::pair()?;
            let r = Arc::clone(&running);
            serve = Some(std::thread::spawn(move || r.serve_stream(server)));
            Ok(client)
        };
        let t0 = Instant::now();
        let o =
            phrone_cli::hook::hook_turn(&args, m, payload.as_bytes(), &no_env, Some(&mut connect));
        let took = t0.elapsed();
        if let Some(s) = serve {
            let _ = s.join();
        }
        if !matches!(o, phrone_cli::Outcome::Stored) {
            return Err(format!("{text:?}: {o:?}"));
        }
        let turn = sim::Turn {
            host: S15_HOST.into(),
            session_id: S15_SESSION.into(),
            project: S15_PROJECT.into(),
            // Odd: the owner's (role_of).
            seq: 2 * i as u32 + 1,
            at_ms: 0,
            text: (*text).into(),
        };
        h.sent.push((turn, o, took));
    }
    Ok(())
}

/// S15: Then the session is labelled owner_only (computed: decision 049).
fn s15_labelled_owner_only(w: &mut World, _text: &str) -> Result<(), String> {
    let h = hooks(w)?;
    let capture = h.running()?.health().capture;
    match capture.get(S15_HOST) {
        Some(&"owner_only") => Ok(()),
        other => Err(format!("{S15_HOST} capture is {other:?}, not owner_only")),
    }
}

/// S15: And your approval is still captured: every owner turn, the approval
/// among them, is stored once with its text; the chain verifies (I1).
fn s15_approval_captured(w: &mut World, _text: &str) -> Result<(), String> {
    let h = hooks(w)?;
    if h.sent.len() != S15_TURNS.len() {
        return Err(format!(
            "sent {} turns, not {}",
            h.sent.len(),
            S15_TURNS.len()
        ));
    }
    let stored = h.stored()?;
    let matched = match_stored(&h.sent, &stored)?;
    let approval = S15_TURNS[S15_TURNS.len() - 1];
    if !matched
        .iter()
        .any(|s| s.text == approval && s.role == Role::Owner)
    {
        return Err("the approval was not stored as the owner's".into());
    }
    h.verify()
}

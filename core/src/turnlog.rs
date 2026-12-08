//! The turn log, `turns.db` (specs/D1 R12, R13, R15; decisions 039 §2,
//! 052 Q3): a C1/C2 `Store`, one `turn.captured` event per turn, the text
//! encrypted under the session's content key `turn:<host>:<session_id>`.
//!
//! Metadata (turn id, host, session, project, role, standing, caller) is in
//! clear in the event body; the text is only in the encrypted content.
//! Provenance is `human_observed` for standing `HumanObserved` only, else
//! `platform` (design §4).

use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde_json::{Value, json};

use crate::store::{Appended, NewEvent, Store, StoreError};

/// The event kind of a stored turn.
pub const TURN_KIND: &str = "turn.captured";
const FORGOTTEN_KIND: &str = "content.forgotten";

/// Who spoke.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Owner,
    Agent,
}

impl Role {
    pub fn as_str(self) -> &'static str {
        match self {
            Role::Owner => "owner",
            Role::Agent => "agent",
        }
    }

    pub fn parse(s: &str) -> Option<Role> {
        match s {
            "owner" => Some(Role::Owner),
            "agent" => Some(Role::Agent),
            _ => None,
        }
    }
}

/// The standing the daemon gave a turn (R9, R13).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    HumanObserved,
    Unverified,
    OverCap,
    Agent,
}

impl Standing {
    pub fn as_str(self) -> &'static str {
        match self {
            Standing::HumanObserved => "human_observed",
            Standing::Unverified => "unverified",
            Standing::OverCap => "over_cap",
            Standing::Agent => "agent",
        }
    }

    pub fn parse(s: &str) -> Option<Standing> {
        match s {
            "human_observed" => Some(Standing::HumanObserved),
            "unverified" => Some(Standing::Unverified),
            "over_cap" => Some(Standing::OverCap),
            "agent" => Some(Standing::Agent),
            _ => None,
        }
    }

    fn index(self) -> usize {
        match self {
            Standing::HumanObserved => 0,
            Standing::Unverified => 1,
            Standing::OverCap => 2,
            Standing::Agent => 3,
        }
    }
}

/// A turn to append; `standing` and `caller` are set by the daemon.
#[derive(Clone, Debug)]
pub struct NewTurn {
    pub turn_id: String,
    pub host: String,
    pub session_id: String,
    pub project: String,
    pub role: Role,
    pub text: String,
    pub standing: Standing,
    pub caller: Value,
}

/// A stored turn, decrypted (tests, simulator).
#[derive(Clone, Debug, PartialEq)]
pub struct StoredTurn {
    pub seq: u64,
    pub event_id: String,
    pub turn_id: String,
    pub host: String,
    pub session_id: String,
    pub project: String,
    pub role: Role,
    pub standing: Standing,
    pub text: String,
    pub caller: Value,
    /// The store clock when the turn was stored (header `recorded_at`).
    pub recorded_at: String,
}

/// Turn-log errors.
#[derive(Debug)]
pub enum TurnLogError {
    /// The turn id is already stored, as this event id (R12).
    Duplicate {
        event_id: String,
    },
    Store(StoreError),
    Invalid(String),
}

impl From<StoreError> for TurnLogError {
    fn from(e: StoreError) -> Self {
        TurnLogError::Store(e)
    }
}

/// The turn log over one `Store`.
pub struct TurnLog {
    store: Store,
    /// turn id → event id (R12).
    ids: HashMap<String, String>,
    /// `(host, session)` → owner turns standing `HumanObserved` (R13).
    owner: BTreeMap<(String, String), u64>,
    /// Stored turns by standing, indexed by `Standing::index`.
    by_standing: [u64; 4],
    /// Every host with at least one stored turn (specs/D3 R16).
    hosts: BTreeSet<String>,
    /// Every `(host, session)` with at least one stored turn (specs/E1a).
    sessions: BTreeSet<(String, String)>,
    /// specs/D3d R4: project → order of its newest turn (higher is newer).
    project_last: HashMap<String, u64>,
    /// Turns counted so far (the order used by `project_last`).
    counted: u64,
}

/// The content-key subject of a session (R15).
pub fn subject(host: &str, session_id: &str) -> String {
    format!("turn:{host}:{session_id}")
}

impl TurnLog {
    /// Verify the chain, then rebuild the turn-id set and the per-session
    /// counts of `HumanObserved` owner turns.
    pub fn open(store: Store) -> Result<TurnLog, TurnLogError> {
        if let Err(e) = store.verify() {
            return Err(TurnLogError::Invalid(format!(
                "turns.db chain does not verify at event {}: {}",
                e.seq, e.reason
            )));
        }
        let mut tl = TurnLog {
            store,
            ids: HashMap::new(),
            owner: BTreeMap::new(),
            by_standing: [0; 4],
            hosts: BTreeSet::new(),
            sessions: BTreeSet::new(),
            project_last: HashMap::new(),
            counted: 0,
        };
        for (seq, bytes) in tl.store.stored()? {
            let v: Value = serde_json::from_slice(&bytes)
                .map_err(|e| TurnLogError::Invalid(format!("event {seq}: not JSON: {e}")))?;
            let p = &v["predicate"];
            match p["header"]["kind"].as_str() {
                Some(TURN_KIND) => {}
                Some(FORGOTTEN_KIND) => continue,
                other => {
                    return Err(TurnLogError::Invalid(format!(
                        "event {seq}: kind {other:?} does not belong in the turn log"
                    )));
                }
            }
            let m = Meta::from_body(seq, &p["body"])?;
            let event_id = p["header"]["event_id"]
                .as_str()
                .ok_or_else(|| TurnLogError::Invalid(format!("event {seq}: no event_id")))?;
            if tl
                .ids
                .insert(m.turn_id.clone(), event_id.to_string())
                .is_some()
            {
                return Err(TurnLogError::Invalid(format!(
                    "event {seq}: turn id {:?} stored twice",
                    m.turn_id
                )));
            }
            tl.count(&m.host, &m.session_id, m.role, m.standing);
            tl.seen_project(&m.project);
        }
        Ok(tl)
    }

    /// Append one turn (one event); refuses a known `turn_id`.
    pub fn append(&mut self, t: NewTurn) -> Result<Appended, TurnLogError> {
        self.append_at(t, None)
    }

    /// As `append`, with the time the turn occurred (RFC 3339, checked by
    /// the caller); `None` means "when it was recorded".
    pub fn append_at(
        &mut self,
        t: NewTurn,
        occurred_at: Option<String>,
    ) -> Result<Appended, TurnLogError> {
        if let Some(event_id) = self.ids.get(&t.turn_id) {
            return Err(TurnLogError::Duplicate {
                event_id: event_id.clone(),
            });
        }
        check_new(&t)?;
        let provenance = match t.standing {
            Standing::HumanObserved => "human_observed",
            _ => "platform",
        };
        let ev = NewEvent {
            kind: TURN_KIND.into(),
            actor: json!({"type": "service", "id": format!("phroned@{}", crate::version())}),
            provenance: provenance.into(),
            occurred_at,
            body: json!({
                "turn_id": t.turn_id,
                "host": t.host,
                "session_id": t.session_id,
                "project": t.project,
                "role": t.role.as_str(),
                "standing": t.standing.as_str(),
                "caller": t.caller,
            }),
        };
        let a = self.store.append_content(
            ev,
            &subject(&t.host, &t.session_id),
            &json!({"text": t.text}),
        )?;
        self.ids.insert(t.turn_id.clone(), a.event_id.clone());
        self.count(&t.host, &t.session_id, t.role, t.standing);
        self.seen_project(&t.project);
        Ok(a)
    }

    /// The event id that stores `turn_id`.
    pub fn event_of(&self, turn_id: &str) -> Option<String> {
        self.ids.get(turn_id).cloned()
    }

    /// Owner turns of `(host, session)` standing `HumanObserved`.
    pub fn owner_turns(&self, host: &str, session: &str) -> u64 {
        self.owner
            .get(&(host.to_string(), session.to_string()))
            .copied()
            .unwrap_or(0)
    }

    /// Every session with at least one `HumanObserved` owner turn, with its
    /// count, ordered by `(host, session)`.
    pub fn owner_sessions(&self) -> impl Iterator<Item = (&str, &str, u64)> {
        self.owner
            .iter()
            .map(|((h, s), n)| (h.as_str(), s.as_str(), *n))
    }

    /// Every host with at least one stored turn, in order (specs/D3 R16).
    pub fn hosts(&self) -> impl Iterator<Item = &str> {
        self.hosts.iter().map(String::as_str)
    }

    /// Stored turns of one standing (health, R19).
    pub fn count_of(&self, standing: Standing) -> u64 {
        self.by_standing[standing.index()]
    }

    /// Every `(host, session)` with at least one stored turn, ordered
    /// (specs/E1a design §1). A forgotten session may still be listed.
    pub fn sessions(&self) -> Vec<(String, String)> {
        self.sessions.iter().cloned().collect()
    }

    /// Every stored turn, decrypted, in store order.
    pub fn turns(&self) -> Result<Vec<StoredTurn>, TurnLogError> {
        self.collect(Only::All).map(|(t, _)| t)
    }

    /// Every turn whose text is still there, in store order, in one pass
    /// over the store (specs/E1a R14; review finding 3: extraction reads
    /// the log once, not once per session). A turn event that cannot be
    /// read is left out and its sequence number listed (R14b, decision
    /// 064); only a store that cannot be listed fails.
    pub fn live_turns(&self) -> Result<LiveTurns, TurnLogError> {
        self.collect(Only::Live)
            .map(|(turns, unreadable)| LiveTurns { turns, unreadable })
    }

    /// The turns of one session in store order, leaving out turns whose
    /// text was forgotten (specs/E1a R14).
    pub fn session_turns(
        &self,
        host: &str,
        session: &str,
    ) -> Result<Vec<StoredTurn>, TurnLogError> {
        self.collect(Only::Session(host, session)).map(|(t, _)| t)
    }

    /// `turns()` (every turn; a forgotten text is an error), or the live
    /// turns of every session or of one (a forgotten text is left out).
    /// With `Only::Live`, an event that cannot be read is listed in the
    /// second value instead of failing the whole read.
    fn collect(&self, only: Only<'_>) -> Result<(Vec<StoredTurn>, Vec<u64>), TurnLogError> {
        let mut out = Vec::new();
        let mut unreadable = Vec::new();
        for (seq, bytes) in self.store.stored()? {
            match self.read_one(seq, &bytes, only) {
                Ok(Some(t)) => out.push(t),
                Ok(None) => {}
                Err(_) if only == Only::Live => unreadable.push(seq),
                Err(e) => return Err(e),
            }
        }
        Ok((out, unreadable))
    }

    /// One stored event as a turn: `None` when it is not a turn, is of
    /// another session, or its text was forgotten (except for `All`).
    fn read_one(
        &self,
        seq: u64,
        bytes: &[u8],
        only: Only<'_>,
    ) -> Result<Option<StoredTurn>, TurnLogError> {
        let v: Value = serde_json::from_slice(bytes)
            .map_err(|e| TurnLogError::Invalid(format!("event {seq}: not JSON: {e}")))?;
        let p = &v["predicate"];
        if p["header"]["kind"].as_str() != Some(TURN_KIND) {
            return Ok(None);
        }
        let m = Meta::from_body(seq, &p["body"])?;
        if let Only::Session(h, s) = only
            && (m.host != h || m.session_id != s)
        {
            return Ok(None);
        }
        let content = match self.store.content(seq)? {
            Some(c) => c,
            None if only != Only::All => return Ok(None),
            None => {
                return Err(TurnLogError::Invalid(format!(
                    "event {seq}: the text is not available (forgotten)"
                )));
            }
        };
        let text = content["text"]
            .as_str()
            .ok_or_else(|| TurnLogError::Invalid(format!("event {seq}: content has no text")))?
            .to_string();
        Ok(Some(StoredTurn {
            seq,
            event_id: p["header"]["event_id"].as_str().unwrap_or("").to_string(),
            turn_id: m.turn_id,
            host: m.host,
            session_id: m.session_id,
            project: m.project,
            role: m.role,
            standing: m.standing,
            text,
            caller: p["body"]["caller"].clone(),
            recorded_at: p["header"]["recorded_at"]
                .as_str()
                .unwrap_or("")
                .to_string(),
        }))
    }

    /// The underlying store (file scans and chain checks in tests).
    pub fn store(&self) -> &Store {
        &self.store
    }

    fn seen_project(&mut self, project: &str) {
        self.counted += 1;
        self.project_last.insert(project.to_string(), self.counted);
    }

    /// specs/D3d R4: every distinct `project` of the stored turns, the one
    /// with the newest turn first (stored order; `project` is in clear).
    pub fn recent_projects(&self) -> Vec<String> {
        let mut v: Vec<(&String, &u64)> = self.project_last.iter().collect();
        v.sort_by(|a, b| b.1.cmp(a.1));
        v.into_iter().map(|(p, _)| p.clone()).collect()
    }

    fn count(&mut self, host: &str, session: &str, role: Role, standing: Standing) {
        self.by_standing[standing.index()] += 1;
        if !self.hosts.contains(host) {
            self.hosts.insert(host.to_string());
        }
        let key = (host.to_string(), session.to_string());
        if !self.sessions.contains(&key) {
            self.sessions.insert(key);
        }
        if role == Role::Owner && standing == Standing::HumanObserved {
            *self
                .owner
                .entry((host.to_string(), session.to_string()))
                .or_default() += 1;
        }
    }
}

/// Which turns `collect` gives.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Only<'a> {
    All,
    Live,
    Session(&'a str, &'a str),
}

/// What `live_turns()` read: the turns, and the sequence numbers of turn
/// events it could not read (R14b, decision 064).
#[derive(Debug, Clone, PartialEq)]
pub struct LiveTurns {
    pub turns: Vec<StoredTurn>,
    pub unreadable: Vec<u64>,
}

/// The clear metadata of a stored turn.
struct Meta {
    turn_id: String,
    host: String,
    session_id: String,
    project: String,
    role: Role,
    standing: Standing,
}

impl Meta {
    fn from_body(seq: u64, b: &Value) -> Result<Meta, TurnLogError> {
        let s = |k: &str| {
            b[k].as_str()
                .map(String::from)
                .ok_or_else(|| TurnLogError::Invalid(format!("event {seq}: body has no {k}")))
        };
        let role = Role::parse(&s("role")?)
            .ok_or_else(|| TurnLogError::Invalid(format!("event {seq}: bad role")))?;
        let standing = Standing::parse(&s("standing")?)
            .ok_or_else(|| TurnLogError::Invalid(format!("event {seq}: bad standing")))?;
        Ok(Meta {
            turn_id: s("turn_id")?,
            host: s("host")?,
            session_id: s("session_id")?,
            project: s("project")?,
            role,
            standing,
        })
    }
}

/// What a turn must be before it is stored.
fn check_new(t: &NewTurn) -> Result<(), TurnLogError> {
    let bad = |m: String| Err(TurnLogError::Invalid(m));
    for (k, v) in [
        ("turn_id", &t.turn_id),
        ("host", &t.host),
        ("session_id", &t.session_id),
    ] {
        if v.is_empty() {
            return bad(format!("{k} is empty"));
        }
    }
    // `turn:<host>:<session_id>` must name one session only, so the host
    // may not contain the separator (the session id may).
    if t.host.contains(':') {
        return bad(format!("host {:?} contains ':'", t.host));
    }
    match (t.role, t.standing) {
        (Role::Agent, Standing::Agent) => Ok(()),
        (Role::Owner, Standing::HumanObserved | Standing::Unverified | Standing::OverCap) => Ok(()),
        (r, s) => bad(format!(
            "standing {} is not possible for role {}",
            s.as_str(),
            r.as_str()
        )),
    }
}

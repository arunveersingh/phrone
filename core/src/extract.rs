//! The rule-based extractor, LLM mode `none` (specs/E1a R1–R10; decisions
//! 060 §3, 061 §4): a pure function over one session's turns. It proposes
//! decisions only, from explicit recommendations the owner answered.
//!
//! The rules read the turns they are given and nothing else (R1): this file
//! names no file, environment, clock, store or socket API (a source check in
//! `core/tests/extract.rs` holds it).

use std::fmt;

use serde_json::{Value, json};

use crate::turnlog::{Role, Standing};

/// The extractor's name in each candidate's content.
pub const EXTRACTOR: &str = "rules-v1";

/// R3: an agent turn holding one of these (ASCII case-insensitive) is a
/// proposal. Permission requests ("Shall I", "May I") are not markers.
const MARKERS: [&str; 5] = [
    "i recommend",
    "i propose",
    "i suggest",
    "(recommended)",
    "recommendation:",
];

/// R6: normalised replies that approve with certainty `clear`.
const APPROVALS: [&str; 28] = [
    "a",
    "b",
    "c",
    "d",
    "y",
    "yes",
    "yes please",
    "ok",
    "okay",
    "sure",
    "go",
    "go ahead",
    "do it",
    "proceed",
    "run it",
    "approved",
    "agree",
    "agreed",
    "i agree",
    "sounds good",
    "lgtm",
    "go with recommendations",
    "go with your recommendations",
    "go with the recommendations",
    "all recommended",
    "agree with your recommendations",
    "i am okay with your recommendations",
    "okay with your recommendations",
];

/// R6: a reply whose first word is one of these rejects ("nope" and
/// "nah" since decision 062).
const REJECT_FIRST: [&str; 8] = [
    "no", "nope", "nah", "dont", "stop", "wait", "reject", "hold",
];

/// R7: an agent turn after the approval holding one of these (ASCII
/// case-insensitive) makes the approval uncertain.
const CHANGE_MARKERS: [&str; 6] = [
    "instead",
    "rather than",
    "changed",
    "replace",
    "on second thought",
    "actually,",
];

/// R4: at most this many items per proposal.
const MAX_ITEMS: usize = 20;
/// R4, R6: statements and quotes are cut to this many characters.
const MAX_CHARS: usize = 300;
/// R6: an unclear reply of at most this many words is an uncertain approval.
const MAX_UNCERTAIN_WORDS: usize = 8;
/// R7: kept sentences are this many characters long, after trimming.
const ADDED_MIN: usize = 10;
const ADDED_MAX: usize = 300;
/// R7: at most this many added sentences.
const MAX_ADDED: usize = 20;
/// R9: a session idle this long has ended.
const ENDED_MS: i64 = 30 * 60 * 1000;

/// One turn of a session, as the rules see it (R1).
#[derive(Clone, Debug)]
pub struct Turn {
    pub turn_id: String,
    pub role: Role,
    pub standing: Standing,
    pub text: String,
    /// RFC 3339 UTC, the store's `recorded_at`.
    pub recorded_at: String,
}

/// Where a candidate came from (Terms).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    OwnerApprovedProposal,
    AssistantOnly,
}

impl Origin {
    pub fn as_str(self) -> &'static str {
        match self {
            Origin::OwnerApprovedProposal => "owner_approved_proposal",
            Origin::AssistantOnly => "assistant_only",
        }
    }
}

impl fmt::Display for Origin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One proposed decision (R10). `content.source` has no host or session id:
/// the caller adds them before writing.
#[derive(Clone, Debug)]
pub struct Candidate {
    pub origin: Origin,
    pub content: Value,
    pub proposal_turn: String,
    pub item: usize,
}

/// What one run over one session gives.
#[derive(Clone, Debug, Default)]
pub struct Extracted {
    pub candidates: Vec<Candidate>,
    /// Proposals found (R3).
    pub proposals: usize,
    /// Proposals left to a later run (R9).
    pub waiting: usize,
}

/// One item of a proposal (R4).
struct Item {
    statement: String,
    /// The letter of an `(x) ` or `x) ` list line, lower case.
    letter: Option<char>,
}

/// A proposal's parsed text.
struct Parsed {
    items: Vec<Item>,
    /// `(letter, cleaned line text)` of every letter list line.
    letter_lines: Vec<(char, String)>,
}

/// How the reply answered (R6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reply {
    Clear,
    /// A single letter naming letter lines (R5).
    Letter(char),
    Uncertain,
    Reject,
    Nothing,
}

/// Run the rules over one session's turns, in store order (R2: the same
/// turns always give the same candidates, in the same order).
pub fn rules(turns: &[Turn], now: &str) -> Extracted {
    let mut out = Extracted::default();
    let ended = session_ended(turns, now);
    for (i, t) in turns.iter().enumerate() {
        if t.role != Role::Agent || !is_proposal(&t.text) {
            continue;
        }
        out.proposals += 1;
        let parsed = parse(&t.text);
        let all_ao = |out: &mut Extracted| {
            for (k, it) in parsed.items.iter().enumerate() {
                out.candidates
                    .push(assistant_only(&t.turn_id, k, &it.statement));
            }
        };
        let Some(next) = turns.get(i + 1) else {
            if ended {
                all_ao(&mut out);
            } else {
                out.waiting += 1;
            }
            continue;
        };
        if next.role != Role::Owner {
            // No reply (Terms): "anything else" once an owner turn comes,
            // R9 if none ever does.
            if turns[i + 1..].iter().any(|u| u.role == Role::Owner) || ended {
                all_ao(&mut out);
            } else {
                out.waiting += 1;
            }
            continue;
        }
        let reply = classify(&next.text, &parsed);
        let mut certainty = match reply {
            Reply::Clear | Reply::Letter(_) => "clear",
            Reply::Uncertain => "uncertain",
            Reply::Reject | Reply::Nothing => {
                all_ao(&mut out);
                continue;
            }
        };
        // R8: only a human-observed reply is observed. R8b: and only a
        // proposal the verified shim sent (standing `agent`).
        let observed = next.standing == Standing::HumanObserved && t.standing == Standing::Agent;
        if !observed {
            certainty = "uncertain";
        }
        // R7: the agent turns after the reply, up to the next owner turn.
        let after: Vec<&Turn> = turns[i + 2..]
            .iter()
            .take_while(|u| u.role != Role::Owner)
            .collect();
        if after.iter().any(|u| has_change_marker(&u.text)) {
            certainty = "uncertain";
        }
        let added = additions(&after, &t.text);
        let approval = json!({
            "quote": cut(&next.text, MAX_CHARS),
            "certainty": certainty,
            "observed": observed,
            "added_after_approval": added,
        });
        let approved = |k: usize, statement: &str| Candidate {
            origin: Origin::OwnerApprovedProposal,
            content: content(
                statement,
                approval.clone(),
                &t.turn_id,
                Some(&next.turn_id),
                k,
            ),
            proposal_turn: t.turn_id.clone(),
            item: k,
        };
        match reply {
            Reply::Letter(x) => {
                let chosen = parsed.items.iter().any(|it| it.letter == Some(x));
                for (k, it) in parsed.items.iter().enumerate() {
                    if it.letter == Some(x) {
                        out.candidates.push(approved(k, &it.statement));
                    } else {
                        out.candidates
                            .push(assistant_only(&t.turn_id, k, &it.statement));
                    }
                }
                if !chosen {
                    // R5: the chosen lines hold no marker; their text is
                    // one item, after R4's.
                    let text: Vec<&str> = parsed
                        .letter_lines
                        .iter()
                        .filter(|(l, _)| *l == x)
                        .map(|(_, s)| s.as_str())
                        .collect();
                    let statement = cut(&text.join(" "), MAX_CHARS);
                    if !statement.is_empty() {
                        out.candidates
                            .push(approved(parsed.items.len(), &statement));
                    }
                }
            }
            _ => {
                for (k, it) in parsed.items.iter().enumerate() {
                    out.candidates.push(approved(k, &it.statement));
                }
            }
        }
    }
    out
}

/// R10's content.
fn content(
    statement: &str,
    approval: Value,
    proposal_turn: &str,
    reply_turn: Option<&str>,
    item: usize,
) -> Value {
    json!({
        "statement": statement,
        "approval": approval,
        "source": {
            "proposal_turn": proposal_turn,
            "reply_turn": reply_turn,
            "item": item,
        },
        "extractor": EXTRACTOR,
        "mode": "none",
    })
}

/// R10: an item the owner never approved.
fn assistant_only(proposal_turn: &str, item: usize, statement: &str) -> Candidate {
    let approval = json!({
        "quote": null,
        "certainty": null,
        "observed": null,
        "added_after_approval": [],
    });
    Candidate {
        origin: Origin::AssistantOnly,
        content: content(statement, approval, proposal_turn, None, item),
        proposal_turn: proposal_turn.to_string(),
        item,
    }
}

/// R9: the last turn is at least 30 minutes older than `now`. A time that
/// does not parse never ends a session (waiting is safe).
pub fn session_ended(turns: &[Turn], now: &str) -> bool {
    let (Some(last), Some(now)) = (
        turns.last().and_then(|t| millis(&t.recorded_at)),
        millis(now),
    ) else {
        return false;
    };
    now - last >= ENDED_MS
}

/// Milliseconds since 1970 of `YYYY-MM-DDTHH:MM:SS[.fff…]Z` (the form the
/// store writes); `None` for any other form. Public for specs/V1 R3 (`from`).
pub fn utc_millis(s: &str) -> Option<i64> {
    millis(s)
}

fn millis(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    let num = |r: std::ops::Range<usize>| -> Option<i64> {
        let part = s.get(r)?;
        if part.is_empty() || !part.bytes().all(|c| c.is_ascii_digit()) {
            return None;
        }
        part.parse().ok()
    };
    if b.len() < 20
        || b[4] != b'-'
        || b[7] != b'-'
        || b[10] != b'T'
        || b[13] != b':'
        || b[16] != b':'
    {
        return None;
    }
    let (y, mo, d) = (num(0..4)?, num(5..7)?, num(8..10)?);
    let (h, mi, sec) = (num(11..13)?, num(14..16)?, num(17..19)?);
    let rest = &s[19..];
    let (frac, tail) = match rest.strip_prefix('.') {
        Some(r) => {
            let n = r.bytes().take_while(u8::is_ascii_digit).count();
            if n == 0 {
                return None;
            }
            let digits = &r[..n];
            let ms: i64 = format!("{:0<3}", &digits[..n.min(3)]).parse().ok()?;
            (ms, &r[n..])
        }
        None => (0, rest),
    };
    if tail != "Z"
        || !(1..=12).contains(&mo)
        || !(1..=31).contains(&d)
        || h > 23
        || mi > 59
        || sec > 60
    {
        return None;
    }
    // Days from the civil date (Howard Hinnant's algorithm).
    let y = if mo <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (mo + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(((days * 24 + h) * 60 + mi) * 60_000 + sec * 1000 + frac)
}

/// The text's lines outside fenced code blocks (design §2, R22), with
/// CommonMark's fence rule (review finding 5; round 2, finding 6): a
/// fence is 3 or more backticks or tildes; a block closes only at a run of
/// the same character at least as long, with nothing after it but spaces
/// or tabs. An unclosed block runs to the end.
fn prose_lines(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    // The open block's fence character and run length.
    let mut open: Option<(u8, usize)> = None;
    for line in text.lines() {
        let t = line.trim_start();
        let fence = b"`~".iter().copied().find_map(|c| {
            let n = t.bytes().take_while(|&b| b == c).count();
            (n >= 3).then_some((c, n))
        });
        match (open, fence) {
            (None, None) => out.push(line),
            (None, Some(f)) => open = Some(f),
            (Some((c, n)), Some((fc, fl)))
                if fc == c && fl >= n && t[fl..].trim_end_matches([' ', '\t']).is_empty() =>
            {
                open = None;
            }
            (Some(_), _) => {}
        }
    }
    out
}

/// Byte offset of the first marker in `s` (ASCII case-insensitive), and
/// the marker's length.
fn find_marker(s: &str) -> Option<(usize, usize)> {
    let low = s.to_ascii_lowercase();
    MARKERS
        .iter()
        .filter_map(|m| low.find(m).map(|at| (at, m.len())))
        .min()
}

/// R3.
/// specs/E1b R9.2: whether the rules treat `text` as a proposal (R3).
pub fn is_proposal_turn(text: &str) -> bool {
    is_proposal(text)
}

/// specs/E1b R9.3: how R6's classifier reads `reply_text` as the answer
/// to `proposal_text`: `None` for a rejection, else `Some("clear")` (clear
/// or a chosen letter) or `Some("uncertain")` (uncertain, or not classed).
pub fn reply_certainty(proposal_text: &str, reply_text: &str) -> Option<&'static str> {
    match classify(reply_text, &parse(proposal_text)) {
        Reply::Reject => None,
        Reply::Clear | Reply::Letter(_) => Some("clear"),
        Reply::Uncertain | Reply::Nothing => Some("uncertain"),
    }
}

fn is_proposal(text: &str) -> bool {
    prose_lines(text).iter().any(|l| find_marker(l).is_some())
}

/// R4: the list prefix of a line (after leading spaces): its length and,
/// for a letter prefix, the letter.
fn list_prefix(line: &str) -> Option<(usize, Option<char>)> {
    let lead = line.len() - line.trim_start_matches(' ').len();
    let s = &line[lead..];
    if s.starts_with("- ") || s.starts_with("* ") {
        return Some((lead + 2, None));
    }
    let digits = s.bytes().take_while(u8::is_ascii_digit).count();
    if digits > 0 {
        let r = &s[digits..];
        if r.starts_with(". ") || r.starts_with(") ") {
            return Some((lead + digits + 2, None));
        }
        return None;
    }
    let mut cs = s.chars();
    match (cs.next(), cs.next(), cs.next(), cs.next()) {
        (Some('('), Some(x), Some(')'), Some(' ')) if x.is_ascii_alphabetic() => {
            Some((lead + 4, Some(x.to_ascii_lowercase())))
        }
        (Some(x), Some(')'), Some(' '), _) if x.is_ascii_alphabetic() => {
            Some((lead + 3, Some(x.to_ascii_lowercase())))
        }
        _ => None,
    }
}

/// R4's statement: the marker phrases, leading `:` and spaces, and
/// Markdown emphasis removed; trimmed; cut to 300 characters.
fn statement(text: &str) -> String {
    let mut s = text.to_string();
    while let Some((at, len)) = find_marker(&s) {
        s.replace_range(at..at + len, "");
    }
    let s: String = s
        .chars()
        .filter(|c| !matches!(c, '*' | '_' | '`'))
        .collect();
    let s = s.trim_start_matches([':', ' ']).trim();
    cut(s, MAX_CHARS)
}

/// The first `n` characters of `s`.
pub(crate) fn cut(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

/// R4, R5: a proposal's items and letter lines.
fn parse(text: &str) -> Parsed {
    let lines = prose_lines(text);
    let mut items = Vec::new();
    let mut letter_lines = Vec::new();
    for line in &lines {
        let Some((len, letter)) = list_prefix(line) else {
            continue;
        };
        let body = &line[len..];
        if let Some(x) = letter {
            letter_lines.push((x, statement(body)));
        }
        if find_marker(body).is_some() {
            let st = statement(body);
            if !st.is_empty() {
                items.push(Item {
                    statement: st,
                    letter,
                });
            }
        }
    }
    let any_marked_list_line = lines
        .iter()
        .any(|l| list_prefix(l).is_some_and(|(len, _)| find_marker(&l[len..]).is_some()));
    if !any_marked_list_line
        && let Some(sentence) = sentences(&lines)
            .into_iter()
            .find(|s| find_marker(s).is_some())
    {
        let st = statement(&sentence);
        if !st.is_empty() {
            items.push(Item {
                statement: st,
                letter: None,
            });
        }
    }
    items.truncate(MAX_ITEMS);
    Parsed {
        items,
        letter_lines,
    }
}

/// Design §2: sentences end at `.`, `?` or `!` followed by a space or the
/// end, and at every line break. Each keeps its end mark; trimmed; empty
/// ones dropped.
fn sentences(lines: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    for line in lines {
        let mut start = 0;
        let mut chars = line.char_indices().peekable();
        while let Some((i, c)) = chars.next() {
            if matches!(c, '.' | '?' | '!') && chars.peek().is_none_or(|(_, n)| *n == ' ') {
                out.push(line[start..i + c.len_utf8()].trim().to_string());
                start = i + c.len_utf8();
            }
        }
        out.push(line[start..].trim().to_string());
    }
    out.retain(|s| !s.is_empty());
    out
}

/// R6: lower case, only letters, digits and spaces, spaces collapsed.
fn normalise(s: &str) -> String {
    let kept: String = s
        .to_lowercase()
        .chars()
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .filter(|c| c.is_alphanumeric() || *c == ' ')
        .collect();
    kept.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// R5, R6.
fn classify(raw: &str, p: &Parsed) -> Reply {
    if raw.contains(['?', '\u{ff1f}']) {
        return Reply::Nothing;
    }
    let n = normalise(raw);
    if n.is_empty() {
        return Reply::Nothing;
    }
    let words: Vec<&str> = n.split(' ').collect();
    let mut one = n.chars();
    if let (Some(x), None) = (one.next(), one.next())
        && x.is_ascii_lowercase()
    {
        if p.letter_lines.iter().any(|(l, _)| *l == x) {
            return Reply::Letter(x);
        }
        if !p.letter_lines.is_empty() {
            return Reply::Uncertain;
        }
    }
    if APPROVALS.contains(&n.as_str()) {
        return Reply::Clear;
    }
    if REJECT_FIRST.contains(&words[0])
        || (words.len() >= 2 && matches!((words[0], words[1]), ("do", "not") | ("not", "yet")))
    {
        return Reply::Reject;
    }
    if words.len() <= MAX_UNCERTAIN_WORDS {
        return Reply::Uncertain;
    }
    Reply::Nothing
}

/// R7: a change marker outside code blocks.
pub fn has_change_marker(text: &str) -> bool {
    prose_lines(text).iter().any(|l| {
        let low = l.to_ascii_lowercase();
        CHANGE_MARKERS.iter().any(|m| low.contains(m))
    })
}

/// R7: sentences of the agent turns after the approval that the proposal
/// does not hold verbatim, 10 to 300 characters, at most 20, in order.
fn additions(after: &[&Turn], proposal: &str) -> Vec<String> {
    let mut out = Vec::new();
    for t in after {
        for s in sentences(&prose_lines(&t.text)) {
            let n = s.chars().count();
            if (ADDED_MIN..=ADDED_MAX).contains(&n) && !proposal.contains(&s) {
                out.push(s);
                if out.len() == MAX_ADDED {
                    return out;
                }
            }
        }
    }
    out
}

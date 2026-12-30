//! L4 extraction evals (specs/T6; harness §5; decision 044 with amendment).
//!
//! Scores a recorded extractor output (a cassette) against a golden set,
//! matching by evidence quote within the same transcript turn and breaking
//! ties inside a turn by statement word overlap. Doubtful matches are listed,
//! never silently scored. No model is called.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;
use sha2::{Digest, Sha256};

/// One transcript turn (R1).
pub struct Turn {
    pub n: usize,
    pub id: Option<String>,
    pub role: String,
    pub text: String,
}

/// Split a transcript at lines starting with `### `; turns are numbered from 1.
pub fn parse_transcript(text: &str) -> Vec<Turn> {
    let mut turns: Vec<Turn> = Vec::new();
    let mut body: Vec<&str> = Vec::new();
    let flush = |turns: &mut Vec<Turn>, body: &mut Vec<&str>| {
        if let Some(t) = turns.last_mut() {
            t.text = body.join("\n").trim().to_string();
        }
        body.clear();
    };
    for line in text.lines() {
        // Only `### <id?> USER|ASSISTANT` starts a turn (review finding 4);
        // any other `### ` line is text inside the turn.
        let head = line.strip_prefix("### ").and_then(|h| {
            let w: Vec<&str> = h.split_whitespace().collect();
            (matches!(w.last(), Some(&"USER") | Some(&"ASSISTANT")) && w.len() <= 2).then_some(w)
        });
        if let Some(words) = head {
            flush(&mut turns, &mut body);
            let role = words.last().copied().unwrap_or("").to_string();
            let id = (words.len() > 1).then(|| words[0].to_string());
            turns.push(Turn {
                n: turns.len() + 1,
                id,
                role,
                text: String::new(),
            });
        } else if !turns.is_empty() {
            body.push(line);
        }
    }
    flush(&mut turns, &mut body);
    turns
}

pub use phrone_core::quote::normalize;
use phrone_core::quote::{fragments, in_order, quote_hay, word_count};

pub struct Evidence {
    pub turn: usize,
    pub quote: String,
}

pub struct GoldItem {
    pub id: String,
    pub kind: String,
    pub statement: String,
    pub origin: Option<String>,
    pub evidence: Vec<Evidence>,
}

pub struct GoldSet {
    pub set: String,
    pub input_name: String,
    pub input_sha256: String,
    pub items: Vec<GoldItem>,
    /// specs/T6c R1: canonical questions with their wordings.
    pub questions: Vec<GoldQuestion>,
    /// specs/T6c R1: pairs deliberately not merged.
    pub not_same_as: Vec<(String, String)>,
    /// specs/T6c R1: `from` is the child, `to` the parent (kind `part_of`).
    pub part_of: Vec<Link>,
    /// specs/T6c R1: links between items (`assumes`).
    pub links: Vec<Link>,
}

/// specs/T6c R1: a canonical question; each wording is an evidence quote.
pub struct GoldQuestion {
    pub id: String,
    pub statement: String,
    pub inferred: bool,
    pub wordings: Vec<Evidence>,
}

/// specs/T6c: a typed link between two ids of one set or cassette.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub from: String,
    pub kind: String,
    pub to: String,
}

/// specs/T6c R2: an extracted question; each quote names its turn (decision 077).
pub struct CassetteQuestion {
    pub id: String,
    pub statement: String,
    pub quotes: Vec<Evidence>,
}

pub struct CassetteItem {
    pub id: String,
    pub statement: String,
    pub origin: Option<String>,
    pub quotes: Vec<String>,
    /// Decision 077: the turn each quote must be located in, aligned with
    /// `quotes`; `None` (decision items) means any turn.
    pub turns: Vec<Option<usize>>,
}

pub struct Cassette {
    pub set: String,
    pub extractor: String,
    pub items: Vec<CassetteItem>,
    /// specs/T6c R2.
    pub questions: Vec<CassetteQuestion>,
    /// specs/T6c R2: `assumes` and `part_of` links; other kinds are ignored.
    pub links: Vec<Link>,
}

fn s<'a>(v: &'a Value, k: &str) -> Result<&'a str, String> {
    v[k].as_str()
        .ok_or_else(|| format!("missing string field {k:?}"))
}

fn opt_s(v: &Value, k: &str) -> Result<Option<String>, String> {
    match &v[k] {
        Value::Null => Ok(None),
        Value::String(x) => Ok(Some(x.clone())),
        _ => Err(format!("field {k:?} must be a string or null")),
    }
}

fn arr<'a>(v: &'a Value, k: &str) -> Result<&'a Vec<Value>, String> {
    v[k].as_array()
        .ok_or_else(|| format!("missing array field {k:?}"))
}

/// An absent key is an empty array (specs/T6c: older sets and cassettes).
fn opt_arr<'a>(v: &'a Value, k: &str) -> Result<&'a [Value], String> {
    match &v[k] {
        Value::Null => Ok(&[]),
        Value::Array(a) => Ok(a),
        _ => Err(format!("field {k:?} must be an array")),
    }
}

fn evidence_list(v: &Value, k: &str) -> Result<Vec<Evidence>, String> {
    let mut evidence = Vec::new();
    for e in arr(v, k)? {
        let turn = e["turn"]
            .as_u64()
            .and_then(|t| usize::try_from(t).ok())
            .ok_or("evidence turn must be a non-negative integer")?;
        evidence.push(Evidence {
            turn,
            quote: s(e, "quote")?.to_string(),
        });
    }
    Ok(evidence)
}

fn link(v: &Value, from: &str, to: &str, kind: Option<&str>) -> Result<Link, String> {
    Ok(Link {
        from: s(v, from)?.to_string(),
        kind: match kind {
            Some(k) => k.to_string(),
            None => s(v, "kind")?.to_string(),
        },
        to: s(v, to)?.to_string(),
    })
}

/// specs/T6c R1: every id named exists; part_of has no self link and no cycle.
fn check_gold_ids(g: &GoldSet) -> Result<(), String> {
    unique_ids(
        g.items
            .iter()
            .map(|i| i.id.as_str())
            .chain(g.questions.iter().map(|q| q.id.as_str())),
    )?;
    let items: BTreeSet<&str> = g.items.iter().map(|i| i.id.as_str()).collect();
    let qs: BTreeSet<&str> = g.questions.iter().map(|q| q.id.as_str()).collect();
    for q in &g.questions {
        if q.wordings.is_empty() {
            return Err(format!("question {} has no wording", q.id));
        }
    }
    for (a, b) in &g.not_same_as {
        for x in [a, b] {
            if !qs.contains(x.as_str()) {
                return Err(format!("not_same_as names unknown question {x:?}"));
            }
        }
    }
    for l in &g.links {
        for x in [&l.from, &l.to] {
            if !items.contains(x.as_str()) {
                return Err(format!(
                    "link {}->{} names unknown item {x:?}",
                    l.from, l.to
                ));
            }
        }
    }
    let mut parent: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for l in &g.part_of {
        for x in [&l.from, &l.to] {
            if !qs.contains(x.as_str()) {
                return Err(format!(
                    "part_of {}->{} names unknown question {x:?}",
                    l.from, l.to
                ));
            }
        }
        if l.from == l.to {
            return Err(format!("question {} is its own parent", l.from));
        }
        parent
            .entry(l.from.as_str())
            .or_default()
            .push(l.to.as_str());
    }
    for start in parent.keys() {
        if reaches(&parent, parent[start].clone(), start) {
            return Err(format!("part_of has a cycle through {start}"));
        }
    }
    Ok(())
}

/// Review L3: every id once, across items and questions.
fn unique_ids<'a>(ids: impl Iterator<Item = &'a str>) -> Result<(), String> {
    let mut seen = BTreeSet::new();
    for id in ids {
        if !seen.insert(id) {
            return Err(format!("id {id:?} used twice"));
        }
    }
    Ok(())
}

/// Whether `target` is reachable from `frontier` along `next`.
fn reaches<'a>(
    next: &BTreeMap<&'a str, Vec<&'a str>>,
    mut frontier: Vec<&'a str>,
    target: &str,
) -> bool {
    let mut seen = BTreeSet::new();
    while let Some(x) = frontier.pop() {
        if x == target {
            return true;
        }
        if seen.insert(x)
            && let Some(n) = next.get(x)
        {
            frontier.extend(n.iter().copied());
        }
    }
    false
}

/// Parse a golden set (R2).
pub fn load_gold(json: &str) -> Result<GoldSet, String> {
    let v: Value = serde_json::from_str(json).map_err(|e| format!("gold JSON: {e}"))?;
    let input = &v["input"];
    let mut items = Vec::new();
    for it in arr(&v, "items")? {
        let evidence = evidence_list(it, "evidence")?;
        items.push(GoldItem {
            id: s(it, "id")?.to_string(),
            kind: s(it, "kind")?.to_string(),
            statement: s(it, "statement")?.to_string(),
            origin: opt_s(it, "origin")?,
            evidence,
        });
    }
    let mut questions = Vec::new();
    for q in opt_arr(&v, "questions")? {
        questions.push(GoldQuestion {
            id: s(q, "id")?.to_string(),
            statement: s(q, "statement")?.to_string(),
            // Review L2: a non-boolean is an error, never "not inferred".
            inferred: match &q["inferred"] {
                Value::Null => false,
                Value::Bool(b) => *b,
                _ => {
                    return Err(format!(
                        "question {:?}: inferred must be a boolean",
                        q["id"]
                    ));
                }
            },
            wordings: evidence_list(q, "wordings")?,
        });
    }
    let mut not_same_as = Vec::new();
    for p in opt_arr(&v, "not_same_as")? {
        match p.as_array().map(Vec::as_slice) {
            Some([Value::String(a), Value::String(b)]) => not_same_as.push((a.clone(), b.clone())),
            _ => return Err("not_same_as entries must be pairs of question ids".into()),
        }
    }
    let mut part_of = Vec::new();
    for l in opt_arr(&v, "part_of")? {
        part_of.push(link(l, "child", "parent", Some("part_of"))?);
    }
    let mut links = Vec::new();
    for l in opt_arr(&v, "links")? {
        links.push(link(l, "from", "to", None)?);
    }
    let g = GoldSet {
        set: s(&v, "set")?.to_string(),
        input_name: s(input, "name")?.to_string(),
        input_sha256: s(input, "sha256")?.to_string(),
        items,
        questions,
        not_same_as,
        part_of,
        links,
    };
    check_gold_ids(&g)?;
    Ok(g)
}

/// Parse a cassette (R3).
pub fn load_cassette(json: &str) -> Result<Cassette, String> {
    let v: Value = serde_json::from_str(json).map_err(|e| format!("cassette JSON: {e}"))?;
    let mut items = Vec::new();
    for it in arr(&v, "items")? {
        let quotes = arr(it, "quotes")?
            .iter()
            .map(|q| {
                q.as_str()
                    .map(str::to_string)
                    .ok_or("quotes must be strings")
            })
            .collect::<Result<Vec<_>, _>>()?;
        items.push(CassetteItem {
            id: s(it, "id")?.to_string(),
            statement: s(it, "statement")?.to_string(),
            origin: opt_s(it, "origin")?,
            turns: vec![None; quotes.len()],
            quotes,
        });
    }
    let mut questions = Vec::new();
    for q in opt_arr(&v, "questions")? {
        questions.push(CassetteQuestion {
            id: s(q, "id")?.to_string(),
            statement: s(q, "statement")?.to_string(),
            // Decision 077: `{turn, quote}`; a plain string is an error.
            quotes: evidence_list(q, "quotes")?,
        });
    }
    let mut links = Vec::new();
    for l in opt_arr(&v, "links")? {
        links.push(link(l, "from", "to", None)?);
    }
    unique_ids(
        items
            .iter()
            .map(|i| i.id.as_str())
            .chain(questions.iter().map(|q| q.id.as_str())),
    )?;
    // specs/T6c design §1: a link names ids the cassette has.
    let known: BTreeSet<&str> = items
        .iter()
        .map(|i| i.id.as_str())
        .chain(questions.iter().map(|q| q.id.as_str()))
        .collect();
    for l in &links {
        for x in [&l.from, &l.to] {
            if !known.contains(x.as_str()) {
                return Err(format!(
                    "cassette link {}->{} names unknown id {x:?}",
                    l.from, l.to
                ));
            }
        }
    }
    Ok(Cassette {
        set: s(&v, "set")?.to_string(),
        extractor: s(&v, "extractor")?.to_string(),
        items,
        questions,
        links,
    })
}

/// The private input must be exactly the one the labels were made from.
pub fn verify_input(gold: &GoldSet, input_bytes: &[u8]) -> Result<(), String> {
    let got: String = Sha256::digest(input_bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if got == gold.input_sha256 {
        Ok(())
    } else {
        Err(format!(
            "input {} has sha256 {got}, the golden set expects {}",
            gold.input_name, gold.input_sha256
        ))
    }
}

pub struct Pair {
    pub gold: String,
    pub extracted: String,
    pub score: f64,
}

pub struct Report {
    pub pairs: Vec<Pair>,
    pub unpaired_gold: Vec<String>,
    pub unpaired_extracted: Vec<String>,
    pub unlocated: Vec<String>,
    pub doubtful: Vec<String>,
    pub recall: f64,
    pub precision: f64,
    pub origin_accuracy: Option<f64>,
    pub assistant_credited_to_owner: Option<usize>,
}

const STOPWORDS: &[&str] = &[
    "a", "an", "the", "and", "or", "of", "to", "in", "on", "for", "is", "are", "be", "by", "as",
    "at", "it", "its", "with", "from", "that", "this", "not", "no", "only",
];
/// Below this statement overlap a pair is listed for review.
const LOW_SCORE: f64 = 0.10;
/// An alternative this close makes a pair doubtful.
const NEAR_TIE: f64 = 0.02;

fn content_words(s: &str) -> BTreeSet<String> {
    normalize(s)
        .split(' ')
        .filter(|w| !w.is_empty() && !STOPWORDS.contains(w))
        .map(str::to_string)
        .collect()
}

fn jaccard(a: &BTreeSet<String>, b: &BTreeSet<String>) -> f64 {
    let union = a.union(b).count();
    if union == 0 {
        return 0.0;
    }
    a.intersection(b).count() as f64 / union as f64
}

const OWNER_ORIGINS: &[&str] = &["owner_initiated", "owner_approved_proposal"];

/// Score a cassette against a golden set (R4, R5).
pub fn score(gold: &GoldSet, cassette: &Cassette, transcript: &[Turn]) -> Report {
    score_inner(gold, cassette, transcript).0
}

/// One quote contains the other, and the shorter covers min(3, longer)
/// words (review finding 2); both are fragment lists.
fn quotes_match(ef: &[String], gf: &[String]) -> bool {
    let (we, wg) = (word_count(ef), word_count(gf));
    (in_order(&quote_hay(gf), ef) && we >= wg.min(3))
        || (in_order(&quote_hay(ef), gf) && wg >= we.min(3))
}

/// `score`, plus the `(gold id, extracted id)` of every pair that is not
/// doubtful (specs/T6c: only these map link ends).
fn score_inner(
    gold: &GoldSet,
    cassette: &Cassette,
    transcript: &[Turn],
) -> (Report, BTreeMap<String, String>) {
    let turn_text: Vec<(usize, String)> = transcript
        .iter()
        .map(|t| (t.n, normalize(&t.text)))
        .collect();
    let mut unlocated = Vec::new();
    // (score, gold index, extracted index)
    let mut cands: Vec<(f64, usize, usize)> = Vec::new();
    for (ei, e) in cassette.items.iter().enumerate() {
        let mut located = false;
        // (fragments, turn) for every turn the quote is located in.
        let mut quote_turns: Vec<(Vec<String>, usize)> = Vec::new();
        for (k, q) in e.quotes.iter().enumerate() {
            let fr = fragments(q);
            // Decision 077: a quote with a named turn is located only there.
            let only = e.turns.get(k).copied().flatten();
            for (n, text) in &turn_text {
                if only.is_some_and(|t| t != *n) {
                    continue;
                }
                if in_order(text, &fr) {
                    located = true;
                    quote_turns.push((fr.clone(), *n));
                }
            }
        }
        if !located {
            unlocated.push(e.id.clone());
            continue;
        }
        let ew = content_words(&e.statement);
        for (gi, g) in gold.items.iter().enumerate() {
            let hit = g.evidence.iter().any(|ev| {
                let gf = fragments(&ev.quote);
                quote_turns
                    .iter()
                    .any(|(ef, n)| *n == ev.turn && quotes_match(ef, &gf))
            });
            if hit {
                cands.push((jaccard(&ew, &content_words(&g.statement)), gi, ei));
            }
        }
    }
    cands.sort_by(|a, b| {
        b.0.partial_cmp(&a.0)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.1.cmp(&b.1))
            .then(a.2.cmp(&b.2))
    });
    let mut used_g = BTreeSet::new();
    let mut used_e = BTreeSet::new();
    let mut pairs = Vec::new();
    let mut doubtful = Vec::new();
    let mut doubtful_pairs: BTreeSet<(usize, usize)> = BTreeSet::new();
    for &(sc, gi, ei) in &cands {
        if used_g.contains(&gi) || used_e.contains(&ei) {
            continue;
        }
        used_g.insert(gi);
        used_e.insert(ei);
        let (gid, eid) = (&gold.items[gi].id, &cassette.items[ei].id);
        let rival = cands.iter().any(|&(s2, g2, e2)| {
            ((e2 == ei && g2 != gi) || (g2 == gi && e2 != ei)) && (sc - s2).abs() <= NEAR_TIE
        });
        // Review finding 8: either item's best candidate went to another item.
        let best_e = cands.iter().find(|c| c.2 == ei).map(|c| c.1);
        let best_g = cands.iter().find(|c| c.1 == gi).map(|c| c.2);
        let displaced = best_e != Some(gi) || best_g != Some(ei);
        // T6b R2: an assistant-only gold paired with an item that claims no
        // origin cannot be judged automatically.
        let ao_unknown = gold.items[gi].origin.as_deref() == Some("assistant_only")
            && cassette.items[ei].origin.is_none();
        let mut reasons: Vec<String> = Vec::new();
        if sc < LOW_SCORE {
            reasons.push(format!("statement overlap {sc:.3} below {LOW_SCORE}"));
        }
        if rival {
            reasons.push(format!(
                "score {sc:.3} has an alternative within {NEAR_TIE}"
            ));
        }
        if displaced {
            reasons.push("a best candidate went to another item".into());
        }
        if ao_unknown {
            reasons.push("paired with an assistant-only item but claims no origin".into());
        }
        let is_doubtful = !reasons.is_empty();
        if is_doubtful {
            doubtful.push(format!("{eid} ~ {gid}: {}", reasons.join("; ")));
        }
        if is_doubtful {
            doubtful_pairs.insert((gi, ei));
        }
        pairs.push(Pair {
            gold: gid.clone(),
            extracted: eid.clone(),
            score: sc,
        });
    }
    let unpaired_gold = gold
        .items
        .iter()
        .enumerate()
        .filter(|(i, _)| !used_g.contains(i))
        .map(|(_, g)| g.id.clone())
        .collect();
    let unpaired_extracted = cassette
        .items
        .iter()
        .enumerate()
        .filter(|(i, _)| !used_e.contains(i))
        .map(|(_, e)| e.id.clone())
        .collect();
    let ratio = |n: usize, d: usize| if d == 0 { 0.0 } else { n as f64 / d as f64 };
    let has_origins = cassette.items.iter().any(|e| e.origin.is_some());
    let has_assistant_only = gold
        .items
        .iter()
        .any(|g| g.origin.as_deref() == Some("assistant_only"));
    // Doubtful pairs never count (review finding 1).
    let clean: Vec<&Pair> = pairs
        .iter()
        .filter(|p| {
            let gi = gold.items.iter().position(|g| g.id == p.gold);
            let ei = cassette.items.iter().position(|e| e.id == p.extracted);
            !matches!((gi, ei), (Some(g), Some(e)) if doubtful_pairs.contains(&(g, e)))
        })
        .collect();
    let is_ao = |id: &str| {
        gold.items
            .iter()
            .any(|g| g.id == id && g.origin.as_deref() == Some("assistant_only"))
    };
    let owner_gold = gold
        .items
        .iter()
        .filter(|g| g.origin.as_deref() != Some("assistant_only"))
        .count();
    let owner_hits = clean.iter().filter(|p| !is_ao(&p.gold)).count();
    let (mut agree, mut both) = (0usize, 0usize);
    let origin_of_gold = |id: &str| {
        gold.items
            .iter()
            .find(|g| g.id == id)
            .and_then(|g| g.origin.as_deref())
    };
    let origin_of_extracted = |id: &str| {
        cassette
            .items
            .iter()
            .find(|e| e.id == id)
            .and_then(|e| e.origin.as_deref())
    };
    for p in &clean {
        if let (Some(g), Some(e)) = (origin_of_gold(&p.gold), origin_of_extracted(&p.extracted)) {
            both += 1;
            if g == e {
                agree += 1;
            }
        }
    }
    // Review F2: crediting an assistant-only item to the owner counts even when
    // the pair is doubtful, so the `_max = 0` bar cannot be escaped.
    let credited = pairs
        .iter()
        .filter(|p| {
            origin_of_gold(&p.gold) == Some("assistant_only")
                && origin_of_extracted(&p.extracted).is_some_and(|e| OWNER_ORIGINS.contains(&e))
        })
        .count();
    // specs/T6c: extracted id -> gold id for every pair that is not doubtful.
    let clean_map: BTreeMap<String, String> = clean
        .iter()
        .map(|p| (p.extracted.clone(), p.gold.clone()))
        .collect();
    let report = Report {
        // T6b R2: assistant-only gold items are negatives: never in recall,
        // and an extraction that matches one is not a correct extraction.
        recall: ratio(owner_hits, owner_gold),
        precision: ratio(owner_hits, cassette.items.len()),
        origin_accuracy: (has_origins && both > 0).then(|| ratio(agree, both)),
        // Only measurable when the golden set marks assistant-only items (finding 3).
        assistant_credited_to_owner: (has_origins && has_assistant_only).then_some(credited),
        pairs,
        unpaired_gold,
        unpaired_extracted,
        unlocated,
        doubtful,
    };
    (report, clean_map)
}

/// specs/T6c R4: a merge whose wordings belong to more than one golden question.
#[derive(Debug)]
pub struct WrongMerge {
    pub question: String,
    pub owners: Vec<String>,
    /// Two of the owners form a `not_same_as` pair (pre-registered criterion 2).
    pub not_same_as: bool,
}

/// specs/T6c R4.
#[derive(Debug, Default)]
pub struct MergeReport {
    pub correct: Vec<String>,
    pub wrong: Vec<WrongMerge>,
    pub doubtful: Vec<String>,
}

/// specs/T6c R5, R6: extracted links as `from->to`.
#[derive(Debug, Default)]
pub struct LinkReport {
    pub correct: Vec<String>,
    /// Every wrong link, `chain_only` ones included.
    pub wrong: Vec<String>,
    pub chain_only: Vec<String>,
    pub unscored: Vec<String>,
}

/// specs/T6c: question, merge and link results (kept apart from `Report`).
pub struct QReport {
    pub question_pairs: Vec<Pair>,
    pub question_recall: Option<f64>,
    pub question_precision: Option<f64>,
    pub missed_inferred: Vec<String>,
    pub merges: MergeReport,
    pub merge_precision: Option<f64>,
    pub assumes: LinkReport,
    pub assumes_precision: Option<f64>,
    pub part_of: LinkReport,
    pub part_of_precision: Option<f64>,
}

fn ratio_opt(n: usize, d: usize) -> Option<f64> {
    (d > 0).then(|| n as f64 / d as f64)
}

/// specs/T6c R3–R6: score a cassette's questions and links against a golden set.
pub fn score_q(gold: &GoldSet, cassette: &Cassette, transcript: &[Turn]) -> QReport {
    // R3: questions are paired by the item rules, wordings as evidence.
    let q_gold = GoldSet {
        set: gold.set.clone(),
        input_name: gold.input_name.clone(),
        input_sha256: gold.input_sha256.clone(),
        items: gold
            .questions
            .iter()
            .map(|q| GoldItem {
                id: q.id.clone(),
                kind: "question".into(),
                statement: q.statement.clone(),
                origin: None,
                evidence: q
                    .wordings
                    .iter()
                    .map(|w| Evidence {
                        turn: w.turn,
                        quote: w.quote.clone(),
                    })
                    .collect(),
            })
            .collect(),
        questions: Vec::new(),
        not_same_as: Vec::new(),
        part_of: Vec::new(),
        links: Vec::new(),
    };
    let q_cass = Cassette {
        set: cassette.set.clone(),
        extractor: cassette.extractor.clone(),
        items: cassette
            .questions
            .iter()
            .map(|q| CassetteItem {
                id: q.id.clone(),
                statement: q.statement.clone(),
                origin: None,
                quotes: q.quotes.iter().map(|w| w.quote.clone()).collect(),
                turns: q.quotes.iter().map(|w| Some(w.turn)).collect(),
            })
            .collect(),
        questions: Vec::new(),
        links: Vec::new(),
    };
    let (q_report, q_map) = score_inner(&q_gold, &q_cass, transcript);
    let (_, item_map) = score_inner(gold, cassette, transcript);
    let recalled: BTreeSet<&str> = q_map.values().map(String::as_str).collect();
    let explicit: Vec<&GoldQuestion> = gold.questions.iter().filter(|q| !q.inferred).collect();
    let question_recall = ratio_opt(
        explicit
            .iter()
            .filter(|q| recalled.contains(q.id.as_str()))
            .count(),
        explicit.len(),
    );
    let question_precision = ratio_opt(q_map.len(), cassette.questions.len());
    let missed_inferred = gold
        .questions
        .iter()
        .filter(|q| q.inferred && !recalled.contains(q.id.as_str()))
        .map(|q| q.id.clone())
        .collect();

    let merges = score_merges(gold, cassette, transcript);
    let scored = merges.correct.len() + merges.wrong.len();
    let merge_precision = ratio_opt(merges.correct.len(), scored);

    let assumes = score_links(cassette, "assumes", &item_map, &gold.links);
    let part_of = score_links(cassette, "part_of", &q_map, &gold.part_of);
    let lp = |r: &LinkReport| ratio_opt(r.correct.len(), r.correct.len() + r.wrong.len());
    QReport {
        question_pairs: q_report.pairs,
        question_recall,
        question_precision,
        missed_inferred,
        merge_precision,
        merges,
        assumes_precision: lp(&assumes),
        assumes,
        part_of_precision: lp(&part_of),
        part_of,
    }
}

/// specs/T6c R4 (design §2).
fn score_merges(gold: &GoldSet, cassette: &Cassette, transcript: &[Turn]) -> MergeReport {
    let turn_text: Vec<(usize, String)> = transcript
        .iter()
        .map(|t| (t.n, normalize(&t.text)))
        .collect();
    let mut out = MergeReport::default();
    for q in &cassette.questions {
        // Owners of each distinct located wording (decision 077: a wording is
        // a `(turn, normalised quote)`, located only in its named turn).
        let mut owner_sets: Vec<(String, BTreeSet<String>)> = Vec::new();
        let mut seen: BTreeSet<(usize, Vec<String>)> = BTreeSet::new();
        for w in &q.quotes {
            let fr = fragments(&w.quote);
            let located = turn_text
                .iter()
                .any(|(n, t)| *n == w.turn && in_order(t, &fr));
            if !located || !seen.insert((w.turn, fr.clone())) {
                continue;
            }
            let owners: BTreeSet<String> = gold
                .questions
                .iter()
                .filter(|g| {
                    g.wordings
                        .iter()
                        .any(|gw| gw.turn == w.turn && quotes_match(&fr, &fragments(&gw.quote)))
                })
                .map(|g| g.id.clone())
                .collect();
            owner_sets.push((w.quote.clone(), owners));
        }
        if owner_sets.len() < 2 {
            continue;
        }
        if let Some((quote, owners)) = owner_sets.iter().find(|(_, o)| o.len() != 1) {
            out.doubtful.push(format!(
                "{}: wording {quote:?} belongs to {} golden questions",
                q.id,
                owners.len()
            ));
            continue;
        }
        let all: BTreeSet<String> = owner_sets
            .into_iter()
            .flat_map(|(_, o)| o.into_iter())
            .collect();
        if all.len() == 1 {
            out.correct.push(q.id.clone());
        } else {
            let not_same_as = gold
                .not_same_as
                .iter()
                .any(|(a, b)| all.contains(a) && all.contains(b));
            out.wrong.push(WrongMerge {
                question: q.id.clone(),
                owners: all.into_iter().collect(),
                not_same_as,
            });
        }
    }
    out
}

/// specs/T6c R5, R6 (design §3): links of `kind`, ends mapped through `map`.
fn score_links(
    cassette: &Cassette,
    kind: &str,
    map: &BTreeMap<String, String>,
    gold_links: &[Link],
) -> LinkReport {
    let mut next: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    let mut direct: BTreeSet<(&str, &str)> = BTreeSet::new();
    for l in gold_links.iter().filter(|l| l.kind == kind) {
        next.entry(l.from.as_str()).or_default().push(l.to.as_str());
        direct.insert((l.from.as_str(), l.to.as_str()));
    }
    let mut out = LinkReport::default();
    for l in cassette.links.iter().filter(|l| l.kind == kind) {
        let name = format!("{}->{}", l.from, l.to);
        let (Some(a), Some(b)) = (map.get(&l.from), map.get(&l.to)) else {
            out.unscored.push(name);
            continue;
        };
        if direct.contains(&(a.as_str(), b.as_str())) {
            out.correct.push(name);
        } else {
            if next
                .get(a.as_str())
                .is_some_and(|n| reaches(&next, n.clone(), b))
            {
                out.chain_only.push(name.clone());
            }
            out.wrong.push(name);
        }
    }
    out
}

/// specs/T6c R7: `check`, plus the merge and `assumes` bars from `q`.
pub fn check_q(report: &Report, q: &QReport, t: &Thresholds) -> BTreeMap<String, Verdict> {
    let mut v = check(report, t);
    for (k, got) in [
        ("merge_precision_min", q.merge_precision),
        ("assumes_precision_min", q.assumes_precision),
    ] {
        if let Some(&bar) = t.0.get(k) {
            let verdict = match got {
                None => Verdict::NotMeasured,
                Some(g) if g >= bar => Verdict::Pass,
                Some(g) => Verdict::Fail { got: g, bar },
            };
            v.insert(k.to_string(), verdict);
        }
    }
    v
}

/// Owner-approved pass bars (R6), from `evals/thresholds.toml`.
pub struct Thresholds(pub BTreeMap<String, f64>);

/// Parse `key = number` lines; `#` starts a comment; blank lines are ignored.
pub fn parse_thresholds(text: &str) -> Result<Thresholds, String> {
    let mut m = BTreeMap::new();
    for (i, raw) in text.lines().enumerate() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let (k, v) = line
            .split_once('=')
            .ok_or_else(|| format!("line {}: expected `key = number`", i + 1))?;
        let k = k.trim();
        // Strict (review finding 5): a typo must never switch a bar off.
        if !KNOWN_KEYS.contains(&k) {
            return Err(format!("line {}: unknown threshold key {k:?}", i + 1));
        }
        let v: f64 = v
            .trim()
            .parse()
            .map_err(|_| format!("line {}: {:?} is not a number", i + 1, v.trim()))?;
        if !v.is_finite() {
            return Err(format!("line {}: {k} must be a finite number", i + 1));
        }
        if m.insert(k.to_string(), v).is_some() {
            return Err(format!("line {}: duplicate key {k:?}", i + 1));
        }
    }
    Ok(Thresholds(m))
}

/// Every threshold key the runner knows (each ends in `_min` or `_max`).
const KNOWN_KEYS: &[&str] = &[
    "decision_precision_min",
    "decision_recall_min",
    "origin_accuracy_min",
    "assistant_credited_to_owner_max",
    "merge_precision_min",
    "recall_precision_min",
    "assumes_precision_min",
];

pub enum Verdict {
    Pass,
    Fail { got: f64, bar: f64 },
    NotMeasured,
}

/// One verdict per threshold key; a metric the report cannot measure is NotMeasured.
pub fn check(report: &Report, t: &Thresholds) -> BTreeMap<String, Verdict> {
    t.0.iter()
        .map(|(k, &bar)| {
            let got: Option<f64> = match k.as_str() {
                "decision_precision_min" => Some(report.precision),
                "decision_recall_min" => Some(report.recall),
                "origin_accuracy_min" => report.origin_accuracy,
                "assistant_credited_to_owner_max" => {
                    report.assistant_credited_to_owner.map(|n| n as f64)
                }
                _ => None,
            };
            let v = match got {
                None => Verdict::NotMeasured,
                Some(g) => {
                    let ok = if k.ends_with("_max") {
                        g <= bar
                    } else {
                        g >= bar
                    };
                    if ok {
                        Verdict::Pass
                    } else {
                        Verdict::Fail { got: g, bar }
                    }
                }
            };
            (k.clone(), v)
        })
        .collect()
}

/// specs/E1a R19: the rules' output on a transcript as a T6 cassette, the
/// file's exact text. Owner turns are taken as `human_observed`. Transcripts
/// carry no times: every turn is at one fixed time and `now` is 30 minutes
/// later, so every session counts as ended (R9). Only owner-approved items
/// go in; each item's quotes are its statement and the reply.
pub fn none_cassette(set: &str, transcript: &[Turn]) -> String {
    use phrone_core::extract::{EXTRACTOR, Origin, rules};
    let turns = rule_turns(transcript);
    let items: Vec<Value> = rules(&turns, CASSETTE_NOW)
        .candidates
        .into_iter()
        .filter(|c| c.origin == Origin::OwnerApprovedProposal)
        .enumerate()
        .map(|(k, c)| {
            let statement = c.content["statement"].clone();
            serde_json::json!({
                "id": format!("{set}-none-{}", k + 1),
                "statement": statement,
                "origin": c.origin.as_str(),
                "quotes": [statement, c.content["approval"]["quote"]],
            })
        })
        .collect();
    let v = serde_json::json!({
        "set": set,
        "extractor": EXTRACTOR,
        "items": items,
    });
    let mut out = serde_json::to_string_pretty(&v).unwrap_or_default();
    out.push('\n');
    out
}

/// Transcripts carry no times: every turn is at one fixed time, and `now`
/// is 30 minutes later, so every session counts as ended (E1a R9).
const CASSETTE_AT: &str = "2026-01-01T00:00:00.000Z";
const CASSETTE_NOW: &str = "2026-01-01T00:30:00.000Z";

/// A transcript as the rules' turns: owner turns `human_observed`.
fn rule_turns(transcript: &[Turn]) -> Vec<phrone_core::extract::Turn> {
    use phrone_core::turnlog::{Role, Standing};
    transcript
        .iter()
        .map(|t| {
            let owner = t.role == "USER";
            phrone_core::extract::Turn {
                turn_id: format!("t{}", t.n),
                role: if owner { Role::Owner } else { Role::Agent },
                standing: if owner {
                    Standing::HumanObserved
                } else {
                    Standing::Agent
                },
                text: t.text.clone(),
                recorded_at: CASSETTE_AT.into(),
            }
        })
        .collect()
}

/// specs/E1b R18: the file name of a local cassette, `local-<model>-<set>.json`;
/// every character of `model` outside `[A-Za-z0-9._-]` becomes `_`
/// (model names may hold `:` and `/`, R1).
pub fn local_cassette_name(model: &str, set: &str) -> String {
    let safe: String = model
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || "._-".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect();
    format!("local-{safe}-{set}.json")
}

/// specs/E1b R18: local mode's output on a transcript as a T6 cassette, the
/// file's exact text: the rules first (as `none_cassette`), then each
/// window's prompt to `provider`, its answer parsed and checked (R9, R14).
/// Only owner-approved items go in; each item's quotes are its statement
/// and the owner's reply (R13's approval quote). A failed call or an answer
/// that does not parse is an error: a recording is whole or not written.
pub fn local_cassette(
    set: &str,
    transcript: &[Turn],
    model: &str,
    provider: &dyn phrone_core::provider::Provider,
) -> Result<String, String> {
    use phrone_core::extract::{EXTRACTOR, Origin, rules};
    use phrone_core::model;
    let turns = rule_turns(transcript);
    let mut found = rules(&turns, CASSETTE_NOW).candidates;
    for w in model::windows(&turns) {
        let text = provider
            .complete(&model::prompt(&w))
            .map_err(|e| format!("model call: {e}"))?;
        let items = model::parse_answer(&text).map_err(|e| format!("model answer: {e}"))?;
        found.extend(model::check(&turns, &w, &items, CASSETTE_NOW).candidates);
    }
    let items: Vec<Value> = found
        .into_iter()
        .filter(|c| c.origin == Origin::OwnerApprovedProposal)
        .enumerate()
        .map(|(k, c)| {
            let statement = c.content["statement"].clone();
            serde_json::json!({
                "id": format!("{set}-local-{}", k + 1),
                "statement": statement,
                "origin": c.origin.as_str(),
                "quotes": [statement, c.content["approval"]["quote"]],
            })
        })
        .collect();
    let v = serde_json::json!({
        "set": set,
        "extractor": format!("{EXTRACTOR}+{}:{model}", model::EXTRACTOR),
        "items": items,
    });
    let mut out = serde_json::to_string_pretty(&v).map_err(|e| e.to_string())?;
    out.push('\n');
    Ok(out)
}

/// specs/E1b R18: one local cassette's score.
pub struct CassetteScore {
    /// The file name.
    pub file: String,
    pub set: String,
    pub report: Report,
    pub verdicts: BTreeMap<String, Verdict>,
    /// Whether the verified private transcript was there to locate quotes.
    pub located: bool,
}

/// specs/E1b R18: every `local-*.json` in `dir`, by name, scored against
/// `root/evals/golden/<set>.json` and checked against
/// `root/evals/thresholds.toml`, with the transcript from
/// `root/.private/eval-inputs/` when it is there and verified. A missing
/// `dir` gives no scores. A file that does not parse, or whose set has no
/// golden set, is an error naming it. It never fails on a bar (071 §7).
pub fn score_cassettes(
    dir: &std::path::Path,
    root: &std::path::Path,
) -> Result<Vec<CassetteScore>, String> {
    let mut names: Vec<String> = match std::fs::read_dir(dir) {
        Ok(rd) => rd
            .filter_map(Result::ok)
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| n.starts_with("local-") && n.ends_with(".json"))
            .collect(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(e) => return Err(format!("{}: {e}", dir.display())),
    };
    names.sort();
    let t_path = root.join("evals/thresholds.toml");
    let t_text =
        std::fs::read_to_string(&t_path).map_err(|e| format!("{}: {e}", t_path.display()))?;
    let thresholds = parse_thresholds(&t_text)?;
    let mut out = Vec::new();
    for file in names {
        let text = std::fs::read_to_string(dir.join(&file)).map_err(|e| format!("{file}: {e}"))?;
        let cassette = load_cassette(&text).map_err(|e| format!("{file}: {e}"))?;
        let plain = !cassette.set.is_empty()
            && cassette
                .set
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
        if !plain {
            return Err(format!(
                "{file}: set {:?} is not a plain name ([A-Za-z0-9_-])",
                cassette.set
            ));
        }
        let g_path = root.join(format!("evals/golden/{}.json", cassette.set));
        let g_text = std::fs::read_to_string(&g_path)
            .map_err(|e| format!("{file}: no golden set {}: {e}", g_path.display()))?;
        let gold = load_gold(&g_text).map_err(|e| format!("{file}: golden set: {e}"))?;
        let transcript = std::fs::read(root.join(".private/eval-inputs").join(&gold.input_name))
            .ok()
            .filter(|b| verify_input(&gold, b).is_ok())
            .and_then(|b| String::from_utf8(b).ok())
            .map(|t| parse_transcript(&t));
        let located = transcript.is_some();
        let report = score(&gold, &cassette, transcript.as_deref().unwrap_or(&[]));
        let verdicts = check(&report, &thresholds);
        out.push(CassetteScore {
            file,
            set: cassette.set.clone(),
            report,
            verdicts,
            located,
        });
    }
    Ok(out)
}

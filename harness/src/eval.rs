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

/// Lowercase; every non-alphanumeric character becomes a space; whitespace collapsed.
pub fn normalize(s: &str) -> String {
    let mapped: String = s
        .chars()
        .map(|c| {
            if c.is_alphanumeric() {
                c.to_lowercase().collect::<String>()
            } else {
                " ".to_string()
            }
        })
        .collect();
    mapped.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A quote split at ellipses (`...`, `…`) into normalised fragments (R4).
fn fragments(q: &str) -> Vec<String> {
    q.replace('…', "...")
        .split("...")
        .map(normalize)
        .filter(|f| !f.is_empty())
        .collect()
}

/// Whether two normalised words match (decision 044 amendment 2): equal, or
/// within 1 edit (shorter word 4–7 letters) or 2 edits (8 or more); a word of
/// 3 letters or fewer must be equal.
fn words_match(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    // The SHORTER word sets the allowance, so a word of 3 letters or fewer
    // never fuzzy-matches a longer one ("can" vs "cant"; review F1).
    let n = a.chars().count().min(b.chars().count());
    let allowed = match n {
        0..=3 => 0,
        4..=7 => 1,
        _ => 2,
    };
    // Unequal words are at least 1 edit apart, so `allowed == 0` rejects them.
    levenshtein(a, b) <= allowed
}

fn levenshtein(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut cur = vec![i + 1; b.len() + 1];
        for (j, cb) in b.iter().enumerate() {
            let sub = prev[j] + usize::from(ca != cb);
            cur[j + 1] = sub.min(prev[j + 1] + 1).min(cur[j] + 1);
        }
        prev = cur;
    }
    prev[b.len()]
}

/// Whether every fragment occurs in `hay`, in order, as a run of matching
/// whole words. Fragments of a quote are joined with " | " (see
/// `quote_hay`); "|" never matches a word, so no fragment spans a gap.
fn in_order(hay: &str, frags: &[String]) -> bool {
    if frags.is_empty() {
        return false;
    }
    let words: Vec<&str> = hay.split(' ').filter(|w| !w.is_empty()).collect();
    let mut from = 0;
    for f in frags {
        let fw: Vec<&str> = f.split(' ').filter(|w| !w.is_empty()).collect();
        if fw.is_empty() {
            return false;
        }
        let found = (from..words.len()).find(|&start| {
            start + fw.len() <= words.len()
                && fw
                    .iter()
                    .zip(&words[start..start + fw.len()])
                    .all(|(x, y)| *y != "|" && words_match(x, y))
        });
        match found {
            Some(start) => from = start + fw.len(),
            None => return false,
        }
    }
    true
}

/// Number of words across a quote's fragments.
fn word_count(frags: &[String]) -> usize {
    frags.iter().map(|f| f.split(' ').count()).sum()
}

/// Text of a quote for containment checks: fragments joined across gaps.
fn quote_hay(frags: &[String]) -> String {
    frags.join(" | ")
}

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
}

pub struct CassetteItem {
    pub id: String,
    pub statement: String,
    pub origin: Option<String>,
    pub quotes: Vec<String>,
}

pub struct Cassette {
    pub set: String,
    pub extractor: String,
    pub items: Vec<CassetteItem>,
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

/// Parse a golden set (R2).
pub fn load_gold(json: &str) -> Result<GoldSet, String> {
    let v: Value = serde_json::from_str(json).map_err(|e| format!("gold JSON: {e}"))?;
    let input = &v["input"];
    let mut items = Vec::new();
    for it in arr(&v, "items")? {
        let mut evidence = Vec::new();
        for e in arr(it, "evidence")? {
            let turn = e["turn"]
                .as_u64()
                .and_then(|t| usize::try_from(t).ok())
                .ok_or("evidence turn must be a non-negative integer")?;
            evidence.push(Evidence {
                turn,
                quote: s(e, "quote")?.to_string(),
            });
        }
        items.push(GoldItem {
            id: s(it, "id")?.to_string(),
            kind: s(it, "kind")?.to_string(),
            statement: s(it, "statement")?.to_string(),
            origin: opt_s(it, "origin")?,
            evidence,
        });
    }
    Ok(GoldSet {
        set: s(&v, "set")?.to_string(),
        input_name: s(input, "name")?.to_string(),
        input_sha256: s(input, "sha256")?.to_string(),
        items,
    })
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
            quotes,
        });
    }
    Ok(Cassette {
        set: s(&v, "set")?.to_string(),
        extractor: s(&v, "extractor")?.to_string(),
        items,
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
        for q in &e.quotes {
            let fr = fragments(q);
            for (n, text) in &turn_text {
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
                quote_turns.iter().any(|(ef, n)| {
                    // The shorter quote must cover min(3, longer) words (review finding 2).
                    let (we, wg) = (word_count(ef), word_count(&gf));
                    *n == ev.turn
                        && ((in_order(&quote_hay(&gf), ef) && we >= wg.min(3))
                            || (in_order(&quote_hay(ef), &gf) && wg >= we.min(3)))
                })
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
    Report {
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
    }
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
    use phrone_core::extract::{EXTRACTOR, Origin, Turn as RuleTurn, rules};
    use phrone_core::turnlog::{Role, Standing};
    const AT: &str = "2026-01-01T00:00:00.000Z";
    const NOW: &str = "2026-01-01T00:30:00.000Z";
    let turns: Vec<RuleTurn> = transcript
        .iter()
        .map(|t| {
            let owner = t.role == "USER";
            RuleTurn {
                turn_id: format!("t{}", t.n),
                role: if owner { Role::Owner } else { Role::Agent },
                standing: if owner {
                    Standing::HumanObserved
                } else {
                    Standing::Agent
                },
                text: t.text.clone(),
                recorded_at: AT.into(),
            }
        })
        .collect();
    let items: Vec<Value> = rules(&turns, NOW)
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

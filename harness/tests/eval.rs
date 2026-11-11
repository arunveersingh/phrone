//! T6 eval runner tests, synthetic data only (specs/T6/requirements.md R1–R6;
//! decision 044 and its amendment; spec/test-harness-v0.md §5).
//!
//! API from specs/T6/design.md. Choices the spec leaves open, made here:
//! - Turn text excludes the heading line; it is compared after `trim()`.
//! - `normalize` also trims leading and trailing whitespace.
//! - A heading with one word (`### USER`) has no id.
//! - SHA-256 hex is lowercase.
//! - `Report::doubtful` entries are strings that mention the extracted id.
//! - "Assistant-only item credited to the owner": a pair whose golden origin is
//!   `assistant_only` and whose extracted origin is an owner origin
//!   (`owner_initiated` or `owner_approved_proposal`).
//! - `check` returns one verdict per threshold key.

use std::collections::{BTreeMap, BTreeSet};

use phrone_harness::eval::{
    Report, Thresholds, Turn, Verdict, check, load_cassette, load_gold, normalize,
    parse_thresholds, parse_transcript, score, verify_input,
};

const EPS: f64 = 1e-9;

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < EPS
}

// ---------------------------------------------------------------- R1

const TRANSCRIPT: &str = "\
### S1-1 ASSISTANT
Proposal one: sqlite event store. Proposal two: rust core daemon. Proposal three: tauri desktop ui.
### S1-2 USER
a
### S1-3 ASSISTANT
Next question, about releases.
### S1-4 USER
We will ship weekly releases, no exceptions.
";

#[test]
fn r1_turns_split_at_headings_numbered_from_one() {
    let turns = parse_transcript(TRANSCRIPT);
    assert_eq!(turns.len(), 4);
    let ns: Vec<usize> = turns.iter().map(|t| t.n).collect();
    assert_eq!(ns, vec![1, 2, 3, 4]);
}

#[test]
fn r1_heading_carries_id_and_role_is_last_word() {
    let turns = parse_transcript(TRANSCRIPT);
    assert_eq!(turns[0].id.as_deref(), Some("S1-1"));
    assert_eq!(turns[0].role, "ASSISTANT");
    assert_eq!(turns[1].id.as_deref(), Some("S1-2"));
    assert_eq!(turns[1].role, "USER");
    assert_eq!(turns[3].id.as_deref(), Some("S1-4"));
    assert_eq!(turns[3].role, "USER");
}

#[test]
fn r1_text_excludes_heading_line() {
    let turns = parse_transcript(TRANSCRIPT);
    assert_eq!(turns[1].text.trim(), "a");
    assert_eq!(
        turns[3].text.trim(),
        "We will ship weekly releases, no exceptions."
    );
    for t in &turns {
        assert!(
            !t.text.contains("###"),
            "turn {} has heading: {:?}",
            t.n,
            t.text
        );
        assert!(!t.text.contains("S1-"), "turn {} has heading id", t.n);
    }
}

#[test]
fn r1_multiline_turn_text_and_heading_without_id() {
    let text = "### S2-10 USER\nline one\nline two\n### ASSISTANT\nreply\n";
    let turns = parse_transcript(text);
    assert_eq!(turns.len(), 2);
    assert_eq!(turns[0].id.as_deref(), Some("S2-10"));
    assert!(turns[0].text.contains("line one"));
    assert!(turns[0].text.contains("line two"));
    assert!(!turns[0].text.contains("reply"));
    assert_eq!(turns[1].n, 2);
    assert_eq!(turns[1].role, "ASSISTANT");
    assert_eq!(turns[1].id, None);
    assert_eq!(turns[1].text.trim(), "reply");
}

#[test]
fn r1_hashes_not_at_line_start_do_not_split() {
    let text = "### S1-1 USER\nsee ### this inline\n####not a heading\n";
    // Neither line starts with `### `, so this is one turn.
    let turns = parse_transcript(text);
    assert_eq!(turns.len(), 1);
    assert!(turns[0].text.contains("see ### this inline"));
}

// ---------------------------------------------------------------- normalize

#[test]
fn normalize_lowercases() {
    assert_eq!(normalize("HeLLo WORLD"), "hello world");
}

#[test]
fn normalize_punctuation_becomes_space() {
    assert_eq!(normalize("a,b.c!d"), "a b c d");
    assert_eq!(normalize("don't"), "don t");
    assert_eq!(normalize("S1-3"), "s1 3");
}

#[test]
fn normalize_collapses_whitespace() {
    assert_eq!(normalize("  Hello,   World!\t\nFoo  "), "hello world foo");
    assert_eq!(normalize("a -- b"), "a b");
    assert_eq!(normalize(""), "");
    assert_eq!(normalize("?!."), "");
}

#[test]
fn normalize_keeps_digits() {
    assert_eq!(normalize("Rule 42: OK"), "rule 42 ok");
}

// ---------------------------------------------------------------- R2 / R3

// SHA-256("abc").
const ABC_SHA: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

fn gold_json(sha: &str) -> String {
    format!(
        r#"{{"set": "GX",
 "input": {{"name": "synthetic.txt", "sha256": "{sha}"}},
 "items": [
  {{"id": "GX-001", "kind": "decision", "statement": "sqlite event store",
    "origin": "owner_approved_proposal",
    "evidence": [{{"turn": 2, "quote": "a"}}]}},
  {{"id": "GX-002", "kind": "decision", "statement": "weekly releases",
    "origin": "owner_initiated",
    "evidence": [{{"turn": 4, "quote": "We will ship weekly releases"}},
                 {{"turn": 2, "quote": "a"}}]}}
 ]}}"#
    )
}

const CASSETTE_JSON: &str = r#"{"set": "GX",
 "extractor": "synthetic",
 "items": [
  {"id": "D1", "statement": "sqlite event store", "origin": "owner_approved_proposal", "quotes": ["a"]},
  {"id": "D2", "statement": "weekly releases", "origin": null, "quotes": ["ship weekly", "no exceptions"]}
 ]}"#;

#[test]
fn r2_load_gold_reads_all_fields() {
    let g = load_gold(&gold_json(ABC_SHA)).expect("gold loads");
    assert_eq!(g.set, "GX");
    assert_eq!(g.input_name, "synthetic.txt");
    assert_eq!(g.input_sha256, ABC_SHA);
    assert_eq!(g.items.len(), 2);
    let i = &g.items[1];
    assert_eq!(i.id, "GX-002");
    assert_eq!(i.kind, "decision");
    assert_eq!(i.statement, "weekly releases");
    assert_eq!(i.origin.as_deref(), Some("owner_initiated"));
    assert_eq!(i.evidence.len(), 2);
    assert_eq!(i.evidence[0].turn, 4);
    assert_eq!(i.evidence[0].quote, "We will ship weekly releases");
    assert_eq!(i.evidence[1].turn, 2);
}

#[test]
fn r3_load_cassette_reads_all_fields_and_null_origin() {
    let c = load_cassette(CASSETTE_JSON).expect("cassette loads");
    assert_eq!(c.set, "GX");
    assert_eq!(c.extractor, "synthetic");
    assert_eq!(c.items.len(), 2);
    assert_eq!(c.items[0].id, "D1");
    assert_eq!(
        c.items[0].origin.as_deref(),
        Some("owner_approved_proposal")
    );
    assert_eq!(c.items[1].origin, None);
    assert_eq!(c.items[1].quotes, vec!["ship weekly", "no exceptions"]);
}

#[test]
fn r2_verify_input_accepts_right_hash() {
    let g = load_gold(&gold_json(ABC_SHA)).unwrap();
    assert!(verify_input(&g, b"abc").is_ok());
}

#[test]
fn r2_verify_input_rejects_wrong_hash_or_wrong_bytes() {
    let g = load_gold(&gold_json(ABC_SHA)).unwrap();
    assert!(verify_input(&g, b"abd").is_err());
    assert!(verify_input(&g, b"").is_err());
    let wrong = "0".repeat(64);
    let g2 = load_gold(&gold_json(&wrong)).unwrap();
    assert!(verify_input(&g2, b"abc").is_err());
}

#[test]
fn r2_r3_malformed_json_is_err() {
    assert!(load_gold("{not json").is_err());
    assert!(load_gold("").is_err());
    assert!(
        load_gold(r#"{"set": "GX"}"#).is_err(),
        "missing input/items"
    );
    assert!(load_cassette("[1, 2").is_err());
    assert!(load_cassette(r#"{"set": "GX", "extractor": "x"}"#).is_err());
    assert!(load_cassette(r#"{"set": "GX", "extractor": "x", "items": [{"id": 3}]}"#).is_err());
}

// ---------------------------------------------------------------- R4 helpers

struct G<'a> {
    id: &'a str,
    statement: &'a str,
    origin: Option<&'a str>,
    evidence: &'a [(usize, &'a str)],
}

struct E<'a> {
    id: &'a str,
    statement: &'a str,
    origin: Option<&'a str>,
    quotes: &'a [&'a str],
}

fn opt(o: Option<&str>) -> serde_json::Value {
    match o {
        Some(s) => serde_json::Value::String(s.to_string()),
        None => serde_json::Value::Null,
    }
}

fn build_gold(items: &[G]) -> phrone_harness::eval::GoldSet {
    let items: Vec<serde_json::Value> = items
        .iter()
        .map(|g| {
            let ev: Vec<serde_json::Value> = g
                .evidence
                .iter()
                .map(|(t, q)| serde_json::json!({"turn": t, "quote": q}))
                .collect();
            let mut obj = serde_json::json!({
                "id": g.id, "kind": "decision", "statement": g.statement, "evidence": ev
            });
            if let Some(o) = g.origin {
                obj["origin"] = serde_json::Value::String(o.to_string());
            }
            obj
        })
        .collect();
    let v = serde_json::json!({
        "set": "GX",
        "input": {"name": "synthetic.txt", "sha256": ABC_SHA},
        "items": items
    });
    load_gold(&v.to_string()).expect("synthetic gold loads")
}

fn build_cassette(items: &[E]) -> phrone_harness::eval::Cassette {
    let items: Vec<serde_json::Value> = items
        .iter()
        .map(|e| {
            serde_json::json!({
                "id": e.id, "statement": e.statement,
                "origin": opt(e.origin), "quotes": e.quotes
            })
        })
        .collect();
    let v = serde_json::json!({"set": "GX", "extractor": "synthetic", "items": items});
    load_cassette(&v.to_string()).expect("synthetic cassette loads")
}

fn turns() -> Vec<Turn> {
    parse_transcript(TRANSCRIPT)
}

fn pair_set(r: &Report) -> BTreeSet<(String, String)> {
    r.pairs
        .iter()
        .map(|p| (p.gold.clone(), p.extracted.clone()))
        .collect()
}

fn ps(v: &[(&str, &str)]) -> BTreeSet<(String, String)> {
    v.iter()
        .map(|(g, e)| (g.to_string(), e.to_string()))
        .collect()
}

fn s(v: &[&str]) -> BTreeSet<String> {
    v.iter().map(|x| x.to_string()).collect()
}

fn set_of(v: &[String]) -> BTreeSet<String> {
    v.iter().cloned().collect()
}

fn mentions(list: &[String], id: &str) -> bool {
    list.iter().any(|d| d.contains(id))
}

const RELEASES_GOLD: G = G {
    id: "G-4",
    statement: "ship weekly releases",
    origin: Some("owner_initiated"),
    evidence: &[(4, "We will ship weekly releases")],
};

// ---------------------------------------------------------------- R4

#[test]
fn r4_unique_quote_match_pairs() {
    let g = build_gold(&[RELEASES_GOLD]);
    let c = build_cassette(&[E {
        id: "E4",
        statement: "weekly releases shipped",
        origin: Some("owner_initiated"),
        quotes: &["ship weekly releases"],
    }]);
    let r = score(&g, &c, &turns());
    assert_eq!(pair_set(&r), ps(&[("G-4", "E4")]));
    assert!(r.unpaired_gold.is_empty());
    assert!(r.unpaired_extracted.is_empty());
    assert!(r.unlocated.is_empty());
    assert!(r.doubtful.is_empty(), "doubtful: {:?}", r.doubtful);
    assert!(close(r.recall, 1.0));
    assert!(close(r.precision, 1.0));
}

#[test]
fn r4_quote_matching_ignores_case_and_punctuation() {
    let g = build_gold(&[RELEASES_GOLD]);
    let c = build_cassette(&[E {
        id: "E4",
        statement: "ship weekly releases",
        origin: None,
        quotes: &["WE WILL ship weekly releases, NO exceptions!"],
    }]);
    let r = score(&g, &c, &turns());
    assert_eq!(pair_set(&r), ps(&[("G-4", "E4")]));
}

#[test]
fn r4_quote_found_in_no_turn_is_unlocated() {
    let g = build_gold(&[RELEASES_GOLD]);
    let c = build_cassette(&[E {
        id: "E9",
        statement: "ship weekly releases",
        origin: None,
        quotes: &["this sentence appears nowhere in the transcript"],
    }]);
    let r = score(&g, &c, &turns());
    assert!(r.pairs.is_empty());
    assert_eq!(set_of(&r.unlocated), s(&["E9"]));
    assert_eq!(set_of(&r.unpaired_extracted), s(&["E9"]));
    assert_eq!(set_of(&r.unpaired_gold), s(&["G-4"]));
    assert!(close(r.recall, 0.0));
    assert!(close(r.precision, 0.0));
}

#[test]
fn r4_same_turn_without_quote_containment_is_no_candidate() {
    let g = build_gold(&[RELEASES_GOLD]);
    // "no exceptions" is in turn 4, but neither it nor the golden quote
    // contains the other. Identical statement must not rescue it.
    let c = build_cassette(&[E {
        id: "E5",
        statement: "ship weekly releases",
        origin: None,
        quotes: &["no exceptions"],
    }]);
    let r = score(&g, &c, &turns());
    assert!(r.pairs.is_empty(), "pairs: {:?}", pair_set(&r));
    assert!(r.unlocated.is_empty(), "the quote is located in turn 4");
    assert_eq!(set_of(&r.unpaired_extracted), s(&["E5"]));
    assert_eq!(set_of(&r.unpaired_gold), s(&["G-4"]));
}

#[test]
fn r4_quote_in_a_different_turn_is_no_candidate() {
    let g = build_gold(&[RELEASES_GOLD]);
    let c = build_cassette(&[E {
        id: "E6",
        statement: "ship weekly releases",
        origin: None,
        quotes: &["Next question, about releases"],
    }]);
    let r = score(&g, &c, &turns());
    assert!(r.pairs.is_empty());
    assert!(r.unlocated.is_empty());
    assert_eq!(set_of(&r.unpaired_extracted), s(&["E6"]));
}

fn bulk_gold() -> Vec<G<'static>> {
    vec![
        G {
            id: "G-1",
            statement: "sqlite event store",
            origin: Some("owner_approved_proposal"),
            evidence: &[(2, "a")],
        },
        G {
            id: "G-2",
            statement: "rust core daemon",
            origin: Some("owner_approved_proposal"),
            evidence: &[(2, "a")],
        },
        G {
            id: "G-3",
            statement: "tauri desktop ui",
            origin: Some("owner_approved_proposal"),
            evidence: &[(2, "a")],
        },
    ]
}

#[test]
fn r4_bulk_approval_pairs_by_statement_overlap() {
    let g = build_gold(&bulk_gold());
    // Listed in an order different from the golden items, so positional
    // pairing would be wrong.
    let c = build_cassette(&[
        E {
            id: "E3",
            statement: "Desktop UI uses Tauri",
            origin: None,
            quotes: &["a"],
        },
        E {
            id: "E1",
            statement: "SQLite event store",
            origin: None,
            quotes: &["a"],
        },
        E {
            id: "E2",
            statement: "Core daemon written in Rust",
            origin: None,
            quotes: &["a"],
        },
    ]);
    let r = score(&g, &c, &turns());
    assert_eq!(
        pair_set(&r),
        ps(&[("G-1", "E1"), ("G-2", "E2"), ("G-3", "E3")])
    );
    assert!(r.doubtful.is_empty(), "doubtful: {:?}", r.doubtful);
    assert!(r.unpaired_gold.is_empty());
    assert!(r.unpaired_extracted.is_empty());
    assert!(close(r.recall, 1.0));
    assert!(close(r.precision, 1.0));
    for p in &r.pairs {
        assert!(
            p.score > 0.05,
            "pair {}-{} score {}",
            p.gold,
            p.extracted,
            p.score
        );
    }
}

#[test]
fn r4_identical_overlap_is_listed_doubtful() {
    let g = build_gold(&[
        G {
            id: "G-1",
            statement: "sqlite store",
            origin: None,
            evidence: &[(2, "a")],
        },
        G {
            id: "G-2",
            statement: "sqlite cache",
            origin: None,
            evidence: &[(2, "a")],
        },
    ]);
    // E1 overlaps both golden statements equally (1 shared word of 2).
    let c = build_cassette(&[E {
        id: "E1",
        statement: "sqlite",
        origin: None,
        quotes: &["a"],
    }]);
    let r = score(&g, &c, &turns());
    assert!(
        mentions(&r.doubtful, "E1"),
        "a tie must be listed for review, doubtful: {:?}",
        r.doubtful
    );
    assert!(r.pairs.len() <= 1, "one extracted item pairs at most once");
}

#[test]
fn r4_near_tie_within_002_is_listed_doubtful() {
    let g = build_gold(&[
        G {
            id: "G-1",
            statement: "alpha beta kilo lima mike",
            origin: None,
            evidence: &[(2, "a")],
        },
        G {
            id: "G-2",
            statement: "alpha beta november oscar papa quebec",
            origin: None,
            evidence: &[(2, "a")],
        },
    ]);
    let c = build_cassette(&[E {
        id: "E1",
        statement: "alpha beta zulu yankee xray",
        origin: None,
        quotes: &["a"],
    }]);
    // E1 = {alpha beta zulu yankee xray}; vs G-1: 2 / 8 = 0.25;
    // vs G-2: 2 / 9 = 0.2222. Difference 0.0278 > 0.02: NOT doubtful.
    let r = score(&g, &c, &turns());
    assert!(
        !mentions(&r.doubtful, "E1"),
        "0.028 apart is not a near tie: {:?}",
        r.doubtful
    );
    assert_eq!(pair_set(&r), ps(&[("G-1", "E1")]));

    // Gap below 0.02. E has 10 words; G-1 10 and G-2 11, 3 shared with each:
    // vs G-1 3 / 17 = 0.1765; vs G-2 3 / 18 = 0.1667; gap 0.0098.
    let g = build_gold(&[
        G {
            id: "G-1",
            statement: "alpha beta gamma kale kiwi kelp knot kite keel kudu",
            origin: None,
            evidence: &[(2, "a")],
        },
        G {
            id: "G-2",
            statement: "alpha beta gamma nail nest newt nook nape navy nori nut",
            origin: None,
            evidence: &[(2, "a")],
        },
    ]);
    let c = build_cassette(&[E {
        id: "E1",
        statement: "alpha beta gamma sand silk sage soap seal snow sofa",
        origin: None,
        quotes: &["a"],
    }]);
    let r = score(&g, &c, &turns());
    assert!(
        mentions(&r.doubtful, "E1"),
        "0.0098 apart is a near tie: {:?}",
        r.doubtful
    );
}

#[test]
fn r4_low_score_pair_is_listed_doubtful() {
    // Shares the quote but no statement word: any pair made scores 0 < 0.05.
    let g = build_gold(&[G {
        id: "G-1",
        statement: "sqlite event store",
        origin: None,
        evidence: &[(2, "a")],
    }]);
    let c = build_cassette(&[E {
        id: "E1",
        statement: "weekly retrospective meeting",
        origin: None,
        quotes: &["a"],
    }]);
    let r = score(&g, &c, &turns());
    if !r.pairs.is_empty() {
        assert!(
            mentions(&r.doubtful, "E1"),
            "a pair scoring below 0.05 must be listed: {:?}",
            r.doubtful
        );
    }
}

#[test]
fn r4_pairing_is_one_to_one() {
    let g = build_gold(&[G {
        id: "G-1",
        statement: "sqlite event store",
        origin: None,
        evidence: &[(2, "a")],
    }]);
    let c = build_cassette(&[
        E {
            id: "E2",
            statement: "sqlite event store backups",
            origin: None,
            quotes: &["a"],
        },
        E {
            id: "E1",
            statement: "sqlite event store",
            origin: None,
            quotes: &["a"],
        },
    ]);
    let r = score(&g, &c, &turns());
    // Highest score first: E1 (1.0) wins over E2 (0.75).
    assert_eq!(pair_set(&r), ps(&[("G-1", "E1")]));
    assert_eq!(set_of(&r.unpaired_extracted), s(&["E2"]));
    assert!(r.unpaired_gold.is_empty());
    assert!(close(r.recall, 1.0));
    assert!(close(r.precision, 0.5));

    // No id appears twice on either side, in a larger mixed case too.
    let g = build_gold(&bulk_gold());
    let c = build_cassette(&[
        E {
            id: "E1",
            statement: "sqlite event store",
            origin: None,
            quotes: &["a"],
        },
        E {
            id: "E1b",
            statement: "sqlite event store backups",
            origin: None,
            quotes: &["a"],
        },
        E {
            id: "E2",
            statement: "rust core daemon",
            origin: None,
            quotes: &["a"],
        },
    ]);
    let r = score(&g, &c, &turns());
    let golds: Vec<&String> = r.pairs.iter().map(|p| &p.gold).collect();
    let exts: Vec<&String> = r.pairs.iter().map(|p| &p.extracted).collect();
    assert_eq!(golds.iter().collect::<BTreeSet<_>>().len(), golds.len());
    assert_eq!(exts.iter().collect::<BTreeSet<_>>().len(), exts.len());
    assert!(pair_set(&r).contains(&("G-1".to_string(), "E1".to_string())));
    assert!(pair_set(&r).contains(&("G-2".to_string(), "E2".to_string())));
}

#[test]
fn r4_r5_every_item_is_paired_or_listed_unpaired() {
    let mut gold = bulk_gold();
    gold.push(RELEASES_GOLD);
    let g = build_gold(&gold);
    let c = build_cassette(&[
        E {
            id: "E1",
            statement: "sqlite event store",
            origin: None,
            quotes: &["a"],
        },
        E {
            id: "E4",
            statement: "ship weekly releases",
            origin: None,
            quotes: &["ship weekly releases"],
        },
        E {
            id: "E9",
            statement: "invented",
            origin: None,
            quotes: &["nowhere to be found"],
        },
    ]);
    let r = score(&g, &c, &turns());
    let paired_g: BTreeSet<String> = r.pairs.iter().map(|p| p.gold.clone()).collect();
    let paired_e: BTreeSet<String> = r.pairs.iter().map(|p| p.extracted.clone()).collect();
    let all_g: BTreeSet<String> = paired_g.union(&set_of(&r.unpaired_gold)).cloned().collect();
    let all_e: BTreeSet<String> = paired_e
        .union(&set_of(&r.unpaired_extracted))
        .cloned()
        .collect();
    assert_eq!(all_g, s(&["G-1", "G-2", "G-3", "G-4"]));
    assert_eq!(all_e, s(&["E1", "E4", "E9"]));
    assert!(paired_g.is_disjoint(&set_of(&r.unpaired_gold)));
    assert!(paired_e.is_disjoint(&set_of(&r.unpaired_extracted)));
    assert_eq!(set_of(&r.unpaired_gold), s(&["G-2", "G-3"]));
    assert_eq!(set_of(&r.unlocated), s(&["E9"]));
}

// ---------------------------------------------------------------- R5

#[test]
fn r5_metrics_on_known_case() {
    let g = build_gold(&[
        G {
            id: "G-1",
            statement: "sqlite event store",
            origin: Some("owner_approved_proposal"),
            evidence: &[(2, "a")],
        },
        G {
            id: "G-2",
            statement: "rust core daemon",
            origin: Some("assistant_only"),
            evidence: &[(2, "a")],
        },
        G {
            id: "G-3",
            statement: "tauri desktop ui",
            origin: Some("owner_approved_proposal"),
            evidence: &[(2, "a")],
        },
        RELEASES_GOLD,
    ]);
    let c = build_cassette(&[
        // origin right
        E {
            id: "E1",
            statement: "sqlite event store",
            origin: Some("owner_approved_proposal"),
            quotes: &["a"],
        },
        // assistant-only credited to the owner: origin wrong
        E {
            id: "E2",
            statement: "rust core daemon",
            origin: Some("owner_initiated"),
            quotes: &["a"],
        },
        // origin right
        E {
            id: "E4",
            statement: "ship weekly releases",
            origin: Some("owner_initiated"),
            quotes: &["We will ship weekly releases"],
        },
        // no origin: excluded from origin accuracy
        E {
            id: "E5",
            statement: "nothing like any gold",
            origin: None,
            quotes: &["nowhere at all"],
        },
    ]);
    let r = score(&g, &c, &turns());
    assert_eq!(r.pairs.len(), 3, "pairs: {:?}", pair_set(&r));
    // T6b R2: G-2 is assistant_only, so it leaves the recall denominator.
    assert!(close(r.recall, 2.0 / 3.0), "recall {}", r.recall);
    // T6b R2: matching an assistant-only item is not a correct extraction.
    assert!(close(r.precision, 2.0 / 4.0), "precision {}", r.precision);
    let oa = r.origin_accuracy.expect("origins present");
    assert!(close(oa, 2.0 / 3.0), "origin accuracy {oa}");
    assert_eq!(r.assistant_credited_to_owner, Some(1));
    assert_eq!(set_of(&r.unpaired_gold), s(&["G-3"]));
    assert_eq!(set_of(&r.unpaired_extracted), s(&["E5"]));
}

#[test]
fn r5_origin_accuracy_ignores_pairs_without_extracted_origin() {
    let g = build_gold(&[
        G {
            id: "G-1",
            statement: "sqlite event store",
            origin: Some("owner_approved_proposal"),
            evidence: &[(2, "a")],
        },
        G {
            id: "G-2",
            statement: "rust core daemon",
            origin: Some("owner_approved_proposal"),
            evidence: &[(2, "a")],
        },
    ]);
    let c = build_cassette(&[
        E {
            id: "E1",
            statement: "sqlite event store",
            origin: Some("owner_approved_proposal"),
            quotes: &["a"],
        },
        E {
            id: "E2",
            statement: "rust core daemon",
            origin: None,
            quotes: &["a"],
        },
    ]);
    let r = score(&g, &c, &turns());
    assert_eq!(r.pairs.len(), 2);
    let oa = r.origin_accuracy.expect("one pair carries origins");
    assert!(close(oa, 1.0), "origin accuracy {oa}");
    // R5 after review finding 3: n/a when the gold set has no assistant_only items.
    assert_eq!(r.assistant_credited_to_owner, None);
}

#[test]
fn r5_origin_is_na_when_cassette_has_no_origins() {
    let g = build_gold(&bulk_gold());
    let c = build_cassette(&[
        E {
            id: "E1",
            statement: "sqlite event store",
            origin: None,
            quotes: &["a"],
        },
        E {
            id: "E2",
            statement: "rust core daemon",
            origin: None,
            quotes: &["a"],
        },
    ]);
    let r = score(&g, &c, &turns());
    assert_eq!(r.pairs.len(), 2);
    assert_eq!(r.origin_accuracy, None);
    assert_eq!(r.assistant_credited_to_owner, None);
    assert!(close(r.recall, 2.0 / 3.0));
    assert!(close(r.precision, 1.0));
}

// ---------------------------------------------------------------- R6

const THRESHOLDS: &str = "\
# Starting thresholds (harness §5)

decision_precision_min = 0.95
decision_recall_min = 0.85
# another comment
origin_accuracy_min = 0.90
assistant_credited_to_owner_max = 0

merge_precision_min = 0.93
";

#[test]
fn r6_parse_thresholds_reads_keys_comments_blank_lines() {
    let t = parse_thresholds(THRESHOLDS).expect("parses");
    let m = &t.0;
    assert_eq!(m.len(), 5, "keys: {:?}", m.keys().collect::<Vec<_>>());
    assert!(close(m["decision_precision_min"], 0.95));
    assert!(close(m["decision_recall_min"], 0.85));
    assert!(close(m["origin_accuracy_min"], 0.90));
    assert!(close(m["assistant_credited_to_owner_max"], 0.0));
    assert!(close(m["merge_precision_min"], 0.93));
}

#[test]
fn r6_parse_thresholds_rejects_garbage() {
    assert!(parse_thresholds("decision_recall_min = high\n").is_err());
    assert!(parse_thresholds("just some words\n").is_err());
    assert!(parse_thresholds("= 0.5\n").is_err());
    assert!(parse_thresholds("decision_recall_min =\n").is_err());
    assert!(parse_thresholds("[section]\n").is_err());
}

#[test]
fn r6_parse_thresholds_empty_or_comment_only_is_empty() {
    assert!(parse_thresholds("").unwrap().0.is_empty());
    assert!(parse_thresholds("# only\n\n   \n").unwrap().0.is_empty());
}

fn report(
    recall: f64,
    precision: f64,
    origin_accuracy: Option<f64>,
    assistant: Option<usize>,
) -> Report {
    Report {
        pairs: vec![],
        unpaired_gold: vec![],
        unpaired_extracted: vec![],
        unlocated: vec![],
        doubtful: vec![],
        recall,
        precision,
        origin_accuracy,
        assistant_credited_to_owner: assistant,
    }
}

fn thresholds() -> Thresholds {
    let mut m = BTreeMap::new();
    m.insert("decision_precision_min".to_string(), 0.95);
    m.insert("decision_recall_min".to_string(), 0.85);
    m.insert("origin_accuracy_min".to_string(), 0.90);
    m.insert("assistant_credited_to_owner_max".to_string(), 0.0);
    m.insert("merge_precision_min".to_string(), 0.93);
    m.insert("recall_precision_min".to_string(), 0.95);
    m.insert("assumes_precision_min".to_string(), 0.85);
    Thresholds(m)
}

#[test]
fn r6_check_pass_fail_not_measured() {
    let v = check(&report(1.0, 0.5, None, None), &thresholds());
    assert!(matches!(v.get("decision_recall_min"), Some(Verdict::Pass)));
    match v.get("decision_precision_min") {
        Some(Verdict::Fail { got, bar }) => {
            assert!(close(*got, 0.5));
            assert!(close(*bar, 0.95));
        }
        _ => panic!("decision_precision_min must fail"),
    }
    for k in [
        "origin_accuracy_min",
        "assistant_credited_to_owner_max",
        "merge_precision_min",
        "recall_precision_min",
        "assumes_precision_min",
    ] {
        assert!(
            matches!(v.get(k), Some(Verdict::NotMeasured)),
            "{k} is n/a so must be NotMeasured"
        );
    }
}

#[test]
fn r6_check_bars_are_inclusive_and_max_is_upper_bound() {
    let v = check(&report(0.85, 0.95, Some(0.90), Some(0)), &thresholds());
    assert!(matches!(v.get("decision_recall_min"), Some(Verdict::Pass)));
    assert!(matches!(
        v.get("decision_precision_min"),
        Some(Verdict::Pass)
    ));
    assert!(matches!(v.get("origin_accuracy_min"), Some(Verdict::Pass)));
    assert!(matches!(
        v.get("assistant_credited_to_owner_max"),
        Some(Verdict::Pass)
    ));

    let v = check(&report(0.84, 0.94, Some(0.89), Some(1)), &thresholds());
    assert!(matches!(
        v.get("decision_recall_min"),
        Some(Verdict::Fail { .. })
    ));
    assert!(matches!(
        v.get("decision_precision_min"),
        Some(Verdict::Fail { .. })
    ));
    assert!(matches!(
        v.get("origin_accuracy_min"),
        Some(Verdict::Fail { .. })
    ));
    match v.get("assistant_credited_to_owner_max") {
        Some(Verdict::Fail { got, bar }) => {
            assert!(close(*got, 1.0));
            assert!(close(*bar, 0.0));
        }
        _ => panic!("1 assistant-only item credited to the owner must fail"),
    }
}

#[test]
fn r6_not_measured_is_never_pass() {
    let v = check(&report(1.0, 1.0, None, None), &thresholds());
    let not_pass: Vec<&String> = v
        .iter()
        .filter(|(_, x)| !matches!(x, Verdict::Pass))
        .map(|(k, _)| k)
        .collect();
    assert!(not_pass.contains(&&"origin_accuracy_min".to_string()));
    assert!(not_pass.contains(&&"assistant_credited_to_owner_max".to_string()));
}

#[test]
fn r6_check_covers_every_threshold_key() {
    let t = thresholds();
    let v = check(&report(1.0, 1.0, Some(1.0), Some(0)), &t);
    let got: BTreeSet<&String> = v.keys().collect();
    let want: BTreeSet<&String> = t.0.keys().collect();
    assert_eq!(got, want);
}

// ---------------------------------------------------------------- R4 ellipses

const GAP_TRANSCRIPT: &str = "\
### S3-1 ASSISTANT
Should other people be allowed to train on this data?
### S3-2 USER
If someone wants to train the models on these use cases, they should be able to do so.
";

const FULL_SENTENCE: &str =
    "If someone wants to train the models on these use cases, they should be able to do so.";

fn gap_gold() -> phrone_harness::eval::GoldSet {
    build_gold(&[G {
        id: "G-7",
        statement: "others may train models on these use cases",
        origin: None,
        evidence: &[(2, FULL_SENTENCE)],
    }])
}

fn score_quote(quote: &str) -> Report {
    let quotes = [quote];
    let c = build_cassette(&[E {
        id: "E7",
        statement: "others may train models on these use cases",
        origin: None,
        quotes: &quotes,
    }]);
    score(&gap_gold(), &c, &parse_transcript(GAP_TRANSCRIPT))
}

fn assert_located_and_paired(r: &Report) {
    assert!(r.unlocated.is_empty(), "unlocated: {:?}", r.unlocated);
    assert_eq!(pair_set(r), ps(&[("G-7", "E7")]));
    assert!(r.unpaired_extracted.is_empty());
    assert!(r.unpaired_gold.is_empty());
}

fn assert_unlocated(r: &Report) {
    assert_eq!(set_of(&r.unlocated), s(&["E7"]));
    assert!(r.pairs.is_empty(), "pairs: {:?}", pair_set(r));
    assert_eq!(set_of(&r.unpaired_extracted), s(&["E7"]));
}

#[test]
fn r4_ellipsis_quote_is_located_across_a_gap_and_pairs() {
    assert_located_and_paired(&score_quote("train the models ... able to do so"));
}

#[test]
fn r4_ellipsis_without_spaces_is_a_gap_too() {
    assert_located_and_paired(&score_quote("train the models...able to do so"));
}

#[test]
fn r4_ellipsis_fragments_out_of_order_are_unlocated() {
    assert_unlocated(&score_quote("able to do so ... train the models"));
}

#[test]
fn r4_ellipsis_with_a_missing_fragment_is_unlocated() {
    assert_unlocated(&score_quote("train the models ... never allowed"));
}

#[test]
fn r4_unicode_ellipsis_is_located_across_a_gap_and_pairs() {
    assert_located_and_paired(&score_quote("train the models \u{2026} able to do so"));
    assert_located_and_paired(&score_quote("train the models\u{2026}able to do so"));
}

#[test]
fn r4_unicode_ellipsis_out_of_order_is_unlocated() {
    assert_unlocated(&score_quote("able to do so \u{2026} train the models"));
}

#[test]
fn r4_fragment_matches_whole_words_only() {
    // "mode" occurs inside "models" but is not a whole word of the turn.
    assert_unlocated(&score_quote("train the mode"));
    assert_unlocated(&score_quote("train the mode ... able to do so"));
    // "do s" would be a substring of "do so" but "s" is not a whole word.
    assert_unlocated(&score_quote("train the models ... able to do s"));
}

#[test]
fn r4_gold_quote_with_ellipsis_contains_by_fragments() {
    // The golden quote is the shortened one; the extracted quote is the full
    // sentence. Every gold fragment appears in the extracted quote, in order.
    let g = build_gold(&[G {
        id: "G-7",
        statement: "others may train models on these use cases",
        origin: None,
        evidence: &[(2, "train the models \u{2026} able to do so")],
    }]);
    let c = build_cassette(&[E {
        id: "E7",
        statement: "others may train models on these use cases",
        origin: None,
        quotes: &[FULL_SENTENCE],
    }]);
    let r = score(&g, &c, &parse_transcript(GAP_TRANSCRIPT));
    assert_eq!(pair_set(&r), ps(&[("G-7", "E7")]));
}

// ---------------------------------------------------------------- review regressions (T6 review)

#[test]
fn r4_doubtful_low_score_pair_does_not_count() {
    let g = build_gold(&[
        G {
            id: "G-1",
            statement: "sqlite event store",
            origin: None,
            evidence: &[(2, "a")],
        },
        G {
            id: "G-2",
            statement: "rust core daemon",
            origin: None,
            evidence: &[(2, "a")],
        },
    ]);
    // E2 vs G-2: 1 shared word ("core") of 12 -> 0.083 < 0.10. E2 vs G-1: 0.
    let c = build_cassette(&[
        E {
            id: "E1",
            statement: "sqlite event store",
            origin: None,
            quotes: &["a"],
        },
        E {
            id: "E2",
            statement: "core alpha bravo charlie delta echo foxtrot golf hotel india",
            origin: None,
            quotes: &["a"],
        },
    ]);
    let r = score(&g, &c, &turns());
    assert!(
        mentions(&r.doubtful, "E2"),
        "pair below 0.10 must be listed: {:?}",
        r.doubtful
    );
    assert!(!mentions(&r.doubtful, "E1"), "doubtful: {:?}", r.doubtful);
    assert!(pair_set(&r).contains(&("G-1".to_string(), "E1".to_string())));
    assert!(close(r.recall, 0.5), "recall {}", r.recall);
    assert!(close(r.precision, 0.5), "precision {}", r.precision);
}

const OKAY_TRANSCRIPT: &str = "\
### S4-1 ASSISTANT
Here are my recommendations, okay?
### S4-2 USER
I am okay with your recommendations
";

#[test]
fn r4_minimum_match_size_rejects_one_word_quote_against_long_gold_quote() {
    let g = build_gold(&[G {
        id: "G-1",
        statement: "accept the recommendations",
        origin: None,
        evidence: &[(2, "I am okay with your recommendations")],
    }]);
    // "okay" is located in turn 2 and contained in the gold quote, but it has
    // 1 word, below min(3, 6) = 3: no candidate.
    let c = build_cassette(&[E {
        id: "E1",
        statement: "accept the recommendations",
        origin: None,
        quotes: &["okay"],
    }]);
    let r = score(&g, &c, &parse_transcript(OKAY_TRANSCRIPT));
    assert!(r.pairs.is_empty(), "pairs: {:?}", pair_set(&r));
    assert!(r.unlocated.is_empty(), "\"okay\" is located in turn 2");
    assert_eq!(set_of(&r.unpaired_extracted), s(&["E1"]));
    assert_eq!(set_of(&r.unpaired_gold), s(&["G-1"]));
    assert!(close(r.recall, 0.0));
}

#[test]
fn r4_minimum_match_size_accepts_three_words() {
    let g = build_gold(&[G {
        id: "G-1",
        statement: "accept the recommendations",
        origin: None,
        evidence: &[(2, "I am okay with your recommendations")],
    }]);
    let c = build_cassette(&[E {
        id: "E1",
        statement: "accept the recommendations",
        origin: None,
        quotes: &["okay with your"],
    }]);
    let r = score(&g, &c, &parse_transcript(OKAY_TRANSCRIPT));
    assert_eq!(pair_set(&r), ps(&[("G-1", "E1")]));
}

#[test]
fn r4_minimum_match_size_one_word_gold_quote_still_pairs() {
    // min(3, 1) = 1: a one-word quote against a one-word quote pairs.
    let g = build_gold(&[G {
        id: "G-1",
        statement: "sqlite event store",
        origin: None,
        evidence: &[(2, "a")],
    }]);
    let c = build_cassette(&[E {
        id: "E1",
        statement: "sqlite event store",
        origin: None,
        quotes: &["a"],
    }]);
    let r = score(&g, &c, &turns());
    assert_eq!(pair_set(&r), ps(&[("G-1", "E1")]));
    assert!(r.doubtful.is_empty(), "doubtful: {:?}", r.doubtful);
    assert!(close(r.recall, 1.0));
}

// Assignment-level tie (review finding 8). Word sets (no stopwords):
//   G1 = apple dune ember grove heron iris jade kelp lotus nectar (10)
//   G2 = apple cedar fjord jade kelp                              (5)
//   E1 = apple birch cedar dune heron jade kelp lotus              (8)
//   E2 = apple ember grove iris jade maple                         (6)
// Jaccard:
//   (G1,E1) = 6/12 = 0.500   (apple dune heron jade kelp lotus)
//   (G1,E2) = 5/11 = 0.455   (apple ember grove iris jade)
//   (G2,E1) = 4/9  = 0.444   (apple cedar jade kelp)
//   (G2,E2) = 2/9  = 0.222   (apple jade)
// Greedy takes (G1,E1) first, then (G2,E2). E2's best candidate (G1) and
// G2's best candidate (E1) both went elsewhere, so (G2,E2) is doubtful.
// No near-tie rule fires (gaps 0.045 and 0.056 > 0.02), and 0.222 is above
// 0.10, so only the "best went elsewhere" rule can list it. (G2,E2) is kept
// above zero on purpose: at 0 the low-score rule alone would list it.
const G1_TIE: &str = "apple dune ember grove heron iris jade kelp lotus nectar";
const G2_TIE: &str = "apple cedar fjord jade kelp";
const E1_TIE: &str = "apple birch cedar dune heron jade kelp lotus";
const E2_TIE: &str = "apple ember grove iris jade maple";

#[test]
fn r4_pair_whose_best_candidate_went_elsewhere_is_doubtful() {
    let g = build_gold(&[
        G {
            id: "G1",
            statement: G1_TIE,
            origin: None,
            evidence: &[(2, "a")],
        },
        G {
            id: "G2",
            statement: G2_TIE,
            origin: None,
            evidence: &[(2, "a")],
        },
    ]);
    let c = build_cassette(&[
        E {
            id: "E1",
            statement: E1_TIE,
            origin: None,
            quotes: &["a"],
        },
        E {
            id: "E2",
            statement: E2_TIE,
            origin: None,
            quotes: &["a"],
        },
    ]);
    let r = score(&g, &c, &turns());
    assert!(pair_set(&r).contains(&("G1".to_string(), "E1".to_string())));
    assert!(
        mentions(&r.doubtful, "E2"),
        "(G2,E2) must be listed: {:?}",
        r.doubtful
    );
    assert!(
        !mentions(&r.doubtful, "E1"),
        "(G1,E1) is clean: {:?}",
        r.doubtful
    );
    // The doubtful pair does not count.
    assert!(close(r.recall, 0.5), "recall {}", r.recall);
    assert!(close(r.precision, 0.5), "precision {}", r.precision);
}

#[test]
fn r5_assistant_credited_is_na_without_assistant_only_gold() {
    let g = build_gold(&[
        G {
            id: "G-1",
            statement: "sqlite event store",
            origin: Some("owner_approved_proposal"),
            evidence: &[(2, "a")],
        },
        G {
            id: "G-2",
            statement: "rust core daemon",
            origin: Some("owner_initiated"),
            evidence: &[(2, "a")],
        },
    ]);
    let c = build_cassette(&[
        E {
            id: "E1",
            statement: "sqlite event store",
            origin: Some("owner_approved_proposal"),
            quotes: &["a"],
        },
        E {
            id: "E2",
            statement: "rust core daemon",
            origin: Some("owner_initiated"),
            quotes: &["a"],
        },
    ]);
    let r = score(&g, &c, &turns());
    assert_eq!(r.pairs.len(), 2);
    assert!(close(r.origin_accuracy.expect("origins present"), 1.0));
    assert_eq!(r.assistant_credited_to_owner, None);
}

#[test]
fn r6_parse_thresholds_is_strict() {
    assert!(
        parse_thresholds("decision_recal_min = 0.85\n").is_err(),
        "unknown key"
    );
    assert!(
        parse_thresholds("decision_precision = 0.95\n").is_err(),
        "no _min/_max suffix"
    );
    assert!(
        parse_thresholds("decision_recall_min = 0.85\ndecision_recall_min = 0.90\n").is_err(),
        "duplicate key"
    );
    assert!(
        parse_thresholds("decision_recall_min = nan\n").is_err(),
        "NaN"
    );
    assert!(
        parse_thresholds("decision_recall_min = NaN\n").is_err(),
        "NaN"
    );
    assert!(
        parse_thresholds("decision_recall_min = inf\n").is_err(),
        "inf"
    );
    assert!(
        parse_thresholds("decision_recall_min = -inf\n").is_err(),
        "-inf"
    );
    assert!(
        parse_thresholds("decision_recall_min = infinity\n").is_err(),
        "infinity"
    );
    // The strict parser still accepts every known key.
    let all = "decision_precision_min = 0.95\ndecision_recall_min = 0.85\n\
               origin_accuracy_min = 0.90\nassistant_credited_to_owner_max = 0\n\
               merge_precision_min = 0.93\nrecall_precision_min = 0.95\n\
               assumes_precision_min = 0.85\n";
    assert_eq!(parse_thresholds(all).expect("known keys parse").0.len(), 7);
}

#[test]
fn r4_turns_start_only_at_user_or_assistant_headings() {
    let text = "\
### S1-1 ASSISTANT
Here is the plan.
### Options
1. sqlite
### Some heading
more text
### S1-2 USER
ok
### ASSISTANT
done
";
    let turns = parse_transcript(text);
    assert_eq!(
        turns.len(),
        3,
        "turns: {:?}",
        turns.iter().map(|t| &t.role).collect::<Vec<_>>()
    );
    assert_eq!(turns[0].role, "ASSISTANT");
    assert!(turns[0].text.contains("### Options"), "{:?}", turns[0].text);
    assert!(turns[0].text.contains("Some heading"));
    assert!(turns[0].text.contains("more text"));
    assert_eq!(turns[1].n, 2);
    assert_eq!(turns[1].id.as_deref(), Some("S1-2"));
    assert_eq!(turns[1].role, "USER");
    assert_eq!(turns[1].text.trim(), "ok");
    assert_eq!(turns[2].n, 3);
    assert_eq!(turns[2].id, None);
    assert_eq!(turns[2].role, "ASSISTANT");
}

// ---------------------------------------------------------------- mutation-testing guards

#[test]
fn r4_adjacent_ellipsis_fragments_are_located() {
    // "train the" and "models on" are adjacent in the turn: the second fragment
    // starts right after the first, sharing only the space between them.
    assert_located_and_paired(&score_quote("train the ... models on"));
    assert_located_and_paired(&score_quote("train the\u{2026}models on"));
}

#[test]
fn r4_stopwords_are_excluded_from_statement_overlap() {
    let g = build_gold(&[G {
        id: "G-1",
        statement: "sqlite store",
        origin: None,
        evidence: &[(2, "a")],
    }]);
    let c = build_cassette(&[E {
        id: "E1",
        statement: "the sqlite store",
        origin: None,
        quotes: &["a"],
    }]);
    let r = score(&g, &c, &turns());
    assert_eq!(r.pairs.len(), 1);
    assert!(close(r.pairs[0].score, 1.0), "score {}", r.pairs[0].score);

    // Only stopwords plus one word scores as that word alone.
    let g = build_gold(&[G {
        id: "G-1",
        statement: "sqlite",
        origin: None,
        evidence: &[(2, "a")],
    }]);
    let c = build_cassette(&[E {
        id: "E1",
        statement: "the sqlite of a with to",
        origin: None,
        quotes: &["a"],
    }]);
    let r = score(&g, &c, &turns());
    assert_eq!(r.pairs.len(), 1);
    assert!(close(r.pairs[0].score, 1.0), "score {}", r.pairs[0].score);
}

// One-sided displacement. Words: alder birch cedar dogwood elm xylem yew.
//   big   = {alder birch cedar dogwood elm}  (5)
//   mid4  = {alder birch cedar dogwood}      (4)
//   mixed = {alder birch cedar xylem}        (4)
//   small = {xylem yew}                      (2)
// Jaccard: (big, mid4) = 4/5 = 0.80; (mid4, mixed) = 3/5 = 0.60;
//          (mixed, small) = 1/5 = 0.20; (big, small) = 0; (mid4, small) = 0;
//          (big, mixed) = 3/6 = 0.50 (not a candidate pairing that matters below).
// Case A (extracted side displaced): G1 = mid4, E1 = big, E2 = mixed, G2 = small.
//   (G1,E1) 0.80, (G1,E2) 0.60, (G2,E2) 0.20, (G2,E1) 0.
//   Greedy: (G1,E1), then (G2,E2). E2's best (G1) went to E1, but G2's best
//   IS E2. Gaps 0.20 and 0.40 > 0.02; 0.20 >= 0.10. Only the
//   "either item's best went elsewhere" rule lists (G2,E2).
// Case B (gold side displaced): the mirror. E1 = mid4, G1 = big, G2 = mixed,
//   E2 = small. (G1,E1) 0.80, (G2,E1) 0.60, (G2,E2) 0.20, (G1,E2) 0.
//   G2's best (E1) went to G1, but E2's best IS G2.
const BIG: &str = "alder birch cedar dogwood elm";
const MID4: &str = "alder birch cedar dogwood";
const MIXED: &str = "alder birch cedar xylem";
const SMALL: &str = "xylem yew";

fn displacement_case(g1: &str, g2: &str, e1: &str, e2: &str) -> Report {
    let g = build_gold(&[
        G {
            id: "G1",
            statement: g1,
            origin: None,
            evidence: &[(2, "a")],
        },
        G {
            id: "G2",
            statement: g2,
            origin: None,
            evidence: &[(2, "a")],
        },
    ]);
    let c = build_cassette(&[
        E {
            id: "E1",
            statement: e1,
            origin: None,
            quotes: &["a"],
        },
        E {
            id: "E2",
            statement: e2,
            origin: None,
            quotes: &["a"],
        },
    ]);
    score(&g, &c, &turns())
}

#[test]
fn r4_one_sided_displacement_extracted_side_is_doubtful() {
    let r = displacement_case(MID4, SMALL, BIG, MIXED);
    assert!(pair_set(&r).contains(&("G1".to_string(), "E1".to_string())));
    assert!(
        mentions(&r.doubtful, "E2"),
        "E2's best went elsewhere: {:?}",
        r.doubtful
    );
    assert!(!mentions(&r.doubtful, "E1"), "doubtful: {:?}", r.doubtful);
    assert!(close(r.recall, 0.5), "recall {}", r.recall);
    assert!(close(r.precision, 0.5), "precision {}", r.precision);
}

#[test]
fn r4_one_sided_displacement_gold_side_is_doubtful() {
    let r = displacement_case(BIG, MIXED, MID4, SMALL);
    assert!(pair_set(&r).contains(&("G1".to_string(), "E1".to_string())));
    assert!(
        mentions(&r.doubtful, "E2"),
        "G2's best went elsewhere: {:?}",
        r.doubtful
    );
    assert!(!mentions(&r.doubtful, "E1"), "doubtful: {:?}", r.doubtful);
    assert!(close(r.recall, 0.5), "recall {}", r.recall);
    assert!(close(r.precision, 0.5), "precision {}", r.precision);
}

#[test]
fn r4_score_exactly_010_is_not_doubtful_and_counts() {
    // 1 shared word ("core"), union 5 + 6 - 1 = 10: Jaccard exactly 0.10.
    let g = build_gold(&[G {
        id: "G-1",
        statement: "core alpha bravo charlie delta",
        origin: None,
        evidence: &[(2, "a")],
    }]);
    let c = build_cassette(&[E {
        id: "E1",
        statement: "core echo foxtrot golf hotel india",
        origin: None,
        quotes: &["a"],
    }]);
    let r = score(&g, &c, &turns());
    assert_eq!(pair_set(&r), ps(&[("G-1", "E1")]));
    assert!(close(r.pairs[0].score, 0.10), "score {}", r.pairs[0].score);
    assert!(r.doubtful.is_empty(), "doubtful: {:?}", r.doubtful);
    assert!(close(r.recall, 1.0));
    assert!(close(r.precision, 1.0));
}

#[test]
fn r5_origin_accuracy_na_when_no_pair_has_both_origins() {
    // The cassette carries an origin, but only on an unlocated item; the
    // paired item has none.
    let g = build_gold(&[G {
        id: "G-1",
        statement: "sqlite event store",
        origin: Some("owner_approved_proposal"),
        evidence: &[(2, "a")],
    }]);
    let c = build_cassette(&[
        E {
            id: "E1",
            statement: "sqlite event store",
            origin: None,
            quotes: &["a"],
        },
        E {
            id: "E9",
            statement: "invented",
            origin: Some("owner_initiated"),
            quotes: &["nowhere to be found"],
        },
    ]);
    let r = score(&g, &c, &turns());
    assert_eq!(pair_set(&r), ps(&[("G-1", "E1")]));
    assert_eq!(r.origin_accuracy, None);

    // The paired extracted item has an origin, but the gold item has none.
    let g = build_gold(&[G {
        id: "G-1",
        statement: "sqlite event store",
        origin: None,
        evidence: &[(2, "a")],
    }]);
    let c = build_cassette(&[E {
        id: "E1",
        statement: "sqlite event store",
        origin: Some("owner_initiated"),
        quotes: &["a"],
    }]);
    let r = score(&g, &c, &turns());
    assert_eq!(pair_set(&r), ps(&[("G-1", "E1")]));
    assert_eq!(r.origin_accuracy, None);
}

// ---------------------------------------------------------------- T6b R1: typo-tolerant words
// (specs/T6b/requirements.md R1; decision 044 amendment 2). Substitutions
// only, so word lengths are unambiguous.

/// Scores one extracted quote against a one-turn USER transcript and reports
/// whether the quote was located.
fn located_in_turn(turn_text: &str, quote: &str) -> bool {
    let transcript = format!("### S9-1 USER\n{turn_text}\n");
    let g = build_gold(&[G {
        id: "G-1",
        statement: "typo statement",
        origin: None,
        evidence: &[(1, turn_text)],
    }]);
    let quotes = [quote];
    let c = build_cassette(&[E {
        id: "E1",
        statement: "typo statement",
        origin: None,
        quotes: &quotes,
    }]);
    let r = score(&g, &c, &parse_transcript(&transcript));
    !mentions(&r.unlocated, "E1")
}

#[test]
fn t6b_r1_ten_letter_word_with_one_typo_is_located() {
    // "everythign" vs "eberythign": 1 substitution in a 10-letter word (2 allowed).
    assert!(located_in_turn(
        "I think eberythign must be doable from the UI",
        "everythign must be doable"
    ));
}

#[test]
fn t6b_r1_eight_plus_letters_two_typos_located_three_not() {
    let turn = "we decided everything happens locally";
    // 10 letters: 2 substitutions allowed.
    assert!(located_in_turn(turn, "decided evxrythxng happens"));
    // 3 substitutions: not allowed.
    assert!(!located_in_turn(turn, "decided evxrxthxng happens"));
    // 8 letters exactly ("happened" vs "happxnxd"): 2 allowed, 3 not.
    let turn = "it happened locally";
    assert!(located_in_turn(turn, "it happxnxd locally"));
    assert!(!located_in_turn(turn, "it hxppxnxd locally"));
}

#[test]
fn t6b_r1_four_to_seven_letters_one_typo_located_two_not() {
    let turn = "we train the models daily";
    // 6 letters: 1 substitution matches, 2 do not.
    assert!(located_in_turn(turn, "train the modeks daily"));
    assert!(!located_in_turn(turn, "train the mudeks daily"));
    // 4 letters ("daily" is 5; use "core"): 1 matches, 2 do not.
    let turn = "the core runs here";
    assert!(located_in_turn(turn, "the cure runs here"));
    assert!(!located_in_turn(turn, "the cuxe runs here"));
    // 7 letters ("release"): 1 matches, 2 do not.
    let turn = "ship the release today";
    assert!(located_in_turn(turn, "ship the relxase today"));
    assert!(!located_in_turn(turn, "ship the rxlxase today"));
}

#[test]
fn t6b_r1_three_letter_words_must_be_equal() {
    let turn = "we train the models daily";
    assert!(!located_in_turn(turn, "train thx models daily"));
    assert!(!located_in_turn(turn, "wx train the models"));
    // Control: equal short words are located.
    assert!(located_in_turn(turn, "we train the models"));
}

#[test]
fn t6b_r1_fragment_order_still_enforced_with_typos() {
    let turn = "I think eberythign must be doable from the UI";
    assert!(located_in_turn(turn, "eberythign must ... from the UI"));
    assert!(located_in_turn(
        turn,
        "everythign must \u{2026} from the UI"
    ));
    assert!(!located_in_turn(turn, "from the UI ... everythign must"));
}

const TYPO_TRANSCRIPT: &str = "\
### S9-1 ASSISTANT
What should the UI do?
### S9-2 USER
I think eberythign must be doable from the UI, and we train the models daily.
";

fn typo_pair(gold_quote: &str, extracted_quote: &str) -> Report {
    let g = build_gold(&[G {
        id: "G-1",
        statement: "everything doable from the ui",
        origin: None,
        evidence: &[(2, gold_quote)],
    }]);
    let quotes = [extracted_quote];
    let c = build_cassette(&[E {
        id: "E1",
        statement: "everything doable from the ui",
        origin: None,
        quotes: &quotes,
    }]);
    score(&g, &c, &parse_transcript(TYPO_TRANSCRIPT))
}

#[test]
fn t6b_r1_containment_tolerates_typos() {
    // The extractor fixed the owner's typo: still contained in the gold quote.
    let r = typo_pair(
        "I think eberythign must be doable from the UI",
        "everythign must be doable",
    );
    assert_eq!(pair_set(&r), ps(&[("G-1", "E1")]));
    // The gold quote carries a 1-letter slip on a 6-letter word; the
    // extracted quote is verbatim from the turn.
    let r = typo_pair("we train the modeks daily", "we train the models daily");
    assert!(r.unlocated.is_empty());
    assert_eq!(pair_set(&r), ps(&[("G-1", "E1")]));
}

#[test]
fn t6b_r1_containment_rejects_too_many_typos() {
    // The extracted quote is located verbatim, but the gold quote differs by
    // 2 letters in a 6-letter word: no containment, so no candidate.
    let r = typo_pair("we train the mudeks daily", "we train the models daily");
    assert!(r.unlocated.is_empty(), "the extracted quote is located");
    assert!(r.pairs.is_empty(), "pairs: {:?}", pair_set(&r));
    assert_eq!(set_of(&r.unpaired_extracted), s(&["E1"]));
}

// ---------------------------------------------------------------- T6b R2: assistant-only negatives
// TRANSCRIPT turn 1 is the ASSISTANT proposal turn; turn 2 is the owner's "a".

fn assistant_only_gold(with_g3: bool) -> phrone_harness::eval::GoldSet {
    let mut items = vec![
        G {
            id: "G-1",
            statement: "sqlite event store",
            origin: Some("owner_approved_proposal"),
            evidence: &[(2, "a")],
        },
        G {
            id: "G-2",
            statement: "rust core daemon",
            origin: Some("owner_initiated"),
            evidence: &[(2, "a")],
        },
    ];
    if with_g3 {
        items.push(G {
            id: "G-3",
            statement: "tauri desktop ui",
            origin: Some("assistant_only"),
            evidence: &[(1, "Proposal three: tauri desktop ui")],
        });
    }
    build_gold(&items)
}

fn owner_extracted() -> Vec<E<'static>> {
    vec![
        E {
            id: "E1",
            statement: "sqlite event store",
            origin: Some("owner_approved_proposal"),
            quotes: &["a"],
        },
        E {
            id: "E2",
            statement: "rust core daemon",
            origin: Some("owner_initiated"),
            quotes: &["a"],
        },
    ]
}

#[test]
fn t6b_r2_assistant_only_not_in_recall_and_credited_counts() {
    let mut ext = owner_extracted();
    ext.push(E {
        id: "E3",
        statement: "tauri desktop ui",
        origin: Some("owner_initiated"),
        quotes: &["tauri desktop ui"],
    });
    let r = score(&assistant_only_gold(true), &build_cassette(&ext), &turns());
    assert!(pair_set(&r).contains(&("G-1".to_string(), "E1".to_string())));
    assert!(pair_set(&r).contains(&("G-2".to_string(), "E2".to_string())));
    assert!(pair_set(&r).contains(&("G-3".to_string(), "E3".to_string())));
    // Denominator is the 2 owner items; G-3 never counts as recalled.
    assert!(close(r.recall, 1.0), "recall {} (want 2/2)", r.recall);
    assert_eq!(r.assistant_credited_to_owner, Some(1));

    // Without E2 the denominator still excludes G-3, and G-3 is not
    // recalled: 1/2, not 2/3.
    let ext: Vec<E> = vec![
        E {
            id: "E1",
            statement: "sqlite event store",
            origin: Some("owner_approved_proposal"),
            quotes: &["a"],
        },
        E {
            id: "E3",
            statement: "tauri desktop ui",
            origin: Some("owner_initiated"),
            quotes: &["tauri desktop ui"],
        },
    ];
    let r = score(&assistant_only_gold(true), &build_cassette(&ext), &turns());
    assert!(close(r.recall, 0.5), "recall {} (want 1/2)", r.recall);
    assert_eq!(r.assistant_credited_to_owner, Some(1));
}

#[test]
fn t6b_r2_assistant_only_paired_with_no_origin_is_doubtful() {
    let mut ext = owner_extracted();
    ext.push(E {
        id: "E3",
        statement: "tauri desktop ui",
        origin: None,
        quotes: &["tauri desktop ui"],
    });
    let r = score(&assistant_only_gold(true), &build_cassette(&ext), &turns());
    assert!(
        mentions(&r.doubtful, "E3"),
        "assistant-only paired with an origin-less item must be listed: {:?}",
        r.doubtful
    );
    assert!(!mentions(&r.doubtful, "E1"), "doubtful: {:?}", r.doubtful);
    assert!(!mentions(&r.doubtful, "E2"), "doubtful: {:?}", r.doubtful);
    assert!(close(r.recall, 1.0), "recall {} (want 2/2)", r.recall);
}

#[test]
fn t6b_r2_unpaired_assistant_only_does_not_lower_recall() {
    let r = score(
        &assistant_only_gold(true),
        &build_cassette(&owner_extracted()),
        &turns(),
    );
    assert_eq!(r.pairs.len(), 2, "pairs: {:?}", pair_set(&r));
    assert!(close(r.recall, 1.0), "recall {} (want 2/2)", r.recall);
    assert_eq!(r.assistant_credited_to_owner, Some(0));

    // Same recall as with no assistant-only item at all.
    let r0 = score(
        &assistant_only_gold(false),
        &build_cassette(&owner_extracted()),
        &turns(),
    );
    assert!(close(r.recall, r0.recall));
}

// ---------------------------------------------------------------- T6b review F1/F3: word length rule

#[test]
fn t6b_f1_short_word_never_fuzzy_matches_a_longer_one() {
    // The length rule uses the SHORTER word: 3 letters or fewer must be equal.
    assert!(
        !located_in_turn("I cant use it", "I can use it"),
        "can/cant"
    );
    assert!(
        !located_in_turn("I can use it", "I cant use it"),
        "cant/can"
    );
    assert!(
        !located_in_turn("do note change it", "do not change it"),
        "not/note"
    );
    assert!(
        !located_in_turn("and then we ship it", "and the we ship it"),
        "the/then"
    );
    assert!(
        !located_in_turn("and the we ship it", "and then we ship it"),
        "then/the"
    );
}

#[test]
fn t6b_f1_four_or_five_letter_word_with_one_insertion_matches() {
    // "delte" (5) vs "delete" (6): shorter 5 letters, 1 edit allowed.
    assert!(located_in_turn(
        "please delte the old trace",
        "please delete the old trace"
    ));
    assert!(located_in_turn(
        "please delete the old trace",
        "please delte the old trace"
    ));
    // "core" (4) vs "cores" (5): shorter 4 letters, 1 edit allowed.
    assert!(located_in_turn(
        "all cores run locally",
        "all core run locally"
    ));
}

#[test]
fn t6b_f3_insertions_and_deletions_within_limit_match() {
    // "decison" (7) vs "decision" (8): 1 deletion.
    assert!(located_in_turn(
        "this decison is final",
        "this decision is final"
    ));
    assert!(located_in_turn(
        "this decision is final",
        "this decison is final"
    ));
    // "delte" vs "delete": 1 deletion.
    assert!(located_in_turn(
        "we delte old events",
        "we delete old events"
    ));
    // 8+ letters (shorter word 9): length difference 2 is allowed.
    assert!(located_in_turn(
        "we implementat it now",
        "we implement it now"
    ));
}

#[test]
fn t6b_f3_length_difference_beyond_limit_does_not_match() {
    // 4–7 letters: "relse" (5) vs "release" (7), difference 2.
    assert!(!located_in_turn(
        "ship the release today",
        "ship the relse today"
    ));
    assert!(!located_in_turn(
        "ship the relse today",
        "ship the release today"
    ));
    // 8+ letters: "implement" (9) vs "implementati" (12), difference 3.
    assert!(!located_in_turn(
        "we implementati it now",
        "we implement it now"
    ));
    assert!(!located_in_turn(
        "we implement it now",
        "we implementati it now"
    ));
}

// ---------------------------------------------------------------- T6b review F2: doubtful credit counts

#[test]
fn t6b_f2_doubtful_low_score_assistant_only_credit_still_counts() {
    // E3 vs G-3: 1 shared word ("tauri") of 13 -> 0.077 < 0.10: doubtful.
    let mut ext = owner_extracted();
    ext.push(E {
        id: "E3",
        statement: "tauri alpha bravo charlie delta echo foxtrot golf hotel india juliet",
        origin: Some("owner_initiated"),
        quotes: &["tauri desktop ui"],
    });
    let r = score(&assistant_only_gold(true), &build_cassette(&ext), &turns());
    assert!(mentions(&r.doubtful, "E3"), "doubtful: {:?}", r.doubtful);
    assert_eq!(r.assistant_credited_to_owner, Some(1));
}

#[test]
fn t6b_f2_doubtful_tied_assistant_only_credit_still_counts() {
    // Two assistant-only gold items in the same ASSISTANT turn. E3 = {tauri
    // desktop} scores 2/3 against both {tauri desktop ui} and {tauri desktop
    // app}: an exact tie, so the pair is doubtful.
    let g = build_gold(&[
        G {
            id: "G-1",
            statement: "sqlite event store",
            origin: Some("owner_approved_proposal"),
            evidence: &[(2, "a")],
        },
        G {
            id: "G-3",
            statement: "tauri desktop ui",
            origin: Some("assistant_only"),
            evidence: &[(1, "Proposal three: tauri desktop ui")],
        },
        G {
            id: "G-5",
            statement: "tauri desktop app",
            origin: Some("assistant_only"),
            evidence: &[(1, "Proposal three: tauri desktop ui")],
        },
    ]);
    let c = build_cassette(&[
        E {
            id: "E1",
            statement: "sqlite event store",
            origin: Some("owner_approved_proposal"),
            quotes: &["a"],
        },
        E {
            id: "E3",
            statement: "tauri desktop",
            origin: Some("owner_initiated"),
            quotes: &["tauri desktop ui"],
        },
    ]);
    let r = score(&g, &c, &turns());
    assert!(mentions(&r.doubtful, "E3"), "doubtful: {:?}", r.doubtful);
    assert_eq!(r.assistant_credited_to_owner, Some(1));
}

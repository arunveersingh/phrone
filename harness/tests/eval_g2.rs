//! T6b R3–R5 acceptance: replaying the Exp 2b cassette against golden set G2
//! (specs/T6b/requirements.md; decision 044 amendment 2).
//!
//! The transcript is private (Y10). Without `.private/eval-inputs/` these tests
//! print a visible SKIP line and return; they never pass silently on data.

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

use phrone_harness::eval::{
    Cassette, GoldSet, Turn, load_cassette, load_gold, normalize, parse_transcript, score,
    verify_input,
};

// ------------------------------------------- owner-reviewed dry run (T6b R5)
// Fill these from the owner-reviewed dry run and record them in
// specs/T6b/design.md (R5). The acceptance test fails while any is `None`.
// The rules are never tuned to reach these numbers.
/// Recall from the owner-reviewed dry run (specs/T6b/design.md).
// Owner-reviewed dry run (2026-11-11): 13 owner items recalled; D6 duplicates 003.
const EXPECTED_RECALL: Option<f64> = Some(1.0); // 13 / 13
/// Precision from the owner-reviewed dry run.
const EXPECTED_PRECISION: Option<f64> = Some(13.0 / 14.0);
/// Exact (gold id, extracted id) pairs from the owner-reviewed dry run.
const EXPECTED_PAIRS: Option<&[(&str, &str)]> = Some(&[
    ("G2-001", "D3"),
    ("G2-002", "D5"),
    ("G2-003", "D2"),
    ("G2-004a", "D7"),
    ("G2-005a", "D8"),
    ("G2-007a", "D11"),
    ("G2-007b", "D12"),
    ("G2-name", "D14"),
    ("G2-rust", "D1"),
    ("G2-trace", "D4"),
    ("G2-plan", "D9"),
    ("G2-survey", "D10"),
    ("G2-git", "D13"),
]);

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("harness has a parent dir")
        .to_path_buf()
}

struct Inputs {
    gold: GoldSet,
    cassette: Cassette,
    turns: Vec<Turn>,
}

/// Loads G2, the exp2b cassette and the verified private transcript, or
/// returns `None` after printing a visible SKIP line.
fn inputs() -> Option<Inputs> {
    let root = repo_root();
    let input = root.join(".private/eval-inputs/session1-conversation.txt");
    if !input.exists() {
        println!("SKIP eval_g2: private inputs not present (Y10)");
        eprintln!("SKIP eval_g2: private inputs not present (Y10)");
        return None;
    }
    let gold_text = fs::read_to_string(root.join("evals/golden/G2.json"))
        .expect("evals/golden/G2.json must exist");
    let cassette_text = fs::read_to_string(root.join("evals/cassettes/exp2b.json"))
        .expect("evals/cassettes/exp2b.json must exist");
    let gold = load_gold(&gold_text).expect("G2 loads");
    let cassette = load_cassette(&cassette_text).expect("exp2b cassette loads");

    let bytes = fs::read(&input).expect("private input readable");
    verify_input(&gold, &bytes).expect("input SHA-256 matches G2");
    let text = String::from_utf8(bytes).expect("transcript is UTF-8");
    let turns = parse_transcript(&text);
    Some(Inputs {
        gold,
        cassette,
        turns,
    })
}

fn print_report(r: &phrone_harness::eval::Report) {
    println!("G2 / exp2b report");
    println!("  recall    = {:.4} ({} pairs)", r.recall, r.pairs.len());
    println!("  precision = {:.4}", r.precision);
    println!("  origin accuracy = {:?}", r.origin_accuracy);
    println!(
        "  assistant-only credited to owner = {:?}",
        r.assistant_credited_to_owner
    );
    for p in &r.pairs {
        println!(
            "  pair {} <- {} (score {:.3})",
            p.gold, p.extracted, p.score
        );
    }
    println!("  unpaired gold: {:?}", r.unpaired_gold);
    println!("  unpaired extracted: {:?}", r.unpaired_extracted);
    println!("  unlocated: {:?}", r.unlocated);
    println!("  doubtful (for owner review): {:?}", r.doubtful);
}

#[test]
fn g2_exp2b_credits_no_assistant_only_item_to_the_owner() {
    let Some(Inputs {
        gold,
        cassette,
        turns,
    }) = inputs()
    else {
        return;
    };
    let r = score(&gold, &cassette, &turns);
    print_report(&r);
    assert_eq!(cassette.items.len(), 14, "exp2b cassette has 14 items");
    assert!(
        gold.items
            .iter()
            .any(|i| i.origin.as_deref() == Some("assistant_only")),
        "G2 marks assistant-only items"
    );
    assert_eq!(r.assistant_credited_to_owner, Some(0));
}

#[test]
fn g2_exp2b_recall_precision_and_pairs_match_owner_reviewed_dry_run() {
    let Some(Inputs {
        gold,
        cassette,
        turns,
    }) = inputs()
    else {
        return;
    };
    let r = score(&gold, &cassette, &turns);
    print_report(&r);

    let recall = EXPECTED_RECALL.expect("TODO(T6b): fill EXPECTED_RECALL from the dry run");
    let precision =
        EXPECTED_PRECISION.expect("TODO(T6b): fill EXPECTED_PRECISION from the dry run");
    let pairs = EXPECTED_PAIRS.expect("TODO(T6b): fill EXPECTED_PAIRS from the dry run");

    assert!((r.recall - recall).abs() < 1e-9, "recall {}", r.recall);
    assert!(
        (r.precision - precision).abs() < 1e-9,
        "precision {}",
        r.precision
    );
    let got: BTreeSet<(String, String)> = r
        .pairs
        .iter()
        .map(|p| (p.gold.clone(), p.extracted.clone()))
        .collect();
    let want: BTreeSet<(String, String)> = pairs
        .iter()
        .map(|(g, e)| (g.to_string(), e.to_string()))
        .collect();
    assert_eq!(got, want);
}

/// Fragments of a quote split at `...` / `…`, each normalised, empty ones
/// dropped (specs/T6 R4 ellipses).
fn fragments(quote: &str) -> Vec<String> {
    quote
        .replace('\u{2026}', "...")
        .split("...")
        .map(normalize)
        .filter(|f| !f.is_empty())
        .collect()
}

/// Every fragment appears in the turn (normalised) in order, as whole words.
/// Exact word match: golden quotes are verbatim, so no typo tolerance here.
fn located_in(quote: &str, turn_text: &str) -> bool {
    let frags = fragments(quote);
    if frags.is_empty() {
        return false;
    }
    let hay: Vec<String> = normalize(turn_text)
        .split(' ')
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect();
    let mut from = 0;
    for f in frags {
        let words: Vec<&str> = f.split(' ').collect();
        let found = (from..=hay.len().saturating_sub(words.len()))
            .find(|&i| i + words.len() <= hay.len() && hay[i..i + words.len()] == words[..]);
        match found {
            Some(i) => from = i + words.len(),
            None => return false,
        }
    }
    true
}

#[test]
fn g2_every_evidence_quote_is_in_its_turn_with_the_right_role() {
    let Some(Inputs { gold, turns, .. }) = inputs() else {
        return;
    };
    let mut problems = Vec::new();
    for item in &gold.items {
        assert!(!item.evidence.is_empty(), "{} has no evidence", item.id);
        let want_role = if item.origin.as_deref() == Some("assistant_only") {
            "ASSISTANT"
        } else {
            "USER"
        };
        for ev in &item.evidence {
            match turns.iter().find(|t| t.n == ev.turn) {
                None => problems.push(format!("{}: turn {} does not exist", item.id, ev.turn)),
                Some(t) => {
                    if t.role != want_role {
                        problems.push(format!(
                            "{}: turn {} is {}, want {}",
                            item.id, ev.turn, t.role, want_role
                        ));
                    }
                    if !located_in(&ev.quote, &t.text) {
                        problems.push(format!("{}: quote not found in turn {}", item.id, ev.turn));
                    }
                }
            }
        }
    }
    assert!(
        problems.is_empty(),
        "evidence problems:\n{}",
        problems.join("\n")
    );
}

// The local quote locator must itself be right. Synthetic data only.
#[test]
fn located_in_helper_self_check() {
    let turn =
        "If someone wants to train the models on these use cases, they should be able to do so.";
    assert!(located_in("train the models ... able to do so", turn));
    assert!(located_in("train the ... models on", turn));
    assert!(located_in("train the models \u{2026} able to do so", turn));
    assert!(!located_in("able to do so ... train the models", turn));
    assert!(!located_in("train the mode", turn));
    assert!(!located_in("...", turn));
}

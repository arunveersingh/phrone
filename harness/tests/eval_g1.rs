//! T6 R8 acceptance: replaying the Exp 2 cassette against golden set G1
//! (specs/T6/requirements.md R7, R8; decision 044 amendment; T6 review
//! findings 1, 3, 4).
//!
//! The transcript is private (Y10). Without `.private/eval-inputs/` these tests
//! print a visible SKIP line and return; they never pass silently on data.

use std::fs;
use std::path::PathBuf;

use phrone_harness::eval::{
    Cassette, GoldSet, Turn, Verdict, check, load_cassette, load_gold, normalize, parse_thresholds,
    parse_transcript, score, verify_input,
};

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

/// Loads G1, the exp2 cassette and the verified private transcript, or
/// returns `None` after printing a visible SKIP line.
fn inputs() -> Option<Inputs> {
    let root = repo_root();
    let input = root.join(".private/eval-inputs/session2-conversation.txt");
    if !input.exists() {
        println!("SKIP eval_g1: private inputs not present (Y10)");
        eprintln!("SKIP eval_g1: private inputs not present (Y10)");
        return None;
    }
    let gold_text = fs::read_to_string(root.join("evals/golden/G1.json"))
        .expect("evals/golden/G1.json must exist");
    let cassette_text = fs::read_to_string(root.join("evals/cassettes/exp2.json"))
        .expect("evals/cassettes/exp2.json must exist");
    let gold = load_gold(&gold_text).expect("G1 loads");
    let cassette = load_cassette(&cassette_text).expect("exp2 cassette loads");

    let bytes = fs::read(&input).expect("private input readable");
    verify_input(&gold, &bytes).expect("input SHA-256 matches G1");
    let text = String::from_utf8(bytes).expect("transcript is UTF-8");
    let turns = parse_transcript(&text);
    Some(Inputs {
        gold,
        cassette,
        turns,
    })
}

#[test]
fn g1_exp2_recall_and_precision_23_of_23() {
    let Some(Inputs {
        gold,
        cassette,
        turns,
    }) = inputs()
    else {
        return;
    };
    let r = score(&gold, &cassette, &turns);

    println!("G1 / exp2 report");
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

    assert_eq!(gold.items.len(), 23, "G1 has 23 decisions");
    assert_eq!(cassette.items.len(), 23, "exp2 cassette has 23 items");
    assert_eq!(r.pairs.len(), 23);
    assert!(r.doubtful.is_empty(), "doubtful: {:?}", r.doubtful);
    assert!(r.unlocated.is_empty(), "unlocated: {:?}", r.unlocated);
    assert!(
        r.unpaired_gold.is_empty(),
        "unpaired gold: {:?}",
        r.unpaired_gold
    );
    assert!(
        r.unpaired_extracted.is_empty(),
        "unpaired extracted: {:?}",
        r.unpaired_extracted
    );
    assert!((r.recall - 23.0 / 23.0).abs() < 1e-9, "recall {}", r.recall);
    assert!(
        (r.precision - 23.0 / 23.0).abs() < 1e-9,
        "precision {}",
        r.precision
    );
}

#[test]
fn g1_exp2_thresholds_check() {
    let Some(Inputs {
        gold,
        cassette,
        turns,
    }) = inputs()
    else {
        return;
    };
    let r = score(&gold, &cassette, &turns);
    let t_text = fs::read_to_string(repo_root().join("evals/thresholds.toml"))
        .expect("evals/thresholds.toml must exist");
    let t = parse_thresholds(&t_text).expect("thresholds parse");
    let v = check(&r, &t);
    assert!(matches!(
        v.get("decision_precision_min"),
        Some(Verdict::Pass)
    ));
    assert!(matches!(v.get("decision_recall_min"), Some(Verdict::Pass)));
    assert!(matches!(
        v.get("origin_accuracy_min"),
        Some(Verdict::NotMeasured)
    ));
    assert!(matches!(
        v.get("assistant_credited_to_owner_max"),
        Some(Verdict::NotMeasured)
    ));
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

/// Every fragment appears in `hay` (normalised) in order, as whole words.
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
fn g1_every_evidence_quote_is_in_its_user_turn() {
    let Some(Inputs { gold, turns, .. }) = inputs() else {
        return;
    };
    let mut problems = Vec::new();
    for item in &gold.items {
        assert!(!item.evidence.is_empty(), "{} has no evidence", item.id);
        for ev in &item.evidence {
            match turns.iter().find(|t| t.n == ev.turn) {
                None => problems.push(format!("{}: turn {} does not exist", item.id, ev.turn)),
                Some(t) => {
                    if t.role != "USER" {
                        problems.push(format!(
                            "{}: turn {} is {}, not USER",
                            item.id, ev.turn, t.role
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

// The local quote locator above must itself be right, or the check above
// proves nothing. Synthetic data only.
#[test]
fn located_in_helper_self_check() {
    let turn =
        "If someone wants to train the models on these use cases, they should be able to do so.";
    assert!(located_in("train the models ... able to do so", turn));
    assert!(located_in("train the models \u{2026} able to do so", turn));
    assert!(located_in("If someone wants", turn));
    assert!(!located_in("able to do so ... train the models", turn));
    assert!(!located_in("train the mode", turn));
    assert!(!located_in("train the models ... never", turn));
    assert!(!located_in("...", turn));
}

//! specs/T6c R8, R9 acceptance: golden set G3 (Exp Q1) and the mechanical
//! cassette converted from the same raw file.
//!
//! The transcript is private (Y10). Without `.private/eval-inputs/` these tests
//! print a visible SKIP line and return; they never pass silently on data.
//!
//! G3 is the owner-approved golden set (Y33, 2026-12-30); the approval commit
//! moved it from the draft to `evals/golden/G3.json` (design §5).

use std::fs;
use std::path::PathBuf;

use phrone_harness::eval::{
    Cassette, GoldSet, Turn, load_cassette, load_gold, none_cassette, normalize, parse_transcript,
    score, score_q, verify_input,
};

const G3_PATH: &str = "evals/golden/G3.json";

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

fn inputs() -> Option<Inputs> {
    let root = repo_root();
    let input = root.join(".private/eval-inputs/sessions-1-2.txt");
    if !input.exists() {
        println!("SKIP eval_g3: private inputs not present (Y10)");
        eprintln!("SKIP eval_g3: private inputs not present (Y10)");
        return None;
    }
    let gold =
        load_gold(&fs::read_to_string(root.join(G3_PATH)).expect("G3 exists")).expect("G3 loads");
    let cassette = load_cassette(
        &fs::read_to_string(root.join("evals/cassettes/expq1.json")).expect("cassette exists"),
    )
    .expect("expq1 cassette loads");
    let bytes = fs::read(&input).expect("private input readable");
    verify_input(&gold, &bytes).expect("input SHA-256 matches G3");
    let turns = parse_transcript(&String::from_utf8(bytes).expect("UTF-8"));
    Some(Inputs {
        gold,
        cassette,
        turns,
    })
}

fn turn_n(turns: &[Turn], id: &str) -> usize {
    turns
        .iter()
        .find(|t| t.id.as_deref() == Some(id))
        .unwrap_or_else(|| panic!("turn {id} exists"))
        .n
}

/// Exact, verbatim location (no typo tolerance: golden quotes are verbatim),
/// fragments at ellipses, in order, as whole words. Same as eval_g2.rs.
fn located_in(quote: &str, turn_text: &str) -> bool {
    let frags: Vec<String> = quote
        .replace('\u{2026}', "...")
        .split("...")
        .map(normalize)
        .filter(|f| !f.is_empty())
        .collect();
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
fn located_in_self_check() {
    let turn = "is grpc better or http+json in this case?";
    assert!(located_in("is grpc better or http+json", turn));
    assert!(located_in("is grpc \u{2026} in this case", turn));
    assert!(!located_in("in this case ... is grpc", turn));
    assert!(!located_in("is grpc bettor", turn));
    assert!(!located_in("...", turn));
}

/// R8: the counts of the raw file (Y17 point 4).
#[test]
fn g3_holds_everything_in_the_raw_file() {
    let Some(Inputs { gold, .. }) = inputs() else {
        return;
    };
    assert_eq!(gold.set, "G3");
    assert_eq!(gold.questions.len(), 93);
    assert_eq!(
        gold.questions
            .iter()
            .filter(|q| q.wordings.len() > 1)
            .count(),
        21
    );
    assert_eq!(
        gold.items.iter().filter(|i| i.kind == "decision").count(),
        55
    );
    assert_eq!(gold.items.iter().filter(|i| i.kind == "fact").count(), 3);
    assert_eq!(gold.not_same_as.len(), 10);
    assert_eq!(gold.part_of.len(), 30);
    let roots: std::collections::BTreeSet<&str> =
        gold.part_of.iter().map(|l| l.to.as_str()).collect();
    assert_eq!(roots.len(), 9, "9 part_of trees: {roots:?}");
    assert_eq!(gold.links.len(), 39);
}

/// R8: every quote verbatim in its turn; owner decisions cite USER turns,
/// facts the assistant's report.
#[test]
fn g3_every_quote_is_in_its_turn_with_the_right_role() {
    let Some(Inputs { gold, turns, .. }) = inputs() else {
        return;
    };
    let mut problems = Vec::new();
    let mut check = |who: &str, turn: usize, quote: &str, role: Option<&str>| match turns
        .iter()
        .find(|t| t.n == turn)
    {
        None => problems.push(format!("{who}: no turn {turn}")),
        Some(t) => {
            if let Some(r) = role
                && t.role != r
            {
                problems.push(format!("{who}: turn {turn} is {}, want {r}", t.role));
            }
            if !located_in(quote, &t.text) {
                problems.push(format!("{who}: {quote:?} not in turn {turn}"));
            }
        }
    };
    for i in &gold.items {
        assert_eq!(i.evidence.len(), 1, "{} has one evidence quote", i.id);
        let role = if i.kind == "fact" {
            "ASSISTANT"
        } else {
            "USER"
        };
        for e in &i.evidence {
            check(&i.id, e.turn, &e.quote, Some(role));
        }
    }
    for q in &gold.questions {
        for w in &q.wordings {
            check(&q.id, w.turn, &w.quote, None);
        }
    }
    assert!(
        problems.is_empty(),
        "evidence problems:\n{}",
        problems.join("\n")
    );
}

/// R9, pre-registered criterion 1: each pair of wordings is one question.
#[test]
fn g3_criterion_1_pairs_are_one_question() {
    let Some(Inputs { gold, turns, .. }) = inputs() else {
        return;
    };
    for (a, b, word) in [("S2-4", "S2-18", "grpc"), ("S2-56", "S2-66", "question")] {
        let (na, nb) = (turn_n(&turns, a), turn_n(&turns, b));
        let owners: Vec<&str> = gold
            .questions
            .iter()
            .filter(|q| {
                let has = |n: usize| {
                    q.wordings
                        .iter()
                        .any(|w| w.turn == n && normalize(&w.quote).contains(word))
                };
                has(na) && has(nb)
            })
            .map(|q| q.id.as_str())
            .collect();
        assert_eq!(
            owners.len(),
            1,
            "{a} and {b}: one question owns both, got {owners:?}"
        );
    }
}

/// R9: the mechanical cassette agrees with G3 (a check of scorer and
/// converter, not a quality claim: G3 was made from that output).
#[test]
fn g3_mechanical_cassette_scores_one() {
    let Some(Inputs {
        gold,
        cassette,
        turns,
    }) = inputs()
    else {
        return;
    };
    let r = score(&gold, &cassette, &turns);
    let q = score_q(&gold, &cassette, &turns);
    println!(
        "items: recall {:.3} precision {:.3}; doubtful {:?}",
        r.recall, r.precision, r.doubtful
    );
    println!(
        "questions: recall {:?} precision {:?}; merges correct {} wrong {:?} doubtful {:?}",
        q.question_recall,
        q.question_precision,
        q.merges.correct.len(),
        q.merges
            .wrong
            .iter()
            .map(|w| (&w.question, &w.owners))
            .collect::<Vec<_>>(),
        q.merges.doubtful
    );
    println!(
        "assumes: {} correct, wrong {:?}, unscored {:?}; part_of: {} correct, wrong {:?}, unscored {:?}",
        q.assumes.correct.len(),
        q.assumes.wrong,
        q.assumes.unscored,
        q.part_of.correct.len(),
        q.part_of.wrong,
        q.part_of.unscored
    );
    assert_eq!(q.merge_precision, Some(1.0));
    assert_eq!(q.assumes_precision, Some(1.0));
    assert_eq!(q.part_of_precision, Some(1.0));
    // Review M1: the counts behind the precisions, so nothing slips into
    // `unscored` or `doubtful` unseen.
    assert_eq!((r.recall, r.precision), (1.0, 1.0));
    assert!(
        r.doubtful.is_empty() && r.unlocated.is_empty(),
        "{:?}",
        r.doubtful
    );
    assert_eq!(
        (q.question_recall, q.question_precision),
        (Some(1.0), Some(1.0))
    );
    assert_eq!(q.merges.correct.len(), 21);
    assert!(q.merges.wrong.is_empty() && q.merges.doubtful.is_empty());
    assert_eq!(q.assumes.correct.len(), 39);
    assert!(q.assumes.unscored.is_empty());
    assert_eq!(q.part_of.correct.len(), 30);
    assert!(q.part_of.unscored.is_empty());
}

/// R9: mode none (E1a R19) on the G3 transcript, scored; the result is
/// recorded in design.md, not asserted.
#[test]
fn g3_mode_none_is_scored() {
    let Some(Inputs { gold, turns, .. }) = inputs() else {
        return;
    };
    let c = load_cassette(&none_cassette("G3", &turns)).expect("none cassette loads");
    let r = score(&gold, &c, &turns);
    println!(
        "mode none on G3: {} items, recall {:.3}, precision {:.3}, pairs {}, doubtful {}",
        c.items.len(),
        r.recall,
        r.precision,
        r.pairs.len(),
        r.doubtful.len()
    );
}

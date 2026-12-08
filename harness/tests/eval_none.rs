//! specs/E1a R19–R21 (harness §5; decision 061 §3): mode none's output on
//! the G1 and G2 transcripts as T6 cassettes, scored in CI, and rebuilt
//! from the private inputs by the owner.
//!
//! Written by the test author from the spec only.
//!
//! Assumed (design §1 names the module, not the function):
//! `phrone_harness::eval::none_cassette(set: &str, transcript: &[Turn]) ->
//! String`, the cassette file's exact text (R21 compares bytes): the
//! transcript's turns become `extract::Turn` (owner turns
//! `human_observed`), the rules run, and the owner-approved candidates
//! become the cassette's items.
//!
//! The transcripts are private (Y10). Without `.private/eval-inputs/` the
//! R21 test prints a visible SKIP line and returns, as T6's tests do.

use std::fs;
use std::path::PathBuf;

use phrone_harness::eval::{
    Cassette, Turn, load_cassette, load_gold, none_cassette, parse_thresholds, parse_transcript,
    score, verify_input,
};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("harness has a parent dir")
        .to_path_buf()
}

/// `(set, private input file)`, as in `eval_g1.rs` and `eval_g2.rs`.
const SETS: [(&str, &str); 2] = [
    ("G1", "session2-conversation.txt"),
    ("G2", "session1-conversation.txt"),
];

fn cassette_path(set: &str) -> PathBuf {
    repo_root().join(format!("evals/cassettes/none-{set}.json"))
}

fn private_input(file: &str) -> PathBuf {
    repo_root().join(".private/eval-inputs").join(file)
}

/// The verified private transcript of `set`, if present.
fn private_turns(set: &str, file: &str) -> Option<Vec<Turn>> {
    let p = private_input(file);
    if !p.exists() {
        return None;
    }
    let gold_text = fs::read_to_string(repo_root().join(format!("evals/golden/{set}.json")))
        .expect("golden set");
    let gold = load_gold(&gold_text).expect("gold loads");
    let bytes = fs::read(&p).expect("private input readable");
    verify_input(&gold, &bytes).expect("input SHA-256 matches the golden set");
    Some(parse_transcript(
        &String::from_utf8(bytes).expect("transcript is UTF-8"),
    ))
}

/// R19: every cassette item is owner-approved, and its quotes are the
/// item's statement and the reply.
fn assert_r19_shape(c: &Cassette, what: &str) {
    for it in &c.items {
        assert_eq!(
            it.origin.as_deref(),
            Some("owner_approved_proposal"),
            "{what}: item {} (R19: only owner-approved items)",
            it.id
        );
        assert_eq!(it.quotes.len(), 2, "{what}: item {} quotes", it.id);
        assert!(
            it.quotes.contains(&it.statement),
            "{what}: item {}: the statement is a quote",
            it.id
        );
    }
    let mut ids: Vec<&str> = c.items.iter().map(|i| i.id.as_str()).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), c.items.len(), "{what}: item ids are unique");
}

// ---------------------------------------------------------------- R19

/// R19 on a synthetic transcript (no private text): only the approved
/// proposal becomes an item; its quotes are its statement and the reply;
/// the output is T6's format and the same on every run (R2).
#[test]
fn r19_cassette_from_a_synthetic_transcript() {
    let text = "\
### USER
What store should we use?
### ASSISTANT
I recommend using SQLite for the store.
### USER
yes
### ASSISTANT
I suggest adding a cache in front of it.
### USER
no
### ASSISTANT
Shall I run the migration now?
### USER
run it
";
    let turns = parse_transcript(text);
    assert_eq!(turns.len(), 7, "synthetic transcript parses");
    let out = none_cassette("SYN", &turns);
    assert_eq!(out, none_cassette("SYN", &turns), "deterministic");
    let c = load_cassette(&out).unwrap_or_else(|e| panic!("T6 format: {e}\n{out}"));
    assert_eq!(c.set, "SYN");
    assert!(
        c.extractor.contains("rules-v1"),
        "extractor names the rules: {:?}",
        c.extractor
    );
    assert_eq!(c.items.len(), 1, "{out}");
    let it = &c.items[0];
    assert_eq!(
        it.statement.trim().trim_end_matches('.'),
        "using SQLite for the store"
    );
    assert!(
        it.quotes.iter().any(|q| q == "yes"),
        "the reply is a quote: {:?}",
        it.quotes
    );
    assert_r19_shape(&c, "SYN");
}

/// R19: an uncertain approval (decision 024: the owner sees it at review)
/// is owner-approved and goes into the cassette; an unanswered proposal
/// does not.
#[test]
fn r19_uncertain_in_unanswered_out() {
    let text = "\
### ASSISTANT
I recommend keeping the daemon single-threaded.
### USER
wothout
### ASSISTANT
I propose a weekly backup.
";
    let c = load_cassette(&none_cassette("SYN2", &parse_transcript(text))).expect("loads");
    assert_eq!(c.items.len(), 1);
    assert!(c.items[0].quotes.iter().any(|q| q == "wothout"));
    assert_r19_shape(&c, "SYN2");
}

// ---------------------------------------------------------------- R19, R20

/// R19, R20: the committed cassettes exist, have R19's shape, and pass
/// mode none's bars (decision 061 §3) read from `evals/thresholds.toml`:
/// no assistant-only item credited to the owner, and precision at the bar
/// whenever a cassette has an item. An empty cassette passes and says so.
/// Recall and origin accuracy are printed, not gated.
#[test]
fn r20_committed_cassettes_pass_mode_none_bars() {
    let t_text = fs::read_to_string(repo_root().join("evals/thresholds.toml"))
        .expect("evals/thresholds.toml");
    let t = parse_thresholds(&t_text).expect("thresholds parse");
    let precision_min = *t.0.get("decision_precision_min").expect("precision bar");
    let credited_max =
        *t.0.get("assistant_credited_to_owner_max")
            .expect("credited bar");
    for (set, file) in SETS {
        let p = cassette_path(set);
        let text = fs::read_to_string(&p)
            .unwrap_or_else(|e| panic!("{} must be committed (R19): {e}", p.display()));
        let c = load_cassette(&text).unwrap_or_else(|e| panic!("{set}: {e}"));
        assert_eq!(c.set, set);
        assert_r19_shape(&c, set);
        if c.items.is_empty() {
            println!("{set}: mode none: 0 candidates");
            eprintln!("{set}: mode none: 0 candidates");
            continue;
        }
        let gold = load_gold(
            &fs::read_to_string(repo_root().join(format!("evals/golden/{set}.json")))
                .expect("golden set"),
        )
        .expect("gold loads");
        // Without the private transcript no quote can be located (spec
        // question in the test author's report): score on what is there.
        let turns = private_turns(set, file).unwrap_or_default();
        let r = score(&gold, &c, &turns);
        println!(
            "{set}: mode none: {} candidates, precision {:.4}, recall {:.4} (not gated), origin accuracy {:?} (not gated), credited {:?}",
            c.items.len(),
            r.precision,
            r.recall,
            r.origin_accuracy,
            r.assistant_credited_to_owner
        );
        if let Some(n) = r.assistant_credited_to_owner {
            assert!(
                n as f64 <= credited_max,
                "{set}: {n} assistant-only items credited to the owner"
            );
        }
        assert!(
            r.precision >= precision_min,
            "{set}: precision {:.4} < {precision_min}",
            r.precision
        );
    }
}

// ---------------------------------------------------------------- R21

/// R21 (owner-run): with the private inputs, rebuilding both cassettes
/// gives the committed files byte for byte; without them, SKIP.
#[test]
fn r21_cassettes_are_fresh() {
    if SETS.iter().any(|(_, f)| !private_input(f).exists()) {
        println!("SKIP eval_none r21: private inputs not present (Y10)");
        eprintln!("SKIP eval_none r21: private inputs not present (Y10)");
        return;
    }
    for (set, file) in SETS {
        let turns = private_turns(set, file).expect("present");
        let rebuilt = none_cassette(set, &turns);
        let committed = fs::read_to_string(cassette_path(set))
            .unwrap_or_else(|e| panic!("none-{set}.json must be committed: {e}"));
        assert!(
            rebuilt == committed,
            "{set}: the committed cassette is stale; rebuild it from the private input"
        );
    }
}

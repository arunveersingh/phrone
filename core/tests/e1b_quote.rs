//! specs/E1b Terms ("Located"), design "Modules" (`core/src/quote.rs`):
//! T6's quote matcher moves from `harness/src/eval.rs` to `phrone-core`
//! unchanged, so the daemon and the evals use one copy. These tests repeat
//! T6 R "Locating quotes" (ellipses as gaps, in order, whole words) and
//! T6b R1 (word tolerance by length, words of 3 letters or fewer exact)
//! against `phrone_core::quote`.
//!
//! Written by the test author from the spec only, before the
//! implementation.
//!
//! API used (design): `phrone_core::quote::located(quote: &str,
//! turn_text: &str) -> bool` and `phrone_core::quote::normalize(&str) ->
//! String`. A quote with no words (empty, punctuation only, only an
//! ellipsis) is located nowhere (T6: an empty fragment list never matches).

use phrone_core::quote::{located, normalize};

// ---------------------------------------------------------------- normalize

/// specs/E1b Terms (T6 normalisation, unchanged): lower case.
#[test]
fn e1b_normalize_lowercases() {
    assert_eq!(normalize("HeLLo WORLD"), "hello world");
}

/// specs/E1b Terms (T6 normalisation): every non-alphanumeric character
/// becomes a space.
#[test]
fn e1b_normalize_punctuation_becomes_space() {
    assert_eq!(normalize("a,b.c!d"), "a b c d");
    assert_eq!(normalize("don't"), "don t");
    assert_eq!(normalize("S1-3"), "s1 3");
}

/// specs/E1b Terms (T6 normalisation): whitespace collapsed and trimmed.
#[test]
fn e1b_normalize_collapses_whitespace() {
    assert_eq!(normalize("  Hello,   World!\t\nFoo  "), "hello world foo");
    assert_eq!(normalize("a -- b"), "a b");
    assert_eq!(normalize(""), "");
    assert_eq!(normalize("?!."), "");
}

/// specs/E1b Terms (T6 normalisation): digits are kept.
#[test]
fn e1b_normalize_keeps_digits() {
    assert_eq!(normalize("Rule 42: OK"), "rule 42 ok");
}

// ---------------------------------------------------------------- located, exact

/// specs/E1b Terms (T6 "Locating quotes"): a quote is located when it
/// appears in the turn after normalisation (case, punctuation).
#[test]
fn e1b_located_after_normalisation() {
    let turn = "The quick, brown fox jumps over the lazy dog.";
    assert!(located("the quick brown fox", turn));
    assert!(located("QUICK BROWN, FOX!", turn));
    assert!(located("lazy dog", turn));
}

/// specs/E1b Terms (T6): whole words only; a quote is a run of consecutive
/// words, not words spread over the turn.
#[test]
fn e1b_located_whole_words_and_consecutive() {
    let turn = "The quick brown fox jumps.";
    assert!(!located("row", turn), "part of a word");
    assert!(!located("quick bro", turn), "a cut word (3 letters, exact)");
    assert!(
        !located("quick fox", turn),
        "two words that are not adjacent"
    );
    assert!(!located("quick brown cat", turn), "a word the turn lacks");
}

/// specs/E1b Terms (T6): a quote with no words is located nowhere.
#[test]
fn e1b_located_empty_quote_never() {
    let turn = "Anything at all here.";
    assert!(!located("", turn));
    assert!(!located("   ", turn));
    assert!(!located("?!", turn));
    assert!(!located("...", turn));
    assert!(!located("\u{2026}", turn));
}

// ---------------------------------------------------------------- ellipses

/// specs/E1b Terms (T6 "Ellipses"): `...` marks a gap; every fragment must
/// appear, in order.
#[test]
fn e1b_located_ellipsis_gap_in_order() {
    let turn = "We train the models only where we are able to do so legally.";
    assert!(located("train the models ... able to do so", turn));
    assert!(located("train the models...able to do so", turn));
    assert!(located("train the models \u{2026} able to do so", turn));
    assert!(located("train the models\u{2026}able to do so", turn));
}

/// specs/E1b Terms (T6): fragments out of order, or one missing, are not
/// located.
#[test]
fn e1b_located_ellipsis_out_of_order_or_missing() {
    let turn = "We train the models only where we are able to do so legally.";
    assert!(!located("able to do so ... train the models", turn));
    assert!(!located("train the models ... never allowed", turn));
    assert!(!located("able to do so \u{2026} train the models", turn));
}

/// specs/E1b Terms (T6): a fragment never spans the gap: each fragment is
/// matched as its own run of words.
#[test]
fn e1b_located_fragments_adjacent_is_fine() {
    let turn = "quick fox";
    assert!(located("quick ... fox", turn));
}

// ---------------------------------------------------------------- T6b R1 tolerance

/// specs/E1b Terms (T6b R1): a word of 8 or more letters matches within 2
/// edits, not 3.
#[test]
fn e1b_located_eight_plus_letters_two_edits() {
    let turn = "we decided everything happens locally";
    assert!(located("decided evxrythxng happens", turn));
    assert!(!located("decided evxrxthxng happens", turn));
    let turn = "it happened locally";
    assert!(located("it happxnxd locally", turn));
    assert!(!located("it hxppxnxd locally", turn));
    let turn = "I think eberythign must be doable from the UI";
    assert!(located("everythign must be doable", turn));
}

/// specs/E1b Terms (T6b R1): a word of 4–7 letters matches within 1 edit,
/// not 2.
#[test]
fn e1b_located_four_to_seven_letters_one_edit() {
    let turn = "we train the models daily";
    assert!(located("train the modeks daily", turn));
    assert!(!located("train the mudeks daily", turn));
    let turn = "the core runs here";
    assert!(located("the cure runs here", turn));
    assert!(!located("the cuxe runs here", turn));
    let turn = "ship the release today";
    assert!(located("ship the relxase today", turn));
    assert!(!located("ship the rxlxase today", turn));
}

/// specs/E1b Terms (T6b R1): a word of 3 letters or fewer must be equal,
/// also against a longer word (the shorter word sets the allowance).
#[test]
fn e1b_located_short_words_exact() {
    let turn = "we train the models daily";
    assert!(!located("train thx models daily", turn));
    assert!(!located("wx train the models", turn));
    assert!(located("we train the models", turn));
    let turn = "you cant stop it";
    assert!(!located("you can stop it", turn), "can vs cant");
    let turn = "the cat sat";
    assert!(!located("the car sat", turn));
}

/// specs/E1b Terms (T6b R1): typo tolerance keeps the fragment order.
#[test]
fn e1b_located_typos_keep_fragment_order() {
    let turn = "I think eberythign must be doable from the UI";
    assert!(located("eberythign must ... from the UI", turn));
    assert!(located("everythign must \u{2026} from the UI", turn));
    assert!(!located("from the UI ... everythign must", turn));
}

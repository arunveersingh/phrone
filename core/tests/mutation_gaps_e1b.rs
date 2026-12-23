//! specs/E1b: behaviours a mutation run found unpinned by `e1b_model.rs`
//! and `e1b_quote.rs`. Written from the spec (R9, R14; Terms "Located",
//! T6 / T6b via decision 044 amendment 2) and the doc comments of
//! `phrone_core::quote`; each test names the mutant(s) it kills.

use phrone_core::extract::Turn;
use phrone_core::model::{WINDOW_CHARS, parse_answer, windows};
use phrone_core::quote::{fragments, in_order, located, normalize, quote_hay, word_count};
use phrone_core::turnlog::{Role, Standing};

fn turn(n: usize, role: Role, text: String) -> Turn {
    Turn {
        turn_id: format!("t{n}"),
        role,
        standing: match role {
            Role::Owner => Standing::HumanObserved,
            Role::Agent => Standing::Agent,
        },
        text,
        recorded_at: format!("2026-12-07T10:00:{:02}.000Z", n % 60),
    }
}

// ---------------------------------------------------------------- R14 windows

/// specs/E1b R14: a window holds whole turns "up to 24,000 characters", so
/// turns totalling exactly 24,000 stay one window, and one more character
/// opens a second. Kills `core/src/model.rs:84` `>` -> `>=`.
#[test]
fn e1b_r14_window_of_exactly_window_chars_is_one_window() {
    assert_eq!(WINDOW_CHARS, 24_000);
    let full: Vec<Turn> = (1..=3)
        .map(|n| {
            let role = if n % 2 == 1 { Role::Agent } else { Role::Owner };
            turn(n, role, "a".repeat(8_000))
        })
        .collect();
    assert_eq!(windows(&full).len(), 1, "3 x 8,000 = 24,000 is one window");

    let mut over = full.clone();
    over.push(turn(4, Role::Owner, "b".to_string()));
    assert_eq!(windows(&over).len(), 2, "24,001 characters is two windows");
}

// ---------------------------------------------------------------- R14 parse

/// specs/E1b R14: an answer whose last `}` comes before its first `{` holds
/// no JSON object: an error, never a panic. Kills `core/src/model.rs:126`
/// `<` -> `==` (the slice `[a..=b]` with `b + 1 < a` panics). The `<` ->
/// `<=` mutant is equivalent: the first `{` and the last `}` can never be
/// the same byte.
#[test]
fn e1b_r14_close_before_open_is_no_object() {
    for text in ["}x{", "} {", "}}{{", "}\n```\n{", "}"] {
        assert!(parse_answer(text).is_err(), "{text:?} must be an error");
    }
    assert!(parse_answer("}{").is_err());
}

// ---------------------------------------------------------------- quotes: levenshtein

/// Decision 044 amendment 2 (T6b): a quote word one letter LONGER than the
/// turn's word (shorter word 4-7 letters) is within 1 edit, so it matches.
/// Kills `core/src/quote.rs:57:41` `+` -> `*` (`prev[j + 1]` -> `prev[j]`:
/// a deletion from the quote word is no longer possible).
#[test]
fn t6b_quote_word_with_one_extra_letter_matches() {
    assert!(located("use the storex now", "We use the store now."));
    assert!(located("use the stores now", "We use the store now."));
    // The turn's word longer by one is an insertion; it matches too.
    assert!(located("use the store now", "We use the storex now."));
}

/// Decision 044 amendment 2 (T6b): a quote word two letters longer than a
/// 4-7 letter turn word is 2 edits away: no match. Kills
/// `core/src/quote.rs:57:46` `+` -> `*` (a deletion would cost nothing).
#[test]
fn t6b_quote_word_with_two_extra_letters_does_not_match() {
    assert!(!located("use the storexx now", "We use the store now."));
    assert!(!located("use the stxorxe now", "We use the store now."));
    // 8 or more letters allow 2 edits, not 3.
    assert!(located("decisionsxx made", "decisions made"));
    assert!(!located("decisionsxxx made", "decisions made"));
}

// ---------------------------------------------------------------- quotes: in order

/// specs/E1b Terms "Located" (T6: every fragment, in order): a fragment is
/// looked for only after the end of the previous fragment's match, so a
/// second fragment that occurs only inside the first's match is not
/// located. Kills `core/src/quote.rs:86:41` `+` -> `*`.
#[test]
fn t6_fragments_match_after_the_previous_fragment_ends() {
    assert!(!located("one two ... two", "one two three"));
    assert!(!located("alpha beta gamma ... gamma", "alpha beta gamma"));
    assert!(!in_order(
        &normalize("red green blue"),
        &["green blue".to_string(), "blue".to_string()]
    ));
    // Each found after the previous one's end: located.
    assert!(located("one two ... two", "one two three two"));
    assert!(located("alpha ... gamma", "alpha beta gamma"));
}

// ---------------------------------------------------------------- quotes: helpers

/// `quote::word_count` doc: "Number of words across a quote's fragments".
/// Kills `core/src/quote.rs:95` `word_count` -> 0 and -> 1.
#[test]
fn t6_word_count_counts_words_across_fragments() {
    assert_eq!(word_count(&fragments("use SQLite ... for the store")), 5);
    assert_eq!(word_count(&fragments("one")), 1);
    assert_eq!(word_count(&["a b".to_string(), "c".to_string()]), 3);
    assert_eq!(word_count(&[]), 0);
}

/// `quote::quote_hay` doc: "fragments joined across gaps" with " | " (see
/// `in_order`). Kills `core/src/quote.rs:100` `quote_hay` ->
/// `String::new()` and -> `"xyzzy"`.
#[test]
fn t6_quote_hay_joins_fragments_with_a_gap_mark() {
    assert_eq!(
        quote_hay(&fragments("use SQLite ... for the store")),
        "use sqlite | for the store"
    );
    assert_eq!(quote_hay(&["one".to_string()]), "one");
    // The gap mark never matches a word, so a fragment cannot span it.
    let hay = quote_hay(&fragments("alpha beta ... gamma"));
    assert!(in_order(&hay, &["beta".to_string(), "gamma".to_string()]));
    assert!(!in_order(&hay, &["beta gamma".to_string()]));
}

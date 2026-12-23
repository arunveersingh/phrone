//! Quote matching (specs/T6 "Locating quotes", T6b R1; decision 044 with
//! amendments). Moved here unchanged from `harness/src/eval.rs` by
//! specs/E1b (Terms, "Located") so the daemon's checks of model output and
//! the evals use one copy. Pure: no I/O.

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
pub fn fragments(q: &str) -> Vec<String> {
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
pub fn in_order(hay: &str, frags: &[String]) -> bool {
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
pub fn word_count(frags: &[String]) -> usize {
    frags.iter().map(|f| f.split(' ').count()).sum()
}

/// Text of a quote for containment checks: fragments joined across gaps.
pub fn quote_hay(frags: &[String]) -> String {
    frags.join(" | ")
}

/// specs/E1b Terms: whether `quote` is located in `turn_text` (T6: every
/// fragment, in order, as a run of matching whole words). A quote with no
/// words is located nowhere.
pub fn located(quote: &str, turn_text: &str) -> bool {
    in_order(&normalize(turn_text), &fragments(quote))
}

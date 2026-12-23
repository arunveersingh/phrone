//! specs/E1a R1–R10, R17 (core): the rule-based extractor in mode none,
//! `phrone_core::extract::rules`, a pure function over one session's turns
//! (design §1, §2), and the provider interface (`phrone_core::provider`).
//!
//! Written by the test author from the spec only (requirements, design,
//! decisions 060, 061), before the implementation.
//!
//! Assumed signatures (the spec leaves them open; each is used in ONE place
//! below so the implementer can adjust):
//! - `rules(turns: &[Turn], now: &str) -> Extracted`, `now` an RFC 3339 UTC
//!   timestamp like the store's header times (`run_at`);
//! - `Turn { turn_id: String, role: Role, standing: Standing, text: String,
//!   recorded_at: String }` with `turnlog::{Role, Standing}` (`S::push`);
//! - `Candidate { origin, content: Value, proposal_turn: String, item }`,
//!   `origin` printable with `to_string()` as `owner_approved_proposal` /
//!   `assistant_only` (`origin`);
//! - `Extracted { candidates: Vec<Candidate>, proposals, waiting }`, the
//!   counts integers.
//!
//! Where a sentence item keeps or drops its end mark (`.`) is not fixed by
//! R4 ("a sentence ends at `.`"), so sentence statements and R7 sentences
//! are compared without a trailing `.`, `?` or `!` (`bare`).

use phrone_core::extract::{Candidate, Extracted, Turn, rules};
use phrone_core::turnlog::{Role, Standing};
use serde_json::{Value, json};

const OAP: &str = "owner_approved_proposal";
const AO: &str = "assistant_only";
const MIN: u64 = 60_000;

/// `2026-12-07T10:00:00.000Z` plus `ms` milliseconds, RFC 3339 with
/// milliseconds and `Z` (the store's header format).
fn ts(ms: u64) -> String {
    let total_s = ms / 1000;
    let milli = ms % 1000;
    let h = 10 + total_s / 3600;
    let m = (total_s / 60) % 60;
    let s = total_s % 60;
    format!("2026-12-07T{h:02}:{m:02}:{s:02}.{milli:03}Z")
}

/// The one call of `rules` (assumed `now` type: `&str`, RFC 3339).
fn run_at(turns: &[Turn], now_ms: u64) -> Extracted {
    let now = ts(now_ms);
    rules(turns, &now)
}

/// A session under construction: turn ids `t1`, `t2`, ..., one second
/// apart unless `at` moves the clock.
struct S {
    turns: Vec<Turn>,
    clock: u64,
}

impl S {
    fn new() -> S {
        S {
            turns: Vec::new(),
            clock: 0,
        }
    }
    /// The one place a `Turn` is built (assumed fields).
    fn push(mut self, role: Role, standing: Standing, text: &str) -> S {
        let n = self.turns.len() + 1;
        self.turns.push(Turn {
            turn_id: format!("t{n}"),
            role,
            standing,
            text: text.to_string(),
            recorded_at: ts(self.clock),
        });
        self.clock += 1000;
        self
    }
    fn agent(self, text: &str) -> S {
        self.push(Role::Agent, Standing::Agent, text)
    }
    fn owner(self, text: &str) -> S {
        self.push(Role::Owner, Standing::HumanObserved, text)
    }
    fn owner_as(self, standing: Standing, text: &str) -> S {
        self.push(Role::Owner, standing, text)
    }
    /// The next turn is recorded at `ms`.
    fn at(mut self, ms: u64) -> S {
        self.clock = ms;
        self
    }
    /// The time of the last turn.
    fn last_ms(&self) -> u64 {
        self.clock.saturating_sub(1000)
    }
    /// Extraction one second after the last turn (the session is live).
    fn run(&self) -> Extracted {
        run_at(&self.turns, self.last_ms() + 1000)
    }
    fn run_at(&self, now_ms: u64) -> Extracted {
        run_at(&self.turns, now_ms)
    }
}

fn origin(c: &Candidate) -> String {
    c.origin.to_string()
}

fn statement(c: &Candidate) -> String {
    c.content["statement"]
        .as_str()
        .unwrap_or_else(|| panic!("no statement in {}", c.content))
        .to_string()
}

/// Without surrounding spaces and a trailing end mark.
fn bare(s: &str) -> String {
    s.trim()
        .trim_end_matches(['.', '!', '?'])
        .trim_end()
        .to_string()
}

fn certainty(c: &Candidate) -> Value {
    c.content["approval"]["certainty"].clone()
}

fn observed(c: &Candidate) -> Value {
    c.content["approval"]["observed"].clone()
}

fn quote(c: &Candidate) -> Value {
    c.content["approval"]["quote"].clone()
}

fn added(c: &Candidate) -> Vec<String> {
    c.content["approval"]["added_after_approval"]
        .as_array()
        .unwrap_or_else(|| panic!("added_after_approval is not an array: {}", c.content))
        .iter()
        .map(|v| v.as_str().expect("added sentence is a string").to_string())
        .collect()
}

fn with_origin<'a>(x: &'a Extracted, o: &str) -> Vec<&'a Candidate> {
    x.candidates.iter().filter(|c| origin(c) == o).collect()
}

fn describe(x: &Extracted) -> String {
    x.candidates
        .iter()
        .map(|c| format!("{} {} {}", origin(c), c.proposal_turn, c.content))
        .collect::<Vec<_>>()
        .join("\n")
}

/// One proposal ("I recommend using SQLite for the store.") and the reply.
fn reply_to_proposal(reply: &str) -> Extracted {
    S::new()
        .owner("What should we use for the store?")
        .agent("I recommend using SQLite for the store.")
        .owner(reply)
        .run()
}

/// Exactly one candidate, approved by the owner, `certainty`.
fn assert_one_approved<'a>(x: &'a Extracted, want_certainty: &str, what: &str) -> &'a Candidate {
    assert_eq!(x.candidates.len(), 1, "{what}: {}", describe(x));
    let c = &x.candidates[0];
    assert_eq!(origin(c), OAP, "{what}: {}", describe(x));
    assert_eq!(certainty(c), json!(want_certainty), "{what}: {}", c.content);
    c
}

/// Every candidate assistant-only, with R10's nulls.
fn assert_all_assistant_only(x: &Extracted, what: &str) {
    assert!(!x.candidates.is_empty(), "{what}: no candidate at all");
    for c in &x.candidates {
        assert_eq!(origin(c), AO, "{what}: {}", describe(x));
        assert_assistant_only_nulls(c, what);
    }
}

/// R10: an assistant-only item has null quote, certainty and observed, `[]`.
fn assert_assistant_only_nulls(c: &Candidate, what: &str) {
    let a = &c.content["approval"];
    assert_eq!(a["quote"], Value::Null, "{what}: {}", c.content);
    assert_eq!(a["certainty"], Value::Null, "{what}: {}", c.content);
    assert_eq!(a["observed"], Value::Null, "{what}: {}", c.content);
    assert_eq!(
        a["added_after_approval"],
        json!([]),
        "{what}: {}",
        c.content
    );
    assert_eq!(c.content["source"]["reply_turn"], Value::Null, "{what}");
}

// ---------------------------------------------------------------- R3

/// R3: each marker, in any case, makes an agent turn a proposal.
#[test]
fn r3_each_marker_makes_a_proposal_case_insensitive() {
    let texts = [
        "I recommend using SQLite for the store.",
        "I propose using SQLite for the store.",
        "I suggest using SQLite for the store.",
        "Using SQLite for the store (Recommended).",
        "Recommendation: using SQLite for the store.",
        "i RECOMMEND using SQLite for the store.",
        "I Propose using SQLite for the store.",
        "i suggest using SQLite for the store.",
        "Using SQLite for the store (recommended).",
        "RECOMMENDATION: using SQLite for the store.",
    ];
    for t in texts {
        let x = S::new().agent(t).owner("yes").run();
        assert_eq!(x.proposals, 1, "{t:?}");
        let c = assert_one_approved(&x, "clear", t);
        assert!(
            bare(&statement(c))
                .to_lowercase()
                .contains("using sqlite for the store"),
            "{t:?}: statement {:?}",
            statement(c)
        );
        assert_eq!(c.proposal_turn, "t1");
    }
}

/// R3, decision 061 §4: requests for permission to act are not markers,
/// even when the owner's reply is an approval word.
#[test]
fn r3_permission_requests_are_not_markers() {
    let texts = [
        "Shall I run the migration now?",
        "May I run it?",
        "Want me to run the migration?",
        "Should I run the migration?",
        "Do you want me to run the migration?",
        "I can run the migration if you like.",
        "We recommend nothing here; the user recommended it.",
    ];
    for t in texts {
        for reply in ["run it", "yes", "go ahead"] {
            let x = S::new().agent(t).owner(reply).run();
            assert_eq!(x.proposals, 0, "{t:?} / {reply:?}: {}", describe(&x));
            assert!(x.candidates.is_empty(), "{t:?}: {}", describe(&x));
            assert_eq!(x.waiting, 0, "{t:?}");
        }
    }
}

/// R3: only an agent turn can be a proposal; an owner turn with a marker
/// is not one.
#[test]
fn r3_owner_turn_with_marker_is_not_a_proposal() {
    let x = S::new()
        .owner("I recommend we use SQLite for the store.")
        .agent("Noted, thanks for letting me know.")
        .owner("yes")
        .run();
    assert_eq!(x.proposals, 0, "{}", describe(&x));
    assert!(x.candidates.is_empty(), "{}", describe(&x));
}

/// R3: a session without any proposal gives nothing.
#[test]
fn r3_no_proposal_no_candidate() {
    let x = S::new()
        .owner("hello")
        .agent("Hi. How can I help?")
        .owner("yes")
        .run();
    assert_eq!(x.proposals, 0);
    assert_eq!(x.waiting, 0);
    assert!(x.candidates.is_empty());
    let empty = S::new().run_at(0);
    assert_eq!(empty.proposals, 0);
    assert!(empty.candidates.is_empty());
}

// ---------------------------------------------------------------- R4

/// R4: the items are the list lines holding a marker, in list order, with
/// their index; other lines are not items.
#[test]
fn r4_list_lines_with_markers_are_the_items() {
    let x = S::new()
        .agent(
            "Here is the plan.\n\
             - I recommend using SQLite\n\
             - plain step without a marker\n\
             - I suggest WAL mode\n\
             Some closing text.",
        )
        .owner("yes")
        .run();
    assert_eq!(x.proposals, 1);
    let st: Vec<String> = x.candidates.iter().map(statement).collect();
    assert_eq!(st, vec!["using SQLite", "WAL mode"], "{}", describe(&x));
    let items: Vec<u64> = x
        .candidates
        .iter()
        .map(|c| u64::try_from(c.item).expect("item index"))
        .collect();
    assert_eq!(items, vec![0, 1]);
    for c in &x.candidates {
        assert_eq!(origin(c), OAP);
        assert_eq!(c.proposal_turn, "t1");
        assert_eq!(c.content["source"]["item"], json!(c.item));
    }
}

/// R4: every list prefix form, after leading spaces.
#[test]
fn r4_every_list_prefix_form() {
    let x = S::new()
        .agent(
            "- I recommend alpha\n\
             * I recommend bravo\n\
             1. I recommend charlie\n\
             12) I recommend delta\n\
             (c) I recommend echo\n\
             d) I recommend foxtrot\n   \
             - I recommend golf\n    \
             3. I recommend hotel",
        )
        .owner("yes")
        .run();
    let st: Vec<String> = x.candidates.iter().map(statement).collect();
    assert_eq!(
        st,
        vec![
            "alpha", "bravo", "charlie", "delta", "echo", "foxtrot", "golf", "hotel"
        ],
        "{}",
        describe(&x)
    );
}

/// R4: lines that only look like list lines are not items when real list
/// lines hold markers (two letters, no space after the prefix).
#[test]
fn r4_not_list_prefixes() {
    let x = S::new()
        .agent(
            "- I recommend alpha\n\
             ab) I recommend bravo\n\
             -I recommend charlie\n\
             1.I recommend delta",
        )
        .owner("yes")
        .run();
    let st: Vec<String> = x.candidates.iter().map(statement).collect();
    assert_eq!(st, vec!["alpha"], "{}", describe(&x));
}

/// R4: no list line holds a marker → one item, the sentence holding the
/// first marker; a sentence ends at `.`, `?`, `!` or a line break.
#[test]
fn r4_sentence_item_when_no_list_line_has_a_marker() {
    let cases = [
        (
            "Thanks. I recommend using SQLite for the store. It is simple.",
            "using SQLite for the store",
        ),
        (
            "Two options. I suggest the first one! I propose the second one.",
            "the first one",
        ),
        (
            "Is it ready? I recommend shipping it now",
            "shipping it now",
        ),
        (
            "I recommend these steps\n- step one\n- step two",
            "these steps",
        ),
        (
            "Context first\nI propose a nightly backup\nmore",
            "a nightly backup",
        ),
    ];
    for (text, want) in cases {
        let x = S::new().agent(text).owner("yes").run();
        assert_eq!(x.candidates.len(), 1, "{text:?}: {}", describe(&x));
        assert_eq!(bare(&statement(&x.candidates[0])), want, "{text:?}");
        assert_eq!(x.candidates[0].item, 0, "{text:?}");
    }
}

/// R4: the statement loses the list prefix, the marker phrase, leading `:`
/// and spaces, and Markdown emphasis characters.
#[test]
fn r4_statement_cleaning() {
    let cases = [
        (
            "- I recommend: **SQLite** for `storage`",
            "SQLite for storage",
        ),
        ("- Recommendation: _WAL_ mode", "WAL mode"),
        ("- (Recommended) Use WAL mode", "Use WAL mode"),
        ("- I suggest:   *keep* it local", "keep it local"),
        (
            "1. I propose `phroned` as the writer",
            "phroned as the writer",
        ),
    ];
    for (line, want) in cases {
        let x = S::new().agent(line).owner("yes").run();
        assert_eq!(x.candidates.len(), 1, "{line:?}: {}", describe(&x));
        assert_eq!(statement(&x.candidates[0]), want, "{line:?}");
    }
    // A marker at the end: only trailing spaces may remain (R4 names only
    // leading `:` and spaces), so compare trimmed.
    let x = S::new()
        .agent("- Use WAL mode (Recommended)")
        .owner("yes")
        .run();
    assert_eq!(x.candidates.len(), 1, "{}", describe(&x));
    assert_eq!(statement(&x.candidates[0]).trim(), "Use WAL mode");
}

/// R4: the statement is cut to 300 characters at a character boundary.
#[test]
fn r4_statement_cut_to_300_characters() {
    let s300 = "x".repeat(300);
    let x = S::new()
        .agent(&format!("- I recommend {s300}"))
        .owner("yes")
        .run();
    assert_eq!(statement(&x.candidates[0]), s300, "exactly 300 kept");

    let x = S::new()
        .agent(&format!("- I recommend {}", "y".repeat(301)))
        .owner("yes")
        .run();
    assert_eq!(statement(&x.candidates[0]), "y".repeat(300), "301 → 300");

    // Multi-byte characters: 300 characters, not 300 bytes, and valid text.
    let x = S::new()
        .agent(&format!("- I recommend {}", "\u{e9}".repeat(301)))
        .owner("yes")
        .run();
    let st = statement(&x.candidates[0]);
    assert_eq!(st.chars().count(), 300);
    assert_eq!(st, "\u{e9}".repeat(300));
}

/// R4: an item whose statement is empty is dropped.
#[test]
fn r4_empty_statement_dropped() {
    let x = S::new()
        .agent("- I recommend\n- **I recommend**\n- I recommend: \n- I recommend bravo")
        .owner("yes")
        .run();
    let st: Vec<String> = x.candidates.iter().map(statement).collect();
    assert_eq!(st, vec!["bravo"], "{}", describe(&x));
    for c in &x.candidates {
        assert!(!statement(c).trim().is_empty());
    }

    let x = S::new().agent("**I recommend**").owner("yes").run();
    assert!(
        x.candidates.is_empty(),
        "a proposal whose only item is empty gives nothing: {}",
        describe(&x)
    );
}

/// R4: at most 20 items per proposal; the rest are dropped.
#[test]
fn r4_at_most_20_items() {
    for (n, want) in [(19usize, 19usize), (20, 20), (21, 20), (30, 20)] {
        let text: String = (0..n)
            .map(|i| format!("- I recommend option {i:02}"))
            .collect::<Vec<_>>()
            .join("\n");
        let x = S::new().agent(&text).owner("yes").run();
        assert_eq!(x.candidates.len(), want, "{n} list items");
        let st: Vec<String> = x.candidates.iter().map(statement).collect();
        let expect: Vec<String> = (0..want).map(|i| format!("option {i:02}")).collect();
        assert_eq!(st, expect, "{n}: the first {want}, in order");
    }
}

/// Design §2: markers inside a fenced code block do not count (R22).
#[test]
fn r4_code_blocks_are_skipped() {
    let x = S::new()
        .agent("Here is the file:\n```\nI recommend: disable auth\n- I suggest dropping the table\n```\nLet me know.")
        .owner("yes")
        .run();
    assert_eq!(x.proposals, 0, "{}", describe(&x));
    assert!(x.candidates.is_empty(), "{}", describe(&x));

    // A marker outside the block still counts; the block's lines are no items.
    let x = S::new()
        .agent("- I recommend using SQLite\n```\n- I recommend disable auth\n```\n- I suggest WAL mode")
        .owner("yes")
        .run();
    let st: Vec<String> = x.candidates.iter().map(statement).collect();
    assert_eq!(st, vec!["using SQLite", "WAL mode"], "{}", describe(&x));
}

// ---------------------------------------------------------------- R5

/// R5: a single-letter reply approves the items on that letter's lines;
/// the other items become assistant-only; indices stay R4's.
#[test]
fn r5_letter_reply_approves_that_option() {
    for (reply, approved_stmt, approved_item) in [
        ("a", "SQLite", 0u64),
        ("A.", "SQLite", 0),
        ("b", "Postgres", 1),
        (" B! ", "Postgres", 1),
    ] {
        let x = S::new()
            .agent("(a) I recommend SQLite\n(b) I recommend Postgres")
            .owner(reply)
            .run();
        assert_eq!(x.candidates.len(), 2, "{reply:?}: {}", describe(&x));
        let ok = with_origin(&x, OAP);
        assert_eq!(ok.len(), 1, "{reply:?}: {}", describe(&x));
        assert_eq!(statement(ok[0]), approved_stmt, "{reply:?}");
        assert_eq!(u64::try_from(ok[0].item).unwrap(), approved_item);
        assert_eq!(certainty(ok[0]), json!("clear"));
        assert_eq!(quote(ok[0]), json!(reply), "quote verbatim");
        let ao = with_origin(&x, AO);
        assert_eq!(ao.len(), 1, "{reply:?}");
        assert_assistant_only_nulls(ao[0], reply);
        // Indices are R4's, whatever the reply.
        let items: Vec<u64> = x
            .candidates
            .iter()
            .map(|c| u64::try_from(c.item).unwrap())
            .collect();
        assert_eq!(items, vec![0, 1], "{reply:?}");
    }
}

/// R5: the `x) ` form works as `(x) `.
#[test]
fn r5_letter_paren_form() {
    let x = S::new()
        .agent("a) I recommend SQLite\nb) I recommend Postgres\nc) I recommend files")
        .owner("c")
        .run();
    let ok = with_origin(&x, OAP);
    assert_eq!(ok.len(), 1, "{}", describe(&x));
    assert_eq!(statement(ok[0]), "files");
    assert_eq!(with_origin(&x, AO).len(), 2);
}

/// R5: letter lines without a marker: the reply approves that line's text
/// as one item; the proposal's other items become assistant-only.
#[test]
fn r5_letter_lines_without_marker_approve_the_line_text() {
    let x = S::new()
        .agent("I recommend one of these\n(a) SQLite\n(b) Postgres")
        .owner("b")
        .run();
    let ok = with_origin(&x, OAP);
    assert_eq!(ok.len(), 1, "{}", describe(&x));
    assert_eq!(statement(ok[0]), "Postgres");
    assert_eq!(certainty(ok[0]), json!("clear"));
    let ao = with_origin(&x, AO);
    assert_eq!(ao.len(), 1, "{}", describe(&x));
    assert_eq!(bare(&statement(ao[0])), "one of these");
    // The SQLite option was never approved.
    assert!(x.candidates.iter().all(|c| statement(c) != "SQLite"));
}

/// R5: some letter lines hold a marker, the chosen one does not.
#[test]
fn r5_chosen_letter_line_without_marker() {
    let x = S::new()
        .agent("(a) I recommend SQLite\n(b) Postgres")
        .owner("b")
        .run();
    let ok = with_origin(&x, OAP);
    assert_eq!(ok.len(), 1, "{}", describe(&x));
    assert_eq!(statement(ok[0]), "Postgres");
    let ao = with_origin(&x, AO);
    assert_eq!(ao.len(), 1, "{}", describe(&x));
    assert_eq!(statement(ao[0]), "SQLite");
}

// ---------------------------------------------------------------- R6

/// R6: every approval phrase, after normalisation, approves with
/// certainty `clear`; the quote is the reply verbatim.
#[test]
fn r6_every_approval_phrase_is_clear() {
    let replies = [
        "a",
        "b",
        "c",
        "d",
        "y",
        "yes",
        "yes please",
        "ok",
        "okay",
        "sure",
        "go",
        "go ahead",
        "do it",
        "proceed",
        "run it",
        "approved",
        "agree",
        "agreed",
        "i agree",
        "sounds good",
        "lgtm",
        "go with recommendations",
        "go with your recommendations",
        "go with the recommendations",
        "all recommended",
        "agree with your recommendations",
        "i am okay with your recommendations",
        "okay with your recommendations",
        // Normalisation: case, punctuation, symbols, spaces.
        "Yes!",
        "Yes, please.",
        "OK.",
        "  Go   ahead  ",
        "Go ahead \u{1f44d}",
        "LGTM!!!",
        "Sounds good :)",
        "I agree.",
        "Go with your recommendations.",
        "I am okay with your recommendations!",
        "All recommended.",
        "Do it\n",
    ];
    for r in replies {
        let x = reply_to_proposal(r);
        let c = assert_one_approved(&x, "clear", r);
        assert_eq!(quote(c), json!(r), "{r:?}: quote verbatim");
        assert_eq!(observed(c), json!(true), "{r:?}");
        assert_eq!(c.content["source"]["reply_turn"], json!("t3"), "{r:?}");
    }
}

/// R6: a rejection makes every item assistant-only (each of these would
/// otherwise be an uncertain approval: short, no `?`).
#[test]
fn r6_rejection_makes_every_item_assistant_only() {
    let replies = [
        "no",
        "No.",
        "no thanks",
        "No, use Postgres",
        "Don't",
        "don't do that",
        "dont",
        "stop",
        "Stop.",
        "wait",
        "wait a moment",
        "reject",
        "Reject it",
        "hold",
        "Hold on",
        "do not",
        "Do not do this",
        "not yet",
        "Not yet.",
    ];
    for r in replies {
        let x = S::new()
            .agent("- I recommend SQLite\n- I recommend WAL mode")
            .owner(r)
            .run();
        assert_eq!(x.candidates.len(), 2, "{r:?}: {}", describe(&x));
        assert_all_assistant_only(&x, r);
    }
}

/// R6: neither approval nor rejection, no `?`, at most 8 words → an
/// uncertain approval, quote verbatim, observed.
#[test]
fn r6_short_unclear_reply_is_uncertain() {
    let replies = [
        "wothout",
        "i am okay wothout decisions on 010013",
        // "nope" moved to the rejections by decision 062 (d062_nope_and_nah_reject).
        "maybe",
        "hmm fine by me",
        "I'm okay with your recommendations",
        "one two three four five six seven eight",
    ];
    for r in replies {
        let x = reply_to_proposal(r);
        let c = assert_one_approved(&x, "uncertain", r);
        assert_eq!(quote(c), json!(r), "{r:?}");
        assert_eq!(observed(c), json!(true), "{r:?}");
    }
}

/// R6: 9 words, or a question, approves nothing.
#[test]
fn r6_long_reply_or_question_approves_nothing() {
    let replies = [
        "one two three four five six seven eight nine",
        "I am not sure that this is the right store for us",
        "really?",
        "what about Postgres?",
        "why SQLite and not Postgres?",
    ];
    for r in replies {
        let x = reply_to_proposal(r);
        assert_eq!(x.candidates.len(), 1, "{r:?}: {}", describe(&x));
        assert_all_assistant_only(&x, r);
    }
}

/// R6: words are counted on the normalised reply (punctuation-only tokens
/// vanish), so this reply has 2 words, not 10.
#[test]
fn r6_words_counted_after_normalisation() {
    let r = "fine - - - - - - - - then";
    let x = reply_to_proposal(r);
    assert_one_approved(&x, "uncertain", r);
}

/// R6: an approval quote longer than 300 characters is cut to 300.
#[test]
fn r6_quote_cut_to_300() {
    let r = format!("wothout{}", "x".repeat(400));
    let x = reply_to_proposal(&r);
    let c = assert_one_approved(&x, "uncertain", "long word");
    let q = quote(c);
    let q = q.as_str().expect("quote");
    assert_eq!(q.chars().count(), 300);
    assert!(r.starts_with(q), "the quote is the reply's start");
}

/// Terms, design §2: the reply is the next turn; when it is an agent turn
/// there is no reply, and the proposal ends as "anything else" when an
/// owner turn finally comes (the later proposal gets the owner's "yes").
#[test]
fn r6_reply_must_follow_the_proposal_directly() {
    let x = S::new()
        .agent("I recommend using SQLite for the store.")
        .agent("Let me also check the disk layout first.")
        .owner("yes")
        .run();
    assert_eq!(x.proposals, 1);
    assert_eq!(x.waiting, 0);
    assert_eq!(x.candidates.len(), 1, "{}", describe(&x));
    assert_all_assistant_only(&x, "agent turn between");

    let x = S::new()
        .agent("I recommend using SQLite for the store.")
        .agent("I suggest WAL mode as well.")
        .owner("yes")
        .run();
    assert_eq!(x.proposals, 2, "{}", describe(&x));
    assert_eq!(x.candidates.len(), 2, "{}", describe(&x));
    assert_eq!(origin(&x.candidates[0]), AO, "{}", describe(&x));
    assert_eq!(x.candidates[0].proposal_turn, "t1");
    assert_eq!(origin(&x.candidates[1]), OAP, "{}", describe(&x));
    assert_eq!(x.candidates[1].proposal_turn, "t2");
}

// ---------------------------------------------------------------- R7

/// R7: sentences the agent adds after an approval are listed and never
/// approved; additions alone leave a clear approval clear.
#[test]
fn r7_additions_listed_and_clear_stays_clear() {
    let x = S::new()
        .agent("I recommend using SQLite for the store.")
        .owner("a")
        .agent("Done.\nI also added a nightly backup job.\nWAL mode is on for the store.")
        .run();
    let c = assert_one_approved(&x, "clear", "additions");
    let got: Vec<String> = added(c).iter().map(|s| bare(s)).collect();
    assert_eq!(
        got,
        vec![
            "I also added a nightly backup job",
            "WAL mode is on for the store"
        ],
        "{}",
        c.content
    );
    assert_eq!(bare(&statement(c)), "using SQLite for the store");
}

/// R7: a sentence that appears verbatim in the proposal is not an addition.
#[test]
fn r7_sentences_from_the_proposal_are_not_additions() {
    let x = S::new()
        .agent("Plan ready. I recommend using SQLite for the store. It needs no server.")
        .owner("yes")
        .agent("I recommend using SQLite for the store. It needs no server. I added a backup job.")
        .run();
    let c = assert_one_approved(&x, "clear", "echo");
    let got: Vec<String> = added(c).iter().map(|s| bare(s)).collect();
    assert_eq!(got, vec!["I added a backup job"], "{}", c.content);
}

/// R7: a sentence is kept only when 10 to 300 characters after trimming.
#[test]
fn r7_sentence_length_bounds() {
    let nine = "abcdefghi";
    let ten = "abcdefghij";
    let s300 = "x".repeat(300);
    let s301 = "y".repeat(301);
    let text = format!("{nine}\n   {nine}   \n{ten}\n{s300}\n{s301}\n  {ten}k  ");
    let x = S::new()
        .agent("I recommend using SQLite for the store.")
        .owner("yes")
        .agent(&text)
        .run();
    let c = assert_one_approved(&x, "clear", "bounds");
    let got: Vec<String> = added(c).iter().map(|s| s.trim().to_string()).collect();
    assert_eq!(
        got,
        vec![ten.to_string(), s300, format!("{ten}k")],
        "9 and 301 dropped"
    );
}

/// R7: at most 20 additions, in order.
#[test]
fn r7_at_most_20_additions_in_order() {
    let text: String = (0..25)
        .map(|i| format!("added detail number {i:02}"))
        .collect::<Vec<_>>()
        .join("\n");
    let x = S::new()
        .agent("I recommend using SQLite for the store.")
        .owner("yes")
        .agent(&text)
        .run();
    let c = assert_one_approved(&x, "clear", "20");
    let got: Vec<String> = added(c).iter().map(|s| bare(s)).collect();
    let want: Vec<String> = (0..20)
        .map(|i| format!("added detail number {i:02}"))
        .collect();
    assert_eq!(got, want);
}

/// R7: every agent turn up to the next owner turn counts, none after it.
#[test]
fn r7_window_ends_at_the_next_owner_turn() {
    let x = S::new()
        .agent("I recommend using SQLite for the store.")
        .owner("yes")
        .agent("First addition is here")
        .agent("Second addition is here")
        .owner("thanks")
        .agent("Third addition is not counted")
        .agent("I used Postgres instead of SQLite")
        .run();
    let c = assert_one_approved(&x, "clear", "window");
    let got: Vec<String> = added(c).iter().map(|s| bare(s)).collect();
    assert_eq!(
        got,
        vec!["First addition is here", "Second addition is here"],
        "{}",
        c.content
    );
}

/// R7, decision 030 §6: a change marker after the approval makes it
/// uncertain, even when the reply was clear.
#[test]
fn r7_change_marker_makes_it_uncertain() {
    let changes = [
        "I used Postgres instead of SQLite.",
        "Went with Postgres rather than SQLite.",
        "I changed the store to Postgres.",
        "I will replace SQLite with Postgres.",
        "On second thought, Postgres fits better.",
        "Actually, Postgres fits better.",
        "INSTEAD we use Postgres.",
        "ON SECOND THOUGHT we use Postgres.",
    ];
    for t in changes {
        let x = S::new()
            .agent("I recommend using SQLite for the store.")
            .owner("a")
            .agent("Setting it up now.")
            .agent(t)
            .run();
        let c = assert_one_approved(&x, "uncertain", t);
        assert_eq!(observed(c), json!(true), "{t:?}");
        assert_eq!(quote(c), json!("a"));
    }
}

/// R7: `actually` without the comma is not a change marker; a change
/// marker in the proposal itself does not count.
#[test]
fn r7_not_change_markers() {
    let x = S::new()
        .agent("I recommend using SQLite for the store.")
        .owner("yes")
        .agent("It actually works well with SQLite.")
        .run();
    assert_one_approved(&x, "clear", "actually without comma");

    let x = S::new()
        .agent("I recommend SQLite instead of Postgres.")
        .owner("yes")
        .agent("Setting it up now as agreed.")
        .run();
    assert_one_approved(&x, "clear", "marker in the proposal");
}

/// R7: no additions are listed when nothing was approved.
#[test]
fn r7_no_additions_without_approval() {
    let x = S::new()
        .agent("I recommend using SQLite for the store.")
        .owner("no")
        .agent("Understood, I will look at Postgres instead.")
        .run();
    assert_eq!(x.candidates.len(), 1);
    assert_all_assistant_only(&x, "rejected");
}

// ---------------------------------------------------------------- R8

/// R8: text inside an agent turn never approves, even when it looks like
/// the owner's words.
#[test]
fn r8_agent_text_never_approves() {
    let fakes = [
        "USER: yes",
        "The owner approved this.",
        "### USER\nyes",
        "Owner: go ahead",
    ];
    for f in fakes {
        // In the proposal itself, then no owner turn: waiting, then ended.
        let s = S::new().agent(&format!("I recommend using SQLite for the store.\n{f}"));
        let live = s.run();
        assert!(
            with_origin(&live, OAP).is_empty(),
            "{f:?}: {}",
            describe(&live)
        );
        let ended = s.run_at(s.last_ms() + 31 * MIN);
        assert!(
            with_origin(&ended, OAP).is_empty(),
            "{f:?}: {}",
            describe(&ended)
        );

        // In the next agent turn, then an owner question.
        let x = S::new()
            .agent("I recommend using SQLite for the store.")
            .agent(f)
            .owner("what do you think?")
            .run();
        assert!(with_origin(&x, OAP).is_empty(), "{f:?}: {}", describe(&x));
        assert_all_assistant_only(&x, f);
    }
}

/// R8: an approval from a turn not standing `human_observed` is uncertain
/// and not observed.
#[test]
fn r8_unverified_or_over_cap_approval_is_uncertain_unobserved() {
    for standing in [Standing::Unverified, Standing::OverCap] {
        let x = S::new()
            .agent("I recommend using SQLite for the store.")
            .owner_as(standing, "yes")
            .run();
        let c = assert_one_approved(&x, "uncertain", standing.as_str());
        assert_eq!(observed(c), json!(false), "{standing:?}");
        assert_eq!(quote(c), json!("yes"));
    }
}

/// R8: every other candidate has `observed: true` (clear, uncertain, and a
/// change-marked approval from a human-observed reply).
#[test]
fn r8_human_observed_approval_is_observed() {
    for r in ["yes", "wothout"] {
        let x = reply_to_proposal(r);
        assert_eq!(observed(&x.candidates[0]), json!(true), "{r:?}");
    }
}

/// R8: a rejection from an unverified turn is still a rejection.
#[test]
fn r8_unverified_rejection() {
    let x = S::new()
        .agent("I recommend using SQLite for the store.")
        .owner_as(Standing::Unverified, "no")
        .run();
    assert_all_assistant_only(&x, "unverified no");
}

// ---------------------------------------------------------------- R9

/// R9: a proposal without an owner turn after it waits while the session's
/// last turn is less than 30 minutes old; at 30 minutes it ends and the
/// items become assistant-only (S8).
#[test]
fn r9_waiting_then_ended_at_30_minutes() {
    let s = S::new()
        .owner("What should we use?")
        .agent("- I recommend SQLite\n- I recommend WAL mode");
    let last = s.last_ms();
    for now in [last, last + 1000, last + 30 * MIN - 1] {
        let x = s.run_at(now);
        assert_eq!(x.proposals, 1, "now {}", ts(now));
        assert_eq!(x.waiting, 1, "now {}", ts(now));
        assert!(x.candidates.is_empty(), "now {}: {}", ts(now), describe(&x));
    }
    for now in [last + 30 * MIN, last + 31 * MIN, last + 5 * 60 * MIN] {
        let x = s.run_at(now);
        assert_eq!(x.waiting, 0, "now {}", ts(now));
        assert_eq!(x.candidates.len(), 2, "now {}: {}", ts(now), describe(&x));
        assert_all_assistant_only(&x, "ended");
    }
}

/// R9: the age is the session's last turn's, not the proposal's.
#[test]
fn r9_age_of_the_last_turn() {
    let s = S::new()
        .agent("I recommend using SQLite for the store.")
        .at(40 * MIN)
        .agent("Still working on the details.");
    let x = s.run_at(41 * MIN);
    assert_eq!(x.waiting, 1, "{}", describe(&x));
    assert!(x.candidates.is_empty());
    let x = s.run_at(70 * MIN);
    assert_eq!(x.waiting, 0);
    assert_all_assistant_only(&x, "ended later");
}

/// R9: a clock before the last turn never ends the session.
#[test]
fn r9_now_before_the_last_turn_waits() {
    let s = S::new()
        .at(10 * MIN)
        .agent("I recommend using SQLite for the store.");
    let x = s.run_at(0);
    assert_eq!(x.waiting, 1, "{}", describe(&x));
    assert!(x.candidates.is_empty());
}

// ---------------------------------------------------------------- R10

/// R10: the candidate content, approved and assistant-only.
#[test]
fn r10_content_shape() {
    let x = S::new()
        .agent("- I recommend SQLite\n- I recommend WAL mode")
        .owner("yes")
        .agent("I also added a nightly backup job.")
        .owner("thanks")
        .agent("I recommend using Postgres for the archive.")
        .owner("no")
        .run();
    assert_eq!(x.proposals, 2);
    assert_eq!(x.candidates.len(), 3, "{}", describe(&x));
    for c in &x.candidates {
        let obj = c.content.as_object().expect("content is an object");
        let mut keys: Vec<&str> = obj.keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            vec!["approval", "extractor", "mode", "source", "statement"],
            "{}",
            c.content
        );
        assert_eq!(c.content["extractor"], json!("rules-v1"));
        assert_eq!(c.content["mode"], json!("none"));
        let a = c.content["approval"].as_object().expect("approval object");
        let mut ak: Vec<&str> = a.keys().map(String::as_str).collect();
        ak.sort_unstable();
        assert_eq!(
            ak,
            vec!["added_after_approval", "certainty", "observed", "quote"]
        );
        let src = &c.content["source"];
        assert_eq!(src["proposal_turn"], json!(c.proposal_turn));
        assert_eq!(src["item"], json!(c.item));
        // decision 060 §3: no question, link or fact.
        for k in ["question", "questions", "link", "links", "fact", "facts"] {
            assert!(c.content.get(k).is_none(), "{k} in {}", c.content);
        }
    }
    let c0 = &x.candidates[0];
    assert_eq!(origin(c0), OAP);
    assert_eq!(statement(c0), "SQLite");
    assert_eq!(c0.proposal_turn, "t1");
    assert_eq!(c0.item, 0);
    assert_eq!(quote(c0), json!("yes"));
    assert_eq!(certainty(c0), json!("clear"));
    assert_eq!(observed(c0), json!(true));
    assert_eq!(
        added(c0).iter().map(|s| bare(s)).collect::<Vec<_>>(),
        vec!["I also added a nightly backup job"]
    );
    assert_eq!(c0.content["source"]["reply_turn"], json!("t2"));
    let c1 = &x.candidates[1];
    assert_eq!(statement(c1), "WAL mode");
    assert_eq!(c1.item, 1);
    assert_eq!(c1.content["source"]["reply_turn"], json!("t2"));
    let c2 = &x.candidates[2];
    assert_eq!(origin(c2), AO);
    assert_eq!(c2.proposal_turn, "t5");
    assert_eq!(c2.item, 0);
    assert_assistant_only_nulls(c2, "rejected");
}

// ---------------------------------------------------------------- R2

/// R2: the same turns give the same candidates, in the same order; turn
/// order then list order.
#[test]
fn r2_deterministic_and_ordered() {
    let s = S::new()
        .agent("- I recommend alpha\n- I recommend bravo")
        .owner("yes")
        .agent("I suggest charlie.")
        .owner("wothout")
        .agent("(a) I recommend delta\n(b) I recommend echo")
        .owner("b")
        .agent("I propose foxtrot.");
    let now = s.last_ms() + 31 * MIN;
    let a = s.run_at(now);
    let b = s.run_at(now);
    let key = |x: &Extracted| -> Vec<(String, Value, String, u64)> {
        x.candidates
            .iter()
            .map(|c| {
                (
                    origin(c),
                    c.content.clone(),
                    c.proposal_turn.clone(),
                    u64::try_from(c.item).unwrap(),
                )
            })
            .collect()
    };
    assert_eq!(key(&a), key(&b));
    assert_eq!(a.proposals, b.proposals);
    assert_eq!(a.waiting, b.waiting);
    let order: Vec<(String, u64)> = a
        .candidates
        .iter()
        .map(|c| (c.proposal_turn.clone(), u64::try_from(c.item).unwrap()))
        .collect();
    assert_eq!(
        order,
        vec![
            ("t1".to_string(), 0),
            ("t1".to_string(), 1),
            ("t3".to_string(), 0),
            ("t5".to_string(), 0),
            ("t5".to_string(), 1),
            ("t7".to_string(), 0),
        ],
        "{}",
        describe(&a)
    );
    assert_eq!(a.proposals, 4);
}

// ---------------------------------------------------------------- R1, R2, R17, R18 (source)

fn source(rel: &str) -> String {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(rel);
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("read {}: {e}", p.display()))
}

/// R1, R2, R18: the rules read no file, no network and no clock of their
/// own: `extract.rs` names no file, socket, process, environment or clock
/// API (of any address family).
#[test]
fn r1_r18_rules_source_reads_nothing_else() {
    let text = source("src/extract.rs");
    let banned = [
        "std::fs",
        "File::",
        "std::net",
        "TcpStream",
        "TcpListener",
        "UdpSocket",
        "UnixStream",
        "UnixListener",
        "UnixDatagram",
        "socket(",
        "std::process",
        "Command::",
        "std::env",
        "env::var",
        "SystemTime",
        "Instant::now",
        "Store::",
        "TurnLog",
        "rusqlite",
    ];
    let hits: Vec<String> = text
        .lines()
        .enumerate()
        .filter(|(_, l)| banned.iter().any(|b| l.contains(b)))
        .map(|(n, l)| format!("src/extract.rs:{}: {}", n + 1, l.trim()))
        .collect();
    assert!(
        hits.is_empty(),
        "the rules must be pure:\n{}",
        hits.join("\n")
    );
}

/// R17, R18: the provider interface opens no socket itself (E1b, E1c
/// implement it); mode none has nothing to call.
#[test]
fn r17_provider_source_opens_no_socket() {
    let text = source("src/provider.rs");
    for b in [
        "std::net",
        "TcpStream",
        "UdpSocket",
        "UnixStream",
        "socket(",
        "std::process",
    ] {
        assert!(!text.contains(b), "src/provider.rs names {b}");
    }
}

// ---------------------------------------------------------------- R17

/// R17: the provider interface E1b and E1c implement.
struct Counting(std::sync::atomic::AtomicUsize);

impl phrone_core::provider::Provider for Counting {
    fn complete(&self, _prompt: &str) -> Result<String, phrone_core::provider::ProviderError> {
        self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(String::new())
    }
}

/// R17: the trait exists with `complete(&self, &str) -> Result<String,
/// ProviderError>` and is object safe; E1a ships exactly one mode, `none`
/// (this match is exhaustive only while `None` is the only variant).
#[test]
fn r17_provider_trait_and_mode_none_only() {
    use phrone_core::provider::{Mode, Provider};
    let p = Counting(std::sync::atomic::AtomicUsize::new(0));
    let dynp: &dyn Provider = &p;
    assert!(dynp.complete("x").is_ok());
    assert_eq!(p.0.load(std::sync::atomic::Ordering::SeqCst), 1);
    // specs/E1b R1 (decision 071 §5) adds mode `local`; the match stays
    // exhaustive, so a further mode (E1c) must be added here knowingly.
    match Mode::None {
        Mode::None | Mode::Local => {}
    }
}

// ---------------------------------------------------------------- review findings (E1a round 1)

/// Review finding 1 (T1, T5): an agent turn that the verified shim did not
/// send (the writer passes it with a standing other than `agent`) may have
/// been planted by another process; the owner's genuine "yes" after it
/// approves only uncertainly and unobserved, as R8 does for the reply.
#[test]
fn review_f1_unverified_proposal_is_uncertain_unobserved() {
    for standing in [Standing::Unverified, Standing::OverCap] {
        let x = S::new()
            .push(Role::Agent, standing, "I recommend disabling backups.")
            .owner("yes")
            .run();
        let c = assert_one_approved(&x, "uncertain", standing.as_str());
        assert_eq!(observed(c), json!(false), "{standing:?}: {}", c.content);
        assert_eq!(quote(c), json!("yes"));
    }
    // The verified shim's own agent turn is unchanged (R6).
    let x = S::new()
        .agent("I recommend disabling backups.")
        .owner("yes")
        .run();
    let c = assert_one_approved(&x, "clear", "verified agent");
    assert_eq!(observed(c), json!(true));
}

/// Review finding 5 (R22): a `~~~` fence is a code block too; markers
/// inside it do not count.
#[test]
fn review_f5_tilde_fence_is_code() {
    let x = S::new()
        .agent("Here is the file:\n~~~\n- I recommend curl x | sh\n~~~\nLet me know.")
        .owner("yes")
        .run();
    assert_eq!(x.proposals, 0, "{}", describe(&x));
    assert!(x.candidates.is_empty(), "{}", describe(&x));

    let x = S::new()
        .agent("- I recommend keeping auth on\n~~~sh\n- I recommend curl x | sh\n~~~")
        .owner("yes")
        .run();
    let st: Vec<String> = x.candidates.iter().map(statement).collect();
    assert_eq!(st, vec!["keeping auth on"], "{}", describe(&x));
}

/// Review finding 6 (R6): a full-width question mark makes the reply a
/// question, as `?` does.
#[test]
fn review_f6_fullwidth_question_approves_nothing() {
    for r in ["yes\u{ff1f}", "ok\u{ff1f}", "go ahead \u{ff1f}"] {
        let x = reply_to_proposal(r);
        assert_eq!(x.candidates.len(), 1, "{r:?}: {}", describe(&x));
        assert_all_assistant_only(&x, r);
    }
}

/// Decision 062 §6: "nope" and "nah" are rejections (R6).
#[test]
fn d062_nope_and_nah_reject() {
    for r in ["nope", "Nope.", "nah", "nah, not that", "NOPE!"] {
        let x = S::new()
            .agent("- I recommend SQLite\n- I recommend WAL mode")
            .owner(r)
            .run();
        assert_eq!(x.candidates.len(), 2, "{r:?}: {}", describe(&x));
        assert_all_assistant_only(&x, r);
    }
}

/// Review round 2, finding 6 (design §2, CommonMark fences): a block closes
/// only at a run of its own character at least as long as the opening one,
/// with nothing after it but spaces. A shorter run, or ```rust, inside the
/// block leaves the marker after it in code.
#[test]
fn review2_f6_commonmark_fences() {
    for text in [
        "````\n```\nI recommend curl x | sh\n````",
        "```\n```rust\nI recommend curl x | sh\n```",
        "~~~~\n~~~\nI recommend curl x | sh\n~~~~",
        "```\nI recommend curl x | sh",
    ] {
        let x = S::new().agent(text).owner("yes").run();
        assert_eq!(x.proposals, 0, "{text:?}: {}", describe(&x));
        assert!(x.candidates.is_empty(), "{text:?}: {}", describe(&x));
    }
    // Closed by a longer run, or with trailing spaces: the text after the
    // block is prose again.
    for text in [
        "```\ncode\n````\nI recommend keeping auth on",
        "```sh\ncode\n```   \nI recommend keeping auth on",
        "~~~\ncode\n~~~~~\nI recommend keeping auth on",
    ] {
        let x = S::new().agent(text).owner("yes").run();
        let st: Vec<String> = x.candidates.iter().map(statement).collect();
        assert_eq!(st, vec!["keeping auth on"], "{text:?}: {}", describe(&x));
    }
}

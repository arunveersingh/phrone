//! specs/T6c R1–R7: questions, merges, `assumes` and part_of links (Y17),
//! on a synthetic transcript. Written before the implementation.

use std::collections::BTreeMap;

use phrone_harness::eval::{
    Cassette, GoldSet, QReport, Turn, Verdict, check_q, load_cassette, load_gold, parse_thresholds,
    parse_transcript, score, score_q,
};
use serde_json::{Value, json};

const TRANSCRIPT: &str = "\
### S1-1 USER
which one is more efficient - grpc or http?

### S1-2 ASSISTANT
HTTP over a socket is simpler and fast enough. Shall I record it that way?

### S1-3 USER
is grpc better or http+json in this case?

### S1-4 USER
may I run it? and what should we call the project

### S1-5 USER
I want it generic, not tied to payments at all

### S1-6 USER
ok go with rust for the core engine

### S1-7 USER
ship it to the public world as open source software

### S1-8 USER
may I run it?
";

fn turns() -> Vec<Turn> {
    parse_transcript(TRANSCRIPT)
}

const SHA: &str = "0000000000000000000000000000000000000000000000000000000000000000";

/// The synthetic golden set: five questions (one inferred), a not_same_as
/// pair, a part_of link, three decisions and a fact with assumes links
/// D2 -> D1, D3 -> D2, D2 -> F1.
fn gold_json() -> Value {
    json!({
        "set": "GQ",
        "input": {"name": "synthetic.txt", "sha256": SHA},
        "items": [
            {"id": "D1", "kind": "decision", "statement": "Generic, not tied to payments",
             "origin": "owner_initiated",
             "evidence": [{"turn": 5, "quote": "I want it generic, not tied to payments"}]},
            {"id": "D2", "kind": "decision", "statement": "Rust for the core engine",
             "origin": "owner_initiated",
             "evidence": [{"turn": 6, "quote": "go with rust for the core engine"}]},
            {"id": "D3", "kind": "decision", "statement": "Ship publicly as open source",
             "origin": "owner_initiated",
             "evidence": [{"turn": 7, "quote": "ship it to the public world as open source"}]},
            {"id": "F1", "kind": "fact", "statement": "HTTP over a socket is fast enough",
             "origin": null,
             "evidence": [{"turn": 2, "quote": "HTTP over a socket is simpler and fast enough"}]}
        ],
        "questions": [
            {"id": "QT", "statement": "gRPC or HTTP for the local API", "inferred": false,
             "wordings": [{"turn": 1, "quote": "which one is more efficient - grpc or http"},
                          {"turn": 3, "quote": "is grpc better or http+json in this case"}]},
            {"id": "QR", "statement": "May I run the experiment", "inferred": false,
             "wordings": [{"turn": 4, "quote": "may I run it"}]},
            {"id": "QN", "statement": "What is the project name", "inferred": false,
             "wordings": [{"turn": 4, "quote": "what should we call the project"}]},
            {"id": "QD", "statement": "Which domain should it serve", "inferred": true,
             "wordings": [{"turn": 5, "quote": "I want it generic"}]},
            {"id": "QS", "statement": "How do we ship it", "inferred": false,
             "wordings": [{"turn": 7, "quote": "ship it to the public world"}]},
            {"id": "QO", "statement": "Open source software or not", "inferred": false,
             "wordings": [{"turn": 7, "quote": "as open source software"}]}
        ],
        "not_same_as": [["QR", "QN"]],
        "part_of": [{"child": "QO", "parent": "QS"}],
        "links": [
            {"from": "D2", "kind": "assumes", "to": "D1"},
            {"from": "D3", "kind": "assumes", "to": "D2"},
            {"from": "D2", "kind": "assumes", "to": "F1"}
        ]
    })
}

fn gold() -> GoldSet {
    load_gold(&gold_json().to_string()).expect("synthetic G3-shaped gold loads")
}

/// Cassette decisions matching D1, D2, D3, F1 one to one.
fn cassette_items() -> Value {
    json!([
        {"id": "e1", "statement": "Generic, not tied to payments", "origin": "owner_initiated",
         "quotes": ["I want it generic, not tied to payments"]},
        {"id": "e2", "statement": "Rust for the core engine", "origin": "owner_initiated",
         "quotes": ["go with rust for the core engine"]},
        {"id": "e3", "statement": "Ship publicly as open source", "origin": "owner_initiated",
         "quotes": ["ship it to the public world as open source"]},
        {"id": "ef", "statement": "HTTP over a socket is fast enough", "origin": null,
         "quotes": ["HTTP over a socket is simpler and fast enough"]}
    ])
}

fn cassette(questions: Value, links: Value) -> Cassette {
    let v = json!({"set": "GQ", "extractor": "synthetic", "items": cassette_items(),
                   "questions": questions, "links": links});
    load_cassette(&v.to_string()).expect("synthetic cassette loads")
}

/// An extracted question; each quote names its turn (decision 077).
fn q(id: &str, statement: &str, quotes: &[(usize, &str)]) -> Value {
    let qs: Vec<Value> = quotes
        .iter()
        .map(|(t, s)| json!({"turn": t, "quote": s}))
        .collect();
    json!({"id": id, "statement": statement, "quotes": qs})
}

fn assumes(from: &str, to: &str) -> Value {
    json!({"from": from, "kind": "assumes", "to": to})
}

fn run(questions: Value, links: Value) -> QReport {
    score_q(&gold(), &cassette(questions, links), &turns())
}

fn with(mut v: Value, key: &str, val: Value) -> String {
    v[key] = val;
    v.to_string()
}

// ------------------------------------------------------------------ R1

#[test]
fn r1_g3_shape_loads() {
    let g = gold();
    assert_eq!(g.questions.len(), 6);
    let qt = g.questions.iter().find(|q| q.id == "QT").expect("QT");
    assert_eq!(qt.wordings.len(), 2);
    assert_eq!(qt.wordings[1].turn, 3);
    assert!(!qt.inferred);
    assert!(g.questions.iter().any(|q| q.id == "QD" && q.inferred));
    assert_eq!(g.not_same_as, vec![("QR".to_string(), "QN".to_string())]);
    assert_eq!(g.part_of.len(), 1);
    assert_eq!(
        (g.part_of[0].from.as_str(), g.part_of[0].to.as_str()),
        ("QO", "QS")
    );
    assert_eq!(g.links.len(), 3);
    assert!(g.links.iter().all(|l| l.kind == "assumes"));
    assert!(
        g.items
            .iter()
            .any(|i| i.id == "F1" && i.kind == "fact" && i.origin.is_none())
    );
}

#[test]
fn r1_old_shape_loads_with_empty_sections() {
    let mut v = gold_json();
    for k in ["questions", "not_same_as", "part_of", "links"] {
        v.as_object_mut().expect("obj").remove(k);
    }
    let g = load_gold(&v.to_string()).expect("G1-shaped gold loads");
    assert!(g.questions.is_empty() && g.not_same_as.is_empty());
    assert!(g.part_of.is_empty() && g.links.is_empty());
    assert_eq!(g.items.len(), 4);
}

#[test]
fn r1_unknown_ids_are_load_errors() {
    let bad = [
        with(gold_json(), "links", json!([assumes("D2", "D9")])),
        with(gold_json(), "links", json!([assumes("DX", "D1")])),
        with(
            gold_json(),
            "part_of",
            json!([{"child": "QO", "parent": "Q404"}]),
        ),
        with(
            gold_json(),
            "part_of",
            json!([{"child": "Q404", "parent": "QS"}]),
        ),
        with(gold_json(), "not_same_as", json!([["QR", "Q404"]])),
    ];
    for j in bad {
        assert!(load_gold(&j).is_err(), "must be refused: {j}");
    }
}

#[test]
fn r1_part_of_self_and_cycle_are_load_errors() {
    let own = with(
        gold_json(),
        "part_of",
        json!([{"child": "QS", "parent": "QS"}]),
    );
    assert!(load_gold(&own).is_err(), "own parent");
    let cycle = with(
        gold_json(),
        "part_of",
        json!([{"child": "QO", "parent": "QS"}, {"child": "QS", "parent": "QT"},
               {"child": "QT", "parent": "QO"}]),
    );
    assert!(load_gold(&cycle).is_err(), "cycle");
}

#[test]
fn r1_malformed_sections_are_load_errors() {
    let bad = [
        with(gold_json(), "not_same_as", json!([["QR"]])),
        with(gold_json(), "not_same_as", json!([["QR", "QN", "QT"]])),
        with(
            gold_json(),
            "questions",
            json!([{"id": "QX", "statement": "s", "wordings": []}]),
        ),
        with(gold_json(), "links", json!([{"from": "D2", "to": "D1"}])),
    ];
    for j in bad {
        assert!(load_gold(&j).is_err(), "must be refused: {j}");
    }
}

// ------------------------------------------------------------------ R2

#[test]
fn r2_cassette_questions_and_links_load() {
    let c = cassette(
        json!([q(
            "x1",
            "gRPC or HTTP",
            &[(1, "which one is more efficient")]
        )]),
        json!([assumes("e2", "e1")]),
    );
    assert_eq!(c.questions.len(), 1);
    // Decision 077: each question quote carries its turn.
    assert_eq!(c.questions[0].quotes.len(), 1);
    assert_eq!(c.questions[0].quotes[0].turn, 1);
    assert_eq!(
        c.questions[0].quotes[0].quote,
        "which one is more efficient"
    );
    assert_eq!(c.links.len(), 1);
    assert_eq!(c.links[0].kind, "assumes");
}

#[test]
fn r2_old_cassette_loads_with_empty_sections() {
    let v = json!({"set": "GQ", "extractor": "synthetic", "items": cassette_items()});
    let c = load_cassette(&v.to_string()).expect("old cassette loads");
    assert!(c.questions.is_empty() && c.links.is_empty());
}

#[test]
fn r2_cassette_link_to_unknown_id_is_a_load_error() {
    let v = json!({"set": "GQ", "extractor": "synthetic", "items": cassette_items(),
                   "links": [assumes("e2", "nope")]});
    assert!(load_cassette(&v.to_string()).is_err());
}

// ------------------------------------------------------------------ R3

#[test]
fn r3_questions_pair_and_inferred_are_left_out_of_recall() {
    let r = run(
        json!([
            q(
                "x1",
                "gRPC or HTTP for the local API",
                &[(1, "which one is more efficient - grpc or http")]
            ),
            q("x2", "May I run the experiment", &[(4, "may I run it")]),
            q(
                "x3",
                "an invented question",
                &[(1, "this text is not in the transcript at all")]
            )
        ]),
        json!([]),
    );
    let pairs: BTreeMap<String, String> = r
        .question_pairs
        .iter()
        .map(|p| (p.extracted.clone(), p.gold.clone()))
        .collect();
    assert_eq!(pairs.get("x1").map(String::as_str), Some("QT"));
    assert_eq!(pairs.get("x2").map(String::as_str), Some("QR"));
    assert!(!pairs.contains_key("x3"));
    // 5 non-inferred golden questions, 2 recalled; QD (inferred) is not in the denominator.
    assert_eq!(r.question_recall, Some(2.0 / 5.0));
    assert_eq!(r.question_precision, Some(2.0 / 3.0));
    assert_eq!(r.missed_inferred, vec!["QD".to_string()]);
}

#[test]
fn r3_found_inferred_question_is_not_listed_as_missed() {
    let r = run(
        json!([q(
            "x1",
            "Which domain should it serve",
            &[(5, "I want it generic")]
        )]),
        json!([]),
    );
    assert!(r.missed_inferred.is_empty(), "{:?}", r.missed_inferred);
    assert_eq!(r.question_recall, Some(0.0));
    assert_eq!(r.question_precision, Some(1.0));
}

#[test]
fn r3_no_extracted_questions_gives_na_precision() {
    let r = run(json!([]), json!([]));
    assert_eq!(r.question_precision, None);
    assert_eq!(r.question_recall, Some(0.0));
}

#[test]
fn r3_items_scoring_is_unchanged_by_questions() {
    let c = cassette(
        json!([q("x1", "gRPC or HTTP", &[(4, "may I run it")])]),
        json!([]),
    );
    let r = score(&gold(), &c, &turns());
    // Facts and decisions pair as items; questions never enter `score`.
    assert_eq!(r.pairs.len(), 4);
    assert!(r.unpaired_extracted.is_empty());
}

// ------------------------------------------------------------------ R4

#[test]
fn r4_correct_merge_of_two_wordings() {
    // Pre-registered criterion 1, synthetic: both gRPC/HTTP wordings in one question.
    let r = run(
        json!([q(
            "x1",
            "gRPC or HTTP for the local API",
            &[
                (1, "which one is more efficient - grpc or http"),
                (3, "is grpc better or http+json")
            ]
        )]),
        json!([]),
    );
    assert_eq!(r.merges.correct, vec!["x1".to_string()]);
    assert!(r.merges.wrong.is_empty() && r.merges.doubtful.is_empty());
    assert_eq!(r.merge_precision, Some(1.0));
}

#[test]
fn r4_wrong_merge_lists_owners_and_flags_not_same_as() {
    let r = run(
        json!([
            q(
                "x1",
                "May I run it or name it",
                &[(4, "may I run it"), (4, "what should we call the project")]
            ),
            q(
                "x2",
                "gRPC or ship",
                &[
                    (3, "is grpc better or http json"),
                    (7, "ship it to the public world")
                ]
            )
        ]),
        json!([]),
    );
    assert!(r.merges.correct.is_empty());
    assert_eq!(r.merges.wrong.len(), 2);
    let w1 = r
        .merges
        .wrong
        .iter()
        .find(|w| w.question == "x1")
        .expect("x1 wrong");
    let mut o1 = w1.owners.clone();
    o1.sort();
    assert_eq!(o1, vec!["QN".to_string(), "QR".to_string()]);
    assert!(w1.not_same_as, "QR and QN are a not_same_as pair");
    let w2 = r
        .merges
        .wrong
        .iter()
        .find(|w| w.question == "x2")
        .expect("x2 wrong");
    assert!(!w2.not_same_as);
    assert_eq!(r.merge_precision, Some(0.0));
}

#[test]
fn r4_precision_counts_correct_over_scored() {
    let r = run(
        json!([
            q(
                "x1",
                "gRPC or HTTP",
                &[
                    (1, "which one is more efficient - grpc or http"),
                    (3, "is grpc better or http+json in this case")
                ]
            ),
            q(
                "x2",
                "run or name",
                &[(4, "may I run it"), (4, "what should we call the project")]
            ),
            q(
                "x3",
                "single wording is no merge",
                &[(7, "ship it to the public world")]
            )
        ]),
        json!([]),
    );
    assert_eq!(r.merges.correct, vec!["x1".to_string()]);
    assert_eq!(r.merges.wrong.len(), 1);
    assert_eq!(r.merge_precision, Some(0.5));
}

#[test]
fn r4_wording_of_no_golden_question_makes_the_merge_doubtful() {
    let r = run(
        json!([q(
            "x1",
            "gRPC or HTTP",
            &[
                (1, "which one is more efficient - grpc or http"),
                (6, "go with rust for the core engine")
            ]
        )]),
        json!([]),
    );
    assert_eq!(r.merges.doubtful.len(), 1);
    assert!(
        r.merges.doubtful[0].contains("x1"),
        "{:?}",
        r.merges.doubtful
    );
    assert!(r.merges.correct.is_empty() && r.merges.wrong.is_empty());
    assert_eq!(r.merge_precision, None, "nothing scored: n/a");
}

#[test]
fn r4_wording_owned_by_two_golden_questions_makes_the_merge_doubtful() {
    let r = run(
        json!([q(
            "x1",
            "run and name",
            &[
                (4, "may I run it? and what should we call the project"),
                (4, "may I run it")
            ]
        )]),
        json!([]),
    );
    assert_eq!(r.merges.doubtful.len(), 1, "{:?}", r.merges.doubtful);
    assert_eq!(r.merge_precision, None);
}

#[test]
fn r4_unlocated_wording_does_not_count_toward_a_merge() {
    // One located wording only: not a merge.
    let r = run(
        json!([q(
            "x1",
            "gRPC or HTTP",
            &[
                (1, "which one is more efficient - grpc or http"),
                (1, "words nowhere in the transcript")
            ]
        )]),
        json!([]),
    );
    assert!(
        r.merges.correct.is_empty() && r.merges.wrong.is_empty() && r.merges.doubtful.is_empty()
    );
    assert_eq!(r.merge_precision, None);
}

#[test]
fn r4_too_short_wording_belongs_to_nothing() {
    // T6 minimum match size: "grpc" alone (1 word) is not a containment of a
    // 7-word golden wording, so the merge is doubtful, not correct.
    let r = run(
        json!([q(
            "x1",
            "gRPC or HTTP",
            &[
                (1, "which one is more efficient - grpc or http"),
                (1, "grpc")
            ]
        )]),
        json!([]),
    );
    assert!(r.merges.correct.is_empty(), "{:?}", r.merges.correct);
    assert_eq!(r.merges.doubtful.len(), 1);
}

// ------------------------------------------------------------------ R5

#[test]
fn r5_direct_links_are_correct() {
    let r = run(
        json!([]),
        json!([
            assumes("e2", "e1"),
            assumes("e3", "e2"),
            assumes("e2", "ef")
        ]),
    );
    assert_eq!(r.assumes.correct.len(), 3, "{:?}", r.assumes.correct);
    assert_eq!(r.assumes_precision, Some(1.0));
}

#[test]
fn r5_chain_only_link_counts_wrong_and_is_listed() {
    let r = run(json!([]), json!([assumes("e3", "e1"), assumes("e2", "e1")]));
    assert_eq!(r.assumes.chain_only, vec!["e3->e1".to_string()]);
    assert!(r.assumes.wrong.contains(&"e3->e1".to_string()));
    assert_eq!(r.assumes.correct, vec!["e2->e1".to_string()]);
    assert_eq!(r.assumes_precision, Some(0.5));
}

#[test]
fn r5_reversed_link_is_wrong_not_chain_only() {
    let r = run(json!([]), json!([assumes("e1", "e2")]));
    assert_eq!(r.assumes.wrong, vec!["e1->e2".to_string()]);
    assert!(r.assumes.chain_only.is_empty());
    assert_eq!(r.assumes_precision, Some(0.0));
}

#[test]
fn r5_link_with_an_unpaired_end_is_unscored() {
    let v = json!({"set": "GQ", "extractor": "synthetic",
        "items": [
            {"id": "e2", "statement": "Rust for the core engine", "origin": "owner_initiated",
             "quotes": ["go with rust for the core engine"]},
            {"id": "ez", "statement": "Something invented", "origin": "owner_initiated",
             "quotes": ["text that is nowhere at all in it"]}
        ],
        "links": [assumes("e2", "ez")]});
    let c = load_cassette(&v.to_string()).expect("loads");
    let r = score_q(&gold(), &c, &turns());
    assert_eq!(r.assumes.unscored, vec!["e2->ez".to_string()]);
    assert!(r.assumes.correct.is_empty() && r.assumes.wrong.is_empty());
    assert_eq!(r.assumes_precision, None);
}

#[test]
fn r5_part_of_links_do_not_count_as_assumes() {
    let r = run(
        json!([
            q(
                "x1",
                "How do we ship it",
                &[(7, "ship it to the public world")]
            ),
            q(
                "x2",
                "Open source software or not",
                &[(7, "as open source software")]
            )
        ]),
        json!([{"from": "x2", "kind": "part_of", "to": "x1"}, {"from": "e2", "kind": "raises", "to": "e1"}]),
    );
    assert_eq!(r.assumes_precision, None);
    assert!(
        r.assumes.correct.is_empty() && r.assumes.wrong.is_empty() && r.assumes.unscored.is_empty()
    );
}

// ------------------------------------------------------------------ R6

#[test]
fn r6_part_of_precision() {
    let r = run(
        json!([
            q(
                "x1",
                "How do we ship it",
                &[(7, "ship it to the public world")]
            ),
            q(
                "x2",
                "Open source software or not",
                &[(7, "as open source software")]
            ),
            q(
                "x3",
                "gRPC or HTTP for the local API",
                &[(1, "which one is more efficient - grpc or http")]
            )
        ]),
        json!([{"from": "x2", "kind": "part_of", "to": "x1"},
               {"from": "x3", "kind": "part_of", "to": "x1"}]),
    );
    assert_eq!(r.part_of.correct, vec!["x2->x1".to_string()]);
    assert_eq!(r.part_of.wrong, vec!["x3->x1".to_string()]);
    assert_eq!(r.part_of_precision, Some(0.5));
}

#[test]
fn r6_part_of_na_without_links() {
    let r = run(json!([]), json!([]));
    assert_eq!(r.part_of_precision, None);
}

// ------------------------------------------------------------------ R7

fn verdicts(q: &QReport) -> BTreeMap<String, Verdict> {
    let t = parse_thresholds("merge_precision_min = 0.93\nassumes_precision_min = 0.85\n")
        .expect("thresholds");
    let c = cassette(json!([]), json!([]));
    let r = score(&gold(), &c, &turns());
    check_q(&r, q, &t)
}

#[test]
fn r7_merge_and_assumes_are_checked() {
    let good = run(
        json!([q(
            "x1",
            "gRPC or HTTP",
            &[
                (1, "which one is more efficient - grpc or http"),
                (3, "is grpc better or http+json in this case")
            ]
        )]),
        json!([assumes("e2", "e1")]),
    );
    let v = verdicts(&good);
    assert!(matches!(v["merge_precision_min"], Verdict::Pass));
    assert!(matches!(v["assumes_precision_min"], Verdict::Pass));

    let bad = run(
        json!([q(
            "x1",
            "run or name",
            &[(4, "may I run it"), (4, "what should we call the project")]
        )]),
        json!([assumes("e1", "e2")]),
    );
    let v = verdicts(&bad);
    assert!(matches!(v["merge_precision_min"], Verdict::Fail { .. }));
    assert!(matches!(v["assumes_precision_min"], Verdict::Fail { .. }));
}

#[test]
fn r7_na_is_not_measured_never_passed() {
    let v = verdicts(&run(json!([]), json!([])));
    assert!(matches!(v["merge_precision_min"], Verdict::NotMeasured));
    assert!(matches!(v["assumes_precision_min"], Verdict::NotMeasured));
}

#[test]
fn r7_item_metrics_still_checked() {
    let t = parse_thresholds("decision_precision_min = 0.95\n").expect("thresholds");
    let c = cassette(json!([]), json!([]));
    let r = score(&gold(), &c, &turns());
    let v = check_q(&r, &run(json!([]), json!([])), &t);
    assert!(
        matches!(v["decision_precision_min"], Verdict::Pass),
        "4 of 4 items pair"
    );
}

// ------------------------------------------- decision 077 and review (T6c)

/// Decision 077: a question quote is located only in its named turn.
#[test]
fn d077_quote_outside_its_named_turn_is_unlocated() {
    let r = run(
        json!([q(
            "x1",
            "gRPC or HTTP for the local API",
            &[(3, "which one is more efficient - grpc or http")]
        )]),
        json!([]),
    );
    assert!(
        r.question_pairs.is_empty(),
        "turn 3 does not hold the quote"
    );
    assert_eq!(r.question_precision, Some(0.0));
    let r = run(
        json!([q(
            "x1",
            "gRPC or HTTP for the local API",
            &[
                (1, "which one is more efficient - grpc or http"),
                (2, "is grpc better or http+json in this case")
            ]
        )]),
        json!([]),
    );
    assert_eq!(r.merge_precision, None, "one located wording is no merge");
}

/// Decision 077 (review H1): identical text in two turns that the golden set
/// keeps apart is a wrong merge, flagged not_same_as.
#[test]
fn d077_same_text_in_two_turns_is_a_wrong_flagged_merge() {
    let mut g = gold_json();
    g["questions"]
        .as_array_mut()
        .expect("questions")
        .push(json!(
        {"id": "QR8", "statement": "May I run the second experiment", "inferred": false,
         "wordings": [{"turn": 8, "quote": "may I run it"}]}));
    g["not_same_as"] = json!([["QR", "QN"], ["QR", "QR8"]]);
    let gold = load_gold(&g.to_string()).expect("loads");
    let c = cassette(
        json!([q(
            "x1",
            "May I run it",
            &[(4, "may I run it"), (8, "may I run it")]
        )]),
        json!([]),
    );
    let r = score_q(&gold, &c, &turns());
    assert_eq!(r.merges.wrong.len(), 1, "doubtful: {:?}", r.merges.doubtful);
    let mut owners = r.merges.wrong[0].owners.clone();
    owners.sort();
    assert_eq!(owners, vec!["QR".to_string(), "QR8".to_string()]);
    assert!(r.merges.wrong[0].not_same_as);
    assert_eq!(r.merge_precision, Some(0.0));
}

/// Decision 077 (review H1): a repeated quote is one wording, not a merge.
#[test]
fn d077_repeated_quote_is_one_wording() {
    let r = run(
        json!([q(
            "x1",
            "How do we ship it",
            &[
                (7, "ship it to the public world"),
                (7, "ship it to the public world"),
                (7, "Ship it to the public world!")
            ]
        )]),
        json!([]),
    );
    assert!(
        r.merges.correct.is_empty() && r.merges.wrong.is_empty() && r.merges.doubtful.is_empty()
    );
    assert_eq!(r.merge_precision, None);
}

/// Decision 077: a plain-string question quote is a load error.
#[test]
fn d077_plain_string_question_quote_is_a_load_error() {
    let v = json!({"set": "GQ", "extractor": "synthetic", "items": cassette_items(),
                   "questions": [{"id": "x1", "statement": "s", "quotes": ["may I run it"]}]});
    assert!(load_cassette(&v.to_string()).is_err());
}

/// Review L2: a non-boolean `inferred` is a load error, not "not inferred".
#[test]
fn review_l2_inferred_must_be_boolean() {
    let mut g = gold_json();
    g["questions"][3]["inferred"] = json!("yes");
    assert!(load_gold(&g.to_string()).is_err());
}

/// Review L3: duplicate ids are load errors in a golden set and a cassette.
#[test]
fn review_l3_duplicate_ids_are_load_errors() {
    let mut g = gold_json();
    g["questions"].as_array_mut().expect("q").push(json!(
        {"id": "QT", "statement": "again", "inferred": false,
         "wordings": [{"turn": 1, "quote": "which one is more efficient"}]}));
    assert!(load_gold(&g.to_string()).is_err(), "duplicate question");
    let mut g = gold_json();
    let d1 = g["items"][0].clone();
    g["items"].as_array_mut().expect("i").push(d1);
    assert!(load_gold(&g.to_string()).is_err(), "duplicate item");
    let mut g = gold_json();
    g["questions"][0]["id"] = json!("D1");
    assert!(
        load_gold(&g.to_string()).is_err(),
        "id both item and question"
    );

    let mut items = cassette_items();
    let e1 = items[0].clone();
    items.as_array_mut().expect("i").push(e1);
    let v = json!({"set": "GQ", "extractor": "synthetic", "items": items});
    assert!(
        load_cassette(&v.to_string()).is_err(),
        "duplicate cassette item"
    );
    let v = json!({"set": "GQ", "extractor": "synthetic", "items": cassette_items(),
                   "questions": [q("e1", "s", &[(1, "which one is more efficient")])]});
    assert!(
        load_cassette(&v.to_string()).is_err(),
        "cassette id both item and question"
    );
}

/// Review M2: a doubtful pair maps no link end, so its link is unscored.
#[test]
fn review_m2_doubtful_pair_maps_no_link_end() {
    let v = json!({"set": "GQ", "extractor": "synthetic",
        "items": [
            {"id": "e2", "statement": "Rust for the core engine", "origin": "owner_initiated",
             "quotes": ["go with rust for the core engine"]},
            // Located with D1's quote, but statement overlap 0: a doubtful pair.
            {"id": "ez", "statement": "zebra quantum", "origin": "owner_initiated",
             "quotes": ["I want it generic, not tied to payments"]}
        ],
        "links": [assumes("e2", "ez")]});
    let c = load_cassette(&v.to_string()).expect("loads");
    let items = score(&gold(), &c, &turns());
    assert!(
        items.doubtful.iter().any(|d| d.starts_with("ez")),
        "{:?}",
        items.doubtful
    );
    let r = score_q(&gold(), &c, &turns());
    assert_eq!(r.assumes.unscored, vec!["e2->ez".to_string()]);
    assert!(
        r.assumes.correct.is_empty(),
        "D2 assumes D1 must not be credited"
    );
    assert_eq!(r.assumes_precision, None);
}

/// Review L6: a part_of link that only follows a golden chain is chain_only.
#[test]
fn review_l6_part_of_chain_only() {
    let g = with(
        gold_json(),
        "part_of",
        json!([{"child": "QO", "parent": "QS"}, {"child": "QS", "parent": "QT"}]),
    );
    let gold = load_gold(&g).expect("loads");
    let c = cassette(
        json!([
            q(
                "x1",
                "Open source software or not",
                &[(7, "as open source software")]
            ),
            q(
                "x3",
                "gRPC or HTTP for the local API",
                &[(1, "which one is more efficient - grpc or http")]
            )
        ]),
        json!([{"from": "x1", "kind": "part_of", "to": "x3"}]),
    );
    let r = score_q(&gold, &c, &turns());
    assert_eq!(r.part_of.chain_only, vec!["x1->x3".to_string()]);
    assert_eq!(r.part_of_precision, Some(0.0));
}

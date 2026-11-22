//! T9 R3–R5: the simulated owner's plan (weeks, sessions, items, asks, gold labels).
//!
//! Written from `specs/T9/requirements.md` and `specs/T9/design.md` only (tests first).
//! Expected ids, categories and wordings are built in this file from the rules in R4.
//!
//! Choices beyond the spec:
//! - Shares ("with probability p %") are checked on large plans with a band of six
//!   standard deviations around the expected count (`near`). A correct plan fails
//!   such a check about twice in a billion runs.
//! - Fixed seeds are 0, 1, 2, 42, 0xDEADBEEF and `u64::MAX`, plus `support::seed()`.
//!   Seed 0 and `u64::MAX` are included on purpose: the spec excludes no seed.
//! - "Different seeds give different plans": every pair out of 20 consecutive seeds
//!   differs, and the judgements, the low-value set and the repeats each vary.
//! - Tests other than the two about `Default` write the config out in full (`base`),
//!   so a wrong `Default` fails only its own tests. `base` has 4 items per session
//!   (the default of the first version of R5); `defaults` holds the defaults of R5.
//! - `correct_pct = 200, partly_pct = 100` (a sum above 255) must not overflow.

#[path = "../properties/support/mod.rs"]
mod support;

use std::collections::{BTreeMap, BTreeSet};

use phrone_harness::owner::{Ask, Gold, Item, Judgement, Plan, PlanConfig, Session, Week, plan};

// ---------------------------------------------------------------- helpers

/// Fixed seeds, plus the one from `tests/properties/support`: fixed by default, random
/// with `PHRONE_PROPTEST_RANDOM=1`, chosen by hand with `PHRONE_PROPTEST_SEED=<u64>`.
fn seeds() -> Vec<u64> {
    let extra = support::seed();
    eprintln!("seed from support: PHRONE_PROPTEST_SEED={extra}");
    vec![0, 1, 2, 42, 0xDEAD_BEEF, u64::MAX, extra]
}

fn cats(names: &[&str]) -> Vec<String> {
    names.iter().map(|c| c.to_string()).collect()
}

/// The config most tests here start from, written out: the defaults of R5, except
/// for 4 items per session instead of 8.
fn base() -> PlanConfig {
    PlanConfig {
        weeks: 8,
        sessions_per_week: 5,
        items_per_session: 4,
        asks_per_session: 2,
        categories: cats(&["process", "api", "storage"]),
        correct_pct: 80,
        partly_pct: 10,
        low_value_pct: 10,
        repeat_pct: 50,
    }
}

/// The defaults of R5, written out (not `PlanConfig::default()`).
fn defaults() -> PlanConfig {
    PlanConfig {
        items_per_session: 8,
        ..base()
    }
}

/// A plan large enough for share checks: 10 weeks × 10 sessions × 50 items and 50 asks,
/// so 5 000 items and 4 500 asks from week 2 on.
fn large() -> PlanConfig {
    PlanConfig {
        weeks: 10,
        sessions_per_week: 10,
        items_per_session: 50,
        asks_per_session: 50,
        ..base()
    }
}

/// Every item in plan order.
fn items(p: &Plan) -> Vec<&Item> {
    p.weeks
        .iter()
        .flat_map(|w| w.sessions.iter())
        .flat_map(|s| s.items.iter())
        .collect()
}

/// Every ask in plan order, with the number of its week.
fn asks(p: &Plan) -> Vec<(usize, &Ask)> {
    p.weeks
        .iter()
        .flat_map(|w| {
            w.sessions
                .iter()
                .flat_map(move |s| s.asks.iter().map(move |a| (w.n, a)))
        })
        .collect()
}

/// The week number in an id such as `w12-s3-i4`.
fn week_of(id: &str) -> usize {
    let digits: String = id
        .strip_prefix('w')
        .unwrap_or_else(|| panic!("id {id} does not start with w"))
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    digits
        .parse()
        .unwrap_or_else(|_| panic!("id {id} has no week number"))
}

/// True when `count` out of `n` lies within six standard deviations of `n · p`.
fn near(count: usize, n: usize, p: f64) -> bool {
    let mean = n as f64 * p;
    let sd = (n as f64 * p * (1.0 - p)).sqrt();
    (count as f64 - mean).abs() <= 6.0 * sd
}

fn count_judgements(p: &Plan) -> (usize, usize, usize) {
    let of = |j: Judgement| p.gold.judgement.values().filter(|v| **v == j).count();
    (
        of(Judgement::Correct),
        of(Judgement::PartlyRight),
        of(Judgement::Wrong),
    )
}

/// Every structural rule of R3 and R4 for a plan made from `c`.
#[track_caller]
fn assert_shape(p: &Plan, c: &PlanConfig) {
    let items_per_session = if c.categories.is_empty() {
        0
    } else {
        c.items_per_session
    };

    assert_eq!(p.weeks.len(), c.weeks, "number of weeks");
    let mut n = 0_usize; // 0-based index of the item in the whole plan
    let mut session_ids = BTreeSet::new();
    let mut item_ids = BTreeSet::new();
    let mut ask_ids = BTreeSet::new();
    let mut earlier_weeks: BTreeSet<String> = BTreeSet::new();

    for (wi, week) in p.weeks.iter().enumerate() {
        let w = wi + 1;
        assert_eq!(week.n, w, "weeks are numbered from 1");
        assert_eq!(
            week.sessions.len(),
            c.sessions_per_week,
            "sessions of week {w}"
        );
        let mut this_week = Vec::new();

        for (si, session) in week.sessions.iter().enumerate() {
            let sid = format!("w{w}-s{}", si + 1);
            assert_eq!(session.id, sid, "session id");
            assert!(session_ids.insert(sid.clone()), "session id {sid} twice");

            assert_eq!(session.items.len(), items_per_session, "items of {sid}");
            for (k, item) in session.items.iter().enumerate() {
                let id = format!("{sid}-i{}", k + 1);
                assert_eq!(item.id, id, "item id");
                assert_eq!(
                    item.category,
                    c.categories[n % c.categories.len()],
                    "category of {id} (item {n} of the plan)"
                );
                assert_eq!(item.question, format!("Q[{id}]"), "question of {id}");
                assert!(item_ids.insert(id.clone()), "item id {id} twice");
                this_week.push(id);
                n += 1;
            }

            assert_eq!(session.asks.len(), c.asks_per_session, "asks of {sid}");
            for (k, ask) in session.asks.iter().enumerate() {
                let id = format!("{sid}-a{}", k + 1);
                assert_eq!(ask.id, id, "ask id");
                assert!(ask_ids.insert(id.clone()), "ask id {id} twice");
                match p.gold.repeats.get(&id) {
                    Some(item) => {
                        assert!(
                            earlier_weeks.contains(item),
                            "{id} (week {w}) repeats {item}, which is not an item of an earlier week"
                        );
                        assert_eq!(ask.wording, format!("Q[{item}] v{id}"), "repeat wording");
                    }
                    None => assert_eq!(ask.wording, format!("N[{id}]"), "new-question wording"),
                }
            }
        }
        earlier_weeks.extend(this_week);
    }

    // Exact counts.
    let sessions = c.weeks * c.sessions_per_week;
    assert_eq!(item_ids.len(), sessions * items_per_session, "item count");
    assert_eq!(ask_ids.len(), sessions * c.asks_per_session, "ask count");

    // Ids are unique across kinds too.
    let all: BTreeSet<&String> = session_ids
        .iter()
        .chain(item_ids.iter())
        .chain(ask_ids.iter())
        .collect();
    assert_eq!(
        all.len(),
        session_ids.len() + item_ids.len() + ask_ids.len(),
        "an id is used for two things"
    );

    // Gold: a judgement for every item and nothing else; the rest names plan ids only.
    let judged: BTreeSet<String> = p.gold.judgement.keys().cloned().collect();
    assert_eq!(
        judged, item_ids,
        "gold.judgement must hold exactly the plan's items"
    );
    assert!(
        p.gold.low_value.is_subset(&item_ids),
        "gold.low_value names an id that is not an item"
    );
    for ask in p.gold.repeats.keys() {
        assert!(
            ask_ids.contains(ask),
            "gold.repeats names unknown ask {ask}"
        );
    }
}

/// Configs of different shapes for the structural checks.
fn shapes() -> Vec<PlanConfig> {
    vec![
        base(),
        PlanConfig {
            weeks: 3,
            sessions_per_week: 2,
            items_per_session: 5,
            asks_per_session: 3,
            categories: cats(&["a", "b", "c", "d"]),
            repeat_pct: 100,
            ..base()
        },
        PlanConfig {
            weeks: 12,
            sessions_per_week: 1,
            items_per_session: 1,
            asks_per_session: 7,
            categories: cats(&["only"]),
            ..base()
        },
        PlanConfig {
            weeks: 2,
            sessions_per_week: 11,
            items_per_session: 13,
            asks_per_session: 0,
            categories: cats(&["x", "y"]),
            ..base()
        },
        PlanConfig {
            weeks: 1,
            repeat_pct: 100,
            ..base()
        },
    ]
}

// ---------------------------------------------------------------- R3 (plan)

#[test]
fn r3_default_plan_has_eight_weeks_of_five_sessions() {
    let p = plan(1, &PlanConfig::default());
    assert_eq!(p.weeks.len(), 8);
    for week in &p.weeks {
        assert_eq!(week.sessions.len(), 5, "week {}", week.n);
        for session in &week.sessions {
            assert_eq!(session.items.len(), 8, "{}", session.id);
            assert_eq!(session.asks.len(), 2, "{}", session.id);
        }
    }
    assert_eq!(items(&p).len(), 320);
    assert_eq!(asks(&p).len(), 80);
    assert_shape(&p, &defaults());

    // 107 items in a category, 58 needed to earn autonomy (R5, review finding 4).
    let in_category = |name: &str| items(&p).iter().filter(|i| i.category == name).count();
    assert_eq!(
        (
            in_category("process"),
            in_category("api"),
            in_category("storage")
        ),
        (107, 107, 106)
    );
}

#[test]
fn r3_sizes_follow_the_config() {
    for c in shapes() {
        for seed in seeds() {
            let p = plan(seed, &c);
            assert_eq!(p.weeks.len(), c.weeks, "{c:?}");
            for week in &p.weeks {
                assert_eq!(week.sessions.len(), c.sessions_per_week, "{c:?}");
                for session in &week.sessions {
                    assert_eq!(session.items.len(), c.items_per_session, "{c:?}");
                    assert_eq!(session.asks.len(), c.asks_per_session, "{c:?}");
                }
            }
        }
    }
}

/// An item carries an id, a category and the question it answers; an ask an id and a wording.
#[test]
fn r3_items_and_asks_carry_their_fields() {
    let p = plan(7, &base());
    for item in items(&p) {
        assert!(!item.id.is_empty());
        assert!(base().categories.contains(&item.category), "{item:?}");
        assert!(!item.question.is_empty(), "{item:?}");
    }
    for (_, ask) in asks(&p) {
        assert!(!ask.id.is_empty());
        assert!(!ask.wording.is_empty(), "{ask:?}");
    }
    assert_eq!(items(&p).len(), 160);
    assert_eq!(asks(&p).len(), 80);
}

/// Gold: a judgement for every item, low-value items, and the item behind each repeat.
#[test]
fn r3_gold_labels_cover_the_plan_and_nothing_else() {
    for c in shapes() {
        for seed in seeds() {
            let p = plan(seed, &c);
            let item_ids: BTreeSet<String> = items(&p).iter().map(|i| i.id.clone()).collect();
            let ask_ids: BTreeSet<String> = asks(&p).iter().map(|(_, a)| a.id.clone()).collect();

            let judged: BTreeSet<String> = p.gold.judgement.keys().cloned().collect();
            assert_eq!(judged, item_ids, "seed {seed} {c:?}");
            assert!(p.gold.low_value.is_subset(&item_ids), "seed {seed} {c:?}");
            for (ask, item) in &p.gold.repeats {
                assert!(ask_ids.contains(ask), "seed {seed}: unknown ask {ask}");
                assert!(item_ids.contains(item), "seed {seed}: unknown item {item}");
            }
        }
    }
}

// ---------------------------------------------------------------- R4 (shape)

/// A small plan, written out in full: 2 weeks × 2 sessions × 2 items and 1 ask, three
/// categories, every ask of week 2 a repeat.
#[test]
fn r4_a_small_plan_written_out() {
    let c = PlanConfig {
        weeks: 2,
        sessions_per_week: 2,
        items_per_session: 2,
        asks_per_session: 1,
        repeat_pct: 100,
        ..base()
    };
    let item = |id: &str, category: &str| Item {
        id: id.to_string(),
        category: category.to_string(),
        question: format!("Q[{id}]"),
    };
    let week_one = ["w1-s1-i1", "w1-s1-i2", "w1-s2-i1", "w1-s2-i2"];

    for seed in seeds() {
        let p = plan(seed, &c);

        // Week 2: both asks repeat an item of week 1.
        let repeated: Vec<String> = ["w2-s1-a1", "w2-s2-a1"]
            .iter()
            .map(|ask| {
                let item = p
                    .gold
                    .repeats
                    .get(*ask)
                    .unwrap_or_else(|| panic!("seed {seed}: {ask} must be a repeat"));
                assert!(
                    week_one.contains(&item.as_str()),
                    "seed {seed}: {ask} repeats {item}, not an item of week 1"
                );
                item.clone()
            })
            .collect();
        assert_eq!(
            p.gold.repeats.len(),
            2,
            "seed {seed}: week 1 has no repeats"
        );

        let want = vec![
            Week {
                n: 1,
                sessions: vec![
                    Session {
                        id: "w1-s1".to_string(),
                        items: vec![item("w1-s1-i1", "process"), item("w1-s1-i2", "api")],
                        asks: vec![Ask {
                            id: "w1-s1-a1".to_string(),
                            wording: "N[w1-s1-a1]".to_string(),
                        }],
                    },
                    Session {
                        id: "w1-s2".to_string(),
                        items: vec![item("w1-s2-i1", "storage"), item("w1-s2-i2", "process")],
                        asks: vec![Ask {
                            id: "w1-s2-a1".to_string(),
                            wording: "N[w1-s2-a1]".to_string(),
                        }],
                    },
                ],
            },
            Week {
                n: 2,
                sessions: vec![
                    Session {
                        id: "w2-s1".to_string(),
                        items: vec![item("w2-s1-i1", "api"), item("w2-s1-i2", "storage")],
                        asks: vec![Ask {
                            id: "w2-s1-a1".to_string(),
                            wording: format!("Q[{}] vw2-s1-a1", repeated[0]),
                        }],
                    },
                    Session {
                        id: "w2-s2".to_string(),
                        items: vec![item("w2-s2-i1", "process"), item("w2-s2-i2", "api")],
                        asks: vec![Ask {
                            id: "w2-s2-a1".to_string(),
                            wording: format!("Q[{}] vw2-s2-a1", repeated[1]),
                        }],
                    },
                ],
            },
        ];
        assert_eq!(p.weeks, want, "seed {seed}");

        let judged: Vec<&str> = p.gold.judgement.keys().map(String::as_str).collect();
        assert_eq!(
            judged,
            [
                "w1-s1-i1", "w1-s1-i2", "w1-s2-i1", "w1-s2-i2", "w2-s1-i1", "w2-s1-i2", "w2-s2-i1",
                "w2-s2-i2"
            ],
            "seed {seed}"
        );
    }
}

/// Numbering, ids, categories, questions, wordings, counts and uniqueness on every shape.
#[test]
fn r4_every_structural_rule_holds_on_every_shape_and_seed() {
    for c in shapes() {
        for seed in seeds() {
            assert_shape(&plan(seed, &c), &c);
        }
    }
}

#[test]
fn r4_weeks_sessions_items_and_asks_are_numbered_from_one() {
    let c = PlanConfig {
        weeks: 3,
        sessions_per_week: 2,
        items_per_session: 2,
        asks_per_session: 2,
        ..base()
    };
    let p = plan(3, &c);
    let week_numbers: Vec<usize> = p.weeks.iter().map(|w| w.n).collect();
    assert_eq!(week_numbers, [1, 2, 3]);
    let third = &p.weeks[2];
    let session_ids: Vec<&str> = third.sessions.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(session_ids, ["w3-s1", "w3-s2"]);
    let second = &third.sessions[1];
    let item_ids: Vec<&str> = second.items.iter().map(|i| i.id.as_str()).collect();
    assert_eq!(item_ids, ["w3-s2-i1", "w3-s2-i2"]);
    let ask_ids: Vec<&str> = second.asks.iter().map(|a| a.id.as_str()).collect();
    assert_eq!(ask_ids, ["w3-s2-a1", "w3-s2-a2"]);
}

#[test]
fn r4_all_ids_are_unique() {
    for c in shapes() {
        let p = plan(11, &c);
        let mut seen = BTreeSet::new();
        for week in &p.weeks {
            for session in &week.sessions {
                assert!(seen.insert(session.id.clone()), "{} twice", session.id);
                for item in &session.items {
                    assert!(seen.insert(item.id.clone()), "{} twice", item.id);
                }
                for ask in &session.asks {
                    assert!(seen.insert(ask.id.clone()), "{} twice", ask.id);
                }
            }
        }
        let sessions = c.weeks * c.sessions_per_week;
        assert_eq!(
            seen.len(),
            sessions * (1 + c.items_per_session + c.asks_per_session),
            "{c:?}"
        );
    }
}

/// Round-robin over all items in plan order, not restarted per session or per week.
#[test]
fn r4_categories_go_round_robin_over_the_whole_plan() {
    // 5 items per session and 3 categories: every session starts at another category.
    let c = PlanConfig {
        weeks: 2,
        sessions_per_week: 2,
        items_per_session: 5,
        asks_per_session: 0,
        categories: cats(&["process", "api", "storage"]),
        ..base()
    };
    let p = plan(5, &c);
    let got: Vec<&str> = items(&p).iter().map(|i| i.category.as_str()).collect();
    let want = [
        "process", "api", "storage", "process", "api", // w1-s1
        "storage", "process", "api", "storage", "process", // w1-s2
        "api", "storage", "process", "api", "storage", // w2-s1
        "process", "api", "storage", "process", "api", // w2-s2
    ];
    assert_eq!(got, want);
}

#[test]
fn r4_one_category_is_given_to_every_item() {
    let c = PlanConfig {
        categories: cats(&["only"]),
        ..base()
    };
    let p = plan(5, &c);
    assert_eq!(items(&p).len(), 160);
    assert!(items(&p).iter().all(|i| i.category == "only"));
}

#[test]
fn r4_an_items_question_is_q_of_its_id() {
    let p = plan(9, &base());
    assert_eq!(items(&p).len(), 160);
    for item in items(&p) {
        assert_eq!(item.question, format!("Q[{}]", item.id));
    }
    assert_eq!(p.weeks[0].sessions[0].items[0].question, "Q[w1-s1-i1]");
    assert_eq!(p.weeks[7].sessions[4].items[3].question, "Q[w8-s5-i4]");
}

#[test]
fn r4_week_one_has_no_repeats() {
    let c = PlanConfig {
        repeat_pct: 100,
        ..base()
    };
    for seed in seeds() {
        let p = plan(seed, &c);
        for (week, ask) in asks(&p) {
            if week == 1 {
                assert!(
                    !p.gold.repeats.contains_key(&ask.id),
                    "seed {seed}: {} is a repeat in week 1",
                    ask.id
                );
                assert_eq!(ask.wording, format!("N[{}]", ask.id), "seed {seed}");
            }
        }
        assert_eq!(asks(&p).iter().filter(|(w, _)| *w == 1).count(), 10);
    }
}

/// Never an item of the same week (not even of an earlier session), never a later one.
#[test]
fn r4_a_repeat_points_only_to_an_item_of_an_earlier_week() {
    let c = PlanConfig {
        weeks: 6,
        asks_per_session: 20,
        repeat_pct: 100,
        ..base()
    };
    for seed in seeds() {
        let p = plan(seed, &c);
        let known: BTreeSet<&str> = items(&p).iter().map(|i| i.id.as_str()).collect();
        let mut repeats = 0;
        for (week, ask) in asks(&p) {
            if let Some(item) = p.gold.repeats.get(&ask.id) {
                repeats += 1;
                assert!(known.contains(item.as_str()), "seed {seed}: unknown {item}");
                assert!(
                    week_of(item) < week,
                    "seed {seed}: {} (week {week}) repeats {item}",
                    ask.id
                );
            }
        }
        // 5 weeks × 5 sessions × 20 asks, all repeats.
        assert_eq!(repeats, 500, "seed {seed}");
    }
}

#[test]
fn r4_repeat_and_new_wordings() {
    for seed in seeds() {
        let p = plan(seed, &base());
        let (mut repeats, mut new) = (0, 0);
        for (_, ask) in asks(&p) {
            match p.gold.repeats.get(&ask.id) {
                Some(item) => {
                    repeats += 1;
                    assert_eq!(ask.wording, format!("Q[{item}] v{}", ask.id), "seed {seed}");
                }
                None => {
                    new += 1;
                    assert_eq!(ask.wording, format!("N[{}]", ask.id), "seed {seed}");
                }
            }
        }
        assert_eq!(repeats + new, 80, "seed {seed}");
        assert_eq!(repeats, p.gold.repeats.len(), "seed {seed}");
        // 70 asks from week 2 on at 50 %: both kinds occur.
        assert!(
            repeats > 0 && new > 10,
            "seed {seed}: {repeats} repeats, {new} new"
        );
    }
}

#[test]
fn r4_exact_item_and_ask_counts() {
    for c in shapes() {
        let p = plan(13, &c);
        let sessions = c.weeks * c.sessions_per_week;
        assert_eq!(items(&p).len(), sessions * c.items_per_session, "{c:?}");
        assert_eq!(asks(&p).len(), sessions * c.asks_per_session, "{c:?}");
        assert_eq!(
            p.gold.judgement.len(),
            sessions * c.items_per_session,
            "{c:?}"
        );
    }
}

// ---------------------------------------------------------------- R5 (seeds and shares)

#[test]
fn r5_same_seed_and_config_give_an_identical_plan() {
    for c in [base(), large()] {
        for seed in seeds() {
            let first = plan(seed, &c);
            let second = plan(seed, &c);
            assert_eq!(first, second, "seed {seed}");
            // A plan made in between does not disturb the next one.
            let _other = plan(seed.wrapping_add(1), &c);
            assert_eq!(plan(seed, &c), first, "seed {seed}");
        }
    }
}

#[test]
fn r5_different_seeds_give_different_plans() {
    let plans: Vec<Plan> = (100..120).map(|seed| plan(seed, &base())).collect();
    for i in 0..plans.len() {
        for j in i + 1..plans.len() {
            assert_ne!(plans[i], plans[j], "seeds {} and {}", 100 + i, 100 + j);
        }
    }
}

/// The seed reaches every random part: judgements, low value and repeats all vary.
#[test]
fn r5_the_seed_drives_every_gold_label() {
    let plans: Vec<Plan> = (100..120).map(|seed| plan(seed, &base())).collect();
    let judgements: BTreeSet<Vec<Judgement>> = plans
        .iter()
        .map(|p| p.gold.judgement.values().copied().collect())
        .collect();
    let low_value: BTreeSet<&BTreeSet<String>> = plans.iter().map(|p| &p.gold.low_value).collect();
    let repeats: BTreeSet<&BTreeMap<String, String>> =
        plans.iter().map(|p| &p.gold.repeats).collect();
    assert!(
        judgements.len() >= 19,
        "judgements: {} of 20",
        judgements.len()
    );
    assert!(
        low_value.len() >= 19,
        "low value: {} of 20",
        low_value.len()
    );
    assert!(repeats.len() >= 19, "repeats: {} of 20", repeats.len());
}

/// Ids, categories and questions come from the config alone.
#[test]
fn r5_the_seed_does_not_change_the_structure() {
    let structure = |p: &Plan| -> Vec<(String, Vec<Item>, Vec<String>)> {
        p.weeks
            .iter()
            .flat_map(|w| w.sessions.iter())
            .map(|s| {
                (
                    s.id.clone(),
                    s.items.clone(),
                    s.asks.iter().map(|a| a.id.clone()).collect(),
                )
            })
            .collect()
    };
    let first = structure(&plan(1, &base()));
    assert_eq!(first.len(), 40);
    for seed in seeds() {
        assert_eq!(structure(&plan(seed, &base())), first, "seed {seed}");
    }
}

#[test]
fn r5_hundred_percent_correct_gives_only_correct() {
    let c = PlanConfig {
        correct_pct: 100,
        partly_pct: 0,
        ..large()
    };
    for seed in seeds() {
        assert_eq!(
            count_judgements(&plan(seed, &c)),
            (5000, 0, 0),
            "seed {seed}"
        );
    }
}

#[test]
fn r5_hundred_percent_partly_right_gives_only_partly_right() {
    let c = PlanConfig {
        correct_pct: 0,
        partly_pct: 100,
        ..large()
    };
    for seed in seeds() {
        assert_eq!(
            count_judgements(&plan(seed, &c)),
            (0, 5000, 0),
            "seed {seed}"
        );
    }
}

#[test]
fn r5_zero_and_zero_gives_only_wrong() {
    let c = PlanConfig {
        correct_pct: 0,
        partly_pct: 0,
        ..large()
    };
    for seed in seeds() {
        assert_eq!(
            count_judgements(&plan(seed, &c)),
            (0, 0, 5000),
            "seed {seed}"
        );
    }
}

#[test]
fn r5_judgement_shares_follow_the_percentages() {
    for (correct_pct, partly_pct) in [(80_u8, 10_u8), (30, 50), (5, 5), (50, 50)] {
        let c = PlanConfig {
            correct_pct,
            partly_pct,
            ..large()
        };
        let p_correct = f64::from(correct_pct) / 100.0;
        let p_partly = f64::from(partly_pct) / 100.0;
        let p_wrong = 1.0 - p_correct - p_partly;
        for seed in seeds() {
            let (correct, partly, wrong) = count_judgements(&plan(seed, &c));
            assert_eq!(correct + partly + wrong, 5000, "seed {seed}");
            let what = format!(
                "seed {seed}, {correct_pct}/{partly_pct}: {correct} correct, {partly} partly, {wrong} wrong"
            );
            assert!(near(correct, 5000, p_correct), "{what}");
            assert!(near(partly, 5000, p_partly), "{what}");
            assert!(near(wrong, 5000, p_wrong), "{what}");
        }
    }
}

#[test]
fn r5_low_value_share_follows_the_percentage() {
    for low_value_pct in [10_u8, 40, 75] {
        let c = PlanConfig {
            low_value_pct,
            ..large()
        };
        for seed in seeds() {
            let low = plan(seed, &c).gold.low_value.len();
            assert!(
                near(low, 5000, f64::from(low_value_pct) / 100.0),
                "seed {seed}, {low_value_pct} %: {low} of 5000 low value"
            );
        }
    }
}

#[test]
fn r5_low_value_zero_and_hundred_percent() {
    for seed in seeds() {
        let none = plan(
            seed,
            &PlanConfig {
                low_value_pct: 0,
                ..large()
            },
        );
        assert!(none.gold.low_value.is_empty(), "seed {seed}");
        assert_eq!(none.gold.judgement.len(), 5000, "seed {seed}");

        let all = plan(
            seed,
            &PlanConfig {
                low_value_pct: 100,
                ..large()
            },
        );
        assert_eq!(all.gold.low_value.len(), 5000, "seed {seed}");
    }
}

/// From week 2 on each ask is a repeat with the given probability, in every week alike.
#[test]
fn r5_repeat_share_follows_the_percentage_in_every_week_from_two() {
    for repeat_pct in [50_u8, 25, 90] {
        // 500 asks per week.
        let c = PlanConfig {
            repeat_pct,
            ..large()
        };
        for seed in seeds() {
            let p = plan(seed, &c);
            let mut per_week = [0_usize; 11];
            for (week, ask) in asks(&p) {
                if p.gold.repeats.contains_key(&ask.id) {
                    per_week[week] += 1;
                }
            }
            assert_eq!(per_week[1], 0, "seed {seed}: repeats in week 1");
            for (week, repeats) in per_week.iter().enumerate().skip(2) {
                assert!(
                    near(*repeats, 500, f64::from(repeat_pct) / 100.0),
                    "seed {seed}, {repeat_pct} %: {repeats} of 500 repeats in week {week}"
                );
            }
            assert_eq!(p.gold.repeats.len(), per_week.iter().sum::<usize>());
        }
    }
}

#[test]
fn r5_repeat_zero_and_hundred_percent() {
    for seed in seeds() {
        let none = plan(
            seed,
            &PlanConfig {
                repeat_pct: 0,
                ..large()
            },
        );
        assert!(none.gold.repeats.is_empty(), "seed {seed}");
        for (_, ask) in asks(&none) {
            assert_eq!(ask.wording, format!("N[{}]", ask.id), "seed {seed}");
        }
        assert_eq!(asks(&none).len(), 5000, "seed {seed}");

        let all = plan(
            seed,
            &PlanConfig {
                repeat_pct: 100,
                ..large()
            },
        );
        // Every ask of weeks 2–10, none of week 1.
        assert_eq!(all.gold.repeats.len(), 4500, "seed {seed}");
        for (week, ask) in asks(&all) {
            assert_eq!(
                all.gold.repeats.contains_key(&ask.id),
                week >= 2,
                "seed {seed}: {}",
                ask.id
            );
        }
    }
}

/// The repeated item is drawn uniformly from all items of all earlier weeks.
#[test]
fn r5_repeat_targets_are_uniform_over_the_items_of_earlier_weeks() {
    // 4 items per week; 2 400 asks per week, all repeats from week 2 on.
    let c = PlanConfig {
        weeks: 3,
        sessions_per_week: 1,
        items_per_session: 4,
        asks_per_session: 2400,
        repeat_pct: 100,
        ..base()
    };
    for seed in seeds() {
        let p = plan(seed, &c);
        let mut hits: BTreeMap<(usize, String), usize> = BTreeMap::new();
        for (week, ask) in asks(&p) {
            if let Some(item) = p.gold.repeats.get(&ask.id) {
                *hits.entry((week, item.clone())).or_default() += 1;
            }
        }
        // Week 2 draws from the 4 items of week 1.
        for k in 1..=4 {
            let item = format!("w1-s1-i{k}");
            let n = hits.get(&(2, item.clone())).copied().unwrap_or(0);
            assert!(
                near(n, 2400, 0.25),
                "seed {seed}: week 2 hit {item} {n} times"
            );
        }
        // Week 3 draws from the 8 items of weeks 1 and 2.
        for w in 1..=2 {
            for k in 1..=4 {
                let item = format!("w{w}-s1-i{k}");
                let n = hits.get(&(3, item.clone())).copied().unwrap_or(0);
                assert!(
                    near(n, 2400, 0.125),
                    "seed {seed}: week 3 hit {item} {n} times"
                );
            }
        }
        // Nothing else was hit.
        assert_eq!(hits.len(), 12, "seed {seed}");
        assert_eq!(hits.values().sum::<usize>(), 4800, "seed {seed}");
    }
}

#[test]
fn r5_zero_weeks_gives_no_weeks() {
    let c = PlanConfig { weeks: 0, ..base() };
    for seed in seeds() {
        let p = plan(seed, &c);
        assert!(p.weeks.is_empty(), "seed {seed}");
        assert_eq!(p.gold, Gold::default(), "seed {seed}");
    }
}

#[test]
fn r5_zero_sessions_per_week_gives_weeks_without_sessions() {
    let c = PlanConfig {
        sessions_per_week: 0,
        ..base()
    };
    for seed in seeds() {
        let p = plan(seed, &c);
        let want: Vec<Week> = (1..=8)
            .map(|n| Week {
                n,
                sessions: Vec::new(),
            })
            .collect();
        assert_eq!(p.weeks, want, "seed {seed}");
        assert_eq!(p.gold, Gold::default(), "seed {seed}");
    }
}

/// No categories: sessions without items, so every ask is a new question.
#[test]
fn r5_no_categories_gives_sessions_without_items() {
    let c = PlanConfig {
        categories: Vec::new(),
        repeat_pct: 100,
        ..base()
    };
    for seed in seeds() {
        let p = plan(seed, &c);
        assert_eq!(p.weeks.len(), 8, "seed {seed}");
        for week in &p.weeks {
            assert_eq!(week.sessions.len(), 5, "seed {seed}");
            for session in &week.sessions {
                assert!(session.items.is_empty(), "seed {seed}: {}", session.id);
                assert_eq!(session.asks.len(), 2, "seed {seed}: {}", session.id);
            }
        }
        for (_, ask) in asks(&p) {
            assert_eq!(ask.wording, format!("N[{}]", ask.id), "seed {seed}");
        }
        assert_eq!(asks(&p).len(), 80, "seed {seed}");
        assert_eq!(p.gold, Gold::default(), "seed {seed}");
        assert_shape(&p, &c);
    }
}

/// No items in earlier weeks: an ask cannot be a repeat, even at 100 %.
#[test]
fn r5_without_earlier_items_every_ask_is_a_new_question() {
    let c = PlanConfig {
        items_per_session: 0,
        repeat_pct: 100,
        ..base()
    };
    for seed in seeds() {
        let p = plan(seed, &c);
        assert!(p.gold.repeats.is_empty(), "seed {seed}");
        for (_, ask) in asks(&p) {
            assert_eq!(ask.wording, format!("N[{}]", ask.id), "seed {seed}");
        }
        assert_eq!(asks(&p).len(), 80, "seed {seed}");
        assert!(items(&p).is_empty(), "seed {seed}");
        assert_shape(&p, &c);
    }
}

#[test]
fn r5_a_percentage_above_100_counts_as_100() {
    for seed in seeds() {
        let correct = plan(
            seed,
            &PlanConfig {
                correct_pct: 255,
                partly_pct: 0,
                ..large()
            },
        );
        assert_eq!(
            count_judgements(&correct),
            (5000, 0, 0),
            "seed {seed}: correct 255"
        );

        let partly = plan(
            seed,
            &PlanConfig {
                correct_pct: 0,
                partly_pct: 101,
                ..large()
            },
        );
        assert_eq!(
            count_judgements(&partly),
            (0, 5000, 0),
            "seed {seed}: partly 101"
        );

        let low = plan(
            seed,
            &PlanConfig {
                low_value_pct: 200,
                ..large()
            },
        );
        assert_eq!(low.gold.low_value.len(), 5000, "seed {seed}: low value 200");

        let repeats = plan(
            seed,
            &PlanConfig {
                repeat_pct: 150,
                ..large()
            },
        );
        assert_eq!(repeats.gold.repeats.len(), 4500, "seed {seed}: repeat 150");
    }
}

/// `correct_pct + partly_pct` above 100: correct keeps its share, partly right gets the rest.
#[test]
fn r5_correct_is_served_first_when_the_shares_exceed_100() {
    for seed in seeds() {
        let (correct, partly, wrong) = count_judgements(&plan(
            seed,
            &PlanConfig {
                correct_pct: 70,
                partly_pct: 80,
                ..large()
            },
        ));
        assert_eq!(wrong, 0, "seed {seed}: 70/80 leaves nothing for wrong");
        assert_eq!(correct + partly, 5000, "seed {seed}");
        assert!(near(correct, 5000, 0.70), "seed {seed}: {correct} correct");
        assert!(
            near(partly, 5000, 0.30),
            "seed {seed}: {partly} partly right"
        );

        let full = PlanConfig {
            correct_pct: 100,
            partly_pct: 100,
            ..large()
        };
        assert_eq!(
            count_judgements(&plan(seed, &full)),
            (5000, 0, 0),
            "seed {seed}"
        );

        // 200 + 100 does not fit in a u8: it must neither overflow nor wrap.
        let over = PlanConfig {
            correct_pct: 200,
            partly_pct: 100,
            ..large()
        };
        assert_eq!(
            count_judgements(&plan(seed, &over)),
            (5000, 0, 0),
            "seed {seed}"
        );

        // 60 + 255: partly right counts as 100 and gets what correct leaves.
        let (correct, partly, wrong) = count_judgements(&plan(
            seed,
            &PlanConfig {
                correct_pct: 60,
                partly_pct: 255,
                ..large()
            },
        ));
        assert_eq!(wrong, 0, "seed {seed}: 60/255");
        assert!(near(correct, 5000, 0.60), "seed {seed}: {correct} correct");
        assert!(
            near(partly, 5000, 0.40),
            "seed {seed}: {partly} partly right"
        );
    }
}

#[test]
fn r5_defaults_match_the_spec() {
    let d = PlanConfig::default();
    assert_eq!(d.weeks, 8);
    assert_eq!(d.sessions_per_week, 5);
    assert_eq!(d.items_per_session, 8);
    assert_eq!(d.asks_per_session, 2);
    assert_eq!(d.categories, ["process", "api", "storage"]);
    assert_eq!(d.correct_pct, 80);
    assert_eq!(d.partly_pct, 10);
    assert_eq!(d.low_value_pct, 10);
    assert_eq!(d.repeat_pct, 50);
    assert_eq!(d, defaults());
}

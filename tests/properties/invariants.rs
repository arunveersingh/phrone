//! T4 R8: invariant checks against the real core. I1 and I8 run since C1,
//! I6 since C2;
//! the rest are `#[ignore = "pending(<WP>)"]` until their WP lands, so they
//! are listed by `cargo test -- --ignored --list` and visible in the summary
//! (harness §8.4).
//! Since C1, `core_sut()` returns the real store. Calls the core does not
//! implement yet panic with `pending(<WP>)`, so a run with `--ignored` still
//! FAILS for them (pending is never a silent pass).
//!
//! Assumed seam (`phrone_harness::sut::SystemUnderTest`, object-safe):
//! ```ignore
//! pub trait SystemUnderTest {
//!     fn apply(&mut self, e: &r#gen::Event) -> Result<(), String>;
//!     fn state_digest(&self) -> [u8; 32];
//!     fn verify_chain(&self) -> Result<(), String>;
//!     fn plaintext_contains(&self, needle: &str) -> bool;
//!     fn flags(&self) -> BTreeSet<r#gen::ObjectId>;
//!     // specs/C3 R15: every object with its kind and state, in creation order.
//!     fn objects(&self) -> Vec<(models::ObjectKind, String)>;
//! }
//! ```
//! Since C3 (R15) `CoreSut` translates each generator event into the event
//! of decision 043. Since C4 (specs/C4 R17) the tests that run the core draw
//! from `r#gen::events_c4` (the C3 object kinds, every step that is an
//! event, Decision #5 and Fact #8 included); the L1 test keeps the full
//! generator.
//! Additional model helpers assumed beyond generator.rs:
//! - `ModelState::flagged(&self) -> BTreeSet<ObjectId>`: decisions currently flagged
//!   (union of Flag(x) over every changed x, formal-model §6).
//! - `ModelState::forgotten_plaintexts(&self) -> Vec<String>`: plaintext of every
//!   item forgotten so far (Wording #3, Link #5).

mod support;

use std::collections::BTreeSet;

use phrone_harness::r#gen::{self, Event, ModelState, ObjectId};
use phrone_harness::models::ObjectKind;
use phrone_harness::sut::SystemUnderTest;
use proptest::test_runner::{TestCaseError, TestRunner};

/// The real core behind the seam (C1: event store and chain; specs/C1 R8).
fn core_sut() -> Option<Box<dyn SystemUnderTest>> {
    Some(Box::new(phrone_harness::core_sut::CoreSut::new()))
}

fn sut_or_fail(wp: &str) -> Box<dyn SystemUnderTest> {
    match core_sut() {
        Some(s) => s,
        None => panic!("pending({wp}): no core SystemUnderTest implementation yet"),
    }
}

/// Sequences the C4 core can take (specs/C4 R17 switch; was `events_c3`):
/// for the C1, C2, C3 and C4 checks.
fn run(wp: &str, check: impl Fn(&[Event]) -> Result<(), TestCaseError>) {
    let _probe = sut_or_fail(wp);
    let mut runner = TestRunner::new(support::config());
    if let Err(e) = runner.run(&r#gen::events_c4(r#gen::max_events()), |evs| check(&evs)) {
        panic!("{e}");
    }
}

/// The full generator, principles, compiled files and review flags included
/// (for the L1 check only, specs/C4 R17).
fn run_all(wp: &str, check: impl Fn(&[Event]) -> Result<(), TestCaseError>) {
    let _probe = sut_or_fail(wp);
    let mut runner = TestRunner::new(support::config());
    if let Err(e) = runner.run(&r#gen::events(r#gen::max_events()), |evs| check(&evs)) {
        panic!("{e}");
    }
}

/// The model's objects as the seam reports them (R15).
fn model_objects(m: &ModelState) -> Vec<(ObjectKind, String)> {
    m.objects()
        .into_iter()
        .map(|id| {
            let o = m.get(id).expect("listed object");
            (o.kind, o.state.to_string())
        })
        .collect()
}

fn fail(msg: String) -> TestCaseError {
    TestCaseError::fail(msg)
}

// covers: I1
#[test]
fn i1_chain_integrity_after_every_event() {
    run("C1", |evs| {
        let mut sut = sut_or_fail("C1");
        let off = support::seed() as usize;
        for (i, e) in evs.iter().enumerate() {
            sut.apply(e)
                .map_err(|err| fail(format!("#{i} {e:?}: {err}")))?;
            if support::check_after(i, evs.len(), off) {
                sut.verify_chain()
                    .map_err(|err| fail(format!("I1 after #{i}: {err}")))?;
            }
        }
        Ok(())
    });
}

// covers: I8
#[test]
fn i8_replay_is_deterministic() {
    run("C1", |evs| {
        let mut a = sut_or_fail("C1");
        let mut b = sut_or_fail("C1");
        for e in evs {
            a.apply(e).map_err(|err| fail(format!("{e:?}: {err}")))?;
            b.apply(e).map_err(|err| fail(format!("{e:?}: {err}")))?;
        }
        if a.state_digest() != b.state_digest() {
            return Err(fail("I8: two folds of the same log differ".into()));
        }
        Ok(())
    });
}

// covers: I6
#[test]
fn i6_forgotten_means_gone() {
    run("C2", |evs| {
        let mut sut = sut_or_fail("C2");
        let mut model = ModelState::default();
        let off = support::seed() as usize;
        let mut gone = 0;
        for (i, e) in evs.iter().enumerate() {
            model
                .apply(e)
                .map_err(|err| fail(format!("model #{i}: {err}")))?;
            sut.apply(e)
                .map_err(|err| fail(format!("sut #{i}: {err}")))?;
            // Always right after a forget, otherwise at the sampled points.
            let forgotten = model.forgotten_plaintexts();
            let just_forgot = forgotten.len() != gone;
            gone = forgotten.len();
            // specs/C4c R6 (review): also right after an exclude or retract.
            let just_deleted = matches!(e, r#gen::Event::Delete { .. });
            if !just_forgot && !just_deleted && !support::check_after(i, evs.len(), off) {
                continue;
            }
            for p in forgotten {
                if sut.plaintext_contains(&p) {
                    return Err(fail(format!(
                        "I6 after #{i}: forgotten text still present: {p:?}"
                    )));
                }
            }
            // specs/C4c R6: only a forget destroys content; an excluded or
            // retracted decision's text is still there.
            for p in model.kept_deleted_plaintexts() {
                if !sut.plaintext_contains(&p) {
                    return Err(fail(format!(
                        "C4c R6 after #{i}: kept text of an excluded or retracted decision is gone: {p:?}"
                    )));
                }
            }
        }
        Ok(())
    });
}

/// C3 R16: after every event the core accepts exactly what the model
/// accepts, and both report the same objects and states.
// covers: I2, I3, I4, I5, I8
#[test]
fn model_agreement_real_replay_agrees_with_model() {
    run("C3", |evs| {
        let mut sut = sut_or_fail("C3");
        let mut model = ModelState::default();
        if sut.objects() != model_objects(&model) {
            return Err(fail("empty: objects differ".into()));
        }
        for (i, e) in evs.iter().enumerate() {
            let m = model.apply(e);
            let r = sut.apply(e);
            if m.is_ok() != r.is_ok() {
                return Err(fail(format!("#{i} {e:?}: model {m:?} vs core {r:?}")));
            }
            let (got, want) = (sut.objects(), model_objects(&model));
            if got != want {
                return Err(fail(format!(
                    "#{i} {e:?}: objects differ\n core:  {got:?}\n model: {want:?}"
                )));
            }
        }
        Ok(())
    });
}

/// C3 R16, the flag part; specs/C4 R19 (changed: no longer ignored, draws
/// from `events_c4` through `run`, and also compares objects and states).
// covers: I7
#[test]
fn model_agreement_flags_agree_with_model() {
    run("C4", |evs| {
        let mut sut = sut_or_fail("C4");
        let mut model = ModelState::default();
        for (i, e) in evs.iter().enumerate() {
            let m = model.apply(e);
            let r = sut.apply(e);
            if m.is_ok() != r.is_ok() {
                return Err(fail(format!("#{i} {e:?}: model {m:?} vs core {r:?}")));
            }
            let (got, want) = (sut.objects(), model_objects(&model));
            if got != want {
                return Err(fail(format!(
                    "#{i} {e:?}: objects differ\n core:  {got:?}\n model: {want:?}"
                )));
            }
            let (got, want) = (sut.flags(), model.flagged());
            if got != want {
                return Err(fail(format!(
                    "#{i} {e:?}: flags differ from model\n core:  {got:?}\n model: {want:?}"
                )));
            }
        }
        Ok(())
    });
}

// ---------------------------------------------------------------- C3 R15

fn apply_all(sut: &mut dyn SystemUnderTest, evs: &[Event]) {
    for (i, e) in evs.iter().enumerate() {
        sut.apply(e)
            .unwrap_or_else(|err| panic!("#{i} {e:?}: {err}"));
    }
}

/// R15: `objects()` reports every object with kind and state, in creation
/// order, derived states included (Question #5 here).
#[test]
fn r15_core_reports_objects_and_derived_states() {
    use phrone_harness::r#gen::LinkKind;
    let mut sut = sut_or_fail("C3");
    assert!(sut.objects().is_empty());
    let (q, d, l) = (ObjectId(0), ObjectId(1), ObjectId(2));
    apply_all(
        sut.as_mut(),
        &[
            Event::Create {
                kind: ObjectKind::Question,
                n: 1,
            },
            Event::Step { id: q, n: 2 },
            Event::Create {
                kind: ObjectKind::Decision,
                n: 1,
            },
            Event::Step { id: d, n: 2 },
            Event::Link {
                from: d,
                to: q,
                kind: LinkKind::Answers,
            },
            Event::Step { id: l, n: 2 },
        ],
    );
    let want = vec![
        (ObjectKind::Question, "Answered".to_string()),
        (ObjectKind::Decision, "Active".to_string()),
        (ObjectKind::Link, "Confirmed".to_string()),
    ];
    assert_eq!(sut.objects(), want);
    sut.verify_chain().expect("chain");
}

/// R15: the core refuses what its machine refuses (it no longer mirrors the
/// model): a rejected decision cannot be confirmed.
#[test]
fn r15_core_refuses_an_illegal_step() {
    let mut sut = sut_or_fail("C3");
    let d = ObjectId(0);
    apply_all(
        sut.as_mut(),
        &[
            Event::Create {
                kind: ObjectKind::Decision,
                n: 1,
            },
            Event::Step { id: d, n: 3 },
        ],
    );
    assert!(sut.apply(&Event::Step { id: d, n: 2 }).is_err());
    assert_eq!(
        sut.objects(),
        vec![(ObjectKind::Decision, "Rejected".to_string())]
    );
}

/// R15 / decision 043: a derived step has no event, so the core cannot take
/// one fired directly (Question #5 Open → Answered).
// covers: Question#5
#[test]
fn r15_a_derived_step_is_not_an_event() {
    let mut sut = sut_or_fail("C3");
    let q = ObjectId(0);
    apply_all(
        sut.as_mut(),
        &[
            Event::Create {
                kind: ObjectKind::Question,
                n: 1,
            },
            Event::Step { id: q, n: 2 },
        ],
    );
    assert!(sut.apply(&Event::Step { id: q, n: 5 }).is_err());
    assert_eq!(
        sut.objects(),
        vec![(ObjectKind::Question, "Open".to_string())]
    );
}

/// One core flag as generator ids: (decision, cause, seq, path).
type CoreFlag = (ObjectId, ObjectId, u64, Vec<ObjectId>);

/// The core's flags, mapped to generator ids by creation position (the
/// generator's `ObjectId(i)` is the i-th object created, as in the core).
fn core_flags(core: &phrone_harness::core_sut::CoreSut) -> Vec<CoreFlag> {
    let l = core.ledger();
    let pos: std::collections::BTreeMap<String, ObjectId> = l
        .objects()
        .into_iter()
        .enumerate()
        .map(|(i, o)| (o.id, ObjectId(i as u32)))
        .collect();
    let id = |s: &String| {
        *pos.get(s)
            .unwrap_or_else(|| panic!("flag names unknown {s}"))
    };
    l.flags()
        .into_iter()
        .map(|f| {
            (
                id(&f.decision),
                id(&f.cause),
                f.seq,
                f.path.iter().map(id).collect(),
            )
        })
        .collect()
}

/// Confirmed `assumes` links of the core, as (from, to) generator ids.
fn core_confirmed_assumes(
    core: &phrone_harness::core_sut::CoreSut,
) -> BTreeSet<(ObjectId, ObjectId)> {
    use phrone_core::objects::LinkType;
    let objs = core.ledger().objects();
    let pos = |s: &str| {
        ObjectId(
            objs.iter()
                .position(|o| o.id == s)
                .unwrap_or_else(|| panic!("link end {s} unknown")) as u32,
        )
    };
    objs.iter()
        .filter(|o| o.state == "Confirmed")
        .filter_map(|o| o.link.clone())
        .filter(|(t, _, _)| *t == LinkType::Assumes)
        .map(|(_, f, t)| (pos(&f), pos(&t)))
        .collect()
}

/// Whether event `e` is a change in model state `m` (specs/C4 §1): Decision
/// #6–#8, Fact #5 and #9; not a forget of an excluded or retracted decision (Q4, specs/C4c R3).
fn is_change(m: &ModelState, e: &Event) -> Option<ObjectId> {
    match e {
        // specs/C4c (C4 Q4, decision 049): a forget of an already excluded
        // or retracted decision (Deleted) is not a change.
        Event::Step { id, n } => m.get(*id).and_then(|o| {
            (matches!(
                (o.kind, *n),
                (ObjectKind::Decision, 6..=8) | (ObjectKind::Fact, 5 | 9)
            ) && !(o.kind == ObjectKind::Decision && o.state == "Deleted"))
                .then_some(*id)
        }),
        // specs/C4c R4 (C4 R1): exclude and retract are changes.
        Event::Delete { id, .. } => Some(*id),
        _ => None,
    }
}

/// specs/C4 R15 (I7, formal model §11), after every accepted event of a
/// generated sequence (changed: was an end-state comparison with the union
/// of the oracle over every object, which a correct propagator fails, C4
/// §10 conflict 3; now `events_c4` and no longer ignored):
/// - the flags this event raised are exactly Flag(x) for the changed x, by
///   the brute-force `flag_oracle` over the model just before derivation
///   (the model before the event: the event is a step on x itself, which
///   changes no link and no other decision); no other event raises a flag;
/// - a flag already raised is kept as it was (R4) or cleared;
/// - every raised flag's path runs from its decision to its cause over
///   `assumes` links that were Confirmed at its change;
/// - every flagged decision is in Needs review and every decision in Needs
///   review has a flag (R8).
// covers: I7
#[test]
fn i7_flags_come_only_from_confirmed_assumes() {
    run("C4", |evs| {
        let mut core = phrone_harness::core_sut::CoreSut::new();
        let mut model = ModelState::default();
        for (i, e) in evs.iter().enumerate() {
            let pre_model = model.clone();
            let pre = core_flags(&core);
            let pre_links = core_confirmed_assumes(&core);
            model
                .apply(e)
                .map_err(|err| fail(format!("model #{i}: {err}")))?;
            core.apply(e)
                .map_err(|err| fail(format!("core #{i} {e:?}: {err}")))?;
            let after = core_flags(&core);
            let key = |f: &CoreFlag| (f.0, f.1);
            let pre_keys: BTreeSet<_> = pre.iter().map(key).collect();
            let new: Vec<&CoreFlag> = after
                .iter()
                .filter(|f| !pre_keys.contains(&key(f)))
                .collect();
            for f in &after {
                if let Some(old) = pre.iter().find(|p| key(p) == key(f))
                    && old != f
                {
                    return Err(fail(format!(
                        "I7 #{i} {e:?}: a raised flag changed: {old:?} → {f:?}"
                    )));
                }
            }
            match is_change(&pre_model, e) {
                None => {
                    if !new.is_empty() {
                        return Err(fail(format!(
                            "I7 #{i} {e:?}: not a change, yet raised {new:?}"
                        )));
                    }
                }
                Some(x) => {
                    let want = r#gen::flag_oracle(&pre_model, x);
                    let raised_now: BTreeSet<ObjectId> = new.iter().map(|f| f.0).collect();
                    if let Some(bad) = new.iter().find(|f| f.1 != x || !want.contains(&f.0)) {
                        return Err(fail(format!(
                            "I7 #{i} {e:?}: flag not in Flag({x:?}) = {want:?}: {bad:?}"
                        )));
                    }
                    let with_x: BTreeSet<ObjectId> =
                        after.iter().filter(|f| f.1 == x).map(|f| f.0).collect();
                    if !want.is_subset(&with_x) {
                        return Err(fail(format!(
                            "I7 #{i} {e:?}: Flag({x:?}) = {want:?}, flagged with that cause {with_x:?} (new {raised_now:?})"
                        )));
                    }
                    for f in &new {
                        let ok_ends = f.3.first() == Some(&f.0) && f.3.last() == Some(&x);
                        let ok_steps = f.3.windows(2).all(|w| pre_links.contains(&(w[0], w[1])));
                        if !ok_ends || !ok_steps {
                            return Err(fail(format!(
                                "I7 #{i} {e:?}: path is not a confirmed assumes chain: {f:?}"
                            )));
                        }
                    }
                }
            }
            let nr: BTreeSet<ObjectId> = sut_objects_in(&core, "NeedsReview");
            let flagged: BTreeSet<ObjectId> = after.iter().map(|f| f.0).collect();
            if nr != flagged {
                return Err(fail(format!(
                    "I7 #{i} {e:?}: flagged {flagged:?} != Needs review {nr:?}"
                )));
            }
        }
        Ok(())
    });
}

/// Decisions of the core in `state`, as generator ids.
fn sut_objects_in(core: &phrone_harness::core_sut::CoreSut, state: &str) -> BTreeSet<ObjectId> {
    core.objects()
        .into_iter()
        .enumerate()
        .filter(|(_, (k, s))| *k == ObjectKind::Decision && s == state)
        .map(|(i, _)| ObjectId(i as u32))
        .collect()
}

/// specs/C4 R18: `CoreSut::flags()` returns the generator ids of the
/// decisions `Ledger::flags()` names (it no longer panics); Decision #5 and
/// Fact #8 are translated and taken by the core.
// covers: Decision#4, Decision#5, Fact#6, Fact#8, I7
#[test]
fn r18_core_sut_reports_flags_by_generator_id() {
    use phrone_harness::r#gen::LinkKind;
    let mut sut = sut_or_fail("C4");
    // 0 fact, 1 d1, 2 link d1→f, 3 d2, 4 link d2→d1, 5 d3 (unrelated).
    let (f, d1, d2) = (ObjectId(0), ObjectId(1), ObjectId(3));
    apply_all(
        sut.as_mut(),
        &[
            Event::Create {
                kind: ObjectKind::Fact,
                n: 2,
            },
            Event::Create {
                kind: ObjectKind::Decision,
                n: 1,
            },
            Event::Step { id: d1, n: 2 },
            Event::Link {
                from: d1,
                to: f,
                kind: LinkKind::Assumes,
            },
            Event::Step {
                id: ObjectId(2),
                n: 2,
            },
            Event::Create {
                kind: ObjectKind::Decision,
                n: 1,
            },
            Event::Step { id: d2, n: 2 },
            Event::Link {
                from: d2,
                to: d1,
                kind: LinkKind::Assumes,
            },
            Event::Step {
                id: ObjectId(4),
                n: 2,
            },
            Event::Create {
                kind: ObjectKind::Decision,
                n: 1,
            },
            Event::Step {
                id: ObjectId(5),
                n: 2,
            },
        ],
    );
    assert!(sut.flags().is_empty());
    apply_all(sut.as_mut(), &[Event::Step { id: f, n: 5 }]);
    assert_eq!(sut.flags(), BTreeSet::from([d1, d2]));
    assert_eq!(sut.objects()[1].1, "NeedsReview");
    // Decision #5 through the seam.
    apply_all(sut.as_mut(), &[Event::Step { id: d1, n: 5 }]);
    assert_eq!(sut.flags(), BTreeSet::from([d2]));
    assert_eq!(sut.objects()[1].1, "Active");
    // Decision #4 fired directly is refused (no event).
    assert!(
        sut.apply(&Event::Step {
            id: ObjectId(5),
            n: 4
        })
        .is_err()
    );
    // d1 reversed: f goes Unused (Fact #6), then Fact #8 through the seam.
    apply_all(sut.as_mut(), &[Event::Step { id: d1, n: 7 }]);
    assert_eq!(sut.objects()[0].1, "Unused");
    assert_eq!(sut.flags(), BTreeSet::from([d2]));
    apply_all(sut.as_mut(), &[Event::Step { id: f, n: 8 }]);
    assert_eq!(sut.objects()[0].1, "Withdrawn");
    sut.verify_chain().expect("chain");
}

// covers: I9
#[test]
#[ignore = "pending(L1 learning loops)"]
fn i9_no_self_training() {
    // Needs a seam method for `learning.updated` inputs (added with L1); until then
    // this only proves the core exists and the chain is intact under learning events.
    run_all("L1", |evs| {
        let mut sut = sut_or_fail("L1");
        for e in evs {
            sut.apply(e).map_err(|err| fail(format!("{e:?}: {err}")))?;
        }
        sut.verify_chain().map_err(fail)?;
        Err(fail(
            "pending(L1): I9 check needs a learning-inputs seam".into(),
        ))
    });
}

/// Spec 8b point 2: `CoreSut` translates Decision #8 to `decision.forgotten`:
/// the decision's plaintext and the quote of its link are gone, and the
/// link derives to Content gone (Link #5).
// covers: Decision#8, Link#5, I6
#[test]
fn spec8b_2_core_decision_8_is_the_forget_level() {
    use phrone_harness::r#gen::LinkKind;
    let mut sut = sut_or_fail("C3");
    let (q, d, l) = (ObjectId(0), ObjectId(1), ObjectId(2));
    apply_all(
        sut.as_mut(),
        &[
            Event::Create {
                kind: ObjectKind::Question,
                n: 1,
            },
            Event::Step { id: q, n: 2 },
            Event::Create {
                kind: ObjectKind::Decision,
                n: 1,
            },
            Event::Step { id: d, n: 2 },
            Event::Link {
                from: d,
                to: q,
                kind: LinkKind::Answers,
            },
            Event::Step { id: l, n: 2 },
        ],
    );
    let (pd, pl) = (ModelState::plaintext(d), ModelState::plaintext(l));
    assert!(
        sut.plaintext_contains(&pd),
        "control: live decision text found"
    );
    assert!(
        sut.plaintext_contains(&pl),
        "control: live link quote found"
    );
    apply_all(sut.as_mut(), &[Event::Step { id: d, n: 8 }]);
    assert!(!sut.plaintext_contains(&pd), "decision text gone");
    assert!(!sut.plaintext_contains(&pl), "link quote gone with its end");
    assert_eq!(
        sut.objects(),
        vec![
            (ObjectKind::Question, "Open".to_string()),
            (ObjectKind::Decision, "Deleted".to_string()),
            (ObjectKind::Link, "ContentGone".to_string()),
        ]
    );
    sut.verify_chain().expect("chain intact after forget");
}

/// Spec 8b point 3: `CoreSut` names the most recently created partner, so
/// Decision #6 with another decision is accepted by the core as by the model.
/// R22h: the other decision is confirmed first (Active).
// covers: Decision#6
#[test]
fn spec8b_3_core_names_a_partner_for_supersede() {
    let mut sut = sut_or_fail("C3");
    let d = ObjectId(0);
    apply_all(
        sut.as_mut(),
        &[
            Event::Create {
                kind: ObjectKind::Decision,
                n: 1,
            },
            Event::Step { id: d, n: 2 },
        ],
    );
    assert!(
        sut.apply(&Event::Step { id: d, n: 6 }).is_err(),
        "no other decision: refused, as in the model"
    );
    apply_all(
        sut.as_mut(),
        &[
            Event::Create {
                kind: ObjectKind::Decision,
                n: 1,
            },
            Event::Step {
                id: ObjectId(1),
                n: 2,
            },
            Event::Step { id: d, n: 6 },
        ],
    );
    assert_eq!(
        sut.objects(),
        vec![
            (ObjectKind::Decision, "Superseded".to_string()),
            (ObjectKind::Decision, "Active".to_string()),
        ]
    );
}

// ---------------------------------------------------------------- C3 R16b

/// One raw draw turned into an event that may be illegal: a creation with any
/// number, a step with any number on any id (also one past the end), or a
/// link between any ids. The kinds outside C3 are left out (spec 8c R16b).
/// specs/C4 R19 (changed): C4 steps (Decision #4, #5; Fact #6, #7, #8) are
/// no longer left out, so the core's refusal of a derived step fired
/// directly is checked against the model. Always `Some` since C4.
fn probe(m: &ModelState, (op, a, b, c): (u32, u32, u32, u32)) -> Option<Event> {
    use phrone_harness::r#gen::LinkKind;
    const KINDS: [ObjectKind; 5] = [
        ObjectKind::Decision,
        ObjectKind::Question,
        ObjectKind::Wording,
        ObjectKind::Fact,
        ObjectKind::Link,
    ];
    let n_obj = m.objects().len() as u32;
    let any_id = |x: u32| ObjectId(x % (n_obj + 2));
    let n = (b % 11) as u8; // 0..=10: includes numbers no machine has
    match op % 4 {
        0 => Some(Event::Create {
            kind: KINDS[a as usize % KINDS.len()],
            n,
        }),
        1 => Some(Event::Step { id: any_id(a), n }),
        // specs/C4c R5: exclude or retract on any id.
        2 => Some(Event::Delete {
            id: any_id(a),
            level: if b % 2 == 0 {
                r#gen::DeleteLevel::Exclude
            } else {
                r#gen::DeleteLevel::Retract
            },
        }),
        _ => Some(Event::Link {
            from: any_id(a),
            to: any_id(c),
            kind: LinkKind::ALL[b as usize % LinkKind::ALL.len()],
        }),
    }
}

/// C3 R16b: agreement in both directions. Valid generator events are
/// interleaved with random probes the model may refuse; after every event
/// the core accepts exactly what the model accepts and both report the same
/// objects and states.
// covers: I2, I3, I4, I5, Decision#4, Fact#6, Fact#7
#[test]
fn r16b_model_agreement_also_on_refused_events() {
    use proptest::prelude::*;
    let _probe = sut_or_fail("C3");
    let strat = (
        r#gen::events_c4(r#gen::max_events()),
        proptest::collection::vec(any::<(u32, u32, u32, u32)>(), 0..=r#gen::max_events()),
    );
    let mut runner = TestRunner::new(support::config());
    let result = runner.run(&strat, |(evs, raws)| {
        let mut sut = sut_or_fail("C3");
        let mut model = ModelState::default();
        let (mut refused, mut accepted) = (0usize, 0usize);
        let mut raws = raws.into_iter();
        for (i, e) in evs.iter().enumerate() {
            let probe_ev = raws.next().and_then(|r| probe(&model, r));
            for (what, ev) in probe_ev
                .iter()
                .map(|p| ("probe", p))
                .chain(std::iter::once(("event", e)))
            {
                // Accepted probes shift ids, so a generator event can land on
                // another object; since C4 every step is taken by both sides
                // or refused by both (specs/C4 R19).
                let m = model.apply(ev);
                let r = sut.apply(ev);
                if m.is_ok() != r.is_ok() {
                    return Err(fail(format!(
                        "#{i} {what} {ev:?}: model {m:?} vs core {r:?}"
                    )));
                }
                if m.is_ok() {
                    accepted += 1;
                } else {
                    refused += 1;
                }
                let (got, want) = (sut.objects(), model_objects(&model));
                if got != want {
                    return Err(fail(format!(
                        "#{i} {what} {ev:?}: objects differ\n core:  {got:?}\n model: {want:?}"
                    )));
                }
                let (got, want) = (sut.flags(), model.flagged());
                if got != want {
                    return Err(fail(format!(
                        "#{i} {what} {ev:?}: flags differ\n core:  {got:?}\n model: {want:?}"
                    )));
                }
            }
        }
        eprintln!("r16b: {accepted} accepted, {refused} refused");
        Ok(())
    });
    if let Err(e) = result {
        panic!("{e}");
    }
}

/// R16b is not vacuous: the probes include refused events and accepted ones.
#[test]
fn r16b_probes_hit_both_sides() {
    use proptest::strategy::{Strategy, ValueTree};
    let mut runner = TestRunner::new(support::config());
    let strat =
        proptest::collection::vec(proptest::prelude::any::<(u32, u32, u32, u32)>(), 64..=64);
    let (mut refused, mut accepted) = (0usize, 0usize);
    for _ in 0..8 {
        let raws = strat.new_tree(&mut runner).expect("tree").current();
        let mut model = ModelState::default();
        for r in raws {
            if let Some(ev) = probe(&model, r) {
                if model.apply(&ev).is_ok() {
                    accepted += 1;
                } else {
                    refused += 1;
                }
            }
        }
    }
    assert!(refused > 100, "refused probes: {refused}");
    assert!(accepted > 5, "accepted probes: {accepted}");
}

// ---------------------------------------------------------------- C3 §8d (R21)

/// Feed `evs` to the model and the core side by side; each must accept or
/// refuse alike (`want_ok[i]`), and both report the same objects after each.
fn agree(sut: &mut dyn SystemUnderTest, model: &mut ModelState, evs: &[(Event, bool)]) {
    for (i, (e, want_ok)) in evs.iter().enumerate() {
        let m = model.apply(e);
        assert_eq!(m.is_ok(), *want_ok, "#{i} {e:?}: model {m:?}");
        let before = sut.objects();
        let r = sut.apply(e);
        assert_eq!(r.is_ok(), *want_ok, "#{i} {e:?}: core {r:?} (model {m:?})");
        if r.is_err() {
            assert_eq!(
                sut.objects(),
                before,
                "#{i} {e:?}: refused, state unchanged"
            );
        }
        assert_eq!(sut.objects(), model_objects(model), "#{i} {e:?}: objects");
    }
}

fn create(kind: ObjectKind) -> (Event, bool) {
    (Event::Create { kind, n: 1 }, true)
}
fn step(id: u32, n: u8, ok: bool) -> (Event, bool) {
    (
        Event::Step {
            id: ObjectId(id),
            n,
        },
        ok,
    )
}

/// R21 / R18m: `CoreSut` translates Decision #8 on a Proposed and on a
/// Rejected decision to `decision.forgotten`; the core accepts it as the
/// model does, the text is gone, and a second #8 is refused by both.
// covers: Decision#8, I6
#[test]
fn r21_core_forgets_from_proposed_and_rejected() {
    let mut sut = sut_or_fail("C3");
    let mut model = ModelState::default();
    agree(
        sut.as_mut(),
        &mut model,
        &[
            create(ObjectKind::Decision), // 0: Proposed
            create(ObjectKind::Decision), // 1
            step(1, 3, true),             // 1: Rejected
        ],
    );
    let (p0, p1) = (
        ModelState::plaintext(ObjectId(0)),
        ModelState::plaintext(ObjectId(1)),
    );
    assert!(sut.plaintext_contains(&p0), "control: live text found");
    assert!(sut.plaintext_contains(&p1), "control: live text found");
    agree(
        sut.as_mut(),
        &mut model,
        &[
            step(0, 8, true),
            step(1, 8, true),
            step(0, 8, false),
            step(1, 8, false),
        ],
    );
    assert!(!sut.plaintext_contains(&p0), "Proposed: text gone");
    assert!(!sut.plaintext_contains(&p1), "Rejected: text gone");
    sut.verify_chain().expect("chain intact");
}

/// R21 / R19, updated by R22h: when the model refuses Decision #6 only
/// because every other decision is Proposed, Superseded, Rejected or
/// Deleted, `CoreSut` names the most recent one and the core refuses too.
/// With an eligible (Active) partner both accept.
// covers: Decision#6
#[test]
fn r21_core_refuses_supersede_by_an_ineligible_partner() {
    for (last, n) in [("Rejected", 3u8), ("Deleted", 8)] {
        let mut sut = sut_or_fail("C3");
        let mut model = ModelState::default();
        agree(
            sut.as_mut(),
            &mut model,
            &[
                create(ObjectKind::Decision),
                step(0, 2, true), // 0: Active
                create(ObjectKind::Decision),
                step(1, n, true), // 1: Rejected or Deleted
                step(0, 6, false),
            ],
        );
        assert_eq!(
            sut.objects()[0],
            (ObjectKind::Decision, "Active".to_string()),
            "{last}"
        );
        // R22h: a Proposed partner is not eligible (was: eligible, R19
        // reading); model and core refuse.
        agree(
            sut.as_mut(),
            &mut model,
            &[create(ObjectKind::Decision), step(0, 6, false)],
        );
        // Control: once it is confirmed (Active), both accept.
        agree(
            sut.as_mut(),
            &mut model,
            &[step(2, 2, true), step(0, 6, true)],
        );
    }
}

/// R22h: the only other decision is Proposed, so the model refuses Decision
/// #6; `CoreSut` names that Proposed decision (the R21 fallback) and the core
/// refuses too. The same with a Superseded one (reversed, #7). Fails before
/// R22 in the core: R19 accepted both.
// covers: Decision#6
#[test]
fn r22h_core_refuses_supersede_by_a_proposed_or_superseded_partner() {
    // Only other decision Proposed.
    let mut sut = sut_or_fail("C3");
    let mut model = ModelState::default();
    agree(
        sut.as_mut(),
        &mut model,
        &[
            create(ObjectKind::Decision),
            step(0, 2, true),             // 0: Active
            create(ObjectKind::Decision), // 1: Proposed
            step(0, 6, false),
        ],
    );
    assert_eq!(
        sut.objects()[0],
        (ObjectKind::Decision, "Active".to_string())
    );
    // Only other decision Superseded.
    let mut sut = sut_or_fail("C3");
    let mut model = ModelState::default();
    agree(
        sut.as_mut(),
        &mut model,
        &[
            create(ObjectKind::Decision),
            step(0, 2, true), // 0: Active
            create(ObjectKind::Decision),
            step(1, 2, true),
            step(1, 7, true), // 1: Superseded (reversed)
            step(0, 6, false),
        ],
    );
    // Needs review is eligible too; the core cannot reach it in C3 (no
    // Decision #4), so that case is checked in the model (generator.rs).
}

/// R22h: the only other question is Proposed, so the model refuses Question
/// #3; `CoreSut` names it (the R21 fallback) and the core refuses too.
/// Fails before R22 in the core. Control: once the partner is Open, both
/// accept.
// covers: Question#3
#[test]
fn r22h_core_refuses_merge_into_a_proposed_partner() {
    let mut sut = sut_or_fail("C3");
    let mut model = ModelState::default();
    agree(
        sut.as_mut(),
        &mut model,
        &[
            create(ObjectKind::Question), // 0
            create(ObjectKind::Question), // 1: Proposed
            step(0, 3, false),
            step(1, 2, true), // 1: Open
            step(0, 3, true), // 0 into 1
        ],
    );
}

/// R21 / R19: Question #3 into a Rejected question (R19), and an attempt to
/// close a two-step cycle (refused by the machine first under R22: the
/// target is Open), are refused by the model and, through the fallback
/// partner, by the core.
// covers: Question#3
#[test]
fn r21_r22_core_refuses_merge_into_rejected_and_a_cycle_attempt_by_the_machine() {
    // Into Rejected.
    let mut sut = sut_or_fail("C3");
    let mut model = ModelState::default();
    agree(
        sut.as_mut(),
        &mut model,
        &[
            create(ObjectKind::Question), // 0
            create(ObjectKind::Question), // 1
            step(1, 4, true),             // 1: Rejected
            step(0, 3, false),
        ],
    );
    // Two-step cycle: 0 into 1 (1 confirmed first, R22h), then 1 into 0.
    // With R22 closing the cycle is refused by the lifecycle first (1 is
    // Open; Question #3 starts only from Proposed), §8e "Consequence".
    let mut sut = sut_or_fail("C3");
    let mut model = ModelState::default();
    agree(
        sut.as_mut(),
        &mut model,
        &[
            create(ObjectKind::Question), // 0
            create(ObjectKind::Question), // 1
            step(1, 2, true),             // 1: Open
            step(0, 3, true),             // 0 into 1
            step(1, 3, false),            // 1 into 0: cycle
        ],
    );
    // Chain: 2 into 0 (Merged, leads to 1, not back to 2) is accepted.
    agree(
        sut.as_mut(),
        &mut model,
        &[create(ObjectKind::Question), step(2, 3, true)],
    );
}

/// R22h / specs/C4 R19: a decision in Needs review is an eligible partner
/// for Decision #6 (the C3 test above could not reach Needs review in the
/// core); model and core both accept.
// covers: Decision#4, Decision#6
#[test]
fn c4_core_supersede_by_a_needs_review_partner() {
    use phrone_harness::r#gen::LinkKind;
    let mut sut = sut_or_fail("C4");
    let mut model = ModelState::default();
    agree(
        sut.as_mut(),
        &mut model,
        &[
            (
                Event::Create {
                    kind: ObjectKind::Fact,
                    n: 2,
                },
                true,
            ), // 0: f
            create(ObjectKind::Decision), // 1
            step(1, 2, true),
            create(ObjectKind::Decision), // 2
            step(2, 2, true),
            (
                Event::Link {
                    from: ObjectId(2),
                    to: ObjectId(0),
                    kind: LinkKind::Assumes,
                },
                true,
            ), // 3
            step(3, 2, true),
            step(0, 5, true), // 2: Needs review
        ],
    );
    assert_eq!(sut.objects()[2].1, "NeedsReview");
    agree(sut.as_mut(), &mut model, &[step(1, 6, true)]);
    assert_eq!(sut.objects()[1].1, "Superseded");
    assert_eq!(sut.flags(), model.flagged());
}

// ---------------------------------------------------------------- C4c

/// specs/C4c R5 (C3 R18, [Y22.5], C4 R1, Q4): by hand, the core and the
/// model agree, event by event, on objects, states and flags through an
/// exclude (or retract) that flags a dependent and keeps the links, a
/// re-confirm, the forget of the excluded decision (links to Content gone,
/// nothing flagged) and a refused second forget; the excluded decision's
/// text is kept until the forget (R6).
// covers: Decision#8, Link#5, I6, I7
#[test]
fn c4c_r5_core_agrees_on_exclude_then_forget() {
    use phrone_harness::r#gen::{DeleteLevel, LinkKind};
    for level in [DeleteLevel::Exclude, DeleteLevel::Retract] {
        let mut sut = sut_or_fail("C4c");
        let mut model = ModelState::default();
        let (f, d1, l1, d2, l2) = (
            ObjectId(0),
            ObjectId(1),
            ObjectId(2),
            ObjectId(3),
            ObjectId(4),
        );
        let evs = [
            Event::Create {
                kind: ObjectKind::Fact,
                n: 2,
            },
            Event::Create {
                kind: ObjectKind::Decision,
                n: 1,
            },
            Event::Step { id: d1, n: 2 },
            Event::Link {
                from: d1,
                to: f,
                kind: LinkKind::Assumes,
            },
            Event::Step { id: l1, n: 2 },
            Event::Create {
                kind: ObjectKind::Decision,
                n: 1,
            },
            Event::Step { id: d2, n: 2 },
            Event::Link {
                from: d2,
                to: d1,
                kind: LinkKind::Assumes,
            },
            Event::Step { id: l2, n: 2 },
            Event::Delete { id: d1, level },
            Event::Step { id: d2, n: 5 },
            Event::Step { id: d1, n: 8 },
        ];
        let pd = ModelState::plaintext(d1);
        for (i, e) in evs.iter().enumerate() {
            model
                .apply(e)
                .unwrap_or_else(|err| panic!("{level:?} model #{i} {e:?}: {err}"));
            sut.apply(e)
                .unwrap_or_else(|err| panic!("{level:?} core #{i} {e:?}: {err}"));
            assert_eq!(
                sut.objects(),
                model_objects(&model),
                "{level:?} #{i} {e:?}: objects"
            );
            assert_eq!(sut.flags(), model.flagged(), "{level:?} #{i} {e:?}: flags");
            if i == 9 {
                assert_eq!(model.flagged(), BTreeSet::from([d2]), "{level:?}: a change");
                assert_eq!(sut.objects()[2].1, "Confirmed", "{level:?}: [Y22.5]");
                assert!(sut.plaintext_contains(&pd), "{level:?}: R6 text kept");
            }
        }
        assert_eq!(sut.objects()[1].1, "Deleted");
        assert_eq!(
            sut.objects()[2].1,
            "ContentGone",
            "{level:?}: Link #5 after forget"
        );
        assert_eq!(sut.objects()[4].1, "ContentGone");
        assert!(
            sut.flags().is_empty(),
            "{level:?}: Q4, the forget flags nothing"
        );
        assert!(!sut.plaintext_contains(&pd), "{level:?}: forgotten");
        let again = Event::Step { id: d1, n: 8 };
        assert!(
            model.apply(&again).is_err(),
            "{level:?}: model, forgotten once"
        );
        assert!(
            sut.apply(&again).is_err(),
            "{level:?}: core, forgotten once"
        );
        sut.verify_chain().expect("chain");
    }
}

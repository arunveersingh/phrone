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
//! of decision 043, so the tests that run the core draw from
//! `r#gen::events_c3` (no C4 step, no object outside C3; R14). The C4 and
//! L1 tests keep the full generator.
//! Additional model helpers assumed beyond generator.rs:
//! - `ModelState::flagged(&self) -> BTreeSet<ObjectId>`: decisions currently flagged
//!   (union of Flag(x) over every changed x, formal-model §6).
//! - `ModelState::forgotten_plaintexts(&self) -> Vec<String>`: plaintext of every
//!   item forgotten so far (Wording #3, Link #5).

mod support;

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

/// Sequences the C3 core can take (R14 switch): for C1, C2 and C3 checks.
fn run(wp: &str, check: impl Fn(&[Event]) -> Result<(), TestCaseError>) {
    let _probe = sut_or_fail(wp);
    let mut runner = TestRunner::new(support::config());
    if let Err(e) = runner.run(&r#gen::events_c3(r#gen::max_events()), |evs| check(&evs)) {
        panic!("{e}");
    }
}

/// The full generator, C4 steps included (for the C4 and L1 checks).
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
            if !just_forgot && !support::check_after(i, evs.len(), off) {
                continue;
            }
            for p in forgotten {
                if sut.plaintext_contains(&p) {
                    return Err(fail(format!(
                        "I6 after #{i}: forgotten text still present: {p:?}"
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

/// C3 R16, the flag part: waits for C4 ([Y22.2]).
#[test]
#[ignore = "pending(C4 propagator)"]
fn model_agreement_flags_agree_with_model() {
    run_all("C4", |evs| {
        let mut sut = sut_or_fail("C4");
        let mut model = ModelState::default();
        for (i, e) in evs.iter().enumerate() {
            let m = model.apply(e);
            let r = sut.apply(e);
            if m.is_ok() != r.is_ok() {
                return Err(fail(format!("#{i} {e:?}: model {m:?} vs core {r:?}")));
            }
            if sut.flags() != model.flagged() {
                return Err(fail(format!("#{i}: flags differ from model")));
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

// covers: I7
#[test]
#[ignore = "pending(C4 propagator)"]
fn i7_flags_come_only_from_confirmed_assumes() {
    run_all("C4", |evs| {
        let mut sut = sut_or_fail("C4");
        let mut model = ModelState::default();
        for (i, e) in evs.iter().enumerate() {
            model
                .apply(e)
                .map_err(|err| fail(format!("model #{i}: {err}")))?;
            sut.apply(e)
                .map_err(|err| fail(format!("sut #{i}: {err}")))?;
        }
        // Recompute Flag(x) with the brute-force oracle for every object and compare.
        let mut want = std::collections::BTreeSet::new();
        for x in model.objects() {
            want.extend(r#gen::flag_oracle(&model, x));
        }
        let got = sut.flags();
        if !got.is_subset(&want) {
            return Err(fail(format!(
                "I7: flags not justified by confirmed assumes: {:?}",
                got.difference(&want).collect::<Vec<_>>()
            )));
        }
        if got != model.flagged() {
            return Err(fail("I7: core flags differ from model".into()));
        }
        Ok(())
    });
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
/// link between any ids. C4 steps (Decision #4, #5; Fact #6, #7, #8) and the
/// kinds outside C3 are left out (spec 8c R16b). `None` when the draw lands
/// on a C4 step.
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
    match op % 3 {
        0 => Some(Event::Create {
            kind: KINDS[a as usize % KINDS.len()],
            n,
        }),
        1 => {
            let e = Event::Step { id: any_id(a), n };
            (!is_c4_step(m, &e)).then_some(e)
        }
        _ => Some(Event::Link {
            from: any_id(a),
            to: any_id(c),
            kind: LinkKind::ALL[b as usize % LinkKind::ALL.len()],
        }),
    }
}

/// Whether `e` is a C4 step (Decision #4, #5; Fact #6, #7, #8) in state `m`.
fn is_c4_step(m: &ModelState, e: &Event) -> bool {
    match e {
        Event::Step { id, n } => m.get(*id).is_some_and(|o| {
            matches!(
                (o.kind, *n),
                (ObjectKind::Decision, 4 | 5) | (ObjectKind::Fact, 6..=8)
            )
        }),
        _ => false,
    }
}

/// C3 R16b: agreement in both directions. Valid generator events are
/// interleaved with random probes the model may refuse; after every event
/// the core accepts exactly what the model accepts and both report the same
/// objects and states.
// covers: I2, I3, I4, I5
#[test]
fn r16b_model_agreement_also_on_refused_events() {
    use proptest::prelude::*;
    let _probe = sut_or_fail("C3");
    let strat = (
        r#gen::events_c3(r#gen::max_events()),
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
                // another object; C4 steps stay out on both sides.
                if is_c4_step(&model, ev) {
                    continue;
                }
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

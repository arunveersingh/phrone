//! T4 R8: invariant checks against the real core. I1 and I8 run since C1;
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
//! }
//! ```
//! Additional model helpers assumed beyond generator.rs:
//! - `ModelState::flagged(&self) -> BTreeSet<ObjectId>`: decisions currently flagged
//!   (union of Flag(x) over every changed x, formal-model §6).
//! - `ModelState::forgotten_plaintexts(&self) -> Vec<String>`: plaintext of every
//!   item forgotten so far (Wording #3, Link #5).

mod support;

use phrone_harness::r#gen::{self, Event, ModelState};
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

fn run(wp: &str, check: impl Fn(&[Event]) -> Result<(), TestCaseError>) {
    let _probe = sut_or_fail(wp);
    let mut runner = TestRunner::new(support::config());
    if let Err(e) = runner.run(&r#gen::events(r#gen::max_events()), |evs| check(&evs)) {
        panic!("{e}");
    }
}

fn fail(msg: String) -> TestCaseError {
    TestCaseError::fail(msg)
}

// covers: I1
#[test]
fn i1_chain_integrity_after_every_event() {
    run("C1", |evs| {
        let mut sut = sut_or_fail("C1");
        for (i, e) in evs.iter().enumerate() {
            sut.apply(e)
                .map_err(|err| fail(format!("#{i} {e:?}: {err}")))?;
            sut.verify_chain()
                .map_err(|err| fail(format!("I1 after #{i}: {err}")))?;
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
#[ignore = "pending(C2 forget)"]
fn i6_forgotten_means_gone() {
    run("C2", |evs| {
        let mut sut = sut_or_fail("C2");
        let mut model = ModelState::default();
        for (i, e) in evs.iter().enumerate() {
            model
                .apply(e)
                .map_err(|err| fail(format!("model #{i}: {err}")))?;
            sut.apply(e)
                .map_err(|err| fail(format!("sut #{i}: {err}")))?;
            for p in model.forgotten_plaintexts() {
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

#[test]
#[ignore = "pending(C3 objects and replay)"]
fn model_agreement_real_replay_agrees_with_model() {
    run("C3", |evs| {
        let mut sut = sut_or_fail("C3");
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

// covers: I7
#[test]
#[ignore = "pending(C4 propagator)"]
fn i7_flags_come_only_from_confirmed_assumes() {
    run("C4", |evs| {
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
    run("L1", |evs| {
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

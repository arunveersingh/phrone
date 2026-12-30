# 082 — Linker (E1d): what it proposes, how, when, where it goes, and its bar

**Date:** 2026-12-30
**Origin:** the owner, answering Y53: "okay with your recommendation" (option A on all five points).
**Amends:** 060 §3 (mode none now has a rules pass for exact wording matches).
**Serves:** decisions 030 (question model), 031 (facts), 060 §1 (E1d), 065 (owner route; a question is required at confirm), 071 (local model scope), 044 and `evals/thresholds.toml` (G3 bars); K1 builds on it.

## Context
Decisions 030, 031 and 060 say the linker proposes `same_as` and `assumes` links, scored on G3, but not how. No extractor proposes questions today: the owner picks or writes the question at review (R1a).

## Decision
1. **What it proposes.** For each new candidate decision, a suggested question: an existing Open or Answered question of the same store when meaning and scope match (an `answers` link, and the instance wording as `same_as`), else a new wording, marked `inferred` when never asked aloud; and `assumes` links to confirmed decisions and facts of the same store. No `part_of` trees and no links between two unconfirmed candidates in E1d.
2. **How.** The local model (E1b's runtime, loopback only, it only proposes), checked as E1b checks: every target must exist in the store, every quote is located in its turn by the eval rules. Plus a rules pass in mode none for an exact normalised wording match only.
3. **When.** Inside `phrone extract`, after the candidates, on the writer thread; `--no-link` turns it off.
4. **Where it goes.** Proposals with the existing events (`question.recorded`, `link.proposed`, actor Phrone), never confirmed automatically. R1a's review shows the suggested question first at confirm, and gains confirm and reject for a proposed `assumes` link (owner route, Touch ID as today).
5. **Bar.** G3 is scored in the eval report (question recall; merge precision ≥ 0.93; `assumes` precision ≥ 0.85; `evals/thresholds.toml` unchanged) on a cassette the owner records once with the local model. The bars are reported, not gating, until dogfooding (as mode none in E1a); a miss is listed.

6. **Y55 (owner, 2026-12-30: "option A accepted").**
   - G3 `assumes` precision: the eval recorder treats each earlier candidate of the same transcript as confirmed, window by window (no golden labels used); this changes how the eval runs, not what the product does.
   - A candidate already linked by the rules pass in mode none is not revisited by a later model run; documented, revisited with K1 if it matters in daily use. No new event type.
   - Settled in the spec, within this decision: G3's facts are not link targets (E1d proposes no facts); the rules pass matches question sentences of the proposal turn and the owner turn before it; an `assumes` link cannot be confirmed before its decision; every `assumes` proposal carries a quote.

## Consequences
- E1d's spec follows these five points; the owner records one G3 cassette with the local model (an owner-run step, as in E1b).
- Options B and C on each point are not taken.

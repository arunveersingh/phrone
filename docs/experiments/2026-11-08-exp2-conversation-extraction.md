# Experiment 2 — Can decisions be recovered from a conversation?

**Date:** 2026-11-08 · **Decision:** 027 · **Owner approval:** "run it"

## Setup
- **Input:** the session-2 conversation only: 24 owner messages + the assistant's visible replies. Tool inputs and file contents stripped, so the decision files themselves were not visible.
- **Extractor:** a fresh Claude sub-agent with no project context, told to read only that file and list every decision the owner made or approved, with alternatives, reason, evidence quote and confidence.
- **Answer key:** decisions 008–027 (20 items), frozen before scoring (sha256 `179cec50b0a6d260…`).
- **Pass:** recall ≥ 80% and precision ≥ 80%.

## Result: PASS on this transcript

| Measure | Result |
|---|---|
| Recall (key decisions found) | **20 / 20 = 100%** |
| Extracted items | 23 |
| Matching the key | 20 |
| Real owner decisions not in the key | 3 (phasing to keep Phase 1 small; no version bump before release; register names later) |
| Wrong (not a decision) | **0** → precision 100% (87% if only the key counts) |
| Reversals noticed | yes: v0.1 bump rejected; schema freeze later paused |

Raw output: `2026-11-08-exp2-extracted-raw.md`.

## What it got notably right
- Bulk approvals ("a", "I'm okay with your recommendations") correctly expanded into the individual decisions they approved.
- It separated what the owner approved from details the assistant added only when writing the decision down (the 5% random-ask rate, voiding approvals when scripts change, the integrity-claim wording), marking those low or medium confidence. That distinction matters for provenance.
- It excluded artifact requests (page, zip, commits) and unapproved assistant proposals.

## Why this is an upper bound, not proof
1. **Labelled transcript.** The assistant's replies named and numbered the decisions ("Recorded 016–021 …", tables of decisions). Ordinary coding conversations don't, so this was the easy case.
2. **Mostly approvals.** Most decisions were proposed by the assistant and approved by the owner. A ledger must tell **owner-originated** judgment (e.g. "training must be possible", "mine the codebase", "don't bump the version") from **rubber-stamped** recommendations, or it learns the assistant's judgment, not the owner's (red-team F6).
3. One session, one owner.

## Implications for the design
- Conversations are a viable capture source, and much richer than permission prompts (Exp 1: 6 human decisions a week vs 20+ in one conversation).
- New provenance distinction needed: `origin: owner_initiated | owner_approved_proposal`, with approved proposals weighted lower for learning the owner's judgment.
- Extraction keeps the evidence quote next to every candidate (already decided for miners).

## Next
Exp 2b, the hard case: run the same extractor on a transcript where the assistant did not label decisions (e.g. the session-1 transcript, ground truth decisions 001–007; owner consent needed), then make the scope decision.

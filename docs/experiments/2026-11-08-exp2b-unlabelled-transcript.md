# Experiment 2b — Decision extraction on an unlabelled transcript

**Date:** 2026-11-08 · **Decision:** 027 · **Owner approval:** "run"

## Setup
Same blind extractor as Exp 2, on the session-1 conversation (23 owner messages; only one numbered decision label in about 66k characters; the word "decision" appears 111 times because the project is about decisions). It also had to tag each decision `owner_initiated` or `owner_approved_proposal`.
Answer key: decisions 001–007 + project name Phrone (sha256 `164f939bdb1d9a95…`).

## Result

| Key item | Found? | Extractor's view |
|---|---|---|
| 001 Generic, not payments | ✓ D3 | owner-initiated ("I wnat it generic") |
| 002 Trace is substrate, engine is product | ✓ D5 (+ D4 reframed) | owner-initiated |
| 003 Ship publicly as open source | ✓ D2, D6 | owner-initiated |
| 004 UI is the product | ✓ D7 (+ D1 Rust) | UI owner-initiated; **Tauri + daemon judged assistant-proposed, never approved** |
| 005 CRUD via appended events, 3-level delete | ◐ D8 | requirement (view / filter / add / delete) owner-initiated; **append-only and the three delete levels judged never approved** |
| 006 Reuse standards; trace is not differentiation | ✗ | **judged assistant recommendation, never approved** |
| 007 Embeddable engine, multi-principal | ✓ D11, D12 | owner-initiated correction; Apache-2.0, multi-principal, SDKs judged assistant-derived |
| Name: Phrone | ✓ D14 | delegated to the assistant; never explicitly confirmed |

- **Recall:** 6 of 8 fully, 1 partly, 1 missed → **75–88%**.
- **Precision:** 14 items, none wrong; 3 are process decisions (resume workflow, competitor survey first, git), so **79–100%** depending on whether process counts.
- **Origin tagging:** 10 owner-initiated, 4 approved proposals, with evidence quotes.

## The important finding
The "misses" are not extraction errors. On inspection, the decision log itself records things **the assistant decided and wrote down without explicit owner approval**: 006 entirely, the mechanism half of 005, the stack in 004 and the consequences of 007. The extractor refused to credit the owner with them, which is exactly the behaviour a judgment ledger needs.

So:
1. Extraction from unlabelled conversation works well enough (pass on the owner's own decisions).
2. **Our own decision log mixes owner judgment with assistant judgment.** That is red-team F6 happening to us. Every decision needs an `origin` and an approval reference, and assistant-authored items need explicit owner confirmation.

## Verdict
**PASS** for the conversation-capture premise. Combined with Exp 1 (permission prompts carry ~no judgment), the evidence favours a **judgment ledger first**: capture decisions from conversations and decision docs, tag origin, owner confirms, principles, AGENTS.md / CLAUDE.md. The act/ask engine is deferred.

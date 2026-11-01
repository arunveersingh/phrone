# Personal Decision Engine — Living Plan

> Read this first in every session. Update the **Status** block before closing a session (`/checkpoint`).

## Vision (one paragraph)

An open-source, local-first desktop app that learns *how its owner decides* from their own agent interactions, then acts on their behalf where confident and asks where not. It generalizes from the circumstances of past decisions to inspectable text principles, never from exact matches alone. Every decision and every agent action is recorded in an append-only, verifiable trace, so the owner can always see why the agent did something and prove the agent never rewrote history. Everything a user does happens in the UI.

Positioning: platform vendors own fact/preference memory for their own agent. This is **judgment infrastructure for everyone else's agents**: an embeddable engine any agent builder plugs in so their agent learns how its principal (a person, a team, a business) decides. The desktop app is the reference client; the engine, record format and SDKs are the product. "Vendors ship memory for their agent. We ship judgment for everyone else's."

## Non-goals

- Not an agent framework or agent loop
- Not an observability platform (complements OpenTelemetry, does not replace it)
- Not a general policy engine (Cedar/OPA territory)
- Not hardware attestation (Linux Foundation TRACE territory)
- Not payments-specific; generic by design

## Architecture (agreed)

```
┌──────────────────────────────────────────────────────┐
│  Desktop UI (Tauri)  │  CLI (dev only)  │  Adapters  │   ← all clients
└──────────────┬───────────────┬─────────────────┬─────┘
               │        local API (stable contract)      │
┌──────────────▼─────────────────────────────────▼─────┐
│  Core daemon (Rust)                                    │
│   ├─ Decision trace store (append-only, hash-linked)   │
│   ├─ Policy engine (principles, similarity, abstain)   │
│   ├─ Autonomy gate (stakes × confidence → act/ask)     │
│   └─ Crypto (per-decision keys, signing, anchoring)    │
└────────────────────────────────────────────────────────┘
```

Core is an embeddable Rust library first, daemon/sidecar second. Multi-principal from v0 (`principal` + `observer` on every record). SDKs (Python, TypeScript) are first-class. License Apache-2.0 throughout.

Two contracts everything hangs off: **the decision-record schema** and **the API**. Draft both before any other code.

## Design commitments

- Local-first; sync is opt-in and encrypted
- Model-agnostic; user brings their own LLM (cloud or local)
- Zero-history cold start: observe and ask, earn autonomy over time
- Principles are editable text with confidence + evidence links
- Stakes gating: irreversible/external actions always ask until the user lowers the bar per category
- Append-only trace: add/amend/exclude/retract/forget are all appended events; working set derived by replay
- Forget = destroy per-decision encryption key (crypto-shredding); chain stays verifiable
- Reuse in-toto/DSSE for envelopes and signing; anchoring designed in from the start, not bolted on
- Emit from where frameworks already instrument (OpenTelemetry) where possible
- Developer hook: deterministic replay of an agent run from the trace
- **Durability rule:** format, verification and UI are the moat; the intelligence layer is thin and swappable; adapters are expected to churn yearly (see `docs/strategy/2026-11-02-durability-to-2030.md`)

## Required UI screens

1. Onboarding (storage location, model provider, which agents to observe)
2. Connections (adapters on/off, one-click install into Claude Code / MCP servers, what each can and cannot see)
3. Decisions feed (browse, search, filter by topic/project/time/stakes/decider/override/outcome/source/principle; saved views)
4. Decision detail (full context, agent reasoning, linked principles; amend / exclude / retract / forget)
5. Add decision (backfill, correction; hypotheticals route to Principles)
6. Principles (text, confidence, supporting decisions; edit/merge/split/delete/pin/always-ask)
7. Pending questions (answering is a capture event)
8. Autonomy controls (per category: act / act+notify / ask; warnings when lowering)
9. Explanations (for any agent action: which principles, which past decisions)
10. Settings (provider, storage, encryption, export/import, backup, full delete)
11. Health (daemon status, adapters connected, counts, last re-derivation)

## Roadmap

### Phase 0 — Foundations
- [x] Project name: **Phrone** (from phronesis, practical wisdom; free on crates.io, npm, PyPI, phrone.dev; alternatives checked: Sententia, Volitio, Decidere; Arbitrium rejected — RAT malware association)
- [x] Competitor survey → `docs/research/2026-11-02-competitor-survey.md` (verdict: trace layer is competitive, judgment-memory gap is unclaimed)
- [x] Decision-point schema v0 draft → `spec/decision-record-v0.md` (16 event kinds, provenance→admissibility table, replay rules)
- [ ] JSON Schema for v0 (`spec/schema/decision-record.v0.schema.json`), generated from or alongside Rust types
- [ ] Local API v0 sketch (daemon ↔ UI/CLI/adapters)
- [x] Decide: in-toto predicate type vs own envelope → in-toto/DSSE/JCS/Ed25519, Rekor/SCITT anchoring (decision 006)
- [x] Read build-your-users-mind and Honcho source → `docs/research/2026-11-02-{build-your-users-mind,honcho}-notes.md`
- [x] Claude Code hooks as capture/act surface → `docs/research/2026-11-02-claude-code-hooks-as-capture-surface.md`
- [x] `git init` this folder (2026-11-02)

### Phase 1 — Dogfood capture (target: 2–3 weeks of real data)
- [ ] Rust core as a library crate: append-only store, canonical serialization, hash chain, per-decision keys, principal scoping
- [ ] Python SDK (PyO3) and TypeScript SDK (napi-rs) thin bindings over the core, with one emit-and-verify example each
- [ ] Claude Code adapter via PreToolUse hooks: capture decision points (permission prompts, AskUserQuestion answers, plan approvals); hook can return allow/deny/ask/defer, so it is also the act/ask surface
- [ ] Tauri shell with Decisions feed + Decision detail only
- [ ] Use it daily; log schema gaps in `docs/decisions/schema-gaps.md`

### Phase 2 — Engine v0
- [ ] Principle extraction (Inverse Constitutional AI style: propose → cluster → keep principles that reconstruct past choices; confidence = predictive accuracy)
- [ ] Similarity: embedding kNN over past decisions; agreement-rate among neighbours as confidence
- [ ] Abstention: act only when one action is accepted under all admissible principles, else ask; calibrated threshold
- [ ] Calibration: Brier-score predictions vs actual decisions; surface in Health
- [ ] Principles screen, Pending questions screen
- [ ] Re-derivation on add/amend/delete, showing affected principles

### Phase 3 — Autonomy
- [ ] Stakes classification per decision category
- [ ] Autonomy controls screen; levels operator / collaborator / consultant / approver / observer per category
- [ ] Explanations screen
- [ ] Override capture as strong signal; principle revision/split

### Phase 4 — Hardening
- [ ] Anchoring (transparency log or timestamp authority)
- [ ] Retract / forget flows end to end
- [ ] Export / import / full delete
- [ ] Settings + Health screens, onboarding polish

### Phase 5 — Public release
- [ ] README with positioning (judgment memory, user-owned, portable)
- [ ] Schema spec published as a standalone document
- [ ] Second adapter (MCP server middleware via rmcp)
- [ ] Embeddable review components / white-label admin for embedders
- [ ] First embedder: one business tacit-policy problem with a real user
- [ ] Verifier CLI for third parties

## Open questions

- Domain: phrone.dev is free, phrone.ai is taken
- First LLM provider for principle extraction during dogfooding
- Tauri vs Electron: confirm Tauri webview is sufficient for the feed/filter UX
- How to represent "stakes" so it is learnable but safe by default
- Whether hypotheticals should carry lower confidence than observed decisions
- Import/export compatibility with Tracekit .tkb bundles and TRACE Trust Records: worth it for v1?

## Decisions log

See `docs/decisions/` for one file per decision. Summary:

| Date | Decision |
|------|----------|
| 2026-11-02 | Generic, not payments-specific |
| 2026-11-02 | Trace library is substrate; the decision engine is the product |
| 2026-11-02 | Ship publicly as open source |
| 2026-11-02 | UI is the product; every action and config from the UI; Rust daemon + Tauri |
| 2026-11-02 | Decision CRUD via appended events; three-level delete (exclude/retract/forget) |
| 2026-11-02 | Trace layer is compatibility not differentiation; reuse in-toto/DSSE/JCS/Ed25519, Rekor/SCITT, OTel; the engine is the bet |
| 2026-11-02 | Engine is embeddable infrastructure for other agents; multi-principal; SDKs first-class; Apache-2.0; desktop app is the reference client |

## Status

**Last updated:** 2026-11-02 (end of session 1)
**Phase:** 0 — Foundations. Remaining: API v0 sketch, JSON Schema, project name.
**Done this session:** Vision → embeddable multi-principal judgment infrastructure; architecture; design commitments incl. durability rule; 11 UI screens; append-only decision CRUD; plan + /resume + /checkpoint; competitor survey (3 threads); Claude Code hooks capture analysis; deep reads of build-your-users-mind and Honcho; decision-record schema v0 draft; decisions 001–007; git initialized, first commit 7255753.
**Next action:** API v0 sketch (`spec/api-v0.md`): public, versioned surface for embedders, UI, CLI and adapters — emit, query, predict, decide, principles CRUD, autonomy policy, verify. Then JSON Schema from the Rust types. Register phrone.dev and crates/npm/PyPI names.
**Blockers:** None. Open questions: spec §9 and the Open questions section above.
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
│   ├─ Crypto (per-decision keys, signing, anchoring)    │
│   └─ Derived indexes: full-text, vector, graph         │
│      (rebuilt from the chain, local, disposable)       │
└────────────────────────────────────────────────────────┘
```

Core is an embeddable Rust library first, daemon/sidecar second. Multi-principal from v0 (`principal` + `observer` on every record). SDKs (Python, TypeScript) are first-class. License Apache-2.0 throughout.

Two contracts everything hangs off: **the decision-record schema** and **the API**. Draft both before any other code.

## Design commitments

- Local-first; sync is opt-in and encrypted
- Model-agnostic; user brings their own LLM. Modes per job: none / local / cloud / hybrid; default local or none; cloud opt-in with cost preview and cap (decision 014)
- `decide()` never calls an LLM. With no LLM at all, Phrone still records, verifies, enforces and compiles; an LLM adds learning (decision 014)
- Semantic data (vectors, graph) is a derived, rebuildable, local index, never the source of truth; forget purges it (decision 015)
- Zero-history cold start: observe and ask, earn autonomy over time; mine existing codebases for candidate decisions, which count only after the owner confirms them (decision 013)
- Principles compile to whatever each AI tool reads (skills, steering, rules, AGENTS.md) and to training datasets; live via hooks/MCP where possible (decision 013)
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
- [ ] Operation catalog (`spec/api/operations.v0.json`): every API operation once, JSON Schema in/out (decision 010)
- [x] Transport, typed-only embedders, training, mining + compiling decided and folded into v0 specs (decisions 010–013, `spec/miners-and-compilers-v0.md`)
- [x] Local API v0 sketch → `spec/api-v0.md` (HTTP+JSON on UDS, role-bound provenance, fail-safe `decide`, 150 ms budget)
- [x] Decide: in-toto predicate type vs own envelope → in-toto/DSSE/JCS/Ed25519, Rekor/SCITT anchoring (decision 006)
- [x] Read build-your-users-mind and Honcho source → `docs/research/2026-11-02-{build-your-users-mind,honcho}-notes.md`
- [x] Claude Code hooks as capture/act surface → `docs/research/2026-11-02-claude-code-hooks-as-capture-surface.md`
- [x] `git init` this folder (2026-11-02)

### Phase 0.5 — Prove it first (decision 027; red team `docs/reviews/2026-11-08-red-team.md`)
- [x] Exp 1 · transcript replay → **FAIL** for permission prompts: 6 human decisions out of 1,118 in ~1 week, auto mode (`docs/experiments/2026-11-08-exp1-transcript-replay.md`)
- [x] Exp 2 · conversation decision extraction → **PASS** on a labelled transcript: recall 20/20, 0 wrong (`docs/experiments/2026-11-08-exp2-conversation-extraction.md`); upper bound only
- [x] Exp 2b · unlabelled transcript → **PASS**: 6/8 key items fully, 1 partly; 0 wrong; misses were assistant-authored decisions never approved by the owner (`docs/experiments/2026-11-08-exp2b-unlabelled-transcript.md`)
- [ ] Audit decisions 001–027 for origin (owner-initiated / approved proposal / assistant-only) and get owner confirmation for assistant-only ones
- [ ] Exp 3 · one weekend of principle extraction: ≥ 5 new principles accepted unedited, review ≤ 10 min
- [ ] Exp 4 · miner + AGENTS.md script shown to 5 developers: 3 of 5 keep the file after a week
- [ ] Exp 5 · 5 embedder conversations: 2 agree to a shadow run
- [ ] Scope decision after Exp 2b: full act/ask engine vs judgment ledger first
- [ ] Threat model `docs/security/threat-model.md` (decision 026)
- [ ] Evaluation spec: baselines, time-split held-out data, coverage at fixed precision (red team F7)

### Phase 1 — Dogfood capture (on hold until the scope decision) (target: 2–3 weeks of real data)
- [ ] Rust core as a library crate: append-only store, canonical serialization, hash chain, per-decision keys, principal scoping
- [ ] Python SDK (PyO3) and TypeScript SDK (napi-rs) thin bindings over the core, with one emit-and-verify example each
- [ ] Claude Code adapter via PreToolUse hooks: capture decision points (permission prompts, AskUserQuestion answers, plan approvals); hook can return allow/deny/ask/defer, so it is also the act/ask surface
- [ ] Engine worker job queue (batch jobs: repo scans, dedupe, later extraction and compiles)
- [ ] Tauri shell with Decisions feed + Decision detail + Candidates review (confirm / edit / reject)
- [ ] Full-text index (derived, rebuilt by replay); LLM provider interface with none / local / cloud modes (decisions 014, 015)
- [ ] Use it daily; log schema gaps in `docs/decisions/schema-gaps.md`
- [ ] Miner v0: ADRs/docs + existing agent rule files → candidates (spec/miners-and-compilers-v0.md)

### Phase 2 — Engine v0
- [ ] Git-history and PR-review miners (conflict detection against ADRs)
- [ ] Compilers v0: AGENTS.md, CLAUDE.md, Cursor rules, Kiro steering (diff + apply, header, `artifacts.compiled`)
- [ ] Principle extraction (Inverse Constitutional AI style: propose → cluster → keep principles that reconstruct past choices; confidence = predictive accuracy)
- [ ] Vector index with a small local embedding model (decision 015); similarity kNN over past decisions, agreement-rate among neighbours as confidence; dedup of mined candidates; semantic search
- [ ] Abstention: act only when one action is accepted under all admissible principles, else ask; calibrated threshold
- [ ] Calibration: Brier-score predictions vs actual decisions; surface in Health
- [ ] Principles screen, Pending questions screen
- [ ] Re-derivation on add/amend/delete, showing affected principles

### Phase 3 — Autonomy
- [ ] Stakes classification per decision category
- [ ] Autonomy controls screen; levels operator / collaborator / consultant / approver / observer per category
- [ ] Explanations screen, backed by a graph index (decision → principle → evidence → source → artifact); impact preview before edits and forget
- [ ] Override capture as strong signal; principle revision/split
- [ ] Skills compiler (procedures) and permissions compiler (approvals); round-trip detection of hand edits to generated files

### Phase 4 — Hardening
- [ ] Anchoring (transparency log or timestamp authority)
- [ ] Retract / forget flows end to end
- [ ] Export / import / full delete
- [ ] Training dataset export: consent policy, projections (sft / preference / classification / eval), signed manifest, lineage, forget-after-export warnings (decision 012, spec/api-v0.md §8)
- [ ] Settings + Health screens, onboarding polish

### Phase 5 — Public release
- [ ] README with positioning (judgment memory, user-owned, portable)
- [ ] Schema spec published as a standalone document
- [ ] Second adapter (MCP server middleware via rmcp)
- [ ] Live principles MCP server (resources + prompts), so any MCP client reads current principles instead of static files
- [ ] Embeddable review components / white-label admin for embedders
- [ ] First embedder: one business tacit-policy problem with a real user
- [ ] Verifier CLI for third parties
- [ ] Trained-model policy plugin: a model trained on exported datasets plugs in behind calibration + autonomy gate

## Open questions

- **Open item (owner action):** register reasonfrom.com and `phrone` on crates.io, npm and PyPI
- Tauri vs Electron: confirm Tauri webview is sufficient for the feed/filter UX (decide by prototype in Phase 1)
- Miners + compilers (013): paraphrase limits for mined candidates (proposal: always keep the quote); one compiled file per principle vs grouped
- Technical items to settle while writing the JSON Schema: matcher format for `when`, key granularity for crypto-shredding, free-form decisions in calibration, attested review UI, multi-tenant stores (schema §9, API §7)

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
| 2026-11-07 | Domain is reasonfrom.com; project name stays Phrone |
| 2026-11-07 | Engine-proposed principles are inactive until the owner accepts them |
| 2026-11-07 | HTTP+JSON transport, all operations defined in one catalog; gRPC only as a later second binding |
| 2026-11-07 | Embedders and adapters use typed calls only; raw events only for a short-lived importer role; one validator for both |
| 2026-11-07 | Training data is a consented, filtered, signed projection with lineage, never a raw dump |
| 2026-11-07 | Mine codebases for candidates (zero weight until confirmed); compile active principles to each tool's artifacts |
| 2026-11-07 | LLM modes none / local / cloud / hybrid, local-first; decide() never uses an LLM; works without any LLM |
| 2026-11-07 | Semantic layer (vector, graph, full-text) is derived and disposable; chain is the only truth; forget purges indexes |
| 2026-11-07 | One principal per record; team decisions via a delegation link |
| 2026-11-07 | Hypotheticals start at half weight until real decisions confirm them |
| 2026-11-07 | Repos the principal doesn't own are context only, never evidence |
| 2026-11-07 | Inferred stakes may only make things safer; lowering needs owner confirmation |
| 2026-11-07 | Training datasets go to the owner, or embedders for their own principals with consent |
| 2026-11-07 | Defer Tracekit / TRACE interop until someone asks |
| 2026-11-08 | Decision points open only where a human is asked; PreToolUse only acts |
| 2026-11-08 | Points the engine acted on are never evidence; random asks keep calibration honest |
| 2026-11-08 | Silence resolves as unknown, never as a weak deny |
| 2026-11-08 | Shell principles match parsed single commands, not raw regex |
| 2026-11-08 | Threat model treats the agent as a same-user attacker; integrity claim downgraded until mitigations |
| 2026-11-08 | Prove it first: contract freeze paused; experiments decide the v1 scope |

## Status

**Last updated:** 2026-11-08 (session 2, after red team)
**Phase:** 0.5 — Prove it first. JSON Schema freeze paused (decision 027).
**Done this session:** API v0; decisions 008–027; miners + compilers spec; visual map; review zip; red-team review (`docs/reviews/2026-11-08-red-team.md`); spec fixes for F1–F4, F8 (decisions 022–026); Exp 1 transcript replay → FAIL for permission prompts: judgment lives in conversation, not prompts. Exp 2 conversation extraction → PASS (upper bound).
**Next action:** Owner approves the v1 scope (proposed 028: judgment ledger first) and confirms assistant-authored decisions (006 and parts of 004, 005, 007). Exp 2 and 2b both passed.
**Blockers:** None. Open item: register reasonfrom.com and package names (owner, later).

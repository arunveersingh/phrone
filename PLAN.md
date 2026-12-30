# Phrone — Living Plan

> Read this first in every session. Update the **Status** block before closing a session (`/checkpoint`).
>
> **Anchor:** `docs/foundations/first-principles.md` — the needs (A consistency, B no re-deciding, C revisit, D explain, E decide like me) and constraints every feature must trace back to.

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
- [x] First-principles foundation written (`docs/foundations/first-principles.md`)
- [x] Exp Q1 · question chain from sessions 1 + 2 → **PASS** (4/4 checks; 77 questions, 15 merge groups, 55 decisions) (`docs/experiments/2026-11-08-expq1-question-chain.md`) → decision 030
- [x] Origin audit: every decision 001–028 tagged; assistant-only parts of 004–007 confirmed by the owner 2026-11-08
- [x] ~~Exp K1~~ dropped by owner 2026-11-09: hosts call the CLI or MCP; adapters record fixtures on first use
- [ ] Exp 3 · one weekend of principle extraction: ≥ 5 new principles accepted unedited, review ≤ 10 min
- [ ] Exp 4 · miner + AGENTS.md script shown to 5 developers: 3 of 5 keep the file after a week
- [ ] Exp 5 · 5 embedder conversations: 2 agree to a shadow run
- [x] Scope decision → judgment ledger first (decision 028)
- [x] Threat model `docs/security/threat-model.md` (decision 026): done as S0, 2026-11-09 (18 threats; open questions in backlog Y8)
- [x] Evaluation spec → folded into the test harness L4 / L5 (decision 035)

### Phase 1 — Judgment ledger v1 (decision 028; target: 2–3 weeks of the owner's real use)
- [ ] Test harness first — 20 scenarios approved by owner 2026-11-09 (decision 035, `spec/test-harness-v0.md`): L1 properties + scenario runner, L2 adapter fixtures (recorded on first use), L3 multi-host sim, L4 golden evals with cassettes, L5 simulated owner; protected test paths
- [x] Threat model (`docs/security/threat-model.md`, decision 026) before core code (S0, 2026-11-09)
- [ ] Rust core library: local append-only store, canonical serialization, hash chain, per-decision keys, `principal` field, `origin` + approval reference on every decision
- [ ] `phroned` daemon: single writer, warm indexes, review queue, live updates; socket API subset of `spec/api-v0.md` (decision 034)
- [ ] Turn capture through host hooks only: `phrone turn --in/--out`, spool when the daemon is down, own turn log; adapters as mapping files for Claude Code, Kiro, Antigravity (decision 033); extraction after the session (no hot path)
- [ ] Minimal MCP server (`phrone.recall`, `phrone.propose`) for hosts where hook output can't reach the agent; Kiro steering compiler (034)
- [ ] Decision-doc / ADR miner and existing agent-file import (`spec/miners-and-compilers-v0.md`)
- [ ] Extraction: candidates with origin tag, evidence quote, confidence; questions and links from the start (decision 030); learning loops L1–L4 from your reviews (decision 032); LLM modes none / local / cloud (decision 014)
- [ ] Review queue: confirm / edit / reject, with a review budget (≤ 10 min / week, red team F6)
- [ ] Principles: owner accepts; basis + origin shown
- [ ] Compile to AGENTS.md and user-level CLAUDE.md (diff → apply; personal principles never written to shared repo files)
- [ ] Forget (decision-level), full-text index, simple anchoring of the head hash (decision 026)
- [ ] Minimal UI: Feed + Detail, Review queue, Principles (terminal or desktop; decided with the Tauri prototype)
- [ ] Exp 3 (one weekend of principle extraction) and Exp 4 (miner + AGENTS.md shown to 5 developers) as v1 pass criteria

### Deferred (decision 028) — long-term direction, not cancelled
**Earned autonomy (L5, decision 032):** auto-confirm per category once precision ≥ 0.95 over ≥ 50 reviews; 5% audits; auto-revoke.
**Act/ask engine:** PermissionRequest / AskUserQuestion hook adapter (decision 022); similarity kNN and vector index; abstention and calibration (Brier); stakes classification; autonomy controls and levels; overrides; explanations with a graph index.
**More capture and outputs:** git-history and PR-review miners; Cursor, Kiro, Copilot, skills and permissions compilers; round-trip drift detection; MCP proxy; live principles MCP server.
**Platform:** Python / TypeScript SDKs; engine worker job queue at scale; embeddable review components; first embedder; importer role; verifier CLI.
**Data:** training dataset export and model registry (decisions 012, 020); trained-model policy plugin; export / import bundles; Rekor / SCITT anchoring.
**Release:** README and positioning; schema published as a standalone spec; settings, health and onboarding polish.

## Open questions

- **Open item (owner action):** register reasonfrom.com and `phrone` on crates.io, npm and PyPI
- Tauri vs Electron: confirm Tauri webview is sufficient for the feed/filter UX (decide by prototype in Phase 1)
- Miners + compilers (013): paraphrase limits for mined candidates (proposal: always keep the quote); one compiled file per principle vs grouped
- ~~Question model~~ → decision 030 (Exp Q1 passed).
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
| 2026-11-08 | Name confirmed by owner: Phrone (domain stays reasonfrom.com) |
| 2026-11-08 | v1 = judgment ledger (conversations + docs → confirmed decisions → principles → AGENTS.md / CLAUDE.md); act/ask engine and platform deferred |
| 2026-11-08 | Question model: verbatim instances → canonical scoped questions; typed links (same_as, part_of, answers, raises, assumes, supersedes, reverses, follows); reversal flags dependents for review |
| 2026-11-08 | Facts are bounded: a fact exists only as what a decision rests on (or is added by hand); facts never compile; changing one flags dependents |
| 2026-11-08 | Learning loops L1–L4 learn only from your reviews; L5 earned auto-confirm per category (≥ 0.95 precision, ≥ 50 reviews, 5% audits, auto-revoke); principles still need your yes |
| 2026-11-08 | Capture only through documented host hooks; Phrone keeps its own turn log; no host storage, no manual export; adapters are mapping files |
| 2026-11-08 | One local daemon per user serves Claude Code, Kiro, Antigravity, the UI and the CLI; single writer; hooks spool when it is down; decisions scoped by project, not host |
| 2026-11-09 | Test harness before code: six layers, tests first, separate test and implementation sessions, protected tests changeable only with owner approval |
| 2026-11-09 | Storage: SQLite per project + global.db; decision scopes project / global / tagged; promote, suggest, related recall; project overrides global |
| 2026-11-09 | Metrics computed locally; north star = repeat-catch rate (≥ 70%); trust: wrong recalls ≤ 5%, zero misattributed origins; review ≤ 10 min/week |
| 2026-11-09 | Hash chain: `prev` inside each event (genesis null); every hash covers stored ciphertext, never plaintext (038) |
| 2026-11-09 | Keys: master key in the OS keystore on every platform (optional passphrase), content keys wrapped, turn log encrypted; keyed fingerprints per principal (039) |
| 2026-11-09 | Capture: a turn may be lost only when storage fails; every loss counted and shown; atomic spool writes (040) |
| 2026-11-09 | Forget reaches Phrone's own key backup (recovery key kept by owner); system backups never hold keys; forgets reapplied on restore (041) |
| 2026-11-09 | Prior-art recheck done; continue the original build plan, no prototype milestone (042) |
| 2026-11-11 | Event kinds: one named kind per lifecycle step, derived steps have no event (043) |
| 2026-11-11 | Eval matching by evidence quote, deterministic, doubtful items listed (044) |
| 2026-11-11 | Key backup: 24-word recovery key, one chosen folder, restore reapplies forgets (045) |
| 2026-11-22 | Forget reaches every decision state; named partners must be live, merges never close a cycle (046) |
| 2026-11-23 | Mutation runs: changed lines per round, one full run per item before merge, focused tests (047) |
| 2026-11-23 | Velocity: sampled I1/I6 checks, core-only mutation runs, gates in two tiers by risk, specs written alongside runs (048) |
| 2026-11-23 | Review flags are derived state, no event; a fact is Unused after its last active decision leaves; Decision #5–#8 end its flags; forget of an excluded decision is no change (049) |
| 2026-11-23 | Fast mutation suite: scale tests skipped (`.cargo/mutants.toml`), timeout from the measured baseline, property pass only for survivors, a run valid only if its tests ran (050) |
| 2026-11-23 | Threat-model answers for D1/D2: owner channel only through the UI over IPC, no TCP in D1, per-session cap, sequence numbers and duplicate refusal, peer credentials in D1, anchoring as D2a, spooled turns unverified (051; file arrives with D1) |
| 2026-11-23 | D1 spec answers: `nix` for peer credentials, `phrone-sys` the only `unsafe` crate (macOS `proc_pidpath`), `turns.db` its own store (amends 036 §1), cap 200, socket serves health and turns only, store id and strict `projects.toml`, macOS and Linux first (052; file arrives with D1) |
| 2026-11-24 | D2 scope: generic shim and spool; hook-settings check and transcript cross-check move to D3; plain spool 0600 in 0700, deleted on replay; no claude-mem reuse (053) |
| 2026-11-25 | D2 review answers: a 2 s grace for `.tmp-` files at daemon start; the shim bounds stdin to 1 s (`stdin-timeout`, a loss mark) (054) |
| 2026-11-28 | Formal model: τ = 0.7 (S16 as written); digest-seen auto-confirms are learning evidence (I9 follows 032); a revoke sends unaudited auto-confirms back to review (I5 literal) (055) |
| 2026-11-28 | Simulated owner: starting review times 15/60/10/3 s; three readings of harness §6 confirmed; G4 as T6d; T9 in the random-seed pass (T9b); tests stay in `tests/owner/` (056) |
| 2026-11-28 | Threat model Q3, Q6, Q10: typed confirmation and no batch accept for friction-lowering principles, injection corpus, author labels on mined rules; personal principles compile to user level only; imported history capped at `backfill`, no signers in v1 (057) |
| 2026-12-04 | D3 scope: Claude Code first (Kiro D3k and Antigravity D3g from real recorded payloads); mapping files with JSON pointers and `env:`; hooks install edits settings after a backup; `owner_only` derived from the mapping | [058](docs/decisions/058-d3-scope-claude-code-first.md) |
| 2026-12-04 | D3 review answers: install edits a symlinked settings file at its target; a `PHRONE_HOME` home goes into the hook command as `--home`; hooks switched off by other settings become D3d | [059](docs/decisions/059-d3-review-answers.md) |
| 2026-12-07 | E1 scope: split into E1a (rules, mode none, `phrone extract`), E1b (local), E1c (cloud), E1d (linker); loopback is not "network" for S19; mode none proposes decisions only; CLI first | [060](docs/decisions/060-e1-scope.md) |
| 2026-12-07 | E1a: the daemon extracts (`POST /v0/extract`, verified `phrone` only); proposals go to the project store, else `global.db`; mode none gated on safety; rules for explicit recommendations only (measured: 0 candidates on G1/G2) | [061](docs/decisions/061-e1a-daemon-extraction.md) |
| 2026-12-08 | E1a review answers (Y27): unverified proposals approved only uncertain (R8b); forgotten candidates fixed in R1 by a clear keyed fingerprint; late replies wait for the trigger item; load flake to T9d; new item E1e (rules-file miner, T6); "nope"/"nah" reject | [062](docs/decisions/062-e1a-review-answers.md) |
| 2026-12-08 | A pending write is honoured on global.db too (Y28): a kill between a candidate append and the head save is the daemon's own write at the next start; project stores stay excluded (N1) | [063](docs/decisions/063-pending-honoured-on-global-db.md) |
| 2026-12-08 | Extraction leaves out a turn event it cannot read and counts it in health (`unreadable_turns`, last run), instead of failing every run (E1a review round 2) | [064](docs/decisions/064-unreadable-turns-skipped.md) |
| 2026-12-08 | Owner operations go to a separate owner route where `phroned` itself runs the OS presence check (Touch ID or login password), whatever the client; CLI first, UI later; spike first; R1 split into R1s, R1a, R1b; question required at confirm; S14 keep/replace/later; edit as owner_edited proposal; permission flow to K1; forget on the owner route (amends 051 §1; Y29) | [065](docs/decisions/065-owner-route-daemon-presence-check.md) |
| 2026-12-11 | Touch ID from Rust through the `objc2` crates in `phrone-sys`; R1s probe step 1c closed (a cancel cannot print passed; R1a tests cancel → refused) (Y30) | [066](docs/decisions/066-touch-id-through-objc2.md) |
| 2026-12-11 | A read-only `phrone decisions` view on the ordinary socket (approved by default), new item V1 ahead of R1a | [067](docs/decisions/067-read-only-decisions-view.md) |
| 2026-12-21 | The owner route's presence check on macOS is LocalAuthentication (Touch ID, password fallback), not a keychain item (amends 065 §1; Y41) | [068](docs/decisions/068-owner-route-check-is-localauthentication.md) |
| 2026-12-21 | Ledger anchor: a root-owned append-only log via a privileged helper, with an owner-checked head fingerprint alongside; remote later; on start and every 15 min while the head moved (Y43) | [069](docs/decisions/069-anchor-root-owned-log-and-fingerprint.md) |
| 2026-12-21 | A decisions read is sliced on the writer thread (~500 events per slice, pinned sequence number); V1 R7 restated (Y40). D1w deferred until Windows tests can run (Y42) | [070](docs/decisions/070-sliced-decisions-read.md) |
| 2026-12-21 | E1b scope: hand-written loopback HTTP client, OpenAI-compatible endpoint, daemon connects (127.0.0.1 / ::1 only), the model only proposes, `--mode local` per run, 120 s / 15 min, fake runtime in tests, cassettes reported until reviewed (Y37) | [071](docs/decisions/071-e1b-local-model-scope.md) |
| 2026-12-21 | Load-sensitive tests skipped by name in nested and mutation runs, still run in the main test gate; no assertion changes (Y34) | [072](docs/decisions/072-load-sensitive-tests-skipped-in-nested-runs.md) |
| 2026-12-21 | Registry: two saves per turn kept (D1c), own-store names not cached (D1d); both closed without change (Y38, Y39) | [073](docs/decisions/073-registry-saves-and-names-unchanged.md) |
| 2026-12-23 | Anchor (D2a): no `anchor.published` events from the local helper, one read route `GET /v0/anchor`, replaced binaries a stated limit in T2 (Y47) | [074](docs/decisions/074-anchor-no-events-read-route-stated-limit.md) |
| 2026-12-28 | Anchor (D2a): a store swapped in under a new id is a stated limit in T2; role tags, a `replaced` flag and listing not-open anchored ids follow in D2d (Y49, option A) | [075](docs/decisions/075-anchor-store-swap-stated-limit-role-tags-d2d.md) |
| 2026-12-29 | Rules-file miner (E1e): a mined rule's author comes from a hardened, read-only git log; the owner's identities are git user.email plus `phrone identity add` (Y50, option A) | [076](docs/decisions/076-rules-file-author-from-git.md) |
| 2026-12-09 | A cassette's question quotes name their turn; a quote is located only there; a repeated quote is one wording (T6c review H1; Y32, option A; filed as 077 when T6c was rebuilt over main) | [077](docs/decisions/077-cassette-question-quotes-name-their-turn.md) |
| 2026-12-30 | Rules-file miner (E1e): `POST /v0/mine` and `phrone mine`; the usual rule files of each registered project and the user level; one list item or paragraph per proposal; project or global store, provenance `mined`, never auto-accepted; proposed once by keyed fingerprint (Y51, option A) | [078](docs/decisions/078-rules-file-miner-how-it-runs.md) |
| 2026-12-30 | D1s: the signal wait moves to `phrone-sys` (a safe wrapper over `sigwait`), because `nix` 0.29's `SigSet::wait` is unsound on an error; amends 052 §1 to two unsafe calls (Y52, option A) | [079](docs/decisions/079-signal-wait-in-phrone-sys.md) |
| 2026-12-30 | Owner answers: C2c's key-backup format approved (BIP-39 hash checked); E1c and T6d deferred (no cloud spend for now); D3k, D3g deferred; D2b after K1; names wait; daily use first (E1d, K1) (Y31, Y35, Y36, Y37, Y2) | [080](docs/decisions/080-owner-answers-y31-y35-y36-y37-y2.md) |
| 2026-12-30 | Velocity: the heavy harness test (`ci_gates_test.sh`) runs only when CI machinery changes; full CI once per item; flakes rerun alone; next spec drafted during CI; one question set per item (Y54) | [081](docs/decisions/081-velocity-harness-gate-on-ci-changes.md) |
| 2026-12-30 | Linker (E1d): suggested question + `assumes` proposals, local model + exact-wording rules pass, inside `phrone extract`, never auto-confirmed, G3 reported not gating; amends 060 §3 (Y53 A, Y55 A) | [082](docs/decisions/082-linker-e1d-scope.md) |

## Status

**Last updated:** 2026-12-30 (session 12)
**Phase:** 0.5 → 1. v1 scope decided: judgment ledger first (decision 028). Name confirmed: Phrone (029).
**Done this session:** (session 3) Exp Q1 PASS; decisions 030 question model and 031 bounded facts; object lifecycles + math on the page (sections 16–17); `docs/foundations/formal-model.md`; decision 032 learning loops + earned autonomy; decisions 033 hook-only capture and 034 one daemon for many hosts; Exp K1 checklist; decision 035 test harness before code (`spec/test-harness-v0.md`), 20 scenarios approved, Exp K1 dropped; decisions 036 storage (SQLite per project + global) and 037 metrics; v1 architecture page `ARCHITECTURE-v1.html` (C4 context/containers/components, runtime sequences, data model, storage, trust, budgets, build order); schema §5.7 + events 6.22–6.24; chain diagram on the page.
**Build loop (session 4):** T1 done (Rust workspace + `scripts/ci.sh` gates); T2 done (guard gate for protected tests); T3 done (scenario runner, S1–S22 pending); T4 done (lifecycle reference models, proptest generator, I1–I9 properties with core ones pending); T5 done (coverage map + `coverage` gate: 53/57 covered, 4 pending); T7 done (L3 multi-host simulator skeleton); T8 done (latency budgets from 037); S0 done (`docs/security/threat-model.md`: 18 threats, 12 open questions). Owner decisions 038–042 (hash chain format, keys, capture loss, forget and backups, continue the plan after the prior-art recheck). T4b done (Y4 lifecycle answers). T8b done (budgets and the guard scripts protected; the guard runs from main; the hook normalises paths). **C1 done:** the first core code, an append-only SQLite event store with JCS and a hash chain; I1 and I8 run against it (coverage 55/57). **C2 done:** per-decision keys, encrypted content, forget (decisions 038/039/041); I6 runs against the store (coverage 56/57, only I9 pending). C2 split into C2b (OS keystores), C2c (backup and recovery), C2d (keyed fingerprints). C3 waits on the owner's review of the event-kind table (Y14 A, `specs/C3/event-kinds-draft.md`). T6 ready (inputs stay private, Y10). **C2d done** (keyed fingerprints) and **C2b done** (OS keystores, passphrase mode, wrong-master check, testing feature gate). Owner decisions 043–045 unblock C3, T6 and C2c. Runner: `/loop /run-backlog`.
**Build loop (session 5, 2026-11-22):** T6 and T6b merged on 2026-11-11 (eval runner, golden sets G1 and G2). This session: **T6c parked** at the spec step (Y17: scoring rule for merges and `assumes` links; counts in the harness spec differ from the raw Exp Q1 file). **T9 built on branch `wp/T9`, not merged** (L5 simulated-owner skeleton: 286 tests pass, 7 pending; mutation testing 183 caught, 6 explained; independent review in two passes, findings fixed test-first; one low finding, a test that asserts too much, waits in Y20 point 3). **C2c parked** at the spec step (Y21: how the backup file is sealed, what happens when the backup folder is away, what "excluded from system backups" promises). **C3 built on branch `wp/C3`, not merged** (Y22 answered: all recommendations; objects and replay over the event store, reference model derives, S10 active; 617 tests pass; review and mutation testing done). Y23 answered (decision 046: forget from every decision state; named partners live, no merge cycles, no recall for a rejected or merged question), built test-first on the branch: 650 tests pass; the round's review found one gap, Y24. Merge waits for Y24, Y20 and the owner trailer. Found while specifying T9 (Y18): the formal model §9 example "12 of 13" does not pass at the 0.8 bar, so S16 would fail; the digest route in decision 032 is missing from I9; I5 after a revoke can be read two ways. CI inside the sandbox: `deny` cannot fetch the advisory database (github.com refused), so no item can merge from a sandboxed session until that is allowed, the owner runs the gates, or the gate runs offline against the local copy of the list (Y20 point 2, options A to C).
**2026-11-23:** T9 merged (9aa5770) and **C3 merged (27261bc)**, both with the owner trailer and all 7 CI gates green in the sandbox (offline deny gate, bcd2c94). Y24 answered (R22: named partners must already be confirmed). Decision 047: mutation runs on changed lines per round. C3's full mutation run: 231 caught, 8 loop timeouts, 8 missed, all equivalent (specs/C3/design.md). Main: 954 tests pass, 21 ignored. Owner raised velocity: test and mutation runs take more time than the work. The two slowest tests (`invariants` i6 140 s, i1 90 s) dominate every CI and mutation run.
**2026-11-23 (evening):** Decision 048 merged (velocity: CI 40 → 16–25 min). **C4 merged (c379c2d)**: needs-review flags by BFS over confirmed `assumes` links, I7, S06 and S07 active (owner trailer); decision 049 (flags derived, no event). The hook now also protects `.worktrees/<id>/` copies (3ed2478, 815aa65). Decision 050: mutation runs use a fast suite (`.cargo/mutants.toml` skips scale tests; timeout from the measured baseline; property pass only for survivors; a run counts only if its tests ran). C4's full run: 260 caught, 31 unviable, 12 loop forever, 9 equivalent, all explained. Decision 051 (on `wp/D1`, not yet on main): owner's answers to Y8 Q1, Q2, Q4, Q8, Q9, Q11; threat model updated. All 7 CI gates PASS on main.
**2026-11-23 night to 2026-11-24 (session 6):** Owner answered Y25 and Y26 (decision 052: `phrone-sys` for the macOS executable path). **D1 built** on `wp/D1`:
- `phroned`: one daemon per home, Unix-socket HTTP with health and turns only, caller identity from peer credentials and the shim's hash, sequence numbers, duplicates, cap; `turns.db`; the `projects.toml` registry.
- Tests first by a separate test author. Three review passes, findings fixed test-first.
- Mutation run 1 took 224 min, against my estimate of 1–1.5 h: 117 missed, 33 timeouts. 40 gap tests later (no implementation bug found), runs 2–4 left every mutant caught or explained (`specs/D1/mutation.md`).
- Owner-run tests pass on the final code. R22 p50 19.0 ms, p99 22.0 ms, up from 10/12 ms because of two registry saves per turn (low L-C).
- **D1 merged (a78e0cc)**, no protected path, so no owner trailer. CI on the squash: all 7 gates PASS. Guard and harness re-run on main after the rebase over the checkpoint: PASS.
- Follow-ups added: D1c (one registry save per turn, for R22), D1b (canonicalize once; release check asserts phroned `testing` absent), D1w (Windows).
- Lesson recorded: survivors and timeouts dominate mutation time. Run-1 "timeouts" included 21 mutants that were never caught.
- **2026-11-24 afternoon:** Owner agreed to the recommendations. Build folders deleted (7.1 GB). The 15 s writer test is skipped in mutation runs after a check (all 60 `writer.rs` mutants without it: nothing caught only by it; c921f6b); CI still runs it.
- **C4d merged (babe333):** `Fold::derive` capped at 2n + 1 passes and `Fold::reaches` at n + 1 steps (proofs in `specs/C4d/design.md` §2). Tests first by a separate test author. Full mutation run: all 12 former loop mutants caught in seconds, 9 missed all known equivalents, no timeout left (44 min against C4's 64). Review: no high or medium. CI: all 7 gates PASS.
- Phase 1 standing: harness (WP-T), core (WP1) and the first daemon item (D1) done; the path to daily use starts with D2.
- **2026-11-24 evening to 2026-11-25: D2 merged (044e4e7).**
  - **What it is:** the `phrone turn` hook shim. It makes one try within 35 ms; otherwise it spools the turn (atomic write, 0600 in 0700) and never fails the session. A lost turn is one stderr line plus a loss mark. `phroned` replays the spool at start and every 5 s, as `unverified`/`agent`, exactly once. Health shows losses by reason. S12 and S13 are active (owner trailer).
  - **Owner decisions:** 053 (scope, plain spool, no reuse) and 054 (2 s start grace for temp files; 1 s stdin bound).
  - **Mutation:** the full run found 32 untested limits. 26 tests by the test author closed them, with no implementation bug; every mutant is caught or explained.
  - **Review:** no high. A FIFO race that hangs replay was confirmed 5/5 and fixed; M1, L1 and L2 were fixed test-first.
  - **CI and owner-run:** CI 7/7. The owner-run bind tests pass. The first run showed that the first turn of a fresh debug daemon is spooled (cold exe hash 17–31 ms), with no loss.
  - **Follow-up:** D2b (the release-mode hook benches).
  - **Clean-up after the merge:** the owner removed the D2 worktree and branch (the sandbox cannot delete a worktree's `.claude/` files, so this is the owner's step from now on) and deleted `.phrone-dev/owner-approval`; protected paths are locked again. The mutation output folders `.worktrees/mut-*` (about 170 MB) were deleted; their results are in `specs/*/mutation.md`.
  - **Lessons:** write the limits you set as implementer into the design at once, since the mutation run found 32 of them untested. And do not implement a fix while its tests are being written: the M1 tests first passed only because the fix was already in the tree, and tests-first had to be shown on the pre-fix commit.

**2026-11-28 (session 7):** Owner accepted every recommendation on the open questions: decisions 055 (Y18), 056 (Y19) and 057 (Y8 Q3, Q6, Q10). Formal model §9, §11, §12, §13, harness §1 and §6, and the threat model (no open questions left) updated. New items T6d (G4, needs the spend cap), T9b (seeded pass; owner trailer), T9c (review-time check). Notes added to E1, R1, L1, M1, X1. Owner-run C2b keystore test passes (1.32 s).

**2026-12-02:** **T9b merged (5b4d0b0)**: the T9 tests run in the random-seed pass. Its first CI failed on a flaky D1 test (ENOTCONN instead of EPIPE on macOS, 7 of 20 runs); **D1f merged (f649082)** accepts both, byte bound unchanged. CI on both: 7/7 PASS. Commits now use the owner email arunveersingh9@gmail.com. The Keychain prompt check moves to packaging (signed `phroned`).

**2026-12-04 to 2026-12-07 (session 8): D3 merged (3176f43).**
- **What it is:** host adapters as mapping files. `adapters/claude-code.json` and `phrone_core::adapter` (strict parse, `owner_only` derived). `phrone hook --host <h>` maps a host's hook payload onto D2's path. `--record-fixtures` and `phrone fixtures redact`. `phrone hooks install` and `phrone hooks check`. `phroned` checks the hooks at start, and health shows `hooks` and `capture`. S15 is active (owner trailer).
- **Owner decisions:** 058 (scope) and 059 (review answers).
- **Tests:** written first by a separate test author.
- **Review:** no high finding. M1 (a FIFO could hang the start check) and M2 (a symlinked settings file was replaced) were fixed test-first, with L5–L8.
- **Mutation:** 259 mutants on the changed lines. 23 real gaps were closed by 23 tests from the test author; the worst let install overwrite a settings file it could not read. 11 are caught by other packages' tests, 4 are equivalent, and 2 timeouts are endless loops (`specs/D3/mutation.md`).
- **CI:** run 6 passed all 7 gates (1818 pass). Run 5 had failed on S13, which missed the 35 ms live deadline beside the daemon tests. The owner chose to isolate: the harness steps tests now run one at a time, with no assertion changed. The fix for runs under load is T9d.
- **Lessons:** with `--test-workspace`, cargo-mutants still computes its baseline from the mutated package alone, so the timeout is too short; give `--timeout` and read each failure's reason. Tests that hold a 35 ms deadline give false catches under a mutation run's load.

**2026-12-07:** The owner installed the Claude Code hooks: health shows hooks `ok`, capture `full`, turns stored live, none lost. **DEP1 merged (dda28a6):** the yanked `pin-project-lite` was bumped, and a daemon test flake was fixed (a forked child kept the lock file open, so a restart saw `AlreadyRunning`). Decision 060 split E1 into four parts.

**2026-12-07 to 2026-12-08: E1a merged (8897896).**
- **What it is:** the rule-based extractor in LLM mode none. The rules (`core/src/extract.rs`, pure, `rules-v1`) read stored turns: recommendation markers, list and letter items, reply classes, additions after approval, standing checks, a 30-minute session end. `POST /v0/extract` (verified `phrone` only) runs on the writer thread and writes `decision.proposed` once per item, to the project store or `global.db`. Also `phrone extract`, health `extract`, the provider trait, cassettes `none-G1`/`none-G2` (0 candidates, as measured), an injection corpus, steps for S8, S9 and S19 case 1. S8 and S9 are active (owner trailer); S19 stays pending until E1b.
- **Owner decisions:** 061 (daemon extraction), 062 (review answers: R8b, nope/nah, E1e added), 063 (a pending write honoured on `global.db` too), 064 (an unreadable turn is left out and counted).
- **Tests:** first by a separate test author; mutation gap tests from the test author (run 1) and the implementer (run 2).
- **Review:** two rounds, no high finding; every confirmed finding fixed test-first or recorded (`specs/E1a/tasks.md`).
- **Mutation:** five runs, no unexplained survivor (`specs/E1a/mutation.md`): 9 equivalent or owner-run, 3 timeouts that hang by construction (confirmed alone).
- **CI:** run 4: 7/7 PASS (1932 passed, 0 failed, 24 ignored). Run 3 failed on a clippy lint in new code and an S15 load flake in the harness gate's nested run (10/10 alone; added to T9d).
- **Lessons:** `--iterate` matches mutants by line, so a change near the top of a file re-runs most of it. Write logs to `.worktrees/logs/`: reads of the temp folder prompt the owner.

**Timeline (owner asked, 2026-12-07; rough, ±30%):** at 3 hours a day of open session, milestone 1, daily use (E1a, R1, E1b, K1; about 50 session-hours), around 2026-12-28 to 2027-01-03. The full v1 (L1, M1, X1; about 45 more) around 2027-01-20 to 01-25. The X2 check after 2–3 weeks of use, around mid-February. Leaving the session running for CI and mutation runs moves this toward 12-18 to 12-23 and early January.

**2026-12-11 to 2026-12-12 (session 9):** **D1b merged (57b7db9)**: the release check also asserts phroned's own `testing` feature is absent (inverted tree, with a control). L-B split to D1d (Y39). CI run 1 failed on guard R3 (a review fix rewrote a case inside the branch; branch squashed) and on the spool_limits FIFO pair under load (20/20 alone); run 2: 7/7 PASS. Owner answers: Y30 → decision 066 (Touch ID through `objc2`; probe step 1c closed); decision 067 (new item V1: read-only `phrone decisions`, approved by default, ahead of R1a). The owner's `phroned` was down; restarting needs a fresh release build (target/release is from Dec 7).

**2026-12-12 to 2026-12-20 (sessions 9–10): V1 merged (2d5566d).**
- **What it is:** `GET /v0/decisions` (read-only, verified `phrone` only, api-v0 §4.2 subset) and `phrone decisions` (approved by default, `--all`, `--since`, `--project`, `--host`, `--limit`, `--json`; terminal-safe text form). Decision 067.
- **Tests:** first by a separate test author (51 + 3 owner-run); review fixes test-first (M1 64 MiB cap, M2 `--json` escapes DEL/C1, L3, L5–L7).
- **Mutation:** run 1 was cut off when the session ended (218/244); the rest all caught. Real gap: the `--since` test read the CLI's string back with its own inverse, which accepted a month of `-1`; exact-string tests, exact text layout, and a pure `target()` close it. 2 equivalent and 3 owner-run-only left, explained (`specs/V1/mutation.md`).
- **CI:** run 3 7/7 PASS (2071 passed, 0 failed, 26 ignored). Run 2's only failure was the spool_limits FIFO pair under load (T9d).
- **Owner-run for V1: run by the owner on 2026-12-21, 3 passed** (`cargo test -p phrone --test decisions -- --ignored --test-threads=1`).
- **Lessons:** `.worktrees/mut-*` folders are plain output folders, not git worktrees: `git -C` into one acts on the main repo (it detached HEAD; three commits recovered before the squash). A cut-off mutation run leaves its untested mutants in `mutants.json` minus `outcomes.json`; run just those. New load-sensitive test for T9d: `cli/tests/hooks.rs` `r14_check_changed` (over 60 s under `-j 2`).

**2026-12-20 (session 10, later):** V1b measured on wp/V1b: the decisions read holds the writer ~18 ms per 1,000 candidates, so a turn during a large read passes the 35 ms shim deadline (spooled, not lost); the fix changes V1 R6 or R7, so V1b went to needs_you (Y40, options A-D, A recommended). **V1c merged (d7761da):** one 30 s deadline for the whole call in `phrone decisions` and `phrone extract` (review M1, L2, L3 fixed test-first; mutation 2 owner-run only; CI 6/7 + harness alone PASS).

**R1s merged (26d5903):** findings done (decision 066 folded in); the review found 065 §1 still names a keychain item while 066 chose LocalAuthentication: Y41 to the owner, R1a waits.

**C4b merged (08f20dd):** flag paths kept as one parent map per propagation and rebuilt on read (500-deep chain: ~500 ids, not ~125,750). D1w went to needs_you (Y42: Windows transport, windows-sys, no Windows test machine).

**C4c merged (490c8f5):** property tests now draw excluded and retracted decisions (model knows the delete level); the core agreed without change.

**2026-12-21:** owner accepted the recommendations for Y40–Y43: decisions 068 (LocalAuthentication, amends 065 §1), 069 (anchor: root-owned log + fingerprint), 070 (sliced decisions read). R1a, D2a, V1b ready; D1w deferred (no Windows test machine).

Later the same day: Y34, Y37, Y38, Y39 accepted as recommended: decisions 071 (E1b scope), 072 (load-sensitive tests skipped in nested runs), 073 (D1c, D1d closed without change). E1b and T9d ready; E1c waits for the spending cap (Y37). Still open with the owner: Y31 (C2c format review), Y33 (G3 review + unlock), Y35 (D2b unlock), Y36 (host data), Y37 (E1c cap), Y2 (names); owner task: T11 Keychain prompt check on a signed build.

**2026-12-22:** **V1d merged (48e7b67)**: on macOS a socket whose peer fully closed refuses a timeout (EINVAL), so `phrone decisions` / `extract` could fail with `read: InvalidInput` after the daemon's answer; found by V1b's CI; fixed test-first, mutation all caught, 7/7 CI PASS. **V1b merged (42cec11)**: a decisions read runs in slices of 500 events on the writer thread, with waiting turns served between slices (decision 070); a turn during a 10k-candidate read waits ~20 ms instead of ~188 ms. Harness case 11 (S13/S15 spooled under load) failed once more; T9d handles it (decision 072).

**2026-12-23:** **T9d merged (3770f6b)** with the owner's trailer: load-sensitive tests are skipped by name in nested and mutation runs (decision 072); `PASS test (N load-sensitive skipped)` shows the count. R1a is done on `wp/R1a` except the owner-run checks (Y46). D2a's spec draft is on `wp/D2a`; three questions are with the owner (Y47: `anchor.published` events, a read route `GET /v0/anchor`, a stated limit for replaced binaries).

**2026-12-23 to 2026-12-24:** **E1b merged (32ac4cd)** with the owner's trailer: LLM mode local (decision 071). A hand-written loopback HTTP client (127.0.0.1 / ::1 only, OpenAI-compatible endpoint), a model thread with no store access (the writer stays the only writer), the model only proposes, `--mode local --model`, 120 s per call and 15 min per run; S19 case 2 bound with a harness fake runtime, so S19 is active; owner-recorded cassettes are scored by the eval report. Independent review (3 medium, 7 low) fixed test-first or stated; mutation 333 mutants: 271 caught, 25 gaps closed by a separate test author, 13 explained (specs/E1b/mutation.md); CI 7/7 (2269 passed). serde_json 1.0.157 on main for three advisories (6b5303e).

**2026-12-24 to 2026-12-28:** **D2a merged (5aac513)**: anchoring (decisions 069, 074, 075). The privileged helper `phrone-anchord` (launchd, root) appends `<time> <store> <seq> <head>` to a root-owned log with the system append-only flag; the daemon anchors every non-empty store on start and every 15 minutes while a head moved, checks every entry against `hash_at(seq)` in slices, shows the state in health, `GET /v0/anchor` and `phrone anchor` (`verify` checks a noted fingerprint). Independent review: H2 (the helper could not restart once the log was flagged), M1 (symlinks and hard links; the daemon only trusts a protected log), M2 (install never runs the built binary), L1, L2, L4 fixed test-first; H1 (a store swapped in under a new id reads ok) is a stated limit in T2 (Y49 answered A: decision 075, follow-up D2d). Mutation: 291 mutants, 230 caught, 50 gaps closed by a test author, 32 explained (16 equivalent, 16 root-only). CI 7/7. Lost time: my misses on CI runs 2-4 (about 3 h) and a second full mutation run where changed lines would have done (about 3 h); from 2026-12-24 afternoon to 12-27 the Mac was in idle sleep, so background work stalled (memory: check `pmset -g log` first). The owner-run root steps (specs/D2a/owner-run.md, 17 steps) are still to do.

**2026-12-28 to 2026-12-29:** **R1a merged (55c8159)**: the owner route (Touch ID before `phrone review` / `phrone forget`). Owner-run on the owner's Mac: pass, cancel and timeout refuse, and a screen unlock does not answer a waiting request (068 §3); step 7's expectation was wrong (no signal handler, D1 §6: `kill` leaves the socket files, the next start removes them), follow-up D1s. Taking in main (E1b, D2a) found that R8's once-index did not cover E1b's model candidates: a forgotten one came back after a restart; fixed test-first (`daemon/tests/r1a_once_model.rs`), reviewed, mutation 27/29 (2 explained). Merged as one commit over main: the guard reads a merge commit against its first parent, so main's owner-approved E1b changes showed as violations. Lesson: bring main in by one commit over main, not a merge commit. The Mac slept again after CI's `caffeinate` ended (on battery).

**2026-12-29:** **D2d merged (8bdfe35)**: anchor role tags (decision 075 §2). Each entry names its store's role (`global`, `turns`, `p-` and a hash of the normalised project db path); a role whose newest entry names another id than the open store reads `replaced`, is withheld from anchoring, and is accepted with `phrone anchor accept <role>` (owner route, Touch ID); anchored stores that are not open are listed. Independent review: H1 (any owner-uid process can write role entries to the helper) and H2 (a project path through another directory gets a fresh role) are stated limits in T2: D2d catches accidental and unaware swaps, not a targeted attacker with the owner's uid; the log stays append-only. Mutation 102: 82 caught, 10 unviable, 10 gaps closed by 6 tests. CI 7/7 (2538 passed). R1a's owner-run step 1 passed. Owner answered Y50 (decision 076: rules-file author from git; E1e ready) and Y33 (all 18 G3 statements confirmed; T6c ready). After D2d merges the root helper must be reinstalled (specs/D2d/owner-run.md step 1).

**2026-12-29 to 2026-12-30 (session 12):**
- **T6c merged (36b01f5)**, golden set G3 approved, with the owner's trailer. Rebuilt as one commit over main; T6c's decision 066 filed as **077** (066 was taken); E1's statement fixed per Y33. CI: 6/7 then a nested timing flake (r10_s12, listed as load-sensitive, decision 072, with its mutants.toml skip) and an R1a test race (EINVAL on a closed peer, as V1d); guard + harness re-run PASS. The owner created the approval file; `evals/golden/G3.json` was written (byte-identical to the converter's output; only its source line changed from DRAFT to approved), the draft removed, the test and the converter pointed at the golden path; G3 tests pass (73 + 6 + 37). Guard on the commit: 0 violations.
- **D1s built on `wp/D1s`** (clean stop on SIGTERM and SIGINT). No `unsafe` and no new crate at first: `nix`'s `signal` feature (lock unchanged), a `sigwait` thread, `Running::run_until`, exit 0 on a signal, 1 on a second one. Tests first by a separate test author (7 in-process, 5 signal checks in a `harness = false` binary, 3 owner-run). CI 7/7 (2545 passed). Independent review: finding 1 (medium, confirmed in the source) — `nix` 0.29's `SigSet::wait` reads an uninitialised signal number on an error; findings 2 and 3 fixed test-first. Owner answered Y52 A: decision **079** (the wait moves to `phrone-sys`). Still to do: that change, CI, mutation, the owner-run tests.
- **E1e:** Y51 (how mining runs) answered A on all five points: decision **078**; E1e ready.
- **Docs:** the plan page's status section redrawn (45 of 64 merged once T6c is committed; decision tiles 065–079); `spec/api-v0.md` gains D2d's `anchor.state` fields and §2.1, the owner route.
- **Lost time:** the Mac slept with the lid closed on battery during D1s's CI (about 13 h; `caffeinate -i` cannot stop lid sleep).

**Next action:** `/loop /run-backlog`, daily use first (decision 080): E1d (linker) → K1 (recall), then D1s (decision 079 fix; owner-run on `wp/D1s`), E1e, C2c, D2c, P1, L1. Owner: D2a's root steps, then D2d's. Keep the Mac on power with the lid open while the loop runs.
**Blockers:** none for the loop. Still open with the owner: Y36 (one Claude Code session file, D3c), Y35 (after K1), Y2 (waits); the anchor helper's root install. The τ entry in `evals/thresholds.toml` (L1) needs the owner unlock and trailer.

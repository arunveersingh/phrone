# Competitor Survey — 2026-11-02

Three parallel research threads (agent memory layers; agent audit/trace and standards; personal-AI products and decision-policy research). GitHub numbers were pulled live on 2026-11-02 unless marked unverified.

## Headline findings

1. **The judgment-memory gap is real and unclaimed.** No mainstream memory layer (Mem0, Zep, Letta, Cognee, ChatGPT/Claude/Gemini/Copilot memory) models *how a user decides*. They store facts and stated preferences and treat personalization as retrieval. None derives principles with evidence, none has confidence, none decides act-vs-ask.
2. **The trace layer is NOT weak competition anymore.** Grok's claim is outdated. Tracekit (359 stars in 5 weeks, witness cosigning, offline verifier), ASQAV (665), Aegis (526), OrgKernel (2.7k, stale), ZizkaDB (150) are all hash-chained/signed agent audit projects with real traction. LF TRACE v0.2 now allows software-only platforms. An IETF SCITT "Agent Action Capsule" draft defines decision/verdict/approver fields. **Implication: do not try to win on the trace layer. Be compatible with it and win on the engine.**
3. **Rust is nearly empty** in both spaces (brain0, wirken, a 2-star HighHarness). rmcp has no middleware/audit hook; tower-mcp (separate crate) has an AuditLayer.
4. **Practical research exists for all three hard problems.** Inverse Constitutional AI for principle extraction, kNN over embedded past decisions for similarity, learning-to-defer / act-only-under-consensus for abstention. All solo-buildable with one LLM API and an embedding model.
5. **Two projects match the spec in miniature.** `build-your-users-mind` (3 stars, MIT, Oct 2026): mines Claude Code/Codex logs into evidence-cited rules with confidence tiers, a DECISIONS.md, Brier calibration, and mandatory abstention on red tier. Honcho (Plastic Labs, 7.9k, AGPL): theory-of-mind "peer representations" with a dialectic "what would this user want" endpoint, but conclusions not editable rules, no confidence, no gating.

## What nothing does that this project would

No surveyed product combines: (a) local-first storage of the owner's own decision history; (b) automatic extraction of editable natural-language principles each carrying confidence derived from how well it predicts past decisions; (c) an act/ask policy driven by that confidence rather than hand-written allow/deny rules or a vendor classifier; (d) stakes gating of irreversible actions as a separate axis from confidence; (e) full CRUD on decisions and principles from a UI; (f) a verifiable, standards-compatible trace underneath.

Lindy (cloud, closed) stores hand-stated preferences.md/decisions.md with per-step approval toggles. Second Me fine-tunes weights, not rules. Haven and NEAR delegates promise "does what you would do" but are cloud and expose no learned rules. Microsoft Copilot (Oct 2026) ships "memory citations" showing which memory shaped a reply, the one shipped UI precedent for explanations.

---

## Thread 1 — Agent memory and personalization layers

| Project | Stack / license | Stores | Models judgment? | Local vs cloud | Stars / last push | End-user inspect/edit | Confidence / gating |
|---|---|---|---|---|---|---|---|
| Mem0 | Python+TS, Apache-2.0 | Facts + preferences, optional graph | No | Self-host or cloud; OpenMemory MCP | 68.2k / 2026-10-30 | Cloud dashboard only | None |
| Zep / Graphiti | Python, Apache-2.0 | Temporal knowledge graph | No | Graphiti self-host; Zep cloud (CE deprecated) | 32.4k / 2026-11-01 | Zep graph viewer | None |
| Letta (ex-MemGPT) | Python/TS, Apache-2.0 | Self-editing memory blocks; 2026 pivot to git-backed "context repositories" | Partial (rewrites own persona/human blocks) | Self-host or cloud | 25.3k / 2026-10-18 | ADE (dev-facing) | Tool approval only |
| LangMem | Python, MIT | Semantic/episodic/procedural; prompt optimizer | Closest OSS lib to "how you want things done" but opaque prompt text, no evidence | Library | 1.7k / 2026-10-30 (0.0.x) | None | None |
| Honcho (Plastic Labs) | Python+TS, AGPL-3.0 | Peer representations: deductive/inductive conclusions about user psychology; dialectic chat endpoint | **Yes** (theory of mind), but conclusions not rules | Self-host or cloud | 7.9k / 2026-10-31 | API/CLI; no edit UI | None documented |
| Cognee | Python, Apache-2.0 | Knowledge graph; remember/recall/improve/forget | No | Self-host or cloud | 33.0k / 2026-11-01 | Graph visualizer | None |
| Memary | Python, MIT | Graph memory | No | Local | 2.7k / 2024-10 (dormant) | Streamlit demo | None |
| EverOS / EverMe | Python, Apache-2.0 | Markdown user episodes/profile; offline reflection | Profile only | Local-first | 13.8k / 2026-10-30 | Edit .md files | None |
| Hermes Agent (Nous) | Python, MIT | MEMORY.md / USER.md, self-created skills | Profile + workflows, not decision rules | Local | 259k / 2026-11-01 | Markdown | Command approval |
| build-your-users-mind (ellmos-ai) | Python, MIT | Mines own Claude Code/Codex/Gemini logs → evidence-cited rules, confidence tiers, DECISIONS.md, Brier calibration | **Yes**, explicitly | Offline by default | **3** / 2026-10-29 | Markdown | **Yes**: execution_authorized=false, red tier escalates |
| ChatGPT memory | Closed | Saved memories + synthesized profile ("Dreaming", unverified) | No | Cloud | n/a | View/edit/delete | None |
| Claude memory | Closed | Plain-text memory summary; import from competitors | No | Cloud | n/a | View/edit full text | None |
| Gemini | Closed | Saved info, "Personal Intelligence" over Google data | No | Cloud | n/a | Saved info list | None |
| Copilot | Closed | Saved memories; **memory citations** (Oct 2026) | No | Cloud | n/a | Memory settings page | None |

Research code: CToM (predicts user's response to revise drafts; leaves "whether to ask" open), VARS (preference memory cards), PRELUDE (latent preferences from user edits).

**Study closely:** Honcho (reasoning pipeline, conclusion schema, dialectic endpoint), build-your-users-mind (artifact design: evidence-cited rules, feedback tiers, DECISIONS log, Brier calibration, 8-type prompt taxonomy), Letta (git-backed portable editable memory precedent).

---

## Thread 2 — Agent audit trails, decision traces, standards

Integrity: plain = mutable; chain = hash-linked; signed = per-record signatures; anchored = external log/witness.

| Name | Lang | Records | Integrity | 3rd-party verify | License | Stars / last push |
|---|---|---|---|---|---|---|
| LF TRACE spec (agentrust-io/trace-spec) | Python | Signed Trust Record per run; policy hash, tool_transcript hash, SCITT receipt URI; HW attestation optional (v0.2 allows software-only) | Signed (RFC 8785), anchoring via SCITT field | Yes | Apache-2.0 / CSL-1.0 | 43 / 2026-10-30 (~135k PyPI claimed, unverified) |
| OTel GenAI semconv | spec | Spans: create_agent, invoke_agent, execute_tool; MCP and A2A docs | None | n/a | Apache-2.0 | 504 / 2026-10-31; still Development |
| in-toto Attestation + DSSE | Go/Rust/Py | Statement v1 + predicate; no agent predicate yet | Signed envelope | Yes | Apache-2.0 | 389, 114 / Oct 2026 |
| Sigstore Rekor v2 | Go | Transparency log (hashedrekord + dsse) | Anchored | Yes | Apache-2.0 | 1,230 / 2026-10-26 |
| IETF SCITT Agent Action Capsule (draft-mih-…-05) | spec | COSE signed statement per action: action_type, decision, verdict_class, approver, reason_digest, parent_capsule_id | Signed + anchored | Yes | IETF individual draft, Sep 2026 | — |
| Langfuse | TS | Traces, spans | Plain | No | MIT + ee/ | 36.8k / 2026-11-01 |
| LangSmith | Py/TS | Runs | Plain, proprietary server | No | SDK MIT | 1.1k |
| AgentOps | Python | Sessions, events | Plain | No | MIT | 5.9k / 2026-06 |
| Arize Phoenix | Python | OTel traces, evals | Plain | No | Elastic 2.0 | 12.1k / 2026-11-01 |
| Helicone | TS | Proxy logs | Plain | No | Apache-2.0 | 6.2k |
| **Tracekit** (Cygnux-Labs) | Python + TS verifier | Every tool call + allow/deny, policy result, one .tkb bundle per run | Chain + signed + **witness cosign**, offline verify | Yes | MIT | **359 / 2026-11-01 (created 2026-09-26)** |
| ASQAV | Py/TS | Per-action compliance receipt | Chain + ML-DSA-65 + witness timestamps | Yes | ELv2 client / commercial signer | 665 / 2026-11-01 |
| Aegis | TS/Go gateway | Pre-exec policy check, decision receipts | Chain + signed | Endpoint | MIT | 526 / 2026-10-31 |
| OrgKernel | Python | Identity, scoped tokens, 3-layer audit chain | Chain + Ed25519 | API | Apache-2.0 | 2,676 / 2026-07 (stale) |
| ZizkaDB | Python | Causal event graph, "why" chains, time-travel, GDPR tombstones | Chain + checksums | verify_chain() | AGPL-3.0 | 150 / 2026-10-31 |
| brain0 | **Rust** | Decision graph commit→session→rationale (code only) | Plain SQLite | No | Apache-2.0 | 314 / 2026-10-30 |
| wirken | **Rust** | Gateway with signed hash-chained audit log | Chain + signed | CLI | MIT | 193 / 2026-10-28 |
| AgentLens | TS | Per-session chain, MCP-native | Chain | CLI | MIT | 25 |
| Long tail (agenttrace, atb, witnesskit, trail-gate, agentproofs, HighHarness) | mixed | Hash-chained JSONL, Art.12 mapping | Chain | CLI | MIT/Apache | 0–2 each |
| rmcp (official Rust MCP SDK) 3.8 | Rust | No middleware/audit layer; tower-service optional dep | n/a | n/a | Apache-2.0 | 4,080 |

**Verdict on "weak competition":** partly outdated. The long tail is 0-star Python, but Tracekit, ASQAV, Aegis, OrgKernel, ZizkaDB have real traction and are active; TRACE is LF-hosted with a conformance suite; IETF and OTel standards work exists. Nobody records options-considered, stakes, rationale and later outcome in one hash-linked record with a local-first desktop UI. Rust is nearly empty.

**Reuse, don't reinvent:**
- Envelope: in-toto Statement v1 in DSSE; custom predicate type (e.g. `decision-record/v1`)
- Canonicalization/signing: RFC 8785 JCS + Ed25519; DSSE PAE
- Anchoring: Rekor v2 (dsse entry) for public; SCITT receipts for private; align `parent` chaining with TRACE and Capsule semantics
- Telemetry: emit OTel `invoke_agent`/`execute_tool` spans so Langfuse/Phoenix ingest for free
- MCP: wrap rmcp `ServerHandler` or use tower-mcp layers
- GDPR/Art.12: tombstones + crypto-shred (ZizkaDB precedent), external timestamps

**Study closely:** Tracekit, TRACE spec + Agent Action Capsule draft, ZizkaDB (+ ASQAV receipt UX).

---

## Thread 3 — Personal-AI products and decision-policy research

| Product | Local/cloud | Learns about user | Autonomy / control | Inspect/edit | OSS | Traction |
|---|---|---|---|---|---|---|
| Open Interpreter | Local | Nothing persistent | Per-command confirm; safe_mode | n/a | Apache-2.0 | 68.8k |
| Khoj | Self-host/cloud | Indexes docs; scheduled automations | No stakes gating | KB only | AGPL-3.0 | 37.9k |
| Rewind / Limitless | Local/cloud | Screen+audio recall | None | Timeline | No | Acquired by Meta Dec 2025; Rewind shut down |
| screenpipe | Local | 24/7 screen/audio | "Pipes" scheduled agents; no learned policy | Raw data | MIT | YC S26 |
| Microsoft Recall / Copilot Actions | On-device | Screenshot timeline | Actions off by default, isolated account, approval per task | Timeline | No | Actions still preview (unverified GA) |
| **Claude Code permissions/hooks** | Local CLI | Nothing (hand-written rules) | Modes default/acceptEdits/plan/auto/dontAsk/bypass; PreToolUse hook returns allow/deny/ask/defer with full tool_input; auto-mode classifier pauses after 3 consecutive / 20 total blocks | Rules file | Docs open | **Best capture surface for decisions** |
| OpenAI Operator / ChatGPT agent | Cloud | ChatGPT memory | Confirm before consequential; watch mode | No | No | Folded into agent Jul 2025 (discontinuation unverified) |
| Apple Intelligence personal context | On-device + PCC | Mail/Messages/Calendar | App Intents | No | No | Slipped to iOS 27 (unverified) |
| **Lindy** | Cloud | Stated preferences + noticed patterns as preferences.md / decisions.md | Per-step approval toggles; no confidence model | Yes, editable, versioned | No | ~$53M raised |
| Dust | Cloud | Team memory | Governance controls | Partial | No | $40M B, 3k orgs |
| Personal.ai | Cloud | Memory-stack SLM | Drafts | Viewable | No | Pivoted enterprise |
| Delphi | Cloud | Clone from content | Conversational | Library | No | $16M A |
| Haven | Cloud | "How you want things handled"; proactive | Books/buys; control model not stated | Not stated | No | $15M pre-seed, Sep 2026 |
| Second Me (Mindverse) | Local | Fine-tunes Qwen2.5 on your data | Represents you; no gating | Weights | Apache-2.0 | ~13.7k |
| WethosAI Twins | Cloud | Behavioral baseline + decisions | Rehearsal only | Unclear | No | Enterprise Aug 2026 |
| NEAR AI delegates | Cloud | Interview + voting history | Votes on your behalf (pilot) | Unclear | Unclear | No 2026 launch |

### Research to reuse

**Principle extraction**
- Inverse Constitutional AI (Findeis et al., ICLR 2025; arxiv.org/abs/2406.06560; code github.com/rdnfn/icai, Apache-2.0): LLM proposes candidate principles per preference pair → embed + cluster → test each principle on whether it reconstructs the choices → keep predictive ones. Per-user constitutions of ~3 principles improved match. Directly reusable.
- CLIPR (Hyk & Saisubramanian, arxiv.org/abs/2605.12682): compact NL rule set, accuracy monitored, asks user only on unexpected drop, rule edits accepted only if no regression on past scenarios; rules transfer across LLMs.

**Similarity**
- Twin-2K-500 (arxiv.org/abs/2505.17479), Park et al. 2024: retrieval of a person's past answers + LLM conditioning reaches ~85% of test-retest reliability. Embedding kNN over past decisions is sufficient to start.

**Abstention / autonomy**
- Learning-to-defer / selective prediction (Geifman & El-Yaniv; Mozannar & Sontag) → ReDAct (arxiv.org/abs/2604.07036): calibrated threshold, deferring ~15% matched full quality.
- "Ask, Relax, or Act?" (arxiv.org/abs/2610.03102): act only when one action is accepted under every admissible preference, else clarify; LLMs over-intervene by default.
- AgentAbstain (2607.10059), CIGAsk (2609.24290).
- Autonomy levels (Feng, McDonald, Zhang, arxiv.org/abs/2506.12469): operator / collaborator / consultant / approver / observer.
- Delegates: Jarrett et al. (arxiv.org/abs/2502.09369). IRL for per-user rewards: not practical here.

**Most practical trio:** ICAI-style principle mining; kNN over embedded past decisions with agreement-rate as confidence; act-only-under-consensus with a calibrated threshold and a separate stakes gate.

---

## Consequences for the plan

1. **Reposition the trace layer as compatibility, not differentiation.** Adopt in-toto/DSSE/JCS/Ed25519, Rekor/SCITT anchoring, OTel spans. Define a `decision-record/v1` predicate aligned with TRACE and Agent Action Capsule field names. Consider whether Tracekit's .tkb bundle is worth importing/exporting.
2. **The engine is the whole bet.** Principle extraction (ICAI), similarity (kNN + agreement-rate confidence), abstention (consensus + calibrated threshold), stakes gate, and the UI that exposes all of it.
3. **Claude Code PreToolUse hooks are the first adapter.** They deliver full tool_input and accept allow/deny/ask/defer, which is exactly the act/ask surface. The auto-mode classifier's "pause after N blocks" is a precedent for abstention UX.
4. **Read build-your-users-mind and Honcho before drafting the schema.** One is the artifact design in miniature; the other is the most mature user-model pipeline.
5. **Calibration is a feature.** Brier-score the engine's predictions against the user's actual decisions and show it in Health. Trust comes from a visible accuracy number.
6. **Autonomy levels vocabulary:** adopt operator / collaborator / consultant / approver / observer for the per-category controls.

## Unverified items
TRACE PyPI downloads; systima repo/license; OTel GenAI stabilization; ChatGPT agent discontinuation; Delphi Series B; Apple iOS 27 shipping; Lindy funding; Copilot Actions GA; Mem0 "Dream" and ChatGPT "Dreaming" (secondary sources only).

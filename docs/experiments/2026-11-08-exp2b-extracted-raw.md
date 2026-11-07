# Owner decisions extracted from session1-conversation.txt

Source: only the conversation file. No other files were read.

## Decisions

**D1. Build it in Rust**
- over: other languages/ecosystems (Grok offered a choice)
- why: "safety, performance, emerging"
- origin: owner_initiated (picked in the pasted Grok thread, which the owner brought in as their own idea)
- evidence: "Rust (safety, performance, emerging)"
- confidence: medium-high (made in the pasted thread, never revisited, assumed from then on)

**D2. Make it an open-source project aimed at wide adoption / becoming a standard tool**
- over: other goals (Grok asked for the primary goal)
- why: wants adoption and impact
- origin: owner_initiated
- evidence: "Open-source contribution that could gain adoption / become a standard tool"
- confidence: high (repeated later in "ship that engine to public world")

**D3. Keep it generic, not tied to payments**
- over: a payments-specific wedge (agentic payments mandates, AP2/x402), which the assistant raised as the open question
- why: not stated beyond the preference; earlier "No need to remain stuck to payments domain"
- origin: owner_initiated (answering the assistant's either/or question)
- evidence: "I wnat it generic"
- confidence: high

**D4. Go in the verifiable decision/effect trace direction**
- over: MCP control plane, deterministic policy engine, sandbox primitives (Grok's other options)
- why: highest adoption potential per Grok's ranking, which the owner quoted back
- origin: owner_approved_proposal (Grok recommended it; owner followed up on it)
- evidence: "verifiable decision/effect trace -- explain more?" / "what can be done in this direction?"
- confidence: medium (shown by interest more than an explicit "yes"; later reframed by D5 as the substrate, not the product)

**D5. The real product is an "organically self-growing" decision engine that infers how the owner would decide in a new situation**
- over: a trace/audit library as the end product; replaying exact past decisions
- why: owner's bigger idea: the agent should work out what the owner would decide, based on the circumstances
- origin: owner_initiated
- evidence: "my bigger idea is to build an organically self growing decison engine"
- confidence: high

**D6. End goal: ship the engine to the public, not just a personal tool**
- over: an engine that only acts in the owner's own workflows (the assistant's option one)
- why: not stated beyond the goal
- origin: owner_initiated (answering the assistant's question)
- evidence: "the end goal is to ship that engine to public world"
- confidence: high

**D7. An installed app with a UI where every user action and setting can be done**
- over: CLI, config files or a library-only product for end users
- why: end users must be able to use it once it is installed
- origin: owner_initiated
- evidence: "everythign must be doable from UI... any user actions must be doable from UI"
- confidence: high

**D8. The UI must let users view and filter decisions, and add or delete them**
- over: a read-only or capture-only decision history
- why: implied by D7, so the user controls their own record
- origin: owner_initiated
- evidence: "what if I want to delte some decision or add some decision from UI too?? or just see and filter"
- confidence: high (phrased as a question, but it is a requirement and the owner raised it)

**D9. Keep the project state in a living plan with a resume workflow, so any session can stop and restart**
- over: depending on a single long session
- why: "I can close this session in middle"
- origin: owner_initiated (the assistant designed PLAN.md and the /resume and /checkpoint skills)
- evidence: "will you make a plan as I can close this session in middle, so how will you resume"
- confidence: medium (mostly a request for an artifact, but it sets a working policy for the project)

**D10. Run a competitor survey next, before drafting the schema**
- over: drafting the schema first
- why: assistant: test the "weak competition" claim first
- origin: owner_approved_proposal
- evidence: "go ahead"
- confidence: medium (short approval of the assistant's stated next action)

**D11. The engine is infrastructure that others plug into their own agents and products; the desktop app is one client**
- over: the assistant's framing of a standalone app competing with platform vendors' built-in memory
- why: "those who want to make their agents smarter will use our tool inside theirs"
- origin: owner_initiated (a correction of the assistant's premise)
- evidence: "people should be able to plug it in into their own products etc..."
- confidence: high

**D12. Business use cases are in scope, not only individuals**
- over: a tool for individuals only
- why: the owner's vision; the assistant reads it as modelling teams' and companies' tacit policies
- origin: owner_initiated
- evidence: "they should use it to solve business problems too..."
- confidence: high

**D13. Put the project under git version control**
- over: an unversioned folder (the assistant left this to the owner)
- why: assistant: the commit history becomes the session-by-session record
- origin: owner_approved_proposal (the owner ran `git init` himself)
- evidence: "git init" (owner ran it), then "commit"
- confidence: medium-high (an action, but it settles project policy)

**D14. Name the project "Phrone"**
- over: Sententia, Volitio, Decidere (runners-up); Arbitrium (rejected)
- why: from phronesis, practical wisdom; free as a crate, npm and PyPI package, and phrone.dev
- origin: owner_approved_proposal (the owner handed the choice to the assistant, which picked and committed it)
- evidence: "choose a great name, futuristic one"
- confidence: medium (delegated; the owner never confirmed the pick explicitly before the conversation ended)

## Total: 14 decisions

## Reversals / reframings
- **The trace library went from product to substrate.** Grok's trace library (D4) stopped being the product when the owner introduced the decision engine (D5). It was demoted, not dropped.
- **Service-only architecture replaced.** After D7, the assistant said the engine "cannot be a library callers embed" and must be a service. D11 reversed that to "embeddable Rust library first, daemon second". The owner never approved the service-only version.
- **The positioning against platform vendors changed.** The assistant framed the project as competing with vendor memory. The owner corrected it to "vendors and builders use our tool inside theirs" (D11).

## Borderline items excluded
- **Tauri stack, local daemon with API, the nine UI screens.** The assistant proposed these after D7. The owner never approved them explicitly; the next message only built on the UI idea.
- **Three delete levels: exclude, retract, forget (per-decision encryption keys).** The same goes for the three add types and append-only replay. All assistant-proposed in answer to D8, with no approval.
- **Critique of Grok's design** (anchoring from day one, in-toto/DSSE envelope, content-addressed payloads with redaction, OpenTelemetry emission, deterministic replay as the developer hook). Assistant recommendations only.
- **Design commitments: local-first by default, model-agnostic, works with zero history, principles as editable text, stakes gating, build order.** Assistant-proposed and saved to memory without explicit approval. "Local-first" fits the owner's later direction, but the owner never stated it.
- **Durability rule (thin, replaceable intelligence layer; data format, verification and UI as the moat).** The assistant's answer to the owner's question about 2030. The owner replied only to correct the vendor framing.
- **Consequences of D11** (Apache 2.0, multi-principal from v0, SDKs moved to Phase 1, embeddable UI components). The assistant derived these. The owner later committed the files that held them, but committing is not approval of their content.
- **"commit" and "/checkpoint".** Requests to save work; they settle no project choice.
- **Switching the model to Fable 5.1 and the pasted test messages** (report, France, ocean poem). Not about the project.
- **Registering phrone.dev and reserving package names.** Assigned to the owner but not done in the conversation.
- **The question "will what we are building survive advancements till 2030".** A question, not a decision.

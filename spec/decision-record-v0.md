# Decision Record — Schema v0 (draft, 2026-11-02; updated 2026-11-07)

Status: **draft for dogfooding**. Nothing is released, so v0 is edited in place until the first release; after that the store must replay v0 forever.

Updated 2026-11-07 for decisions 009–013: principle `status`, `kind` and path scope; provenance `mined`; repository surfaces and `source`; training and compile lineage events (6.17–6.21); forgetting reaches lineage.

## 1. Purpose

One append-only stream of **events** per owner. Events describe decision points, how they were resolved, what happened after, what the engine predicted, which principles exist, and every owner edit. The engine's working state (active decisions, active principles, confidence) is **derived by replay**, never stored as truth.

Design sources: `docs/research/2026-11-02-*.md`. Key borrowed ideas: provenance decides admissibility at write time (build-your-users-mind ledger spec); separate evidence and premise links, two-speed pipeline, contradiction as first-class (Honcho); allow/deny/ask surface and inference of the human's choice (Claude Code hooks); in-toto/DSSE envelope, JCS canonicalization, Ed25519, Rekor/SCITT anchoring (decision 006).

## 2. Envelope

Each event is an in-toto Statement v1, canonicalized with RFC 8785 (JCS), optionally wrapped in DSSE and signed with the owner's device key.

```json
{
  "_type": "https://in-toto.io/Statement/v1",
  "subject": [{ "name": "evt_01J...", "digest": { "sha256": "<sha256 of canonical predicate as stored (content as ciphertext)>" } }],
  "predicateType": "https://reasonfrom.com/decision-record/v0",
  "predicate": { ...Event... }
}
```

Chain: `predicate.header.prev` = sha256 of the previous Statement's canonical bytes (hex). Genesis event has `prev = null`. All hashes (subject digest, `prev`, chain) are computed over the stored bytes, with content-bearing fields already encrypted under the decision's key; never over plaintext (decision 038, formal model §3). Anchoring events (§6.9) periodically commit the head hash externally.

## 3. Common header (every event)

```jsonc
"header": {
  "event_id": "evt_01JBX...",          // UUIDv7; sortable, unique
  "kind": "decision_point.opened",     // see §6
  "schema_version": "0.1.0",
  "principal": { "type": "person" | "team" | "org" | "role", "id": "prn_owner_…" },   // whose judgment this record is about
  "observer":  { "type": "person" | "agent" | "service", "id": "…" },                   // who captured it; (observer, principal) scopes all inference
  "delegation": { "principal": { "type": "team" | "org" | "role", "id": "…" }, "basis": "member" | "role" | "assigned" } | null,   // decided on behalf of a group (decision 016)
  "occurred_at": "2026-11-02T10:15:30.123Z",  // when the thing happened
  "recorded_at": "2026-11-02T10:15:30.400Z",  // when written to the store
  "prev": "9f2c...",                   // hash chain
  "actor": {                            // who wrote this event
    "type": "adapter" | "engine" | "owner_ui" | "cli" | "system",
    "id": "claude-code-hooks@0.1.0"
  },
  "provenance": "human_explicit" | "human_observed" | "human_inferred" | "engine" | "platform" | "backfill" | "mined" | "engine_auto_confirmed",
  "correlation": {                      // optional; for joining events from one surface
    "host": "claude_code" | "kiro" | "antigravity" | "phrone_ui" | "cli" | "…",   // decision 034
    "session_id": "…", "prompt_id": "…", "tool_use_id": "…", "input_hash": "hmac-sha256:…"
  },
  "payload_key_id": "key_7f3a…",        // key that encrypts content-bearing fields; null if none
  "redaction": "none" | "summarized" | "hashed_only"
}
```

### Provenance → admissibility (fixed table, enforced at write time)

| provenance | meaning | admissible as evidence for principles |
|---|---|---|
| human_explicit | owner acted in the UI, answered a question, approved a plan, wrote a rationale | full |
| human_observed | owner's choice observed through a surface (tool ran after a permission prompt) | full |
| human_inferred | owner's choice inferred (no tool ran → deny) | weak (counts at 0.5, never alone sufficient) |
| engine | the engine predicted or acted | never |
| platform | vendor classifier / policy denied or allowed | never |
| backfill | owner-entered past decision without captured context | full for statement, weak for circumstances |
| engine_auto_confirmed | Phrone confirmed a candidate in a category where autonomy was earned (decision 032) | never until audited by the owner or shown in a digest without objection |
| mined | candidate found by a miner in a codebase or its history (`spec/miners-and-compilers-v0.md`) | never, until the owner confirms it (confirmation = human_explicit resolution) |

"Silence is not assent": absence of a choice is never recorded as a choice. It resolves as `unknown` and is not evidence (decision 024). `human_inferred` is only for inferences backed by a positive signal.

## 4. Content-bearing fields and forgetting

Dedup fingerprints (`input_hash`, `path_hash`, `author_hash`, `context_refs[].hash`) are keyed: `hmac-sha256:` + hex(HMAC-SHA-256(secret of the principal, field ‖ 0x00 ‖ value)), never a plain hash, because commands, paths and emails are easy to guess (decision 039 §5, threat T18). Content-addressed references to *encrypted* blobs (`blob:sha256:…`) stay plain. Only the daemon computes fingerprints; adapters and hooks never hold the secret. Fingerprints are kept after a forget (they are not under the decision's key), so they protect against guessing only for someone without the principal's secret.

Fields that may contain personal content are listed per event as `content_fields`. They are encrypted at rest with `payload_key_id`. The chain hashes the stored ciphertext (decision 038), and dedup uses the keyed fingerprints above, so both survive forgetting. A `decision.forgotten` event destroys the key; the record remains, the content does not.

## 5. Core objects

### 5.1 Circumstances
```jsonc
"circumstances": {
  "surface": "claude_code.permission_request" | "claude_code.ask_user_question" | "claude_code.plan_approval" | "mcp.tool_call" | "ui.manual" | "ui.question"
           | "repo.adr" | "repo.agent_rules" | "repo.commit" | "repo.pr_review" | "repo.config",   // mined surfaces (decision 013)
  "domain_tags": ["coding", "git", "filesystem"],   // engine- or owner-assigned, editable
  "project": { "path_hash": "hmac-sha256:…", "name": "ai-brain" },
  "subject": {                                       // the thing being decided about
    "type": "tool_call" | "plan" | "question" | "free",
    "tool_name": "Bash",
    "input_hash": "hmac-sha256:…",                        // canonical tool_input
    "input_ref": "blob:sha256:…",                    // content-addressed, encrypted
    "summary": "Run `npm test` in project root"      // content field, redacted
  },
  "context_refs": [ { "type": "prompt" | "file" | "message", "hash": "hmac-sha256:…", "ref": "blob:…" } ],
  "environment": { "permission_mode": "default", "agent": "claude-code", "agent_version": "…" },
  "summary": "Agent wants to run tests after editing parser",  // content field
  "source": {                                       // only for mined records (provenance = mined)
    "repo": { "path_hash": "hmac-sha256:…", "name": "ai-brain" },
    "commit": "a1b2c3…", "path": "docs/decisions/004-ui-is-the-product.md", "span": [12, 30],
    "author_hash": "hmac-sha256:…",                        // compared with the principal's known identities
    "quote": "…",                                     // content field; kept next to any paraphrase
    "miner": "adr@0.1.0",
    "relation": "own" | "team" | "external"            // external = context only, never evidence (decision 018)
  }
}
```

### 5.2 Options
```jsonc
"options": [
  { "id": "allow", "label": "Allow once", "kind": "allow" },
  { "id": "allow_always", "label": "Always allow npm test", "kind": "allow_persist" },
  { "id": "deny", "label": "Deny", "kind": "deny" },
  { "id": "opt_a", "label": "Use SQLite", "kind": "choice" },
  { "id": "custom", "label": null, "kind": "custom" }
]
```
`kind ∈ {allow, allow_persist, deny, choice, defer, custom}`. Surfaces with implicit options (permission prompts) still enumerate them so predictions have a target space.

### 5.3 Stakes
```jsonc
"stakes": {
  "reversibility": "reversible" | "partially_reversible" | "irreversible",
  "reach": "local" | "shared" | "external",            // own machine / team-visible / third parties
  "blast_radius": "low" | "medium" | "high",
  "categories": ["filesystem_write", "network", "money", "credentials", "deletion", "communication"],
  "source": "declared" | "inferred" | "owner_set",
  "confidence": 0.8                                     // of the stakes inference
}
```
Stakes are a separate axis from prediction confidence. Autonomy policy consults both.

Inferred stakes may only raise caution. Lowering below the category default needs `source: "owner_set"`; unknown tools default to irreversible + external (decision 019).

### 5.4 Choice
```jsonc
"choice": {
  "option_id": "allow" | null,
  "custom_text": null,                                  // content field, when option kind = custom
  "decider": "human" | "engine" | "platform",
  "choice_source": "observed" | "inferred" | "stated",
  "inference_confidence": 1.0,                          // 1.0 for observed/stated
  "rationale": { "text": "…", "source": "human_stated" | "engine_generated" | "none" },  // content field
  "prediction_id": "evt_…"                              // if engine decided or a prediction existed
}
```

### 5.5 Principle
```jsonc
"principle": {
  "principle_id": "prn_01J…",
  "status": "proposed" | "active" | "retired" | "rejected",   // only active is used by predict/decide (decision 009)
  "kind": "constraint" | "preference" | "procedure" | "approval" | "context",   // drives compilers (decision 013)
  "statement": "When a tool wants to run the project's own test command, allow it without asking.",
  "when": { "domain_tags": ["coding"], "surfaces": ["claude_code.permission_request"], "subject_match": { "tool_name": "Bash", "argv_prefix": [["npm", "test"], ["cargo", "test"]], "cwd_scope": "project" } },   // parsed single simple command; pipes, &&, ;, redirects never match (decision 025)
  "then": { "option_kind": "allow", "autonomy_hint": "act" | "act_notify" | "ask" },
  "scope": { "projects": ["*"], "paths": ["core/**/*.rs"], "valid_from": "…", "valid_to": null },   // paths = glob patterns; compile to fileMatch / globs / applyTo
  "authored_by": "engine" | "owner",
  "basis": "observed" | "hypothetical" | "imported",   // hypothetical starts at weight 0.5 (decision 017)
  "confidence": {
    "predictive_accuracy": 0.92,     // fraction of admissible past decisions this principle predicts correctly
    "support": 11, "contradictions": 1, "weak_support": 2,
    "evaluated_at": "…", "evaluation_set_hash": "sha256:…"
  },
  "evidence": [ { "event_id": "evt_…", "weight": 1.0 } ],      // decision_point.resolved events
  "premises": [ "prn_…" ],                                        // parent principles (inductive)
  "flags": { "pinned": false, "always_ask": false, "excluded": false },
  "supersedes": "prn_…" | null
}
```
Confidence is **computed**, never authored. Owner-authored principles start with `predictive_accuracy = null` until evaluated. `always_ask` overrides any autonomy.

### 5.6 Prediction
```jsonc
"prediction": {
  "decision_point_id": "evt_…",
  "probabilities": { "allow": 0.86, "allow_always": 0.04, "deny": 0.10 },
  "likely_option": "allow",
  "confidence": 0.86,
  "method": {
    "principles_applied": [ { "principle_id": "prn_…", "weight": 0.7 } ],
    "neighbors": [ { "event_id": "evt_…", "similarity": 0.91, "choice": "allow" } ],
    "consensus": true                 // all admissible principles agree
  },
  "abstain": false,
  "abstain_reason": null | "low_confidence" | "no_consensus" | "out_of_distribution" | "stakes_gate" | "always_ask",
  "autonomy": { "level_applied": "approver", "would_act": true },
  "model": { "provider": "…", "name": "…", "version": "…", "prompt_hash": "sha256:…" },
  "execution_authorized": false      // constant; actions are separate events
}
```

### 5.7 Question and link (decision 030)
```jsonc
"question": {
  "question_id": "q_01J…",
  "text": "Which transport should the local API use: gRPC or HTTP+JSON?",   // canonical, short, neutral
  "scope": { "project": "phrone", "area": "api", "referent": null },     // same words + different referent = different question
  "status": "open" | "answered" | "superseded",
  "inferred": false,                       // true = never asked out loud; needs owner confirmation
  "instances": [                            // verbatim evidence, never edited (content-bearing, forgettable)
    { "instance_id": "qi_…", "text": "which one is more efficient - grpc or http?", "asked_by": "owner" | "assistant" | "other", "source_ref": "session:…#turn", "at": "…" }
  ]
}
"link": {
  "link_id": "lnk_…",
  "type": "same_as" | "part_of" | "answers" | "raises" | "assumes" | "supersedes" | "reverses" | "follows",
  "from": "qi_… | q_… | evt_… (decision) | fact_…",
  "to":   "q_… | evt_… | fact_…",
  "status": "proposed" | "confirmed" | "rejected",      // only confirmed links drive recall and needs-review
  "basis_quote": "…"                                     // why the extractor proposed it
}
}
"fact": {                                    // decision 031: exists only as what decisions rest on
  "fact_id": "fact_…",
  "statement": "Single user, one machine.",
  "scope": { "project": "phrone" },
  "kind": "observed" | "stated" | "experiment",
  "source_ref": "session:…#turn | doc path | experiment id",
  "as_of": "2026-11-08",
  "status": "proposed" | "confirmed" | "withdrawn"
}
```
Allowed pairs: `same_as` instance → question; `part_of` question → question; `answers` decision → question; `raises` decision|fact → question; `assumes` decision → decision|fact; `supersedes` / `reverses` decision → decision; `follows` any → any (soft, time order only).

Questions are required for decisions only; facts and principles need none. The extractor proposes a fact only as the target of a candidate decision's `assumes` link; facts never compile to tool artifacts (decision 031).

Every decision also carries `approval { quote, certainty: "clear" | "uncertain", added_after_approval: ["…"] }`.

## 6. Event kinds

| kind | provenance allowed | payload | notes |
|---|---|---|---|
| 6.1 `decision_point.opened` | human_observed, backfill, engine (for ui.question) | circumstances, options, stakes, `state: "pending"` | adapters open; engine opens when it needs to ask |
| 6.2 `decision_point.resolved` | human_explicit, human_observed, human_inferred, engine, platform | `decision_point_id`, choice | one or more per point (later supersedes earlier if provenance stronger) |
| 6.3 `outcome.observed` | human_explicit, human_observed, engine | `decision_point_id`, `status: success\|failure\|blocked\|unknown`, `explicit_user_feedback: bool`, `feedback: {kind: praise\|correction\|reissue\|none, text}` (content) | lexicon-derived feedback must set `explicit_user_feedback=false` |
| 6.4 `prediction.created` | engine | prediction | always before any engine action |
| 6.5 `action.taken` | engine | `decision_point_id`, `prediction_id`, `option_id`, `surface_response` (what was returned to the hook) | engine acting on the owner's behalf |
| 6.6 `principle.introduced` / `principle.revised` / `principle.retired` | engine, human_explicit | principle (full snapshot) | revised carries `supersedes`; retired carries `reason` |
| 6.7 `principle.evaluated` | engine | `principle_id`, confidence block | periodic re-scoring; keeps history of accuracy |
| 6.8 `contradiction.noted` | engine | `principle_ids: [a, b]`, `example_event_ids`, `summary` | never auto-resolved; surfaced to owner |
| 6.9 `anchor.published` | system | `head_hash`, `anchor: {type: rekor\|scitt\|tsa\|file, ref, receipt}` | external commitment of the chain head |
| 6.10 `decision.amended` | human_explicit | `decision_point_id`, `patch` (JSON Merge Patch on circumstances/choice/stakes), `reason` | original stays; replay applies patch |
| 6.11 `decision.excluded` / `decision.included` | human_explicit | `decision_point_id`, `reason` | engine ignores excluded in principle extraction |
| 6.12 `decision.retracted` | human_explicit | `decision_point_id`, `reason` | hidden from all views; still in chain |
| 6.13 `decision.forgotten` | human_explicit | `decision_point_id`, `payload_key_ids_destroyed: [...]` | content destroyed; hashes remain |
| 6.14 `question.answered` | human_explicit | alias of `decision_point.resolved` for `ui.question` surfaces | kept distinct for UI filtering |
| 6.15 `autonomy.policy_set` | human_explicit | `category`, `level: operator\|collaborator\|consultant\|approver\|observer`, `stakes_override` | per-category autonomy configuration is itself an event |
| 6.16 `calibration.computed` | engine | window, `multiclass_brier`, `top1_accuracy`, `log_loss`, `n`, `excluded_custom` | shown in Health |
| 6.17 `training_policy.set` | human_explicit | `scope {categories, surfaces, projects}`, `allowed: bool`, `recipients: [principal \| org \| "self"]`, `content: full\|redacted\|hashed_only` | consent for training is itself an event; default = not allowed |
| 6.18 `dataset.exported` | human_explicit, system | `dataset_id`, `head_hash`, `projection` (sft\|preference\|classification\|eval), `filters`, `included_event_ids_root` (Merkle root), `count`, `manifest_digest`, `recipient` | lineage: which decisions left the store, in what shape, for whom |
| 6.19 `model.registered` | human_explicit | `model_id`, `trained_on: [dataset_id]`, `artifact_digest`, `role: policy_plugin\|external` | lets forget warn "this decision is in model X" and lets a trained model plug in as a policy engine |
| 6.20 `source.scanned` | system | `repo`, `commit`, `miners: [..]`, `counts {candidates, duplicates, conflicts}` | marks how far a repo has been mined; re-scans are incremental from here |
| 6.21 `artifacts.compiled` | human_explicit | `target` (claude_code\|cursor\|kiro\|copilot\|agents_md\|…), `paths`, `file_digests`, `principle_ids`, `head_hash` | which generated file came from which principles; digests detect hand edits |
| 6.22 `question.recorded` / `question.revised` | human_explicit, mined, engine | question (full snapshot) | engine/mined questions are proposals until confirmed |
| 6.23 `link.proposed` / `link.confirmed` / `link.rejected` | engine, mined (proposed); human_explicit (confirm/reject) | link | decision 030 |
| 6.22b `fact.recorded` / `fact.revised` / `fact.withdrawn` | human_explicit, mined, engine | fact | decision 031; engine/mined facts are proposals until confirmed |
| 6.23b `learning.updated` | engine | `loop: L1\|L2\|L3\|L4`, `change` (prompt examples / threshold / ranking weights), `metric_before`, `metric_after`, `trained_on_event_ids_root` | only owner-reviewed events may be inputs (decision 032) |
| 6.23c `autonomy.earned` / `autonomy.revoked` | engine (earned/revoked by rule), human_explicit (owner switch) | `category`, `precision_lower_bound`, `n`, `audit_rate` | L5 unlock and fallback |
| 6.24 `review.flagged` / `review.cleared` | engine (flag), human_explicit (clear) | `target_id`, `cause_id` (the superseded/reversed decision or revised/withdrawn fact), `path` | needs-review propagation; never changes a decision by itself |

Autonomy level vocabulary (Feng, McDonald, Zhang 2025): **operator** (engine acts, no notice) · **collaborator** (acts and notifies) · **consultant** (recommends, owner decides) · **approver** (asks, acts on yes) · **observer** (records only).

## 7. Replay rules (derived state)

- A decision point's effective choice is the `resolved` event with the strongest provenance; ties go to the latest. Order: human_explicit > human_observed > backfill > human_inferred > engine_auto_confirmed > mined > platform > engine.
- A point with an `action.taken` has decider `engine` and is never evidence; only an `owner_ui` override resolution can make it evidence (decision 023).
- A point resolved `unknown` is never evidence (decision 024).
- `excluded`/`retracted`/`forgotten` set flags; `included` clears `excluded`.
- A `mined` resolution is never evidence. A later `human_explicit` resolution of the same point (owner confirmation) makes it evidence at weight 1.0.
- `forgotten` also marks every `dataset.exported`, `model.registered` and `artifacts.compiled` whose inputs included the point as stale (lineage is computed by replay).
- Derived indexes (full-text, vector, graph) are rebuilt from the chain and never hold truth. A `forgotten` point is purged from all of them before the forget is reported complete (decision 015). Each vector records its embedding model and version.
- `amended` patches are applied in order on top of the original.
- A principle's effective state is its latest `introduced|revised` snapshot plus the latest `evaluated` confidence, unless `retired`.
- Admissible evidence set for extraction = resolved decision points with provenance in {human_explicit, human_observed} at weight 1.0, {human_inferred, backfill-circumstances} at 0.5, not excluded/retracted, not engine/platform decided.
- **Question model (decision 030).** A question's status is `answered` while a confirmed `answers` link points to it from a non-superseded decision. When a decision is superseded or reversed, or a fact is revised or withdrawn, replay emits `review.flagged` for every decision reachable through confirmed `assumes` links (transitively). `follows` links never flag. A flag stays until the owner clears it, revises the decision or reverses it.
- Recall matches a new question instance to canonical questions with the same scope only; a match across scopes is shown as "related", never as "already decided".
- Nothing is ever deleted from the chain. Verification = recompute every `prev`, check every subject digest, check signatures if present, check anchors if present.

## 8. Minimal worked example (Claude Code permission prompt)

1. Hook `PermissionRequest` → `decision_point.opened` (provenance human_observed, surface claude_code.permission_request, options allow/allow_always/deny, stakes inferred: reversible/local/low, categories [filesystem_write]).
2. Engine → `prediction.created` (p_allow 0.86, consensus true, autonomy level for category "filesystem_write" = approver → would_act false because approver requires asking).
3. Hook returns nothing; human sees the prompt. `PostToolUse` arrives with matching correlation → `decision_point.resolved` (choice allow, decider human, choice_source observed, inference_confidence 1.0).
4. `outcome.observed` (status success, explicit_user_feedback false).
5. Nightly: `principle.evaluated` updates accuracy of the "allow own test command" principle; `calibration.computed` updates Brier.

If the owner later sets `autonomy.policy_set {category: filesystem_write, level: collaborator}`, step 3 becomes `action.taken` with `surface_response.permissionDecision = "allow"` and the owner gets a notification.

## 9. Open questions for v0.2

- ~~Multi-principal~~ → one principal per record plus `delegation` (decision 016).
- Embedders: which header fields are mandatory for an SDK emitter with no UI (minimum viable record)?

- Represent `when` conditions as structured matchers only, or allow an LLM-evaluated natural-language condition with a cached verdict per decision point?
- Should `human_inferred` deny ever be upgraded by the transcript's `permissionDecision` field (undocumented)?
- Per-event keys vs per-day keys for crypto-shredding: cost vs granularity.
- Does `question.answered` deserve to exist or is the surface filter enough?
- How to express "options were not enumerable" (free-form decisions) for calibration purposes: exclude, or treat as binary accept/reject of the engine's suggestion?

## 10. JSON Schema

`spec/schema/decision-record.v0.schema.json` (closed objects; `additionalProperties: false` everywhere). To be written alongside the Rust types so one is generated from the other.

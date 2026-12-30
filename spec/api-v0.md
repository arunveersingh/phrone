# Phrone API — v0 sketch (draft, 2026-11-07)

Status: **sketch for review**. This is the one public surface used by embedders, the desktop UI, the CLI and adapters. Nothing reaches the core any other way. It builds on `spec/decision-record-v0.md` (the record format) and decisions 004–013.

## 1. Principles of the surface

1. **One contract, three bindings.** The canonical API is the Rust library (`phrone-core`). The daemon exposes the same operations over local HTTP+JSON. The Python (PyO3) and TypeScript (napi-rs) SDKs bind the library directly (embedded mode) or talk to the daemon (sidecar mode). Operation names, inputs and outputs are the same in all three.
2. **Writes are events.** Every mutating call appends one or more events from the schema (§6 there). The API never edits the store in place. Convenience calls (e.g. `principles.update`) are named for the user's intent and documented by the events they emit.
3. **Reads are replays.** Every query reads derived state (§7 of the schema). Each response carries `head` (the hash the state was derived at), so clients can detect staleness and get read-your-writes.
4. **Provenance is bound to the caller, not claimed by it.** The token decides which provenance values a client may write (§3). An adapter can never write `human_explicit`. This turns the admissibility table into an enforced property.
5. **Fail safe on the hot path.** If `decide` cannot answer within its budget, the answer is `ask`. Silence is never permission.
6. **Principal-scoped everything.** Every call names a principal, or inherits one from the token. Cross-principal reads need an explicit grant.
7. **One operation catalog** (decision 010). Every operation is defined once, with JSON Schema inputs and outputs, in `spec/api/operations.v0.json`. The HTTP binding and the SDKs are generated from it; a gRPC binding could be added later over the same core.

## 2. Transport (daemon mode)

| Aspect | v0 choice | Why |
|---|---|---|
| Wire | HTTP/1.1 + JSON, RFC 8785 canonical bodies on write | Universal; every language and the Tauri webview speak it; canonical bytes give hashes that reproduce |
| Socket | Unix domain socket `$PHRONE_HOME/run/phrone.sock` (named pipe on Windows); loopback TCP opt-in for embedders in containers | No network exposure by default |
| Versioning | Path prefix `/v0/`; `Phrone-Api-Version` response header; additive changes within a major only | Embedders need stability promises |
| Streaming | Server-Sent Events at `/v0/events/stream` | Simple; works in webviews; no WebSocket dependency |
| Errors | `application/problem+json` (RFC 9457) with stable `type` URIs: relative references `/problems/<name>` (for example `/problems/owner-only`) | Machine-readable, standard |
| Idempotency | `Idempotency-Key` header on every write; key + body hash stored 24h | Hooks retry; duplicates would corrupt evidence counts |
| Pagination | Cursor (`after=<event_id>`); UUIDv7 ids sort by time | Append-only store, stable ordering |

Decided in 010. Alternatives considered: gRPC (codegen toolchain, weak webview support, Protobuf must be converted to canonical JSON before hashing), JSON-RPC (loses status codes and problem+json). Revisit only if `decide` p99 misses budget in Phase 1.

### 2.1 Owner route (specs/R1a, decisions 065, 068; D2d)
A second socket, `<home>/run/owner.sock` (0600), exists only when the OS presence check is available at start. One JSON object per line each way, at most 64 KiB. The first message names the purpose: `{"open":"review"}`, `{"open":"forget","id":<decision id>}`, or `{"open":"anchor-accept","role":<global|turns|p-…>}`. `phroned` answers `{"asking":…}`, runs the presence check itself (Touch ID or the login password, LocalAuthentication), then `{"open":true}` or `{"open":false,"why":…}`. An `anchor-accept` for a role that is not replaced is refused before any check. A passed check is bound to its connection; a session closes after 5 minutes idle or 60 minutes in all. Requests: in `review`, `queue`, `questions`, `confirm`, `resolve`, `reject`, `edit`; in `forget`, `preview`, `forget {token}`; in `anchor-accept`, `accept`. Every answer is `{"ok":…}` or `{"error":{type,detail}}`. Clients: `phrone review`, `phrone forget <id>`, `phrone anchor accept <role>`.

## 3. Auth and roles

Tokens are local capability tokens, issued from the UI (Connections screen) and stored in the OS keychain. Each token binds:

```jsonc
{
  "token_id": "tok_01J…",
  "role": "owner_ui" | "adapter" | "embedder" | "engine_worker" | "importer" | "verifier",
  "principals": ["prn_owner_…"],               // which principals it may touch
  "observer": { "type": "agent", "id": "claude-code-hooks@0.1.0" },  // stamped on every event it writes
  "scopes": ["events:emit", "decide", "query:decisions"],
  "expires_at": "…" | null
}
```

| role | may write provenance | typical scopes |
|---|---|---|
| owner_ui | human_explicit, backfill | everything |
| adapter | human_observed, human_inferred, platform; `mined` for miners | typed calls: decisions, decide, candidates:write, query:own |
| embedder | human_observed, human_inferred, human_explicit **only if** the embedder declares an attested review UI (flagged on the record as `observer.attested_ui=true`) | typed calls: decisions, decide, predict, query, principles:read |
| engine_worker | engine | principles:write, predictions, calibration |
| importer | as recorded in the imported bundle, after verification | events:emit only; issued from the UI, short-lived (decision 011) |
| verifier | none | verify, export:public |

The core stamps `actor`, `observer` and the allowed `provenance` from the token. A client may request a weaker provenance than its maximum, never a stronger one (`403 provenance-not-permitted`).

## 4. Operations

Grouped by resource. `→` lists the events emitted. All writes return `{ event_ids: [...], head }`.

### 4.1 Events (low level)
| Op | HTTP | Notes |
|---|---|---|
| `events.emit(event[])` | `POST /v0/events` | **importer role only** (decision 011). Raw append of schema events; header fields the core owns (`event_id`, `recorded_at`, `prev`, `actor`, `observer`) are rejected if supplied. Batch is atomic. |
| `events.get(id)` | `GET /v0/events/{id}` | Includes envelope and signature; content fields decrypted if caller is permitted and key not destroyed |
| `events.list(filter, cursor)` | `GET /v0/events` | Raw stream in chain order |
| `events.stream(filter)` | `GET /v0/events/stream` (SSE) | Live tail; UI feed and Pending questions subscribe here |

### 4.2 Decision points (what adapters and embedders mostly use)
| Op | HTTP | → events |
|---|---|---|
| `decisions.open(circumstances, options, stakes?, correlation)` | `POST /v0/decisions` | `decision_point.opened`; returns `decision_point_id` |
| `decisions.resolve(id, choice)` | `POST /v0/decisions/{id}/resolve` | `decision_point.resolved` |
| `decisions.resolve_by_correlation(correlation, choice)` | `POST /v0/decisions:resolve` | Same; matches on `tool_use_id` or `input_hash` (used by PostToolUse, which does not know the decision id) |
| `decisions.outcome(id, outcome)` | `POST /v0/decisions/{id}/outcome` | `outcome.observed` |
| `decisions.get(id)` | `GET /v0/decisions/{id}` | Derived view: effective choice, amendments applied, flags, linked predictions, actions, principles that cite it |
| `decisions.query(filter, sort, cursor)` | `GET /v0/decisions` | Feeds the Decisions screen; filter fields below |
| `decisions.amend(id, patch, reason)` | `PATCH /v0/decisions/{id}` | `decision.amended` (JSON Merge Patch) |
| `decisions.exclude / include(id, reason)` | `POST /v0/decisions/{id}/exclude` / `/include` | `decision.excluded` / `.included` |
| `decisions.retract(id, reason)` | `POST /v0/decisions/{id}/retract` | `decision.retracted` |
| `decisions.forget(id, confirm_token)` | `POST /v0/decisions/{id}/forget` | `decision.forgotten`; needs a short-lived confirm token from a prior `GET …/forget/preview` that lists affected principles |
| `decisions.backfill(statement, circumstances?, choice)` | `POST /v0/decisions:backfill` | `opened` + `resolved`, provenance backfill |

Every edit call returns `affected_principles: [{principle_id, evidence_weight_delta}]` so the UI can offer re-derivation (decision 005).

**V1 subset (decision 067; specs/V1), the only part of `decisions.query` served today.** `GET /v0/decisions`, read-only, only for the verified `phrone` binary (as §4.11; otherwise `403 forbidden`). Query string: `origin` (`owner_approved_proposal`, the default, or `all`), `from` (`YYYY-MM-DDTHH:MM:SS[.f]Z`), `project` (an absolute directory or `global`), `host`, `limit` (1–1000, default 100); each at most once; anything else is `400 invalid-field`. Lists extraction candidates (`decision.proposed`, `extractor: rules-v1`) of every open store, newest first: `200 {decisions: [{id, store, recorded_at, origin, state, statement, approval, source}], more, left_out: {forgotten, unreadable}, stores_not_open}`.

**Query filter** (all optional, AND-combined): `principal`, `observer`, `surface[]`, `domain_tags[]`, `project`, `time {from,to}`, `stakes {reversibility[], reach[], categories[]}`, `decider[]`, `provenance[]`, `overridden: bool` (human choice ≠ prediction), `outcome_status[]`, `principle_id`, `flags {excluded, retracted, forgotten}`, `text` (full-text over decrypted content, local index only). Saved views are UI state, not API objects, in v0.

### 4.3 Predict and decide (the hot path)
| Op | HTTP | → events |
|---|---|---|
| `predict(decision_point_id \| draft)` | `POST /v0/predict` | `prediction.created` when given an id; a draft (no id) is a dry run and emits nothing |
| `decide(decision_point_id \| open_request, budget_ms?)` | `POST /v0/decide` | `decision_point.opened` (if needed) → `prediction.created` → either `action.taken` or nothing (ask) |

`decide` response:
```jsonc
{
  "decision_point_id": "evt_…",
  "prediction_id": "evt_…" | null,
  "verdict": "act" | "act_notify" | "ask" | "defer" | "observe",
  "option_id": "allow" | null,         // set when verdict is act/act_notify
  "surface_response": { … },           // ready-to-return payload for known surfaces, e.g. Claude Code PreToolUse hookSpecificOutput
  "reason": "principle prn_… (acc 0.92, n=11); category filesystem_write = collaborator",
  "abstain_reason": null | "low_confidence" | "no_consensus" | "out_of_distribution" | "stakes_gate" | "always_ask" | "timeout",
  "head": "9f2c…"
}
```
Rules:
- Default budget 150 ms (Claude Code hooks need <200 ms end to end). On timeout, return `verdict: ask, abstain_reason: timeout` and finish writing the prediction asynchronously.
- `act` is only possible when: a prediction exists, it does not abstain, the autonomy policy for every stakes category on the point permits it, and no matching principle has `always_ask`. Irreversible or external reach defaults to `ask` regardless of policy until the owner lowers it explicitly (`stakes_override`).
- The LLM is never on the hot path in v0. `decide` uses precomputed principles, embedding kNN and the autonomy table. Principle extraction runs in the engine worker.
- `decide` is idempotent on `correlation.tool_use_id`.

### 4.4 Principles
| Op | HTTP | → events |
|---|---|---|
| `principles.list(filter)` / `get(id)` | `GET /v0/principles[/{id}]` | Derived: latest snapshot + latest evaluation + evidence |
| `principles.create(statement, when, then, scope)` | `POST /v0/principles` | `principle.introduced` (authored_by owner, confidence null until evaluated) |
| `principles.update(id, patch)` | `PATCH /v0/principles/{id}` | `principle.revised` (full new snapshot, `supersedes`) |
| `principles.merge(ids[], statement)` | `POST /v0/principles:merge` | `introduced` (premises = ids) + `retired` × n |
| `principles.split(id, [statement…])` | `POST /v0/principles/{id}:split` | `introduced` × n + `retired` |
| `principles.retire(id, reason)` | `DELETE /v0/principles/{id}` | `principle.retired` |
| `principles.set_flags(id, {pinned, always_ask, excluded})` | `POST /v0/principles/{id}/flags` | `principle.revised` |
| `principles.evaluate(id? )` | `POST /v0/principles:evaluate` | Enqueues a job; job emits `principle.evaluated` |
| `principles.rederive(scope)` | `POST /v0/principles:rederive` | Enqueues extraction; returns `job_id`; results arrive as proposed principles for owner review |
| `contradictions.list()` | `GET /v0/contradictions` | From `contradiction.noted`; resolution is a principle edit |

Engine-proposed principles stay `proposed` and are never used by `decide` (or `predict`) until the owner accepts them (decision 009). Accepting emits `principle.revised` with `authored_by` unchanged and `status: active`. No auto-accept in v0.

### 4.5 Questions
| Op | HTTP | → events |
|---|---|---|
| `questions.list(state=pending)` | `GET /v0/questions` | Decision points with surface `ui.question`, plus `ask` verdicts waiting on the owner |
| `questions.answer(id, choice, rationale?)` | `POST /v0/questions/{id}/answer` | `question.answered` |

### 4.6 Autonomy
| Op | HTTP | → events |
|---|---|---|
| `autonomy.get()` | `GET /v0/autonomy` | Effective table per category, with defaults marked |
| `autonomy.set(category, level, stakes_override?)` | `PUT /v0/autonomy/{category}` | `autonomy.policy_set`; lowering the bar on irreversible/external categories needs a confirm token, as forget does |

### 4.7 Explain
| Op | HTTP | Notes |
|---|---|---|
| `explain(event_id)` | `GET /v0/explain/{event_id}` | For any prediction or action: principles applied with weights, neighbour decisions, autonomy rule, stakes, model id and prompt hash. Read-only; built by replay. |

### 4.8 Verify, export, anchor
| Op | HTTP | Notes |
|---|---|---|
| `verify(range?)` | `POST /v0/verify` | Recompute `prev` chain, subject digests, signatures, anchors. Returns `{ok, head, checked, failures[]}`. Same code as the standalone verifier CLI. |
| `export(format, principals, include_content)` | `POST /v0/export` | `bundle` (DSSE envelopes + blobs + keys if requested) or `public` (no content, verifiable by third parties) |
| `import(bundle)` | `POST /v0/import` | Verifies before accepting; imported events keep their original chain as a linked sub-chain |
| `anchor.publish(target)` | `POST /v0/anchor` | `anchor.published` |
| `anchor.state(store?, seq?)` | `GET /v0/anchor` | Read-only (decision 074 §2, specs/D2a). Without a query: the anchor state, the last acknowledged time, the log check summary, and per open store its id, head seq and fingerprint (`xxxx-xxxx-xxxx-xxxx`, the first 8 bytes of the head hash). With `?store=<id>&seq=<n>`: the fingerprint at that seq, or `fingerprint: null, result: "no-event"`; an unknown store is 404. Since D2d (decision 075 §2) also `replaced` (per role: `role`, `anchored_store`, `open_store`, `anchored_at`), `accepted_pending` (accepted roles whose store has no event yet), `not_open` (anchored store ids not open now, newest first, at most 50: `store`, `role` or null, `last_at`) and `not_open_total`; the state `replaced` ranks below `mismatch` and above the D2a errors. Verified `phrone` only. |
| `delete_all(confirm_token)` | `POST /v0/principals/{id}:delete` | Destroys every key for the principal and removes the store; the only non-append operation, owner_ui only |

### 4.8b Training datasets (decision 012, see §8)
| Op | HTTP | Notes |
|---|---|---|
| `training.policy.get / set` | `GET/PUT /v0/training/policy` | → `training_policy.set`; owner_ui only |
| `datasets.preview(spec)` | `POST /v0/datasets:preview` | Counts, provenance mix, excluded rows, sample rows; emits nothing |
| `datasets.export(spec)` | `POST /v0/datasets` | Writes JSONL + signed manifest; → `dataset.exported`; returns `dataset_id` |
| `datasets.list / get` | `GET /v0/datasets[/{id}]` | Lineage view; shows decisions forgotten since export |
| `models.register(model)` | `POST /v0/models` | → `model.registered` |

### 4.8c Mining and compiling (decision 013, see `spec/miners-and-compilers-v0.md`)
| Op | HTTP | Notes |
|---|---|---|
| `sources.scan(repo, miners[])` | `POST /v0/sources:scan` | Job; candidates written with provenance `mined`; → `source.scanned` |
| `candidates.list(filter)` | `GET /v0/candidates` | Grouped, deduplicated, conflicts flagged, ordered by expected value |
| `candidates.confirm / edit / reject(ids)` | `POST /v0/candidates:confirm` … | Confirm → `decision_point.resolved` (human_explicit); reject → `decision.excluded`; owner_ui only |
| `compile.targets()` | `GET /v0/compile/targets` | Installed compilers and the formats they emit |
| `compile.preview(target, scope)` | `POST /v0/compile:preview` | Returns the file diff; writes nothing |
| `compile.apply(target, scope)` | `POST /v0/compile:apply` | Writes files; → `artifacts.compiled`; owner_ui only |
| `compile.drift()` | `GET /v0/compile/drift` | Generated files edited by hand since the last compile, as proposed revisions |

### 4.9 System
| Op | HTTP | Notes |
|---|---|---|
| `health()` | `GET /v0/health` | Daemon status, adapters last seen, counts, last re-derivation, latest calibration |
| `tokens.*` | `/v0/tokens` | owner_ui only; issue, list, revoke |
| `jobs.get(id)` | `GET /v0/jobs/{id}` | Async engine work (evaluate, rederive, export) |

### 4.10 Turns (decision 052 Q6; specs/D1)
| Op | HTTP | → events |
|---|---|---|
| `turns.append(turn)` | `POST /v0/turns` | `turn.captured` in `turns.db` (not a project db); the shim's target (decisions 033 §1, 034 §2) |

Body, all strings: `{ "turn_id", "host", "session_id", "project", "role": "owner" \| "agent", "text" }`, optional `occurred_at` (RFC 3339). Any other field is refused; a field the core owns (`provenance`, `standing`, `actor`, `observer`, `caller`) is refused with `core-owned-field` (the daemon sets standing and caller from the connection, never the client). `host` may not contain `:` (the session's content key is `turn:<host>:<session_id>`). The text is stored only encrypted under that key.

Every write carries `Phrone-Seq`: 1 for the first write on a connection, then the previous value plus 1; anything else is `409 bad-sequence` and nothing is written. A `turn_id` already stored is `409 duplicate-turn`, naming the stored `event_id` (this replaces `Idempotency-Key` for turns). Returns `201 { event_id, standing, head }` with `standing` one of `human_observed` (a verified caller's owner turn under the session cap), `unverified`, `over_cap` or `agent`. Errors are problem+json with `type` `/problems/<name>` (`/problems/bad-sequence`, `/problems/duplicate-turn`, `/problems/core-owned-field`, ...).

A shim that lost a response (it cannot tell whether the turn was stored) retries on a **new** connection: on the same connection the retry carries the same `Phrone-Seq` and gets `bad-sequence` (or, with the next number, would not be a retry); on a new connection (`Phrone-Seq: 1`) a stored turn gets `duplicate-turn` naming the stored `event_id`, and an unstored one is stored.

### 4.11 Extraction (decision 061 §1; specs/E1a)
| Op | HTTP | → events |
|---|---|---|
| `extract.run(filter)` | `POST /v0/extract` | `decision.proposed` (actor `phroned@<version>`, provenance `engine`) in the session's project store, else `global.db` |

Only the verified `phrone` binary may call it: the caller's executable hash must equal the daemon's expected shim (decision 052). Any other caller, or every caller when no expected shim is known, gets `403 forbidden`, and nothing is read or written. Body: `{}`, `{"host": h}` or `{"host": h, "session_id": s}`; any other key, a wrong type, or `session_id` without `host` is `400 invalid-field`; a body that is not a JSON object is `400 bad-request`. The job runs on the writer thread. Returns `200 { sessions, proposals, approved, assistant_only, already, waiting }`. Mode none (rules) only; see specs/E1a R3–R10 for the rules and the candidate's content.

## 5. Minimum viable embedder (answers schema §9 question 2)

An embedder with no UI needs four calls: `decisions.open`, `decide`, `decisions.resolve` (when a human answered), `decisions.outcome`. Header fields it must supply: `principal` (or token default), `occurred_at`, `correlation` (any one id), `circumstances.surface`, `circumstances.subject`, `options`. Everything else is stamped by the core or optional. Stakes default to `inferred` with `reversibility: irreversible, reach: external` until the embedder declares them, so an under-specified integration asks rather than acts.

## 6. Claude Code adapter walk-through

```
PermissionRequest → POST /v0/decide {open_request: {surface: claude_code.permission_request, subject: tool_call…, correlation}}
                    (points open ONLY here, on AskUserQuestion and on ExitPlanMode — decision 022;
                     calls allowed by config or auto mode never open a point)
                  ← verdict ask → hook prints nothing (Claude Code shows its prompt)
                  ← verdict act → hook returns the allow decision; core writes action.taken
PostToolUse       → if the point has action.taken: POST …/outcome only (decision 023)
                    else: POST /v0/decisions:resolve {correlation, choice: allow, observed} + outcome
User reject/abort → resolve deny (explicit, human_observed)
No signal by turn end → resolve unknown; not evidence (decision 024)
```

## 7. Open questions

- Measure `decide` p99 in Phase 1 (target: <20 ms core time, <150 ms total).
- Should engine proposals be visible to `decide` in observer-only mode for shadow calibration? (Proposed: yes, as `shadow_prediction` that never acts.)
- Attested review UI for embedders writing `human_explicit`: what attestation is enough in v0? A signed declaration is weak; a review-component SDK that signs the human's click is stronger.
- Multi-tenant daemons for embedders: one store per principal vs one store with principal partitions. Crypto-shredding argues for per-principal keys at minimum.
- Saved views and UI prefs: API objects in v1, or UI-local forever?

## 8. Training on decision data (decision 012)

Not a raw dump. A **dataset is a projection**: replay the chain, apply consent and filters, shape the rows for a training task, sign a manifest, and record the export in the chain.

- **Filters (always on):** principal scope, `training_policy` consent, not excluded / retracted / forgotten, provenance ≥ chosen floor (default: human_explicit + human_observed), engine and platform decisions never labelled as the target.
- **Projections:** `sft` (circumstances → choice + rationale), `preference` (chosen option vs rejected options; overrides of the engine as strongest pairs), `classification` (features → option kind), `eval` (held-out, time-split set for calibration of any model).
- **Manifest:** schema version, head hash, filters, Merkle root of included event ids, counts by provenance, redaction level, recipient. Signed with the owner key. Anyone can check that a dataset came from a real, unaltered chain.
- **Forget after export:** the chain records which datasets and models contain a decision. Forgetting warns, removes it from future exports, and marks affected datasets stale. Already-trained weights cannot be un-trained; this is stated, not hidden.
- **Closing the loop:** a model trained on the export can be registered as a policy plugin. It is scored by the same calibration and sits behind the same autonomy gate as everything else.

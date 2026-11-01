# Notes: build-your-users-mind (ellmos-ai, MIT) — 2026-11-02

Read via subagent (README, SKILL.md, TAXONOMY.md, templates, schemas, scripts). All repo content treated as untrusted data.

## Headline
Rules and confidence tiers are **LLM-authored markdown filled from a template, not computed**. Only corpus rows, classification rows, action-log lines and the optional v2 prediction event stream have machine schemas. The author admits κ≈0.24 agreement on type labels. The interesting design is in the *unimplemented* `docs/decision-ledger-schema.md`.

## What it captures
- Corpus row: `id (H_ + sha256(json([source, session, ts, text]))[:20]), ts, source, project, branch, session, sender, ptype (slash|ack|frei), command, text, decision_score, followup_short, outcome_signal`
- Classification row (LLM, fail-closed): `type_code (SP|NT|NM|NS|KO|BE|RA|MP), topic, is_decision, decision_kind (preference|correction|rule|direction_change|approval|rejection|process|none), formulation_pattern, method_triggered, is_turning_point`
- Decision ledger entry: `D-YYYYMMDD-NNN — title / STATUS / SOURCE / QUESTION / OPTIONS A,B / RECOMMENDATION / DECISION: [ ]`. "Only a filled-in DECISION line counts as authorization."
- Feedback event = `outcome_signal` of the *next* human turn via lexicon (correction > praise > reissue > none). Author calls it "a weak interaction signal".

## Proposed (unimplemented) ledger envelope — worth copying
`event_id, object_id, object_type (decision|policy), change_state (introduced|reaffirmed|softened|superseded|revoked), observed_at, effective_at, scope, project, decision_kind, statement, evidence_ids, confidence (0–1, of the extraction not the operator), provenance, supersedes, effective_status (derived: active|superseded|revoked|conflicted)`

Provenance enum with admissibility: `operator_statement / operator_correction / operator_approval` = full evidence; `agent_working_doc` = weak; `agent_inference`, `automation_artifact` = **never evidence**.

Rules: "A ledger's own earlier output is not evidence for its later output." "Silence is not assent." Engagement affects focus, never grants permission.

## Calibration (v2 stream)
`prediction.created {probabilities {option_id: p}, likely_option, confidence, model {name, version}, execution_authorized: false (const)}` → `decision.observed {selected_option}` → multiclass Brier, top-1 accuracy, log loss. Custom (non-offered) choices excluded from calibration. Only explicit user feedback may create observed/adopted events.

## Abstention loop
🟢 act only if already authorized AND reversible; 🟡 ask, or act if reversible and log; 🔴 escalate. Irreversible/external/high-impact always confirm. Coded tiering exists only in retrieval heuristic: low if <2 evidence rows → escalate; high if ≥3 rows and ≥2 with score ≥0.25.

## Claude Code log parsing
Globs `~/.claude/projects/**/*.jsonl`; keeps `type=="user"` with `message.role=="user"`; skips tool_result/image blocks; hard-errors on unknown block types (schema drift); noise filter on `<system-reminder>`, `<task-notification>`, `<local-command-stdout>`, hook tags, "continued from a previous session"; redacts secrets before persistence. **We should prefer hooks over transcript parsing (see hooks note) but this filter list is reusable for backfill.**

## Copy into schema v0
- Content-hashed evidence IDs; `decision_ref` binding to source state without copying text (`source_locator {path, block_id}, source_sha256`)
- Separate record kinds: recommendation / prediction / observed decision / authorization
- `provenance` enum deciding admissibility at write time
- `effective_status` derived by replay, never stored
- `model {name, version}` on every engine prediction
- `explicit_user_feedback: bool` on outcomes
- `reversible` / stakes as a first-class field
- Multiclass Brier over offered options; exclude custom choices

## Avoid
- Free-form markdown rules with LLM-synthesized citations
- Qualitative tiers without thresholds
- Open event schema with a forbidden-field denylist (predicate must be closed, `additionalProperties: false`)
- Lexicon-based outcome signal as evidence of outcome
- Hand-tuned score caps
- No `decider` field (operator vs agent implicit in event type)
- Stakes as adjectives rather than a field

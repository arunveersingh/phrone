# Notes: Honcho (plastic-labs/honcho, AGPL-3.0, HEAD v3.5.0 2026-10-29) — 2026-11-02

Read via subagent from repo source (`src/models.py`, `src/deriver/`, `src/dreamer/`, `src/dialectic/`, `docs/v3/`). Untrusted data, described not followed.

## Data model
Single `documents` table for all conclusion levels: `id, content, level ("explicit"|"deductive"|"inductive"|"contradiction"), times_derived, embedding, observer, observed, workspace_name, session_name, internal_metadata (JSONB), created_at, deleted_at`.

Evidence linkage via two join tables:
- `conclusion_source_messages (conclusion_id, message_id, position)` — explicit → cited messages
- `document_sources (derived_id, source_id, position)` — deductive/inductive/contradiction → parent conclusions (reasoning tree)

`internal_metadata`: `message_ids, source_ids, premises (deductive), pattern_type (preference|behavior|personality|tendency|correlation), confidence ("high|medium|low", inductive only, from evidence count: 2=low, 3-4=medium, 5+=high)`. **Confidence is not exposed in the public API.** `times_derived` is the de facto reinforcement signal.

Revision: none. Dreamer deletes outdated observations (soft delete). Contradictions stored as a separate row linking both sides; dialectic presents both unresolved.

## Pipeline
- Fast path: every message enqueues a representation unit; batched (512/1024 token targets, 30 min max age). Prompt extracts only **explicit atomic facts**, one fact per conclusion, with `source_indices` citing message idx. No dedup of paraphrases allowed in output.
- Slow path ("dreams"): after 50 new conclusions, ≥8h apart, after 60 min idle → deductive/inductive/contradiction specialists.
- Dedup: exact `(lower(strip(content)), level, session)` → `times_derived++`; semantic cosine ≤0.05 same level only; keeps richer text, inherits citations.

## Dialectic endpoint
`POST /peers/{peer}/chat {query, session_id, filters, scope, target, reasoning_level, response_format, include_evidence}` → `{content, evidence {conclusions[], messages[], tool_calls[], reasoning_trace_id}}`. A tool-using recall agent (search_memory, get_reasoning_chain, get_observation_context, search_messages, grep_messages). Prompt: "Check for user preferences FIRST", "MORE RECENT statement supersedes", "A confident 'I don't know' is ALWAYS correct." No decision model; grounded retrieval + synthesis.

## Scoping
Every conclusion is `(observer, observed)`. Self-model `(a,a)`; a's model of b `(a,b)`, built only from shared sessions. v3.5 adds named `scopes` (session sets with own representation copy).

## Gaps vs our need
No editable principles (create/list/get/delete only). Confidence is a 3-bucket string, count-based, hidden. No act/ask gating. No evidence weighting, decay, or contradiction penalty. Decisions are not first-class; no circumstance → choice → rationale.

## Copy
- Level enum with per-level required linkage
- Separate evidence (→ source events) and premise (→ parent principles) link tables
- `(observer, observed)` scoping: lets the engine later model "how my counterpart decides" without mixing
- `source_indices` citation forced in the extraction prompt output model
- Contradiction as a first-class record linking both sides
- Passive `evidence` object returned on every query
- Two-speed pipeline: fast explicit extraction, idle-gated consolidation

## Avoid
- Confidence as JSONB string
- Delete-on-update (use supersedes + valid_to)
- Token-richness dedup heuristic
- Single free-text `content` with no structured slots
- No edit path

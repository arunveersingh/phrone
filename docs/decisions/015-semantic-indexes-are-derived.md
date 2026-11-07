# 015 — Semantic layer is derived indexes, never the source of truth

**Date:** 2026-11-07
**Origin:** question owner-initiated ("why can't we store the data semantically"); design owner-approved proposal

## Context
Storing data "semantically" (embeddings, a knowledge graph) helps similarity, deduplication, contradiction finding, meaning-based search, explanations, impact previews and smaller LLM prompts. But embeddings depend on the model, cannot be hashed and signed meaningfully, can leak content, and are lossy.

## Decision
- The signed, structured chain remains the only source of truth.
- Three **derived indexes**, rebuilt by replay, local, disposable: **full-text**, **vector** (embedded store such as sqlite-vec or LanceDB), **graph** (decision ↔ principle ↔ evidence ↔ source ↔ artifact ↔ dataset ↔ model).
- Every vector records the embedding model and version; changing the model means re-indexing, never migrating the record.
- Embeddings come from a **small local model by default**, even when cloud LLMs are enabled.
- **Forget is complete only when** the vectors, graph nodes and full-text entries for the decision are purged.

## Consequences
- Architecture gains an index layer next to the store.
- Phase 1: full-text index. Phase 2: vector index (kNN for decide, dedup of mined candidates, contradictions, semantic search, retrieval for extraction). Phase 3: graph index (explanations, "forgetting this affects…" previews).
- Health screen shows index freshness and the embedding model in use.

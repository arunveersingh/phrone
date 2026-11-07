# 014 — LLM modes: none / local / cloud / hybrid; local-first; decide() never uses an LLM

**Date:** 2026-11-07
**Origin:** local-only option owner-initiated ("why not option to not enable claude and just enable local"); modes and defaults owner-approved proposal

## Context
Some features read or write prose (mining ADRs and review comments, principle extraction, writing skills). Cloud models give the best quality but cost money and send code excerpts off the machine. Local models are free and private but weaker and slower.

## Decision
- **`decide()` never calls an LLM.** It uses accepted principles, similar past decisions and the autonomy gate only.
- Each LLM-using job (mining prose, extraction, contradiction explanations, skill writing, nicer explanations) runs in one of four modes: **none, local, cloud, hybrid** (local filters, cloud handles hard cases).
- **Default: local or none.** Cloud is opt-in per job, with a cost preview before each run, the Batch API for background jobs, and a monthly spending cap.
- **Product promise:** with no LLM, Phrone still records, verifies, enforces owner-written principles, and compiles them to every tool. An LLM adds learning.
- **Dogfooding:** Claude Sonnet 5.5 via the Batch API for the best signal (about $3–5/month for one person), then a local model on the same repo to measure local-mode quality before promising it publicly.

## Consequences
- Provider interface in the engine worker: one trait, implementations for local runtimes (Ollama / llama.cpp) and the Claude API.
- Settings and Onboarding screens gain per-job model mode, cost preview and spending cap.
- Every prediction and principle records the model (already in schema §5.6 `model`).
- Resolves the open question "first LLM provider for dogfooding".

# 002 — Trace library is substrate; decision engine is the product

**Date:** 2026-11-02
**Origin:** owner-initiated ("my bigger idea is to build an organically self growing decison engine")

## Context
Grok proposed a standalone verifiable decision/effect trace library. Arun's actual goal is an engine that learns how he decides and acts on his behalf.

## Decision
The trace format and store are a foundation layer. The product is the decision engine plus UI. The schema is re-centered on decision points (circumstances, options, choice, rationale, stakes) rather than tool-call effects.

## Consequences
Hash chaining matters less than schema quality. Verifiability is surfaced as explainability and trust in the UI, not primarily as audit evidence.

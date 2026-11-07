# 006 — Trace layer is compatibility, not differentiation; reuse standards

**Date:** 2026-11-02
**Origin:** assistant-proposed, owner-confirmed 2026-11-08 (not approved at the time)

## Context
The competitor survey (docs/research/2026-11-02-competitor-survey.md) showed the agent audit-trace space is no longer weak: Tracekit, ASQAV, Aegis, OrgKernel, ZizkaDB have traction; LF TRACE v0.2 allows software-only platforms; an IETF SCITT Agent Action Capsule draft and OTel GenAI agent spans exist. Meanwhile nobody models how a user decides with editable, confidence-bearing principles and confidence-driven act/ask.

## Decision
- The verifiable trace is a foundation we make standards-compatible, not a product we compete on.
- Envelope: in-toto Statement v1 in DSSE with a custom `decision-record/v1` predicate; field names aligned with TRACE and Agent Action Capsule where they overlap.
- Canonicalization and signing: RFC 8785 JCS + Ed25519.
- Anchoring: Rekor v2 (dsse entry) for public, SCITT receipts for private. Designed in from v0.
- Telemetry: emit OTel invoke_agent / execute_tool spans so existing observability tools ingest for free.
- MCP: wrap rmcp ServerHandler or use tower-mcp layers; do not fork the SDK.
- Research to implement: Inverse Constitutional AI for principle extraction; kNN over embedded decisions with agreement-rate confidence; act-only-under-consensus abstention with calibrated threshold; Brier calibration surfaced in UI; autonomy levels operator/collaborator/consultant/approver/observer.

## Consequences
Engineering effort shifts to the engine and UI. Schema v0 must be expressible as an in-toto predicate. Rust remains the right choice: the space is nearly empty in Rust and the daemon benefits from it.

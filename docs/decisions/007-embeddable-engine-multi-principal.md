# 007 — The engine is embeddable infrastructure for other agents; principals, not just one owner

**Date:** 2026-11-02
**Origin:** owner-initiated correction ("people should be able to plug it in into their own products"); Apache-2.0, multi-principal, SDKs assistant-derived, owner-confirmed 2026-11-08

## Context
Platform vendors will ship memory and autonomy controls inside their own agents. Arun's vision: agent builders plug this engine into *their* products so their agents learn how their principal decides, and businesses use it to solve decision problems where the policy is tacit.

## Decision
- The product is the **embeddable decision engine** (Rust library + daemon/sidecar + SDKs + record format). The desktop app is the reference client that proves it for individuals.
- **Multi-principal from v0.** Every record carries `principal` (whose judgment is modeled: person, team, org) and `observer` (who captured it). Principals are isolated; cross-principal inference never happens without explicit configuration.
- **SDKs are first-class** (Python, TypeScript) and ship during dogfooding, not Phase 5.
- **Deployment follows the host.** Local-first for individuals; in the embedder's infrastructure for businesses. Ownership attaches to the principal; portability comes from the record format.
- **License: Apache-2.0** for core, SDKs, and format. No AGPL.
- **UI splits**: owner app for individuals; embeddable review components / white-label admin for embedders.
- Target business problems are tacit-policy decisions: support escalation and refunds, procurement and vendor approval, code review acceptance, access and permission grants, content moderation calls, triage.

## Consequences
- Schema v0 header gains `principal` and `observer`. Scoping is a correctness property and gets tests.
- Local API becomes a public API surface with versioning and auth from the start.
- Sequencing: individual app proves the engine on Arun's own decisions → first embedder = first business problem with a real user.
- Positioning line: "Vendors ship memory for their agent. We ship judgment for everyone else's."

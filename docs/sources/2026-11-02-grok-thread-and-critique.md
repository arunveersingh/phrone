# Source: Grok conversation (2026-11-02) and Claude critique

## Grok's proposal (condensed)
Build a Rust open-source library worth building for 2027–2028. Ranked candidates:
1. **Verifiable decision/effect trace library** — structured, hash-chained, framework-agnostic records of agent decisions and side effects; verifier CLI; rmcp integration first; later Python/TS bindings. Judged highest long-term adoption potential due to EU AI Act / SOC2 pressure and weak existing competition (mostly <10-star Python projects; Linux Foundation TRACE is hardware-attestation focused).
2. MCP control plane / hardening layer on rmcp — strongest near-term, more crowded.
3. Deterministic policy engine — faces "why not Cedar/OPA".
4. Sandbox primitives — narrow.

Suggested schema fields: schema_version, event_id, timestamp, agent_id, parent_event_hash, event_type, context_hashes, model, decision{action, tool, parameters_hash, policy_result, policy_id, reason_codes}, effect{status, result_hash, duration_ms}, signature.

## Claude's critique
- A hash chain the operator controls is not tamper evidence; anchoring must be designed in from the start.
- Hashes of parameters do not help an auditor; need content-addressed payloads with redaction policy.
- Do not invent an envelope; reuse in-toto attestations, DSSE, Sigstore/Rekor.
- OpenTelemetry GenAI conventions are where frameworks already emit; complement, do not compete.
- "Weak competition" claim unverified; survey needed.
- Formats become defaults via institutional backing; realistic solo outcome is a respected niche crate.
- Deterministic replay is the developer hook; compliance is the eventual beneficiary, not first adopter.

## How the idea evolved in the same session
Arun's bigger goal: an organically self-growing personal decision engine that infers how he would decide in a new situation from the circumstances of past decisions. Trace = substrate; engine + full UI = product; ship publicly. See PLAN.md and docs/decisions/.

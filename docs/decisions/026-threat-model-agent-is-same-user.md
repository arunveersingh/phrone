# 026 — Threat model: the observed agent is a same-user attacker

**Date:** 2026-11-08 · **Source:** red-team F3, F13
**Origin:** red-team finding; owner-approved proposal (option "a"); integrity-claim wording assistant-added detail

## Context
Claude Code's shell runs as the same OS user as the daemon. It can read files the hook can read, call the socket, delete the store or remove the hooks. "The agent cannot rewrite history" did not hold.

## Decision
- Write `docs/security/threat-model.md` before core code, with the agent (and anything injected into it) as an attacker with the owner's OS privileges.
- Until mitigations exist, the claim is downgraded to: **"history the agent changes is detectable once anchored; the agent cannot silently promote itself"**, not "cannot rewrite".
- Mitigations planned: hook identity by peer credentials plus binary hash instead of a readable token; signing key in a non-exportable OS keystore (Secure Enclave / TPM) where available; anchoring pulled forward to Phase 1 in a simple form (periodic head hash to a file outside the agent's reach or a remote); human_observed writes cross-checked against the transcript.
- Embedded (in-process SDK) mode carries no provenance guarantee; its records are marked self-asserted.

## Consequences
"Nobody can rewrite" wording removed from docs and the page.

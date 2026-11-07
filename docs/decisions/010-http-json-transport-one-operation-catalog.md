# 010 — HTTP+JSON transport, defined from one operation catalog

**Date:** 2026-11-07
**Origin:** owner-approved proposal (owner asked; approved 010–013 in one reply)

## Context
The daemon needs a wire protocol for the UI, CLI, adapters and SDKs in sidecar mode. gRPC was the main alternative.

## Decision
- v0 transport is **HTTP/1.1 + JSON** over a local Unix socket (named pipe on Windows), loopback TCP opt-in, SSE for streams.
- Every operation is defined **once** in an operation catalog with JSON Schema types. The HTTP binding is generated from it, and so are the SDKs.
- gRPC may be added later as a second binding over the same core if a server deployment needs it (thousands of `decide` calls per second, many internal teams). Not before a real embedder asks.

## Why
- Transport is under 1 ms of the 150 ms `decide` budget; the cost is in hook process start-up and engine lookups.
- Records are hashed and signed as canonical JSON (JCS); Protobuf would need a conversion before every hash.
- Works natively in the Tauri webview and from shell hooks (`curl`, Claude Code `http` hooks); no codegen toolchain for embedders.
- Bulk outputs (datasets, compiled files) are written to disk by the engine and never cross the wire.

## Consequences
- `spec/api-v0.md` gains the operation-catalog rule. The catalog lives at `spec/api/operations.v0.json` (to be written with the JSON Schema).
- Measure `decide` p99 in Phase 1; revisit only if the budget is missed.

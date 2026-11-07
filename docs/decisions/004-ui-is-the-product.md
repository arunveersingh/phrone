# 004 — UI is the product; Rust daemon + Tauri

**Date:** 2026-11-02
**Origin:** UI requirement owner-initiated; Rust daemon + Tauri stack assistant-proposed, owner-confirmed 2026-11-08

## Context
End users must never touch a terminal or config file. Every action and every setting must be doable from the UI.

## Decision
Rust core runs as a local daemon exposing a stable local API. The desktop UI (Tauri), CLI, and agent adapters are all clients. UI ships during dogfooding, not after.

## Consequences
Two contracts to draft first: decision-point schema and local API. Eleven UI screens are in scope (see PLAN.md). CLI is developer-only.

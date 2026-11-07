# 021 — Defer import/export compatibility with Tracekit and TRACE formats

**Date:** 2026-11-07

## Context
Other trace formats exist (Tracekit .tkb bundles, Linux Foundation TRACE Trust Records). Compatibility could help adoption but costs effort before anyone needs it.

## Decision
No interop in v1. Revisit when a user or embedder asks. Our in-toto/DSSE envelope (decision 006) keeps a conversion path open.

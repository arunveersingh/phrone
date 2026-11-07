# 005 — Decision CRUD via appended events; three-level delete

**Date:** 2026-11-02
**Origin:** requirement (view / filter / add / delete) owner-initiated; append-only mechanism and three delete levels assistant-proposed, owner-confirmed 2026-11-08

## Context
Users must be able to view, filter, add, amend, and delete decisions from the UI. This collides with an append-only verifiable trace.

## Decision
Nothing in the chain mutates. Add, amend, exclude, retract, and forget are all appended events referencing the original. The engine's working set is derived by replaying the chain. Delete has three levels:
- **Exclude**: kept, ignored by the engine
- **Retract**: hidden from views, retraction event appended
- **Forget**: per-decision encryption key destroyed; content unrecoverable, chain intact

Hypotheticals ("if X, do Y") are authored as principles, not faked as decisions. Any edit shows affected principles and offers re-derivation.

## Consequences
Every decision payload is encrypted with its own key from day one. Integrity guarantee becomes "the owner may rewrite history, the agent cannot."

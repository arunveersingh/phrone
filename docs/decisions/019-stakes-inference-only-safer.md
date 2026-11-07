# 019 — Inferred stakes may only make things safer

**Date:** 2026-11-07
**Origin:** owner-approved proposal ("I am okay with your recommendations")

## Context
The engine can infer how risky an action is (reversibility, reach, blast radius). A wrong "this is harmless" inference could let the engine act on something dangerous.

## Decision
Inferred stakes may raise caution freely. Lowering stakes below the category default (e.g. irreversible → reversible, external → local) requires owner confirmation (`stakes.source = "owner_set"`). Unknown tools default to irreversible + external.

## Consequences
Autonomy gate treats unconfirmed lower-risk inferences as if they had not happened. Owner UI shows "engine thinks this is safer — confirm?" prompts.

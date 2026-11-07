# 018 — Repositories you don't own are context, never your judgment

**Date:** 2026-11-07
**Origin:** owner-approved proposal ("I am okay with your recommendations")

## Context
Miners could scan dependencies or open-source repos. Their choices were made by other people.

## Decision
Material from repos where the principal is not an author is mined as `context` only: searchable and usable to explain options, never evidence for the principal's principles. The same applies to commits and reviews by other authors in a repo for a personal principal (decision 013).

## Consequences
Mined records gain `source.relation: "own" | "team" | "external"`; only `own` (and `team` for team principals) can be confirmed into evidence.

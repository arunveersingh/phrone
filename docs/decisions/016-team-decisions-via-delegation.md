# 016 — One principal per record; team decisions via a delegation link

**Date:** 2026-11-07
**Origin:** owner-approved proposal ("I am okay with your recommendations")

## Context
Some decisions are made by or for a team. A record could carry several principals, or one principal plus a link to the group.

## Decision
Every record has exactly one `principal`. An optional `delegation` field links it to a group principal (team, org, role) on whose behalf the person decided: `delegation: { principal: {type, id}, basis: "member" | "role" | "assigned" }`.

## Consequences
- Consent, forgetting and training scope stay per person; a team view is a query over delegated records.
- Team principles are extracted from records delegated to that team; a personal principle never silently becomes a team one.
- Unblocks the JSON Schema.

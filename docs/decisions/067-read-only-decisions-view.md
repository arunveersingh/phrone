# 067 — A read-only `phrone decisions` view on the ordinary socket, before R1a

**Date:** 2026-12-11
**Origin:** The owner asked to see what Phrone has recorded and what was actually approved; today only `phrone extract` counts exist. Options put to the owner: (A) the ordinary socket, (B) the owner route behind Touch ID, (C) wait for R1a. The assistant recommended A; the owner chose it.

## Context
Decision content is encrypted in `turns.db`, so the owner cannot read it with other tools. R1a (review on the owner route) is several items away (R1s close, then R1a).

## Decision
1. New item V1, ahead of R1a: `phrone decisions` lists extracted decisions read-only through the daemon's ordinary socket API. Default: decisions the owner approved (`owner_approved_proposal`); `--all` adds `assistant_only`. Each shows the decision text, the proposal and approval quotes, host, project, session and time. Filters `--since`, `--project`, `--host`; `--json`.
2. Nothing can be changed through it; confirm, reject, edit and forget stay on the owner route (decision 065).
3. Turn text is not shown (the owner asked for approved decisions only).

## Consequences
- Any program running as the owner, an agent included, can read the decisions through the socket: the same exposure recall (K1) will have. It cannot change them. Noted for the threat model.
- Tier 1 (reads the ledger): every gate, mutation run included.

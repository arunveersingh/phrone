# 020 — Training datasets go to the owner, or to embedders for their own principals with consent

**Date:** 2026-11-07
**Origin:** owner-approved proposal ("I am okay with your recommendations")

## Context
Open question from decision 012: who may receive exported training datasets.

## Decision
Allowed recipients: the owner (`self`); an embedder, only for principals it serves and only with that principal's `training_policy` consent. Third parties (researchers, vendors) are not supported in v1.

## Consequences
`training_policy.recipients` accepts `self` and `embedder:<id>`; exports to other recipients are rejected. Revisit third-party, redacted datasets after v1.

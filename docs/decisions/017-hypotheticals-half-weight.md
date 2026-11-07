# 017 — Hypotheticals count at half weight until real decisions confirm them

**Date:** 2026-11-07
**Origin:** owner-approved proposal ("I am okay with your recommendations")

## Context
Owners can state "if X, I would do Y" (decision 005 routes these to principles). People are often wrong about what they would actually do.

## Decision
Principles authored from a hypothetical carry `basis: "hypothetical"`. They start with a prior weight of 0.5 in prediction and are labelled in the UI. Once observed decisions support them, their confidence comes from predictive accuracy like any other principle; contradicting observations lower them as usual.

## Consequences
Principle gains `basis: "observed" | "hypothetical" | "imported"`.

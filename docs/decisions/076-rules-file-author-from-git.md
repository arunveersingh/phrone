# 076 — Rules-file miner (E1e): the author of a mined rule comes from git

**Date:** 2026-12-29
**Origin:** the owner, answering Y50: "I am okay with your recommendations" (option A).
**Serves:** decision 057 §1 (mined rules from files the owner did not write carry their author and stay proposals), decision 013 (miners), threat T6.

## Context
E1e mines `CLAUDE.md`, `AGENTS.md`, `.cursor/rules`, `.kiro/steering` and `.github/copilot-instructions.md` as proposals (provenance `mined`, zero weight until confirmed). Decision 057 §1 asks for the author label; nothing defined how the author is found or what the owner's identities are.

## Decision
1. **Authorship from git, read-only and hardened.** The daemon runs `git log` on the file with no pager, no diff, no hooks, no external diff or textconv, and system config off (`GIT_CONFIG_NOSYSTEM=1`), only its author emails as output.
2. **The owner's identities:** by default the owner's git `user.email`; more can be added (`phrone identity add <email>`). Emails are compared as keyed fingerprints (`source.author_hash`, decision 039 §5); no email is stored in clear.
3. **Labels:** "written by you" (every author is one of the owner's identities), "written by others (n)" (any other author), or "author not known (no git history)". User-level files outside a repository (`~/.claude/CLAUDE.md`, user-level steering) are labelled the owner's.
4. Every mined rule stays a proposal whatever its label (057 §1, 009).

## Consequences
- Threat model gains a row for the daemon running `git` in repositories the owner points it at (E1e's spec states the hardening and tests it).
- Option B (no git; repository files "author not checked") and C (file owner uid) are not taken.

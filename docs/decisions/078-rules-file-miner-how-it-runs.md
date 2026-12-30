# 078 — Rules-file miner (E1e): how mining runs

**Date:** 2026-12-30
**Origin:** the owner, answering Y51: "I am okay with your recommendation" (option A on all five points).
**Serves:** decisions 013 (miners), 057 §1, 062 §5, 076 (author label), 061 §1–§2 (verified `phrone` routes; project stores and `global.db`), 009 (proposals carry no weight until confirmed); threat T6.

## Context
Decisions 013, 057 §1, 062 §5 and 076 fix what E1e mines and how a rule's author is labelled. How mining runs was open, and every new daemon route so far had its own decision (061, 067, 074).

## Decision
1. **Route and command.** A new route `POST /v0/mine`, verified `phrone` only (as 061 §1), on the writer thread. CLI: `phrone mine [--project <dir> | --user] [--home <dir>]`; with no argument it mines every registered project and the user-level files.
2. **Files.** For each project in `projects.toml`, at its root: `CLAUDE.md`, `AGENTS.md`, `.github/copilot-instructions.md`, `.cursor/rules/*.mdc` and `*.md`, `.kiro/steering/*.md`. User level: `~/.claude/CLAUDE.md`, `~/.kiro/steering/*.md`. Regular files only, no symlink that leaves the root, at most 256 KiB each, UTF-8.
3. **One rule, one proposal.** Each markdown list item, or paragraph outside a list, is one candidate, with its heading path kept as context. Code blocks, front matter, HTML comments and lines over 2000 characters are skipped.
4. **Where it goes.** A repository file's rules go to that project's store; user-level rules go to `global.db` (061 §2). Each is `decision.proposed` with actor Phrone, provenance `mined` (zero weight until confirmed), its label (076 §3) and its author fingerprint. Never auto-accepted, whatever the label.
5. **Once.** A rule whose keyed fingerprint (file path relative to its root plus normalised text) already has a candidate in that store is not proposed again; an edited rule is a new proposal; a rule removed from its file is left as it is (no automatic retract). No `source.scanned` event in E1e (incremental scanning comes later).

## Consequences
- `spec/api-v0.md` gains `POST /v0/mine` when E1e is built.
- Option B on each point (fold into `/v0/extract`; only paths on the command line; one candidate per file; `source.scanned` now) is not taken.
- E1e is ready.

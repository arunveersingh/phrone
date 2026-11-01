# ai-brain — Personal Decision Engine

This folder is the home of the Personal Decision Engine project (open-source, local-first desktop app that learns how its owner decides).

## Start of every session
1. Read `PLAN.md` fully. The **Status** block at the bottom says where we are and what is next.
2. Skim `docs/decisions/` for any decision relevant to the task.
3. Do not re-litigate decisions in the log unless the user asks.

## End of every session
Run `/checkpoint` (or do what it does): update the Status block in `PLAN.md`, tick completed roadmap items, add any new decision to `docs/decisions/` and the log table.

## Conventions
- One decision per file in `docs/decisions/NNN-short-title.md` (context, decision, consequences).
- Source material and external conversations go in `docs/sources/`.
- Code lives in subfolders by component once Phase 1 starts: `core/` (Rust daemon), `app/` (Tauri UI), `adapters/`, `spec/` (schema + API).
- Rust for the core. UI in Tauri. Prefer small, well-specified contracts over features.

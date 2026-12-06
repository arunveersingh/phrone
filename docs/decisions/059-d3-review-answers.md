# 059 — D3 review: install writes through a symlinked settings file; PHRONE_HOME is carried as --home; neutralised hooks are a follow-up

**Date:** 2026-12-04
**Origin:** the owner, at D3's independent review, choosing the recommended option on three findings the assistant put (session 7).
**Serves:** D3 (R13, R14); decisions 051 §5, 058 §4; threat T3.

## Context
- **Review M2.** `phrone hooks install` writes through a temporary file and a rename. When the settings file is a symlink (a dotfiles setup), the rename replaces the link with a plain file: the owner's linked copy silently stops receiving changes. The spec said nothing about symlinks.
- **Review L4.** `phrone hooks check` reports `ok` when hooks are switched off another way: `"disableAllHooks": true` (the reviewer was not sure this key is current), or our hook's timeout set very low (R13 counts a changed timeout as there).
- **Review L7.** With `PHRONE_HOME` set and no `--home`, install wrote its record under `$PHRONE_HOME`, but the hook command had no `--home`; hooks, run by the host without that variable, would use `~/.phrone`.

## Decision
1. **Symlinked settings.** Install resolves the settings path to its final target and edits that file: the backup is written next to the target, the link stays as it is, and the install record keeps the path as given.
2. **PHRONE_HOME.** A home found from `PHRONE_HOME` (no `--home`) is written into the hook command as `--home <home>`, so hooks and records use the same home. Only the default `~/.phrone` leaves `--home` out.
3. **Neutralised hooks.** D3 keeps R14 as specified. A new backlog item (D3d) detects hooks switched off by other settings once real Claude Code settings show which keys exist.

## Consequences
- R13 changes on points 1 and 2; tests first.
- Backlog item D3d added.

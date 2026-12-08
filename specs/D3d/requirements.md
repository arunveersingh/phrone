# D3d — Requirements (hooks switched off by other settings)

**Serves:** decision 059 §3 (D3d: detect hooks neutralised by other settings), decision 051 §5 (detect and warn, block nothing), decision 040 (capture loss is never silent), threat T3 (`docs/security/threat-model.md`: hooks removed or switched off), specs/D3 R14–R15 (the hook check this extends), scenario S15 is unchanged.

**Tier 1** (threat T3 names the hook check; decision 048): every gate.

**Sources for the keys** (Claude Code documentation, read 2026-12-08 through the docs agent; the item note asked for real settings, and the documented keys replace a guess): `code.claude.com/docs/en/settings`, `/settings-reference`, `/managed-settings`, `/hooks`. Facts used:
- `disableAllHooks` (boolean) may appear in any settings file; it switches off every hook. A scalar: the highest level that sets it wins. Levels from high to low: managed, command line `--settings`, project local `.claude/settings.local.json`, project `.claude/settings.json`, user `~/.claude/settings.json`.
- `allowManagedHooksOnly` (boolean, managed settings only): when true, only managed hooks run; user, project and local hooks are blocked.
- Each hook handler may carry `timeout` in seconds; default 30 on `UserPromptSubmit`, 600 for a `command` hook on `Stop`. A hook over its timeout is cancelled and its output discarded.
- On events without matcher support (`UserPromptSubmit`, `Stop`) a `matcher` is ignored; a handler with an `if` field does not run there.
- Managed settings file: macOS `/Library/Application Support/ClaudeCode/managed-settings.json`, Linux `/etc/claude-code/managed-settings.json`. Other managed sources (MDM profiles, server-managed settings, `managed-settings.d/`) are not read by D3d (R7).

## User-visible behaviour

**R1, new states.** R14's states gain four, in this order of precedence for one record and event (the first that applies is reported):
- `unreadable`, `missing`, `changed` as in D3 R14 (unchanged);
- `managed_only`: a readable managed settings file sets `allowManagedHooksOnly` to `true` (our hook lives in user settings, so it is blocked);
- `disabled`: the effective `disableAllHooks` is `true` (R2);
- `skipped_if`: our handler (the hook with exactly the recorded command) carries an `if` field (it does not run on these events);
- `timeout_low`: our handler's `timeout` is a number below 2 (seconds), or not a positive number;
- `ok` otherwise.

**R2, the effective `disableAllHooks`, per project.** For the user-level record (D3 installs only there), the check reads, from high to low: the managed file (R7), then for a project `P` `P/.claude/settings.local.json` and `P/.claude/settings.json`, then the record's own settings file. The first file that holds `disableAllHooks` as a boolean decides. A non-boolean value is ignored (Claude Code drops an invalid managed value with a warning; D3d treats every level that way).
- Without a project (`phrone hooks check` with no `--project`, and the record line itself), the levels are managed and user only.
- For each project known to the daemon (R4), a `disabled` result, or an `ok` that a project file restores over a user-level `true`, is reported per project.

**R3, the CLI.** `phrone hooks check [--home <dir>] [--project <dir>]...`: as D3 R14, one line per record and event (D3's format, unchanged), plus, for each `--project` given where the state differs from the record line, the same line with ` project=<dir>` at the end. The CLI does not read `turns.db` (it belongs to the daemon); known projects are the daemon's (R4, R5). Exit 0 only when every line is `ok`. *(Settled 2026-12-08 after the test author's questions 3 and 4.)*

**R4, known projects.** The projects are the distinct `project` values of the turns in `turns.db` (stored in clear) that are absolute paths to existing directories, at most 200 (the most recent first; the cap and its reason in design §3). Nothing else is scanned.

**R5, the daemon at start and in health.** D3 R15's start check uses R1–R4. Health `hooks` entries gain an optional `project` field: an entry without it is the record line; an entry with it is a project where the state differs. Still at start only, still never blocking: every file is read with `read_config` (non-blocking, regular files only, at most 4 MiB; D3 review M1).

**R6, a warning, never a block** (051 §5). Nothing is changed in any settings file. A `disabled`, `managed_only`, `skipped_if` or `timeout_low` state is a loss of capture the owner must see (040): health shows it, and `phrone hooks check` exits 1.

**R7, honest limits.** The design states what D3d cannot see: `--settings` on the command line, environment-specific launches, MDM configuration profiles, server-managed settings, `managed-settings.d/` drop-ins, cloud sessions (which do not read user settings), and projects never captured. `phrone hooks check` prints one line on **stderr** naming `--settings` and `managed-settings.d` and saying they are not checked (stderr, so D3's stdout lines are unchanged: test author's question 1).

## Out of scope
- Project-level installs (D3 installs at user level only).
- Plugins (`enabledPlugins`) and `disableCommandPluginSources`: our hook is not a plugin hook.
- Windows (no daemon yet, D1w).

# D3d — Design

## 1. Modules
`core/src/hookcfg.rs`:
- `EntryState` gains `ManagedOnly`, `Disabled`, `SkippedIf`, `TimeoutLow` (`as_str`: `managed_only`, `disabled`, `skipped_if`, `timeout_low`).
- `pub fn handler<'a>(settings: &'a Value, command: &str, event: &str) -> Option<&'a Value>`: the first handler object in `hooks.<event>[*].hooks[*]` whose `command` equals `command`.
- `pub fn handler_state(handler: &Value) -> Option<EntryState>`: `SkippedIf` when it has key `if`; `TimeoutLow` when `timeout` is present and is not a number ≥ 2; else `None`.
- `pub fn disable_flag(settings: &Value) -> Option<bool>`: `Some(b)` only for a boolean `disableAllHooks`.
- `pub fn managed_path() -> Option<PathBuf>`: the documented path per OS (`None` elsewhere); a parameter in tests (`check_all_with(home, expected, managed: Option<&Path>, projects: &[PathBuf])`).
- `check_all(home, expected)` keeps its signature for D3 callers and calls `check_all_with` with the real managed path and no projects; the daemon calls `check_all_with` with R4's projects.
Return type gains the project: `Vec<(InstallRecord, String, EntryState, Option<PathBuf>)>`; call sites in the CLI and daemon are updated.

## 2. Precedence (R1, R2)
For one record and event: D3's state first (`unreadable`, `missing`, `changed` stop there). Then `managed_only` (managed file readable, `allowManagedHooksOnly == true`), then `disabled` (effective flag), then the handler's own `if` / `timeout`. Why this order: the first reason that stops the hook is the one the owner must fix first; a handler fix is useless while all hooks are off.

## 3. Projects (R4)
Distinct `project` strings from `turns.db` bodies, newest turn first, kept when absolute and `is_dir()`; capped at 200 so a start check reads at most 400 small files (cap reason: start time stays bounded; the owner's active projects are far fewer). Read in the daemon at start from the open `TurnLog` (no decryption: `project` is in clear).

## 4. Threshold (R1, `timeout_low`)
Below 2 s: the shim itself may wait up to 1 s on stdin (decision 054) plus its 35 ms try and process start; Claude Code's unit is whole seconds in practice, so a timeout of 1 can cut a slow start and 0 or a negative value is nonsense. Default (absent) is fine.

## 5. Failure modes
| Case | Handling |
|---|---|
| a project file unreadable or invalid | that level is skipped (as Claude Code skips an invalid file); not an error |
| managed file absent (normal) | no managed level |
| managed file unreadable / not regular / > 4 MiB | skipped; the CLI notes it |
| `disableAllHooks` not boolean | ignored at that level |
| a project directory removed | left out (R4) |

## 6. Tests (file → requirement)
- `core/tests/hookcfg_disabled.rs` (test author): every state of R1 from hand-built settings; precedence across managed, local, project, user (each level wins over the ones below, in all orders that matter); non-boolean flag ignored; `if` and timeouts 0, 1, 1.5, 2, "5", absent; `allowManagedHooksOnly` false or non-boolean is not `managed_only`; a FIFO or oversize project file is skipped without blocking.
- `cli/tests/hooks_check_disabled.rs`: `--project` lines, exit codes, the limits line.
- `daemon/tests/health_hooks_projects.rs`: health entries with `project`, projects from turns (non-absolute and missing dirs left out, cap 200).
- Fixtures: hand-built JSON in the tests, from the documented keys (no real settings committed).

## 7. Settled after the tests were written (test author's questions, 2026-12-08)
- The limits line goes to stderr; D3's `r14_check_ok` (exactly 2 stdout lines) stays as it is.
- The CLI checks only `--project` directories given on the command line; the daemon checks the known projects of R4.
- Project lines keep D3's line format with ` project=<dir>` appended.
- The managed path is a parameter only in core (`check_all_with`); CLI and daemon tests skip when a real managed file exists (none on the build machine).
- The test author's choices C1–C7 (core), C1–C5 (CLI), C1–C5 (daemon) are accepted as written at the top of each test file.
- Existing call sites that destructure `check_all` as 3-tuples or match every `EntryState` (core/tests/hookcfg.rs, cli, daemon) are updated by the implementer; no assertion is removed.

## 8. Review (independent, 2026-12-08)
No high finding. Fixed test-first (regression tests in `core/tests/hookcfg_disabled_review.rs` and `cli/tests/hooks_check_disabled.rs`, committed before the fixes; L1 and L2 shown failing first):
- **M1** an existing managed file that cannot be read (not regular, over 4 MiB, not a JSON object) was skipped silently, so `hooks check` could say `ok` while Claude Code's managed file switches hooks off. Now `managed_problem()` names it: the CLI prints it on stderr and exits 1; health has `hooks_managed` (null or the reason). Kept out of `check_all_with`'s entries so the test author's tests stand unchanged.
- **L1** `handler()` now matches only `type: command` handlers, as `present()` counts them.
- **L2** `--project` that is not a directory is a usage error (exit 2), never a silent "checked".
- **L4** the doc comment of `Writer` is back on it. **L6** a test pins the limits line to stderr.
Recorded, not changed:
- **L3** `is_dir()` on each known project at start can be slow on a hung network mount; the start check reads only paths the owner worked in. Limit.
- **L5** D3's older tests call `check_all`, which now reads the real managed file; on a machine whose managed file switches hooks off they would fail. The build machine has none. Limit, stated for the owner.
- **L7** the same project given twice is checked twice (cosmetic). **L8** the Claude Code rules apply to every record; only `claude-code` ships (D3k, D3g must revisit). **L9** `"if": null` counts as `skipped_if` (the safer reading; Claude Code's handling of null is not documented).
- A project file over 4 MiB holding `disableAllHooks: true` is still skipped (design §5); a project-level note is left to a follow-up if it matters.

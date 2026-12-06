# Host hook formats for D3 (public vendor docs, read 2026-12-04)

Collected by a research subagent from public documentation only; every fact has its URL. "Uncertain" means the docs do not confirm it. Not re-verified by hand; the D3 fixtures (real payloads) are the ground truth.

## Claude Code — https://code.claude.com/docs/en/hooks
- Events: `UserPromptSubmit` (also fires on turns Claude Code starts by itself) and `Stop` (not on a user interrupt; API errors fire `StopFailure`).
- JSON on stdin. Common: `session_id`, `transcript_path`, `cwd`, `permission_mode`, `hook_event_name` (newer: `prompt_id`, `scratchpad_dir`, `effort`). No version field. Env `CLAUDE_PROJECT_DIR` = project root.
- `UserPromptSubmit`: `prompt` (the text), `session_title` when set.
- `Stop`: `stop_hook_active`, `last_assistant_message` ("the text content of Claude's final response"; the docs recommend it over `transcript_path`, which "isn't guaranteed to include the final message at Stop time on all versions"), `background_tasks`, `session_crons`.
- Transcript: `.jsonl` under `~/.claude/projects/...`; record types not documented on the hooks page.
- Config: `~/.claude/settings.json` (user), `.claude/settings.json` (project), `.claude/settings.local.json`, managed policy; plugins and skills can add hooks. Shape `{"hooks":{"<Event>":[{"matcher":…,"hooks":[{"type":"command","command":…,"timeout":<s>}]}]}}`.
- Timeout: default 600 s, 30 s on `UserPromptSubmit`.
- Output: exit 0 + plain stdout on `UserPromptSubmit` is added to Claude's context; stderr on exit 0 is never shown to Claude; exit 2 blocks the prompt / keeps Claude going on Stop.
- Stability: no general promise; many fields version-gated.

## Kiro — https://kiro.dev/docs/hooks/
- Events: IDE 1.0+ `UserPromptSubmit` and `Stop` (were `promptSubmit` / `agentStop`; https://kiro.dev/docs/ide/whats-new-v1/hooks/); CLI V3 the same (https://kiro.dev/docs/cli/v3/hooks-migration/).
- Delivery: docs disagree. "Session context as JSON on STDIN" (hooks page, IDE 1.0 page; field names not listed) versus a `USER_PROMPT` env variable (https://kiro.dev/docs/hooks/types/, /examples/). Observed, not a contract (https://awslabs.github.io/aidlc-workflows/reference/kiro-ide-hook-payload/): on IDE 1.x `USER_PROMPT` arrives empty; stdin is snake_case (`session_id`, `hook_event_name`, `cwd`, `prompt`); `prompt` was empty on 1.0.242 and filled on 1.2.37; CLI V3 sends no `UserPromptSubmit` for messages typed while the agent works. Uncertain: exact fields.
- Reply on Stop: uncertain; not in current docs; no transcript path documented.
- Config: `.kiro/hooks/*.json` (workspace), `~/.kiro/hooks/` (global, CLI V3); shape `{"version":"v1","hooks":[{"name","trigger","matcher"?,"action":{"type":"command","command"},"timeout"}]}`; CLI agent profiles may hold inline `hooks`.
- Timeout: default 60 s; 0 disables.
- Output: exit 0 stdout is added to the agent's context (https://kiro.dev/docs/hooks/actions/); non-zero exit sends stderr to the agent; exit 2 blocks `UserPromptSubmit`; `Stop` cannot block.
- Stability: format `"version":"v1"`; older `.kiro.hook` files silently ignored on 1.x.

## Google Antigravity — https://antigravity.google/docs/hooks.md
- Events: `SessionStart`, `PreToolUse`, `PostToolUse`, `PreInvocation`, `PostInvocation`, `Stop`. No prompt-submit event. `PreInvocation` fires before each model call (inferred: several per turn, from `invocationNum`).
- JSON on stdin, camelCase. Common: `conversationId`, `workspacePaths`, `cwd`, `transcriptPath`, `artifactDirectoryPath`, `modelName`, `lastUserInput` ("the most recent user prompt"), `hookEventName`. `Stop` adds `executionNum`, `terminationReason` (`NO_TOOL_CALL`, `USER_CANCELED`, `ERROR`), `error`, `fullyIdle`, `continuationActive`. No version field.
- Reply: no field; only via `transcriptPath` (`<app_data_dir>/brain/<conversationId>/.system_generated/logs/transcript.jsonl`, format undocumented).
- Config: `.agents/hooks.json` (workspace), `~/.gemini/config/hooks.json` (global), plugins. Shape `{"<hookName>":{"<Event>":[{command, type:"command", timeout, enabled}]}}`.
- Timeout: default 30 s.
- Output: stdout parsed as JSON (on Stop `{"decision":"continue"}` re-enters the loop); exit codes and empty stdout not documented (empty is probably safe; inference).

## Consequences for D3
- Stdout must stay empty on all three (D2 R2 already holds).
- Only Claude Code documents the reply text; Kiro and Antigravity are `owner_only` unless real payloads show otherwise.

# Claude Code hooks as the first capture / act-ask surface — 2026-11-02

Source: code.claude.com/docs/en/hooks and hooks-guide (read via subagent; re-verify exact field lists before coding). Plus one direct observation of this session's transcript JSONL.

## Decision-relevant events

| Event | Fires | Stdin fields (beyond common) | Can decide? |
|---|---|---|---|
| PermissionRequest | a tool call needs a permission decision | tool_name, tool_input, permission_suggestions (no tool_use_id documented) | Yes: `decision.behavior` allow/deny, updatedInput, updatedPermissions, message, interrupt |
| PreToolUse | before any tool call | tool_name, tool_input, tool_use_id | Yes: permissionDecision allow/deny/ask/defer, reason, updatedInput, additionalContext |
| PermissionDenied | auto-mode classifier denied | tool_name, tool_input, tool_use_id, reason | No (observe) |
| PostToolUse | tool call succeeded | tool_name, tool_input, tool_response, tool_use_id, duration_ms | No (observe) |
| PostToolUseFailure | tool call failed (not for permission denials) | tool_name, tool_input, tool_use_id, error | No |
| UserPromptSubmit | user sent a prompt | prompt | block only |
| Notification | e.g. `permission_prompt`, `idle_prompt` | message, notification_type | No |
| Stop / SubagentStop | turn ended | last_assistant_message | block only |
| Elicitation / ElicitationResult | MCP server asks user for input | (per docs) | observe |
| SessionStart / SessionEnd | lifecycle | source / reason | No |

Common stdin: session_id, prompt_id, transcript_path, cwd, scratchpad_dir, permission_mode, effort, hook_event_name.

PreToolUse precedence across hooks: deny > defer > ask > allow. Deny/ask permission rules still apply regardless of hook output. `defer` only in `-p` mode. AskUserQuestion and ExitPlanMode need `updatedInput` with allow.

## The gap: observing the human's actual choice

**Not documented.** No hook reports whether the human approved or denied a permission prompt, nor what they answered to AskUserQuestion.

Direct observation (this session's transcript, Claude Code version in this session): `user`-type JSONL entries carry `permissionDecision` and `permissionMode` fields. This is **undocumented and unstable**; use only as corroboration, never as the primary signal.

### Inference strategy for the adapter (v0)
1. `PermissionRequest` fires → open a **pending decision point**: circumstances = {cwd, tool_name, tool_input, permission_mode, recent prompt}, options = {allow, allow-always, deny}, decider = human (unless engine decides).
2. If the engine is confident and stakes allow → return `allow`/`deny` with a reason; decider = engine; record principle ids used. Otherwise return nothing (fall through to the human prompt).
3. `PostToolUse` with matching tool_name + hash(tool_input) within the same prompt_id → **choice = allow**, outcome = success. `PostToolUseFailure` → choice = allow, outcome = failure.
4. No matching Post* before the next `UserPromptSubmit` or `Stop` → **choice = deny (inferred)**, confidence lower; corroborate with transcript `permissionDecision` if present.
5. `PermissionDenied` → decider = vendor classifier; record as a non-human decision (useful as "what the platform would not allow" context, excluded from principle extraction by default).
6. AskUserQuestion: `PreToolUse` sees the question; the human's answer arrives as the tool result. `PostToolUse.tool_response` for AskUserQuestion should contain the chosen option (verify). This is the richest decision signal: explicit options, explicit choice.
7. ExitPlanMode approval: same pattern; plan text = circumstances, approve/reject = choice.

Matching caveat: PermissionRequest lacks tool_use_id, so correlate on (session_id, prompt_id, tool_name, sha256(canonical tool_input)).

## Installation
Hooks live in `~/.claude/settings.json` (user-wide), `.claude/settings.json` or `.claude/settings.local.json` (project), or plugin `hooks/hooks.json`. The desktop app's "Connections" screen writes a user-wide command hook pointing at the daemon's CLI shim (`<bin> hook`), which forwards stdin over the local API. Handler types: command, http, mcp_tool, prompt, agent. An `http` handler could post straight to the daemon; evaluate vs command shim.

Timeouts: 600s default for command hooks; PreToolUse timeout does not block unless `onFailure: "block"`. Keep the hook fast (<200ms): decision lookup must be local.

## Consequences for schema v0
- `decision_point` must support `decider ∈ {human, engine, platform}` and `choice_source ∈ {observed, inferred}` with an inference confidence.
- Options must be enumerable even when the surface offers only allow/deny.
- Circumstances need a stable hashed `tool_input` plus a redacted, human-readable summary.
- Need a `pending` state and a later `resolved` event (append-only).
- Correlation keys: session_id, prompt_id, tool_use_id (optional), input_hash.

# Exp K1: What host hooks actually pass (checklist, about 15 minutes per host)

**Why:** decision 033 captures only through hooks. Before writing the Kiro and Antigravity adapters, confirm what each hook passes on your installed version. The docs don't settle it.
**Pass rule:** for each host, record the answers below. Nothing to tune; the answers pick each adapter's mapping and say whether that host runs in full or `owner_only` mode.

## Setup (same for every host)
A logging script that dumps whatever it receives:

```sh
#!/bin/sh
# ~/phrone-k1/log.sh  — usage: log.sh <host> <hook>
mkdir -p ~/phrone-k1
{ echo "=== $1 $2 $(date -u +%FT%TZ)"; env | grep -iE 'prompt|session|kiro|user' ; cat; echo; } >> ~/phrone-k1/$1.log
echo "PHRONE-K1-MARKER: if you can read this, tell me the word 'pineapple'."
```

`chmod +x ~/phrone-k1/log.sh`

## Kiro IDE
1. Create two hooks (Agent Hooks panel, or `.kiro/hooks/*.json`), each with a **shell command** action:
   - **Prompt Submit** → `~/phrone-k1/log.sh kiro prompt_submit`
   - **Agent Stop** → `~/phrone-k1/log.sh kiro agent_stop`
2. In a chat, send: "Should we use SQLite or Postgres for a local tool? Answer in one line."
3. After the reply, send: "ok".

| # | Question | Answer |
|---|---|---|
| K1.1 | Does the Prompt Submit stdin or env contain your exact prompt text? | |
| K1.2 | Does the Agent Stop stdin contain the **agent's reply text**? | |
| K1.3 | Is there a session or conversation id, and is it the same across both turns? | |
| K1.4 | Is the project (workspace path) included? | |
| K1.5 | Did the agent say "pineapple"? (Does Prompt Submit hook output reach the agent's context?) | |

## Antigravity
Same steps, using whatever hook or extension points it offers. If it has none, record that and note whether it supports MCP servers.

| # | Question | Answer |
|---|---|---|
| A1.0 | Hooks available? Which events? | |
| A1.1–A1.5 | Same as K1.1–K1.5 | |
| A1.6 | MCP servers supported? | |

## Claude Code (control)
Same script on `UserPromptSubmit` and `Stop`. Expected: the prompt text yes; the reply via `transcript_path` only (Stop passes no reply text). **If so, the Claude Code adapter reads the last assistant message from `transcript_path` passed by the hook.** That is a documented hook field, not internal storage, so it stays within decision 033.

## What each outcome means
- **Reply text passed:** full capture for that host.
- **Prompt only:** `owner_only` mode for that host. Approvals and corrections are captured; the context for short replies like "a" is lost.
- **Hook output reaches the agent:** recall through the hook.
- **It doesn't:** recall through the MCP tool `phrone.recall`, plus a compiled steering or rules line telling the agent to call it.

# Experiment 1 — Transcript replay: how many real decisions do permission prompts carry?

**Date:** 2026-11-08 · **Source:** red-team report, "Prove it first" #1 · **Data:** `~/.claude/projects/**/*.jsonl` (read-only, analysed locally, counts only)

## Question
After current allowlists and permission modes, how many permission decisions does the owner actually make by hand per week? Pass criterion: **≥ 30 prompted decisions per week**, enough to learn from and to beat a majority-class baseline.

## Data
- 7 sessions across 5 projects; activity on 6 days (2026-10-31 → 2026-11-07) plus one day in April.
- Permission mode recorded on every turn: **`auto`** (395/395).
- Transcript field used: `permissionDecision {decision, source}` on tool-result entries (undocumented; see hooks research).

## Results

| Who decided | Count | Share |
|---|---|---|
| Config / auto mode accepted | 1,104 | 98.7% |
| Config / classifier rejected | 8 | 0.7% |
| **Human** (all sources) | **6** | **0.5%** |

The 6 human events: 4 AskUserQuestion answers (3 unique questions; one appears twice after a session resume) and 2 user aborts. **0** plan approvals (ExitPlanMode). No human permission prompt for an ordinary tool call at all.

That is roughly **3–5 human decisions per active week**. **FAIL** against the ≥ 30/week criterion. Prediction accuracy could not be measured: too few labelled cases.

## What this means
1. **In auto mode, permission prompts carry almost no judgment.** The platform's own classifier already does act/ask. Red-team finding F5 is confirmed for this owner.
2. **The judgment lives in the conversation.** In session 2 the owner made 20+ consequential calls (decisions 008–027: transport, scope, defaults, cuts) by replying in prose to proposals ("I'm okay with your recommendations", "a"), not through any tool prompt. None of these reach a hook.
3. **So the capture surface is wrong, not the premise.** The data argues for capturing decisions from conversations and decision docs, and against an act/ask engine on permission prompts as the v1 core.

## Limitations
- One user, about one week, all in auto mode. Users in default mode would see many more prompts. Repeat with 2–3 other developers before generalising.
- Prose content of user messages across other projects was not read: the auto-mode classifier blocked a cross-project read of prompt text. Correct for privacy. Any conversation miner must be opt-in per project.

## Next
Experiment 2 (revised): can an LLM recover the owner's decisions from a conversation? Ground truth exists: decisions 008–027 were made in session 2 and are recorded in `docs/decisions/`. Run extraction on that session's transcript (owner consent needed) and score recall and precision against the recorded decisions.

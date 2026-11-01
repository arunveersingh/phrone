---
name: checkpoint
description: Save project state before closing a session. Updates PLAN.md status, ticks completed roadmap items, and records new decisions so the next session can resume cleanly.
---

Checkpoint the project before the session closes.

1. Review what was accomplished in this session from the conversation.
2. In `PLAN.md`:
   - Tick any roadmap items that were completed.
   - Add new open questions if any surfaced.
   - Append new rows to the Decisions log table for decisions made this session.
   - Rewrite the **Status** block: last updated (today's date and session number), phase, done this session, next action, blockers.
3. For each new decision, write `docs/decisions/NNN-short-title.md` with sections: Context, Decision, Consequences. Number sequentially.
4. If the folder is a git repo, stage and commit with a one-line message summarising the session. Do not push.
5. Confirm to the user in two or three lines what was saved and what the next session should start with.

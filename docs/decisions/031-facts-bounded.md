# 031 — Facts exist only as what decisions rest on (bounded)

**Date:** 2026-11-08
**Origin:** owner-initiated question ("can I add facts into the system whose origin was not a question?"); the assistant proposed the bounded form; the owner approved it ("okay, keep them bounded"). Amends 030.

## Context
- Decision 030 linked every decision to a question. Many things decisions rest on are not answers to questions: "single user, one machine", "deploys to Fly.io", an experiment result.
- If a reason exists only as text inside each decision, a change in the world can't flag the decisions that rested on it (need C, first-principles §2.4).
- Unbounded facts would turn Phrone into generic agent memory (first-principles §6), flood the review queue (R3) and bury recall.

## Decision
1. **A third record kind: `fact`.**
   - Fields: statement, scope, source, `kind: observed | stated | experiment`, `as_of`.
   - It replaces 030's "finding": experiment results such as Exp 1 / 2 / 2b are facts with `kind: experiment`.
2. **Questions are required only for decisions.** Facts and principles need no question.
3. **Bounded entry:**
   - The extractor proposes a fact only when a candidate decision `assumes` it. No standalone fact extraction.
   - The owner may add a fact by hand. It is still labelled as a fact.
4. **Facts don't compile.** They never go into AGENTS.md / CLAUDE.md or any other compiled artifact on their own; only decisions and principles do.
5. **Change flags dependents.** When a fact is revised or withdrawn, every decision that `assumes` it, directly or through other decisions, is flagged "needs review", the same as for a superseded decision in 030.
6. **Positioning is unchanged:** a ledger of your judgments, and of the facts those judgments rest on.

## Consequences
- Schema §5.7: `fnd_` → `fact_` with a fact object; event kinds `fact.recorded` / `fact.revised` / `fact.withdrawn`.
- Review queue: a proposed fact is shown inside the decision that rests on it, not as a separate item.
- Facts no decision points to are allowed only when added by hand. They are listed under "unused facts" so they don't grow silently.

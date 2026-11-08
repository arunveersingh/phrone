# 036 — Storage: one SQLite file per project, plus a global one; decisions have a scope

**Date:** 2026-11-09
**Origin:** owner-initiated ("I would prefer a simple db… easy to build a UI on top… portable… db at project level; but I may want to use the decision taken in one project in other projects too"). The assistant proposed the scopes and promotion rules, and the owner approved them ("go ahead"). Replaces the "Markdown in git" and "two ledgers" proposals.

## Decision
1. **Files:**
   - `<project>/.phrone/phrone.db`: SQLite, holding that project's decisions, questions, facts, links and events.
   - `~/.phrone/global.db`: decisions you apply everywhere, principles, learning state, the turn log and keys.
   - `~/.phrone/projects.toml`: the registry of project dbs.
   - `phroned` opens all of them and is the single writer for each (decision 034).
2. **Scope on every decision:**
   - `project` (default): recalled only in that project.
   - `global`: recalled everywhere.
   - `tagged` (e.g. "rust", "cli tools"): recalled in projects with matching tags.
3. **Crossing projects:**
   - **(a) Promote:** "apply everywhere" copies the decision to `global.db` with `promoted_from`. The evidence stays in the source project.
   - **(b) Suggest:** the same question answered the same way in two or more projects makes Phrone propose promotion. The owner decides.
   - **(c) Related recall:** a match found only in another project is shown as "In project A you decided X. Apply here?", never as "already decided" (scenario S4).
4. **Conflicts:** the more specific scope wins (project over tagged over global), and the override is shown openly.
5. **Portability and readability:**
   - Copy `.phrone/` and the project's decisions go with it.
   - `phrone export` writes Markdown or JSONL, so decisions stay readable without Phrone (first-principles constraint 5).
   - Committing `phrone.db` to git is a per-project choice; the default is gitignored.
6. **Each db has its own hash chain** (formal model §2). Cross-db links name `{db, id}`.

## Consequences
- First-principles §8.4 ("project decisions served by git") is superseded. History comes from each db's own event chain.
- New scenarios S21 (promote, then recall in another project) and S22 (a project decision overrides a global one, and the override is shown).
- The UI reads the same SQLite files through `phroned`. No separate UI store.

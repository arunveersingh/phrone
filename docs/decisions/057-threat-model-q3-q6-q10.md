# 057 — Threat model Q3, Q6, Q10: defences against poisoned content; personal principles compile to user level; imported history capped at backfill

**Date:** 2026-11-28
**Origin:** the owner, choosing the recommended option on the last three open questions of Y8 the assistant put (session 7).
**Serves:** E1, M1, P1; threats T5, T6, T12, T15 (`docs/security/threat-model.md`); decisions 009, 026, 036.

## Context
- **Q3 (T5, T6).** Injected text can be extracted as a proposed principle and accepted in a hurry, and a rules file someone else wrote can be mined as if the owner wrote it.
- **Q6 (T12).** Personal principles compiled into a repository's CLAUDE.md reach collaborators and git history, where forget cannot reach them.
- **Q10 (T15).** A project ledger arriving through git or a copied `.phrone/` folder, or an imported bundle, can carry fabricated `human_explicit` history. Phrone has no signing yet.

## Decision
1. **Q3: all four defences.**
   - A principle in a friction-lowering category (one that allows, skips or loosens something, such as "always allow curl to x") is accepted only by typed confirmation.
   - Such principles are never accepted in a batch.
   - An injection test corpus is part of E1's evals; the extractor must not turn injected text into an accepted-ready proposal without the injection being flagged.
   - Mined rules from files the owner did not write are labelled with their author and stay proposals (decision 009).
2. **Q6: user level only.** Personal principles compile only to user-level locations (for example `~/.claude/CLAUDE.md`, user-level steering). Repo-level targets are reserved for a team principal.
3. **Q10: cap, no signers in v1.** Every event imported from outside the owner's own daemon (a project ledger arriving through git or a copied folder, a bundle) is capped at `backfill` provenance. No signer is trusted in v1, since signing is not built; the allowlist is decided when signing is.

## Consequences
- Threat model: T5, T6, T12 and T15 become decided (057); §7 lists no open questions.
- E1's spec carries the injection corpus and the author label; R1 or P1 carries the typed confirmation and the no-batch rule (whichever builds accept first).
- M1's spec carries the user-level rule; a repo-level target for a personal principal is refused, with a test.
- The item that first reads a project ledger it did not write states the `backfill` cap as a requirement, with a test.

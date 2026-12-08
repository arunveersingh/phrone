# 062 — E1a review answers: unverified proposals are uncertain, "nope" rejects, a rules-file miner item

**Date:** 2026-12-08
**Origin:** the E1a independent review and mutation run raised six questions (Y27). The assistant gave a recommendation for each; the owner chose every recommendation.

## Context
- A same-user process that is not the verified `phrone` binary can post an agent turn. Its standing is `agent` either way, so a planted proposal followed by the owner's real "yes" was a clear, observed approval.
- The once-index (E1a R13) reads turn ids from encrypted content, so a candidate the owner forgets is proposed again after a restart. No shipped route forgets a decision yet; R1 brings one.
- A proposal left 30 minutes or more is written `assistant_only`; a reply after that is never recorded (R9 with R13).
- Two D2 FIFO stress tests timed out once under load during E1a's CI; alone they pass.
- Threat T6 (mining rules files the owner did not write) was verified by "E1"; E1a leaves file mining out.
- "nope" is an uncertain approval under E1a R6.

## Decision
1. **R8b stays.** A proposal from an agent turn the verified shim did not send (including spool replays) is approved only `uncertain`, `observed: false`.
2. **Forgotten candidates:** R1 stores a keyed fingerprint (C2d) of `(proposal_turn, item)` in clear in the `decision.proposed` body, and the once-index uses it, with a test there.
3. **Late replies:** kept as they are now. The item that adds an automatic extraction trigger (decision 060 §4) lets a later owner-approved candidate supersede the assistant-only one for the same item.
4. **The load flake** joins T9d.
5. **A new backlog item, E1e,** mines rules files (decision 013) and carries T6: mined rules from files the owner did not write carry their author and stay proposals (decision 057 §1).
6. **"nope" and "nah"** join the rejection words of E1a R6.

## Consequences
- E1a: R6 gains two words; R8b is final.
- R1 and E1b carry notes for points 2 and 3. The threat model's T6 row points at E1e.

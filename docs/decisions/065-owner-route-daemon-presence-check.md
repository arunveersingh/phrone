# 065 — Owner route: phroned runs the OS presence check itself (amends 051 §1); R1 scope

**Date:** 2026-12-08
**Origin:** the owner, answering Y29: "B and all recommendations" (option B for Q1, and the recommendation for each of Q2–Q8 in `specs/R1/scope-questions.md`).
**Serves:** threat T4 (`docs/security/threat-model.md`); scenario S14; decisions 009, 034, 043, 051 §1, 057 §1, 058 §5, 060, 062 §2.
**Amends:** decision 051 §1 (where the OS check runs and which clients may ask). Its rule that no owner-only operation is accepted on the ordinary socket, and that no owner token file exists, stands.

## Context
Decision 051 §1 lets owner-only operations (accept, reject, forget, settings) in only through the UI over Tauri IPC, behind an OS check. No UI exists, and Tauri versus a terminal UI is still open (PLAN Phase 1). R1, the review queue, therefore could not be specified without a channel for the owner's yes (Y29). Three options were put to the owner: A, build a Tauri app first; B, let `phroned` run the OS check itself, whatever the client; C, a CLI confirm recorded as self-asserted (reopens T4).

## Decision
1. **Owner route (Q1, option B).** Owner-only operations go to a separate owner route of `phroned`, never the ordinary socket API. Before it writes, `phroned` asks the OS for user presence. On macOS that is a keychain item with a user-presence access control, so macOS shows Touch ID or the login password. A caller can send the request; only the person at the machine can pass the check. The agent (A1) can therefore start a request but cannot complete it.
   - One check covers one review connection (a review session costs one touch, not one per item). The connection ends when the client closes it or after an idle limit set in R1a's design with its reason.
   - Any client may use the route: `phrone review` (CLI) first, the Tauri UI later on the same route.
   - Where no presence check exists (Linux today; Windows), the owner route does not exist and owner operations stay refused, as under 051.
   - No owner token file, as under 051.
2. **Spike first.** Before R1a is specified, a spike of about one session (R1s) answers: does macOS show the prompt from a background `phroned` (launchd agent and a plain process); what happens with no logged-in GUI session, a locked screen, or no Touch ID hardware; and how the check is reached (the `keyring` crate if it exposes access-control flags, else FFI in `phrone-sys` with `unsafe` and a note, or a new crate such as `security-framework`, with a cargo-deny note). Running the prompt needs the owner at the machine: the probe is owner-run. If the spike shows B cannot work, it goes back to the owner with option A; nothing is built on a guess.
3. **Split (Q2).** R1a: review operations in the core, the owner route, `phrone review` (CLI), S14. R1b: the minimal UI, on the same route, after daily use (mirrors 060 §4, CLI first).
4. **A question at confirm (Q3).** A decision is confirmed into a question: the owner picks an existing question of that store (listed) or types a new one. Written in order: the question and its wording (new only), the `answers` link, then `decision.confirmed`. No confirmed decision without a question.
5. **Conflict at confirm, S14 (Q4).** If the chosen question already has an active answer, the confirm is refused (C3 R7, I4) and the owner chooses: **keep** (the new one is rejected), **replace** (the old one is superseded by the new one), or **later** (the new one stays proposed). Nothing is decided automatically. A decision in another project is related, not conflicting (S04, P1).
6. **Edit (Q5).** No new event kind (decision 043). An edit writes a new `decision.proposed` with origin `owner_edited` and a `source` naming the original candidate; it is confirmed in the same step, and the original is rejected.
7. **Scope of R1 (Q6).** R1 reviews decisions only. Confirm is one item at a time; reject may be batched. 057 §1's typed confirmation for principles moves to whichever of L1 or P1 first accepts principles.
8. **Permission flow (Q7).** 058 §5's Claude Code permission flow (api-v0 §6, `decide` / `resolve`) moves wholly to K1 (hot path).
9. **Forget (Q8).** Forget is an owner operation on the same route, with api-v0 §4.2's preview and confirm token. 062 §2's keyed fingerprint for the once-index comes with it, in R1a.

## Consequences
- The architecture no longer waits on Tauri for the owner's yes. Daily use needs R1s, then R1a; R1b follows daily use.
- T4's mitigation changes wording: the OS check is run by `phroned` on the owner route, not by the UI. Its status stays "decided"; it becomes verified when R1a's tests and the owner-run probe pass.
- The CLI becomes a front end for owner operations, so the CLI must never cache or forward a passed check to another process; R1a's tests cover a second connection that has not passed the check.
- Residual: the agent can make the prompt appear (prompt fatigue: the owner might touch without reading). R1a shows what is being approved in the terminal before the prompt, and the prompt's reason string names Phrone and the operation. Noted for the threat model; no further mitigation now.
- Linux and Windows users get no owner operations until a presence check exists there (polkit or similar), as under 051.
- Backlog: R1 is replaced by R1s (spike), R1a and R1b. E1e, P1, K1 and L1 now depend on R1a. 057 §1's note moves to L1 and P1; 058 §5's note to K1.

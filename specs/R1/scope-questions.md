# R1 — Scope questions for the owner (Y29, 2026-12-08)

R1 stopped at the spec step. Before the spec can be written, the owner needs to answer the questions below. Each one has a recommendation. I have written no code and no tests.

## The blocker: where the owner says yes (Q1)

**What stands.** Decision 051 §1 (threat T4) says that owner-only operations are never accepted over the socket, from any caller. These are accept, reject, forget and settings. They come only through the UI over Tauri IPC, behind an OS check (Touch ID or the keychain prompt). Decision 051's consequences add: "Before the UI exists, no owner-only operation can be performed through the daemon at all."

**Why it blocks R1.** R1 is "Review queue (CLI + minimal UI)". Confirm and reject are exactly those owner-only operations. A `phrone review confirm` over the socket would let the same-user agent (A1) confirm its own proposals, which is T4. The UI does not exist: there is no `app/` folder, and Tauri versus a terminal UI is still "decided with the Tauri prototype" (PLAN Phase 1). The architecture does not say how the Tauri app reaches `phroned` with owner rights.

**Options.**
- **A. Build the owner channel as 051 says: a Tauri UI first.** R1 splits:
  - **R1a:** review operations in the core, the read-only candidate list on the socket, and `phrone review list`.
  - **R1b:** a minimal Tauri app with a review screen and a Touch ID check. It reaches `phroned` over a separate owner route that checks the app's signed binary hash.
  - Cost: Tauri is a large new dependency tree (cargo-deny review). It also needs a web front end, and macOS LocalAuthentication through `phrone-sys` (`unsafe`). Milestone 1 moves out by roughly 1–2 weeks of sessions (rough guess).
- **B. Amend 051 so the daemon runs the OS check itself, whatever the client is (recommended, after a short spike).**
  - An owner operation goes to a separate owner route. Before it writes, `phroned` asks macOS for user presence (a keychain item with a user-presence access control, so macOS shows Touch ID or the login password).
  - The agent can send the request but cannot pass the check. One check covers one review connection, so a review session costs one touch, not one per item.
  - `phrone review` (CLI) becomes the first front end, and the Tauri UI later uses the same route.
  - Linux: no owner route until there is an equivalent check (polkit or similar), so it stays refused as today.
  - **What I am unsure of:** whether macOS shows that prompt from a background `phroned`, and how it behaves with no logged-in GUI. A spike of about one session answers this before R1a is specified. The `keyring` crate already in the tree may not expose access-control flags. In that case it is FFI in `phrone-sys` (`unsafe` with a note) or a new crate (`security-framework`), decided in the spike.
- **C. CLI confirm now, labelled `self_asserted` rather than `human_explicit`, and upgraded when a channel exists.** Not recommended. The agent could confirm its own proposals and they would become active and recalled, so T4 is open again.

## Other scope points (each with a recommendation)

- **Q2, split.** R1a covers the review operations, the owner route, the CLI and S14. R1b (the minimal UI) becomes its own item. This mirrors decision 060 §4 (CLI first). Recommended.
- **Q3, the question at review.**
  - Mode none writes no question (060 §3). Confirming therefore asks the owner to pick an existing question in that store (listed) or to type a new one.
  - It writes, in order: the question and its wording (new only), the `answers` link (proposed and confirmed), then `decision.confirmed`.
  - Recall (K1) works by question, so a decision with no question could never be recalled.
  - Recommended: the question is required.
- **Q4, S14 conflict.** If the chosen question already has an active answer, C3 R7 (I4) refuses the confirm. The owner then gets three choices: **keep** the old answer (reject the new one), **replace** it (the old one is superseded by the new one), or **later** (the new one stays proposed). Nothing happens automatically. A decision in another project is related, not conflicting (S04, P1). Recommended.
- **Q5, edit.** No event kind for an edit exists (decision 043). Editing therefore writes a new `decision.proposed` with origin `owner_edited`, its `source` naming the original candidate. That new candidate is confirmed in the same step, and the original is rejected. No new event kind is needed. Recommended.
- **Q6, batches and principles.** R1 reviews decisions only, not principles. The typed-confirmation rule of 057 §1 therefore moves to the item that first accepts principles (L1 or P1). In R1, confirm is one item at a time and reject may be batched. Recommended.
- **Q7, the permission flow.** Decision 058 §5 puts the Claude Code permission flow (api-v0 §6, `decide` / `resolve`) "with R1 and K1". It is on the hot path, so it moves wholly to K1. Recommended.
- **Q8, forget.** Decision 062 §2 says R1 brings the first forget route. Forget is an owner operation on the same route, with the preview and confirm token from api-v0 §4.2. The keyed fingerprint of 062 §2 goes in with it. Recommended.

## Effect on milestone 1
- **Option A:** daily use needs R1a and R1b before K1.
- **Option B:** it needs the spike, then R1a; R1b can follow daily use.

## Answer (owner, 2026-12-08)
"B and all recommendations": option B for Q1 (after the spike R1s) and the recommendation for each of Q2–Q8. Recorded as decision 065.

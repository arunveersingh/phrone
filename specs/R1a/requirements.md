# R1a — Requirements: review queue (CLI), owner route with the presence check, forget; S14

**Serves:**
- scenario S14 (two hosts answer one question: you choose, no answer wins silently);
- decisions 009, 034 (one review queue for all hosts), 043 (no new event kind), 051 §1 (as amended), 052 (only `phrone-sys` has `unsafe`), 057 §1, 062 §2 (the once-index survives a forgotten candidate), **065 (owner route; Q1–Q8)**, **066 (objc2 crates)**, **068 (LocalAuthentication)**, 070 (V1b: sliced reads), 039 §5 and C2d (keyed fingerprints);
- invariants I4 (one active answer per question), I5 (who may take a step);
- C3 R4, R7, R8 and the derived steps (`specs/C3/requirements.md`), C4 (forget);
- threat model T1, T4, T5; R1s findings ("For R1a").

**Tier:** 1. It writes decisions, questions, links and forgets into the ledger stores; T4 names the owner route.

## 1. Terms
- **Queue:** the decisions in state Proposed of every open store (global and project stores), all hosts together (034).
- **Owner route:** a Unix socket of `phroned` apart from the ordinary API socket: `<home>/run/owner.sock` (065 §1). Nothing on the ordinary socket changes the queue.
- **Presence check:** LocalAuthentication, policy `deviceOwnerAuthentication` (Touch ID, the login password as fallback), evaluated inside `phroned` (068). Passed means the system replied `ok = YES`; anything else is refused.
- **Session:** one owner-route connection. It is opened with a **purpose** (`review`, or `forget` of one object) and one presence check; it serves only that purpose.
- **Owner write:** a ledger write with actor `{"type": "human", "id": "owner"}` and provenance `human_explicit`. **Phrone write:** actor Phrone (`phroned@<version>`), provenance `engine` (C3 R4: proposals, questions, wordings and proposed links are Phrone's steps; confirmations are yours).

## 2. Review operations in the core (`phrone-core`, pure over a `Ledger`)
**R1, queue.** Lists each Proposed decision: id, store, origin, statement, approval (quote, certainty, observed), source (host, session, proposal turn), recorded time. Oldest first. A decision whose content is forgotten or unreadable is listed as such, without text.

**R2, questions.** For a store, lists the questions in state Open or Answered with their wording and, for Answered, the active answer's id and statement (065 §4 "an existing question of that store (listed)").

**R3, confirm (065 §4).** Confirms one Proposed decision into a question; the question is required.
- **Existing question** (of the same store): writes, in order, `link.proposed answers decision→question` (Phrone), `link.confirmed` (owner), `decision.confirmed` (owner).
- **New question** (wording typed by the owner, 1–500 characters after trimming): writes `question.recorded {text}` (Phrone), `question.confirmed` (owner), `wording.captured {text}` (Phrone), `link.proposed same_as wording→question` (Phrone), `link.confirmed` (owner), then the three writes of an existing question.
- A question in another store is refused (a decision in another project is related, not conflicting; S04, P1).
- If any write is refused, the writes before it stay (the ledger appends one event at a time); the answer names what was written, and the decision stays Proposed. Running the confirm again with the question it created succeeds.

**R4, conflict (065 §5, S14, I4, C3 R7).** When the chosen question already has an active answer, the confirm writes nothing and answers **conflict**, naming the active answer (id, statement, store, host). The owner then chooses:
- **keep**: the new decision is rejected (`decision.rejected`, owner);
- **replace**: in this order (C3 R7 and R22 allow no other: `decision.superseded` needs `by` to be active, and the new decision's `answers` link cannot be confirmed while the old one is active): `link.proposed answers new→question` (Phrone; skipped if a live one exists), `decision.confirmed new` (owner; its `answers` link is not yet confirmed, so I4 holds), `decision.superseded {id: old, by: new}` (owner), `link.proposed supersedes new→old` (Phrone), `link.confirmed` of it (owner), `link.confirmed` of the `answers` link (owner). For a new question the question's own writes of R3 come first. *(Corrected 2026-12-22 after the test author found the first order refused by C3 R22.)*
- **later**: nothing is written; the new decision stays Proposed.
Nothing is decided without the owner's choice.

**R5, reject (065 §7).** Rejects one or more Proposed decisions (`decision.rejected`, owner), one write each, in the order given; one refused write does not stop the others; the answer lists each result.

**R6, edit (065 §6, 043).** The owner gives a new statement (1–300 characters). Writes `decision.proposed` (Phrone, origin `owner_edited`, content: the statement, the original's approval, `source: {edited_from: <original id>}` plus the original's source) and then confirms it with R3/R4 in the same step; once the edited one is Active, the original is rejected (owner). On conflict "later" or "keep", the original stays Proposed and the edited proposal is rejected.

**R7, forget (065 §9, api-v0 §4.2, C4).** In two steps:
- **preview**: names the object, its kind and state, and what forgetting changes (links whose content goes, the question left Open if it was the active answer). Returns a confirm token: 128 random bits, valid for 120 s, for that object only, used once.
- **forget** with the token: writes `decision.forgotten` (owner delete). A wrong, used or expired token writes nothing.
R1a forgets decisions only (065 §7).

**R8, the once-index after forget (062 §2).** Every `decision.proposed` the extractor writes from now on carries in clear `once: "hmac-sha256:…"`, the keyed fingerprint (C2d R2) of `proposal_turn || 0x00 || item` (field `extract-once`, principal: the store). The once-index (E1a R13, and E1b's R11 when it lands) reads `once` first and the encrypted source only for candidates written before R1a. A forgotten candidate is then never proposed again: forget a candidate, restart, extract → not proposed again.

## 3. The presence check (`phrone-sys`, decisions 066, 068)
**R9, mechanism.** `phrone-sys` exposes `presence(reason: &str, limit: Duration) -> Presence` with `Presence::{Passed, Refused(String), Unavailable(String)}`. On macOS it calls `LAContext.evaluatePolicy(deviceOwnerAuthentication, localizedReason)` through `objc2-local-authentication` 0.3.2, `objc2` 0.6.5, `block2` 0.6.2, `objc2-foundation` 0.3.2 (and what they need: `objc2-encode`, `objc2-security`, `objc2-core-foundation`; gate 6), inside `unsafe` blocks in `phrone-sys` only (052). After `limit` (120 s, R1s) it calls `invalidate` and answers Refused("timeout"). `canEvaluatePolicy` false → Unavailable with the system's reason. On other systems: Unavailable("no presence check on this system").

**R10, only `ok = YES` passes (066 §2).** Cancel, a wrong password, the timeout, an error, or no reply all refuse. The reason string shown by macOS starts with "Phrone" and names the purpose (R12).

## 4. The owner route (decision 065 §1, consequences)
**R11, the socket.** `phroned` binds `<home>/run/owner.sock` (mode 0600, the same checks as the API socket) only when the presence check is available at start (R9: not Unavailable); otherwise no owner socket exists and owner operations stay refused (065 §1: Linux, Windows). Health shows `owner_route: "on" | "off (<reason>)"`.

**R12, opening a session.** The client's first message names the purpose: `{"open": "review"}` or `{"open": "forget", "id": <decision id>}`. `phroned` answers `{"asking": <what is asked>}` and runs the presence check with reason `Phrone: review decisions` or `Phrone: forget decision "<statement, first 60 characters>"`. Passed → `{"open": true}`; else `{"open": false, "why": ...}` and the connection closes. Any other first message closes it. One presence check runs at a time; a second opening while one is asking is refused at once ("busy"). *(Corrected 2026-12-22 after the independent review, finding 1; owner OK 2026-12-22: the `asking` line for a forget opening is `Phrone: forget decision` without the statement, so no decision text reaches a caller before a passed check. Only the system sheet shows the full reason, with control characters and line breaks made spaces. A forget opening names a decision; any other id answers `{"open": false}` before any check.)*

**R13, one session, one check (065 consequences).** A passed check is bound to its connection: it is never stored, written to a file, sent to another connection or kept after the connection closes. A second connection must pass its own check. A `review` session cannot forget; a `forget` session can only preview and forget the object it named.

**R14, limits.** A session closes after **5 minutes** without a request, and after **60 minutes** in all. Reason: a passed check lets any process that reaches the open connection's client act; a short idle limit bounds the time an unattended terminal stays open for that, and the cap bounds a session left running (065 §1: the idle limit and its reason are set here).

**R15, messages.** One JSON object per line each way, at most 64 KiB per line. Requests in a `review` session: `queue`, `questions {store}`, `confirm {id, question | new_question}`, `resolve {id, choice: keep|replace|later, against}`, `reject {ids}`, `edit {id, statement, question | new_question}`. In a `forget` session: `preview`, `forget {token}`. Every answer is `{"ok": ...}` or `{"error": {type, detail}}`. Unknown requests are errors; the session stays open.

**R16, on the writer.** Every owner write runs as a writer job (the single writer, 061 §1). A state-changing owner job never runs between the slices of a decisions read (V1b R3, note on R1a): it waits until the read has answered, as a second read waits.

**R17, the record.** Every owner write is an owner write (§1 Terms); Phrone's writes inside an owner operation are Phrone writes. Each operation's writes go to the store of its decision.

## 5. The CLI (065 §1, §3; consequences)
**R18, `phrone review [--home <dir>]`.** Before the presence check it prints the queue's size and says what is asked ("Touch ID: Phrone: review decisions"). After the session opens it shows each item (statement, origin, approval quote and certainty, host, project) and asks: confirm, reject, edit, skip, or quit. Confirm lists the store's questions (numbered) and takes a number or a new question; a conflict shows both decisions and asks keep, replace or later. It never caches or forwards a passed check (065 consequences). Exit codes: 0 done, 1 refused or failed, 2 usage.

**R19, `phrone forget <id> [--home <dir>]`.** Opens a `forget` session, prints the preview, asks the owner to type `forget`, and only then sends the token.

**R20, refused.** With no owner socket, `phrone review` and `phrone forget` print why (health's `owner_route`) and exit 1.

## 6. S14 and the owner-run checks
**R21, S14.** The steps are bound with a fake presence check: two sessions on two hosts answer one question differently; confirming the second gives the conflict and the owner's choice is asked; neither answer becomes active without it. The scenario's `Status:` line changes only with the owner's unlock at merge (protected path).

**R22, fake check in tests.** Tests replace the presence check through a `testing`-feature seam (pass, cancel, timeout, unavailable, slow). No test touches the real LocalAuthentication.

**R23, owner-run tests (068 §3, R1s).** An owner-run script (`specs/R1a/owner-run.md` with commands) checks on the owner's Mac: pass → opened; Cancel → refused; 120 s with no answer → refused; the reason text shown; a locked screen: does the unlock touch itself answer a waiting request without Phrone's reason being shown (R1s Q2a)? If it does, that goes to the owner before R1a merges (068 §3).

## Out of scope
- The UI (R1b); principles and typed confirmation (L1, P1; 065 §7); the permission flow (K1; 065 §8).
- Facts, links and questions as review items (decisions only, 065 §7); amending a confirmed decision.
- A keychain-item check (068 §2).

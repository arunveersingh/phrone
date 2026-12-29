# D2d — Design

## Modules
| Where | What |
|---|---|
| `core/src/anchor.rs` | `Entry.role: Option<String>`; `is_role`; `role_of_project(path) -> String`; `parse_log` reads 4 and 5 fields; `request_line(role, store, seq, head)` writes v2; `Report.newest_by_role: BTreeMap<role, (store, time)>` (later entries win, `merge` keeps the later slice's) and `Report.not_open: BTreeMap<store, (Option<role>, time)>`; `replaced(newest_by_role, open: &[(role, store)]) -> Vec<Replaced>` (pure). |
| `anchor/src/lib.rs` | `request::parse` accepts v1 and v2 (`Request.role: Option<String>`); `log::entry_line` writes the v1 or v2 line to match the request. |
| `daemon/src/anchor.rs` | Roles of the open stores (writer job `AnchorHeads` answers role with each head); per-check `replaced` computed from the merged report; `RoundState.replaced: BTreeMap<role, Replaced>` latched; the round skips replaced roles unless `accepted[role] == open store id`; an accepted role is sent at once and cleared on ack; `state_of` gains `replaced` below `mismatch`; health/JSON gain `replaced`, `not_open`, `not_open_total`. |
| `daemon/src/owner.rs` | `Purpose::AnchorAccept { role }`: refused before the check when not replaced; reason `Phrone: accept the replaced <role> store`; after a pass, `{"op":"accept"}` records the acceptance through a shared handle to the anchor thread and answers `{"ok": {...}}`. |
| `cli/src/anchor.rs`, `cli/src/main.rs` | `phrone anchor accept <role>` over the owner route (as `phrone forget`); `phrone anchor` prints replaced roles and not-open stores. |
| `docs/security/threat-model.md` | T2 text (R13). |

## Why the daemon stops anchoring a replaced role (R7)
The newest entry per role decides. If the daemon anchored the swapped-in store, its entry would become the newest for the role at the next round (at most 15 minutes) and the flag would be gone. Withholding keeps the old entry newest until the owner accepts.

## Acceptance path (R9, R10)
The owner route runs on its own thread; the anchor thread owns `RoundState`. They share `Arc<Mutex<Accepted>>` (role → store id) and the anchor thread's wake channel. Accept writes the pair and wakes the thread; the round sends that store's anchor regardless of head movement, and on ack removes the pair and the role's latch. Nothing is written to disk: an unacknowledged acceptance is lost on restart (R10, stated in T2).

## Order and atomicity
`replaced` is computed after a full check (all slices merged), so a role's newest entry is the last one in the log. A check that fails partway (log unreadable) changes no latch.

## Gate 6
No `unsafe`, no new dependency (`sha2` is already a dependency of core), no network in tests.

## Tests that prove it (test → requirement)
To be filled by the test author: `core/tests/d2d_roles.rs` (R1, R3, R5, R11 pure parts), `anchor/tests/d2d_request.rs` (R2), `daemon/tests/d2d_replaced.rs` (R4–R11 through the fake link and the fake presence check), `cli/tests/d2d_anchor.rs` (R9, R12 output).

## Clarifications after the test author's report (2026-12-29)
1. **Start order (R7).** At start the daemon checks the log (at least the newest entry per role) before it sends any anchor; a role found replaced is not sent. Otherwise a store swapped in while the daemon was stopped would be anchored at start and the swap hidden.
2. **Accepting an empty store (R9).** An empty store cannot be anchored. While an acceptance for exactly the open store id of a role is pending **and that store is empty**, that role is listed as `accepted_pending: [{role, store}]`, not under `replaced`, and does not raise the `replaced` state; its anchor is sent as soon as the store has a head, and on the ack the pending entry is removed. Still memory only (R10). A non-empty accepted store stays `replaced` until the helper acknowledges its anchor (R9; corrected 2026-12-29 after `d2d_r10_…` showed the first wording hid `replaced` for every pending acceptance).
3. **The path hashed for a project role (R1)** is the db path string exactly as the `projects.toml` entry holds it (`…/.phrone/phrone.db`), the only stable path the daemon has for it.
4. **`not_open` (R11):** `last_at` is the time of that store's newest entry (any version); `role` comes from its newest v2 entry, `null` when it has none. Merging slices keeps the later of each.
5. **R8:** the `replaced` list is shown whatever the state, also while `mismatch` outranks it.
6. **D2a tests follow the wire:** the D2a fake helper (`daemon/tests/d2a_support`) parses v2 as well, and D2a tests that compare request lines expect v2. These are not protected and no expectation is weakened: the request format changes by R2/R4.

## Independent review (2026-12-29): findings and what was done
- **H1 (high, design level): any process with the owner's uid can write role entries to the helper itself.** The helper accepts any connection from the owner's uid (D2a R3), so after a swap an attacker can send `anchor v2 <role> <new id> …`; the newest entry for the role then names the new id and `replaced` reads clear without the presence check. Not fixable in this design: the helper cannot tell the daemon from another process of the same user, and nothing the daemon can store is out of that user's reach (decision 074 §3). What stays true: the log is append-only, so the old store and the time of the change stay listed under "anchored stores that are not open" (unless H2's second trick is used). Stated in T2.
- **H2 (medium-high): a project path written another way gets a fresh role.** Fixed for spellings of the same path (`//`, `/./`, a trailing `/`): `project_role` normalises before hashing (regression test `d2d_h2_project_role_ignores_another_spelling_of_the_same_path`, failed first by not compiling). Not fixable: a path through a symlinked parent or another directory is another path, and the owner's uid writes `projects.toml`; registering the old db as a second project hides even the not-open trace. Stated in T2.
- **L1 (low): the latch keeps the first open store.** Not reachable: project stores are opened only at daemon start, so a role's open store does not change within a run (the latch lives one run). No change.
- **L2 (low): the presence check's reason names the role, not the store id.** Kept (R9's reason text); the owner sees the ids with `phrone anchor` before accepting, and the `ok` answer names the accepted id. Stated in T2.
- **L3 (low): an ack removes an acceptance recorded meanwhile.** Not reachable as harm: within a run any acceptance for a role names the same open store. No change.
- Net: D2d flags a swap made by anything that does not also forge helper entries or rewrite `projects.toml` with D2d in mind (an accident, a restore, an attacker unaware of the check); a targeted attacker with the owner's uid can still clear the flag, but not remove the swap from the append-only log.


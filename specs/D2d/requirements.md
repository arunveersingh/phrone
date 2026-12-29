# D2d — Requirements: anchor role tags (a store swapped in under a new id is flagged)

**Serves:** threat T2 (`docs/security/threat-model.md`); decisions 075 §2, 069, 074, 026; the owner route of R1a (decisions 065, 066, 068); specs/D2a design §8 (review H1).
**Tier:** 1 (the threat model names it).

## Background
D2a anchors `(store, seq, head)`. The store id is a plain meta row. An agent with the owner's uid can build a fresh store with a new id and rewritten history, put it in place of `global.db`, `turns.db` or a project db, and edit `projects.toml`: the old entries then name a store that is not open, are only counted (`other_stores`), and the state reads `ok`. Decision 075 §2: the line gains a role; the daemon flags `replaced`; `phrone anchor` lists anchored ids that are not open; clearing is an owner action.

## User-visible behaviour

**Roles and the wire (helper, core)**
- R1. A store's **role** is `global` for `<home>/global.db`, `turns` for `<home>/turns.db`, and `p-<16 hex>` for a registered project db: the first 8 bytes, lowercase hex, of SHA-256 over the project path exactly as `projects.toml` holds it (decision 075 §2: "a hash of the project path"). *Amended after review H2:* the daemon takes the role from that path with repeated `/`, `.` components and a trailing `/` removed (`project_role`), so another spelling of the same path keeps the role; `role_of_project` hashes exactly the string it is given.
- R2. The request grows a version: `anchor v2 <role> <store> <seq> <head-hex>\n`. The helper accepts v1 (unchanged) and v2; for v2 the role must be `global`, `turns` or `p-` plus exactly 16 lowercase hex characters, else the request is refused like any malformed request (D2a R2). The v2 log line is `<unix-seconds> <role> <store> <seq> <head-hex>\n`.
- R3. `core::anchor::parse_log` accepts both line forms: 4 fields (v1, no role) and 5 fields (v2). A 5-field line with a bad role is malformed (counted in `bad_lines`).
- R4. The daemon sends only v2 requests, each with the role of the store it anchors.

**Detection (daemon)**
- R5. For each open store with a role, the **newest** entry (last in log order) with that role is found. If it names a different store id than the open store's, that role is **replaced**. v1 entries (no role) never make a role replaced. A role with no entry is not replaced.
- R6. A replaced role is latched for the life of the daemon, as mismatches are (D2a L1): a later check does not unflag it, except by R9.
- R7. While a role is replaced, the daemon sends **no** anchor for that role's open store (otherwise the next anchor would name the new id and hide the swap). Other roles are anchored as before.
- R8. Health and `GET /v0/anchor` show `state: "replaced"` when a role is replaced and nothing outranks it, and a list `replaced: [{role, anchored_store, open_store, anchored_at}]` (RFC 3339). Order of states: `mismatch` > `replaced` > every D2a error state > `missing` > `ok`.

**Accepting a replacement (owner route)**
- R9. `phrone anchor accept <role>` opens the owner route with purpose `{"open": "anchor-accept", "role": <role>}`. A role that is not replaced is refused before any check (`{"open": false, "why": "not replaced: <role>"}`). Otherwise the presence check's reason is `Phrone: accept the replaced <role> store`. On a pass the daemon records the acceptance for exactly the open store id of that role, sends that store's anchor on its next round (at once, without waiting 15 minutes or a moved head), and clears the role's latch when the helper acknowledges. The answer is `{"open": true}` followed by `{"ok": {"role": <role>, "store": <open id>}}`; a refused check answers as R1a's do.
- R10. An acceptance that the helper has not acknowledged yet is kept in memory only. After a restart before the acknowledgement, the role reads replaced again and the owner accepts again. (Stated; no new storage.)

**Listing (CLI and API)**
- R11. `GET /v0/anchor` gains `not_open: [{store, role, last_at}]`: every distinct store id in the log that is not open, its role from its newest v2 entry (`null` if only v1 lines), and that entry's time. At most 50, newest first; `not_open_total` gives the count.
- R12. `phrone anchor` prints the replaced roles (with the `phrone anchor accept <role>` hint) and the not-open stores (store, role, last anchored).

**Records**
- R13. Threat model T2: the stated limit of decision 075 is replaced by what D2d leaves: v1 entries carry no role; a swap before a role's first v2 entry is not seen; the project role is a plain hash, so a local user who can read the log can confirm a guessed project path; an acceptance is lost on a restart before the helper acknowledges it.
- R14. Owner-run (`specs/D2d/owner-run.md`): reinstall the helper (it must accept v2); swap a test store under a new id and see `replaced`; accept with Touch ID; see `ok`.

## Out of scope
- Signing or keying the role (plain hash, as decision 075 states).
- Detecting a swap of `keys.db` or `projects.toml` themselves beyond what the role check gives.
- Migrating v1 lines: they stay as written (append-only).

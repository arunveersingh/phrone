# D1 — Requirements (phroned: single writer, socket API subset, project registry, global.db)

**Status of this file:** 2026-11-23. The owner accepted every recommendation of §6 (decision 052). Q1's macOS executable path: the small `phrone-sys` crate (owner, Y26). A reference "(Qn)" names the question that settled a requirement.

**Tier:** 1. The threat model names this item (T1, T3, T4, T8, T16, T17 are "verified by D1"), and it touches the store (`core/src/store.rs`). Every gate of the definition of done applies, with a separate test author and a mutation run.

**Serves:**
- decision 034 (one daemon per user, single writer, all clients over the local socket, decisions scoped by project, one review queue);
- decision 036 §1 and §6 (one SQLite file per project plus `global.db`, `projects.toml` registry, one chain per db);
- decision 010 and `spec/api-v0.md` §2 (HTTP/1.1 + JSON on a Unix socket, `/v0/`, problem+json), §3 (provenance bound to the caller), §4.9 (`health`);
- decision 051 §1 (owner-only operations never on the socket), §2 (no TCP listener), §3 (per-session cap, per-connection sequence numbers, duplicate turn ids refused, self-resolution), §4 (peer-credential identity: uid, pid, binary hash), §5 (registry records each store's id and head and reports a mismatch);
- decision 039 §2 (turn log encrypted under a key protected by the master key) and §5 (only the daemon holds fingerprint secrets; specs/C2d "Limits");
- decision 026 (hook identity by peer credentials plus binary hash; embedded mode is self-asserted);
- decision 040 §2 (a loss is never silent);
- decisions 005, 009 (nothing the socket writes is an owner approval);
- threat model T1 (peer-credential half), T3 (store half), T4, T8, T16, T17;
- invariant I1 (chain integrity) under daemon kill; scenario S13's attribution and per-session order against the real daemon (`tests/sim/daemon.rs` r10 tests);
- backlog note on D1: turn-log encryption (moved from C2), only the daemon computes keyed fingerprints (C2d review), release binaries built with `-p` alone (C2b review F5).

## 1. What D1 builds

`phroned`, one process per user and `$PHRONE_HOME`, that:
- holds the only write path to `global.db`, every registered project db and the turn log;
- listens on one Unix socket and serves a small subset of the API;
- knows who is calling (peer credentials and the caller's binary), and stamps that on every write;
- enforces the four T17 rules of decision 051 §3 on the turn path;
- checks each registered store against what the registry last recorded, and reports any mismatch.

It writes no decision, question, fact or link over the socket. Extraction (E1), review (R1), recall (K1) and the shim and spool (D2) come later and build on this.

## 2. The socket API subset (Q6)

| Operation | HTTP | D1 | Why |
|---|---|---|---|
| `health()` | `GET /v0/health` | **ships** | api-v0 §4.9; the only place D1 can report a registry mismatch, lost or capped turns, and refused writes (051 §5, 040 §2) |
| `turns.append(turn)` | `POST /v0/turns` | **ships** (new in api-v0, Q6) | the D2 shim's target (decision 033 §1, 034 §2); the only `human_observed` write v1 has before E1, and the write the T17 rules are about |
| Every operation api-v0 marks owner-only, plus accept / reject proposal, forget and settings (051 §1) | their api-v0 routes (§4 list in design) | **refused** with `owner-only` | 051 §1, T4 |
| Every other api-v0 operation | | **refused** with `not-in-subset` | not needed before E1 / R1 / K1; listed in §5 with the item that needs it |

Kept small on purpose: before the UI exists no owner-only operation can run through the daemon at all (051 Consequences), decision points (`decisions.open / resolve`) belong to the act/ask engine that decision 028 deferred, and recall is K1's.

## 3. Requirements

**R1, one daemon, one writer** (034 §1, 036 §1).
- WHEN `phroned` starts and another `phroned` already holds `$PHRONE_HOME/run/phroned.lock` THEN the second one exits non-zero with the error `already-running`, and writes nothing to any store.
- WHEN several connections send writes at the same time THEN every write to every store goes through one writer, in one order; no two writes interleave inside one store.
- WHEN the lock is held and a stale socket file is present THEN it is replaced; WHEN the lock is not held THEN the socket file is never removed.

**R2, files** (036 §1, api-v0 §2, specs/C2 `keys.db`).
- `$PHRONE_HOME` defaults to `~/.phrone`. D1 uses `global.db`, `keys.db` (C2's key ring, shared by every store), `turns.db` (Q3), `projects.toml` and `run/phrone.sock`.
- `run/` is created with mode 0700 and the socket with mode 0600. WHEN `run/` exists with any wider mode THEN the daemon refuses to start with `unsafe-permissions`.
- WHEN the socket path is longer than the platform allows THEN the daemon refuses to start with `socket-path-too-long`, naming the path.

**R3, start-up** (034, 036 §6, C2b R3, C3 R11b).
- The daemon loads the master key from the OS keystore (C2b). A wrong master is refused before any write (C2b R3).
- It opens `global.db` and every registered project db as a `Ledger` (chain verified first, C3 R11b) and checks each against the registry (R17).
- WHEN a store fails to open or verify THEN the daemon still starts, keeps that store closed, and reports it in `health` with the error; it never writes to it.

**R4, transport** (010, api-v0 §2).
- HTTP/1.1 with JSON bodies on the Unix socket; routes under `/v0/`; every response carries `Phrone-Api-Version: 0`.
- Errors are `application/problem+json` (RFC 9457) with a stable `type` per error named in this file.
- Bodies need `Content-Length`. Chunked bodies, a request head over 16 KiB or a body over 1 MiB are refused (`411`, `431`, `413`) before the body is read; every such refusal is counted in `health`.
- A connection that sends nothing for 5 s is closed. Keep-alive is supported, so one connection can carry several writes (R11).

**R5, no TCP** (051 §2, T8).
- `phroned` opens no TCP or UDP socket, listening or connecting. The UI does not use the socket (it will use Tauri IPC).

**R6, the subset** (Q6; api-v0 §4).
- WHEN a request names an operation of §2 marked "ships" THEN it is served.
- WHEN a request names any route that api-v0 or decision 051 §1 makes owner-only THEN it gets `403` type `owner-only`, from any caller, and nothing is written anywhere.
- WHEN a request names any other route THEN it gets `404` type `not-in-subset`, and nothing is written.

**R7, provenance bound to the socket** (051 §1, api-v0 §3, decisions 005, 009, T4).
- No socket request ever produces an event with provenance `human_explicit`, `backfill`, `engine` or `engine_auto_confirmed`, nor any event in `global.db` or a project db.
- A client cannot choose a turn's provenance or standing; the daemon sets them (R9, R13). A body that names `provenance`, `standing`, `actor`, `observer` or `caller` is refused with `core-owned-field`.

**R8, peer credentials** (051 §4, 026, T1; Q1).
- WHEN a connection is accepted THEN the daemon reads the peer's uid and pid from the socket, before it reads any request.
- WHEN the peer's uid differs from the daemon's uid THEN every request on that connection gets `403` type `wrong-user`, and nothing is written.
- WHEN the credentials cannot be read THEN the connection is closed after one `403` type `no-peer-credentials`, counted in `health`.

**R9, the caller's binary** (051 §4, 026, T1; Q2).
- The daemon finds the executable of the peer pid and computes its SHA-256.
- WHEN the hash equals the expected hash of the Phrone shim THEN the caller is `verified`; otherwise (other binary, unknown, unreadable) it is `unverified`.
- An `unverified` caller's turn is stored, never dropped (040), with standing `unverified`; it is counted and reported in `health`. It is never `human_observed`.

**R10, identity on every write** (051 §3, §4).
- Every stored turn records its caller: uid, pid, executable path, executable hash, `verified` or `unverified`, the connection id and the connection sequence number.

**R11, per-connection sequence numbers** (051 §3, T17).
- Every write carries the header `Phrone-Seq`. On one connection the first write carries 1 and each next write the previous value plus 1.
- WHEN a write is missing the header, or carries any other value THEN it gets `409` type `bad-sequence`, nothing is written, and the connection's expected value does not change.
- Reads (`health`) carry no sequence number.

**R12, duplicate turn ids** (051 §3, T17, api-v0 §2 Idempotency).
- Every turn carries a `turn_id` chosen by the shim.
- WHEN a turn id is already stored, on any connection and across daemon restarts THEN the write gets `409` type `duplicate-turn`, nothing is written, and the response names the stored turn's event id, so a retrying shim knows it is stored.

**R13, per-session cap** (051 §3, T17, 040; Q4).
- A session is `(host, session_id)`. Owner turns (`role: owner`, the `human_observed` writes) are counted per session, also across daemon restarts.
- WHEN a session already has 200 owner turns standing `human_observed` THEN each further owner turn is stored with standing `over_cap`, never dropped, counted per session and shown in `health`.
- Agent turns (`role: agent`) are not `human_observed` and are not counted.

**R14, self-resolution** (051 §3, T17; Q5).
- D1 ships no operation that opens or resolves a decision point (§2). D1 provides the caller record of R10 and a tested rule, `same_caller(opener, resolver)`, that the first item shipping `decisions.open / resolve` must apply: a point opened and resolved by the same caller is recorded as self-asserted, never as human.
- Until then T17's third rule has nothing to apply to; the threat model's "verified by D1" holds for the first two rules only. This is stated in the design results, and D1 does not mark T17's third rule as verified in the threat model.

**R15, turn log encrypted** (039 §2, T16; Q3).
- A turn's text is stored only encrypted, under the content key of its session (`turn:<host>:<session_id>`), held in `keys.db` wrapped by the master key (C2).
- WHEN a turn has been stored THEN its text does not appear in any file under `$PHRONE_HOME` (C2's `plaintext_in_files` check over `turns.db`, its journal and `keys.db`).
- Turn metadata (turn id, host, session id, project, role, standing, caller) is stored in clear.

**R16, only the daemon holds secrets** (039 §5, C2d "Limits").
- No socket operation accepts, returns or derives a content key, the master key, a fingerprint secret or a keyed fingerprint.
- WHEN a test seeds known secrets and drives every route THEN no response body or header contains any of them.

**R17, registry and store check** (051 §5, T3, 036 §1; Q7, Q8).
- `projects.toml` lists each registered store: path, store id, and the head the daemon last saw (event count and hash of the last event).
- At start and after each of its own writes, the daemon compares each store with its entry and classifies it:
  - `ok`: same id, and the recorded head is the event at that position in the store;
  - `ahead`: as `ok`, but the store has events after the recorded head that the registry did not record;
  - `history-differs`: the store has no event at the recorded position, or a different one there (truncated or rewritten);
  - `id-differs`: the store's id is not the recorded one (swapped);
  - `missing`: no file at the path.
- Anything but `ok` is reported in `health` and in the daemon log, with the path and both values. Nothing is blocked (051 §5).
- WHEN a store is not `ok` THEN the daemon never moves the recorded head or id to match it on its own; accepting the new state is an owner action (owner-only, so not on the socket; Q7).
- Registering a project is a library call in D1, not a socket operation (Q8).

**R18, store id** (051 §5; Q7).
- `Store::store_id()` returns an id created once, when the store file is created, and the same id after every reopen. Two stores created separately never share an id.
- A store written before D1 gets its id at its first open by D1's code; `schema_version` stays 1.

**R19, health** (api-v0 §4.9, 040 §2, 051 §5).
- `GET /v0/health` returns: daemon version and start time; each store with path, id, event count, open or closed (with error) and its R17 class; turn counts by standing (`human_observed`, `unverified`, `over_cap`) and the sessions at or over the cap; refused requests counted by error type; lost turns (always 0 in D1, which stores every turn it accepts; the field exists for D2).
- It reveals no turn text and no secret (R16).

**R20, release build without test helpers** (backlog note, C2b review F5, C2b R4).
- `cargo build --release -p phroned` builds a binary without `phrone-core`'s `testing` feature. A CI check fails if `keys::testing` is reachable from that build.

**R21, against the simulator** (034 §4, I1; `tests/sim/daemon.rs`).
- `r10_s13_three_hosts_busy_against_phroned` passes against a real `phroned`: three hosts send turns at once; every stored turn has the right host and session, and per-session order is kept.
- `r10_chain_verifies_under_kill_chaos_against_phroned` passes: after kill (SIGKILL) and restart schedules, every store's chain verifies (I1), no half-written turn exists, and every turn the daemon acknowledged is stored. Turns sent while it is down fail at the client (the spool is D2's).
- `r10_s12_daemon_down_whole_session_against_phroned` needs the spool: its pending reason changes from `D1 phroned` to `D2 spool`. It is not weakened.

**R22, budget** (037, harness §4: ≤ 50 ms per turn hook).
- The time from connect to response for `POST /v0/turns`, measured over 1,000 turns from one client on the test machine, has p99 ≤ 50 ms. The measured p50 and p99 are written into the design results. (This is an upper bound from the whole-hook budget; D2 must fit the shim's own start-up inside the same 50 ms.)

## 4. Gate 6 notes
- **`unsafe`:** only in the new crate `phrone-sys` (decision 052: `proc_pidpath` on macOS, behind a safe function, each block with a `// SAFETY:` comment). Every other crate keeps `unsafe_code = "forbid"`.
- **New dependencies:** `nix` 0.29 (MIT) for `phroned`, and `libc` (already in the lock) for `phrone-sys` (decision 052).
- **Network in tests:** none. Tests use Unix sockets inside a temporary directory; no TCP, no external host.

## 5. Out of scope (with where it goes)
- **D2:** the shim `phrone turn`, the spool and its replay, spooled turns entering as unverified (051 §6), the hook-settings check and the shim's install (051 §5 second half), the transcript cross-check of `human_observed` (026).
- **Anchoring** of the head hash (T2): its own item after D2 (051 §4).
- **Decision points** (`decisions.open / resolve / outcome`, `decide`, `predict`) and binding the self-resolution rule (R14): with the act/ask engine (deferred by 028), or earlier if the owner moves it (Q5).
- **Recall** over the socket and the MCP server: K1 and the MCP item.
- **Owner-only operations** themselves (accept, reject, forget, settings, registration, accepting a store mismatch): the UI over Tauri IPC behind an OS check (051 §1).
- **`events.list`, `events.stream` (SSE), `verify`, `jobs`, `tokens`, embedder roles, `Idempotency-Key` on other writes:** with the first client that needs them (R1 for the stream, the verifier CLI for `verify`).
- **Loopback TCP** (opt-in, with Host/Origin check and per-request token, 051 §2): its own item, when an embedder needs it.
- **Windows named pipe:** follow-up D1w (Q9).
- **Passphrase mode at daemon start** (039 §3): follow-up D1p; D1 supports the keystore master only. The core already has passphrase mode (C2b).
- **Forget reaching the turn log** (a forgotten decision's source turns): flagged for C2c / E1; D1's per-session keys make it possible, D1 does not build it.

## 6. Questions for the owner (answered: decision 052)

The owner accepted every recommendation below on 2026-11-23. Q1's macOS executable path comes from a small `phrone-sys` crate, not `libproc` (Y26, decision 052).

**Q1. How the daemon reads peer credentials (and, on macOS, the peer's executable path).** `UnixStream::peer_cred` is unstable in std (Rust 1.97 here). No direct dependency of the workspace offers it. Found in `Cargo.lock`, transitively only: `rustix` 1.1.6 (via `tempfile`, a dev-dependency, `fs` feature only; its `socket_peercred` exists on Linux only and gives no pid on macOS), `nix` 0.29 (via `keyring` → `secret-service` → `zbus`, on Linux and BSD targets only, so it is not compiled on macOS today; it has `getpeereid`, `sockopt::LocalPeerCred` and `LocalPeerPid` on macOS and `PeerCredentials` with pid on Linux), and `libc`. The executable of a pid: on Linux `/proc/<pid>/exe` is readable with std alone; on macOS it needs `proc_pidpath`, which neither `nix` nor `rustix` wraps (only `libc`, unsafe).
- **A.** Add `nix` 0.29 as a direct dependency of `phroned` (features `socket`, `user`) for uid and pid on both platforms, and the `libproc` crate for `proc_pidpath` on macOS. No `unsafe` in our code; two new direct dependencies, licences to be checked against `deny.toml` (nix is MIT; libproc is not in the lock yet, so not checked).
- **B.** A tiny workspace crate `phrone-sys`, the only crate allowed `unsafe`, calling `libc` (already in the lock) for `getsockopt` (`LOCAL_PEERCRED`/`LOCAL_PEERPID`, `SO_PEERCRED`) and `proc_pidpath`, about 60 lines. No new third-party crate, but `unsafe` code that gate 6 needs a note for and the workspace lint forbids today.
- **C.** Defer: D1 ships the socket with uid protection by file mode only (0700 directory), and every caller `unverified`; peer credentials and binary hash move to a follow-up D1c. T1's peer-credential half stays planned.
- **Recommendation: A.** It keeps `forbid(unsafe_code)` true for every crate we write, uses a widely used crate already resolved in the lock (for Linux; on macOS it would be compiled for the first time), and builds what 051 §4 asks for in D1. Not used: running `ps -o comm= -p <pid>` on macOS; it needs no crate, but I believe it reports `argv[0]`, which the caller chooses (login shells show as `-zsh`), so it would not identify the binary. I could not check this here: `ps` is blocked in this sandbox.

**Q2. What "the caller's binary hash" hashes, when, against what, and what a mismatch does.**
- What: the SHA-256 of the file the peer pid is executing (Linux: `/proc/<pid>/exe` opened directly; macOS: the path from `proc_pidpath`). Same for all options.
- Expected value:
  - **A.** The hash of the `phrone` shim binary that sits in the same directory as the running `phroned` executable, computed at daemon start.
  - **B.** A list of trusted hashes in `$PHRONE_HOME/trusted-binaries`, changed only by an owner action (UI later; in D1 by hand).
  - **C.** Trust on first use: the first binary that sends turns is recorded; any other later is a mismatch.
- When: once per connection, cached by (device, inode, size, mtime, ctime) so a 5–10 MB binary is not re-read for every hook call; any change to those values re-hashes.
- On mismatch: stored as `unverified`, counted and reported, never dropped (follows 051 §5 "detect and warn, nothing blocked", and 040). The alternative is to refuse the write, which loses turns.
- **Recommendation: A, cached per connection, mismatch → `unverified`.** It needs no file the agent can append a hash to, and D2 installs the shim next to the daemon anyway. Its limit, stated in the design: an agent that can write the install directory can replace both binaries; and in every option the agent can run the genuine shim with its own input, so the hash proves which program connected, not that a human typed the words. That is why D2's transcript cross-check and the cap exist.

**Q3. Where the turn log lives and what its key is.** Decision 036 §1 puts the turn log in `global.db`; decision 039 §2 says "encrypted under a key derived from the master key". The master-key interface (`MasterKey`) only wraps and unwraps; it never hands out key bytes to derive from.
- **A.** Its own store `turns.db`: a C1/C2 `Store` (own hash chain, events of kind `turn.captured`, text as encrypted content under a per-session key in `keys.db`, wrapped by the master). Reuses the tested store, encryption and forget code; turns get a verifiable chain. Departs from 036 §1's file layout, and adds an event kind outside decision 043's table (a turn is not a lifecycle object).
- **B.** A `turns` table inside `global.db`, written by a new core module that encrypts with a per-session key from `keys.db`. Keeps 036 literal; no chain over turns; new encryption call sites in tier-1 code.
- **C.** As A or B, but the key is derived: HMAC-SHA-256(master, "phrone turn-log v1"), with a new `derive` method on `MasterKey`. Matches 039's word "derived" literally; one key for every turn, so no forget per session.
- **Recommendation: A.** The least new tier-1 code, and a chain over turns gives D2's cross-check and the later anchoring something to rest on. I read "derived from the master key" as "protected by the master key", as C2 does for content keys; if the owner meant a literal derivation, C.

**Q4. The per-session cap: its value, what "become proposals" means for a turn, and session-id churn.** Decision 051 §3 leaves the value to this design.
- Value: Exp 2 and Exp 2b had 24 and 23 owner messages per session. **A.** 200 owner turns per session (about 8× a measured session). **B.** 100. **C.** A rate instead: 30 owner turns per 10 minutes per session.
- "Become proposals": a turn is not a decision, so I read it as: over the cap the turn is stored with standing `over_cap`, and anything E1 later extracts from it can only enter as a proposal marked "from a capped session", never citing it as `human_observed`. In v1 every decision already needs the owner's confirmation (009, I5), so the cap protects the review queue and the origin labels rather than the evidence set.
- Churn: a session id is chosen by the caller, so an agent can start new sessions to stay under any per-session cap. Option: an extra cap per caller binary per hour (for example 600 owner turns), same handling.
- **Recommendation: A (200), the reading above, and no extra cap in D1** (add it if the owner wants it now; the counters make it a few lines). 200 is far above a real session, so a real owner never hits it, and still bounds a flood.

**Q5. Self-resolution has nothing to bind to in D1, and "same caller" is unclear.** v1 has no decision points (decision 028 deferred the act/ask engine; C3 has no `decision_point.*` kinds), so no D1 operation opens and resolves anything. Also, in api-v0 §6 the normal Claude Code flow opens a point on PermissionRequest and resolves it on PostToolUse, both through the same shim binary; if "same caller" means "same binary", every normal point would be self-asserted. And the record format has no `self_asserted` value yet (decision 026 uses the word; the provenance list in the record spec §3 does not have it).
- **A.** D1 records the caller (R10) and ships the rule `same_caller` as a tested function with "same caller" meaning *same connection or same pid*; the item that ships `decisions.open / resolve` binds it and adds the record-format change. T17's third rule is not verified by D1.
- **B.** As A, with "same caller" meaning *same verified binary within one session*, accepting that normal hook-resolved points become self-asserted until the transcript cross-check (D2) upgrades them.
- **C.** Move `decisions.open / resolve` into D1, with new event kinds and the rule bound now. Needs a new decision (028 scope, 043 vocabulary) and makes D1 much larger.
- **Recommendation: A.** It is the smallest change that keeps the rule ready, and it does not degrade normal points. The record-format question (a provenance value `self_asserted`, or a header flag) goes with the item that binds the rule.

**Q6. The subset, and adding `turns.append` to the API.** api-v0 §4 has no turn operation, although decision 033 §1 and 034 §2 send turns to the daemon.
- **A.** Ship `health` and `turns.append` only; add `turns.append` to `spec/api-v0.md` as §4.10 in this item (its fields in the design §4). Every owner-only route answers `owner-only`; every other route `not-in-subset`.
- **B.** As A, plus `verify` (read-only) and `events.list` (read-only), so the CLI and tests can check stores over the socket.
- **C.** As A, but turns go through `events.emit` with a `turn.captured` kind. Against decision 011 (raw events only for the importer role).
- **Recommendation: A.** Nothing in D1 or D2 needs B's reads over the socket (tests read the files after stopping the daemon), and every route left out is one less thing the agent can call.

**Q7. The store id, the registry format, and accepting a mismatch.**
- Store id: **A.** a random UUID kept in the store's `meta` table (`Store::store_id()`); **B.** the hash of the store's first event (no store change, but an empty store has no id).
- Registry format: 036 names `projects.toml`; there is no TOML crate among the direct dependencies (`toml_edit` is in the lock only through `proc-macro-crate`, a build-time dependency of macro crates). **A.** a strict, hand-written subset (one `[[store]]` table per entry, four string or integer keys, anything else refused), written atomically (temp file and rename); **B.** add the `toml` crate; **C.** keep the registry in a `global.db` table and drop `projects.toml`.
- Accepting a mismatch: the daemon never moves the recorded id or head on its own (R17). Accepting is owner-only, so before the UI exists it is a library call used by tests, and the warning stays until then.
- **Recommendation: id A, format A, acceptance as written.** Every store can be registered at once, even empty; no new dependency; 036's file name kept. Limit, stated in the design: the agent can edit `projects.toml` and the store together, so this check catches a careless swap, not a careful one, until anchoring exists (T2).

**Q8. Is registering a project an owner-only operation?** The sources do not say. Turns carry a project path from the caller.
- **A.** Yes (it is a setting, 051 §1): no socket operation registers; D1 has a library call for tests; a turn naming an unregistered project is stored (turns live in the turn log, not the project db) and counted in `health`.
- **B.** No: the first turn naming a project directory creates `<project>/.phrone/phrone.db` and registers it.
- **Recommendation: A.** B would let the agent make the daemon create files in any directory it names. D1 writes nothing into project dbs over the socket anyway.

**Q9. Windows.** api-v0 §2 names a named pipe on Windows, and the owner said Phrone must not assume macOS. std has Unix sockets but no named-pipe server; peer identity on a named pipe (`GetNamedPipeClientProcessId`) needs `windows-sys` (in the lock) and `unsafe`, or another crate.
- **A.** D1 is macOS and Linux; follow-up D1w does Windows with its own spec. **B.** D1 includes Windows.
- **Recommendation: A.** The owner works on macOS; D1w can choose its mechanism with its own gate-6 note.

**Q10. Where the daemon code lives.** CLAUDE.md says `core/` is the Rust daemon, but `core/` is the `phrone-core` library today, and the backlog note asks for release binaries built with `-p` alone.
- **A.** A new workspace member `daemon/`, package `phroned` (library plus binary); `phrone-core` gains only `store_id`, `registry` and the turn-log helpers. **B.** A binary target inside `phrone-core`.
- **Recommendation: A.** `cargo build --release -p phroned` then cannot pull in the harness's `testing` feature, and the socket code stays out of the core library that embedders link.

**Q11. Tests that bind a socket cannot run in the sandboxed build loop.** Checked on 2026-11-23 in this session: `UnixListener::bind` fails with `Operation not permitted` in `$TMPDIR` and in the worktree; `UnixStream::pair()` works. Every rule of §3 can be tested over a socket pair, but R1 (stale socket), R2 (modes), R21 (real binary under the simulator) and R22 (budget) need a bound socket.
- **A.** The owner allows Unix-socket binding for this project in the sandbox settings (the exact setting is the owner's to choose; I have not verified which key covers Unix sockets as opposed to TCP ports).
- **B.** Those tests are `#[ignore = "owner-run: needs socket bind"]` and the owner runs them before merge, as with the C2b keystore test.
- **C.** Both: B now, A when convenient.
- **Recommendation: C.** D1 can be built and gated in the loop at once, and nothing is claimed as passing until it has run.

# D2 — Requirements (`phrone turn` shim, spool, replay)

**Status of this file:** 2026-11-24. Scope set by decision 053 (owner, at this spec step).

**Tier:** 1. The shim and spool are named by the threat model (T3, T14) and feed the turn log, a chained store.

**Serves:**
- scenarios **S12** (daemon down for a whole session: every hook ≤ 50 ms, every turn spooled, replayed, none lost) and **S13** (three hosts busy at once: chain valid, right host and session), both protected; this item makes them active, which changes only their `Status:` line and needs the owner's unlock;
- decision 033 §1 (`phrone turn --in` / `--out`, verbatim text), §2 (Phrone's own turn log); decision 034 §3 (hooks never block or fail a session; spool when the daemon is down, picked up at start; hard timeout), §4 (every turn carries host, session, project);
- decision 040 (a turn is lost only when the disk cannot store it or its spool entry is damaged; every loss counted and shown; atomic spool writes; damaged entries set aside, never deleted; full disk: one warning line, exit within budget);
- decision 051 §6 and threat **T14** (a spooled turn enters unverified); decision 052 Q2 (the expected shim is `phrone` next to `phroned`) and Q11 (bind tests are owner-run);
- decision 053 (scope: generic shim, plain spool 0600 in a 0700 folder, no reuse; host checks and the transcript cross-check are D3's);
- decision 037 (Health: hook p99 ≤ 50 ms; `harness/src/bench.rs` budget `hook`);
- harness spec §4 (L3 simulator: zero silent losses, hook p99 ≤ 50 ms while the daemon is down) and the pending tests in `tests/sim/daemon.rs` (`r10_s12_*`, `r10_hook_p99_under_50ms_while_daemon_down`, `r10_real_spool_replays_in_order_exactly_once`, `r11_fill_disk_expected_outcome`, `r11_corrupt_spool_expected_outcome`; owner Y6 was answered by decision 040);
- api-v0 §4.10 (`POST /v0/turns`, `Phrone-Seq`, `duplicate-turn`, retry on a new connection) and specs/D1 R12, R19 (`lost_turns` "exists for D2").

## 1. Words used here
- **Home:** `$PHRONE_HOME`, found as `phroned` finds it: `--home`, then `$PHRONE_HOME`, then `$HOME/.phrone`.
- **Spool:** the folder `<home>/spool/`. An **entry** is one file in it holding one turn. **Set aside:** moved to `<home>/spool/damaged/`. A **loss mark** is a file in `<home>/spool/lost/`.
- **Stored:** the daemon answered `201`, or `409 duplicate-turn` (the turn id is already in `turns.db`).
- **Lost:** neither stored nor spooled; allowed only in the cases of R7 (decision 040 §1).

## 2. The shim

**R1, the command.** `phrone turn (--in | --out) --host <h> --session <s> --project <p> [--home <dir>]` reads the turn's text from stdin to its end. `--in` is the owner's words (role `owner`), `--out` the agent's reply (role `agent`). The text is sent verbatim, never trimmed or changed.

**R2, never fails the session** (034 §3). Whatever happens, the shim exits with status 0 and writes nothing to stdout (a host may hand stdout to the agent). When a turn is lost, or the command line is wrong, it writes exactly one line to stderr starting `phrone:` that names the reason. When the turn is stored or spooled it writes nothing.

**R3, a new id and time per turn.** Each run makes a fresh `turn_id` (128 random bits, lowercase hex) and an `occurred_at` (UTC, RFC 3339 with milliseconds) at the moment it starts. A retry or a spooled copy keeps the same id and time.

**R4, checks before sending.** The shim checks locally what the daemon would refuse (api-v0 §4.10): host, session non-empty; host without `:`; text valid UTF-8; the JSON body at most 1 MiB (`MAX_BODY` of D1). A turn that fails a check is lost (R7), not spooled: the daemon would refuse it on replay too.

**R5, delivery.** The shim connects to `<home>/run/phrone.sock`, sends one `POST /v0/turns` with `Phrone-Seq: 1`, and waits for the answer, all within a deadline of 35 ms (design §2).
- `201` or `409 duplicate-turn`: the turn is stored; done.
- Any other `4xx`: the daemon refused a turn that passed R4; the turn is lost (R7), with the daemon's problem `type` in the stderr line.
- Connection refused or absent socket, a `5xx`, a broken or unreadable answer, or the deadline passing: the shim spools the turn (R6). It does not retry over the socket: the daemon stores a spooled copy exactly once by `turn_id` (R10), so a turn whose answer was lost is never stored twice.

**R6, spooling** (040 §3, 053 §2).
- The spool folder is created with mode 0700 if absent. If it exists and is not a directory owned by this user with mode 0700, the shim does not write into it: the turn is lost (R7, reason `unsafe-spool`).
- The entry is written to a temporary file in the spool folder (name starting `.tmp-`), flushed with `fsync` (design §6), then renamed to its final name `<nanoseconds since 1970, 20 digits>-<turn_id>.json`. Mode 0600. A reader never sees a part-written entry under a final name.
- The entry holds the turn body of api-v0 §4.10 (`turn_id`, `host`, `session_id`, `project`, `role`, `text`, `occurred_at`) plus `"v": 1` and `spooled_at`.

**R7, a lost turn is never silent** (040 §1, §2, §5). A turn is lost only when: stdin has not reached its end within 1 s of start (`stdin-timeout`, decision 054 §2); a check of R4 fails; the daemon refused it (R5); the spool folder is unsafe; or the spool write fails (full or failing disk). Then the shim writes its one stderr line (R2) and tries once to leave a loss mark: a file named `<nanoseconds, 20 digits>-<turn_id>` in `<home>/spool/lost/` (folder 0700, created if absent), whose content is a small JSON object with the reason, host, session, project, role and `occurred_at` (never the text). If even the mark cannot be written (a full disk), the stderr line is the only report; this is stated in the health docs, not hidden.

**R8, time budget** (S12, 037). With the daemon down, the shim process, from spawn to exit, takes at most 50 ms at p99 over 200 runs of the `phrone` binary cargo builds for tests (a debug build; a release build is faster), checked against the `hook` budget in `harness/src/bench.rs` (not changed). With the daemon up the same budget holds (owner-run: needs a bound socket).

## 3. Replay in the daemon

**R9, when.** `phroned` replays the spool once while it starts (in `start_unbound`, after the stores are open and before any connection is served, so both `start` and tests use it), and then every 5 s while it runs. A spool folder that is not a directory of this user with mode 0700 is not read; the daemon reports `unsafe-spool` in health and starts anyway.

**R10, each entry, in name order** (so a session's turns are replayed in the order they were spooled).
- A valid entry is appended as a turn through the writer, with the standing of an **unverified** caller (owner turn → `unverified`, agent turn → `agent`; never `human_observed`, 051 §6, T14) and the caller record `{"via": "spool", "entry": <file name>}`.
- `Stored` or `Duplicate` → the entry is deleted. Exactly once: a turn already stored live (its answer lost) is not stored again.
- The store is closed → the entry stays for the next scan; nothing is lost or counted.

**R11, damaged entries are set aside, never deleted** (040 §4, T14). An entry is damaged when it is not a regular file, is over 2 MiB, is not JSON, lacks a field, has a field of the wrong type, has an unknown field or `"v"` other than 1, or fails a check of R4. It is moved unchanged to `spool/damaged/` and counted. A `.tmp-` file is a crashed write (040 §3): at start, those older than 2 s are set aside; while running, those older than 60 s (a shim may be writing one; decision 054 §1).

**R12, health shows every loss** (040 §2). `GET /v0/health` (and `Running::health`) reports:
- `lost_turns`: the number of files in `spool/damaged/` plus `spool/lost/`, with a count per reason (`damaged`, `incomplete` for a set-aside `.tmp-`, and each loss-mark reason) and the time of the newest ("capture failed at …");
- `spool`: entries waiting, entries replayed since start, and `unsafe-spool` when R9 refused the folder.
The daemon never deletes a file in `damaged/` or `lost/`; clearing them is the owner's (a later item).

## 4. Scenarios and simulator

**R13, S12 active.** The scenario runner's steps for S12 (in `harness/src/steps.rs`, not protected) use the shim's own code (the library behind `phrone turn`, in process) and the real daemon (`start_unbound`, no bound socket, so it runs in CI): with no daemon, a whole session's turns from three hosts are captured; each capture returns within 50 ms and leaves one entry; then the daemon starts, every turn is stored once with the right host, session, project, role and text, `unverified` or `agent`, the chain verifies (I1), and the spool is empty. The process-level budget is R8. Its `Status:` line changes from `pending(D2 turn shim and spool)` to active (owner's unlock).

**R14, S13 active.** The steps for S13 send turns from three hosts at once, from three threads, through the shim's delivery code over socket pairs served by one in-process daemon (`serve_stream`, no bound socket, so it runs in CI); the chain verifies and every turn has the right host and session. The owner-run `r10_s13_three_hosts_busy_against_phroned` (bound socket) stays as it is. Its `Status:` line changes as for S12 (owner's unlock).

**R15, the pending simulator tests are built, not weakened.** `r10_s12_daemon_down_whole_session_against_phroned`, `r10_hook_p99_under_50ms_while_daemon_down`, `r10_real_spool_replays_in_order_exactly_once`, `r11_fill_disk_expected_outcome` (a spool write that fails is a loss mark or a stderr line, never silent) and `r11_corrupt_spool_expected_outcome` (a damaged entry is set aside and counted) get real bodies; each keeps its name.

## 5. Out of scope
- Host mapping files, the hook-settings check, the transcript cross-check that upgrades a spooled turn, installing hooks into a host's settings, `owner_only` detection: D3 (decision 053 §1).
- Encrypting the spool (053 §2). Clearing `damaged/` and `lost/` (owner tools, later). Windows (D1w).
- Reading host-internal storage of any kind (033 §3).

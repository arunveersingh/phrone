# D2a — Design

Status: **ready.** The owner answered Y47 on 2026-12-23 (A, A, A): decision 074. No `anchor.published` events from the local helper; one read-only route `GET /v0/anchor`; replaced user-owned binaries are a stated limit in threat-model T2.

## 0. Settled questions (decision 074)

- **Q1 A: no chain events.** The root-owned log is the record. An event would move each store's head on every anchor and so trigger the next anchor forever. §6.9 `anchor.published` stays for a remote anchor later.
- **Q2 A: `GET /v0/anchor`**, read-only, on the ordinary socket (§1.4). `POST /v0/verify` stays unbuilt.
- **Q3 A: a stated limit in T2** (§4): replaced binaries can report "ok"; an independent check still detects a rewrite; the helper never parses a store as root.

**Why checking anchored heads is enough (with I1).** `Store::hash_at` hashes the stored bytes, not the cached hash column. Every store's chain is already verified from the bytes when it opens (`ledger.rs`, `turnlog.rs`, I1). So a rewrite that does not recompute the chain fails at the next open; a rewrite that recomputes it changes the hash at every later seq, so the first anchored entry at or after the rewrite mismatches.

## 1. Modules and interfaces

### 1.1 New crate `anchor/` (package `phrone-anchor`, binary `phrone-anchord`)
Minimal privileged code. Dependencies, none new to the lock:
- `nix` 0.29: `socket` for the peer uid, `user` for geteuid and chown. It is already used by `phroned` (decision 052).
- `phrone-sys`: for `set_system_append_only`.

No serde and no phrone-core. The wire format and the log format are plain text, parsed by hand.

- `anchor::request::parse(line: &[u8]) -> Result<Request, Refusal>`. Strict, R2. `Request { store: String, seq: u64, head: [u8; 32] }`.
- `anchor::log::entry_line(now_unix: u64, r: &Request) -> String`. Formats R1.
- `anchor::log::open_append(path) -> io::Result<File>`. `O_APPEND | O_CREAT`, mode 0644. `ensure_flag(path)` calls `phrone_sys::set_system_append_only` (R5).
- `anchor::serve::handle(conn: impl Read + Write, peer_uid: u32, owner_uid: u32, log: &mut impl Write, now: impl Fn() -> u64)`. One request, R1–R4. It takes a generic stream so that tests run on `UnixStream::pair()`. The sandbox refuses bind.
- `anchor::plist::render(owner_uid) -> String`. R7.
- `main`:
  1. Parse args.
  2. For `--print-plist`, print and exit.
  3. Check euid 0 (R6).
  4. Ensure the log directory, the log and its flag (R5).
  5. Clear a stale socket, bind, chown and chmod it (R8).
  6. Accept loop: one thread per connection, with a cap of 8 concurrent connections. Each connection has a 2-second read timeout.

### 1.2 `phrone-sys` (the only `unsafe` crate)
- `pub fn set_system_append_only(path: &Path) -> io::Result<()>`.
  - On macOS: `libc::chflags(path, st_flags | SF_APPEND)` after a `stat`. It gets a `// SAFETY:` comment.
  - On other platforms: `Unsupported`.
- `pub fn has_system_append_only(path) -> io::Result<bool>`. Used for the check and for owner-run tests.

### 1.3 `phrone-core::anchor` (pure; no I/O beyond the store)
- `parse_log(text: &str) -> (Vec<Entry>, bad_lines: u64)`. `Entry { time: u64, store: String, seq: u64, head: [u8; 32] }`.
- `check(entries, stores: &[(&str, &Store)]) -> Report`.
  - `Report { checked, good, mismatches: Vec<Mismatch>, missing: Vec<Mismatch>, other_stores, last_anchor_time }`.
  - `Mismatch { store, seq, time }` (R13, R14).
- `fingerprint(hash: &[u8; 32]) -> String`. R16: `xxxx-xxxx-xxxx-xxxx`.
- `request_line(store_id, seq, head) -> String`. This is the same format `anchor::request::parse` accepts. A cross-crate test pins the two together: core's line must parse in the helper.

### 1.4 `phroned`
- `daemon/src/anchor.rs`:
  - `trait AnchorLink { fn send(&self, line: &str) -> Result<(), LinkError> }`. Implementations:
    - `SocketLink(path)`: connect with a 2-second timeout, write, read one line.
    - Test fakes over `UnixStream::pair()`.
  - `LinkError` variants: `Missing`, `Refused(String)`, `Timeout`, `Io(String)`.
- `Config` gains one field, `anchor: Option<AnchorConfig>`:
  - `None` means anchoring is off: nothing is sent, nothing is read, and health shows `anchor.state = off`. **Every test and embedded use passes `None` unless the test is about anchoring.** Reason: the real log is append-only and never cleaned, so a test daemon must never reach the owner's real helper or log once it is installed.
  - `phroned`'s `main` always passes `Some(AnchorConfig::system())` on macOS: socket `/var/run/phrone-anchor.sock`, log `/Library/Application Support/Phrone/anchors/anchors.log`, interval 15 minutes. On other platforms `main` passes `None` and health shows `unsupported` (R18): the state is `unsupported` whenever the build is not macOS, whatever the config.
  - `pub struct AnchorConfig { pub link: Box<dyn AnchorLink>, pub log: PathBuf, pub interval: Duration }`. `AnchorConfig::system()` builds a `SocketLink` to the system socket. Tests build one with a fake link, a temp log file and an interval of milliseconds.
  - Every existing `Config { .. }` literal gains `anchor: None` (mechanical; no assertion changes).
- **Anchor thread.** It holds no store. On start, and on each interval, it sends `Job::AnchorHeads { reply }` to the writer. The writer answers `Vec<(store_id, seq, head)>` from `last_seq` and `hash_at`, one store at a time (R15).
  - The thread compares each store's `(seq, head)` with its last acknowledged one and sends only changed heads (R11).
  - It then reads the log file, parses it on the anchor thread, and sends the entries to the writer in slices of at most 500 per `Job::AnchorCheck { entries, reply }` (as V1b slices reads, decision 070), so a waiting turn is served between slices. The writer runs `check` for the slice against its open stores, one `hash_at` per entry; the thread merges the slice reports.
  - The result goes into `Health.anchor`.
- `Health.anchor: AnchorHealth { state, last_ack_at, report summary, first three problems }`. This is in `GET /v0/health` and in `GET /v0/anchor`. States: `off`, `unsupported`, `missing`, `error <reason>`, `mismatch`, `ok`. Before the first round finishes the state is `missing`. Existing tests that pin the exact health key set gain the `anchor` key (an added expectation, nothing removed).
- `GET /v0/anchor` (decision 074 §2): `{ anchor: <AnchorHealth>, stores: [{ store, seq, fingerprint }] }`, stores from the writer (empty stores listed with seq 0 and fingerprint `null`). With `?store=<id>&seq=<n>`: `{ store, seq, fingerprint }`, or `{ store, seq, fingerprint: null, result: "no-event" }`; an unknown store is 404. Verified `phrone` peers only, like the other routes.

### 1.5 `phrone` CLI
- `phrone anchor`: R16. `phrone anchor verify <store> <seq> <fp>`: R17. Both go through `GET /v0/anchor` (Q2 A).

### 1.6 `scripts/anchor-helper.sh`
- `install | uninstall`, owner-run with `sudo` (R9).
- It refuses to run unless it is root. It uses `phrone-anchord --print-plist --owner-uid "$SUDO_UID"`.
- `install` is idempotent: it boots out an older copy first.

## 2. Data
- **Anchor log:** `/Library/Application Support/Phrone/anchors/anchors.log`, one line per entry: `<unix-seconds> <store> <seq> <head-hex>\n`. It is never rewritten. Growth is about 110 bytes per entry. With three stores moving all day, that is about 10 MB a year at worst.
- **No store changes.** No event is written (Q1 A). No table is added.
- **Health and API:** the new `anchor` object (§1.4).

## 3. Failure modes and how they are handled

| Failure | Handling |
|---|---|
| Helper not installed, or not running | `missing`, retried every interval. Turns are unaffected. |
| Helper slow or hung | 2-second timeout, `error timeout`, retried. |
| Helper replies `error …` | `error <reason>`, shown in health and the CLI. |
| Agent sends bogus requests to the helper | The agent runs as the owner's uid, so the helper appends them. The next check flags them as mismatches. This raises a loud false alarm, never a silent pass. Stated in the threat model. |
| Agent stops the daemon or blocks anchoring | The unanchored tail grows. `last_ack_at` shows how old the anchor is. A rewrite of the unanchored tail is not detectable, which is inherent. |
| Chain rewritten after an anchor | The old entry's head ≠ `hash_at(seq)`. The result is `mismatch` on every check, from then on. |
| Chain truncated below an anchored seq | `missing event` counts as `mismatch`. |
| Log line malformed | `bad_lines`, `error`. Only root writes the log. |
| Log unreadable (not installed yet) | `missing`. Nothing to check. |
| Non-macOS | `unsupported`. |
| Helper restarted with the log flag cleared by root | The helper sets it again on start (R5). Root is out of scope (threat model §2, line "does not defend against … controls the anchor location"). |

## 4. Threat-model entry (069 "states its threat-model entry")
- **T2's mitigation becomes:** a root-owned append-only log through `phrone-anchord`, written on start and every 15 minutes while the head moved, and checked by the daemon at start and every interval; plus the fingerprint (CLI).
- **Status:** decided (069). Verified by D2a, with owner-run tests for root.
- **New row T19** (drafted as T2a; the threat-model check wants ids T1..Tn with no gaps). Attacker: A1. Asset: the anchor helper. Attack: send forged anchors, or stop anchoring. Impact: a false alarm, or an unanchored tail. Mitigation: peer uid check, append only, the check flags forgeries, `last_ack_at` is shown.
- **Limit (Q3 A):** replaced user-owned binaries can report "ok". An independent check still detects the rewrite.

## 5. Tests that prove it (test name → requirement)
Sandbox: no bind, no root, no `/Library` writes. Every test marked owner-run is `#[ignore = "pending(owner-run: …)"]` and listed in `specs/D2a/owner-run.md`.

| Test | Req |
|---|---|
| anchor `request_accepts_the_exact_form` / `request_refusals_table` (each R2 case) | R1, R2 |
| anchor `entry_line_uses_helper_time_not_request` | R1 |
| anchor `handle_appends_one_line_and_replies_ok` (stream pair, `Vec` log) | R1, R4 |
| anchor `handle_other_uid_reads_nothing_appends_nothing` | R3 |
| anchor `handle_malformed_appends_nothing` / `handle_silent_peer_times_out` | R2 |
| anchor `handle_one_request_per_connection` | R4 |
| anchor `plist_renders_label_paths_and_uid` / `print_plist_needs_no_root` | R7 |
| anchor `serve_refuses_without_root` (run as non-root in the sandbox) | R6 |
| sys `append_only_flag_refused_without_root` | R5 |
| core `parse_log_*`, `check_good_mismatch_missing_other`, `fingerprint_format` | R13, R14, R16 |
| core `request_line_parses_in_the_helper` (cross-crate) | R1 |
| daemon `start_anchors_every_nonempty_store` (fake link) | R10 |
| daemon `interval_sends_only_moved_heads` (interval 50 ms) | R11 |
| daemon `missing_helper_keeps_turns_flowing` / `error_reply_shown` / `timeout_shown` | R12, R15 |
| daemon `rewritten_store_shows_mismatch_until_clean` (anchor, then rewrite a store file's event bytes, then restart) | R13 |
| daemon `truncated_store_is_mismatch`, `other_store_entries_counted`, `bad_line_is_error` | R13, R14 |
| daemon `non_macos_reports_unsupported` (cfg) | R18 |
| cli `anchor_prints_fingerprints_and_exit_codes` / `verify_match_no_match_no_event` (fake API) | R16, R17 |
| owner-run: helper installs, flag set, root can append, owner cannot write or truncate the log, a stale socket is cleared, the uid check uses a second user, uninstall keeps the log | R5–R9 |

## 6. Tier-1 gates
- Mutation on `anchor/`, `core/src/anchor.rs`, `daemon/src/anchor.rs`, and the changed writer jobs.
- Independent review.
- No new dependency. `unsafe` only in `phrone-sys`, documented. No network.

## 7. Implementation notes (2026-12-24)

**Details the spec left open, as built:**
- **State order** when more than one holds: `mismatch` (any mismatch or missing event), then `error <n> malformed line(s) in the anchor log`, then `error anchor log unreadable: …`, then the helper link (`missing` for no socket; `error <reason>` for a refusal; `error timeout`; `error <io>`), then `missing` while the log does not exist yet, else `ok`. Before the first round finishes: `missing`. A round with nothing to send keeps the last link result (the first such round counts as reachable).
- **Sending:** a link failure of kind missing, timeout or I/O ends the round's sending (the helper is down; the next interval retries every unacknowledged head). A refusal goes on to the next store.
- **Problems listed:** mismatches and missing events together, oldest entry time first, at most three; each has `kind` `mismatch` or `missing-event`.
- **The helper's 2-second limit** (R2) is a total deadline for the request line, checked after every read; `main` also sets a 2-second read timeout on each connection so a silent peer cannot hold one read longer.
- **A request line** may be at most 160 bytes with its newline.
- **A store that fails to open** (for example a chain that no longer verifies, I1) is not an open store, so its entries count as `other_stores`; health shows the store closed with its error. Stated in threat-model T2.
- `phrone anchor` exits 1 for every state but `ok` (also `off` and `unsupported`); `phrone anchor verify` checks its arguments (store id shape, seq from 1, fingerprint shape, upper case lowered) and exits 2 on a usage error.

**Test fixes by the implementer, none weakening an assertion:**
- `daemon/tests/d2a_support/mod.rs` `rebaseline` called `Registry::record_head`, which refuses a store whose history differs (registry R17); it now calls `Registry::accept`, the call that takes the current id and head, which is what its comment describes.
- `cli/tests/d2a_anchor.rs` `Live` used an interval of an hour, so a turn written after the start could not be anchored within the test's 60 s wait (R11); it now uses 50 ms.
- Every existing `Config { .. }` literal gained `anchor: None` (daemon, cli, harness, tests/adapters, tests/sim).
- `scripts/load-sensitive.txt` lists the four timing tests the test author named (decision 072).

## 8. Independent review (2026-12-24) and what was done

Reviewer: a separate subagent, read-only, on `main...wp/D2a` at e3bd829. Each fix has a regression test written before it (commit b2560b3).

| # | Finding | Done |
|---|---|---|
| H1 | A whole store replaced under a new store id (with `projects.toml` updated) is not flagged: its old entries count as `other_stores` (R14). | Owner answered Y49 (option A): decision 075. Stated limit in threat-model T2; role tags, a `replaced` flag and listing not-open anchored ids follow in D2d. |
| H2 | `chmod`/`chown` on a file with an append-only flag fail with EPERM, even for root, so the helper could not start again once its log was flagged (every reboot). Confirmed on this Mac with `uappnd`. | `log::open_log`: a flagged log is left as it is when mode 0644 (and owner) are right, refused otherwise; an unflagged one is fixed on the handle (`fchown`, `fchmod`). Tests `d2a_h2_*`; owner-run step 15. |
| M1 | Root followed symlinks and hard links in the log path; the daemon trusted any log at the path. | Helper: `log::ensure_dirs` (every directory from `/` a real, root-owned directory nobody else can write; created 0755), log opened with `O_NOFOLLOW`, one link, regular file. Daemon: `AnchorLink::log_protected`, the real link checks `anchor::log_protection` (root-owned, one link, system flag, root-owned closed directories): otherwise `error anchor log not protected: …`. Tests `d2a_m1_*`. |
| M2 | The install ran the owner-writable built binary as root (`--print-plist`), and installs it. | The script writes the plist itself (identical to `plist::render`, checked) and never runs the built binary; it prints the installed binary's SHA-256 to compare with a trusted build. The remaining limit is stated in threat-model T19. |
| L1 | A mismatch was recomputed each round, so it could clear before a restart (R13); a store read error counted as a missing event. | The first problems are latched until the daemon restarts; `Report.unreadable` and the state `error <n> anchored event(s) could not be read` (not latched). Tests `d2a_l1_*`. |
| L2 | One store's refusal was hidden when another store was acknowledged later in the round. | The first failure of a round wins. Test `d2a_l2_*`. |
| L3 | A failed partial write leaves a broken line in the log for good (reported as malformed lines). | Stated: an append of ~110 bytes fails partway only when the volume is full; the line is counted in `bad_lines`. |
| L4 | Accept errors (EMFILE) made the root accept loop spin. | 50 ms pause after an accept error (no test: the loop needs a bound socket and root; owner-run). |
| L5 | Stopping can take ~6 s while a send is in flight. | Stated; not a correctness issue. |

State order after the review: `mismatch` (latched), then `error anchor log not protected: …`, then `error <n> anchored event(s) could not be read`, then malformed lines, then an unreadable log, then the helper link, then `missing` while the log does not exist, else `ok`.

CI run 4 (6bdca66): `d2a_r3_handle_other_uid_over_a_socket_closes` failed once in the random-seed pass with EPIPE on the client's write. The helper had already closed the connection without reading, which is R3's required behaviour; the test's write raced the close. The test now accepts a successful write or `BrokenPipe` (any other error still fails); its assertions (no reply, nothing appended) are unchanged. Ran 30 times in a row after the change: all passed.

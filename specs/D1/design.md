# D1 — Design

How the requirements are met. Draft, 2026-11-23; waits for the owner's answers (requirements §6). Where an answer would change this design, the section says which question.

## 1. Layout (Q10)

| Where | What | Tier-1 surface |
|---|---|---|
| `core/src/store.rs` | `Store::store_id()`, `Store::hash_at(seq)` | yes (store) |
| `core/src/registry.rs` (new) | `Registry`, `Entry`, `StoreCheck`; the strict `projects.toml` subset (Q7) | yes (threat model T3) |
| `core/src/turnlog.rs` (new) | `TurnLog` over a `Store` at `turns.db` (Q3) | yes (T16, encryption) |
| `daemon/` (new workspace member, package `phroned`, lib + bin) | everything that talks to the socket | yes (T1, T4, T8, T17) |
| `daemon/src/main.rs` | argument parsing (`--home`), `Daemon::start`, wait | |
| `daemon/src/lib.rs` | `Config`, `Daemon`, `Running`, `StartError` | |
| `daemon/src/http.rs` | minimal HTTP/1.1 request reader and response writer | |
| `daemon/src/api.rs` | route table: `SHIPS`, `OWNER_ONLY`, dispatch | |
| `daemon/src/peer.rs` | `PeerSource` trait, `Peer { uid, pid }`, `exe_of(pid)`, `ExeHasher` (cache) | |
| `daemon/src/caller.rs` | `Caller`, `Standing`, `same_caller` | |
| `daemon/src/writer.rs` | the single writer thread and its job channel | |
| `daemon/src/limits.rs` | `SessionCaps`, per-connection `SeqCheck`, the `TurnIds` set | |
| `daemon/src/health.rs` | `Health` report | |
| `daemon/tests/*.rs` | integration tests (§7) | |
| `harness/src/sim.rs` + `tests/sim/daemon.rs` | `PhronedTarget: SimTarget`; the three r10 tests. The harness gains a path dependency on `phroned` (a workspace crate, not a third-party one). S13 runs the daemon in-process; the kill test starts the binary built by `cargo build -p phroned` from the target directory and fails loudly when it is missing | |
| `spec/api-v0.md` | §4.10 Turns (Q6) | |
| `tests/ci/release_feature_test.sh` (new) | R20 | |

The workspace `Cargo.toml` gains the member `daemon`. `phroned` depends on `phrone-core` (no features) `nix` (Q1, decision 052) and, for the macOS executable path, the workspace crate `phrone-sys` (decision 052; `libc` only; the one crate allowed `unsafe`). Its dev-dependencies enable `phrone-core/testing` and `tempfile`; `cargo build --release -p phroned` resolves features for `phroned` alone, so `testing` stays out (R20).

## 2. Interfaces (sketch)

```rust
// phrone_core::store (additions)
impl Store {
    pub fn store_id(&self) -> Result<String, StoreError>;          // meta 'store_id', set once (R18)
    pub fn hash_at(&self, seq: u64) -> Result<Option<[u8; 32]>, StoreError>; // SHA-256 of stored bytes (R17)
}

// phrone_core::registry
pub struct Entry { pub path: PathBuf, pub store_id: String, pub count: u64, pub head: Option<String> }
pub struct Registry { /* entries, file path */ }
pub enum StoreCheck { Ok, Ahead { unrecorded: u64 }, HistoryDiffers { at: u64 }, IdDiffers { recorded: String, found: String }, Missing }
impl Registry {
    pub fn load(path: &Path) -> Result<Registry, RegistryError>;   // refuses anything outside the subset
    pub fn save(&self) -> Result<(), RegistryError>;               // temp file + rename
    pub fn add(&mut self, path: &Path, store: &Store) -> Result<(), RegistryError>; // library only (Q8)
    pub fn check(&self, entry: &Entry, store: Option<&Store>) -> StoreCheck;
    pub fn record_head(&mut self, path: &Path, store: &Store) -> Result<(), RegistryError>; // only when the check is Ok or Ahead-by-own-write
    pub fn accept(&mut self, path: &Path, store: &Store) -> Result<(), RegistryError>;      // owner action (Q7); not on the socket
}

// phrone_core::turnlog
pub struct NewTurn { pub turn_id: String, pub host: String, pub session_id: String, pub project: String,
                     pub role: Role, pub text: String, pub standing: Standing, pub caller: serde_json::Value }
pub enum Role { Owner, Agent }
pub enum Standing { HumanObserved, Unverified, OverCap, Agent }
pub struct TurnLog { /* Store over turns.db */ }
impl TurnLog {
    pub fn open(store: Store) -> Result<TurnLog, TurnLogError>;    // verifies the chain, rebuilds ids and counts
    pub fn append(&mut self, t: NewTurn) -> Result<Appended, TurnLogError>; // refuses a known turn_id
    pub fn event_of(&self, turn_id: &str) -> Option<String>;
    pub fn owner_turns(&self, host: &str, session: &str) -> u64;   // standing HumanObserved only
    pub fn turns(&self) -> Result<Vec<StoredTurn>, TurnLogError>;  // decrypted, store order (tests, sim)
}

// phroned
pub struct Config { pub home: PathBuf, pub master: Box<dyn MasterKey>, pub peers: Box<dyn PeerSource>,
                    pub expected_shim: Option<[u8; 32]>, pub cap: u64 }
pub trait PeerSource: Send + Sync { fn peer(&self, s: &UnixStream) -> io::Result<Peer>; fn exe(&self, pid: u32) -> io::Result<PathBuf>; }
pub struct Caller { pub uid: u32, pub pid: u32, pub exe: Option<PathBuf>, pub exe_sha256: Option<[u8; 32]>,
                    pub verified: bool, pub conn_id: u64 }
pub fn same_caller(a: &Caller, b: &Caller) -> bool;              // same conn_id, or same pid (Q5 A)
impl Daemon {
    pub fn start(cfg: Config) -> Result<Running, StartError>;    // lock, open, check, bind
}
impl Running {
    pub fn serve_stream(&self, s: UnixStream);                     // one connection (used by accept loop and by tests with UnixStream::pair)
    pub fn health(&self) -> Health;
    pub fn stop(self);
}
```

`Config::master` and `Config::peers` are injected so tests use `FixedMasterKey` and a fake `PeerSource` (dev-dependency feature `testing` only). The binary builds a `Config` with `OsKeystoreMaster` and the real `PeerSource`. The master is loaded once and shared by every `KeyRing` through a small delegating wrapper (`Arc<Mutex<Box<dyn MasterKey>>>` implementing `MasterKey`), so `keys.rs` does not change.

## 3. How a turn goes

1. **Accept.** The accept loop (one thread) takes a connection, gives it a `conn_id`, and starts a connection thread.
2. **Identify** (R8, R9). Before reading a byte: `PeerSource::peer` gives uid and pid. Wrong uid → every request `wrong-user`. Then `exe(pid)`, then `ExeHasher` (cache keyed by device, inode, size, mtime, ctime) gives the hash; `verified = hash == expected_shim`.
3. **Read** (R4). The request head up to 16 KiB, `Content-Length` up to 1 MiB, 5 s idle timeout.
4. **Route** (R6). `OWNER_ONLY` → `owner-only`; not in `SHIPS` → `not-in-subset`; both before the body is parsed.
5. **Check on the connection thread** (R7, R11). Body is JSON with exactly the fields of §4; a core-owned field → `core-owned-field`. `Phrone-Seq` must equal the connection's next value.
6. **Write on the writer thread** (R1, R12, R13, R15). The connection thread sends a job and waits for the reply. The writer: duplicate turn id → `duplicate-turn` with the stored event id; otherwise standing = `Agent` for agent turns, `Unverified` if the caller is not verified, `OverCap` if the session already has `cap` owner turns standing `HumanObserved`, else `HumanObserved`; append to `turns.db` (one SQLite transaction); update counters.
7. **Reply.** `201` with `{event_id, standing, head}`; only now does the connection's expected sequence number move on.

All checks before step 6 append nothing. Step 6 appends exactly one event or nothing.

## 4. Data

**`POST /v0/turns` body** (all strings; added to api-v0 as §4.10, Q6):
`{ "turn_id", "host", "session_id", "project", "role": "owner" | "agent", "text" }`. Optional `occurred_at` (RFC 3339). Any other field is refused.

**`turns.db`** (Q3 A): a C1/C2 `Store`. One event per turn, kind `turn.captured`. Provenance is `human_observed` only for standing `HumanObserved`; every other standing (`Unverified`, `OverCap`, `Agent`) gets `platform`, and the body's `standing` says which. (The record spec §3 has no `unverified` provenance value; adding one would be a record-format change, so D1 uses `platform` plus `standing`. The owner may prefer a new value; that would go with Q5's record-format change.) Body: `turn_id, host, session_id, project, role, standing, caller {uid, pid, exe, exe_sha256, verified, conn_id, conn_seq}`; content `{text}` encrypted under subject `turn:<host>:<session_id>` (C2 `append_content`). Actor: `{type: "service", id: "phroned@<version>"}`.

**`global.db`**: opened as a `Ledger` and registered; D1 writes nothing to it over the socket.

**Project dbs**: opened as `Ledger`s from the registry; nothing written over the socket.

**`projects.toml`** (Q7 A):
```toml
[[store]]
path = "/abs/path/.phrone/phrone.db"
store_id = "st_0190…"
count = 42
head = "9f2c…"          # absent when count = 0
pending = 1             # optional, 0 or 1, honoured only on the turns.db entry (review L2, re-review N1) and, since decision 063, on the global.db entry next to projects.toml
```
`global.db` and `turns.db` are entries too. Strings: double-quoted, escapes `\\` and `\"` only; `path` must be absolute (review M2); anything else (other keys, tables, comments, other escapes, relative paths) is refused at load with the line number. The file is saved through a temp file created with `O_EXCL` under a random name, so a symlink planted at the temp name is never followed (review L1).

**`meta.store_id`** in each store: `st_` + UUIDv7, inserted in the same transaction that creates the schema, or at the first open of an older file.

## 5. Routes

- `SHIPS`: `GET /v0/health`, `POST /v0/turns`.
- `OWNER_ONLY` (each from api-v0 or 051 §1): every `decisions.*` write except `open`, `resolve`, `resolve_by_correlation`, `outcome` (that is `amend`, `exclude`, `include`, `retract`, `forget`, `forget/preview`, `backfill`); `principles.*` writes (`create`, `update`, `merge`, `split`, `retire`, `flags`); `questions.answer`; `autonomy.set`; `candidates:confirm`, `candidates:edit`, `candidates:reject`; `compile:apply`; `training/policy` (PUT); `delete_all`; `tokens.*`; `events.emit` (importer role, issued from the UI); any route under `/v0/settings` and `/v0/registry`.
- Everything else under `/v0/` and outside it: `not-in-subset`.

The two lists are constants with a test that every api-v0 §4 route appears in exactly one of the three groups (`SHIPS`, `OWNER_ONLY`, the rest), so a route added to api-v0 later fails the test until it is placed.

## 6. Failure modes and how they are handled

| Failure | Handling |
|---|---|
| Daemon killed mid-write | The turn is one SQLite transaction in `turns.db`: either stored and verifiable, or absent. The client got no `201`, so D2's shim spools and retries; a retry of a stored turn gets `duplicate-turn` naming it (R12). |
| Killed between a write and `projects.toml` update | Before each of its writes to `turns.db`, and only when the store matched its entry, the daemon records the write as pending (`pending = 1`) and saves the registry (review L2). After the append it moves the head over exactly that append (`record_own_append`: the store must hold `before + 1` events and the event at `before + 1` must be the one it appended; otherwise nothing moves and the store shows `Ahead`) and clears `pending` (re-review N2b). If the append fails, `pending` is reset to 0 and saved (re-review N2a). `pending` is at most 1 (one writer, one turn in flight; a larger value is refused at load) and is honoured only on the entry of `turns.db` in the directory of `projects.toml`, compared canonically; on any other entry it is ignored (re-review N1). Decision 063 (E1a) adds the `global.db` in that directory, with the same start handling. At the next start `turns.db` ahead of its recorded head by no more than its pending write is `Ok`, and the head moves on to it; at exactly the recorded count, a stale `pending` is cleared. Ahead by more, or with no pending write recorded, it is `Ahead`, reported like any `Ahead` (a warning class separate from `HistoryDiffers` and `IdDiffers`), even when those events carry the actor `phroned`: an agent writing the file directly can put that actor on its own events. Cost: one more registry save per write. |
| A registry save fails | Reported in `health` (`registry_error`) and the log; nothing is blocked; cleared by the next good save (review L4). |
| `projects.toml` missing while `global.db` or `turns.db` exist | Not a first start: reported as `registry-missing` in `health`; no store is checked, nothing is re-baselined, and no new `projects.toml` is written (an owner action restores it; review M1). A first start is a missing `projects.toml` with neither store present. |
| A registered path is not a Phrone store | Opened only if it is a regular file that already holds a Phrone schema (`meta.schema_version`); a foreign or empty file is never written to, and is reported closed with its error. A path that names one of the daemon's own files under another name (`..`, a symlink: compared canonicalized) is never opened as a project store (review M2). |
| `projects.toml` damaged or outside the subset | The daemon starts, registers nothing new, reports `registry-unreadable` in `health`, and never overwrites the file. |
| A store fails `Ledger::open` / chain verify | Closed, reported (R3); never written. |
| Wrong master key | Refused at start (C2b R3); the daemon exits non-zero. |
| Peer pid exits before its exe is read | `exe` fails → `unverified`; the turn is stored. |
| Pid reuse or exec after connect | Identity is read at accept, before any request. A process that connects and then execs the genuine shim, or writes and then execs, can borrow its identity. Stated as a limit (§8). |
| Stopped by SIGTERM or SIGINT (D1s) | A thread started first takes both signals with `sigwait` (no handler; every other thread has them blocked). The first one stops cleanly, as `stop()` does: accept loops off and socket files removed, spool timer and anchor thread stopped, the writer's queued jobs finished, the lock released last; exit 0. A second one during that stop exits 1 at once (sockets may stay; the next start removes them under the lock). SIGKILL still ends it at once (row above). |
| Writer thread panics | The daemon exits non-zero (no half state; the next start replays). Connection threads see the closed channel and answer `503 unavailable`. |
| Slow or stuck client | 5 s idle timeout; it holds only its own connection thread, never the writer. |
| Many connections | A cap of 64 open connections; the 65th is accepted and closed with `503 busy`, counted. (Denial of service against the owner is out of the threat model's scope, §6; this only keeps threads bounded.) |
| Turn over 1 MiB | `413`, counted in `health` as refused, so not silent. Whether the shim then spools or truncates is D2's. |

## 7. Tests that prove it (test name → requirement)

Tests that need a bound socket file are marked **(bind)**; see §10 and Q11. All others drive `Running::serve_stream` with `UnixStream::pair()`, which works inside this sandbox.

| Test | R |
|---|---|
| `daemon/tests/lock.rs::second_daemon_refuses_with_already_running` | R1 |
| `daemon/tests/lock.rs::stale_socket_replaced_only_under_lock` (bind) | R1 |
| `daemon/tests/writer.rs::concurrent_writes_one_order_chain_verifies` (16 threads × 50 turns) | R1, I1 |
| `daemon/tests/files.rs::run_dir_0700_socket_0600` (bind) | R2 |
| `daemon/tests/files.rs::wider_run_dir_refused_unsafe_permissions` | R2 |
| `daemon/tests/files.rs::long_socket_path_refused` | R2 |
| `daemon/tests/start.rs::wrong_master_refused_before_any_write` | R3 |
| `daemon/tests/start.rs::unverifiable_store_closed_reported_never_written` | R3 |
| `daemon/tests/http.rs::{api_version_header, problem_json_types, chunked_411, head_431, body_413, idle_timeout_closes, keep_alive_two_writes}` | R4 |
| `daemon/tests/http.rs::malformed_requests_never_write` (proptest over random bytes, fixed and random seeds) | R4, R7 |
| `daemon/tests/no_tcp.rs::source_has_no_tcp_or_udp` (scans `daemon/src` and `core/src` for `TcpListener`, `TcpStream`, `UdpSocket`, `std::net::`) | R5 |
| `daemon/tests/no_tcp.rs::dependency_tree_has_no_http_server` (`cargo tree -p phroned --offline` has no `hyper`, `tokio`, `axum`, `tiny_http`, `mio`) | R5 |
| `daemon/tests/routes.rs::every_api_v0_route_in_exactly_one_group` | R6 |
| `daemon/tests/routes.rs::owner_only_routes_refused_from_verified_caller_nothing_written` | R6, R7 |
| `daemon/tests/routes.rs::other_routes_not_in_subset_nothing_written` | R6 |
| `daemon/tests/provenance.rs::no_request_sequence_yields_owner_provenance` (proptest: random requests; afterwards no event in any store has `human_explicit`, `backfill`, `engine`, `engine_auto_confirmed`; `global.db` and project dbs unchanged) | R7 |
| `daemon/tests/provenance.rs::core_owned_fields_refused` | R7 |
| `daemon/tests/peer.rs::wrong_uid_refused` (fake `PeerSource`) | R8 |
| `daemon/tests/peer.rs::no_credentials_closes_after_one_403` (fake) | R8 |
| `daemon/tests/peer.rs::real_peer_of_socketpair_is_own_uid_and_pid` (real `PeerSource`; own uid from the metadata of a file the test creates, own pid from `std::process::id()`) | R8 |
| `daemon/tests/peer.rs::real_exe_of_own_pid_is_current_exe` (`std::env::current_exe()`) | R9 |
| `daemon/tests/caller.rs::expected_hash_verified_other_unverified_stored` | R9, R10 |
| `daemon/tests/caller.rs::exe_cache_rehashes_after_file_change` | R9 |
| `daemon/tests/caller.rs::caller_recorded_on_every_turn` | R10 |
| `daemon/tests/seq.rs::{first_is_one, gap_refused, repeat_refused, missing_refused, refused_does_not_advance, new_connection_restarts_at_one}` | R11 |
| `daemon/tests/dup.rs::{same_connection, other_connection, after_restart}_duplicate_turn_names_event` | R12 |
| `daemon/tests/cap.rs::turn_201_is_over_cap_never_dropped` | R13 |
| `daemon/tests/cap.rs::cap_counts_survive_restart` | R13 |
| `daemon/tests/cap.rs::agent_and_unverified_turns_not_counted` | R13 |
| `daemon/tests/cap.rs::cap_is_per_host_and_session` | R13 |
| `daemon/src/caller.rs` unit: `same_caller_{same_conn, same_pid, different}` | R14 |
| `core/tests/turnlog.rs::text_not_in_files_after_append` (C2 `plaintext_in_files`) | R15 |
| `core/tests/turnlog.rs::text_round_trips_and_key_is_per_session` | R15 |
| `core/tests/turnlog.rs::open_rebuilds_ids_and_counts` | R12, R13 |
| `daemon/tests/secrets.rs::no_route_leaks_seeded_secrets` | R16 |
| `core/tests/registry.rs::{ok, ahead, history_differs_truncated, history_differs_rewritten, id_differs, missing}` | R17 |
| `core/tests/registry.rs::never_rebaselines_a_mismatch_on_its_own` | R17 |
| `core/tests/registry.rs::subset_refuses_{unknown_key, comment, other_escape, table}` and `save_is_atomic` | R17 |
| `daemon/tests/registry.rs::mismatch_reported_in_health_and_log_nothing_blocked` | R17, R19 |
| `core/tests/store_id.rs::{stable_across_reopen, distinct_for_new_stores, older_file_gets_id_schema_stays_1}` | R18 |
| `daemon/tests/health.rs::reports_counts_by_standing_refusals_by_type_no_text` | R19 |
| `tests/ci/release_feature_test.sh` (throwaway crate outside the workspace, as `feature_gate_test.sh` does, plus `cargo tree -p phroned -e features --offline` has no `phrone-core feature "testing"`) | R20 |
| `tests/sim/daemon.rs::r10_s13_three_hosts_busy_against_phroned` (bind; spawns the built binary) | R21 |
| `tests/sim/daemon.rs::r10_chain_verifies_under_kill_chaos_against_phroned` (bind; SIGKILL via `Child::kill`) | R21, I1 |
| `daemon/tests/budget.rs::turn_append_p99_under_50ms` (bind; prints p50 and p99) | R22 |

The test author writes these from this spec alone, before the implementation (tier 1: separate author).

## 8. Limits (stated, not fixed by D1)

- **The genuine shim can be run by the agent.** Peer credentials and the binary hash show which program connected, not that a human typed the words. An agent can run the real `phrone turn` with invented text. D2's transcript cross-check (026) and the cap (R13) are what bound this.
- **Identity can be borrowed** by a process that connects and then execs the shim (§6).
- **Every file is the agent's to edit.** `projects.toml`, the stores, `keys.db` (wrapped) and the shim binary are all writable by the owner's user, so the registry check catches a careless swap, not a careful one, until anchoring (T2) exists.
- **Session ids are the caller's** (Q4): a per-session cap can be avoided by starting sessions.
- **Self-resolution** is not enforced anywhere yet (R14, Q5).
- **Embedded mode** (an app linking `phrone-core`) bypasses all of this and stays self-asserted (026, T7).
- **Turn metadata is in clear** (host, session, project path, caller). Only the text is encrypted.
- **macOS executable identity is path-based** (review H1). On Linux the daemon hashes the program through `/proc/<pid>/exe` itself, so an unlinked or replaced path cannot change what is hashed. On macOS it opens the path `proc_pidpath` reports; the file at that path could be replaced after the process exec'd, and the daemon would hash the replacement. Whether code signing prevents this has not been checked. On both, the executable is opened with `O_NONBLOCK`, and anything but a regular file is never hashed (`unverified`).
- **Registration while the daemon runs is overwritten** (review L3). The daemon keeps the registry in memory and saves it after its own writes, so an entry added to `projects.toml` by the library call while the daemon runs is lost at its next save. There is no such caller yet (registration is owner-only, Q8; the UI comes later).
- **One thread per connection before the cap** (review L7). Every accepted connection gets a thread before the 64-connection cap answers `503 busy`, so a flood of connections costs threads briefly. Denial of service against the owner is outside the threat model (§6).
- **Relative project strings** (review L10): a turn's `project` that is not absolute is resolved against the daemon's working directory when it is matched against the registry. It only affects the `unregistered_project_turns` counter; the string is stored as sent.
- **`pending` trusts the daemon's own record** (re-review N1, N2): an agent that can edit `projects.toml` can also write `pending = 1` next to the turns.db entry and add one event of its own to `turns.db`; it is then not reported. This is the same limit as every other file being the agent's to edit (T2 anchoring is what fixes it).
- **Stop without the socket file** (review L6): if the socket file was removed, nothing can reach the blocking accept to wake it, so `Running::stop` leaves the accept thread behind (detached) and returns; no new connection can arrive without the file.

## 9. Dependencies

- Today: `phrone-core` direct dependencies are `rusqlite`, `serde_json`, `serde_jcs`, `sha2`, `uuid`, `chacha20poly1305`, `getrandom`, `argon2`, `keyring`. None reads peer credentials.
- std covers: `UnixListener` / `UnixStream` (incl. `pair()`), `File::try_lock` (checked: compiles and runs with rustc 1.97.1 here), `MetadataExt` (uid, inode, ctime), `fs::set_permissions`, `/proc/<pid>/exe` on Linux, `Child::kill` for tests. HTTP/1.1 is parsed by hand (`http.rs`, about 200 lines, fuzzed by the proptest in §7) rather than adding a server crate.
- Q1 (decision 052): `nix` 0.29 (`socket`, `user`) for `phroned`; a workspace crate `phrone-sys` (depends on `libc` only, already in the lock) with one safe function, `exe_path(pid) -> io::Result<PathBuf>`, wrapping `proc_pidpath` on macOS and reading `/proc/<pid>/exe` on Linux. `phrone-sys` is the only crate allowed `unsafe` (each block with a `// SAFETY:` comment); its tests cover the own pid, a dead pid and pid 0.
- No `toml` crate (Q7 A).

## 10. Running the tests in the sandbox (Q11)

Checked here on 2026-11-23: `UnixListener::bind` fails with `Operation not permitted` in `$TMPDIR` and inside the worktree, and with "path must be shorter than SUN_LEN" in the scratchpad path. `UnixStream::pair()` works. So the (bind) tests in §7 cannot pass in a sandboxed build-loop session as configured today. The design keeps every rule testable without bind (through `serve_stream` on a socket pair); the (bind) tests cover the socket file, its modes, the real binary and the budget. The same applies to the mutation run of `phroned`: with (bind) tests failing at baseline, cargo-mutants stops, so either the sandbox allows binding or the run skips them (a `--skip` filter on their names, written down in the results).

## 11. Mutation run (decisions 047, 048; the command form of decision 050)

Changed core modules: `core/src/store.rs`, `core/src/registry.rs`, `core/src/turnlog.rs`; daemon: `daemon/src/*.rs`.

Per round, changed lines only, mutated package's own tests first, timeout about 3× the measured baseline of that package (measure with `cargo test -p <pkg> --all-features` and record it here):
```sh
git -C <worktree> diff main...wp/D1 > "$TMPDIR/d1.diff"
cargo mutants --in-diff "$TMPDIR/d1.diff" --package phrone-core --test-package phrone-core --timeout <3× core baseline>
cargo mutants --in-diff "$TMPDIR/d1.diff" --package phroned     --test-package phroned     --timeout <3× daemon baseline>
```
settings from `.cargo/mutants.toml` (decision 050). Then only the survivors and timeouts again, against the whole workspace (property tests included), timeout 900 s. One full run per package before merge (without `--in-diff`, `--file` limited to the files above). Every survivor is caught by a new test or explained here as equivalent.

## 12. Results
- **Tests first:** failing tests by a separate test author (aebbee3): core 27, phroned 61, phrone-sys 3, all failing on `todo!()` skeletons (one on an assertion: api-v0 had no §4.10). Implementation by a separate implementer (a318a78), no test assertion changed. The implementer found the S13 sim test could not pass against any target (three seeds into one target with the same session ids); the test author fixed the setup, one target per seed, no check loosened (a388b15).
- **Runnable here:** core 417 pass (1 owner-run), phrone-sys 3, phroned 71 (3 owner-run), sim 21 + the new RefTarget S13 check.
- **Owner-run (bound socket), run by the owner on 2026-11-23, all pass:** `stale_socket_replaced_only_under_lock` (R1), `run_dir_0700_socket_0600` (R2), `turn_append_p99_under_50ms` (R22: p50 10.0 ms, p99 12.0 ms over 1,000 turns, debug build, budget 50 ms), `r10_s13_three_hosts_busy_against_phroned` and `r10_chain_verifies_under_kill_chaos_against_phroned` (R21, 86 s). Every caller was `unverified` (no `phrone` shim yet; D2). These results predate the review fixes; the final run is below.
- **Independent review:** three passes. Round 1 findings fixed test-first (tests 4d8ae50, fixes d3206e1); re-review findings fixed test-first (10a7db8, 871b3cf; fixture d5aa81c). Final pass: nothing high or medium. Lows left: L-B (canonicalize called twice per check, performance), L-C (two `projects.toml` saves per turn; see R22 below), release-feature check could also assert the `testing` feature is absent.
- **Mutation testing:** see `specs/D1/mutation.md`. Run 1 (594 mutants, 224 min) left 117 missed and 33 timeouts; 40 tests were added in two rounds by the test author (0ae2e36, 6a2ff37, 2e38d71), none of which found an implementation bug. After runs 2 to 4 every mutant is caught or explained (equivalent, not compiled on macOS, owner-run only, not producible on demand, or a real infinite loop). Review low L-A (vacuous header test) was confirmed and closed.
- **Owner-run on the final code (2e38d71), run by the owner on 2026-11-24, all pass:** R1 `stale_socket_replaced_only_under_lock`, R2 `run_dir_0700_socket_0600`, L6 `l6_stop_returns_when_socket_file_was_removed`, R22 `turn_append_p99_under_50ms`: **p50 19.0 ms, p99 22.0 ms**, R21 S13 and kill-chaos (88.6 s). R22 roughly doubled from the pre-fix run (10.0 / 12.0 ms). The likely cause is the review fixes: each turn now saves `projects.toml` twice (pending write before the append, head after), which is low L-C. Still under the 50 ms budget; a follow-up item, not a blocker.

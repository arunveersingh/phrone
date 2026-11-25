# D2 — Design

## 1. Packages and modules

| Where | What | Requirements |
|---|---|---|
| `core/src/spool.rs` (`phrone_core::spool`, new) | The spool format and every file operation on it, shared by the shim and the daemon | R3, R4, R6, R7, R11, R12 |
| `cli/` (new workspace member, package `phrone`, lib `phrone_cli`, bin `phrone`) | The shim: arguments, delivery over the socket, the decision stored / spooled / lost | R1–R8 |
| `daemon/src/spool.rs` (new) + small changes in `daemon/src/lib.rs`, `health.rs`, the health JSON | Replay at start and every 5 s; health fields | R9–R12 |
| `harness/src/steps.rs` | Step code for S12 and S13 | R13, R14 |
| `tests/sim/daemon.rs` | The five pending simulator tests get bodies | R15 |

### 1.1 `phrone_core::spool`

```rust
pub const VERSION: u64 = 1;
pub const MAX_BODY: usize = 1024 * 1024;           // equals phroned's http::MAX_BODY
pub const MAX_ENTRY: u64 = 2 * 1024 * 1024;        // a bigger file is damaged (R11)
pub const TMP_PREFIX: &str = ".tmp-";
pub const STALE_TMP: std::time::Duration = std::time::Duration::from_secs(60);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpoolTurn {
    pub turn_id: String, pub host: String, pub session_id: String, pub project: String,
    pub role: phrone_core::turnlog::Role, pub text: String, pub occurred_at: String,
}
impl SpoolTurn {
    /// R4: turn_id, host, session_id non-empty; host without ':'; body() at most MAX_BODY.
    /// Err names the rule broken ("empty-host", "host-colon", "too-large", ...).
    pub fn check(&self) -> Result<(), String>;
    /// The api-v0 §4.10 body: the seven fields, as a JSON object.
    pub fn body(&self) -> Vec<u8>;
}
/// 128 random bits as 32 lowercase hex digits (getrandom).
pub fn new_turn_id() -> String;
/// RFC 3339 UTC with milliseconds, now (the store's clock format).
pub fn now_rfc3339() -> String;
/// Nanoseconds since 1970 now.
pub fn now_nanos() -> u128;
/// format!("{nanos:020}-{turn_id}.json")
pub fn entry_name(nanos: u128, turn_id: &str) -> String;
/// Create `dir` with mode 0700 if absent; else it must be a directory (not a
/// symlink) owned by `own_uid` with no group or other bits. Err: why not.
pub fn ensure_dir(dir: &Path, own_uid: u32) -> Result<(), String>;
/// R6: temp file `.tmp-<turn_id>` in `spool`, mode 0600, write, sync, rename
/// to entry_name(nanos, ..). Entry JSON = body fields + "v": 1 + "spooled_at".
pub fn write_entry(spool: &Path, t: &SpoolTurn, spooled_at: &str, nanos: u128) -> io::Result<PathBuf>;
/// R11: Err names the damage. Accepts exactly the fields write_entry writes.
pub fn parse_entry(bytes: &[u8]) -> Result<SpoolTurn, String>;
pub struct Scan { pub entries: Vec<PathBuf>, pub tmp: Vec<(PathBuf, std::time::Duration)> }
/// Files directly in `spool`: final entries sorted by name, and `.tmp-` files
/// with their age. Sub-folders (damaged/, lost/) and other names are ignored.
pub fn scan(spool: &Path) -> io::Result<Scan>;
/// R11: move `file` into `spool/damaged/` (0700, created if absent) with its
/// content unchanged; if the name is taken, a numeric suffix is added. Never deletes.
pub fn set_aside(spool: &Path, file: &Path, own_uid: u32) -> io::Result<PathBuf>;
/// R7: `spool/lost/<nanos:020>-<turn_id>`, JSON {reason, host, session_id,
/// project, role, occurred_at} — never the text.
pub fn write_loss_mark(spool: &Path, t: &SpoolTurn, reason: &str, nanos: u128, own_uid: u32) -> io::Result<PathBuf>;
pub struct Losses { pub total: u64, pub by_reason: BTreeMap<String, u64>, pub newest: Option<String> }
/// R12: files in damaged/ (reason "incomplete" if the name starts with
/// .tmp-, else "damaged") plus lost/ (its "reason" field; "lost" if unreadable).
/// newest: the latest modification time among them, RFC 3339.
pub fn losses(spool: &Path) -> Losses;
```

### 1.2 `phrone_cli` (the shim)

```rust
pub struct TurnArgs { pub role: Role, pub host: String, pub session_id: String, pub project: String, pub home: PathBuf }
/// R1: args after the program name (["turn", "--in", "--host", ...]);
/// home from --home, else env PHRONE_HOME, else HOME/.phrone. Err: usage.
pub fn parse_args(args: &[String], phrone_home: Option<&str>, home: Option<&str>) -> Result<TurnArgs, String>;
pub enum Delivery { Stored, Refused(String /* problem type, e.g. "invalid-field" */), Unreachable(String) }
/// R5 over any stream: one POST /v0/turns, Phrone-Seq 1, read one answer.
/// 201 or 409 duplicate-turn -> Stored; other 4xx -> Refused(type); 5xx,
/// broken or unreadable answer, I/O error or timeout -> Unreachable.
pub fn deliver<S: Read + Write>(stream: &mut S, body: &[u8]) -> Delivery;
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome { Stored, Spooled(PathBuf), Lost { reason: String } }
/// R3–R7: build the turn (new id and time), check it, deliver through
/// `connect` (None = no daemon), spool or mark the loss. Never panics.
pub fn capture(args: &TurnArgs, text: &[u8], connect: Option<&mut dyn FnMut() -> io::Result<UnixStream>>) -> Outcome;
/// `capture` with the real socket `<home>/run/phrone.sock` and the deadline.
pub fn capture_default(args: &TurnArgs, text: &[u8]) -> Outcome;
/// The line for stderr, or None when nothing is printed (R2).
pub fn report_line(o: &Outcome) -> Option<String>;
pub const DEADLINE: Duration = Duration::from_millis(35);
```

Clarifications (settled after the test author's questions, 2026-11-24):
- **Missing home:** `capture` creates the home folder if absent (mode 0700; an existing home is not checked or changed), then `ensure_dir` the spool. A fresh machine where the daemon never ran therefore spools instead of losing the turn.
- **Deadline:** `capture` applies `DEADLINE` itself, to the stream `connect` returns (read and write timeouts from the time left); `capture_default` only supplies the real socket.
- **Empty values:** `--host ""` (or an empty session) is a valid command line and a failed check: lost as `empty-host` / `empty-session`, not `usage`.
- **Symlinks:** an entry name that is a symlink is damaged and set aside without following it (R11: not a regular file).
- **`damaged/` unsafe:** `set_aside` refuses (Err) when `damaged/` exists and is not a 0700 folder of `own_uid`; the entry then stays in the spool and the daemon reports `unsafe-spool`.

`main.rs`: `phrone turn ...` → parse_args (usage error: one stderr line, exit 0), read stdin up to `MAX_BODY + 1` bytes (more is `too-large` without reading on), `capture_default`, print `report_line` if any, exit 0. Any other first word: usage line, exit 0.

Loss reasons (stderr and loss mark): `usage`, `stdin-timeout` (decision 054 §2: stdin not ended within 1 s of start; the mark carries host, session, project, role, `occurred_at`), `not-utf8`, `empty-host`, `empty-session`, `empty-turn-id`, `host-colon`, `too-large`, `refused:<type>`, `unsafe-spool`, `spool-write-failed:<io error kind>`. For `usage` and `unsafe-spool` no loss mark is written (no valid turn, or the folder is not ours to write).

### 1.3 `phroned`

- `daemon/src/spool.rs`: `pub(crate) fn replay(home: &Path, jobs: &Sender<Job>, own_uid: u32, at_start: bool) -> ReplayStats { replayed, waiting, unsafe_spool: Option<String> }`. For each entry in `scan` order: read (≤ `MAX_ENTRY`, regular file, no symlink) → `parse_entry` → `check` → `Job::Turn(TurnJob { turn, occurred_at, verified: false })` with caller `{"via": "spool", "entry": <name>}` → on `Stored`/`Duplicate` delete the entry; on `Closed` stop this scan (entries stay). Damaged → `set_aside`. `.tmp-` files: all at start, older than `STALE_TMP` while running → `set_aside`.
- `Daemon::start_unbound` runs `replay(.., at_start = true)` after the writer thread starts, then a thread `phroned-spool` that sleeps 5 s and replays, until stop (joined in `shutdown`).
- `Running::replay_now(&self)` runs one scan now (tests; also harmless in production).
- `Health` gains `lost_by_reason: BTreeMap<String, u64>`, `last_loss_at: Option<String>`, `spool: SpoolHealth { waiting, replayed, unsafe_spool: Option<String> }`; `lost_turns` = `losses().total`. The health JSON gains the same, names in snake case.

## 2. Why the deadline is 35 ms
The whole hook must fit 50 ms at p99 (037). D1 measured the daemon's answer at p50 19 ms, p99 22 ms (two registry saves per turn; D1c will cut one). Process start of a small Rust binary is a few ms; a spool write with one `fsync` a few ms more. 35 ms leaves about 10 ms for start and spool, and covers the daemon's current p99 with room. A turn whose answer comes after 35 ms is spooled; if the daemon did store it, replay finds the duplicate and deletes the entry (R10), so the price of a late answer is only that the turn's standing is decided by the stored copy (the live one, verified or not), never a second copy. The measured hook times go in the results.

## 3. Failure modes

| Case | What happens | Loss? |
|---|---|---|
| Daemon down (no socket, refused) | Spooled | No |
| Daemon slow (> 35 ms) | Spooled; replay finds the stored copy and deletes the entry | No |
| Daemon answers 5xx (`store-closed`) | Spooled; replay leaves it while the store is closed | No |
| Turn fails R4 | Lost, stderr line, loss mark | Yes, counted |
| Daemon refuses with 4xx | Lost, stderr line, loss mark | Yes, counted |
| Spool folder unsafe | Lost, stderr line, no mark | Yes; shown only on stderr, and as `unsafe-spool` in health when the daemon next starts |
| Spool write fails (full disk) | Lost, stderr line, mark if it can be written | Yes; if the mark also fails, only the stderr line (040 §5) |
| Crash mid-write | `.tmp-` file left; set aside as `incomplete` | Yes, counted |
| Entry damaged or forged badly | Set aside as `damaged`, kept | Yes, counted |
| Entry forged well (agent writes a valid entry) | Stored as `unverified` (owner) or `agent`; never `human_observed` | Not a loss; T14's limit, upgraded only by D3's cross-check |

## 4. Tests that prove it (test author, sees only this spec)

| File | Tests | Requirements |
|---|---|---|
| `core/tests/spool.rs` | entry name format and order; `write_entry`: final file only, mode 0600, folder 0700, content parses back; `parse_entry` refuses each damage kind; `check` rules; `ensure_dir` refuses a 0755 folder, a file, a symlink; `set_aside` keeps content, adds a suffix on a clash, never deletes; loss mark has no text; `losses` counts by reason and gives the newest time; `scan` ignores sub-folders and lists `.tmp-` with age; `new_turn_id` is 32 hex and differs each call | R3, R4, R6, R7, R11, R12 |
| `cli/tests/turn.rs` | `parse_args` (in/out, missing or unknown flag, home resolution); `capture` with no daemon → `Spooled`, one entry with the right fields; through a socket pair served by `Running::serve_stream` → `Stored`, no entry; a fake server answering 422 → `Lost` naming the type, loss mark; 409 duplicate → `Stored`; 503, garbage, or silence → `Spooled`, and silence returns within the deadline plus 15 ms; not UTF-8, host with `:`, too large → `Lost`, no entry; unsafe spool folder → `Lost`, no file written; spool folder read-only (0500) → `Lost` `spool-write-failed`; `report_line` is None for Stored and Spooled | R1, R3–R7 |
| `cli/tests/binary.rs` | the `phrone` binary (`CARGO_BIN_EXE_phrone`): exit 0 and empty stdout in every case above, one stderr line exactly when lost; with no daemon, 200 runs, p99 of spawn-to-exit ≤ the `hook` budget (`phrone_harness::bench::budget("hook")`, or the same 50 ms if the harness cannot be a dev-dependency) | R2, R8 |
| `daemon/tests/spool.rs` | entries replayed at `start_unbound` in name order; owner turns `unverified`, agent turns `agent`, never `human_observed`; caller record `via: spool`; an entry whose turn is already stored is deleted, not stored twice; each damage kind set aside and counted in health; a `.tmp-` at start set aside as `incomplete`; while running a fresh `.tmp-` stays and one older than 60 s (`File::set_modified`) goes; unsafe spool folder → not read, `unsafe_spool` in health, daemon starts; loss marks counted by reason with `last_loss_at`; the 5 s timer picks up an entry written after start (one test, waits up to 7 s) | R9–R12 |
| `tests/sim/daemon.rs` | the five pending tests (R15), real bodies, same names | R15 |

Owner-run (bound socket): the shim binary against a running `phroned` (stored, standing from the shim's verified hash), and `r10_s13_three_hosts_busy_against_phroned` as today.

## 5. Mutation run (047, 048, 050)
Changed tier-1 code: `core/src/spool.rs`, `cli/src/*`, `daemon/src/spool.rs` and the changed lines of `daemon/src/lib.rs` and `health.rs`. Per round: `--in-diff`. Before merge: one full run of the new files, baseline measured and its test count checked first.

## 6. Notes (gate 6)
- No `unsafe`.
- **Flush:** a spool entry (and a loss mark) is flushed with plain `fsync(2)` before the rename, not Rust's `sync_all`, which on macOS is `F_FULLFSYNC` (measured 3.6 ms p50, 7.4 ms p99 alone, slower under load; plain fsync 0.3 ms). SQLite on macOS uses plain `fsync` by default, so `turns.db` already has this durability; the spool is not made stricter than the store it feeds. No directory fsync. After an OS crash an entry may come back empty: it is then set aside as damaged and counted (040), never silent. New direct dependency for `phrone-core`: `nix` (already in the lock, 0.29).
- **Gaps filled by the implementer (accepted):** an entry whose `occurred_at` is not RFC 3339 is damaged (the live API refuses it); a writer failure stops the scan like a closed store (entries stay, order kept); `replayed` counts stored entries only (a duplicate is deleted, not counted); `waiting` and `unsafe_spool` come from the last scan; the daemon never creates the spool folder and reads losses only from a safe one; a 4xx with no problem type is `refused:status-<n>`, type names cut to `[A-Za-z0-9-_.]`, 64 chars; a 2xx other than 201 or a 3xx is unreachable (spooled); `too-large` is checked on raw bytes; the shim removes its own failed `.tmp-`; a stdin read error is lost as `stdin-unreadable:<kind>` with no mark; `write_entry` refuses a turn id with path characters.
- **Limits set by the implementer (stated at the mutation triage, so tests can hold them):**
  - *Shim, reading the daemon's answer:* the head (status line and headers) is read until the blank line, but the shim stops and treats the daemon as unreachable once more than 16 KiB arrive without it; the body is at most 64 KiB (`Content-Length` larger → unreachable); the head may arrive in any number of reads; a read interrupted by a signal (`Interrupted`) is retried, not an error; the status line must start `HTTP/1.` and have a three-digit code, else unreachable; two `Content-Length` headers with different values → unreachable (equal values are fine); the body may arrive in later reads than the head.
  - *Home:* `PHRONE_HOME` set but empty counts as unset; `HOME` empty counts as unset (then no home: usage).
  - *Spool names:* a turn id names an entry only if it is non-empty and every character is ASCII alphanumeric, `-` or `_`; otherwise `write_entry` refuses it (`InvalidInput`, nothing written) and a loss mark is named `<nanos>-no-id`, inside `lost/`.
  - *`ensure_dir` under a race:* several callers creating the same folder at once all succeed (one creates it, the others check it).
  - *Loss marks read by `losses`:* a mark is read for its reason only if it is a regular file (a symlink is not followed) of at most 64 KiB, holding a JSON object whose `reason` is a string of 1 to 200 bytes (UTF-8) with no control character; otherwise it is counted as `lost`.
  - *Replay:* an entry the daemon cannot open (e.g. mode 0000) or that is not a regular file (symlink, FIFO) is damaged and set aside, and the scan never blocks on it; `waiting` counts the entries left in the spool by this scan: when the store is closed, the entries not yet tried (one set aside earlier in the same scan is not waiting), and an entry whose set-aside failed.
- New direct dependency: `nix` (features `user`) for `phrone`, to read the effective uid for `ensure_dir`; already a direct dependency of `phroned` and in the lock at 0.29. `phrone` also depends on `phrone-core` and `serde_json` (in the workspace). No new crate in the lock.
- No network: Unix sockets and socket pairs only.

## 7. Independent review (2026-11-25)
Reviewer read the spec, decisions 040 and 053, T3 and T14, and the whole diff. **No high finding.** Confirmed clean: no path from the spool to `human_observed`; no text in a loss mark, the stderr line or a `refused:` reason; no reachable non-zero exit or stdout write; every read bounded; nothing in `damaged/` or `lost/` deleted.

| # | Sev | Finding | Outcome |
|---|---|---|---|
| M1 | medium | At daemon start, a shim in the middle of `write_entry` has its `.tmp-` set aside (R11: "at start every one"); its rename then fails, the turn is lost on a healthy disk and counted twice (`incomplete` + `spool-write-failed:NotFound`) | **fixed** per decision 054 §1 (owner): at start only a `.tmp-` older than 2 s (`START_GRACE`) is set aside. Tests `a_fresh_tmp_at_start_stays`, `at_start_a_tmp_1s_old_stays_and_one_3s_old_is_set_aside` (both fail on ec23323, the code before the fix); the start test restated with a 10 s old `.tmp-` |
| M2 | medium (confirmed by the stress tests: 5/5 blocked) | Check-then-open in `read_entry` and `mark_reason`: a FIFO renamed over the name between `lstat` and `open` blocks `open` forever (start never returns; or the timer holds the scan lock; or health calls hang) | **fixed**: `spool::open_no_follow` opens with `O_NOFOLLOW \| O_NONBLOCK`, then the opened file's own metadata is checked (regular, size); no `lstat` before. Tests `replay_never_blocks_when_an_entry_is_swapped_for_a_fifo`, `health_never_blocks_when_a_loss_mark_is_swapped_for_a_fifo`: blocked 5/5 before, pass 3/3 after |
| L1 | low | The shim has no time limit on reading stdin; a host that keeps stdin open blocks the hook (034 §3: hooks have a hard timeout) | **fixed** per decision 054 §2 (owner): stdin is read on a helper thread; not ended within 1 s of start (`STDIN_LIMIT`) → lost `stdin-timeout`, stderr line and loss mark without text, exit 0. Test `stdin_held_open_is_lost_as_stdin_timeout_within_the_bound` (exit after 5 s before, ~1.0 s after) and a control |
| L2 | low | S13 could pass with every turn spooled and replayed, none delivered live | fixed: the step requires at least one turn stored live |
| L3 | low | `connect` is outside the 35 ms deadline; on Linux a full listen backlog blocks it (macOS refuses at once) | recorded for the Linux item (052 Q1); macOS today |
| L4 | low | A permanent writer failure for one entry (e.g. a forgotten session, later) stops every later scan at that entry | not reachable today (no turn-forget); recorded for the item that adds turn forgetting |
| L5 | low | A turn spooled on a 503 can be stored after a later live turn of its session; `occurred_at` keeps the true order | design gap, recorded; the chain order is append order by design |
| L6 | low | A panic inside a scan poisons the scan lock; later scans return silently | no panic reachable from input found; recorded |
| L7 | low | Start-up replay is synchronous before the socket binds; a large backlog delays start (~20 ms per entry) | recorded; shims spool meanwhile, nothing lost |
| nits | — | `set_aside` check-then-rename can overwrite under a same-user race; `set_permissions` after create follows a swapped symlink; a failed `.tmp-` that cannot be removed counts twice | recorded; same-user races only |

## 8. Owner-run results (2026-11-25)
- `r10_s13_three_hosts_busy_against_phroned`: **pass** (3.98 s).
- `cli/tests/binary_owner.rs`, first run: the unexpected-hash test passed. The two expected-hash tests failed with "spooled, not stored live".
  - **Cause (measured in the sandbox):** on a connection's first request, the daemon hashes the caller's binary, cached per daemon. A fresh debug daemon hashing the 1.9 MB debug `phrone` took 31, 23, 20, 19 and 17 ms. That plus the write (D1: p50 19 ms) passes the 35 ms deadline, so the first turn of a fresh daemon can be spooled. The unexpected-hash case hashes too; its pass was timing.
  - **This is §3's "Daemon slow" row, not a loss:** the turn is spooled, the daemon stores the live copy, and replay deletes the duplicate.
  - **Only the first turn per daemon pays this**, since the hash is cached per file. A release build should take a few milliseconds; not yet measured, and D2b's daemon-up bench measures the whole hook in release.
  - **Tests restated** (test author): a warm-up turn first, which may be live or spooled and is then held to the §2 guarantee (stored exactly once, spool empty); then the asserted turn must be stored live.
- `binary_owner.rs`, restated, owner run: **3 passed**. In all three, the warm-up turn was spooled at the deadline, its live copy was stored anyway, and replay deleted the duplicate (§2 guarantee seen on a real bound socket). Each asserted turn was then stored live with the expected standing: `human_observed`, `unverified`, `agent`.

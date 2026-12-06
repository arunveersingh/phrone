# D3 — Design

## 1. Packages and modules

| Where | What | Requirements |
|---|---|---|
| `adapters/claude-code.json` (new folder at the repo root, as CLAUDE.md names it) | The Claude Code mapping | R3 |
| `core/src/adapter.rs` (`phrone_core::adapter`, new) | Mapping parse and validation, source resolution, payload → turn or loss reason, built-in mappings, capture mode | R1–R4, R7–R9 |
| `core/src/hookcfg.rs` (`phrone_core::hookcfg`, new) | Pure edits and checks of a Claude Code settings value; the command string; the program of a command; `hooks.json` read and write | R13–R15 |
| `cli/src/hook.rs` (new), `cli/src/main.rs` | `phrone hook`: stdin, mapping, then D2's path (`phrone_cli` delivery, spool, loss) unchanged | R5–R10 |
| `cli/src/fixtures.rs` (new) | Recording (R11) and `phrone fixtures redact` (R12) | R11, R12 |
| `cli/src/hooks.rs` (new) | `phrone hooks install` and `phrone hooks check`: file I/O around `hookcfg` | R13, R14 |
| `daemon/src/lib.rs`, `health.rs`, `main.rs` | The start check and the `hooks` and `capture` health fields | R15, R16 |
| `tests/adapters/` (new; harness test target `adapters`) | L2 contract tests and `fixtures/claude-code/synthetic-*.json` with their `.expect.json` | R17 |
| `harness/src/steps.rs` | S15 steps | R18 |

No new dependency: `serde_json` and `sha2` (0.11) are already dependencies of `phrone-core`. No `unsafe`. No network in tests.

### 1.1 `phrone_core::adapter`

```rust
pub enum Source { Pointer(String), Env(String) }
pub struct EventMap { pub role: Role, pub text: Vec<Source> }
pub struct Mapping {
    pub host: String,
    pub event: String,                       // JSON pointer
    pub session: Vec<Source>,
    pub project: Vec<Source>,
    pub events: BTreeMap<String, EventMap>,
}
pub enum CaptureMode { Full, OwnerOnly, Unknown }

impl Mapping {
    /// R1: strict parse; Err names the first broken rule ("v", "host-colon", "unknown-key:<k>", "pointer:<p>", "two-owner-events", ...).
    pub fn parse(json: &str) -> Result<Mapping, String>;
    /// Every `env:` name in the mapping (R11 records exactly these).
    pub fn env_names(&self) -> Vec<&str>;
    pub fn capture_mode(&self) -> CaptureMode;    // R4
}

pub struct Mapped { pub role: Role, pub text: String, pub session_id: String, pub project: String }
pub enum Unread {                                   // the loss reasons of R7, R8
    NotJson, NoEvent, UnknownEvent(String), NoSession, NoProject, NoText, NoReply,
}
impl Unread { pub fn reason(&self) -> String; }    // "unmapped:not-json", ..., "no-reply"

/// R2, R5, R7–R9. `env` is how a source `env:NAME` is read (the process environment in the binary, a map in tests).
/// On Err, the partial session / project (when resolved) come back for the loss mark.
pub struct Partial { pub session_id: Option<String>, pub project: Option<String>, pub role: Option<Role> } // role: the event's, once known (loss mark)
pub fn read(m: &Mapping, payload: &[u8], env: &dyn Fn(&str) -> Option<String>)
    -> Result<Mapped, (Unread, Partial)>;

pub fn builtin(host: &str) -> Option<&'static Mapping>;   // parsed once (OnceLock) from include_str!
pub fn capture_mode_of(host: &str) -> CaptureMode;        // builtin(host) → mode, else Unknown
```

Order of the checks in `read`: UTF-8 and JSON object → event → known event → session → project → text (owner: `NoText`, agent: `NoReply`). The first failing check names the reason. A JSON pointer is resolved with `serde_json::Value::pointer` (RFC 6901, `~0` / `~1` escapes); `Mapping::parse` rejects a pointer that does not start with `/` (except the empty pointer, also rejected: it would name the whole payload).

**Testing feature.** With `phrone-core/testing`, `builtin("test-owner-only")` gives a mapping with one `owner` event and no `agent` event (R18). Without the feature that host has no mapping.

### 1.2 `phrone_core::hookcfg`

```rust
pub const EVENTS_CLAUDE_CODE: [&str; 2] = ["UserPromptSubmit", "Stop"];
pub fn command(phrone: &Path, host: &str, home: Option<&Path>, record: bool) -> Result<String, String>; // R13 quoting / refusal
pub fn program(command: &str) -> Option<PathBuf>;     // first word, `'...'` unquoted
pub enum Refusal { NotObject, HooksNotObject, EventNotArray(String) }
/// R13: settings with every group present; `changed` false when nothing had to be added.
pub fn ensure(settings: Value, command: &str, events: &[&str]) -> Result<(Value, bool), Refusal>;
/// R13 last point: the commands of other phrone hooks for this host (`<program> hook --host <host>` with another program or flags), once each.
pub fn stale(settings: &Value, command: &str, host: &str, events: &[&str]) -> Vec<String>;
pub enum EntryState { Ok, Missing, Changed, Unreadable }
/// R14 without file I/O: per event, whether the exact command is there.
pub fn present(settings: &Value, command: &str, events: &[&str]) -> Result<Vec<(String, bool)>, Refusal>;
pub struct InstallRecord { pub host: String, pub settings: PathBuf, pub command: String }
pub fn read_records(home: &Path) -> Result<Vec<InstallRecord>, String>;
pub fn write_record(home: &Path, r: InstallRecord) -> io::Result<()>;   // replace same host + settings
/// R14 / R15: the whole check, given the expected shim hash (None → every present command is Changed).
pub fn check_all(home: &Path, expected: Option<[u8; 32]>) -> Vec<(InstallRecord, String /*event*/, EntryState)>;
```

A group "holds a hook with exactly the command" when any object in `hooks.<Event>[*].hooks[*]` has `"type": "command"` and `"command"` equal to the string, byte for byte. A matcher on the group is ignored (Claude Code ignores matchers for these two events).

**Why keys may be reordered (R13).** Keeping the owner's key order needs serde_json's `preserve_order` feature. Cargo unifies features across the workspace, so turning it on in `phrone` would change map order for `phrone-core` too, including code whose tests and hashes rely on sorted maps. `serde_jcs` sorts by itself, but other output (health, test expectations) would change. The cost is formatting only, and a backup is kept; so D3 writes pretty-printed with sorted keys, and only when something must be added.

## 2. `phrone hook`

`main.rs` dispatches on the first word: `turn` (unchanged), `hook`, `fixtures`, `hooks`. `hook`:

1. Parse flags (R5, R6). Any error → one stderr line, exit 0.
2. `shipped(host)` (the files in `adapters/` only, never a test-only mapping, even in a test build where Cargo turns on `phrone-core/testing`); none → `phrone: no mapping for host <h>`, exit 0 (not a loss: there is no turn; nothing in health). This is the one case without a loss mark, as with a wrong command line in D2.
3. Read stdin with D2's bounded reader (`stdin-timeout` → D2's `lost_before_text`).
4. With `--record-fixtures`: `fixtures::record` (R11). Its errors are one stderr line, never a change of path.
5. `adapter::read`. `Err` → D2's loss path with the reason and the partial session / project (role from the event when known, else `owner`).
6. `Ok` → build the `SpoolTurn` exactly as `phrone turn` does (same `turn_id`, `occurred_at` code) and hand it to D2's `capture` (check, deliver, spool, lose). No code of D2's path is copied.

## 3. Fixtures

- `record`: folder check with `phrone_core::spool::ensure_dir` (`0700`, owner's uid), names from `spool::now_nanos`, count `*.json` files (≥ 200 → skip), write `.tmp-<random>` with 0600, rename to `<ns20>.json`.
- `redact`: parse each file; walk the `stdin` JSON depth-first in serde_json's map order (sorted keys), replacing strings except at the event pointer; then the `env` values in sorted name order. Write with `create_new` (never overwrite).

## 4. Daemon

- `main.rs` already computes `expected_shim`. After opening the stores, `hookcfg::check_all(home, expected_shim)` runs once; its result is stored in the health state.
- `capture` in health: for each distinct host in `turns.db` (the turn log already lists sessions per host), `adapter::capture_mode_of(host)` as `"full"`, `"owner_only"`, `"unknown"`.
- Nothing else in the daemon changes.

## 5. Data
- New files: `<home>/hooks.json` (`{"v": 1, "records": [{host, settings, command}]}`), `<home>/fixtures/<host>/*.json`, the settings backup next to the settings file.
- No new event kind, table or column. `owner_only` is computed (049).

## 6. Failure modes

| What | Outcome |
|---|---|
| Payload not JSON, field missing, unknown event | loss `unmapped:*`, mark, stderr line, exit 0 (R7) |
| `Stop` without the reply | loss `no-reply` (R8) |
| Stdin never ends | `stdin-timeout` (D2) |
| Fixture folder unsafe, full, or write fails | stderr line, turn handled normally (R11) |
| Settings file not JSON / wrong types | install refused, nothing written, exit 1 (R13) |
| Disk full during install | the temporary file fails; the original and its backup stay; exit 1 |
| `hooks.json` damaged | check: one `unreadable` entry with host `*` (R15); install rewrites it only after reading it fails → refused, exit 1 (never silently drops other records) |
| Binary replaced after install | `changed` at the next daemon start and `phrone hooks check` (R14, R15) |
| `phroned` without a shim next to it | every entry `changed` (R15) |

### Limits set by the implementer (stated after the mutation run)
The mutation run found these behaviours in the code but not in a test; they are stated here so the tests can hold them.
- **Usage lines name the reason.** `phrone hook` and the admin commands (`hooks`, `fixtures`) print `phrone: usage: <reason>; <usage>` on stderr; the reason is always there (for example `--host is required`). Control characters are removed from the reason.
- **No settings path without a home.** `phrone hooks install` without `--settings` and with `HOME` unset or empty is a usage error (exit 2, `no --settings and no HOME`); nothing is written anywhere.
- **What `redact` reads.** Only files in `<home>/fixtures/<h>/` whose name ends in `.json` and does not start with `.` are fixtures; any other file there is ignored (not named, not counted, no exit 1). A fixture folder that is missing means "no fixtures" (exit 0); one that exists but cannot be listed (not a folder, no permission) is exit 1 with `phrone: cannot list fixtures: <error>`.
- **`redact` write errors.** A copy that already exists gives `phrone: <path> exists, left as it is`; any other write error (for example `--to` does not exist) gives `phrone: <path>: <error>` and never says "exists". Both exit 1.
- **R9b's bound is inclusive.** A payload of exactly 2 × `MAX_BODY` bytes is read and mapped; one byte more is `too-large`.
- **Install never overwrites a settings file it cannot read.** A settings file (or symlink target) that exists but cannot be read — no permission, not a regular file (a FIFO), or larger than 4 MiB — is refused like R13's wrong types: nothing written, no backup, the file unchanged, reason on stderr, exit 1. Only a file that does not exist is created.
- **The 4 MiB bound is inclusive.** A settings file or `hooks.json` of exactly 4 MiB (4,194,304 bytes) is read whole; one byte more is unreadable (R14) or refused (install).
- **Pointer escapes (R1, RFC 6901).** Every `~` anywhere in a pointer must be followed by `0` or `1`: `/a~2`, `/a~` and `/abc~0~x` are invalid; `/a~0b~1c` is valid.

## 7. Tests that prove it

| Test (file) | Requirement |
|---|---|
| `core/tests/adapter.rs`: mapping parse accepts the R1 example; rejects each broken rule; every built-in parses | R1, R3 |
| `core/tests/adapter.rs`: source lists (first non-empty string; null / number / empty skipped; env); text verbatim (whitespace, Unicode, newlines) | R2 |
| `core/tests/adapter.rs`: each `Unread` reason in check order; partial session / project on error | R7, R8 |
| `core/tests/adapter.rs` (proptest): extra random fields anywhere never change the result | R9 |
| `core/tests/adapter.rs`: capture mode full / owner_only / unknown | R4 |
| `core/tests/hookcfg.rs`: `command` quoting and refusal; `program`; `ensure` adds, is idempotent, keeps other values, refuses wrong types; `stale`; `present`; records replace by host + settings | R13, R14 |
| `cli/tests/hook.rs` (binary): exit 0 and empty stdout for every R17 synthetic fixture and for bad command lines; spool entry or loss mark as expected; nothing under `fixtures/` without the flag | R5–R8, R11 |
| `cli/tests/fixtures.rs`: record format, modes, unsafe folder, the 200 cap, failure never changes the turn; redact markers, event kept, env redacted, non-JSON, never overwrite, exit codes | R11, R12 |
| `cli/tests/hooks.rs` (temp home, temp settings): install into missing / empty / existing settings, backup, mode kept, twice changes nothing, refusals, record; check ok / missing / changed / unreadable, exit codes | R13, R14 |
| `daemon/tests/hooks_check.rs`: health `hooks` after start for each state, damaged `hooks.json`, no records; health `capture` | R15, R16 |
| `tests/adapters/claude_code.rs`: each fixture against its `.expect.json` through `adapter::read`; the binary run of R17 is in `cli/tests/hook.rs` | R17 |
| `tests/adapters/owner_only.rs`: owner turns of `test-owner-only` through `adapter::read`, `phrone_cli::capture` and `start_unbound`; capture `owner_only`; chain verifies | R18 |
| `cli/tests/hook.rs`: bench through the `phrone` binary (with and without recording) against the `hook` budget; only the `phrone` package's tests can spawn its binary, as for D2's budget test | R10 |
| S15 via `harness/src/steps.rs` | R18 |

Mutation testing (tier 1, decisions 047, 050): `core/src/adapter.rs`, `core/src/hookcfg.rs`, `cli/src/hook.rs`, `cli/src/fixtures.rs`, `cli/src/hooks.rs`, and the changed lines in `daemon/`.

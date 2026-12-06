# D3 — Requirements (host mapping files, `phrone hook`, fixtures, hook install and check)

**Status of this file:** 2026-12-04. Scope set by decision 058 (owner, at this spec step).

**Tier:** 1. D3 decides which words enter the turn log as the owner's (threat model T3, T14) and writes into the owner's host settings.

**Serves:**
- scenario **S15** (a host that does not pass the agent's reply: the session is labelled `owner_only` and the owner's approval is still captured), protected; this item makes it active, which changes only its `Status:` line and needs the owner's unlock;
- decision 033 §1 (prompt in, reply out, verbatim), §2 (an adapter reads only what the hook passes), §3 (never host-internal storage), §4 (an adapter is a mapping file: hook, text, session, project), §5 (`owner_only` shown, no workaround), and its consequence (adapters record their first real payloads, `--record-fixtures`; `owner_only` detected automatically);
- decision 034 §3 (hooks never block or fail a session) and §4 (every turn carries host, session, project);
- decision 040 (a lost turn is never silent: one stderr line and a loss mark, counted in health);
- decision 049 (a derived label is computed, not stored as an event);
- decision 051 §5 and threat **T3** (detect removed or changed hooks: at start, check the host's hook settings and the shim's binary hash; warn, never block);
- decision 053 §1 (the host checks, hook install and `owner_only` are D3's);
- decision 058 (Claude Code only; cross-check in D3c; redacted fixtures; CLI install; no permission flow; S15 active);
- harness spec §3 (L2 adapter contracts: text exact, host / session / project mapped, `owner_only` when the reply is missing, unknown fields ignored, malformed input never crashes or blocks, exit 0; a host change means a new fixture and a new mapping, never core code);
- the D2 requirements this item reuses unchanged: R2 (exit 0, nothing on stdout), R3–R7 (checks, delivery, spool, loss marks), R8 (hook budget, `harness/src/bench.rs` `hook`).

**Source for host formats:** `docs/sources/host-hooks-2026-12-04.md` (Claude Code hooks docs, read 2026-12-04). Only fields named there are used.

## 1. Words used here
- **Home**, **spool**, **stored**, **lost**, **loss mark**: as in specs/D2 §1.
- **Payload:** the bytes a host writes to the hook command's stdin.
- **Mapping:** one JSON file per host (§2) saying how a payload becomes a turn.
- **Built-in mapping:** a mapping file in `adapters/` compiled into the `phrone` and `phroned` binaries. D3 ships one: `adapters/claude-code.json`.
- **Install record:** an entry in `<home>/hooks.json` written by `phrone hooks install` (R12).

## 2. Mapping files

**R1, the format.** A mapping is a JSON object:
```json
{
  "v": 1,
  "host": "claude-code",
  "event": "/hook_event_name",
  "session": ["/session_id"],
  "project": ["env:CLAUDE_PROJECT_DIR", "/cwd"],
  "events": {
    "UserPromptSubmit": { "role": "owner", "text": ["/prompt"] },
    "Stop":             { "role": "agent", "text": ["/last_assistant_message"] }
  }
}
```
- `v` is 1. `host` is non-empty and has no `:` (api-v0 §4.10).
- `event` is one JSON pointer (RFC 6901) to the field naming the event.
- `session`, `project` and each event's `text` are non-empty lists of **sources**. A source is a JSON pointer (starts with `/`) or `env:<NAME>` (an environment variable of the hook process).
- `events` maps event names to a role, `owner` or `agent`. At most one event per role.
- Any other key, a wrong type or a broken pointer makes the mapping invalid. Every built-in mapping is valid (a test loads each one).

**R2, resolving a source list.** The value of a source list is the first source that gives a **string that is not empty**. A pointer to a missing field, `null`, a number, an object or an empty string gives nothing, and the next source is tried. No source giving a string means the list has no value. A text value is used verbatim: never trimmed, normalised or changed.

**R3, the Claude Code mapping** (`adapters/claude-code.json`) is exactly the example of R1. Its fields come from the source file: `prompt` on `UserPromptSubmit`, `last_assistant_message` on `Stop`, `session_id`, `cwd`, `CLAUDE_PROJECT_DIR`, `hook_event_name`.

**R4, `owner_only` is derived** (033 §5, 049, 058). A host whose mapping has no `agent` event is `owner_only`; every session of it is `owner_only`. A host with an `agent` event is `full`. No event is written for this. A host with no built-in mapping (for example one used through `phrone turn` directly) is `unknown`.

## 3. `phrone hook`

**R5, the command.** `phrone hook --host <h> [--home <dir>] [--record-fixtures]` reads the payload from stdin with D2's bound (1 s, `stdin-timeout`, decision 054 §2), applies the built-in mapping of `<h>`, and then follows exactly D2's path for the turn it builds: checks (D2 R4), one delivery try within the deadline (R5), spool (R6), loss (R7). The turn's `host` is the mapping's `host`, `role` the event's role, `text` the text value, `session_id` and `project` the values of their lists; `turn_id` and `occurred_at` are made as `phrone turn` makes them. Home is found as in D2 R1.

**R6, never fails the session** (034 §3, D2 R2). Whatever the payload, `phrone hook` exits 0 and writes nothing to stdout (Claude Code adds hook stdout to the agent's context). When nothing is stored or spooled it writes exactly one stderr line starting `phrone:` that names the reason. A wrong command line (unknown flag, no `--host`, a host with no built-in mapping) is reported the same way, exit 0.

**R7, a payload the mapping cannot read is a loss, never silent** (040). The turn is lost with reason `unmapped:<what>`, a D2 loss mark is written, and health counts it under that reason, when:
- the payload is not UTF-8 or not a JSON object (`unmapped:not-json`);
- the event pointer gives no string (`unmapped:no-event`);
- the event is not in `events` (`unmapped:unknown-event`);
- `session` has no value (`unmapped:no-session`), `project` has no value (`unmapped:no-project`), or an owner event's `text` has no value (`unmapped:no-text`).

The loss mark holds the reason, host, role and the session and project when known (empty strings otherwise) and `occurred_at`, never any text from the payload.

**R8, an agent event without its reply** is lost with reason `no-reply` (mark and stderr line as R7). This means a `full` host stopped sending the reply (for example a Claude Code version without `last_assistant_message`); health shows it.

**R9, unknown fields are ignored** (harness §3). Fields of the payload no source names never change the result. A payload of any size up to D2's limits, any nesting, and any extra fields gives the same turn as the same payload without them.

**R9b, payload size.** `phrone hook` reads at most 2 × `MAX_BODY` bytes of payload (the JSON escaping and the host's other fields come on top of the text); a longer payload is lost as `too-large`. The text itself stays bounded by D2 R4 (`MAX_BODY`). (Review L5.)

**R10, time budget** (D2 R8, 037). `phrone hook` with the daemon down, from spawn to exit, stays within the `hook` budget of `harness/src/bench.rs` (p99 ≤ 50 ms over 200 runs of the test build), with and without `--record-fixtures`.

## 4. Fixtures

**R11, recording** (033, 058 §3). With `--record-fixtures`, `phrone hook` first writes the payload to `<home>/fixtures/<host>/<nanoseconds, 20 digits>.json`, then handles the turn as R5. The file is a JSON object `{"v": 1, "host", "recorded_at", "stdin", "env"}`: `stdin` the payload as a string (bytes that are not UTF-8 replaced by U+FFFD, and then `"stdin_utf8": false` is added), `env` an object with each `env:<NAME>` the mapping names and its value (absent variables left out).
- The folder is created 0700 and the file 0600 (written to a temporary name, then renamed). An existing folder that is not 0700 or not the owner's is unsafe: nothing is recorded.
- At most 200 fixture files per host: past that nothing is recorded.
- Recording never changes the turn's outcome. A recording that fails or is skipped writes one stderr line starting `phrone: fixture` and the turn goes on as R5.
- Without the flag nothing is written under `<home>/fixtures/`.

**R12, redacting.** `phrone fixtures redact --host <h> --to <dir> [--home <dir>]` reads every fixture of `<home>/fixtures/<h>/` and writes a redacted copy with the same file name into `<dir>`:
- In the parsed payload, every string value is replaced by `"redacted-<n>"`, `n` counting from 1 depth-first, object keys in sorted order (the order serde_json keeps; design §3), except the value at the mapping's `event` pointer, which is kept and takes no number, and empty strings, which are kept (they hold no words; R17 needs one). Object keys, numbers, booleans and `null` are kept. The redacted payload is written back into `stdin` as a JSON string, so the copy keeps R11's format.
- Every `env` value is replaced the same way, continuing the count.
- A payload that is not JSON is replaced whole by `"redacted-0"` and `"stdin_json": false` is added.
- `recorded_at` is kept; nothing else of the original remains.
- It never overwrites: a file that already exists in `<dir>` is left as it is and named on stderr; the command then exits 1. It prints one line per file written. Without fixtures it prints, on stdout, that there are none and exits 0.

## 5. Hook install and check

**R13, install** (058 §4). `phrone hooks install --host claude-code [--settings <path>] [--home <dir>] [--record-fixtures]` with the settings file default `$HOME/.claude/settings.json`:
- For each event of the mapping (`UserPromptSubmit`, `Stop`) it makes sure `hooks.<Event>` holds the group `{"hooks": [{"type": "command", "command": C, "timeout": 10}]}`, where `C` is the absolute path of the running `phrone` (quoted with `'` when it holds a character other than letters, digits, `/`, `.`, `_`, `-`; a path holding `'` or a control character is refused, exit 1, nothing written), then ` hook --host claude-code`, then ` --home <home>` when `--home` was given or the home came from `PHRONE_HOME` (decision 059 §2; the home path quoted and refused by the same rule), then ` --record-fixtures` when given.
- When every group is already there, nothing is written and it says so (running it twice changes nothing). A group whose command is ours but whose other values the owner changed (for example the timeout) counts as there and is left as it is.
- A settings path that is a symlink is resolved to its final target, and that file is edited; the link stays (decision 059 §1). Below, "the settings file" is that target.
- Before writing, the existing file is copied to `<settings>.phrone-backup-<nanoseconds, 20 digits>` (same mode). The new file is written to a temporary name in the same folder and renamed, keeping the file's mode. A missing settings file is created with mode 0600 (its folder 0700 if created).
- A settings file that is not a JSON object, or whose `hooks` or `hooks.<Event>` has the wrong type, is refused: nothing is written, the reason goes to stderr, exit 1.
- Every other key and entry is kept with the same value; key order and formatting may change (written pretty-printed, keys sorted). The design states why.
- It adds or replaces the install record `{host, settings, command}` (settings as an absolute path) in `<home>/hooks.json` (0600, temporary name then rename; the record for the same host and settings path is replaced).
- Other groups of a phrone hook for the same host with a different command (an older path) are left in place and reported on stdout as `changed`, for the owner to remove; the line says that until then every turn is captured twice (review L6).

**R14, the check** (051 §5, T3). `phrone hooks check [--home <dir>]` gives, for each install record, one state per event:
- `ok`: `hooks.<Event>` of the settings file holds a hook with exactly the recorded command, and the program of that command is a regular file whose SHA-256 equals the expected shim's;
- `missing`: no hook with exactly the recorded command;
- `changed`: the command is there but its program is missing or its SHA-256 differs;
- `unreadable`: the settings file cannot be read (a file that no longer exists included), is not a regular file (a FIFO or a device, also behind a symlink), is larger than 4 MiB, or is not valid (R13's types). Reading never blocks (review M1).

The command prints, on stdout, one line per record and event and exits 0 when every state is `ok`, 1 otherwise. For `phrone hooks check` the expected shim is the running `phrone` binary. No install record: it says so and exits 0.

**R15, the check at daemon start.** When `phroned` starts it runs R14's check for every install record in `<home>/hooks.json`, with the expected shim it already uses (decision 052 Q2: `phrone` next to `phroned`; none known gives `changed`). Health shows `hooks`: a list of `{host, settings, event, state}`, empty without records. A damaged `hooks.json` (also one that is not a regular file or is larger than 4 MiB) gives one entry with state `unreadable` and host `*`. The check never blocks the start: no file it reads can make it wait (review M1). Nothing is blocked or changed; the daemon starts as before (051 §5). The check runs at start only.

**R16, capture mode in health.** Health shows `capture`: an object mapping each host that has turns in `turns.db` to `full`, `owner_only` or `unknown` (R4).

## 6. Contract tests and scenario

**R17, L2 adapter contracts** (harness §3). For every fixture in `tests/adapters/fixtures/<host>/` (a `.json` file in R11's format, redacted) there is a sidecar `<name>.expect.json`: either `{"role", "text", "session_id", "project"}` or `{"lost": "<reason>"}`. A test runs each fixture through the mapping (and, for at least one per host, through the `phrone` binary with the daemon down, checking exit 0, empty stdout and the spool entry or loss mark). Until real payloads are recorded, D3 ships fixtures built from the docs, named `synthetic-*.json`, covering: a prompt; a reply; a prompt with extra unknown fields; a missing `CLAUDE_PROJECT_DIR` (project from `cwd`); a `Stop` without `last_assistant_message` (`no-reply`); an unknown event; not JSON; an empty prompt (`unmapped:no-text`).

**R18, S15 active.** The scenario runner's steps for S15 (in `harness/src/steps.rs`, not protected) use a test-only mapping with no `agent` event (host `test-owner-only`, loaded through the `testing` feature): a session's owner turns, including the words of an approval, go through `phrone hook`'s code and the real daemon (`start_unbound`); every owner turn is stored with its text, the session's capture mode is `owner_only`, and the chain verifies (I1). Its `Status:` line changes from `pending(D3 host adapters)` to active (owner's unlock).

## 7. Out of scope
- Hooks switched off by other settings (`disableAllHooks`, a very low timeout): D3d (decision 059 §3).
- Known limits from the review, accepted: a change made to the settings file in the milliseconds between install's read and write is kept only in the backup; two concurrent installs may drop each other's record; the hook command holds the canonical path of `phrone` (a package manager upgrade that moves it shows as `changed`); two spellings of one settings path give two records.
- Kiro (D3k) and Antigravity (D3g) mappings (decision 058 §1).
- The transcript cross-check that upgrades a spooled turn (D3c, 058 §2). Spooled turns stay `unverified`.
- The Claude Code permission flow (api-v0 §6), with R1 and K1 (058 §5).
- Mapping files read from disk at run time (overrides); `phrone hooks uninstall`; project-level or managed settings; Windows.
- Telling apart `UserPromptSubmit` turns that Claude Code starts by itself (the docs say it fires on those too) from the owner's: noted for D3c; until then they are captured like any prompt.
- Reading any host-internal storage, transcripts included (033 §3).

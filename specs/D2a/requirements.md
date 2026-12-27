# D2a — Requirements

**Tier 1.** This item touches the ledger and is named in the threat model (T2).

**Serves:**
- Threat T2: a same-user agent edits history and recomputes the whole chain. See `docs/security/threat-model.md`.
- Decision 026: the integrity claim is "history the agent changes is detectable once anchored", and anchoring is pulled into Phase 1.
- Decision 051 §4: anchoring is its own item after D2.
- Decision 069: the anchor lives in a root-owned, append-only log written by a privileged helper. A short head fingerprint goes alongside it. The anchor is written on every daemon start and every 15 minutes while the head has moved. macOS comes first.
- Decision 052: `unsafe` is allowed only in `phrone-sys`. Peer uid comes from `nix`.
- Invariant I1: the hash chain verifies from the stored bytes (specs/C1).
- Decision 005: events are never updated or deleted, so `hash_at(seq)` is stable (triggers in `core/src/store.rs`).
- Decision 074: no `anchor.published` events from the local helper; read route `GET /v0/anchor`; replaced binaries a stated limit in T2.
- Decision 070: long writer work runs in slices with turns served between them.

**Words used here:**
- **Store:** one hash-chained db: `global.db`, `turns.db` or a project db. Each store has an id `st_` + UUIDv7 (`Store::store_id`).
- **Head:** a pair `(seq, SHA-256 of the event at seq)` for the store's last event.
- **Anchor entry:** one line in the anchor log, `(time, store, seq, head)`.
- **Helper:** `phrone-anchord`, the new privileged binary.

## User-visible behaviour

### Helper (`phrone-anchord`, new crate `anchor/`)

**R1:** WHEN the helper receives a well-formed request `anchor v1 <store> <seq> <head>\n` from a peer whose uid is the configured owner uid, THEN:
- it appends exactly one line `<unix-seconds> <store> <seq> <head>\n` to the anchor log;
- the time comes from the helper's own clock, never from the request;
- it replies `ok\n`.

**R2:** WHEN a request is malformed, THEN the helper appends nothing and replies `error <reason>\n`. Malformed means any of these:
- wrong verb or version;
- a store that is not `st_` followed by 36 lowercase UUID characters;
- seq that is 0, not decimal, or above u64;
- a head that is not 64 lowercase hex characters;
- extra fields;
- a line longer than 160 bytes;
- no newline within 2 seconds.

**R3:** WHEN the peer's uid is not the owner uid, THEN the helper appends nothing and closes the connection without reading the request.

**R4:** The helper handles exactly one request per connection. It never reads, truncates, rewrites or deletes the log. It never reads any Phrone store. It makes no network call.

**R5:** WHEN the helper creates the log, THEN:
- the log is root:wheel with mode 0644;
- the log directory is root:wheel with mode 0755;
- the log gets the system append-only flag (`SF_APPEND`, `chflags sappnd`).

WHEN the log already exists without that flag, THEN the helper sets the flag before accepting any request. WHEN the flag cannot be set, for example because the helper is not root, THEN the helper exits non-zero with a message and serves nothing.

**R6:** WHEN the helper is not running as euid 0, THEN it exits non-zero, saying so, before it binds anything.

**R7:** WHEN run as `phrone-anchord --print-plist --owner-uid <N>`, THEN the helper prints the launchd plist. The plist has:
- label `dev.phrone.anchor`;
- program `/Library/PrivilegedHelperTools/phrone-anchord`;
- the arguments for the owner uid, the socket `/var/run/phrone-anchor.sock` and the log `/Library/Application Support/Phrone/anchors/anchors.log`;
- `RunAtLoad` and `KeepAlive`.

This mode needs no root and writes nothing.

**R8:** On start, the helper removes a stale socket at its socket path. Its directory `/var/run` is root-only. It then binds, sets the socket's owner to the owner uid with mode 0600, and serves.

### Install (owner-run, admin password)

**R9:** `scripts/anchor-helper.sh install` is run by the owner with `sudo`. It:
- copies the built `phrone-anchord` to `/Library/PrivilegedHelperTools/` as root:wheel 0755;
- writes the plist from R7 to `/Library/LaunchDaemons/dev.phrone.anchor.plist` as root:wheel 0644;
- loads the plist with `launchctl bootstrap system`.

`uninstall` unloads the helper and removes the binary and the plist. It keeps the log and prints its path.

### Daemon (`phroned`)

**R10:** WHEN the daemon starts and its stores are open, THEN it sends the head of every store with at least one event to the helper.

**R11:** Every anchor interval, the daemon sends the head of each store whose head differs from that store's last acknowledged anchor. The interval is 15 minutes, settable in `Config` for tests only. Unchanged stores send nothing.

**R12:** WHEN the helper cannot be reached (no socket, refused, timeout), or replies `error`, THEN:
- the daemon keeps working;
- it records the state;
- it retries at the next interval.

Health shows `anchor.state` as one of:
- `off` (the daemon was started without anchor settings: tests and embedded use; `phroned`'s main always sets them on macOS, so a test daemon never reaches the owner's real helper or log)
- `ok`
- `missing` (the helper is not installed or not running)
- `error <reason>`
- `mismatch`
- `unsupported` (not macOS)

It also shows the time of the last acknowledged anchor.

**R13 (check):** WHEN the daemon starts, and after each interval, it reads the anchor log (world-readable) and checks every entry whose store is one of its open stores. An entry is good when `hash_at(seq)` of that store equals the entry's head. Otherwise:
- **mismatch:** a different hash at seq;
- **missing event:** nothing at seq, for example a truncated chain.

Any mismatch or missing event sets `anchor.state = mismatch`. Health then lists the store, the seq, and the entry time of the first three, plus a count.

The state stays `mismatch` until the daemon restarts on a store that checks clean. Entries never leave the root-owned log, so a rewritten store keeps failing.

**R14:** Entries for stores the daemon does not have open are counted as `other_stores`, not flagged. A deleted project leaves such entries.

WHEN a line in the log is malformed, THEN it counts as `bad_lines` and makes the state `error`. Only the helper writes that log, so a bad line means something is wrong.

**R15:** The anchoring and the check never hold the writer for more than one slice of at most 500 entries (one `hash_at` each) at a time; waiting turns are served between slices (decision 070). Turns and API calls go on while the helper is down or slow. The helper connection has a 2-second timeout.

### Fingerprint (decision 069 §2, CLI now)

**R16:** `phrone anchor` prints, for each store:
- its id;
- its head seq;
- a short fingerprint: the first 8 bytes of the head hash as four groups of 4 lowercase hex characters, for example `3f2a-91bc-0d44-e7a1`;
- the anchor state from health.

It reads `GET /v0/anchor` (decision 074 §2). It prints the anchor log path. It exits 0 when the state is ok, and non-zero for missing, error or mismatch.

**R17:** `phrone anchor verify <store> <seq> <fingerprint>` exits 0 and prints `match` when the fingerprint of `hash_at(seq)` equals the given one. Otherwise it exits 1 and prints `no match`, or `no event`. This is how the owner, acting as the anchor, checks a fingerprint they wrote down.

### Platforms

**R18:** On non-macOS builds:
- the daemon reports `anchor.state = unsupported` and sends nothing;
- the helper's `--print-plist` still works;
- serving exits with "macOS only for now" (decision 069 §5).

## Out of scope
- **Writing the fingerprint into the key-backup folder (069 §2).** The folder comes from C2c, which is not built yet; it waits on Y31. A follow-up item D2c, after C2c, does it. Until then, the fingerprint is shown by the CLI only.
- **A remote anchor** (069 §3, "later").
- **Linux through systemd, and Windows** (069 §5).
- **UI.** Decision 069 says "CLI now, UI later".
- **Stopping writes or refusing to start on a mismatch.** Decision 026 promises detection, not prevention.
- **Signing the anchor entries.** The signing key is a separate 026 mitigation.

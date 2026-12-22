# V1 — Requirements (read-only decisions view)

**Serves:** decision 067 (this item), 061 §1 (the daemon runs extraction; candidates in project stores and `global.db`), 052 (caller identity by executable hash), 065 (every write stays on the owner route), 064 and 040 (nothing left out silently), 057 §1 (agent text is untrusted, T5), 060 §4 (CLI first). Threats T11 and T16 (a same-user agent reading content): accepted for reads by 067; see R9. No scenario changes; S14 (review) stays with R1a.

**Tier 1** (reads the ledger and its keys; the threat model names it): every gate, mutation run included.

## Terms
- **Candidate:** a `decision.proposed` event written by extraction (specs/E1a R10). Its `origin` is in clear; its content (statement, approval, source) is encrypted under the decision's key.
- **Open store:** `global.db` or a registered project store that the daemon opened at start (D1 R17, E1a R12).

## 1. The route
**R1, route.** `GET /v0/decisions` (api-v0 §4.2 `decisions.query`) moves from `NOT_IN_SUBSET` to `SHIPS`, with only the filters below. It reads; it writes no event, changes no head, and saves nothing (no `projects.toml` save).

**R2, caller.** As `POST /v0/extract` (E1a R11): the caller's executable hash must equal the daemon's expected shim. Otherwise `403 forbidden` and nothing is read. With no expected shim known, every call is refused.

**R3, query.** Parameters in the query string, each at most once, percent-decoded (UTF-8):
- `origin`: `owner_approved_proposal` (default when absent) or `all`.
- `from`: an RFC 3339 UTC time (`…Z`, the form E1a reads); only candidates recorded at or after it.
- `project`: an absolute directory; only candidates in that project's store. `project=global` selects `global.db` only.
- `host`: only candidates whose `source.host` equals it.
- `limit`: 1 to 1000, default 100.
- Any other parameter, a repeated one, a bad value, or bad percent-encoding is `400 invalid-field` naming the parameter. A body is ignored.

**R4, what is listed.** Every candidate in every open store that passes the filters, newest first (by `recorded_at`, then store order), at most `limit`. Only candidates with `content.extractor == "rules-v1"` are listed (other `decision.proposed` events are not extraction output).

**R5, the answer.** `200`:
```json
{"decisions": [
   {"id": "<decision object id>",
    "store": "global" | "<project directory>",
    "recorded_at": "<rfc3339>",
    "origin": "owner_approved_proposal" | "assistant_only",
    "state": "<the decision's lifecycle state from the store's objects>",
    "statement": "...",
    "approval": {"quote": ..., "certainty": ..., "observed": ..., "added_after_approval": [...]},
    "source": {"host": "...", "session_id": "...", "proposal_turn": "...", "reply_turn": ..., "item": n}}],
 "more": true | false,
 "left_out": {"forgotten": n, "unreadable": n},
 "stores_not_open": ["global" | "<project directory>", ...]}
```
- `approval` and `source` are the candidate's content as stored (E1a R10), unchanged.
- `more`: more candidates passed the filters than `limit`.

**R6, not silent (040, 064).**
- A candidate whose content was forgotten is not listed; it is counted in `left_out.forgotten` when it passes the filters that can be read in clear (`origin`, `from`, store).
- A candidate whose content cannot be decrypted or parsed, or lacks `statement`, is not listed; it is counted in `left_out.unreadable` likewise. The daemon logs its sequence number.
- A store that is not open is named in `stores_not_open` (when the `project` filter does not exclude it); the answer is still `200`.

**R7, the writer thread.** The read runs as a job on the writer thread, as extraction does, so it never sees half of a write. Since V1b (decision 070) it runs in slices of at most 500 examined events; the jobs waiting in the queue are served between slices, and its answer is as of the sequence numbers pinned at its start (specs/V1b R1–R3).

## 2. The CLI
**R8, `phrone decisions`.** `phrone decisions [--all] [--since <when>] [--project <dir>] [--host <h>] [--limit <n>] [--json] [--home <dir>]`:
- `--since`: `<n>d` or `<n>h` (n 1 to 3650 days, 1 to 87600 hours), counted back from the CLI's clock, or an RFC 3339 UTC time; sent as `from`.
- `--project <dir>`: made absolute against the working directory; `--project global` passes through.
- `--all` sends `origin=all`. `--limit` 1 to 1000.
- 30 s deadline over `<home>/run/phrone.sock`, as `phrone extract`.
- `--json`: prints the daemon's answer, as received, on stdout.
- Otherwise, text on stdout. Per decision, oldest last (the answer's order):
  ```
  2026-12-10 14:02 UTC  approved (clear)  claude-code  <store>
    Decision: <statement>
    You said: "<approval.quote>"
    Also done after approval: <each added_after_approval, one per line>
    Session <session_id>, turn <proposal_turn>
  ```
  `approved (<certainty>)` for `owner_approved_proposal`, plus `, not observed` when `approval.observed` is false; `assistant only` otherwise, and no "You said" line. A blank line between decisions.
- Then a footer: `<n> decisions` and, when they apply, `(more: raise --limit)`, `<n> forgotten and <n> unreadable left out`, `stores not open: <list>`. `0 decisions` when the list is empty.
- Exit 0 on `200`; exit 1 with `phrone: decisions: <reason>` on stderr when the daemon cannot be reached or answers otherwise; exit 2 on a usage error.

**R9, terminal safety (T5, 057 §1).** Statement, quote and added sentences are agent or owner text. In the text form every control character (C0, DEL, C1, including ESC) is replaced with `?` before printing, except that a line break inside a field becomes a line break plus the field's indent. Host, session, turn ids and store are printed the same way. `--json` prints the answer with every DEL, C1 and other control character outside JSON whitespace written as a `\u` escape: the same JSON, no raw control character (review M2; JSON itself escapes only U+0000–U+001F).

## 3. Documents
**R10.** `spec/api-v0.md` §4.2 notes the V1 subset of `decisions.query` (filters, answer, caller check). The threat model's T11 and T16 rows note that decisions are readable through the verified `phrone` binary by any same-user program (decision 067), read-only.

## Out of scope
- Turn text (decision 067 §3). Changing anything (R1a). Recall (K1).
- The other `decisions.query` filters of api-v0 §4.2, cursors and sort options.
- Mapping a `global.db` candidate back to its session's project directory: such candidates show `store: global`.

## Clarifications (after the test author's questions, before implementation)
- **C1 (R4/R6).** Readable content whose `extractor` is not `rules-v1` (or absent) is not a candidate: not listed, not counted, whatever else it holds. Content with `extractor: rules-v1` but no string `statement` is unreadable (R6). Content that is not a JSON object is unreadable.
- **C2 (R6).** Forgotten and unreadable candidates are counted by the clear filters only (`origin`, `from`, store); `host` does not apply to them.
- **C3 (R3).** `from` is `YYYY-MM-DDTHH:MM:SS[.f…]Z` (E1a design §2, "Times"; UTC `Z` only), compared as an instant. An absolute `project` that is not a registered project gives `200` with no decisions (and is not in `stores_not_open`). `+` is a literal `+`, not a space. Parameter names are percent-decoded too. An empty value (`host=`) is `400` for that parameter. An empty query (`/v0/decisions` or `/v0/decisions?`) means all defaults.
- **C4 (R4).** Ties on `recorded_at`: `global.db` first, then project stores in registry order, then store sequence, newest first.
- **C5 (R8).** Header time: `recorded_at` truncated to the minute, `YYYY-MM-DD HH:MM UTC`. Origin label: `approved (<certainty>)`, or `approved (<certainty>, not observed)` when `approval.observed` is false; `assistant only` otherwise. Fields separated by two spaces.
- **C6 (R8).** `Also done after approval: ` is printed only when the list is non-empty: the first sentence follows the label on its line (at 2 spaces), each further sentence on its own line at 4 spaces. (First written as "the label on its own line"; changed to the layout the test author's test reads from R8, before implementation finished.)
- **C7 (R8).** Footer: one line, parts joined by `; `: `<n> decision` / `<n> decisions`, then `(more: raise --limit)` when `more`, then `<f> forgotten and <u> unreadable left out` when either is above 0, then `stores not open: <a>, <b>` when non-empty.
- **C8 (R9).** Only `\n` is a line break. Every other control character (C0 including `\t` and `\r`, DEL, C1 including U+0085) becomes one `?`. After a line break inside a field, the next line starts at the field's block indent plus 2 spaces (4 for `Decision:` and `You said:`, 6 for an "Also done" sentence).
- **C9 (R9, review L7).** The header line and the `Session` line are one line each: a line break inside the host, store, session or turn id there becomes `?`, like any other control character.

## Review (one independent pass, read-only)
No high finding. Fixed test-first (regression tests in `daemon/tests/decisions.rs` and `cli/tests/decisions.rs`, section "review"):
- **M1:** 1000 decisions of the largest size extraction writes are about 40 MB, over the CLI's first 16 MiB cap; the cap is now 64 MiB.
- **M2:** `--json` printed DEL and C1 raw; now escaped (R9 above).
- **L3:** `project` through a symlink or with `..` gave a silent empty list; the CLI and the daemon now compare resolved paths.
- **L5:** a `decision.proposed` with no content at all was counted as forgotten; now it is not a candidate (C1).
- **L6:** tests added for both C4 tie rules.
- **L7:** C7's text matched to R8; C9 added.
Not changed, stated:
- **L4:** a registered store whose path is not `<dir>/.phrone/<db>` is skipped without being named. Extraction (`target_of`) makes the same assumption, and the registry only adds such paths (D3d). Unconfirmed whether another path can occur.
- **L8:** the read runs on the writer thread (R7): it loads every event of every open store and decrypts each candidate that passes the clear filters; a turn write waits meanwhile. Not measured. Follow-up V1b.
- **L9:** the 30 s deadline applies per read or write on the socket, not to the whole call, as in `phrone extract`. Follow-up V1b.

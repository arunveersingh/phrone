# V1 — Design

## Modules and interfaces
| Where | What |
|---|---|
| `daemon/src/api.rs` | `("GET", "/v0/decisions")` moves from `NOT_IN_SUBSET` to `SHIPS` (R1). |
| `daemon/src/decisions.rs` (new) | `parse_query(target) -> Result<Query, String>` (R3; the error names the parameter); `Query { all, from, project: Option<ProjectSel>, host, limit }`; percent-decoding by hand (no new crate). Pure, unit-tested. |
| `daemon/src/lib.rs` | the route: caller check first (R2, the same check as extract), then `parse_query`, then `Job::Decisions { query, reply }` to the writer; `200` JSON (R5). |
| `daemon/src/writer.rs` | `Job::Decisions`: for each open slot (global first, then projects; skipped when the `project` filter excludes it), read `store.stored()`, keep `decision.proposed` rows whose clear `origin` and header `recorded_at` pass the filters, read `store.content(seq)` (forgotten → `left_out.forgotten`; error, non-object, `extractor` ≠ `rules-v1` handled per R4/R6), filter on `source.host`, take `state` from `ledger.object(id)`. Sort newest first, cut at `limit`, set `more`. Slots not open → `stores_not_open`. No write, no registry save (R1, R7). |
| `cli/src/decisions.rs` (new), `cli/src/main.rs` | `phrone decisions` (R8): argument parsing, `--since` to `from`, the call (the same HTTP client as `phrone extract`, method GET), text rendering with R9's sanitising, footer, exit codes. `ADMIN_USAGE` grows. |
| `cli/src/lib.rs` | `read_answer_capped(s, max)`: the answer reader with a cap; `phrone decisions` reads up to 16 MiB (1000 decisions with quotes exceed the 64 KiB other answers use); other callers unchanged. |
| `core/src/extract.rs` | `pub fn utc_millis`: E1a's time parser made public for `from` (R3) and `--since` (R8). |
| `spec/api-v0.md`, `docs/security/threat-model.md` | R10. |

`R4`: a `decision.proposed` row whose content is readable but has another `extractor` is not listed and not counted (it is not a candidate). A row whose content is unreadable cannot be classified, so it counts as `unreadable` (R6).

## Data (tables / events touched)
Read only: `decision.proposed` events (header `recorded_at`, body `object_id`, `origin`) and their encrypted content in `global.db` and registered project stores. Nothing written.

## Failure modes and how they are handled
| What | Outcome |
|---|---|
| Caller is not the verified `phrone` | 403, nothing read |
| Bad query | 400 `invalid-field` naming the parameter |
| Store not open | named in `stores_not_open`, 200 |
| Forgotten content | counted `left_out.forgotten` |
| Undecryptable / malformed content | counted `left_out.unreadable`, seq logged |
| `stored()` of an open store fails | 500 `store-error`, as extract |
| Agent text with escape sequences | replaced in the text form (R9) |
| Daemon down | CLI exit 1 |

## Tests that prove it (test name → requirement)
- `daemon/src/decisions.rs` unit tests: every R3 rule (each parameter, default, bounds 1/1000/0/1001, repeats, unknown, bad percent-encoding, invalid UTF-8, `project=global`, relative project refused).
- `daemon/tests/decisions.rs`: caller check (R2); default origin, `all`, `from`, `project`, `host`, `limit` and `more` (R3–R5); order (R4); a non-`rules-v1` proposal not listed (R4); forgotten and unreadable counted (R6); a store not open named (R6); no write: event count and registry file unchanged after a call (R1); the answer shape (R5).
- `cli/tests/decisions.rs`: usage errors exit 2; `--since` forms; text form lines for approved / uncertain / not observed / assistant only; footer variants; `--json` passes through; escape sequences replaced (R9); daemon down exits 1.
- api.rs route-table tests updated for the move (R1).

## Mutation runs
Changed lines and new modules: `daemon/src/decisions.rs`, `daemon/src/writer.rs`, `daemon/src/lib.rs`, `daemon/src/api.rs`, `cli/src/decisions.rs`, `cli/src/main.rs`.

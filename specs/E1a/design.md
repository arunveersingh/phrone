# E1a — Design

## 1. Modules
| Where | What |
|---|---|
| `core/src/extract.rs` (new) | the rules (R2–R10): `pub fn rules(turns: &[Turn], now: &str) -> Extracted` (`now` RFC 3339 UTC); the file names no file, env, clock, store or socket API (R1, a source check), a pure function; `Turn { turn_id, role, standing, text, recorded_at }`; `Candidate { origin, content: Value, proposal_turn, item }` (`origin` displays as its wire name; `content.source` has no host or session id: the writer adds them); `Extracted { candidates, proposals, waiting }` |
| `core/src/provider.rs` (new) | R17: `pub enum Mode { None }` (E1b and E1c add variants); `pub trait Provider { fn complete(&self, prompt: &str) -> Result<String, ProviderError>; }`. Mode none builds no provider. |
| `core/src/turnlog.rs` | `StoredTurn.recorded_at`, taken from the event header; `TurnLog::sessions()` gives every `(host, session_id)` with at least one turn; `TurnLog::session_turns(host, session)` gives turns in store order, without forgotten turns (R14). `turns()` is unchanged. |
| `daemon/src/writer.rs` | `Job::Extract { filter, reply }`. On the writer thread it reads sessions from `turns.db` (whose content it can decrypt), runs `rules`, chooses the store (R12), and writes `Write::DecisionProposed` through that store's `Ledger` (R10). It uses R13's index. |
| `daemon/src/lib.rs`, `api.rs` | the `POST /v0/extract` route, with the caller check (R11) and body parsing; health `extract` (R16). `SHIPS` grows by the route. |
| `cli/src/main.rs`, `cli/src/extract.rs` (new) | `phrone extract` (R15): the client speaks the same HTTP over the Unix socket as the turn shim, with a 30 s deadline. |
| `harness/src/eval.rs`, `harness/tests/eval_none.rs` (new) | R19–R21: transcript turns become `extract::Turn`, and the candidates become a T6 cassette. |
| `harness/src/steps.rs` | S8, S9, and S19 case 1 steps (R23). |
| `tests/extract/injection/*.json` (new) | R22 corpus: `{"turns": [{"role", "standing", "text"}], "expect": {...}}`. |

## 2. The rules, step by step
1. Walk the turns in order. For each agent turn, check for an R3 marker. Find its items (R4, R5 deferred until the reply is known).
2. Look for the reply: the next turn, if it is an owner turn. If the next turn is an agent turn, there is no reply. The proposal then ends as R6's "anything else" once an owner turn finally comes. If no owner turn ever comes, R9 applies.
3. Classify the reply (R6), then apply R5 and R8.
4. For an approval, collect the agent turns up to the next owner turn (R7).
5. Emit candidates in turn order, items in list order. The `item` index is the item's position in R4's list, before R5 selects among them, so it stays the same however the owner replied.

Sentence split (R4, R7): the text is split at `.`, `?`, `!` followed by a space or the end, and at every line break. Code blocks are skipped whole: markers inside them do not count (R22). As in CommonMark (review finding 5; round 2, finding 6): a fence is a line whose first non-space characters are 3 or more backticks or 3 or more tildes; the block closes at a line with a run of the same character at least as long, followed only by spaces or tabs. A fence line of the other character, a shorter run, or a run followed by an info string (```` ```rust ````) inside a block does not close it. An unclosed block runs to the end of the text.

### Limits set by the implementer
- **Times (R9).** `recorded_at` and `now` are read as `YYYY-MM-DDTHH:MM:SS[.f…]Z` (UTC, `Z` only, at least 20 characters). Month 1–12, day 1–31, hour 0–23, minute 0–59, second 0–60. A fraction keeps its first 3 digits (`.5` is 500 ms, `.123456` is 123 ms); a `.` with no digit is invalid. Any other form is unparsable, and an unparsable last turn or `now` never ends a session: the proposal waits. The difference is exact across day, month, year and leap-day boundaries (proleptic Gregorian days). A day that does not exist in its month (`2027-02-29`, `2026-11-31`) is read by day count, as the next month's first days (`2027-03-01`); the store never writes one. Second 60 is read as the next minute's second 0. A fraction is digits only. `(B) ` and `C) ` are letter lines too.
- **List prefixes (R4).** `N` is one or more ASCII digits (`1. `, `12) `, `100. `). The letter `x` of `(x) ` and `x) ` is one ASCII letter, compared case-insensitively; `(-) `, `(1) ` or `(é) ` is no list line.
- **Letter replies (R5).** A single-letter reply that names no letter line of a proposal that has letter lines is an uncertain approval of every item.
- **Sentences (R4, R7).** A sentence keeps its end mark: an addition reads `I added a backup job.`, not `I added a backup job`.

## 3. R13 index
The writer keeps a set of `(proposal_turn, item)` per store. It is built at the store's first extraction after start (not at open, so start stays fast) by decrypting the content of each `decision.proposed` whose `content.extractor` is `rules-v1`. In the decision log, the turn ids sit inside encrypted content. The index is rebuilt at start; nothing new is persisted.

## 4. The caller check
D1 gives each connection a peer identity: uid, pid, and the executable's hash. `POST /v0/turns` already uses the expected shim to set `human_observed`. `/v0/extract` requires `exe_hash == expected_shim`, with `expected_shim` set. Anything else gets `403 forbidden` (problem type `forbidden`), and nothing is enqueued.

## 5. Stores
The writer already opens `global.db` and the registered project stores read-only-by-convention (D1 writer.rs R7). E1a lifts that only for `Write::DecisionProposed` from the extract job; every other path stays as it was. A store that failed its check at start is not open, so R12 skips its sessions.

## 6. Failure modes
| What | Outcome |
|---|---|
| Caller is not `phrone` | 403, nothing done |
| Store not open | session skipped, counted in health, retried on the next run |
| Killed between a candidate append and the head save | `global.db`: the write was recorded as pending, so the next start takes it as the daemon's own (decision 063). A registered project store: reported `Ahead { 1 }` (re-review N1 keeps `pending` off project stores); accepted |
| Write fails mid-session (disk) | that session's remaining items are not written; the answer counts what was written; a re-run fills the rest (R13) |
| Forgotten turn | left out (R14) |
| A turn event that cannot be read | left out, sequence numbers logged, `unreadable_turns` in health (R14b, decision 064) |
| Daemon down | `phrone extract` exits 1, nothing done |

## 7. Tests that prove it
- `core/tests/extract.rs` (rules): every R3–R10 rule, with the boundaries 8 words, 300 characters, 20 items and 30 minutes.
- `core/tests/turnlog_sessions.rs`.
- `daemon/tests/extract.rs`: route, caller check, store choice, once, health.
- `cli/tests/extract.rs`.
- `harness/tests/eval_none.rs`: R20 and R21.
- `harness/tests/injection.rs`: R22.
- Steps for S8, S9 and S19 case 1.
- The no-network source check extended to `cli/src`.

## 8. Mutation runs
Changed lines and new modules: `core/src/extract.rs`, `core/src/turnlog.rs`, `core/src/provider.rs`, `daemon/src/writer.rs`, `daemon/src/lib.rs`, `daemon/src/api.rs`, `cli/src/extract.rs`, `cli/src/main.rs`. Cross-package survivors are re-run against the workspace with `--timeout` (D3's lesson).

## 9. Risks
- **The rules may fall short of the precision bar on G1 and G2.** If they do, E1a stops at R20 with the measured numbers and goes to the owner. Nothing is tuned to the golden sets in secret: any change to the R3–R7 word lists is a spec change, and the owner sees it.
- **The 8-word uncertain rule is crude.** It flags many replies as uncertain, by design, because uncertain is safe: the owner sees it at review.

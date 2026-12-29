# R1a — Design

## Modules
| Where | What |
|---|---|
| `core/src/review.rs` (new, pure over `&mut Ledger`) | `queue(&Ledger, store: &str) -> Vec<QueueItem>` (R1); `questions(&Ledger) -> Vec<QuestionItem>` (R2); `confirm(&mut Ledger, id, QuestionChoice, &Actors) -> Result<Confirmed, ReviewError>` with `QuestionChoice::{Existing(id), New(text)}` and `ReviewError::{Conflict{active}, NotProposed, OtherStore, Refused{written, reason}, Invalid(String)}` (R3, R4); `resolve(&mut Ledger, id, Choice::{Keep, Replace, Later}, against, QuestionChoice, &Actors)` (R4); `reject(&mut Ledger, &[id], &Actors) -> Vec<Result<..>>` (R5); `edit(&mut Ledger, id, statement, QuestionChoice, &Actors)` (R6); `forget_preview(&Ledger, id) -> Preview` and `forget(&mut Ledger, id, &Actors)` (R7, token handling is the daemon's). `Actors { owner: Value, phrone: Value }`. Each operation returns the seqs it wrote. |
| `core/src/extract.rs`, `daemon/src/writer.rs` | R8: the writer adds `once` (keyed fingerprint via `KeyRing::fingerprint(store_principal, "extract-once", proposal_turn‖0x00‖item)`) to each extracted `decision.proposed`; `rules_index` reads `once` first, else the decrypted source (pre-R1a candidates). The index holds fingerprints. |
| `sys/src/presence.rs` (new; macOS: objc2 crates) | `presence(reason, limit) -> Presence` (R9, R10). An `LAContext`, `canEvaluatePolicy_error` first; `evaluatePolicy_localizedReason_reply` with a `block2::RcBlock` that sends `(ok, error)` over a channel; `recv_timeout(limit)`, then `invalidate` on timeout. Other OS: `Unavailable`. |
| `daemon/src/owner.rs` (new) | The owner socket (R11–R15): listener thread on `run/owner.sock`, one thread per connection, line protocol (64 KiB cap), session state (purpose, opened, last request, started), limits (5 min idle, 60 min total; `testing` seam to shorten), one asking at a time (a mutex flag), token store for forget (random 128-bit, 120 s, single use; per session). The presence check goes through `trait Presence: Send + Sync`, real = `phrone_sys::presence`, fake under `testing` (`Running::set_presence(...)`). |
| `daemon/src/writer.rs` | `Job::Owner { op: OwnerOp, reply }`: runs `core::review` on the right store's `Ledger` with the registry head moved as for other writes (D1 R17, `write_ledger`'s bookkeeping, generalised to a sequence). R16: while a decisions read is open (`current.is_some()`), owner jobs that write wait in a queue served after the read answers (as a second read waits). Read-only owner ops (`queue`, `questions`, `preview`) are served between slices. |
| `daemon/src/lib.rs`, `health.rs` | Start the owner route when available; health `owner_route`. |
| `cli/src/review.rs` (new), `cli/src/main.rs` | `phrone review`, `phrone forget` (R18–R20). Interactive input through a trait so tests feed scripted answers. |
| `harness/src/steps*.rs` | S14 steps with the fake presence (R21). |
| `specs/R1a/owner-run.md` | R23's commands and what to record. |

## Why a line protocol on a second socket
The ordinary API is one request per HTTP connection (`Connection: close`). A review session needs one check for many requests (065 §1), so the owner route keeps its connection open. Newline-delimited JSON is the smallest framing that does that; HTTP keep-alive would add a parser path to the API server that the ordinary socket must never take. A separate socket keeps owner operations off the ordinary socket entirely (051 §1, 065 §1) and lets its file mode and existence (R11) say whether the route is on.

## Order and atomicity
The ledger appends one event per write; R3's sequence is not atomic. Every partial state is valid and visible (a confirmed question with no answer yet; a confirmed `answers` link to a decision still Proposed). Retrying the confirm with the created question finishes it (R3). This is the ledger's existing model; no transaction across events is added.

## Gate 6
- `unsafe`: only in `sys/src/presence.rs`, each block with `// SAFETY:` (052; clippy `undocumented_unsafe_blocks`).
- New dependencies (decision 066), macOS only, in `phrone-sys`: `objc2` 0.6.5, `block2` 0.6.2, `objc2-foundation` 0.3.2, `objc2-local-authentication` 0.3.2, and their own `objc2-encode` 4.1.0. *(As built: five crates, not seven. With default features off, `objc2-security` and `objc2-core-foundation` are not pulled in.)* cargo-deny: licences, bans, sources and advisories ok. `objc2-encode` was fetched from crates.io once.
- *(Found while fetching, fixed on main as its own commit 15329be, not in R1a: the refreshed index marks `serde` 1.0.229 yanked; bumped to 1.0.230, a patch with no new crate; deny, fmt, clippy and test gates passed on main.)*
- No network in tests.

## Tests that prove it (test → requirement)
- `core/tests/r1a_review.rs`: R1 order and forgotten items; R2; R3 existing and new (exact event kinds, order, provenances, actors); other-store refused; R4 conflict writes nothing, keep / replace / later; R5 batch with one refused; R6 edit (origin, source, original rejected after; conflict paths); R7 preview contents and forget; I4 never broken (a property test over random op sequences: at most one active answer per question).
- `daemon/tests/r1a_once.rs`: R8 forget a candidate, restart, extract → not proposed again; a pre-R1a candidate (no `once`) still counted.
- `sys` unit tests (non-macOS `Unavailable`; macOS: only that the function exists — the real check is owner-run).
- `daemon/tests/r1a_owner_route.rs` (fake presence): R11 no socket when unavailable, health; R12 purposes, reason strings, refusal closes, busy; R13 a second connection must pass its own check, review cannot forget, forget only its object; R14 idle and total limits (shortened seam); R15 framing, 64 KiB cap, unknown request; R16 an owner write waits for an open decisions read; R17 actors and provenance in the stored events; T4: no request on the ordinary socket changes the queue.
- `cli/tests/r1a_review.rs`: R18 scripted session (confirm, conflict, reject, edit, quit), the text before the check; R19 typed `forget`; R20.
- harness S14 steps (R21).

## Mutation
`core/src/review.rs`, the once-index change, `daemon/src/owner.rs`, the writer's owner job. `sys/src/presence.rs` is owner-run only (its mutants cannot be caught in CI; stated in mutation.md).

## As built: choices made during implementation (2026-12-22)
- **Where R18's queue size comes from.** Health gains `review_waiting`: the number of Proposed decisions in the open stores, counted from the fold's states (no decryption). The CLI reads it from `GET /v0/health` before opening the owner route. `GET /v0/decisions` was the first try, but it serves only the verified binary (V1 R6), and health already serves counts (turns, extract candidates) to any caller of the owner's uid. It is a count only, with no content. A second health key, `owner_route` (R11), was in the plan already.
- **No real presence check in a `testing` build (R22).** `Daemon::start` and `start_unbound` use `NoCheck("testing build: no presence check")` when the `testing` feature is on, so no test reaches LocalAuthentication, not even its availability probe. Tests that want the route pass a `FakePresence` (`start_with_presence`, `start_unbound_with_presence`). A release build has no `testing` (daemon/Cargo.toml, D1 R20) and uses `RealCheck`. Found when the availability probe in every `start_unbound` slowed start-up by over a second (a spool timing test failed); the probe also broke R22.
- **The writer's owner job** writes through `review::Sink`, which `Booked` implements over `write_ledger_as`: each event moves the registry head as every daemon write does (D1 R17). Write ops wait while a decisions read is open or waiting (R16); read-only ops (`queue`, `questions`, `preview`, and `statement`, the reason's text for R12) are served between slices.
- **Forget sessions** read the decision's statement before the check (`OwnerOp::Statement`) to build R12's reason; an unknown id answers `{"open": false}` without a check.
- **Bound-socket tests.** `r11_bound_socket_only_when_available` and `r11_bound_socket_serves` are `#[ignore = "pending(owner-run: needs socket bind)"]`: the sandbox refuses `UnixListener::bind` (EPERM), as for `daemon/tests/files.rs` and `lock.rs`. They are in owner-run.md.
- **Harness** enables `phroned`'s `testing` feature (an existing dependency, no new crate) for `FakePresence` in the S14 steps. The S14 steps run real extraction over two ended sessions (hosts `claude-code` and `kiro`), then confirm over the owner route.

## Independent review (2026-12-22): findings and fixes
No high-severity finding. Each fix has a regression test that failed first (`daemon/tests/r1a_owner_route.rs` `fix1_`…`fix5_`, the updated `r12_forget_reason_names_the_statement`, `core/tests/r1a_review.rs` `r6_edit_statement_is_trimmed_then_measured_and_stored`).
1. **Medium: decision text before the check.** The forget opening's `asking` line carried the statement's first 60 characters to any same-user caller before any check (V1 R6 serves decisions only to the verified binary). Fixed: the client gets `Phrone: forget decision`; the sheet's reason has control characters made spaces. R12 corrected (marked in requirements.md; owner OK 2026-12-22). The `open:false` answer for an unknown id still tells a caller that the id is not a decision in an open store; ids are random UUIDv7, so this is left as is.
2. **Medium/low: R11's "same checks as the API socket".** Owner connections now pass the uid check (unreadable credentials refused too) and share the API's connection cap (`MAX_CONNECTIONS`); refused connections close unread. The cap's path has no test of its own (64 threads); the uid path does.
3. **Low: limits were per read.** The idle limit is now a deadline for the whole line; writes time out with the idle limit. Both tested.
4. **Low: busy flag.** Cleared by a drop guard, so a panicking check cannot leave the route busy (tested with `Answer::Panic`). A client that hangs up during the check does not cancel it: the check runs to its answer or 120 s, and the owner sees the sheet. Not changed; recorded.
5. **Low: forget of a non-decision** is refused before any check (tested).
6. **Low: comment** in the writer's R16 arm corrected to the behaviour (a deferred write runs before a read that was only waiting; R16 holds).
7. **Low: workspace builds** turn `testing` on through the harness; documented in daemon/Cargo.toml (fails closed: no owner route).
8. **Low: edit statement** trimmed, then measured and stored trimmed (tested).
Not bugs (recorded): owner sessions end when the writer stops (their reply channel closes); `owner_route` says "on" under `start_unbound` though nothing is bound (tests only); the trait is `owner::Check` and the testing seam `start_with_presence`, not the names in the table above.

## Merge with main (2026-12-29): E1b's model candidates and R8
Taking in main (E1b, D2a) showed that R8's "and E1b's R11 when it lands" was not met: model candidates (`extractor: local-v1`) were written without `once`, and E1b's index was rebuilt from decrypted content, where a forgotten candidate is skipped. Forget a model candidate, restart, run local: it was proposed again. Regression tests first (`daemon/tests/r1a_once_model.rs`): `r8_model_candidate_carries_once_in_clear` and `r8_forgotten_model_candidate_not_proposed_again` failed (`"model_candidates":1` after the forget); `r8_pre_r1a_model_candidate_without_once_still_counts` passed before and after. Fix in `daemon/src/writer.rs`: a model candidate carries `once = HMAC(store secret, "extract-once-model" 0x00 proposal_turn)` in clear (its own field, so it never equals a rules key; one key per proposal turn, as E1b R11 counts); E1b's index reads `once` first and decrypts only model candidates without it. `proposed_by` is gone.

Independent review of this fix (2026-12-29): no high or medium finding. Keys confirmed domain-separated (`KeyRing::fingerprint` hashes `field || 0x00 || value`: `extract-once\0T\0I` against `extract-once-model\0T`). Low findings:
1. No test that several items of one new proposal turn are all written (E1b R11): added `r8_two_items_of_one_new_proposal_turn_are_both_written` (passes; it guards the read against the index from before the batch).
2. Stated limit, inherited from E1b R11: the key is per proposal turn, so if item 1 of turn P is written and item 2's write fails, item 2 is never written later (P already has a model candidate). R11's wording asks for exactly this.
3. Stated limit of R8: a candidate written before R1a has no `once`; if its content is forgotten it cannot be decrypted, so it is not in the index and can be proposed again. R8 promises the rule for candidates written from R1a on. No such candidate can exist in practice: forget ships with R1a.
Also: `r8_model_candidate_carries_once_in_clear` first held a check that the key does not contain the text `a1`; hex holds `a1` by chance (1 failure in 6 runs). Removed: `is_once` already admits only `hmac-sha256:` and 64 hex digits. Then 20 runs out of 20 passed.

## Owner-run results (2026-12-28, owner's Mac, release build)
1 to 4 and 6 pass; 5 not run (empty home); 7 pass with a corrected expectation: `phroned` has no signal handler (D1 design §6), so `kill` leaves both socket files; the next start, under the lock, removes them and binds fresh ones (`phroned: serving` at once). `Running::shutdown` is reached only from `stop()` (in-process tests, mutation.md table B). Follow-up D1s: stop cleanly on SIGTERM.


# R1a — Mutation results

**Verdict:** no unexplained surviving mutant. Of 332 mutants (run 1), plus 50 re-run against the gap tests (run 2):
- 34 real gaps were found (the 46 run-1 misses less table B's 12). All are now caught by new tests: core 4, daemon 10 new plus the existing R16 test made stricter, CLI 4.
- 2 timeouts are endless loops, confirmed alone (`owner.rs:178` `+`→`-`, `*` in `Conn::line`: the room is never positive, so the read never ends).
- 12 survivors are explained below: table B.

**Who wrote the gap tests.** I (the implementer) wrote them, not a separate test author as D2's were. Each one names its mutant. An independent reviewer read them against the mutants and the spec (2026-12-23): every test kills its mutant; findings fixed: a test that could return early now fails instead, the cap test waits for the 64 to be counted (no fixed sleep), an always-true assertion removed, `later` checks nothing is written, and the tests that pin wording or a variant the spec does not name say so. The `shutdown` row below was corrected.

## Run 1 (2026-12-22, about 5 h)
`cargo mutants --in-diff .worktrees/mut-r1a/r1a.diff -j 2 --timeout 300` over core/src, daemon/src and cli/src. `sys` (presence) is left out: its only behaviour is the real Touch ID, which is owner-run (owner-run.md step 6). The diff was taken at c57157c, before the review fixes.
Baseline: 1154 passed, 0 failed.

**332 mutants: 228 caught, 37 missed, 12 timeouts, 55 unviable.**

### The 12 timeouts, re-run alone (`-j 1 --timeout 900`; baseline alone 121 s)
- 2 hang again: `owner.rs:178` ×2 (caught, see above).
- 1 is caught: `cli review.rs:93` `Session::send` → `Ok(())` (the CLI then waits for an answer that never comes, and the test fails).
- 9 are **missed**, not hung: under `-j 2` the daemon suite took about 250 s against the 300 s limit. All 9 are in `writer.rs` (`OwnerOp::writes`, `Writer::serve`, `err`, `review_waiting` ×6, the edit's `owner_answer`). They are in table A.

## Run 2 (2026-12-23, 33 min)
The 46 run-1 misses, matched by file and description to the current code (50 mutants: some descriptions match more than one place after the review fixes), against the gap tests:
`cargo mutants --in-diff .worktrees/mut-r1a/r1a-2.diff --re ... -j 2 --timeout 600`. Baseline: 153 s.

**50 mutants: 36 caught, 14 missed.** Of the 14:
- `writer.rs:686` `delete !` was a further real gap. It is caught by `gap_r16_owner_write_waits_for_a_waiting_read` (50a8993); checked by hand, since run 2 had copied the tree before that test existed. The test fails with the mutant and passes without.
- `lib.rs:615` `+`→`*` in `serve_owner` was a further real gap. It is caught by `gap_owner_route_connection_cap` (ff4b90f); checked by hand the same way. This is also the test review finding 2 left open ("the cap path has no test").
- The other 12 are in table B.

## A. Real test gaps (34), now held

| Mutants | Behaviour now held | Test |
|---|---|---|
| core ledger 532, store 619 (fingerprint → constant) | the once-fingerprint is keyed, stable, and differs by value, field and store | `r8_fingerprint_is_keyed_stable_and_specific` |
| core review 305 (`reason`) | a refused write passes on the ledger's own refusal text | `r3_refused_reason_is_the_ledgers_text` |
| core review 327 (question kind guard) | a decision given as the question is `OtherStore`; nothing written | `r3_question_must_be_a_question` |
| core review 631, 632 (preview link filter) | the preview lists the decision's own links only; a proposed link is listed when its quote can be read | `r7_preview_lists_only_its_own_links` |
| daemon owner 73 (`NoCheck::available` → Ok) | a testing build without a fake says `off (testing build …)` | `gap_testing_build_without_a_fake_has_no_route` |
| daemon owner 400, 401 (`replace`, `later` arms) | both choices work over the route | `gap_resolve_replace_and_later_over_the_route` |
| daemon owner 446 (`!=`→`==`) | a forget session previews its own decision only | `gap_forget_preview_names_only_its_own_decision` |
| daemon owner 195 ×2 (`>`→`>=`, `==`) | a line of exactly 64 KiB whose newline comes later is accepted | `gap_exactly_max_line_with_a_late_newline_is_accepted` |
| daemon owner 334 (object guard → true) | JSON that is not an object is refused; the session stays open. Without the guard it is still refused (as "op must be a string"), so in spec terms this mutant is equivalent; the test pins the detail's wording, a chosen contract | `gap_non_object_request_is_refused_as_such` |
| daemon writer 1483 ×2, 1490, 1491 ×2 (`review_waiting`) | health counts exactly the Proposed decisions | `gap_review_waiting_counts_proposed_decisions_only` |
| daemon writer 1460 (`err` → default) | an owner error has its type and detail | `gap_unknown_store_error_has_type_and_detail` |
| daemon writer 1633 (`!known.contains`) | an edit's conflict names the new, edited proposal | `gap_edit_conflict_names_the_new_proposal` |
| daemon writer 175, 686 (first `!`) (`OwnerOp::writes`, `serve`) | which job waits for an open read, not only how many | `r16_owner_write_waits_for_an_open_read`, made stricter: the queue still lists the rejected decision |
| daemon writer 686 (second `!`) | with a read waiting and none open, a write waits too | `gap_r16_owner_write_waits_for_a_waiting_read` |
| daemon lib 615 (`+`→`*`) | the owner route shares the 64-connection cap | `gap_owner_route_connection_cap` |
| cli review: `safe`, `prompt`, numbering `i + 1`, `show`'s forgotten and unreadable arms | items numbered, prompted, cleaned of control characters, and marked | `cli/tests/r1a_review_gaps.rs` `gap_items_numbered_prompted_cleaned_and_marked` |
| cli review 416 (edited arm) | after an edit's conflict the choice is made on the edited proposal | `gap_edit_conflict_resolves_on_the_edited_proposal` |
| cli review 506, 525 (links line, forget-error guard) | the links line appears only with links; a forget refused at the last step exits 1 | `gap_forget_preview_links_and_a_refused_forget` |
| cli main 187 (id guard) | `phrone forget --home` is a usage error (exit 2) | `gap_forget_flag_in_place_of_the_id_is_usage` |

The CLI tests drive `review_via` and `forget_via` against a scripted fake owner route and a fake API socket on socket pairs, so each branch is reached exactly.

## B. Not observable here, or equivalent (12), with the reason

| Mutants | Why it survives |
|---|---|
| cli review 24 ×3 (`Stdin::line`) | Reads the real terminal. The tests drive the same code through the `Input` trait; the binary's own stdin is used only by the owner (owner-run.md). |
| daemon owner 60 (`RealCheck::available` → Ok) | Asks LocalAuthentication whether Touch ID or a password can be used. Only a real Mac session can answer; owner-run.md step 6 checks it. |
| daemon lib 248 ×3 (stale `owner.sock` removal) | Only a bound start makes the socket file. Binding is refused in this sandbox (Y45); the bound tests are `pending(owner-run: needs socket bind)`. |
| daemon lib 463 (`Running::shutdown` → ()), lib 486 (`stop_listening` → ()) | Not observable in an unbound test: nothing differs that such a test can see. In a bound start they are not harmless: `shutdown` also stops the replay timer and the writer and releases the lock last; without it the lock goes with the drop while the writer may still run (the accept threads hold the jobs sender), and the socket files stay. As in D2, equivalent here except for that. Checked by the bound tests and owner-run.md step 7. |
| daemon owner 471 (`>`→`>=` on the token's age) | Differs only when the token's age equals its life exactly, to the nanosecond: not reachable by a test. |
| daemon owner 555 (`FakePresence::on_ask` → ()) | A test seam no test uses yet; it changes nothing in the daemon. |
| core review 644 (`from == id` → true in `forget_preview`) | Equivalent: a decision is a question's active answer only through its own confirmed `answers` link, and it has at most one live `answers` link (C3 R5), so the search finds the same question. |

## Still to do
- The owner-run checks (owner-run.md) cover table B's Touch ID, bind and stdin rows.

## Merge fix (2026-12-29): R8 for E1b's model candidates
`cargo mutants -p phroned -f daemon/src/writer.rs -F 'model_once|model_index|model_write'` (tests: lib, r1a_once_model, e1b_extract, r1a_once, mutation_gaps_e1b, extract): 29 mutants, 27 caught, 0 timeouts. Every mutant of the new code (`model_once`, `model_once_of`, `model_index`, `model_index_of`) is caught. The 2 missed are `+=` → `-=`, `*=` on `skipped_sessions` in `model_write` (line 1253), E1b's code, unchanged: explained in specs/E1b/mutation.md (unreachable within a run; the index is cached from the rules phase, still true after the fix).

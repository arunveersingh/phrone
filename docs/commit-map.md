# Commit map: hashes before and after the identity rewrite (2026-12-08)

Before the first push to GitHub, the owner chose to rewrite the author and committer of every commit to `arunveersingh <arunveersingh9@gmail.com>` (130 of 143 commits on main used another address). Content, messages and dates are unchanged; each pair below has the same tree and subject (checked). Backlog, PLAN, specs and decisions cite the **old** short hashes; look them up here.

| old | new | subject |
|---|---|---|
| 138274c | 41782fe | R1 to needs_you: Y29 (owner channel, decision 051 §1) and scope points; specs/R1/scope-questions.md |
| 4880d52 | 5c05768 | Plan page: Where we are rewritten for 8 Dec (27 of 54 merged, E1a in, R1 next, daily-use path), roadmap bar, decisions 046-064 |
| e5678af | 2d603e5 | Backlog, board, PLAN: E1a done (8897896); T9d note (S15 nested-run flake); next R1 |
| 8897896 | 8d3ae6e | E1a: rule-based extractor in mode none, phrone extract, S8 and S9 active, S19 case 1 |
| 8c3efbd | 25186c7 | Decision 060 (E1 split); backlog: E1a-E1d, DEP1 done; PLAN status |
| dda28a6 | 01b555f | DEP1: pin-project-lite 0.2.17 (yanked) -> 0.2.19; daemon test restarts hold a spawn guard |
| cc95239 | da8ba69 | Backlog, PLAN: D3 merged (3176f43); T9d added; decisions 058, 059 in the log |
| 3176f43 | bba8536 | D3: Host adapters (Claude Code) as mapping files; phrone hook, fixtures, hooks install/check; S15 active |
| 531f083 | ac6731f | Backlog: D3 in progress (spec) |
| c31763d | 960e1fb | Backlog: Keychain prompt check on a signed phroned goes with D1b's release check |
| 65da311 | 2d96ffe | Backlog, PLAN: D1f and T9b merged |
| 5b4d0b0 | df991b7 | T9b: T9 simulated-owner tests join the random-seed pass (decision 056 §4) |
| f649082 | b2cb7a5 | D1f: the cut-off test accepts ENOTCONN as well as EPIPE (macOS timing) |
| 7b4c67a | a4bbf8d | PLAN: advisory copy refreshed 2026-11-28 |
| 944c686 | df33315 | Decisions 055-057: owner answers to Y18, Y19, Y8 (Q3, Q6, Q10) |
| de7c5b4 | 1889d54 | Settings: enable the sandbox (reads inside the repo, crates.io network only) |
| a2e95ce | 2910e66 | Checkpoint session 6: D2 merged and cleaned up; next D3 |
| 471ee7e | 594cac7 | Backlog, PLAN: D2 merged (044e4e7); D2b added; decisions 053, 054 in the log |
| 044e4e7 | 8246368 | D2: phrone turn shim, spool and replay; S12, S13 active (tier 1) |
| 6e58fbd | cbcbad2 | Backlog: D2 failing tests written; implementing |
| aaf139b | 42952e3 | Backlog: D2 in progress (spec); owner answers on scope, spool, claude-mem |
| 954cd9c | 2e0ce66 | Backlog, PLAN: C4d merged (babe333) |
| babe333 | f827883 | C4d: Bound Fold::derive passes and the cycle search, so a looping fault fails at once (tier 1) |
| 9d30c88 | eda3d01 | Backlog: C4d tests written and passing; full mutation run |
| 6046160 | b2d233c | Backlog: C4d in progress (spec) |
| c921f6b | ba473a6 | Mutation suite: skip the 15 s writer concurrency test (catches nothing unique) |
| e4112cf | e51fa45 | Backlog, PLAN: D1 merged (a78e0cc); follow-ups D1b, D1c, D1w |
| a78e0cc | 866f028 | D1: phroned: single writer, socket API subset, project registry, global.db |
| a2e9bab | 2eaa29e | Checkpoint: D1 built, mutation gate passed, owner-run tests pass; CI on the squash running |
| 1b0052a | 782cd03 | Backlog: D1 failing tests written; implementing |
| ca14634 | 86fbb16 | Backlog: Y26 answered (phrone-sys) |
| 5160f1d | d0206c9 | Backlog: Y25 answered (decision 052); Y26 (macOS executable path); D1 in progress |
| d2a1ec7 | ad614da | Backlog, board, PLAN: C4 and the hook fix merged; Y25 (D1 spec questions); follow-ups C4b, C4c, C4d, D2a |
| c379c2d | 3a78068 | C4: Propagator: needs-review flags (BFS over assumes+); I7; S6, S7 |
| 815aa65 | 0880ae7 | Hook: nested worktree prefixes stripped; root from the git common dir (review of 3ed2478) |
| 3ed2478 | a1da772 | Hook: protected paths also blocked in worktree copies (.worktrees/<id>/...) |
| c425430 | 2ab60f2 | Worktrees live under .worktrees/ (git-ignored, inside the working directory: no permission prompts) |
| 9c9ed89 | afe5924 | Backlog: correct the time of the velocity log line (12:23, from the clock) |
| e63be1f | 2e64d62 | Backlog: velocity merged; CI 40 -> 16 min; C4 started |
| 3bb0de3 | 8d3fa8e | Velocity (decision 048): sampled I1/I6 checks, core-only mutation runs, gates by risk tier, specs alongside runs |
| a851526 | 2d76e17 | Backlog and PLAN: C3 merged (27261bc); velocity proposals to the owner |
| 27261bc | ce62e95 | C3: Objects + replay: wordings, questions, decisions, facts, links; I2–I5; S10 |
| 7ddd83f | 2cfc5e3 | Decision 047 (owner yes): mutation runs on changed lines per round, one full run per item before merge, focused tests; CLAUDE.md gate 4 points to it |
| 60f260d | b31646d | Backlog: T9 merged (9aa5770); health updated |
| 9aa5770 | 24bb0e9 | T9: L5 simulated-owner skeleton |
| bcd2c94 | 973461c | ci: deny gate runs offline against the local advisory copy, fails when it is older than 30 days (Y20 C) |
| 97282b8 | 563b67b | Owner answered Y24, Y20, Y17, Y21 (recommendations): T6c and C2c ready; T9 and C3 to their last steps |
| 99a5567 | 6bf055f | Y24 to needs_you (review of the Y23 round); Y20 also blocks C3; plan page: decision diagram gains the forget arrows of decision 046, status updated; PLAN status |
| 5f94ab3 | 11ac3d7 | Y23 answered by the owner: decision 046 (forget from every decision state, live named partners); C3 back in progress |
| 756bfe3 | 560c5e0 | C3 built on wp/C3, waits for Y23; board, PLAN status and plan page updated |
| 2c23062 | 54c7eec | Backlog: C3 started (tests step) |
| 1431cf5 | fe44361 | Y22 answered by the owner: C3 ready; totals in decision 043 corrected (16 kept, 10 derived) |
| 1a4c091 | 7b9ffe5 | Plan page: 'Where we are' section (all 32 work items, what waits on the owner), build-order markers moved to Phase 1, decisions 038-045 |
| 8bb41cd | e6cde44 | Backlog: T9 second review pass handled on wp/T9; Y20 gains point 3 (one test asserts too much); PLAN status |
| ed95e80 | c6ddb29 | Backlog: Y20 gains option C (deny gate passes offline) and the reason github.com is needed |
| 40950e6 | 90d8944 | Backlog: log times corrected from the commit times |
| b42be79 | 50a3d75 | Backlog: C3 draft spec waits for the owner (Y22); loop idle; PLAN status |
| a5a2e84 | 163c179 | Backlog: C3 started |
| 45d9f58 | 3f29b8b | Backlog: C2c needs owner choices (Y21); PLAN status brought up to date |
| 7f8f39a | 7c6c14b | Backlog: C2c started |
| 9b87870 | 1a960cb | Backlog: T9 finished on wp/T9, merge waits for the owner (Y20); Y18 and Y19 extended |
| 4cb61aa | 9b679c6 | Backlog: T9 started; Y18 (formal model vs S16, digest route) and Y19 (T9 inputs) asked |
| 7efcb57 | df2fee5 | Backlog: T6c needs a scoring rule for merges and assumes links (Y17) |
| fb45167 | 39c3b93 | Backlog: T6b done |
| bb5bd96 | 0710d2f | T6b: Golden set G2 (Exp 2b): owner and assistant-only items; typo-tolerant matching |
| dce1e2f | 5352f17 | Backlog: T6 done |
| b845189 | e48ba21 | T6: L4 eval runner + golden set G1 (scoring by evidence quote, decision 044) |
| 8a55dc9 | 7f52cf8 | Backlog: T6 split into T6, T6b, T6c (owner); T6 started |
| b581ba0 | 5907295 | Decisions 043-045 (event kinds, eval matching, key backup); T6, C2c, C3 ready |
| dbe8a12 | b0b1516 | Backlog: C2c needs owner choices (Y16); loop idle; PLAN status |
| 797b4ce | 3d2d85a | Backlog: C2b done |
| 6dc344e | 1960e6c | C2b: OS keystores + passphrase mode; wrong-master detection; testing helpers behind a feature |
| 31b5662 | abaca15 | Backlog: C2d done |
| d82e8ff | c271d4e | C2d: Keyed fingerprints: HMAC-SHA-256 per principal |
| 687a12a | 17276f4 | Backlog: T6 needs matching rule (Y15); C2d started |
| 5261463 | 8a99097 | Backlog: C2 done; Y10/Y13 answered; T6 ready; Y14 draft table for review |
| b44bb39 | 4b477eb | C2: Per-decision keys + forget (store part); I6 |
| 024f799 | c76fd69 | Backlog: C3 needs event kinds for lifecycle steps (Y14); loop idle |
| 2f745ea | 3aa7670 | Backlog: C2 ready, waits for owner (Y13) |
| 3f8e06e | f9f167d | Backlog: C2 split into C2, C2b, C2c, C2d (owner); C2 started |
| 8630083 | 3b0670d | PLAN: status after T4b, T8b, C1 |
| 6a27090 | eef2fba | Backlog: T8b and C1 done |
| eb9c5ab | 485ee79 | C1: Event store (SQLite) + canonical JSON (JCS) + hash chain; I1, I8 |
| 057cc3c | d95a9f7 | T8b: Protect the latency budgets and the locks |
| d0b701f | 0e589eb | Backlog: owner OK on CI-speed proposal (Y12) |
| 132e352 | 7e64604 | Backlog: C1 ready (Y12); loop idle |
| 92dcccd | 88e27f2 | Backlog: T8b ready, merge waits for owner approval (Y11) |
| df9e0eb | e8de321 | Backlog: T4b done |
| 5843d1e | 345773b | T4b: Apply owner answers Y4 to the lifecycle models |
| d50f85c | a663f17 | Backlog: T6 needs owner choice on private golden-set inputs (Y10); .private/ ignored |
| 951bd13 | 03ef9d2 | D2: claude-mem spool reuse allowed, re-evaluated with owner at spec time; no RoBrain reuse |
| fa03aed | 615421c | Decision 042: continue the original build plan after prior-art recheck; C1 ready |
| 844310d | 5e70139 | Research: prior-art recheck (decision memory for coding agents, capture layer) |
| 14aa89b | 870a29e | Backlog: C1 on hold for prior-art recheck |
| 1b4353f | e6b357f | Decision 041: forget reaches Phrone's key backup (Q5); C2 ready |
| 839ec6d | 619a72b | Decisions 039 (keys, keyed fingerprints) and 040 (capture loss never silent); T8b scope; C2 waits for Q5 |
| b307c0a | 5406b51 | Backlog: Y4 and Y7 answered (T4b, T8b added); C2 waits for Q5, Q7, Q12 |
| 590185a | 964d880 | CLAUDE.md: owner's working rules (partners, no rushing, think first, transparency, stop when unclear) |
| 1922be8 | 4df984c | Decision 038: prev inside each event, hashes over ciphertext (Y9); T6 ready (Y5 A) |
| 2bca055 | c8a3dfb | Backlog: Y3 done (S09 updated) |
| fd984a3 | b5aceb5 | S09: additions after "a" are kept apart; changes make it uncertain (Y3) |
| 69e8f96 | 1c82a2c | Decision 030 §6: clarify additions after approval (owner answer Y3) |
| b2bf952 | 154c8f1 | Backlog: Y1b resolved (owner removed approval file) |
| f4fecdb | 4a7f597 | Backlog: C1 needs owner choice of hash-chain format (Y9); loop idle |
| 8fa8b3f | f23e048 | PLAN: status after T4–T8 and S0 |
| 3c14018 | 8fcf04f | Backlog: S0 done; Y8 threat-model questions |
| caeac33 | 996480d | S0: Threat model docs/security/threat-model.md (same-user agent, forget = hash over ciphertext) |
| 8e4f4cb | f75ddde | Backlog: T8 done; Y7 question for owner |
| 4e90112 | 9c4b988 | T8: Bench harness: recall p95, hook p99 budgets |
| bdffeeb | fb3f5ec | Backlog: T7 done |
| b05bb95 | 59f223c | T7: L3 multi-host simulator skeleton (fake hosts, chaos hooks) |
| cbb2e44 | 3e73e1c | Backlog: T6 needs owner approval for protected eval paths (Y5) |
| abb7222 | 9a05520 | Backlog: T5 done |
| e83380d | 100aa66 | T5: Coverage map: every invariant and lifecycle transition has ≥ 1 test (script) |
| fdc7bbd | ae3bb7c | Backlog: T4 done; Y4 lifecycle-table questions for owner |
| 6fcd9bb | 0ae81b3 | T4: L1 property-test scaffold: event generator, invariant checks I1–I9 (failing), lifecycle reference models |
| b595948 | 33194a5 | Backlog: T3 done; Y3 question for owner |
| 7d8da4e | 35c229f | T3: Scenario runner + S1–S22 written as failing tests |
| 17d4b68 | 2816b72 | Backlog: T2 done |
| 575bafb | 6baee63 | T2: guard-tests CI check: protected-path changes need 'Test-change-approved-by: owner' trailer |
| e07f787 | b788501 | Backlog: T1 done |
| 2e5eb6a | c3d76c2 | T1: Rust workspace + scripts/ci.sh gates (fmt, clippy -D warnings, test, deny) |
| ca7baf2 | a4aeca4 | Backlog: Y1 done (owner unlocked scenarios for T3) |
| c5608c0 | 290af05 | Autonomous build setup: backlog, board renderer, run-backlog skill, spec template, guard hook for protected tests, Definition of done |
| b439a80 | d92ded1 | Decisions 036 (SQLite per project + global, scopes) and 037 (metrics, repeat-catch north star); scenarios approved + S21/S22; Exp K1 dropped; architecture page storage + metrics |
| 6a6b5da | bfc1e2b | Decision 035: test harness before code; spec/test-harness-v0.md; build order updated |
| c6e9fd3 | 8d42d37 | Decisions 033 (hook-only capture) and 034 (one daemon, many hosts); Exp K1 checklist; architecture page redrawn |
| eef8e2c | 6ea77a1 | Decision 032 learning loops + earned autonomy; v1 architecture page |
| a3a067f | 29c0b4f | Object lifecycles (page §16), formal model doc and math section (§17) |
| 6783d52 | dfdfb99 | Decision 031: facts bounded to what decisions rest on; schema fact object |
| fac31dc | 30d1167 | Exp Q1 PASS; decision 030 question model; schema §5.7 + events 6.22–6.24; chain diagram on the page |
| 185ce67 | df11aaa | Exp Q1 output saved for owner review (check 1 passed) |
| ee5242a | 41594c7 | First-principles foundation; Exp Q1 registered |
| 0014429 | b401291 | Checkpoint: end of session 2 (ledger scope, experiments, question model proposed) |
| f3d4831 | c0cd863 | Decision 029: name Phrone confirmed; page and PLAN title updated for v1 ledger scope |
| 762f6fc | f3275f6 | Decision 028: v1 is the judgment ledger; origin tagged on all decisions; roadmap re-cut |
| b57d1c7 | 46eb22e | Exp 2b: extraction passes on unlabelled transcript; decision log mixes owner and assistant judgment |
| 7a050df | dc3e967 | Exp 2: conversation decision extraction passes (20/20, 0 wrong) on labelled transcript |
| 96adf46 | 414f8db | Red-team review, Exp 1 result, fixes 022–027 |
| b23cb9e | 4711913 | Session 2: API v0, decisions 008–021, miners/compilers, visual map |
| 24b3a7b | 6c77eb1 | Name the project Phrone |
| c2c06d7 | cc36dcb | Checkpoint: end of session 1 status |
| 7255753 | 604a31b | Found the Personal Decision Engine project: plan, decisions, research, schema v0 |

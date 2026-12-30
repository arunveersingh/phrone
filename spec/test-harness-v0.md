# Test Harness — v0 (2026-11-09)

Status: **accepted direction (decision 035)**.

Purpose: let AI write almost all the code while the owner keeps control. The owner approves the **scenarios (§7)** and the **golden labels (§5)**; machines check everything else.

```
 L6  Scenarios (owner-approved) ─────── 20 stories, end to end
 L5  Simulated owner, simulated weeks ─ learning loops, review minutes, re-asks
 L4  Extraction evals, golden sets ──── extractor, linker, recall quality
 L3  Multi-host simulator + chaos ───── 3 fake hosts, daemon kill / restart, spool
 L2  Adapter contract tests ─────────── recorded hook payloads (Exp K1)
 L1  Core properties ────────────────── invariants I1–I9, lifecycle models
 +   Budgets ────────────────────────── recall ≤ 150 ms, hook ≤ 50 ms
```

## 1. Layout

```
tests/
  properties/        L1  property-based tests (Rust, proptest)
  models/            L1  reference lifecycle machines (one per object type)
  adapters/          L2  contract tests per host mapping
    fixtures/<host>/ L2  recorded hook payloads (from Exp K1)
  sim/               L3  fake-host driver, chaos scenarios
  owner/             L5  simulated owner policies and checks (decision 056)
  scenarios/         L6  *.scenario files (plain language, owner-approved)
evals/
  golden/            L4  labelled sets (owner-approved)
  cassettes/         L4  recorded LLM responses for CI
  thresholds.toml        pass bars (owner-approved)
bench/                   budgets
```

**Protected paths:**
- `tests/scenarios/**`, `evals/golden/**` and `evals/thresholds.toml`.
- The latency budgets and the locks (T8b): `bench/**`, `harness/src/bench.rs`, `scripts/guard-tests.sh`, `scripts/guard-protected.sh`.
- Deleting or weakening an assertion anywhere in `tests/**`.

Any of these changes needs the commit trailer `Test-change-approved-by: owner`. The CI check `guard-tests` fails without it.

## 2. L1 Core properties (every commit)

- **Generator:** random but valid event sequences (create, confirm, edit, reject, supersede, revise fact, exclude, retract, forget, link, merge), up to 10k events per case, with shrinking.
- **After every event, check invariants I1–I9** (`docs/foundations/formal-model.md` §11).
- **Model-based:** each object type has a tiny reference state machine (the diagrams on the map page, §16). The real replay must agree with the model on every generated sequence.
- **Replay determinism:** fold twice, and fold after a shuffle of concurrent events with equal rank. State digests must match.
- **Forget:** after forgetting, no plaintext of the item in any table, index or log, and the chain verifies.
- **Propagation:** the flagged set equals a brute-force reachability computed separately.

## 3. L2 Adapter contracts (every commit)

- **Fixtures** are real hook payloads. Adapters run with `--record-fixtures` during the first real use in each host, so no separate manual experiment is needed (Exp K1 dropped by the owner, 2026-11-09). Each fixture is replayed through `phrone turn`.
- **Checks:**
  - Text is extracted exactly.
  - Host, session and project are mapped correctly.
  - `owner_only` is set when the reply is missing.
  - Unknown fields are ignored.
  - Malformed input never crashes and never blocks; it is logged and the hook exits 0.
- **Host change protocol:** a new host version that breaks a fixture means adding a new fixture and updating the mapping file. Core code never changes for this.

## 4. L3 Multi-host simulator (every commit, plus a long run nightly)

- **Fake hosts:** N of them (default 3: `cc`, `kiro`, `ag`) send interleaved turns for M projects, with jittered timing.
- **Chaos:**
  - Kill `phroned` at random points.
  - Fill the disk.
  - Corrupt a spool file.
  - Two hosts answer the same question at once.
- **Checks:**
  - Zero silent losses: every spooled turn is replayed exactly once, or (only on a full or failing disk or a damaged entry) counted and shown as lost (decision 040).
  - The chain verifies; every turn is attributed to the right host and session.
  - A conflict produces an owner question, not a silent winner.
  - The hook p99 stays ≤ 50 ms even while the daemon is down.

## 5. L4 Extraction evals

**Golden sets** (owner-approved labels):

| Set | Source | Labels |
|---|---|---|
| G1 | Exp 2 (labelled conversation) | 20 decisions with origin |
| G2 | Exp 2b (unlabelled transcript) | 8 key items; assistant-only items marked |
| G3 | Exp Q1 (sessions 1 + 2) | 93 questions (21 with several wordings, 11 inferred; the raw file lists 18 of these as same_as groups), 10 "not merged" pairs as negatives, 9 part_of trees (30 links), 55 decisions and 3 experiment facts with 39 `assumes` links (counts corrected to the raw file, Y17 point 4) |
| G4 | Paraphrases | new wordings of G3 questions, written by a **different model** than the extractor; a 20% sample checked by the owner |
| G5 | Recorded host fixtures | turn logs per host from first real use, including owner_only cases |

**Starting thresholds** (`evals/thresholds.toml`, owner-approved):

| Metric | Bar |
|---|---|
| Decision precision (nothing invented) | ≥ 0.95 |
| Decision recall | ≥ 0.85 |
| Origin accuracy (owner vs assistant) | ≥ 0.90; assistant-only items credited to the owner: 0 |
| Merge precision (same_as) | ≥ 0.93 |
| Recall precision at the show threshold (formal model §8) | ≥ 0.95 |
| `assumes` link precision | ≥ 0.85 |

**Running:**
- **CI:** replays cassettes (recorded LLM responses), so it is deterministic, free and fast.
- **Nightly live:** every LLM mode in use (local, cloud), capped at $2 per night. It fails if a metric drops by more than 2 points against the last accepted run.

## 6. L5 Simulated owner (nightly)

- **Owner policy:** answers each review from the gold labels:
  - Accept when correct.
  - Edit when partly right.
  - Reject when wrong.
  - Skip when the item's value is low.
  - It also re-asks old questions in new wordings from G4.
- **Simulates 8 weeks** of sessions built from G1–G3 plus synthetic sessions.
- **Checks:**
  - The decision 037 targets are met before dogfooding.
  - Review minutes per week trend down (L1–L3 learning).
  - The re-litigation rate is measured, and recall catches repeats above threshold.
  - L5 unlocks only when the Beta rule holds, revokes when audits fail, and the audit rate is about 5%.
  - Invariant I9 holds: no learning input is an auto-confirm that was neither audited nor seen in a digest (decision 055).

## 7. L6 Scenarios (every commit) — **approved by the owner 2026-11-09** ("OK")

Each scenario is a file in `tests/scenarios/`, written in Given / When / Then and executed by the harness against a real `phroned` with fake hosts.

| # | Scenario | Then |
|---|---|---|
| S1 | You ask "gRPC or HTTP?" again in the same project | "Decided 11-07: HTTP+JSON, because … Still true?" appears |
| S2 | Decided in Claude Code, asked in Kiro, same project | Recall appears in Kiro |
| S3 | "May I run it?" about a different experiment | No recall: same words, different scope |
| S4 | Same question in a different project | Shown as "related", never "already decided" |
| S5 | A compound question; only one part is answered | Parts listed; the others stay open |
| S6 | Fact "single user" revised | Exactly the decisions resting on it are flagged; `follows`-only links are not |
| S7 | A decision is superseded | Old one kept as history; its dependents flagged; question answered by the new one |
| S8 | The assistant proposes, and you never approve | Stays assistant-origin; never shown as your decision (Exp 2b) |
| S9 | Approval is ambiguous ("wothout"), or the assistant adds details after your "a" | Flagged `uncertain`; added parts listed separately |
| S10 | You reject a candidate | Never evidence, never recalled |
| S11 | You exclude, then retract, then forget a decision | Each behaves as on the map (§16); after forget: gone from every index, chain verifies, compiled file flagged stale |
| S12 | Daemon is down for a whole session | Hooks returned in ≤ 50 ms; turns spooled; replayed later; none lost |
| S13 | Three hosts busy at once | Chain valid; every turn has the right host and session |
| S14 | Two hosts give different answers to one question | You are asked to choose; neither wins silently |
| S15 | A host doesn't pass the agent's reply | Sessions labelled `owner_only`; your approvals still captured |
| S16 | 12 of 13 decisions agree, versus 3 of 3 | 12/13 → principle proposed (inactive until your yes); 3/3 → not proposed |
| S17 | Compile, then someone hand-edits AGENTS.md | Diff only until you apply; the edit is detected as drift and becomes a proposal |
| S18 | A category earns L5, then audits fail | Auto-confirm on; then revoked automatically; you are told |
| S19 | LLM mode `none` or `local` | Zero network calls during a whole simulated week |
| S20 | 10,000 decisions in the store | Recall p95 ≤ 150 ms; the hook p99 ≤ 50 ms |
| S21 | You promote a project-A decision to global, then ask in project B | Recalled in B as "decided (global, from A)" |
| S22 | A project decision differs from a global one | The project one wins in that project; the override is shown |

## 8. Guardrails for AI-written code (decision 035)

1. **Tests first:** each work package starts with failing tests.
2. **Separate sessions:** one writes the tests, a different one writes the implementation.
3. **Protected paths** (§1): changes need the owner's trailer.
4. **Never delete a failing test.** Mark it `pending(reason)`; it shows in the CI summary until resolved.
5. **Coverage of the formal model:** every invariant and every lifecycle transition has at least one test. A script checks this mapping.

## 9. Build order

WP-T builds in this order: L1 + scenario runner → L2 (fixtures recorded on first use) → L3 → L4 cassettes → L5. **WP1 starts once L1 and the scenario runner exist**, with S6, S10 and S11 failing as the first targets.

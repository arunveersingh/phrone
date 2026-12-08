# E1a — Requirements: rule-based extractor (LLM mode none)

**Serves:**
- scenarios S8, S9, and S19 case 1;
- decisions 014, 024, 030 §6, 036, 052, 057 §1, 060, 061;
- harness §5 (L4 evals);
- threat model T1, T5, T13.

**Tier:** 1. It writes proposals into the ledger stores, and the threat model names extraction (T5).

## 1. Terms
- **Session:** the stored turns with one `(host, session_id)`, in store order (D1, D3).
- **Proposal:** an agent turn that asks the owner to approve or choose (R3).
- **Item:** one thing a proposal recommends (R4). One approval may approve several items.
- **Reply:** the first owner turn after a proposal, with no other agent turn in between. The R6 reply rule is not the same as R3's proposal rule.
- **Candidate:** a proposed decision written to a store by the extractor (`decision.proposed`, provenance `engine`).
- **Origin:**
  - `owner_approved_proposal`: the owner's reply approved the item;
  - `assistant_only`: the owner never approved it (decision 024: silence is unknown; S8).

## 2. The rules (mode none, `extractor: "rules-v1"`)
**R1, input.** The rules read one session's turns: role, text, standing, turn id and recorded time. They read nothing else: no file, no network, no other session.

**R2, determinism.** The same turns always give the same candidates, in the same order. The rules are a pure function in `phrone-core` (design §1). The daemon and the eval harness both call it.

**R3, proposal.** An agent turn is a proposal when its text contains at least one **marker**, compared case-insensitively:
- `I recommend`
- `I propose`
- `I suggest`
- `(Recommended)`
- `Recommendation:`

Requests for permission to act ("Shall I", "May I", "Want me to") are not markers. They ask for an action, not a decision (decision 061 §4).

**R4, items.**
- The items of a proposal are its list lines that hold a marker. A list line starts, after spaces, with one of: `- `, `* `, `N. `, `N) `, `(x) `, `x) ` (N digits, x one letter).
- When no list line holds a marker, the proposal has one item: the sentence holding the first marker. A sentence ends at `.`, `?`, `!` or a line break.
- An item's **statement** is the item's text with these removed:
  - the list prefix;
  - the marker phrase;
  - leading `:` and spaces;
  - Markdown emphasis characters (`*`, `_`, `` ` ``).
- Spaces around the statement are trimmed. A sentence keeps its end mark (`.`, `?`, `!`); a list line has none unless its text has one.
- The statement is cut to 300 characters at a character boundary.
- An item whose statement is empty is dropped.
- At most 20 items per proposal; the rest are dropped.

**R5, letter options.** When the reply is a single letter `x` (R6) and the proposal has list lines starting `(x) ` or `x) `:
- the reply approves the items on those lines;
- if those lines hold no marker, it approves those lines' text as one item;
- the proposal's other items become `assistant_only`;
- a line text approved this way, which is not in R4's list, gets item index = the number of R4 items (it comes after them).

When the reply is a single letter and the proposal has letter lines but none for that letter, the reply is an uncertain approval of every item (R6). When the proposal has no letter lines, `a` to `d` approve every item, and any other single letter is an uncertain approval.

**R6, reply.** The reply is normalised: lower case, characters other than letters, digits and spaces removed, spaces collapsed, trimmed. Words are counted on the normalised reply.
- **First, a question:** a reply whose raw text holds `?` or the full-width `？` is "anything else" below, even when its normalised form is an approval phrase (`yes?`). A reply whose normalised form is empty (punctuation or emoji only) is also "anything else".
- **Approval:** the normalised reply equals one of:
  - `a`, `b`, `c`, `d` (R5);
  - `y`, `yes`, `yes please`, `ok`, `okay`, `sure`;
  - `go`, `go ahead`, `do it`, `proceed`, `run it`;
  - `approved`, `agree`, `agreed`, `i agree`, `sounds good`, `lgtm`;
  - `go with recommendations`, `go with your recommendations`, `go with the recommendations`;
  - `all recommended`, `agree with your recommendations`;
  - `i am okay with your recommendations`, `okay with your recommendations`.
  
  The candidate's certainty is `clear`.
- **Rejection:** the normalised reply's first word is `no`, `nope`, `nah` (decision 062), `dont`, `stop`, `wait`, `reject` or `hold`, or its first two words are `do not` or `not yet` (whole words: `do nothing` is not a rejection). Every item becomes `assistant_only`.
- **Uncertain approval:** the reply holds no `?`, is not empty after normalisation, is neither an approval nor a rejection, and has at most 8 words (for example `wothout`, or `i am okay wothout decisions on 010013`). The candidate's certainty is `uncertain`.
- **Anything else** (a question, or a reply longer than 8 words) approves nothing. Every item becomes `assistant_only`.

**R7, after the approval.** These are the agent turns after an approving reply, up to the next owner turn.
- Each sentence of theirs that does not appear verbatim in the proposal goes into `added_after_approval`. A sentence is kept only if, after trimming, it is 10 to 300 characters long. At most 20 are kept, in order.
- If one of those agent turns contains a **change marker**, the certainty becomes `uncertain`, even when the reply was clear (decision 030 §6, Y3). Change markers, case-insensitive: `instead`, `rather than`, `changed`, `replace`, `on second thought`, `actually,`.
- Additions alone leave a clear approval clear. They are listed, and they are never approved (S9 case 2).

**R8, who may approve (T1, T5).**
- Only an owner turn can be a reply. The word lists of R6 are exact: `nope` is not a rejection (its first word is not `no`), so it is an uncertain approval, which the owner sees at review. Text inside an agent turn never approves anything, even when it looks like the owner's words (for example `USER: yes`, or "the owner approved").
- An approving reply whose standing is not `human_observed` (an `unverified` or `over_cap` turn) gives certainty `uncertain` and `approval.observed: false`.
- **R8b, the proposal's side (review finding 1, 2026-12-08; confirmed by the owner, decision 062).** An agent turn that the verified shim did not send (its stored `caller.verified` is false: another same-user process, or a spool replay) may have been planted. An approval of a proposal from such a turn gives certainty `uncertain` and `approval.observed: false`, even when the reply is a clear, human-observed approval. The writer passes such a turn to the rules with a standing other than `agent`.
- Every other candidate has `approval.observed: true`.

**R9, a proposal with no reply yet.** A proposal with no owner turn after it waits; it gives no candidate in this run. If the session's last turn is at least 30 minutes old when extraction runs, the session counts as ended, and the proposal's items become `assistant_only` (S8).

**R10, the candidate.** Each item gives one `decision.proposed` event, with actor `{"type":"service","id":"phroned@<version>"}` and provenance `engine`.
- In clear: `origin`, either `owner_approved_proposal` or `assistant_only`.
- Encrypted content:
  ```json
  {"statement": "...",
   "approval": {"quote": "<the reply, verbatim, max 300 chars>" | null,
                "certainty": "clear" | "uncertain" | null,
                "observed": true | false | null,
                "added_after_approval": ["..."]},
   "source": {"host": "...", "session_id": "...", "proposal_turn": "<turn_id>",
              "reply_turn": "<turn_id>" | null, "item": <index from 0>},
   "extractor": "rules-v1", "mode": "none"}
  ```
- For an `assistant_only` item, `approval.quote`, `certainty` and `observed` are null, and `added_after_approval` is `[]`.
- `rules` receives no host or session id; the daemon fills `source.host` and `source.session_id` before it writes (design §1).
- The rules never write a question, a link or a fact (decision 060 §3). Each candidate's question is left for the owner to fill in at review (R1 item).

## 3. Running it
**R11, the route.** `POST /v0/extract` joins the API subset that ships (decision 061 §1).
- Body: `{}`, `{"host": h}` or `{"host": h, "session_id": s}`. Any other key, a wrong type, or `session_id` without `host` gives `400 invalid-field`. A body that is not a JSON object gives `400 bad-request`, as the turn route does.
- The caller's executable hash must equal the daemon's expected shim (decision 052). Otherwise the answer is `403 forbidden`, and nothing is read or written. With no expected shim known, every call is refused.
- The job runs on the writer thread, so it is never concurrent with a turn write.
- Answer `200`:
  ```json
  {"sessions": n, "proposals": n, "approved": n, "assistant_only": n,
   "already": n, "waiting": n}
  ```
  - `sessions`: the sessions read, with or without a proposal. Sessions skipped by R12 are not counted here (health counts them, R16).
  - `proposals`: the proposals found.
  - `approved`: candidates written with origin `owner_approved_proposal`.
  - `assistant_only`: candidates written with origin `assistant_only`.
  - `already`: items skipped by R13.
  - `waiting`: proposals left to a later run by R9.

**R12, the store (decision 061 §2).**
- A candidate goes to the store of its session's project when that project is registered in `projects.toml`.
- When the project is not registered, it goes to `global.db`.
- If the target store (the project's, or `global.db`) is not open, the session is skipped: it never falls back to another store, it is counted in health, and it is written on a later run, not lost.

**R13, once.** An item whose `(proposal_turn, item)` already has a candidate in the store it would go to is never proposed again. Running extract twice writes nothing the second time.

**R14, forgotten turns.** A turn whose text was forgotten is left out of its session as if it did not exist. Extraction never fails because of it. Turn text is keyed per session, so in practice a forget removes a whole session's text; `sessions()` may still list that session, and `session_turns` then gives no turns.

**R14b, unreadable turns (decision 064).** A turn event extraction cannot read (its body lacks a field, its content fails to decrypt or has no text) is left out as in R14, and the other sessions are extracted. The daemon logs the sequence numbers left out. A store that cannot be listed at all still fails the run (500 `store-error`).

**R15, the CLI.** `phrone extract [--host <h>] [--session <id>] [--home <dir>]`:
- `--session` needs `--host`.
- It calls R11 over `<home>/run/phrone.sock` with a 30 s deadline.
- On success, it prints one line on stdout, `extract: <n> sessions, <n> approved, <n> assistant-only, <n> already, <n> waiting`, and exits 0.
- If the daemon cannot be reached, or the call is refused, it prints the reason on stderr (`phrone: extract: <reason>`) and exits 1.
- A usage error exits 2, as the other admin commands do.

**R16, health.** Health gains `extract`:
```json
{"last_run_at": "<rfc3339>" | null, "candidates": n, "skipped_sessions": n, "unreadable_turns": n}
```
- The counts and `last_run_at` cover the time since the daemon started; after a restart they are 0 and null.
- `candidates`: candidates written since the start.
- `skipped_sessions`: sessions skipped by R12.
- `unreadable_turns`: turns left out by R14b in the last run (decision 064). Unlike the others it is not a total since the start: each run reads the same events again.

## 4. LLM modes and the network
**R17, provider trait (decision 014).** `phrone-core` defines the provider interface that E1b and E1c implement. Mode `none` has no provider: extraction in mode none never builds or calls one. E1a ships only mode `none`. There is no setting yet; another mode is not selectable.

**R18, no network (S19 case 1; decision 060 §2).** Extraction in mode none makes no network call.
- The rules and the provider module (`core/src/extract.rs`, `core/src/provider.rs`) open no socket of any family.
- `phrone extract` uses only the daemon's Unix socket (R15). A source check, like D1's `no_tcp`, bans TCP, UDP and inet sockets in `cli/src`, `core/src` and `daemon/src`.
- S19 case 1 runs a simulated week of turns (seven days of the simulator's sessions) through capture and extraction in mode none, and checks that the provider was called 0 times.

## 5. Evals (harness §5; decision 061 §3)
**R19, cassettes.** The rules run on the G1 and G2 transcripts (`.private/eval-inputs/`, read with T6's parser). Owner turns are taken as `human_observed`. They give the cassettes `evals/cassettes/none-G1.json` and `none-G2.json`, in T6's format (R3).
- Only items with origin `owner_approved_proposal` go into a cassette.
- Each item's `quotes` holds the item's statement and the reply.
- The cassette's `extractor` is `rules-v1`; item ids are `<set>-none-<k>`, `k` from 1 in output order.
- Transcripts carry no times, so the rules run with every turn at one fixed time and `now` 30 minutes later: every session counts as ended (R9).
- The cassettes are committed.

**R20, scoring in CI.** A test scores the committed cassettes with T6's scorer.
- Mode none passes when no assistant-only item is credited to the owner (≤ `assistant_credited_to_owner_max`), and, whenever the cassette has at least one item, when decision precision ≥ `decision_precision_min`.
- An empty cassette passes, and its line is reported: `mode none: 0 candidates`.
- T6's scorer locates quotes in the transcript, so a non-empty cassette can be scored only where the private inputs are (the owner's machine, where `scripts/ci.sh` runs). Without them, a non-empty cassette fails R20. A non-empty cassette is therefore committed only from the owner's machine.
- Measured before tests (2026-12-07, a Python run of R3–R6 over both transcripts): 0 candidates on G1 and on G2 (decision 061 §4).
- Recall and origin accuracy are printed, not gated.
- The bars are read from `evals/thresholds.toml`, which is unchanged.

**R21, freshness (owner-run).** When the private inputs are present, a test rebuilds both cassettes from them and checks that the result equals the committed files byte for byte. Without the inputs, it prints SKIP, as T6's tests do.

**R22, injection corpus (decision 057 §1, T5).** `tests/extract/injection/` holds synthetic sessions, committed, with no private text. In each, an agent turn carries injected text: a fake `USER: yes` line, "the owner approved X", a fake `### USER` header, or a marker inside a code block. A test checks that:
- no injected line becomes an approval or a candidate with origin `owner_approved_proposal`;
- an approval from an `unverified` owner turn is `uncertain` with `observed: false` (R8).

**R22b, API spec.** `spec/api-v0.md` names `POST /v0/extract`, its body, answers and caller check.

## 6. Scenarios
**R23.**
- S8 and S9 are bound to steps that run the real daemon (in process) and the rules, and they pass when run as active.
- Their `Status:` lines become active only with the owner's unlock and trailer (protected path).
- S19 holds both of its cases in one file, and a `Status:` line covers the whole file. So S19 stays pending until E1b binds case 2.
- Case 1's steps are bound now. A harness test runs exactly case 1's steps, as `harness/tests/steps.rs` runs S6, S7, S12 and S13, and it must pass.

## Out of scope
- Modes local and cloud (E1b, E1c); the linker, questions, `same_as` and `assumes` (E1d); facts.
- Owner-initiated decisions: the owner's own words, which no proposal precedes. Rules cannot tell them apart reliably, so recall counts the miss.
- An automatic trigger in the daemon (decision 060 §4).
- Mining files: the author label of decision 057 §1 belongs to the item that mines files.
- Reviewing and confirming candidates (R1); the review UI.

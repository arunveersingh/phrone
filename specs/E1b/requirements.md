# E1b — Requirements: extraction with a local model (LLM mode `local`)

**Serves:**
- scenarios S8 (silence is not approval), S19 case 2 (mode local: no network call);
- decisions 014 (LLM modes, local first), 024, 052, 057 §1 (T5, injection), 060 §2 and §4, 061, 062 §3, 064, 070 (the writer is not held), **071 (this item's scope: Q1–Q8)**;
- E1a R8, R8b, R9, R10, R12, R13, R16, R17, R18 (`specs/E1a/requirements.md`), whose rules run unchanged;
- harness §5 (L4 evals), T6 and T6b (quote matching);
- threat model T1, T5, T8 (no TCP but the one exception), T13.

**Tier:** 1. It writes proposals into the ledger stores, and the threat model names extraction (T5) and network use (T8).

## 1. Terms
E1a's terms hold (session, proposal, item, reply, candidate, origin). New:
- **Runtime:** a local model server that serves the OpenAI-compatible `POST /v1/chat/completions` (Ollama, the llama.cpp server).
- **Model candidate:** a candidate the model suggested and the checks of R9 kept (`extractor: "local-v1"`).
- **Located:** a quote is located in a turn by T6's matcher (T6 R "Locating quotes", ellipses as gaps; T6b word tolerance). The matcher moves from the harness to `phrone-core` unchanged, so the daemon and the evals use one copy.
- **Ended session:** E1a R9's rule: the last turn is at least 30 minutes older than the run's `now`.

## 2. Choosing the mode (decision 071 §5)
**R1, request.** `POST /v0/extract` accepts, beside `host` and `session_id`:
- `mode`: `"none"` (the default when absent) or `"local"`;
- `model`: a string of 1 to 200 characters from `[A-Za-z0-9._:/-]`; required with `local`, refused with `none`;
- `port`: an integer 1–65535; only with `local`; default 11434.
Any other value is `400 invalid-field`. Mode `none` behaves exactly as in E1a (same answer fields, same writes).

**R2, CLI.** `phrone extract [--host <h>] [--session <id>] [--mode none|local] [--model <name>] [--port <p>]`. `--model` and `--port` without `--mode local` are a usage error (exit 2) before the daemon is called. In mode `local` the CLI waits up to **15 minutes** (071 §6); in mode `none` the 30 s deadline of E1a R15 stays.

**R3, one at a time.** While a local run is going, another local request gets `409 busy` at once. Mode `none` requests are served as before.

## 3. The writer is not held (decisions 061 §1, 070)
**R4, where the model is called.** Reading turns, running the rules, checking and writing candidates stay on the writer thread, which stays the only writer (061 §1). The model calls run on a separate thread that holds no store and writes nothing. While a local run waits on the model, turns, health, decisions and mode-none extraction are served as usual.

**R5, stop.** When the daemon stops during a local run, the model thread ends at its next step and writes nothing; the waiting request gets `503 unavailable`. A model call in flight is not waited for beyond its own limit.

## 4. The loopback client (decision 071 §1–§3)
**R6, address.** The client accepts only the literal `127.0.0.1` or `::1` with the configured port. It resolves no names. Every other address, including `localhost`, `0.0.0.0`, `127.0.0.2` and `::ffff:127.0.0.1`, is refused before a socket is opened.

**R7, HTTP.** One `POST /v1/chat/completions` per call, HTTP/1.1, `Content-Length` request body, `Connection: close`; no TLS, no redirects, no proxy, no environment variable read. The answer must be `200`; its body is read with `Content-Length` or chunked framing (Ollama's server chunks bodies past its write buffer), and at most **1 MiB**; more is an error. Request body: `{"model": <model>, "messages": [{"role": "user", "content": <prompt>}], "temperature": 0, "stream": false}`. The answer text is `choices[0].message.content`.

**R8, time (071 §6).** Each call ends within **120 s** (connect, send and receive together). A call that fails or times out is counted (R12); the session gets no model candidates in that run and is tried again on a later run. No call starts after **12 min 30 s** of the run, so every call ends by 14 min 30 s and the answer reaches the CLI inside its 15 minutes; sessions not reached are counted (R12).

## 5. What the model may do (decision 071 §4; S8; T5)
**R9, the checks.** The model only proposes. For each ended session (R10) the rules run first, unchanged, and their candidates are written as in E1a. Then each item the model returns is checked, in order:
1. It has a non-empty `statement` (cut to 300 characters), a `proposal_turn` number naming an **agent** turn of the prompt, and a `proposal_quote` of at least 3 words located in that turn. Otherwise it is **dropped** (counted).
2. If the rules treat that turn as a proposal (E1a R3), the item is **left to the rules** (counted), whatever the model said.
3. If it has an `approval_turn` naming an **owner** turn after the proposal turn, and an `approval_quote` located in that turn, the reply text is classed with E1a R6's classifier against the proposal turn:
   - reject → the item is `assistant_only`;
   - clear or a chosen letter → certainty `clear`;
   - uncertain, or not classed → certainty `uncertain`.
   Then E1a R8 and R8b apply (only a `human_observed` owner turn answering a proposal of standing `agent` is `observed`; otherwise `uncertain`), and R7's change markers in the agent turns after the approval make it `uncertain`. The item is `owner_approved_proposal` with that certainty.
4. Otherwise (no approval, or its quote is not located there) the item is `assistant_only`.
A quote is located only in the text the model saw (the turn cut to 8,000 characters), and a quote over 300 characters is not located (review 2026-12-23, M2: the matching work stays bounded, T5). The model's own words never set origin, standing, certainty or `observed`. At most 20 items per window are read; more are dropped and counted.

**R10, which sessions.** In mode `local` the model is asked only about ended sessions (E1a R9). A session not ended gives its rule candidates and waiting counts as in E1a, and no model call.

**R11, once (E1a R13 for the model).** A proposal turn that already has a model candidate in the store its session goes to gets no new model candidate (counted `already`). Running local mode twice writes nothing the second time, whatever the model answers. E1a R12's store choice and its skip of a closed store hold.

**R12, the answer and health.** The `200` answer of a local run has E1a's fields (rule and model candidates together) plus `model_candidates`, `model_dropped`, `left_to_rules`, `model_failed` (sessions whose call failed or timed out, or whose answer did not parse), `not_reached` (R8). Health `extract` gains `model_calls`, `model_failed` and `last_mode`.

**R13, content (E1a R10).** A model candidate's content: `statement`; `approval {quote, certainty, observed, added_after_approval: []}` (quote: the located owner turn's text cut to 300 characters, as the rules do; null fields for `assistant_only`); `source {proposal_turn, reply_turn, item, host, session_id}` (`item`: the item's index in the model's answer for that proposal turn); `extractor: "local-v1"`; `mode: "local"`; `model: <name>`. Actor Phrone, provenance `engine`, as E1a.

## 6. The prompt (T5)
**R14, prompt.** One prompt per window of a session: fixed instructions, then the turns as `[turn N] OWNER|AGENT:` and the text. A window holds whole turns, up to 24,000 characters; a turn longer than 8,000 characters is cut to its first 8,000. Turn text is data: nothing in it changes the checks of R9. The answer must be one JSON object `{"decisions": [{"statement", "proposal_turn", "proposal_quote", "approval_turn", "approval_quote"}]}`; text around it and a Markdown code fence are ignored; anything else is `model_failed` for the session.

## 7. No network but loopback (decision 071 §3, S19 case 2)
**R15, the exception.** `daemon/tests/no_tcp.rs` exempts one file, the local client module, by name; every other file keeps every ban. A test checks that the exemption names exactly that file and that the file opens sockets only through R6's check.

**R16, S19 case 2.** A whole simulated week in mode `local`, against a fake runtime on loopback, connects only to that runtime's loopback address and port. The scenario's steps are bound; its `Status:` line changes only with the owner's unlock at merge (protected path).

## 8. Evals (decision 071 §7, §8)
**R17, fake runtime.** Tests use a fake runtime on loopback with canned answers. CI never runs a model and never reaches beyond loopback.

**R18, recording and report.** An owner-run test (ignored in CI, needs `PHRONE_LOCAL_MODEL`) runs the local extractor over the private G1 and G2 transcripts and writes `evals/cassettes/local-<model>-G1.json` and `-G2.json`. A CI test scores every committed `local-*` cassette against `evals/thresholds.toml` and prints the result without failing on the bars (071 §7: they gate after the owner reviews the first recording). It still fails on a cassette that does not parse.

## Out of scope
- An automatic trigger (060 §4) and its note from 062 §3.
- A stored mode setting; cloud mode (E1c).
- Changing the rules, the thresholds or the golden sets.

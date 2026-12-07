# 060 — E1 scope: four parts, rules in mode none, loopback is local, CLI first

**Date:** 2026-12-07
**Origin:** the assistant proposed four scope questions with recommendations before E1's spec; the owner chose every recommendation.

## Context
- E1 as listed in the backlog covers three things: the extractor and the linker; the LLM modes none, local and cloud (decision 014); and scenarios S8, S9 and S19.
- Taken together, that is several items' worth of work. Each LLM mode brings its own risk:
  - local mode needs a connection to a model runtime;
  - cloud mode needs an API key, spending and a cap;
  - the linker needs golden set G3, and T6c, which builds G3, is parked on Y17.
- S19 asks for "zero network calls" in modes none and local. But a local runtime such as Ollama is reached over TCP on 127.0.0.1.
- Decision 014 promises that Phrone still works with no LLM. The scenarios S8 and S9 (approval quality, decision 030 §6) can be met by rules.
- D3 now captures turns live, so the input for extraction exists.

## Decision
1. **E1 is split into four items:**
   - **E1a:** the extractor pipeline over stored turns, with LLM mode `none` (rules); the provider trait (decision 014); and cassette replay for the L4 evals. Scenarios S8, S9 and S19 case 1.
   - **E1b:** local mode (Ollama or llama.cpp); S19 case 2.
   - **E1c:** cloud mode (Claude API, Batch API, cost preview before each run, monthly spending cap).
   - **E1d:** the linker (`same_as`, `assumes`), with T6c and G3.
2. **"Network call" (S19) means a connection to any address that is not loopback.** In local mode, the only connection allowed is to the configured runtime on 127.0.0.1 or ::1. The S19 test fails on any other connection.
3. **Mode `none` proposes decisions only, by rules:**
   - An agent proposal followed by the owner's approval ("a", "yes", "go ahead" and similar) becomes a candidate decision, with the approval quote and its certainty.
   - An unclear reply (such as "wothout") gives `approval: uncertain`.
   - A proposal the owner never approved stays assistant-origin and is never shown as the owner's decision (S8).
   - After an approval, additions are listed in `added_after_approval`, and a change to an approved part makes the decision uncertain (S9, decision 030 §6).
   - Mode `none` proposes no questions and no links. Each candidate's question is left for the owner to fill in at review (R1).
4. **Extraction runs from the CLI first:** `phrone extract [--session <id>]`, run on demand. Candidates go to the ledger as proposals. An automatic trigger in the daemon (after a session has been idle) comes later, once output quality is known.

## Consequences
- Backlog: E1 is replaced by E1a, E1b, E1c and E1d. R1 depends on E1a only, so review can start with the rule-based candidates.
- E1a adds no new dependency and makes no network call.
- E1b brings the HTTP client question (a new dependency), and E1c brings spending (the owner's cap). Each is decided in its own spec.
- The L4 thresholds apply to the modes that use a model. Mode `none` is measured on G1 and G2 and its results are reported, but whether the bars gate it is decided in E1a's spec. Rules may not reach decision recall 0.85.

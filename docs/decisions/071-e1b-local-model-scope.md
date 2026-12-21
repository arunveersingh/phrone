# 071 — E1b scope: a local model through a hand-written loopback client; the model only proposes

**Date:** 2026-12-21
**Origin:** the owner, answering Y37: "aligned with your recommendations" (A for Q1–Q7; Q8 left to the first recording). The questions and options are in `specs/E1b/scope-questions.md` on `wp/E1b`.
**Serves:** decisions 014, 057 §1 (T5), 060 §2 and §4; E1a R17 (provider trait) and R18 (no network); scenarios S8, S19 case 2.

## Decision
1. **HTTP client (Q1, A).** A small hand-written HTTP/1.1 client over `std::net::TcpStream`: one POST, `Content-Length` bodies, no TLS, no redirects, no proxies, and a size cap on the answer. No new dependency.
2. **Runtime API (Q2, A).** The OpenAI-compatible `POST /v1/chat/completions`, served by both Ollama and the llama.cpp server. The port (Ollama's default is 11434) and the model name are configured.
3. **Who connects (Q3, A).** The daemon calls the model. `daemon/tests/no_tcp.rs` gets one named exception, the local provider module. It resolves no names and accepts only the literal `127.0.0.1` or `::1`; any other address is refused before a socket is opened. A test checks the refusal; S19 case 2 checks that a simulated week makes no other connection.
4. **Trust (Q4, A).** The model only proposes. In local mode the rules run first, unchanged. Every model candidate must cite a proposal quote and an approval quote, both located with T6's matcher. `owner_approved_proposal` is given only when both are located; otherwise the candidate is `assistant_only`, or it is dropped and counted. The model's own words never set origin, standing or certainty. Where the rules already gave a proposal item, the rules win.
5. **Mode (Q5, A).** Chosen per run: `phrone extract --mode local --model <name> [--port <p>]`. The default stays `none`; no stored setting yet.
6. **Time limits (Q6, A).** 120 s per model call; in local mode the CLI waits up to 15 minutes. A session whose call times out is skipped and counted, never half-written.
7. **Evals (Q7, A).** Tests use a fake runtime on loopback with canned answers; CI never runs a model. An owner-run script records `evals/cassettes/local-<model>-G1.json` and `-G2.json` with a real model. E1b reports their scores against the bars without gating; the bars gate once the owner has reviewed the first recording.
8. **Model (Q8).** Any instruct model the owner already has in Ollama, chosen at the first recording.

## Consequences
- E1b can be specified. It is tier 1 (it writes proposals; T5).
- At merge, S19's `Status:` line changes; that is a protected path, so it needs the owner's unlock and trailer.
- E1c (cloud) follows the same answers where they apply. It still waits for the owner's monthly spending cap.

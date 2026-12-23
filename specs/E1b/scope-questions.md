# E1b — scope questions (before the spec)

**Item:** LLM mode `local` for extraction (Ollama or llama.cpp on loopback); S19 case 2. **Serves:** decisions 014, 060 §2, §4; 057 §1 (injection, T5); E1a R17 (provider trait), R18 (no network). Tier 1 (writes proposals; T5).

Each question has options and a recommendation (marked). Nothing is built before the answers.

**Q1. HTTP client.** The runtime is reached over HTTP on 127.0.0.1.
- **(A, recommended)** A small hand-written HTTP/1.1 client over `std::net::TcpStream`: one POST, `Content-Length` bodies, no TLS, no redirects, no proxies, a size cap on the answer. About 150 lines, no new dependency, and less surface to audit.
- (B) The `ureq` crate (blocking; with default features off, still several new crates).
- (C) `reqwest` (async stack; many crates).

**Q2. Runtime API.**
- **(A, recommended)** The OpenAI-compatible `POST /v1/chat/completions`. Ollama and the llama.cpp server both serve it, so one client covers both. Configured: port (Ollama's default is 11434) and model name.
- (B) Ollama's native `/api/chat` only.

**Q3. Who connects, and the TCP ban (E1a R18).**
- **(A, recommended)** The daemon calls the model, as it already runs extraction. `daemon/tests/no_tcp.rs` gets one named exception: the local provider module. That module resolves nothing and accepts only the literal `127.0.0.1` or `::1`; any other address is refused before a socket is opened. A test checks the refusal, and S19 case 2 checks a simulated week makes no other connection.
- (B) The CLI calls the model and sends the result to the daemon. The CLI would then need the turns' text, which today never leaves the daemon.

**Q4. How far the model is trusted (S8, decision 057, T5).**
- **(A, recommended)** The model only proposes. In local mode the rules run first, unchanged. The model's output is then checked:
  - Every model candidate must cite a proposal quote and an approval quote. Both are located with T6's matcher: the proposal in an agent turn, the approval in a later owner turn.
  - `owner_approved_proposal` is given only when both are located that way. The approval's certainty and `observed` follow the owner turn's standing, as the rules do (E1a R8).
  - Anything else becomes `assistant_only`, or is dropped and counted when its quotes are not found.
  - The model's own words never set origin, standing or certainty.
  - A model candidate for a proposal item the rules already gave is left out, so the rules win.
- (B) Trust the model's origin label.
- (C) Local mode replaces the rules.

**Q5. Choosing the mode.**
- **(A, recommended)** Per run: `phrone extract --mode local --model <name> [--port <p>]`, passed to the daemon in the request. Default stays `none`; no stored setting yet (decision 060 §4, CLI first).
- (B) A stored setting in the daemon's config.

**Q6. Time limits.** A local model can take tens of seconds per call, but `phrone extract` waits 30 s today.
- **(A, recommended)** 120 s per model call. In local mode the CLI waits up to 15 min. A session whose call times out is skipped and counted, never half-written.
- (B) Other numbers (yours).

**Q7. Evals (harness §5; decision 060: the L4 bars apply to modes that use a model).** CI never runs a model.
- **(A, recommended)** Tests use a fake runtime on loopback with canned answers. An owner-run script records `evals/cassettes/local-<model>-G1.json` and `-G2.json` with a real model on your machine. E1b reports their scores against the bars, without gating; the bars gate once you have reviewed the first recording.
- (B) The bars gate the first recording at once.

**Q8. Which local model** to record with first: your pick (any instruct model you have in Ollama), or leave it to the first recording.

**At merge (not a choice):** S19's `Status:` line becomes active with your unlock and trailer (protected path).

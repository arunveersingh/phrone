# S0 — Requirements

**Serves:** decision 026 (threat model before core code; the observed agent is a same-user attacker; downgraded integrity claim; planned mitigations; embedded mode is self-asserted), formal-model §3 (crypto-shredding: per-decision keys, the chain hashes the ciphertext, forget = destroy key + purge indexes; G3), §2 (hash chain), §11 (I1, I5, I6); red-team review 2026-11-08 security findings F3, F9, F10, F13, F24 (and F19 compiled files leaking to shared repos); decisions 005, 009, 014, 033, 034, 036.

## User-visible behaviour (the document `docs/security/threat-model.md`)
- R1 **Sections**, as level-2 headings in this order: `## 1. Scope and assets`, `## 2. Attackers`, `## 3. Threats`, `## 4. What Phrone claims`, `## 5. Forgetting`, `## 6. Out of scope`, `## 7. Open questions`.
- R2 **Attackers** (§2) are listed as `- **A<n>** <name>: <capability>` and include at least: the same-user agent, including a prompt-injected one (A1, decision 026, F3); poisoned mined or captured content (F10); an in-process embedder (F13); another local process or a browser reaching a loopback port (F24); offline access to disk or backups (F9); teammates and shared repositories receiving compiled files (F19).
- R3 **Threats** (§3) are one markdown table with exactly the columns `ID | Attacker | Asset | Attack | Impact | Mitigation | Status | Verified by`. Every row: ID `T<n>` (unique, numbered from 1 without gaps), Attacker = one or more `A<n>` ids defined in §2, every cell non-empty.
- R4 **Status** is exactly one of: `decided (NNN)` naming an existing decision file `docs/decisions/NNN-*.md`; `planned (<WP id>)` naming a backlog item id; `open (Q<n>)` naming an open question listed in §7. Nothing is shown as mitigated that is not decided.
- R5 **Verified by** names an invariant (`I<n>`), a scenario (`S<nn>`), a backlog item, or `none yet`.
- R6 **Claims** (§4) contain decision 026's wording verbatim: "history the agent changes is detectable once anchored; the agent cannot silently promote itself". The document never claims the opposite: the phrases "cannot rewrite", "can't rewrite", "nobody can rewrite" and "tamper-proof" do not appear (case-insensitive). §4 states that embedded-mode records are self-asserted (decision 026, F13).
- R7 **Forgetting** (§5) states that the chain hashes the ciphertext, never the plaintext (formal-model §3); forget destroys the per-decision key and purges derived indexes; and it lists what forget cannot reach (at least: backups, SQLite WAL/free pages, compiled files already committed or pushed, cloud LLM providers that saw excerpts — F9). The user-facing name is "Forget locally" (F9).
- R8 **Coverage of the review:** each of F3, F9, F10, F13, F24 is cited in at least one threat row (Attack, Mitigation or Status cell).
- R9 **Open questions** (§7) are `- **Q<n>** …` items; every `open (Q<n>)` status refers to one, and every Q is referenced by at least one threat. Open questions also go to `needs_you` in the backlog (one item listing them).

## Check
- R10 `tests/ci/threat_model_test.sh` checks R1–R9 mechanically (TAP; runs in the `harness` gate). It also checks itself on small fixture documents (a good one passes; each broken variant fails).

## Out of scope
- Implementing any mitigation; the API/socket design.

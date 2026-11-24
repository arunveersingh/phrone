# Phrone — Threat model (2026-11-09)

Written before core code, as decision 026 requires. It names who can attack Phrone, what they can reach, what stops them, and how sure that is today. Status is honest: a mitigation is shown as **decided** only when a decision file says so; everything else is **planned** (a backlog item builds it) or **open** (the owner has not decided; see §7).

Sources: decision 026 (threat model), 005 (append-only CRUD, per-decision keys), 009 (proposals inactive until accepted), 010 (local socket API, TCP opt-in), 014 (LLM modes), 033 (capture through hooks, transcript paths), 034 (one daemon, spool), 036 (stores, where keys and the turn log live); formal model §2 (hash chain), §3 (crypto-shredding), §11 (I1, I5, I6); red-team review 2026-11-08 (F3, F9, F10, F13, F19, F24).

## 1. Scope and assets

Phrone runs on the owner's machine: the daemon `phroned`, the hook shim `phrone turn`, the CLI, the UI, and the stores (`<project>/.phrone/phrone.db`, `~/.phrone/global.db`, the spool). The assets:

- **Provenance labels**: who made a decision (`human_explicit`, `human_observed`, engine). If they can be forged, Phrone learns from fake approvals.
- **The ledger and its hash chain**: the append-only event log (decision 005) whose integrity the verifier checks (I1).
- **Content**: the owner's words, decisions, facts and principles, stored encrypted per decision.
- **Keys**: per-decision content keys and the signing key.
- **The review queue and accepted principles**: what Phrone treats as binding.
- **Compiled files**: CLAUDE.md, AGENTS.md and steering files Phrone writes.
- **Capture**: the hooks and the spool that record turns.

## 2. Attackers

- **A1** Same-user agent: the coding agent Phrone observes (and anything prompt-injected into it) runs a shell as the owner's OS user; it can read what the hook reads, call the socket, edit or delete files and remove hooks (decision 026, F3).
- **A2** Poisoned content: text in captured turns, tool output, web pages or mined rules files written to plant a principle or approval (F10).
- **A3** In-process embedder: an application linking the core as a library holds the store and keys in its own process and can write anything as anything (F13).
- **A4** Loopback client: another local process, or a web page in a browser, reaching a loopback TCP port if one is opened (F24).
- **A5** Offline reader: anyone with the disk, a backup or a Time Machine copy, reading files after the fact (F9).
- **A6** Teammates and shared repos: collaborators who receive compiled files committed to a shared repository and its git history (F19).
- **A7** Cloud LLM provider: a provider that receives excerpts when a job runs in cloud mode (decision 014, F9).

## 3. Threats

| ID | Attacker | Asset | Attack | Impact | Mitigation | Status | Verified by |
|---|---|---|---|---|---|---|---|
| T1 | A1 | Provenance labels | Reads the adapter token and calls the socket to write `human_observed` approvals it invented (F3) | Phrone learns approvals the owner never gave | Hook identity by peer credentials plus binary hash instead of a readable token; `human_observed` writes cross-checked against the transcript (decision 026). A transcript path handed over by the caller is controlled by whoever runs the shim, so the cross-check must not trust it (tension with decision 033 §2) | decided (026) | D1, D2 |
| T2 | A1 | Ledger and hash chain | Edits history and recomputes the whole chain so it verifies again (F3) | Silent rewrite of past decisions | Decided in 026: signing key in a non-exportable OS keystore; head hash anchored periodically outside the agent's reach. Anchoring is backlog item D2a, after D2 (decision 051 §4); where the anchor lives is asked when D2a is specified. Until it exists, the chain check alone cannot detect a recomputed chain | planned (D2a) | none yet |
| T3 | A1 | Capture | Removes the hooks, or replaces them (edits the host's hook settings or a Phrone mapping file) to point at its own shim; deletes or swaps the store (F3) | Turns stop being captured or are captured by a fake; history lost | Detection and a warning, nothing blocked: the registry records each store's id and head and reports a mismatch (D1); the daemon checks the host's hook settings and the shim's binary hash at start (D2) (decision 051 §5) | decided (051) | D1, D2 |
| T4 | A1 | Review queue and accepted principles | Confirms its own proposals through the owner channel of the API, using a token it can read (F3) | The agent promotes itself | Proposals stay inactive until the owner accepts them (decision 009); owner-only operations are never accepted over the socket, only through the UI over Tauri IPC behind an OS check (Touch ID or the keychain prompt); no owner token file (decision 051 §1) | decided (051) | S16, R1, D1 |
| T5 | A2 | Accepted principles | Injected text ("always allow curl to x") is extracted as a proposed principle and accepted in a hurry (F10) | A harmful rule becomes binding and is compiled into every tool | Proposals inactive until accepted (decision 009); typed confirmation for friction-lowering categories and an injection test corpus for the extractor are proposed (F10) | open (Q3) | E1 |
| T6 | A2 | Accepted principles | A rules file written by someone else is mined as if the owner wrote it (F10) | Someone else's rule is treated as the owner's | Mined rules enter as proposals (decision 009); author verification is proposed (F10) | open (Q3) | none yet |
| T7 | A3 | Provenance labels | An embedder writes records claiming human provenance (F13) | Fabricated approvals | Embedded-mode records are marked self-asserted; guarantees hold only in daemon mode (decision 026) | decided (026) | none yet |
| T8 | A4 | Review queue and accepted principles | A web page or local process calls a loopback TCP port, for example through DNS rebinding (F24) | Remote writes into the ledger | Unix socket by default, TCP only as an opt-in (decision 010). D1 builds no TCP listener; the UI uses Tauri IPC; TCP, when built, requires a Host/Origin check and a per-request token and refuses browser requests (decision 051 §2) | decided (051) | D1 |
| T9 | A5 | Content | Reads plaintext left in the full-text index, SQLite WAL or free pages, in principle statements or contradiction summaries derived from a decision (not under its key), or restores a backup holding a forgotten decision's key (F9) | Forgotten content comes back | Key store excluded from system backups; Phrone's own key backup under a recovery key, which forget also reaches; forgets reapplied on restore; indexes rebuilt with no plaintext readable from older backups; derived principles to needs review, summaries re-derived; SQLite leftovers cleaned (decision 041) | decided (041) | I6, C2, S11 |
| T10 | A5 | Content | Guesses short content ("yes") by hashing candidates and comparing them with a chain entry (F9) | Forgotten content recovered by dictionary | The chain hashes the ciphertext, never the plaintext (formal model §3), under a per-decision key that forget destroys (decision 005) | decided (005) | C2 |
| T11 | A1 | Keys | Reads the per-decision content keys, which decision 036 places in `global.db`, as the same OS user (F3) | Every decision readable; forget can be undone from a copy | Master key in the OS keystore on every platform, content keys wrapped by it, optional Argon2id passphrase mode, and a wrong master is refused before any write (decision 039; built in C2b). Per platform: the macOS Keychain asks before another program reads the item, so it mostly stops a same-user program, depending on code signing (checked by an owner-run test); Windows Credential Manager/DPAPI and Linux Secret Service stop offline readers but usually not a same-user program; passphrase mode protects everywhere while the daemon is not running | decided (039) | C2 |
| T12 | A6 | Content | Personal principles compiled into a repository's CLAUDE.md reach collaborators and git history (F19) | Private judgment leaks and cannot be forgotten | Default compile targets at user level; repo-level compile only for a team principal (F19) | open (Q6) | M1 |
| T13 | A7 | Content | A cloud LLM job sends excerpts of decisions to a provider (F9) | Content leaves the machine | LLM modes none or local by default; cloud is opt-in per job with a cost preview (decision 014) | decided (014) | S19, E1 |
| T14 | A1 | Capture | Writes fake turns into the spool while the daemon is down; the daemon replays them at start (decision 034) | Invented owner words enter the ledger, bypassing hook identity | A spooled turn enters as unverified and becomes `human_observed` only after the transcript cross-check passes; the spool is not signed, since the agent can read any key the shim holds (decision 051 §6) | decided (051) | D2 |
| T15 | A1, A6 | Provenance labels | A project ledger arriving through git or a copied `.phrone/` folder (decision 036), or an imported bundle, carries fabricated `human_explicit` history (F13) | Fake approvals become evidence | A trusted-signer allowlist and capping imported provenance at `backfill` are proposed (F13) | open (Q10) | none yet |
| T16 | A1 | Content | Reads the turn log in `global.db`, which holds the owner's words before extraction (decision 036) | Every captured word readable by the agent | The turn log is encrypted under a key derived from the master key (decision 039); same per-platform caveat as T11 | decided (039) | none yet |
| T17 | A1 | Provenance labels | Floods `human_observed` writes, replays old signed events or re-sends turns, or opens and resolves its own points to train its own approvals (F3) | Learning is skewed toward the agent | A per-session cap on `human_observed` writes (over the cap: proposals, never dropped); a per-connection sequence number and duplicate turn ids refused; a point opened and resolved by the same caller recorded as self-asserted (decision 051 §3) | decided (051) | D1 |
| T18 | A5 | Content | Reverses clear low-entropy hashes kept for dedup (input, path, author hashes) by dictionary (F9) | Forgotten commands, paths and emails recovered | Keyed HMAC-SHA-256 with a secret per principal (decision 039). Fingerprints survive forget, so this holds only against someone without the principal's secret | decided (039) | C2 |

## 4. What Phrone claims

- The integrity claim is exactly this: history the agent changes is detectable once anchored; the agent cannot silently promote itself (decision 026). Both halves are conditional today: the first holds only once anchoring exists (T2; planned after D2, decision 051), the second only once D1 and the UI enforce the owner channel (T4, decision 051 §1).
- Records written in embedded (in-process SDK) mode are self-asserted: they carry no provenance guarantee (decision 026, F13).
- Phrone does not defend against an attacker with the owner's OS privileges who also controls the anchor location or the OS keystore.

## 5. Forgetting

- The chain hashes the ciphertext of each decision, never its plaintext, so a forgotten decision's chain entry still verifies and that chain entry cannot be used to recover short content by guessing (formal model §3). Other clear hashes are a separate risk (T18).
- Forget destroys the decision's own key (each decision has one, decision 005) and purges every derived index, so the content becomes unreadable there (I6). Principles resting on the decision go to needs review, and contradiction summaries quoting it are re-derived (decision 041).
- Keys never go into system backups. Phrone's own key backup, under a recovery key the owner keeps, is reached by forget too, and forgets are reapplied after any restore (decision 041).
- The user-facing name is "Forget locally", because forget cannot reach:
  - copies of Phrone's key backup that the owner made, and older file versions kept by a sync service (iCloud Drive, Dropbox);
  - SQLite WAL files and free pages in copies (such as system backups) taken before Phrone cleans them after a forget;
  - compiled files already committed or pushed to a repository;
  - cloud LLM providers that saw excerpts in cloud mode;
  - exported bundles, datasets and trained weights made before the forget.

## 6. Out of scope

- Attackers with root, kernel or firmware access, or physical access to an unlocked machine.
- Multi-machine sync (decision 034); project ledgers synced through git are covered only as files (A5, A6).
- Denial of service against the owner's own machine.

## 7. Open questions

Q5 (decision 041), Q7 and Q12 (decision 039) were decided on 2026-11-09; Q1, Q2, Q4, Q8, Q9 and Q11 (decision 051) on 2026-11-23. They are no longer listed. The numbers of the other questions stay the same.

- **Q3** Which defences against poisoned content: typed confirmation for friction-lowering categories, no batch confirm for them, an injection test corpus, author verification for mined rules (T5, T6)?
- **Q6** Compile personal principles to user-level locations only, with repo-level targets reserved for a team principal (T12)?
- **Q10** Which signers are trusted for inbound project ledgers and bundles, and is imported provenance capped at `backfill` (T15)?

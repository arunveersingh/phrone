# S0 — Design
- The check is a POSIX sh TAP test using awk/grep: `check_doc <file> <repo-root>` prints `VIOLATION <rule> <detail>` lines and returns non-zero on any violation; cases run it on the real doc (expect none) and on fixture docs under `$TMPDIR` (one per rule, each must produce its violation). Backlog ids are read from `backlog/backlog.yaml` (`- id: <X>` lines); decisions from `docs/decisions/NNN-*.md`.
- `check_doc` takes the repo root so fixtures can point at the real decisions and backlog.
- The document is written after the check exists (tests first).

## After review (independent security review)
- Overclaims fixed: T11 (only the signing key is decided for the keystore; content keys sit in global.db per 036) and T2 (anchoring decided but unplanned) are now open; T10 cites formal model §3 for ciphertext hashing; T1 no longer trusts a caller-supplied transcript path; §4 states both halves of the 026 claim are conditional; §5 limits the guessing claim to the chain entry and lists derived principles, key-store backups and trained weights.
- Verified-by fixed: T4 → S16, R1; T2 → none yet; T1 → D1, D2; T13 → S19, E1; T10 → C2.
- Added threats T14–T18 (spool tampering, inbound ledgers and bundles, plaintext turn log, human_observed flooding and replay, clear dedup hashes) and questions Q7–Q12.
- These are semantic errors (does decision NNN really decide this?). The structural check cannot catch them, so no mechanical regression test was added; the security review is the gate for this class.

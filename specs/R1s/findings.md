# R1s — Findings

**Status:** done. Probe run by the owner on 2026-12-09 (raw output: `specs/R1s/results/2026-12-09.txt`). Step 1c and Q4 were settled by the owner in decision 066 (2026-12-11): the `objc2` crates inside `phrone-sys`; step 1c closed. **Open for the owner (Y41):** decision 065 §1 names a keychain item with a user-presence access control as the check; these findings and 066's context go with LocalAuthentication instead, but 066 does not say it amends 065 §1. R1a waits for that to be recorded.

## Before the probe (what is known, 2026-12-08)
- **In the build sandbox** the LocalAuthentication helper cannot be reached (`la-can`: error 4099). This is the sandbox, not macOS: the probe must run outside it.
- **Rust routes and their cost:**
  - Keychain with user presence: `security-framework` 3.7.0 (already in the lock, through `keyring` 3.6.3; MIT OR Apache-2.0). It exposes `AccessControlOptions::USER_PRESENCE` and `use_protected_keychain()`. No new crate and no `unsafe` in our code. Open: whether an unsigned binary may write to the data-protection keychain (it may need a keychain-access-groups entitlement, error -34018), and whether the file-based keychain honours a user-presence access control at all.
  - LocalAuthentication: `objc2-local-authentication` 0.3.2 with `objc2` 0.6.5, `block2` 0.6.2, `objc2-foundation` 0.3.2: four new crates, licences allowed by deny.toml; calls go through `unsafe` blocks in our code (Objective-C messaging), which belongs in `phrone-sys` (decision 052: the only crate allowed `unsafe`).
  - Hand FFI in `phrone-sys`: `objc_msgSend` and a block literal by hand; no new crate, more `unsafe`, easy to get wrong. Not preferred unless the owner rules out new crates.
- **Q5, first reading (to confirm with the results):** the check runs inside `phroned`'s own process, and A1 cannot answer the system prompt (Touch ID or the login password). A1 can make the prompt appear (prompt fatigue, decision 065 consequences) and, being the same user, could replace the `phroned` binary itself (threat T1, outside this check).

## After the probe (2026-12-09, macOS 26.7.3, arm64, Aqua session)
Raw output: `specs/R1s/results/2026-12-09.txt`.

| Case | Call | Result |
|---|---|---|
| 1 plain process, terminal | `la-can` owner / biometrics | available, Touch ID present |
| 1b plain process, pass the prompt | `la-eval` | passed, 2.9 s |
| 1c plain process, **Cancel** asked | `la-eval` | **passed, 1.5 s** (open, see below) |
| 2 keychain, data-protection item with user presence | `kc-add-dp` | fails -34018 "A required entitlement isn't present" |
| 2 keychain, file-based item with user presence | `kc-add-legacy` | fails -34018 too (possibly not the file-based keychain at all, see Q3) |
| 3 launchd job in the GUI session, no terminal | `la-eval` | prompt shown and passed, 1.5 s |
| 4 locked screen | `la-eval` | waited 38 s; owner saw the lock screen waiting for the fingerprint; passed after unlocking (not shown: whether the unlock touch itself answered the request, see Q2) |
| 5 no GUI session (ssh) | — | not run (optional) |

**Step 1c (closed, decision 066 §2).** The script asked the owner to press Cancel; the probe printed `passed`. The owner does not remember pressing Cancel, and by their account touched the sensor on a re-run (decision 066 §2; the script empties the results file at each run, so the committed file holds one run only). The probe prints `passed` only when the system's reply has `ok = YES` (`presence-probe.m`, `la-eval`: `passed = ok`; `detail = ok ? @"passed" : …`; checked again 2026-12-20), so a cancel cannot print `passed`. The cancel path itself was not observed on the owner's machine: R1a's tests must include "cancel → refused".

### Answers
- **Q1.** Yes for both: (a) a plain process and (b) a launchd job in the owner's GUI session both raise the prompt.
- **Q2.** (a) Locked screen: the check does not fail; it waits (38 s here) and passed after the owner unlocked. Not shown by the run: whether the unlock touch itself answered Phrone's request, or a separate prompt with Phrone's reason appeared after unlocking. If the former, the owner approves without seeing Phrone's reason, which weakens the prompt-fatigue mitigation of decision 065 (Consequences); R1a's owner-run tests must check it, not assume it. R1a needs a timeout so a request does not hang while the owner is away. (b) No GUI session: not measured. (c) No Touch ID: not measured on this machine; `deviceOwnerAuthentication` falls back to the password by Apple's documentation, not by this probe.
- **Q3.** LocalAuthentication works for an unsigned development build. The keychain route does not: both item kinds fail -34018 without a signed binary carrying an entitlement. The "legacy" add still sets `kSecAttrAccessControl` (`presence-probe.m`, `addItem`), which may send the item to the data-protection keychain anyway (inference, not measured); so whether the file-based keychain honours user presence at all stays open. It can be looked at again once there is a signed build; nothing here needs it.
- **Q4.** LocalAuthentication is not in `security-framework`. Two ways from Rust, both inside `phrone-sys` (decision 052): the `objc2` crates (four new dependencies, licences allowed) or hand FFI (no new crate, more `unsafe`). Decided (decision 066 §1): the four `objc2` crates, used only inside `phrone-sys`; noted in R1a's spec and checked by cargo-deny (gate 6).
- **Q5.** Unchanged from the first reading: the prompt is drawn by the system, so A1 (a same-user agent) cannot answer it; A1 can make it appear (prompt fatigue, decision 065) and could replace the `phroned` binary (T1, outside this check). If a lock-screen unlock answers a pending request (Q2a, not shown), A1 could time a request for when the owner is away, so the owner's next unlock approves it without seeing the reason; R1a's timeout narrows that window.

## For R1a
- Mechanism: LocalAuthentication, `deviceOwnerAuthentication` (Touch ID, password fallback), evaluated inside `phroned`; reached through `objc2-local-authentication` in `phrone-sys` (decision 066).
- A timeout on the check (Q2a: on a locked screen it waits for the owner); the probe used 120 s with `invalidate`.
- Tests: pass → allowed; cancel → refused (066 §2); timeout → refused; LocalAuthentication unavailable (the build sandbox gives 4099) → refused with a reason, never allowed.
- Not measured: no GUI session (ssh), a Mac without Touch ID, and whether an unlock answers a pending request (Q2a); to measure when R1a's owner-run tests run.
- Independent review of these findings (2026-12-20): Q2a and Q3 claims narrowed, the 065 §1 / 066 gap sent to the owner (Y41), the re-run source stated, the probe script fixed to delete the last run's `bg.out` / `bg.err` before case 3.

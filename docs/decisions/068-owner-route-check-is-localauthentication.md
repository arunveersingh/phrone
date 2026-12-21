# 068 — The owner route's presence check is LocalAuthentication (amends 065 §1)

**Date:** 2026-12-21
**Origin:** the owner, answering Y41: "I agree with your recommendations" (option A).
**Serves:** threat T4; scenario S14; decisions 065, 066.
**Amends:** decision 065 §1, the sentence "On macOS that is a keychain item with a user-presence access control". Everything else in 065 stands.

## Context
Decision 065 §1 named a keychain item with a user-presence access control as the macOS presence check. The R1s probe showed that this fails for an unsigned build (-34018; it needs a signed, entitled binary). LocalAuthentication (`deviceOwnerAuthentication`: Touch ID, with the login password as fallback) works from a plain process, from a launchd job in the GUI session and on the locked screen. Decision 066 chose the `objc2` crates to reach LocalAuthentication but did not say that it replaces the keychain item, so R1a would have rested on a mechanism no decision stated (Y41).

## Decision
1. On macOS, `phroned` runs the owner route's presence check with LocalAuthentication, policy `deviceOwnerAuthentication`, reached through the `objc2` crates inside `phrone-sys` (decision 066). The keychain item of 065 §1 is not used.
2. A keychain item with user presence may be looked at again once a signed, entitled `phroned` exists. That would be a new decision.
3. R1a's owner-run tests include the open question from the R1s review (findings Q2a, Q5): on a locked screen, whether the unlock touch itself answers a waiting request without Phrone's reason being shown. If it does, that goes to the owner before R1a merges.

## Consequences
- R1a can be specified. R1b, E1e, P1, K1 and L1 wait only on R1a.
- The strength is unchanged: both mechanisms ask the person at the machine for Touch ID or the login password. 065's residual (prompt fatigue) stands.
- T4's wording names LocalAuthentication.

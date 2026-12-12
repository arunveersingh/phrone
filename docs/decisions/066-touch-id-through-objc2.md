# 066 — Touch ID from Rust through the objc2 crates; R1s step 1c closed

**Date:** 2026-12-11
**Origin:** R1s findings (Q4) and Y30. The assistant recommended the `objc2` crates; the owner chose them.

## Context
The R1s probe showed LocalAuthentication works for an unsigned development build (terminal, launchd job in the GUI session, locked screen), while keychain items with user presence fail -34018 without a signed, entitled binary. LocalAuthentication is not in `security-framework`. Two ways from Rust: the `objc2` crates (`objc2-local-authentication` 0.3.2, `objc2` 0.6.5, `block2` 0.6.2, `objc2-foundation` 0.3.2; licences allowed by deny.toml) or hand-written FFI in `phrone-sys` (`objc_msgSend` and a block literal by hand).

## Decision
1. R1a reaches LocalAuthentication through the four `objc2` crates, used only inside `phrone-sys` (decision 052: the only crate allowed `unsafe`). The new dependencies are noted in R1a's spec and checked by cargo-deny (gate 6).
2. Probe step 1c is closed. The owner does not remember whether they pressed Cancel; on the re-run they touched the sensor. The probe prints `passed` only when the system reply has `ok = YES` (`presence-probe.m`, `la-eval`), so a cancel cannot print `passed`. R1a's tests must include "cancel → refused".

## Consequences
- Four new crates in `phrone-sys` (macOS only); hand-written Objective-C blocks are avoided.
- The cancel path is not yet observed on the owner's machine; R1a's test is the check.

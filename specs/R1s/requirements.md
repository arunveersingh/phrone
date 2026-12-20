# R1s — Requirements (spike)

**Serves:** decision 065 §1, §2 (owner route, presence check run by `phroned`); decision 051 §1 (amended); threat T4. No scenario changes; R1a is specified from the findings.

**Tier 2** (spike, decision 048): no shipped code. Output: `specs/R1s/findings.md`, the probe in `specs/R1s/probe/`, an owner-run result.

## Questions the spike must answer (decision 065 §2)
- **Q1.** Does macOS show the presence prompt (Touch ID or the login password) when the check runs in (a) a plain process started from a terminal and (b) a background process with no terminal (a launchd job in the owner's GUI session)?
- **Q2.** What happens with (a) a locked screen, (b) no logged-in GUI session (ssh), (c) no Touch ID hardware (password only)?
- **Q3.** Which mechanism works for an unsigned development build of `phroned`: LocalAuthentication (`LAContext.evaluatePolicy(.deviceOwnerAuthentication)`), or a keychain item with a user-presence access control (data-protection keychain, which may need an entitlement, or the file-based keychain)?
- **Q4.** How Rust reaches the mechanism that works: `security-framework` 3.7 (already in the lock through `keyring`; keychain only), the `objc2` crates (`objc2`, `block2`, `objc2-foundation`, `objc2-local-authentication`: new, licences MIT / Zlib OR Apache-2.0 OR MIT, all allowed by deny.toml), or hand FFI in `phrone-sys` (`unsafe`, Objective-C blocks by hand).
- **Q5.** Is the result of the check usable as "a person at this machine approved this request" against attacker A1 (decision 026: same-user agent)? What A1 can and cannot do around it.

## Method
- The probe is Objective-C (`specs/R1s/probe/presence-probe.m`; Swift does not build here: the Command Line Tools SDK and compiler versions differ). It calls the same system APIs Rust would.
- The prompt needs the owner at the machine, and the sandbox of the build session blocks the LocalAuthentication helper (`la-can` gives error 4099, "Couldn't communicate with a helper application"). So the probe is owner-run: `sh specs/R1s/probe/run-probe.sh` in the owner's own Terminal.

## Out of scope
- Building the owner route (R1a). Linux and Windows (decision 065 §1: no owner route there).

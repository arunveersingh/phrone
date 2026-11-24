# 052 — D1 spec answers (Y25: Q1–Q11)

**Date:** 2026-11-23
**Origin:** the owner, on the D1 spec questions (`specs/D1/requirements.md` §6): "i agree with your recommendations".
**Serves:** D1; decisions 026, 033, 034, 036, 039, 040, 051.

## Decision
1. **Q1, peer credentials:** `nix` 0.29 (MIT) becomes a direct dependency of `phroned` for the caller's uid and pid on macOS (`LocalPeerCred`, `LocalPeerPid`) and Linux (`PeerCredentials`). The caller's executable path on macOS (`proc_pidpath`) was to come from the `libproc` crate (A), with the owner's agreed fallback: a tiny workspace crate `phrone-sys`, the only place `unsafe` is allowed, for that one call if `libproc` failed the check. Check result (2026-11-23): `libproc` 0.15.0 is MIT and maintained, but its macOS build runs `bindgen`, which needs `libclang` and a tree of build-time crates. Settled by the owner as `phrone-sys` (below). Linux reads `/proc/<pid>/exe` with std.
2. **Q2:** the expected hash is the `phrone` shim in the same directory as the running `phroned`, computed at start; hashed once per connection, cached by (device, inode, size, mtime, ctime); a mismatch stores the turn as `unverified`, never refused.
3. **Q3:** the turn log is its own store, `turns.db` (a C1/C2 `Store` with its own chain, events `turn.captured`, text encrypted under a per-session content key in `keys.db` wrapped by the master). This **amends decision 036 §1**, which put the turn log in `global.db`. Decision 039 §2's "a key derived from the master key" is read as "protected by the master key", as C2 does for content keys.
4. **Q4:** a cap of 200 owner turns per `(host, session_id)`; turns over the cap are stored with standing `over_cap`, never dropped; anything extracted from them later enters only as a proposal. No per-binary cap in D1.
5. **Q5:** D1 ships the rule `same_caller` (same connection or same pid), tested, unbound; the item that ships decision points binds it and adds the record-format change. T17's third rule is not marked verified by D1.
6. **Q6:** the socket serves `health` and `turns.append` only; `turns.append` is added to `spec/api-v0.md` as §4.10. Owner-only routes answer `owner-only`, every other route `not-in-subset`.
7. **Q7:** store id is a random UUID in the store's `meta` table; `projects.toml` is a strict hand-parsed subset written atomically; the daemon never accepts a mismatch on its own.
8. **Q8:** registering a project is owner-only, never on the socket; a library call in D1.
9. **Q9:** D1 covers macOS and Linux; Windows is follow-up D1w.
10. **Q10:** a new workspace member `daemon/`, package `phroned`.
11. **Q11:** tests that need a bound socket are `#[ignore = "owner-run: needs socket bind"]`; the owner runs them before merge. Allowing socket binding in the sandbox is the owner's setting, whenever convenient.

## Q1, macOS executable path (settled)
- Options were **libproc** (no `unsafe` in our code; `bindgen` and `libclang` at build time) or **`phrone-sys`** (about 20 lines over `libc`, already in the lock).
- Owner, 2026-11-23 (Y26): "I agree with phrone-sys recommendation". A workspace crate `phrone-sys` wraps `proc_pidpath` on macOS behind a safe function. It is the only crate allowed `unsafe` (`#![deny(unsafe_op_in_unsafe_fn)]`, each `unsafe` block with a `// SAFETY:` comment, every other crate keeps `forbid(unsafe_code)`). It depends on `libc` only, already in the lock (a new direct dependency of `phrone-sys`, no new crate in the lock). Its safe wrapper gets its own tests and the mutation run.

## Consequences
- Gate 6: new direct dependencies `nix` (for `phroned`) and `libc` (for `phrone-sys`; already in the lock); one crate with `unsafe`, noted here and in D1's design.
- Decision 036 §1 changes: `turns.db` joins `global.db`, `keys.db` and `projects.toml` under `$PHRONE_HOME`.
- Four D1 tests are owner-run until the sandbox allows socket binding.

# C2b — Requirements (OS keystores, passphrase mode, wrong-master detection)

**Serves:**
- decision 039 §1, §3 and §4 (a master key in the OS keystore on every platform, an optional passphrase, honest per-platform claims);
- threats T11 and T16;
- the C2 review (test helpers must not be usable in production builds) and the C2d review (detect a wrong master key).

## User-visible behaviour (crate `phrone-core`)

**R1, OS keystore master.**
- `OsKeystoreMaster::load_or_create(service, account)` reads a 256-bit master key from the OS keystore (macOS Keychain, Windows Credential Manager, Linux Secret Service), or creates a random one and stores it there.
- It implements `MasterKey`; wrapping is the same AEAD scheme as C2.
- The key never touches a Phrone file.
- WHEN the keystore is unavailable (for example headless Linux) THEN it returns `Err(KeyError::Keystore(_))` and never falls back to a file.

**R2, passphrase mode.**
- `KeyRing::open_with_passphrase(path, passphrase, rng)` derives the master key with Argon2id from the passphrase and a random 16-byte salt.
- The salt and the Argon2 parameters are stored in `keys.db` (`meta`) on first use and reused afterwards.
- The same passphrase reopens the ring; a different one fails (R3).
- Production defaults are memory ≥ 64 MiB, 3 passes and 1 lane. Tests may pass cheaper parameters.

**R3, wrong-master detection.**
- `keys.db` holds a check value: a fixed constant wrapped under the master with id `check`.
- On open, a master that cannot unwrap it gives `Err(KeyError::WrongMaster)` before anything is written.
- A new ring stores the check value on first open.
- This replaces C2d's "a wrong master silently creates a new secret".

**R4, test helpers behind a feature.**
- `keys::testing` (`FixedMasterKey`, `SeqRandom`) exists only with the cargo feature `testing`.
- `phrone-harness` and phrone-core's own tests enable it; a default build of `phrone-core` does not contain them.
- A check proves the default build has no `keys::testing`, for example a `cargo check` of a tiny crate or a doc test with `compile_fail`.

**R5, honest per-platform claims.**
- The threat model (T11) and this spec state what each platform's keystore protects:
  - **macOS Keychain:** it asks before another program reads the item, so it mostly stops the same-user agent and stops offline readers.
  - **Windows Credential Manager / DPAPI and Linux Secret Service:** any program running as the user can usually read the item, so they stop offline readers but not the same-user agent.
  - **Passphrase mode:** it protects everywhere while the daemon is not running, at the cost of typing the passphrase.
- These claims follow decision 039's "verify before relying". The spec marks the macOS prompt behaviour as checked by the owner-run test (R6).

**R6, owner-run real-keystore test.**
- A test that creates, reads and deletes a real keystore item under a test service name is marked `#[ignore = "pending(owner-run: touches the real OS keystore)"]`.
- It never runs in CI, because macOS may show a Keychain dialog while the owner is away. The owner runs it with `cargo test -p phrone-core --features testing -- --ignored os_keystore`.

## Limits (stated)
- Key material in process memory is not zeroized (as in C2).
- The macOS protection depends on the binary's code signature. An unsigned or rebuilt `phroned` may get prompts, or may be treated as a new app. This is noted for D1 packaging.
- There is no keystore on headless Linux: passphrase mode only.

## New dependencies (CLAUDE.md DoD #6)

| Crate | Licence | Purpose |
|---|---|---|
| `keyring` 3.6 (features `apple-native`, `windows-native`, `sync-secret-service`, `crypto-rust`) | MIT OR Apache-2.0 | OS keystores |
| `argon2` 0.5 | MIT OR Apache-2.0 | passphrase KDF |

`keyring` pulls in platform crates: `security-framework` (macOS), `windows-sys` (Windows) and `dbus-secret-service` / `dbus` (Linux, which needs libdbus at build time on Linux). `cargo deny` must pass.

## Out of scope
C2c (backup and recovery), D1 (daemon start-up UX for the passphrase), signing.

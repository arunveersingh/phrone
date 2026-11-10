# C2d — Tasks
1. Tests first (a separate subagent): `core/tests/fingerprint.rs`.
2. Implement `core/src/fingerprint.rs` and `KeyRing::fingerprint`; update the record spec text (R5).
3. CI, then mutants on `fingerprint.rs` and the new `keys.rs` code, then review (read-only), then merge.

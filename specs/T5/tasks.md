# T5 — Tasks
- [ ] Test author (sees only this spec): `tests/ci/coverage_map_test.sh`; R12 generator test; R11 tags on existing tests.
- [ ] Confirm they fail (script missing; R12 fails or does not compile until `models` exposes what it needs).
- [ ] Implement `scripts/coverage-map.py`; add `coverage` gate to `scripts/ci.sh`.
- [ ] CI green; mutation testing n/a for Python (no Rust core module changed) — review instead covers it; mutants on any Rust change.
- [ ] Independent review; regression tests first.
- [ ] Squash-merge, record.

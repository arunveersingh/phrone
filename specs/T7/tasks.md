# T7 — Tasks
- [ ] needs_you Y6: expected outcome of FillDisk / CorruptSpool (not blocking T7).
- [ ] Test author (spec only): tests/sim/{driver,chaos,daemon}.rs incl. broken-target negative controls.
- [ ] Implement harness/src/sim.rs; register [[test]] targets; ci.sh random-seed run adds sim_chaos; covers tags where an invariant applies (I4 conflict check).
- [ ] CI, mutants on sim.rs, review, merge, record.

# V1b step 1 — measured cost of `GET /v0/decisions` (V1 review L8)

`daemon/tests/v1b_measure.rs` (ignored; run by hand), release build, this Mac, 2026-12-20. Candidates seeded in `global.db`, half `owner_approved_proposal`, 200-character statements. The daemon runs unbound over socket pairs (the sandbox refuses a bind), so socket costs are left out.

| candidates | turn alone | GET default (approved, limit 100) | GET `origin=all&limit=1000` | GET with `from` after all (no decryption) | turn sent 5 ms into an `all` read waits |
|---|---|---|---|---|---|
| 1,000 | ~16 ms | 11–15 ms | ~19 ms | ~2 ms | ~28 ms |
| 3,000 | ~15 ms | ~30 ms | ~54 ms | ~6 ms | ~63 ms |
| 10,000 | ~16 ms | ~100 ms | ~180 ms | ~20 ms | ~188 ms |

Reading: linear, about 18 ms per 1,000 candidates for `--all` (about 2 ms of it reading and parsing the events, the rest decrypting the candidates that pass the clear filters). The read runs on the writer thread (V1 R7), so a turn that arrives meanwhile waits the rest of the read. The shim's deadline is 35 ms (D2): past about 1,000 candidates with `--all` (about 2,000 for the default view), a turn sent during a read is spooled and replayed within 5 s. Nothing is lost, but every such turn is late, and the cost grows with the store.

Options and recommendation: `backlog/backlog.yaml` `needs_you` Y40.

## After the change (V1b R7; decision 070), 2026-12-21

Same test, same Mac, release build, slice 500, after `3512bed`:

| candidates | turn alone | GET default | GET `origin=all&limit=1000` | GET with `from` after all | turn sent 5 ms into an `all` read waits | that read takes |
|---|---|---|---|---|---|---|
| 1,000 | ~15 ms | ~11 ms | ~21 ms | ~2 ms | ~19 ms (was ~28) | ~36 ms |
| 10,000 | ~16 ms | ~109 ms | ~192 ms | ~22 ms | ~19–21 ms (was ~188) | ~209 ms |

Reading: a turn sent during a read now waits at most about one slice plus its own time (~3–5 ms over a turn alone), whatever the store size; under the 35 ms shim deadline. The read itself is about 5–10 % slower (180 → ~192 ms at 10k), from the extra queue looks and range queries. Five rounds each; one machine; not a gate (decision 072).

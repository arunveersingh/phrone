# 054 — D2: a 2 s grace for temp files at start; the shim bounds stdin to 1 s

**Date:** 2026-11-25
**Origin:** the owner, at D2's independent review, choosing the recommended option on two findings the assistant put (session 6).
**Serves:** D2; decisions 034 §3, 040 §1 and §3.

## Context
- **Review M1.** R11 set aside every `.tmp-` spool file at daemon start, because 040 §3 says a crashed hook write "is reported at its next start". A hook that is writing its entry while the daemon starts then has its temp file moved away. Its rename fails, and the turn is lost on a healthy disk, against 040 §1. It is also counted twice, as `incomplete` and as `spool-write-failed:NotFound`.
- **Review L1.** The shim read stdin with no time limit. Its 35 ms deadline started only after stdin ended, so a host that kept stdin open blocked the hook and its session. 034 §3 says hooks have a hard timeout.

## Decision
1. **Grace at start.** At start, the daemon sets aside only `.tmp-` files older than 2 s. Younger ones are left for the running rule: older than 60 s, checked every 5 s. A shim writes its entry in milliseconds, so every real crash is still reported at start. A crash in the last 2 s before start is reported within about a minute.
2. **Stdin bound.** If stdin has not reached its end within 1 s of the shim starting, the turn is lost with reason `stdin-timeout`. The shim writes one stderr line and a loss mark (never the text), and exits 0. Hosts write even 1 MiB through a pipe in milliseconds, so this fires only for a broken host mapping.

## Consequences
- R11 and R7 of `specs/D2/requirements.md` change; design §1.2 gains the reason `stdin-timeout`.
- The test of a `.tmp-` at start uses one older than 2 s. A new test holds that a fresh one stays at start.
- The hook's worst case is now bounded by the shim itself: 1 s for stdin, plus the 35 ms deadline and the spool write. It no longer depends only on the host's own timeout.

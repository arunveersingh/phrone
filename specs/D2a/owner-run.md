# D2a — Owner-run checks

These need root, launchd, the system append-only flag, a bound socket or a second user, which the build sandbox does not have. Every automated one is `#[ignore = "pending(owner-run: …)"]`. Run them on the owner's Mac, in order, after the implementation has merged.

**Note:** the real anchor log is append-only and never cleaned. Step 4 adds one entry for the made-up store `st_00000000-0000-7000-8000-0000000d2a00`. No daemon opens that store, so it is always counted under `other_stores` (R14) and never flagged.

Build first, as the owner, in the repo:

```sh
cargo build --release -p phrone-anchor -p phroned -p phrone
```

| # | Req | Step (exact commands) | Expected result |
|---|---|---|---|
| 1 | R5 | `cargo test -p phrone-sys --test d2a_append_only --no-run`, then `sudo target/debug/deps/d2a_append_only-<hash> --ignored --test-threads=1` (the hash is printed by the first command) | `d2a_r5_owner_run_root_sets_flag_keeps_other_flags_and_blocks_rewrite` passes: root sets `sappnd`, `uappnd` is kept, append works, truncation and plain write fail, even for root. |
| 2 | R6, R7 | `target/release/phrone-anchord --print-plist --owner-uid $(id -u)` as the owner; then `target/release/phrone-anchord --owner-uid $(id -u) --socket /tmp/x.sock --log /tmp/x.log` as the owner | The first prints the plist (label `dev.phrone.anchor`, the helper path, socket, log, the uid, `RunAtLoad`, `KeepAlive`), exit 0. The second exits non-zero saying it needs root; `/tmp/x.sock` and `/tmp/x.log` do not exist. |
| 3 | R9, R5, R8 | `sudo scripts/anchor-helper.sh install`; then, as the owner, `cargo test -p phrone-anchor --test d2a_owner_run -- --ignored --test-threads=1 d2a_r9` | `d2a_r9_owner_run_installed_files_and_modes` passes: the helper is root:wheel 0755, the plist root:wheel 0644 and equal to R7's for your uid, the log dir root:wheel 0755, the log root:wheel 0644 with `sappnd`, and the socket is yours with mode 0600. Also `sudo launchctl print system/dev.phrone.anchor` shows it running. |
| 4 | R1, R4 | As the owner: `cargo test -p phrone-anchor --test d2a_owner_run -- --ignored --test-threads=1 d2a_r1` | Passes: the helper replies `ok`, appends exactly one line with its own time, earlier lines unchanged; the owner cannot open the log for truncation or append, delete it, or rename it. |
| 5 | R3 | `printf 'anchor v1 st_00000000-0000-7000-8000-0000000d2a00 1 %s\n' $(printf '5a%.0s' {1..32}) \| sudo nc -U /var/run/phrone-anchor.sock; echo "exit $?"`, then `tail -1 "/Library/Application Support/Phrone/anchors/anchors.log"` | No `ok` and no `error` reply (root's uid 0 is not the owner uid, so the helper closes without reading). The log's last line is still the one from step 4. |
| 6 | R3 (second user) | `sudo -u nobody nc -U /var/run/phrone-anchor.sock < /dev/null; echo "exit $?"` | Refused at connect (the socket is the owner's, mode 0600): permission denied, nothing appended. |
| 7 | R5 | `sudo chflags nosappnd "/Library/Application Support/Phrone/anchors/anchors.log"`; `sudo launchctl kickstart -k system/dev.phrone.anchor`; `ls -lO "/Library/Application Support/Phrone/anchors/anchors.log"` | After the restart the flags column shows `sappnd` again: the helper set it before serving. |
| 8 | R8 | `sudo launchctl kill SIGKILL system/dev.phrone.anchor`; wait for launchd to restart it (`KeepAlive`), about 10 s; `ls -l /var/run/phrone-anchor.sock`; repeat step 4 | The killed helper left its socket behind; the restarted one cleared it, bound again (owner, 0600), and step 4 passes again. |
| 9 | R10–R13, R16 | Make one turn, then restart the real daemon (`target/release/phroned`, as usual) so its start anchors every store with events (R10; later turns are anchored at the next 15-minute interval), wait a few seconds, then `target/release/phrone anchor` | Every store with events is listed with its seq and a `xxxx-xxxx-xxxx-xxxx` fingerprint; the state is `ok`; the log path is printed; exit 0. The log's last lines hold the heads of those stores. |
| 10 | R17 | Take a store id, seq and fingerprint from step 9; `phrone anchor verify <store> <seq> <fingerprint>`; then the same with one hex digit changed; then with a seq above the head | `match` exit 0; `no match` exit 1; `no event` exit 1. |
| 11 | R16, R17 | `cargo test -p phrone --test d2a_anchor -- --ignored --test-threads=1` (as the owner) | `d2a_r16_r17_owner_run_binary_end_to_end` passes (bound socket, real `phrone` binary). |
| 12 | R9 | `sudo scripts/anchor-helper.sh install` a second time | Succeeds (idempotent: it boots out the old copy first); step 3 still passes. |
| 13 | R12 | `sudo launchctl bootout system/dev.phrone.anchor`; restart `phroned`; `phrone anchor` | State `missing`, exit non-zero; turns still work. Reinstall with step 3 afterwards. |
| 14 | R9 | `sudo scripts/anchor-helper.sh uninstall` | Helper and plist are gone (`ls` fails on both, `launchctl print system/dev.phrone.anchor` fails); the log is kept and its path is printed. Reinstall with step 3 to keep anchoring. |

| 15 | R5, review H2 | With the helper installed and the log flagged (after step 3), **without clearing the flag**: `sudo launchctl kickstart -k system/dev.phrone.anchor`; wait 2 s; `sudo launchctl print system/dev.phrone.anchor \| grep -E 'state\|last exit'`; repeat step 4 | The helper is running (no crash loop, last exit 0 or none); step 4 passes. Before the review fix it exited with "Operation not permitted" on every restart. |
| 16 | review M1 | `phrone anchor` after step 3 | The state is not `error anchor log not protected`; the daemon accepts the root-owned flagged log. |
| 17 | review M2 | During step 3, note the printed SHA-256; compare with `shasum -a 256` of a `phrone-anchord` built from a fresh clone of the same commit | Equal (same toolchain), or explained. |

Not covered here: R5's "flag cannot be set, so exit non-zero" as root needs a file system without BSD flags; it is covered without root by `d2a_r5_ensure_flag_fails_without_root` and `d2a_r5_append_only_flag_refused_without_root`.

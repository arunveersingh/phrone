# R1a owner-run checks (R23; decision 068 §3, R1s)

These need your Mac, your finger, and a socket bind the sandbox refuses. Run them in your own terminal, from the repository root, on branch `wp/R1a` (or main after the merge). Record each result below.

## 0. Build
```sh
cargo build --release -p phroned -p phrone
export PHRONE_HOME="$(mktemp -d)/home"
./target/release/phroned &        # the release build uses the real presence check
sleep 1
./target/release/phrone hooks check --home "$PHRONE_HOME" >/dev/null 2>&1; true
```
Health should say the route is on:
```sh
curl -s --unix-socket "$PHRONE_HOME/run/phrone.sock" http://phroned/v0/health | python3 -m json.tool | grep -E 'owner_route|review_waiting'
ls -l "$PHRONE_HOME/run/owner.sock"      # srw------- , your user
```

## 1. The two bound-socket tests the sandbox cannot run
```sh
cargo test -p phroned --all-features --test r1a_owner_route -- --ignored
```
Expect `2 passed`.

## 2. Pass opens
```sh
./target/release/phrone review --home "$PHRONE_HOME"
```
Expect: the queue size, then `Touch ID: Phrone: review decisions`; the system sheet shows **Phrone: review decisions**; touch → the session opens ("Nothing to review." on an empty home). Type `quit`.

## 3. Cancel refuses
Run it again and press **Cancel** on the sheet. Expect `phrone: refused: ...` and exit code 1 (`echo $?`).

## 4. 120 s with no answer refuses
Run it again and leave the sheet alone for over two minutes. Expect the sheet to close and `phrone: refused: timeout`, exit 1.

## 5. The reason text for forget
With a decision in the store (any id from `phrone decisions --all --home "$PHRONE_HOME"`):
```sh
./target/release/phrone forget <id> --home "$PHRONE_HOME"
```
Expect the sheet to show `Phrone: forget decision "<first 60 characters>"`. Type anything but `forget`: nothing is forgotten.

## 6. Locked screen (R1s Q2a)
Start `phrone review`, then lock the screen (Ctrl-Cmd-Q) before touching. Unlock with Touch ID.
- Does that unlock touch answer the waiting request **without** Phrone's reason having been shown?
If yes, stop: that goes to you before R1a merges (068 §3).

## 7. Stop
```sh
kill %1
ls "$PHRONE_HOME/run"
./target/release/phroned --home "$PHRONE_HOME"   # Ctrl-C to end it
```
`phroned` has no signal handler (D1 design §6): `kill` ends it at once, so `owner.sock` and `phrone.sock` stay. Expect the new `phroned` to say `phroned: serving` at once with the same home: the lock was released, and under the lock it removes the old socket files and binds fresh ones. (`Running::shutdown` is reached only from `stop()`, in the in-process tests: mutation.md, table B.)

*Since D1s:* `phroned` stops cleanly on SIGTERM and SIGINT (`phroned: stopped on SIGTERM`, exit 0): `ls` then shows no socket files, only `phroned.lock`; the new `phroned` says `phroned: serving` with nothing stale to remove. See `specs/D1s/owner-run.md`.

## Results (filled in 2026-12-28, owner's Mac)
| Check | Result | Date |
|---|---|---|
| 1 bound-socket tests | pass: `r11_bound_socket_serves`, `r11_bound_socket_only_when_available` (2 passed) | 2026-12-29 |
| 2 pass opens | pass: the sheet showed "Phrone: review decisions"; after the check the session opened (seen in step 6) | 2026-12-28 |
| 3 cancel refuses | pass: exit 1 | 2026-12-28 |
| 4 timeout refuses | pass: `phrone: refused: timeout` | 2026-12-28 |
| 5 forget reason | not run: empty home, no decision to forget | 2026-12-28 |
| 6 locked screen | pass: unlocking did not answer the request; the sheet was still waiting with Phrone's reason, asked for the password, then the session opened | 2026-12-28 |
| 7 stop: sockets gone, lock released | pass with corrected expectation: socket files stay after `kill` (no signal handler); the next start removes them and serves at once | 2026-12-28 |

Note: the first attempt used Ctrl-Z, which suspends `phroned`; a suspended daemon answers nothing ("The number of decisions waiting is not known."). After `bg` health answered `review_waiting: 0`.

# D1s — Owner-run steps

Needs a bound socket and the OS keystore, so these run on the owner's Mac, outside the sandbox. A throwaway keychain account, `d1s-owner-run`, is created by step 1 (the simulator does the same with `sim-*` accounts).

## 1. The three binary tests
```sh
cd ~/source-of-truth/personal/workstream/ai-brain
cargo test -p phroned --test d1s_binary -- --ignored
```
Expect `3 passed`: SIGTERM and SIGINT each stop `phroned` with exit 0, `phroned: stopped on SIG…`, no socket file left and the lock free; a restart on the same home serves.

## 2. By hand (optional)
```sh
cargo build --release -p phroned -p phrone
export PHRONE_HOME="$(mktemp -d /tmp/phd1s.XXXX)"
./target/release/phroned --home "$PHRONE_HOME" &
sleep 1; kill %1; wait %1; echo "exit $?"
ls "$PHRONE_HOME/run"
```
Expect `phroned: stopped on SIGTERM`, `exit 0`, and only `phroned.lock` in `run/`.

## Results
| Check | Result | Date |
|---|---|---|
| 1 binary tests | 3 passed (r7 restart serves, r9 SIGTERM, r9 SIGINT), on wp/D1s at 9f3b2c4 | 2026-12-30 |
| 2 by hand | not run (optional) | |

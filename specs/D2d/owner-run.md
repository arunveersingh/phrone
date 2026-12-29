# D2d owner-run checks (R14; decision 075)

D2d changes what the helper accepts (v2 requests with a role), so the installed helper must be replaced. Run these in your own terminal, from the repository root, on main after D2d merges. They use a throwaway home, never your real one.

## 1. Reinstall the helper
```sh
cargo build --release -p phrone-anchor -p phroned -p phrone
sudo scripts/anchor-helper.sh install      # as in specs/D2a/owner-run.md; prints the binary's SHA-256
```
Expect the same output as D2a's install. (If D2a's steps were never run, run specs/D2a/owner-run.md first.)

## 2. A daemon on a throwaway home anchors with roles
```sh
export PHRONE_HOME="$(mktemp -d)/home"
./target/release/phroned --home "$PHRONE_HOME"      # leave it running (no Ctrl-Z); open a second terminal for the rest
```
In the second terminal (same `PHRONE_HOME`), after a turn has been recorded (or any store has an event):
```sh
tail -3 "/Library/Application Support/Phrone/anchors/anchors.log"
```
Expect lines of five fields: `<time> turns <store> <seq> <head>` (or `global`).

## 3. A swapped store is flagged
Stop the daemon (Ctrl-C in its terminal). Move `$PHRONE_HOME/turns.db` away (`mv "$PHRONE_HOME/turns.db" "$PHRONE_HOME/turns.db.old"`) and start the daemon again: it creates a fresh `turns.db` under a new id.
```sh
./target/release/phrone anchor --home "$PHRONE_HOME"
```
Expect `anchor state: replaced`, a `replaced: role turns …` line with the hint, and the old store under "anchored stores that are not open".

## 4. Accept it
```sh
./target/release/phrone anchor accept turns --home "$PHRONE_HOME"
```
Expect the Touch ID sheet `Phrone: accept the replaced turns store`; touch it. A fresh `turns.db` is empty, so expect `accepted: role turns store …, waiting for its first event` in `phrone anchor` until a turn is recorded; then `anchor state: ok`.

## Results (fill in)
| Check | Result | Date |
|---|---|---|
| 1 helper reinstalled | | |
| 2 v2 lines with roles | | |
| 3 swap flagged | | |
| 4 accepted, then ok | | |

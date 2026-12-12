# D1b — Requirements (D1 lows)

**Serves:** specs/D1 R20 (release build without test helpers; C2b review F5), the final D1 review's lows (specs/D1/design.md, "Independent review").

**Tier 2** for the part built here (a CI check script). Done here:

**R1, phroned's own `testing` feature.** `tests/ci/release_feature_test.sh` also checks that the inverted tree `cargo tree -p phroned -i phroned -e normal,build,features` shows no `phroned feature "testing"` (the writer's test seams, `stop_after_next_append`). The inverted tree is used because the forward tree never lists the root package's own features (review H1). It also shows a feature that `default` turns on. A control case runs the same command with `-F testing` and must show the feature, so the check can fail (review M1).
- Limit: the check covers the release command `cargo build --release -p phroned` as written. A build command that adds `--features testing` or `--all-features` is not checked here.

**Not done here (stated):**
- **L-B** (`Registry::is_daemon_own` canonicalizes the path and both own-store names per call). The cost is two or three `realpath` calls, microseconds against a turn's 19–22 ms. Caching the canonical names at load changes behaviour when `turns.db` or `global.db` is created, removed or replaced by a link after load, in code the threat model leans on (re-review N1). Split out as D1d and put to the owner (Y39): close without change, or cache at load. Not changed silently.
- **Owner-run keychain prompt check** (C2b R6 follow-up, threat T11): needs a signed release `phroned`; stays an owner task, listed in Y39.

No new dependency, no `unsafe`, no network (the script runs `cargo --offline`).

## Review
One independent review (read-only). H1: the first version's case 4 used the forward tree, which never lists the root package's own features, so it passed even with `testing` on. Confirmed on the repo, where `cargo tree -p phroned -F testing` printed no feature line. Fixed by switching to the inverted tree. M1: the old control saw the feature only through the dev edge that case 4 excludes. It was replaced by a control that runs case 4's own command with `-F testing`. L: case 2 covers only `keys::testing`, not phroned's feature; case 4 now does. L-B wording: two or three `realpath` calls per call, depending on which name matches first.

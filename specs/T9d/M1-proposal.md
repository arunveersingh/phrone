# T9d: proposed fix for review M1 (and L1, L3), for the owner's approval (Y44)

Nothing here is applied: `scripts/ci.sh` is protected. If this is right, create `.phrone-dev/owner-approval`; the loop applies the patch with the Edit tool (not the shell), adds the regression cases to `tests/ci/load_sensitive_test.sh`, runs CI, and you add one `Test-change-approved-by: owner` trailer for 2e01aae and this change together.

## M1: a stray `PHRONE_SKIP_LOAD_SENSITIVE=1` at top level
Refusing the variable at top level is not possible: `tests/ci/ci_gates_test.sh` case 11 uses it on purpose for a non-nested `--gate test` run. So the fix makes the skip impossible to miss:
- At top level (not nested) with the variable set, the test gate prints first:
  `WARNING: PHRONE_SKIP_LOAD_SENSITIVE=1 outside a nested run: <n> load-sensitive tests are skipped (decision 072 §2 expects none at top level)`
- The gate's final line becomes `PASS test (<n> load-sensitive skipped)` instead of `PASS test`, nested or not, so a summary never hides a skip.

Patch (against wp/T9d `scripts/ci.sh`):
```diff
 load_skips() {
   skip_args=""
   skip_scen=""
+  skip_n=0
   if [ "$nested" = 1 ] || [ "${PHRONE_SKIP_LOAD_SENSITIVE:-}" = 1 ]; then
     [ -f scripts/load-sensitive.txt ] || return 0
     while read -r kind name _rest; do
       case "$kind" in
-        test) skip_args="$skip_args --skip $name"; echo "SKIP $name (load-sensitive, decision 072)" ;;
-        scenario) skip_scen="${skip_scen:+$skip_scen }$name"; echo "SKIP $name (load-sensitive, decision 072)" ;;
+        test) [ -n "$name" ] || continue
+              skip_args="$skip_args --skip $name"; skip_n=$((skip_n + 1)); echo "SKIP $name (load-sensitive, decision 072)" ;;
+        scenario) [ -n "$name" ] || continue
+              skip_scen="${skip_scen:+$skip_scen }$name"; skip_n=$((skip_n + 1)); echo "SKIP $name (load-sensitive, decision 072)" ;;
       esac
-    done <scripts/load-sensitive.txt
+    done <<EOF_LIST
+$(cat scripts/load-sensitive.txt; echo)
+EOF_LIST
+    if [ "$nested" != 1 ] && [ "$skip_n" -gt 0 ]; then
+      echo "WARNING: PHRONE_SKIP_LOAD_SENSITIVE=1 outside a nested run: $skip_n load-sensitive tests are skipped (decision 072 §2 expects none at top level)"
+    fi
   fi
 }
```
and in the gate loop, the PASS line of `test` carries the count (`gate_test` writes `$skip_n` to a file beside `$REASON_FILE`; the loop prints `PASS test ($n load-sensitive skipped)` when it is above 0).

## L1: `PHRONE_SKIP_SCENARIOS` leaking into plain `cargo test` / `cargo mutants`
`gate_test` already unsets it when nothing is skipped. Add: the scenario runner (`harness/tests/scenarios.rs`) honours it only when `PHRONE_CI_NESTED=1` or `PHRONE_SKIP_LOAD_SENSITIVE=1` is also set, so a stray export in a shell skips nothing. (Not a protected file.)

## L3: POSIX edge cases
Covered by the patch: the last line is read even without a trailing newline (the `echo` after `cat`), and a `test` or `scenario` line without a name is ignored.

## L2, L4
L2 (`--skip` is a substring filter): a check in `load_sensitive_test.sh` that every listed name matches exactly one test (`cargo test -- --list`). L4: a case running the scenario runner with `PHRONE_SKIP_SCENARIOS=S13` and checking `SKIP S13` and the summary.

## Regression cases (tests/ci/load_sensitive_test.sh, stub cargo, not protected)
1. Top level with the variable set → the WARNING line, and `PASS test (2 load-sensitive skipped)` with a list of 2.
2. Top level without it → no SKIP, no WARNING, plain `PASS test`.
3. A list whose last line has no newline → that entry is skipped too.
4. A `test` line with no name → ignored, no `--skip` without an argument.

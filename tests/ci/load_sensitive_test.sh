#!/bin/sh
# T9d — tests for the load-sensitive skip list (specs/T9d, decision 072).
#
# Cases 1-3 and 7 read the list, the workspace and .cargo/mutants.toml.
# Cases 4-6 run `scripts/ci.sh --gate test` with a stub `cargo` first on PATH:
# it records each call's arguments and PHRONE_SKIP_SCENARIOS and builds
# nothing, so the case takes seconds.
#
# Usage: sh tests/ci/load_sensitive_test.sh
set -u

REPO_ROOT=$(cd "$(dirname "$0")/../.." && pwd)
LIST="$REPO_ROOT/scripts/load-sensitive.txt"
WORK=$(mktemp -d "${TMPDIR:-/tmp}/load_sensitive_test.XXXXXX")
trap 'rm -rf "$WORK"' EXIT INT TERM

PASSED=0
FAILED=0
CASE_N=0

ok() {
    PASSED=$((PASSED + 1))
    printf 'ok %d - %s\n' "$CASE_N" "$1"
}

not_ok() {
    FAILED=$((FAILED + 1))
    printf 'not ok %d - %s\n' "$CASE_N" "$1"
    printf '#   reason: %s\n' "$2"
    [ -n "${3:-}" ] && [ -f "$3" ] && sed 's/^/#   | /' "$3" | tail -n 30
}

# entries KIND -> the names of that kind, one per line
entries() {
    [ -f "$LIST" ] || return 0
    grep -Ev '^[[:space:]]*(#|$)' "$LIST" | awk -v k="$1" '$1 == k { print $2 }'
}

# check_list LIST ROOT -> 0 when every entry is well formed and exists (R1, R7).
# Its variables start with cl_ (sh has no locals; callers use `name`).
check_list() {
    cl_list=$1
    cl_root=$2
    [ -f "$cl_list" ] || { echo "no list at $cl_list"; return 1; }
    cl_bad=0
    grep -Ev '^[[:space:]]*(#|$)' "$cl_list" >"$WORK/lines" || true
    [ -s "$WORK/lines" ] || { echo "the list is empty"; return 1; }
    while IFS= read -r cl_line; do
        set -- $cl_line
        if [ "$#" -lt 3 ]; then
            echo "no reason: $cl_line"
            cl_bad=1
            continue
        fi
        case "$1" in
            test)
                if ! grep -rqE "fn $2\(" "$cl_root" --include='*.rs' \
                    --exclude-dir=target --exclude-dir=.worktrees --exclude-dir=.git; then
                    echo "no test fn $2"
                    cl_bad=1
                fi
                ;;
            scenario)
                cl_n=$(printf '%02d' "${2#S}" 2>/dev/null) || cl_n=x
                if ! ls "$cl_root/tests/scenarios/S$cl_n-"*.scenario >/dev/null 2>&1; then
                    echo "no scenario $2"
                    cl_bad=1
                fi
                ;;
            *)
                echo "unknown kind: $cl_line"
                cl_bad=1
                ;;
        esac
    done <"$WORK/lines"
    return $cl_bad
}

# stub_ci ENV... -> runs ci.sh --gate test with a stub cargo; sets OUT, CALLS, RC
stub_ci() {
    bin="$WORK/bin.$CASE_N"
    mkdir -p "$bin"
    CALLS="$WORK/calls.$CASE_N"
    : >"$CALLS"
    cat >"$bin/cargo" <<EOF
#!/bin/sh
printf 'ARGS %s\n' "\$*" >>"$CALLS"
printf 'SCEN %s\n' "\${PHRONE_SKIP_SCENARIOS-<unset>}" >>"$CALLS"
exit 0
EOF
    chmod +x "$bin/cargo"
    OUT="$WORK/out.$CASE_N"
    (cd "$REPO_ROOT" && env -u PHRONE_CI_NESTED -u PHRONE_SKIP_LOAD_SENSITIVE \
        -u PHRONE_SKIP_SCENARIOS PATH="$bin:$PATH" "$@" sh scripts/ci.sh --gate test) >"$OUT" 2>&1
    RC=$?
}

# expect_skips -> every test entry is a --skip in the first cargo call, every
# entry has its SKIP line, and the scenarios are passed (R2, R3, R4)
expect_skips() {
    first=$(grep '^ARGS ' "$CALLS" | head -n 1)
    for t in $(entries test); do
        case "$first" in
            *"--skip $t"*) ;;
            *) echo "missing --skip $t"; return 1 ;;
        esac
        grep -Eq "^[[:space:]]*SKIP $t \(load-sensitive, decision 072\)$" "$OUT" \
            || { echo "missing SKIP line for $t"; return 1; }
    done
    want=$(entries scenario | tr '\n' ' ' | sed 's/ $//')
    for s in $(entries scenario); do
        grep -Eq "^[[:space:]]*SKIP $s \(load-sensitive, decision 072\)$" "$OUT" \
            || { echo "missing SKIP line for $s"; return 1; }
    done
    got=$(grep '^SCEN ' "$CALLS" | head -n 1 | sed 's/^SCEN //')
    [ "$got" = "$want" ] || { echo "PHRONE_SKIP_SCENARIOS: got '$got', want '$want'"; return 1; }
    return 0
}

# --- cases -----------------------------------------------------------------

case_list_parses() {
    CASE_N=$((CASE_N + 1))
    name="the list exists; every line is test|scenario with a reason (R1)"
    if [ ! -f "$LIST" ]; then
        not_ok "$name" "scripts/load-sensitive.txt missing"
        return
    fi
    if [ "$(entries test | wc -l)" -lt 1 ] || [ "$(entries scenario | wc -l)" -lt 1 ]; then
        not_ok "$name" "expected at least one test and one scenario entry"
        return
    fi
    if grep -Ev '^[[:space:]]*(#|$)' "$LIST" | awk '$1 != "test" && $1 != "scenario" || NF < 3 { bad = 1 } END { exit !bad }'; then
        not_ok "$name" "a line is not 'test|scenario <name> <reason>'"
        return
    fi
    ok "$name"
}

case_entries_exist() {
    CASE_N=$((CASE_N + 1))
    name="every test entry is a test fn; every scenario entry has a file (R7)"
    if msg=$(check_list "$LIST" "$REPO_ROOT"); then ok "$name"; else not_ok "$name" "$msg"; fi
}

case_mutants_skip() {
    CASE_N=$((CASE_N + 1))
    name="every test entry is skipped in .cargo/mutants.toml (R6)"
    m="$REPO_ROOT/.cargo/mutants.toml"
    if [ -z "$(entries test)" ]; then
        not_ok "$name" "no test entries in the list"
        return
    fi
    for t in $(entries test); do
        if ! grep -Eq "\"--skip\", *\"$t\"" "$m"; then
            not_ok "$name" "$t is not a --skip in .cargo/mutants.toml"
            return
        fi
    done
    ok "$name"
}

case_nested_skips() {
    CASE_N=$((CASE_N + 1))
    name="nested --gate test skips the listed units, visibly (R2, R3, R4)"
    stub_ci PHRONE_CI_NESTED=1
    if [ "$RC" -ne 0 ]; then
        not_ok "$name" "ci.sh exit $RC" "$OUT"
    elif ! msg=$(expect_skips); then
        not_ok "$name" "$msg" "$OUT"
    else
        ok "$name"
    fi
}

case_env_skips_toplevel() {
    CASE_N=$((CASE_N + 1))
    name="PHRONE_SKIP_LOAD_SENSITIVE=1 skips them at top level, random-seed pass too (R2, R5)"
    stub_ci PHRONE_SKIP_LOAD_SENSITIVE=1
    if [ "$RC" -ne 0 ]; then
        not_ok "$name" "ci.sh exit $RC" "$OUT"
    elif ! msg=$(expect_skips); then
        not_ok "$name" "$msg" "$OUT"
    elif [ "$(grep -c '^ARGS ' "$CALLS")" -lt 2 ]; then
        not_ok "$name" "the random-seed pass did not run at top level" "$CALLS"
    elif grep '^ARGS ' "$CALLS" | sed -n 2p | grep -q -- "--skip $(entries test | head -n 1)"; then
        ok "$name"
    else
        not_ok "$name" "the random-seed pass got no --skip" "$CALLS"
    fi
}

case_default_skips_nothing() {
    CASE_N=$((CASE_N + 1))
    name="a top-level run without the variable skips nothing (R2)"
    stub_ci
    if [ "$RC" -ne 0 ]; then
        not_ok "$name" "ci.sh exit $RC" "$OUT"
    elif grep -q -- '--skip' "$CALLS"; then
        not_ok "$name" "a --skip was passed" "$CALLS"
    elif grep -Eq '\(load-sensitive, decision 072\)' "$OUT"; then
        not_ok "$name" "a load-sensitive SKIP line was printed" "$OUT"
    elif grep '^SCEN ' "$CALLS" | grep -vq '<unset>'; then
        not_ok "$name" "PHRONE_SKIP_SCENARIOS was set" "$CALLS"
    else
        ok "$name"
    fi
}

case_check_can_fail() {
    CASE_N=$((CASE_N + 1))
    name="a list entry naming a missing test fails the check (R7)"
    bad="$WORK/bad-list.txt"
    { [ -f "$LIST" ] && cat "$LIST"; echo "test no_such_test_t9d_zz9 reason"; } >"$bad"
    if check_list "$bad" "$REPO_ROOT" >/dev/null; then
        not_ok "$name" "the check passed with a missing test"
    else
        ok "$name"
    fi
}

# stub_copy LISTFILE ENV... -> ci.sh --gate test in a scratch copy holding only
# scripts/ci.sh and the given list (no tests/properties, so one cargo call)
stub_copy() {
    copy="$WORK/copy.$CASE_N"
    mkdir -p "$copy/scripts"
    cp "$REPO_ROOT/scripts/ci.sh" "$copy/scripts/ci.sh"
    cp "$1" "$copy/scripts/load-sensitive.txt"
    shift
    bin="$WORK/bin.$CASE_N"
    mkdir -p "$bin"
    CALLS="$WORK/calls.$CASE_N"
    : >"$CALLS"
    cat >"$bin/cargo" <<STUB
#!/bin/sh
printf 'ARGS %s\n' "\$*" >>"$CALLS"
exit 0
STUB
    chmod +x "$bin/cargo"
    OUT="$WORK/out.$CASE_N"
    (cd "$copy" && env -u PHRONE_CI_NESTED -u PHRONE_SKIP_LOAD_SENSITIVE \
        -u PHRONE_SKIP_SCENARIOS PATH="$bin:$PATH" "$@" sh scripts/ci.sh --gate test) >"$OUT" 2>&1
    RC=$?
}

# Review M1: the variable at top level warns, and the PASS line counts skips.
case_toplevel_warns_and_counts() {
    CASE_N=$((CASE_N + 1))
    name="PHRONE_SKIP_LOAD_SENSITIVE=1 at top level warns; PASS line counts the skips (M1)"
    n=$(( $(entries test | wc -l) + $(entries scenario | wc -l) ))
    stub_ci PHRONE_SKIP_LOAD_SENSITIVE=1
    if ! grep -Eq "^[[:space:]]*WARNING: PHRONE_SKIP_LOAD_SENSITIVE=1 outside a nested run: $n load-sensitive" "$OUT"; then
        not_ok "$name" "no WARNING line naming $n" "$OUT"
    elif ! grep -qx "PASS test ($n load-sensitive skipped)" "$OUT"; then
        not_ok "$name" "no 'PASS test ($n load-sensitive skipped)'" "$OUT"
    else
        ok "$name"
    fi
}

case_nested_counts_without_warning() {
    CASE_N=$((CASE_N + 1))
    name="a nested run counts the skips on its PASS line, with no WARNING (M1)"
    n=$(( $(entries test | wc -l) + $(entries scenario | wc -l) ))
    stub_ci PHRONE_CI_NESTED=1
    if grep -q 'WARNING' "$OUT"; then
        not_ok "$name" "a WARNING in a nested run" "$OUT"
    elif ! grep -qx "PASS test ($n load-sensitive skipped)" "$OUT"; then
        not_ok "$name" "no 'PASS test ($n load-sensitive skipped)'" "$OUT"
    else
        ok "$name"
    fi
}

case_default_plain_pass() {
    CASE_N=$((CASE_N + 1))
    name="a top-level run without the variable says plain 'PASS test' (M1)"
    stub_ci
    if grep -qx 'PASS test' "$OUT" && ! grep -q 'WARNING' "$OUT"; then
        ok "$name"
    else
        not_ok "$name" "expected the plain PASS line and no WARNING" "$OUT"
    fi
}

case_last_line_without_newline() {
    CASE_N=$((CASE_N + 1))
    name="the list's last entry counts without a trailing newline (L3)"
    l="$WORK/list-nonl.$CASE_N"
    printf 'test first_t9d_zz reason one\ntest last_t9d_zz reason two' >"$l"
    stub_copy "$l" PHRONE_CI_NESTED=1
    if grep '^ARGS ' "$CALLS" | head -n 1 | grep -q -- '--skip last_t9d_zz'; then
        ok "$name"
    else
        not_ok "$name" "the last entry was not skipped" "$CALLS"
    fi
}

case_entry_without_name() {
    CASE_N=$((CASE_N + 1))
    name="a test line with no name gives no bare --skip (L3)"
    l="$WORK/list-noname.$CASE_N"
    printf 'test\ntest real_t9d_zz reason\n' >"$l"
    stub_copy "$l" PHRONE_CI_NESTED=1
    first=$(grep '^ARGS ' "$CALLS" | head -n 1)
    case "$first" in
        *"--skip real_t9d_zz"*)
            if printf '%s\n' "$first" | grep -Eq -- '--skip +--|--skip *$'; then
                not_ok "$name" "a --skip with no name" "$CALLS"
            else
                ok "$name"
            fi
            ;;
        *) not_ok "$name" "the named entry was not skipped" "$CALLS" ;;
    esac
}

# --- main ------------------------------------------------------------------

printf 'TAP version 13\n1..12\n'
case_list_parses
case_entries_exist
case_mutants_skip
case_nested_skips
case_env_skips_toplevel
case_default_skips_nothing
case_check_can_fail
case_toplevel_warns_and_counts
case_nested_counts_without_warning
case_default_plain_pass
case_last_line_without_newline
case_entry_without_name
printf '# summary: %d passed, %d failed, %d total\n' "$PASSED" "$FAILED" "$CASE_N"
[ "$FAILED" -eq 0 ]

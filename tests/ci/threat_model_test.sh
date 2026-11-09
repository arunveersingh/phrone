#!/bin/sh
# S0 — checks docs/security/threat-model.md against requirements R1–R9
# (specs/S0/requirements.md) and checks the checker itself on fixtures (R10).
#
# check_doc <file> <repo-root> prints one `VIOLATION <rule> <detail>` line per
# problem and returns non-zero if there is any. Decisions are read from
# <repo-root>/docs/decisions/NNN-*.md, backlog ids from the `- id: <X>` lines of
# <repo-root>/backlog/backlog.yaml.
#
# Mechanical interpretations (where the spec is loose):
#   R1  The document's level-2 headings (`## ` lines) must be exactly the seven
#       listed headings, in order, nothing more. Level 1 and level 3+ are free.
#   R2  An attacker is an unindented §2 line `- **A<n>** <name>: <capability>`;
#       any other unindented `- ` line in §2 is malformed. Ids are unique.
#       Required attackers are recognised by keywords (case-insensitive) in
#       the attacker line:
#         same-user agent (must be A1): "same-user"|"same user" AND "agent"
#                                       AND "inject"           (026, F3)
#         poisoned content:             "poison"               (F10)
#         in-process embedder:          "embedder" AND "in-process"|"in process" (F13)
#         loopback:                     "loopback"             (F24)
#         offline disk / backups:       "backup" AND "offline"|"disk"   (F9)
#         teammates / shared repos:     "teammate"|"shared repo" AND "compiled" (F19)
#   R3  §3 holds exactly one markdown table (a block of lines starting with
#       `|`); header cells exactly `ID | Attacker | Asset | Attack | Impact |
#       Mitigation | Status | Verified by`; a separator row; then >= 1 row of
#       exactly 8 cells. Backticks are ignored in cells. A cell is empty if it
#       is blank or only "-", "–" or "—". IDs must be T1, T2, ... in row order
#       (no gaps, no duplicates). Attacker cell: one or more A<n> separated by
#       ",", ";", "/", "+", "&", "and" or spaces; each defined in §2.
#   R4  Status cell is exactly `decided (NNN)` (3 digits, file
#       docs/decisions/NNN-*.md exists), `planned (<id>)` (<id> is a backlog
#       id) or `open (Q<n>)`. "Nothing shown as mitigated that is not decided":
#       a non-decided row whose Mitigation cell says "mitigated" (other than
#       "not mitigated"/"not yet mitigated"/"unmitigated") is a violation.
#   R5  Verified by is `none yet`, or a list (separated by "," ";" or spaces)
#       of tokens each I<n>, S<nn> (two digits) or a backlog id.
#   R6  §4 contains the 026 sentence verbatim (whitespace collapsed, case
#       sensitive). Forbidden anywhere (case-insensitive, whitespace collapsed,
#       ’ read as '): "cannot rewrite", "can not rewrite", "can't rewrite",
#       "nobody can rewrite", "tamper-proof", "tamper proof", "tamperproof".
#       §4 has one paragraph / list item containing both "embedded" and
#       "self-asserted".
#   R7  In §5 (paragraphs and list items): one containing "chain", "hash",
#       "ciphertext" and "plaintext"; one containing "destroy" and "key"; one
#       containing "purge" and "index". §5 contains "cannot reach", and the
#       text after it mentions: "backup"; "WAL" (word); "free page(s)" /
#       "free-page" / "freelist"; "compiled" with "commit" or "push"; "cloud"
#       with "provider". §5 contains "Forget locally" (exact case).
#   R8  Each of F3 F9 F10 F13 F24 (as a whole token: F3 does not match F30)
#       appears in the Attack, Mitigation or Status cell of some threat row.
#   R9  Unindented `- ` lines in §7 must be `- **Q<n>** <text>`; ids unique;
#       every `open (Q<n>)` names a §7 question; every §7 question is named by
#       some `open (Q<n>)` status. The needs_you part of R9 is checked on the
#       real repository only (a needs_you item in backlog/backlog.yaml whose
#       text mentions "threat model"/"threat-model" and every Q<n> of §7).
#
# Usage: sh tests/ci/threat_model_test.sh
set -u

REPO_ROOT=$(cd "$(dirname "$0")/../.." && pwd)
REAL_DOC="$REPO_ROOT/docs/security/threat-model.md"
WORK=$(mktemp -d "${TMPDIR:-/tmp}/threat_model_test.XXXXXX")
trap 'rm -rf "$WORK"' EXIT INT TERM

PASSED=0
FAILED=0
CASE_N=0
OUT=/dev/null
RC=0

# --- the checker -------------------------------------------------------------

cat >"$WORK/check.awk" <<'AWK'
function trim(s) { sub(/^[ \t]+/, "", s); sub(/[ \t]+$/, "", s); return s }
function unbt(s) { gsub(/`/, "", s); return trim(s) }
function v(rule, detail) { printf "VIOLATION %s %s\n", rule, detail; nv++ }
function hasword(s, w) { return (s ~ ("(^|[^A-Za-z0-9])" w "([^A-Za-z0-9]|$)")) }
function collapse(s) { gsub(/[ \t\n]+/, " ", s); return trim(s) }
function splitrow(s, arr,   n, i) {
    s = trim(s)
    gsub(/\\\|/, "\001", s)
    sub(/^\|/, "", s)
    sub(/\|$/, "", s)
    n = split(s, arr, "|")
    for (i = 1; i <= n; i++) { gsub(/\001/, "|", arr[i]); arr[i] = trim(arr[i]) }
    return n
}
function isempty(s) { s = unbt(s); return (s == "" || s == "-" || s == "–" || s == "—") }
BEGIN {
    n = split(decisions, t, " "); for (i = 1; i <= n; i++) DEC[t[i]] = 1
    n = split(backlog, t, " "); for (i = 1; i <= n; i++) BL[t[i]] = 1
    W[1] = "## 1. Scope and assets"; W[2] = "## 2. Attackers"; W[3] = "## 3. Threats"
    W[4] = "## 4. What Phrone claims"; W[5] = "## 5. Forgetting"
    W[6] = "## 6. Out of scope"; W[7] = "## 7. Open questions"
    COLS = "ID|Attacker|Asset|Attack|Impact|Mitigation|Status|Verified by"
    split(COLS, COLNAME, "|")
    PHRASE026 = "history the agent changes is detectable once anchored; the agent cannot silently promote itself"
    nf = split("cannot rewrite|can not rewrite|can't rewrite|nobody can rewrite|tamper-proof|tamper proof|tamperproof", FORBID, "|")
    cur = 0; nh = 0; nv = 0
}
{
    sub(/\r$/, "")
    L[NR] = $0
    if ($0 ~ /^## /) {
        h = trim($0); nh++; H[nh] = h; cur = 0
        for (k = 1; k <= 7; k++) if (h == W[k]) cur = k
        SEC[NR] = -1
        next
    }
    SEC[NR] = cur
}
END {
    nl = NR
    # ---- whole text, section texts, items (paragraphs / list items) ----
    all = ""
    for (i = 1; i <= nl; i++) {
        all = all " " L[i]
        k = SEC[i]
        if (k < 1) { open_item = 0; continue }
        ST[k] = ST[k] " " L[i]
        if (L[i] ~ /^[ \t]*$/) { open_item = 0; continue }
        if (!open_item || L[i] ~ /^[ \t]*([-*+]|[0-9]+\.)[ \t]/) {
            NI[k]++; IT[k, NI[k]] = ""; open_item = 1
        }
        IT[k, NI[k]] = IT[k, NI[k]] " " L[i]
    }
    for (k = 1; k <= 7; k++) ST[k] = collapse(ST[k])

    # ---- R1 sections ----
    if (nh != 7) v("R1", "sections: expected 7 level-2 headings, got " nh)
    for (i = 1; i <= 7; i++) {
        got = (i <= nh) ? H[i] : "(none)"
        if (got != W[i]) v("R1", "sections: position " i " expected '" W[i] "', got '" got "'")
    }

    # ---- R2 attackers ----
    na = 0
    for (i = 1; i <= nl; i++) {
        if (SEC[i] != 2 || L[i] !~ /^- /) continue
        l = L[i]
        if (l !~ /^- \*\*A[0-9]+\*\* [^:]*[^: \t][^:]*:[ \t]*[^ \t]/) {
            v("R2", "attacker line malformed (want '- **A<n>** <name>: <capability>'): " l)
            continue
        }
        match(l, /A[0-9]+/); id = substr(l, RSTART, RLENGTH)
        if (id in AT) v("R2", "duplicate attacker " id)
        AT[id] = tolower(l); na++
    }
    if (na == 0) v("R2", "no attackers listed in section 2")
    a1 = ("A1" in AT) ? AT["A1"] : ""
    if (!(a1 ~ /same[- ]user/ && a1 ~ /agent/ && a1 ~ /inject/))
        v("R2", "missing required attacker: same-user agent incl. prompt-injected, as A1 (026, F3)")
    r_poison = r_embed = r_loop = r_backup = r_team = 0
    for (id in AT) {
        a = AT[id]
        if (a ~ /poison/) r_poison = 1
        if (a ~ /embedder/ && a ~ /in[- ]process/) r_embed = 1
        if (a ~ /loopback/) r_loop = 1
        if (a ~ /backup/ && a ~ /offline|disk/) r_backup = 1
        if (a ~ /teammate|shared repo/ && a ~ /compiled/) r_team = 1
    }
    if (!r_poison) v("R2", "missing required attacker: poisoned mined or captured content (F10)")
    if (!r_embed) v("R2", "missing required attacker: in-process embedder (F13)")
    if (!r_loop) v("R2", "missing required attacker: local process or browser reaching a loopback port (F24)")
    if (!r_backup) v("R2", "missing required attacker: offline access to disk or backups (F9)")
    if (!r_team) v("R2", "missing required attacker: teammates and shared repositories receiving compiled files (F19)")

    # ---- R3 threats table ----
    ntab = 0; intab = 0; tr = 0
    for (i = 1; i <= nl; i++) {
        if (SEC[i] != 3) { intab = 0; continue }
        if (L[i] ~ /^[ \t]*\|/) {
            if (!intab) { ntab++; intab = 1 }
            if (ntab == 1) { tr++; TR[tr] = L[i] }
        } else intab = 0
    }
    if (ntab == 0) v("R3", "no threats table in section 3")
    if (ntab > 1) v("R3", "more than one table in section 3 (" ntab ")")
    if (ntab >= 1) {
        n = splitrow(TR[1], c); hdr = ""
        for (j = 1; j <= n; j++) hdr = hdr (j > 1 ? "|" : "") unbt(c[j])
        if (hdr != COLS) v("R3", "table header columns are '" hdr "', expected '" COLS "'")
        if (tr < 2 || TR[2] !~ /^[ \t]*\|?[ \t]*:?-+:?[ \t]*(\|[ \t]*:?-+:?[ \t]*)*\|?[ \t]*$/)
            v("R3", "table separator row missing or malformed")
        if (tr < 3) v("R3", "table has no threat rows")
    }
    for (r = 3; r <= tr; r++) {
        rn = r - 2
        n = splitrow(TR[r], c)
        if (n != 8) { v("R3", "row " rn ": expected 8 cells, got " n); continue }
        for (j = 1; j <= 8; j++) if (isempty(c[j])) v("R3", "row " rn ": empty cell '" COLNAME[j] "'")
        # ID
        id = unbt(c[1])
        if (id !~ /^T[0-9]+$/) v("R3", "row " rn ": ID '" id "' is not T<n>")
        else {
            if (id in SEENT) v("R3", "row " rn ": duplicate ID " id)
            SEENT[id] = 1
            if (id != ("T" rn)) v("R3", "row " rn ": ID " id ", expected T" rn " (unique, from 1, no gaps)")
        }
        # Attacker
        a = unbt(c[2])
        if (a !~ /^A[0-9]+([ \t]*([,;\/+&]|[ \t]and[ \t])?[ \t]*A[0-9]+)*$/)
            v("R3", "row " rn ": attacker cell '" a "' is not a list of A<n> ids")
        else {
            rest = a
            while (match(rest, /A[0-9]+/)) {
                aid = substr(rest, RSTART, RLENGTH); rest = substr(rest, RSTART + RLENGTH)
                if (!(aid in AT)) v("R3", "row " rn ": unknown attacker " aid " (not defined in section 2)")
            }
        }
        # Status (R4, R9)
        s = unbt(c[7]); decided = 0
        if (s ~ /^decided \([0-9][0-9][0-9]\)$/) {
            decided = 1; nnn = substr(s, 10, 3)
            if (!(nnn in DEC)) v("R4", "row " rn ": decided (" nnn ") but no docs/decisions/" nnn "-*.md")
        } else if (s ~ /^planned \([A-Za-z0-9]+\)$/) {
            wp = s; sub(/^planned \(/, "", wp); sub(/\)$/, "", wp)
            if (!(wp in BL)) v("R4", "row " rn ": planned (" wp ") but " wp " is not a backlog id")
        } else if (s ~ /^open \(Q[0-9]+\)$/) {
            q = s; sub(/^open \(/, "", q); sub(/\)$/, "", q)
            QREF[q] = rn
        } else v("R4", "row " rn ": status '" s "' is not 'decided (NNN)', 'planned (<id>)' or 'open (Q<n>)'")
        if (!decided) {
            m = tolower(c[6]); gsub(/not (yet )?mitigated/, "", m)
            if (m ~ /(^|[^a-z])mitigated/) v("R4", "row " rn ": shown as mitigated but status is not decided")
        }
        # Verified by (R5)
        x = unbt(c[8])
        if (x != "none yet" && !isempty(x)) {
            nt = split(x, vt, /[,; \t]+/)
            for (j = 1; j <= nt; j++) {
                tok = vt[j]
                if (tok == "") continue
                if (tok ~ /^I[0-9]+$/ || tok ~ /^S[0-9][0-9]$/ || (tok in BL)) continue
                v("R5", "row " rn ": verified-by '" tok "' is not I<n>, S<nn>, a backlog id or 'none yet'")
            }
        }
        # Review citations (R8)
        cit = c[4] " " c[6] " " c[7]
        nfi = split("F3 F9 F10 F13 F24", FL, " ")
        for (j = 1; j <= nfi; j++) if (hasword(cit, FL[j])) FC[FL[j]] = 1
    }
    nfi = split("F3 F9 F10 F13 F24", FL, " ")
    for (j = 1; j <= nfi; j++)
        if (!(FL[j] in FC)) v("R8", FL[j] " not cited in any threat row (Attack, Mitigation or Status)")

    # ---- R6 claims ----
    if (index(ST[4], PHRASE026) == 0) v("R6", "section 4 lacks decision 026 wording: \"" PHRASE026 "\"")
    low = tolower(collapse(all)); gsub(/’/, "'", low)
    for (j = 1; j <= nf; j++) if (index(low, FORBID[j]) > 0) v("R6", "forbidden phrase '" FORBID[j] "'")
    ok_sa = 0
    for (j = 1; j <= NI[4]; j++) { it = tolower(IT[4, j]); if (it ~ /embedded/ && it ~ /self-asserted/) ok_sa = 1 }
    if (!ok_sa) v("R6", "section 4 does not state that embedded-mode records are self-asserted")

    # ---- R7 forgetting ----
    ok_ct = ok_key = ok_purge = 0
    for (j = 1; j <= NI[5]; j++) {
        it = tolower(IT[5, j])
        if (it ~ /chain/ && it ~ /hash/ && it ~ /ciphertext/ && it ~ /plaintext/) ok_ct = 1
        if (it ~ /destroy/ && it ~ /key/) ok_key = 1
        if (it ~ /purge/ && it ~ /index/) ok_purge = 1
    }
    if (!ok_ct) v("R7", "section 5 missing ciphertext statement (the chain hashes the ciphertext, never the plaintext)")
    if (!ok_key) v("R7", "section 5 missing: forget destroys the per-decision key")
    if (!ok_purge) v("R7", "section 5 missing: forget purges derived indexes")
    s5 = tolower(ST[5]); p = index(s5, "cannot reach")
    if (p == 0) { v("R7", "section 5 has no 'cannot reach' list"); after = "" }
    else after = substr(s5, p)
    if (after !~ /backup/) v("R7", "cannot-reach list missing: backups")
    if (after !~ /(^|[^a-z])wal([^a-z]|$)/) v("R7", "cannot-reach list missing: SQLite WAL")
    if (after !~ /free[ -]?pages?|freelist/) v("R7", "cannot-reach list missing: free pages")
    if (!(after ~ /compiled/ && after ~ /commit|push/)) v("R7", "cannot-reach list missing: compiled files already committed or pushed")
    if (!(after ~ /cloud/ && after ~ /provider/)) v("R7", "cannot-reach list missing: cloud LLM providers")
    if (index(ST[5], "Forget locally") == 0) v("R7", "section 5 missing the user-facing name 'Forget locally'")

    # ---- R9 open questions ----
    for (i = 1; i <= nl; i++) {
        if (SEC[i] != 7 || L[i] !~ /^- /) continue
        if (L[i] !~ /^- \*\*Q[0-9]+\*\*[ \t]+[^ \t]/) { v("R9", "open question malformed (want '- **Q<n>** ...'): " L[i]); continue }
        match(L[i], /Q[0-9]+/); q = substr(L[i], RSTART, RLENGTH)
        if (q in QDEF) v("R9", "duplicate open question " q)
        QDEF[q] = 1
    }
    for (q in QREF) if (!(q in QDEF)) v("R9", "row " QREF[q] ": open (" q ") but no " q " in section 7")
    for (q in QDEF) if (!(q in QREF)) v("R9", q " is never referenced by a threat row")

    exit (nv > 0) ? 1 : 0
}
AWK

# check_doc FILE REPO_ROOT
check_doc() {
    _doc=$1
    _root=$2
    if [ ! -f "$_doc" ]; then
        printf 'VIOLATION R1 document not found: %s\n' "$_doc"
        return 1
    fi
    _decs=$(ls "$_root/docs/decisions" 2>/dev/null \
        | sed -n 's/^\([0-9][0-9][0-9]\)-.*\.md$/\1/p' | tr '\n' ' ')
    _ids=$(sed -n 's/^[[:space:]]*- id:[[:space:]]*\([^[:space:]#]*\).*/\1/p' \
        "$_root/backlog/backlog.yaml" 2>/dev/null | tr -d "'\"" | tr '\n' ' ')
    awk -v decisions="$_decs" -v backlog="$_ids" -f "$WORK/check.awk" "$_doc"
}

# --- TAP helpers -------------------------------------------------------------

has_line() {
    grep -Eq "$1" "$OUT"
}

ok() {
    PASSED=$((PASSED + 1))
    printf 'ok %d - %s\n' "$CASE_N" "$1"
}

not_ok() {
    FAILED=$((FAILED + 1))
    printf 'not ok %d - %s\n' "$CASE_N" "$1"
    printf '#   reason: %s\n' "$2"
    printf '#   exit code: %s\n' "$RC"
    sed 's/^/#   | /' "$OUT" | tail -n 40
}

run_check() {
    OUT="$WORK/out.$CASE_N.txt"
    check_doc "$1" "$REPO_ROOT" >"$OUT" 2>&1
    RC=$?
}

# --- fixtures ----------------------------------------------------------------

GOOD="$WORK/good.md"
cat >"$GOOD" <<'EOF'
# Threat model (fixture)

Intro text before the first section.

## 1. Scope and assets

Assets: the decision log, the per-decision keys, compiled files.

## 2. Attackers

- **A1** Same-user agent: runs as the same user as the owner, including a prompt-injected agent; can read and write every file the owner can (F3).
- **A2** Poisoned content: mined or captured content that carries instructions (F10).
- **A3** In-process embedder: a host that links the engine in-process and can write records (F13).
- **A4** Local process or browser: reaches the loopback port (F24).
- **A5** Offline reader: offline access to the disk or backups (F9).
- **A6** Teammates: teammates and shared repositories receiving compiled files (F19).

## 3. Threats

| ID | Attacker | Asset | Attack | Impact | Mitigation | Status | Verified by |
|---|---|---|---|---|---|---|---|
| T1 | A1 | decision log | edits history (F3) | wrong decisions learned | hash chain plus anchoring | decided (026) | I1 |
| T2 | A2 | principles | poisoned excerpt (F10) | bad principle | proposals inactive until accepted | decided (009) | S03, I5 |
| T3 | A3 | records | forges an embedded record (F13) | false provenance | records marked self-asserted | `planned (C1)` | C1 |
| T4 | A4 | local API | calls the loopback port (F24) | data leak | not mitigated yet | open (Q1) | none yet |
| T5 | A5, A6 | forgotten data | reads backups (F9) | data survives forget | limits stated in the UI | open (Q2) | none yet |

## 4. What Phrone claims

Phrone claims: history the agent changes is detectable once anchored;
the agent cannot silently promote itself.

- Records written in embedded mode are self-asserted: Phrone keeps who said so, not that it is true.

## 5. Forgetting

The chain hashes the ciphertext, never the plaintext.

Forget destroys the per-decision key and purges derived indexes. In the UI it is called "Forget locally".

Forget cannot reach:
- backups;
- SQLite WAL and free pages;
- compiled files already committed or pushed;
- cloud LLM providers that saw excerpts.

## 6. Out of scope

Implementing mitigations.

## 7. Open questions

- **Q1** Does the loopback API need a token?
- **Q2** How are backups covered?
EOF

# mk_sed NAME SED-EXPR... -> prints path of GOOD with sed applied
mk_sed() {
    _f="$WORK/bad.$1.md"
    shift
    _n=$#
    for _e in "$@"; do
        set -- "$@" -e "$_e"
    done
    while [ "$_n" -gt 0 ]; do shift; _n=$((_n - 1)); done
    sed "$@" "$GOOD" >"$_f"
    printf '%s\n' "$_f"
}

# mk_ins NAME ANCHOR TEXT [SRC] -> inserts line TEXT after the first line equal to ANCHOR
mk_ins() {
    _f="$WORK/bad.$1.md"
    awk -v a="$2" -v t="$3" '{ print } $0 == a && !d { print t; d = 1 }' "${4:-$GOOD}" >"$_f.tmp" \
        && mv "$_f.tmp" "$_f"
    printf '%s\n' "$_f"
}

# expect_violation NAME RULE DETAIL-RE FILE
expect_violation() {
    CASE_N=$((CASE_N + 1))
    _name="broken fixture: $1 -> VIOLATION $2"
    if cmp -s "$4" "$GOOD"; then
        OUT="$WORK/out.$CASE_N.txt"
        : >"$OUT"
        RC=0
        not_ok "$_name" "fixture mutation did not change the good document"
        return
    fi
    run_check "$4"
    if [ "$RC" -eq 0 ]; then
        not_ok "$_name" "expected non-zero exit"
    elif ! has_line "^VIOLATION $2 .*$3"; then
        not_ok "$_name" "expected a line matching: VIOLATION $2 .*$3"
    else
        ok "$_name"
    fi
}

# bad NAME RULE DETAIL-RE SED-EXPR...
bad() {
    _bn=$1
    _br=$2
    _bd=$3
    shift 3
    expect_violation "$_bn" "$_br" "$_bd" "$(mk_sed "c$CASE_N" "$@")"
}

# bad_ins NAME RULE DETAIL-RE ANCHOR TEXT
bad_ins() {
    expect_violation "$1" "$2" "$3" "$(mk_ins "c$CASE_N" "$4" "$5")"
}

# --- cases -------------------------------------------------------------------

case_real_doc() {
    CASE_N=$((CASE_N + 1))
    name="docs/security/threat-model.md passes R1-R9"
    run_check "$REAL_DOC"
    if [ "$RC" -ne 0 ]; then
        not_ok "$name" "check_doc reported violations (or the document is missing)"
    elif has_line '^VIOLATION '; then
        not_ok "$name" "VIOLATION lines printed"
    else
        ok "$name"
    fi
}

case_real_needs_you() {
    CASE_N=$((CASE_N + 1))
    name="open questions of the real doc are listed in one needs_you item (R9)"
    OUT="$WORK/out.$CASE_N.txt"
    RC=0
    if [ ! -f "$REAL_DOC" ]; then
        printf 'document not found: %s\n' "$REAL_DOC" >"$OUT"
        RC=1
        not_ok "$name" "document missing"
        return
    fi
    qs=$(awk '/^## /{s=($0 ~ /^## 7\. Open questions[ \t]*$/)} s && /^- \*\*Q[0-9]+\*\*/{match($0,/Q[0-9]+/); print substr($0,RSTART,RLENGTH)}' "$REAL_DOC" | tr '\n' ' ')
    if [ -z "$qs" ]; then
        printf 'no open questions in section 7\n' >"$OUT"
        ok "$name"
        return
    fi
    awk -v qs="$qs" '
        /^needs_you:/ { inny = 1; next }
        /^[A-Za-z_]+:/ { inny = 0 }
        inny && /^- id:/ { n++ }
        inny && n > 0 { item[n] = item[n] "\n" $0 }
        END {
            nq = split(qs, q, " ")
            for (i = 1; i <= n; i++) {
                t = item[i]; lt = tolower(t)
                if (lt !~ /threat[ -]model/) continue
                miss = ""
                for (j = 1; j <= nq; j++)
                    if (t !~ ("(^|[^A-Za-z0-9])" q[j] "([^0-9]|$)")) miss = miss " " q[j]
                if (miss == "") { print "found needs_you item " i; exit 0 }
                print "needs_you item " i " mentions the threat model but lacks:" miss
            }
            print "no needs_you item mentioning the threat model lists all of:" qs
            exit 1
        }' "$REPO_ROOT/backlog/backlog.yaml" >"$OUT" 2>&1
    RC=$?
    if [ "$RC" -ne 0 ]; then
        not_ok "$name" "open questions not listed in backlog needs_you"
    else
        ok "$name"
    fi
}

case_good_fixture() {
    CASE_N=$((CASE_N + 1))
    name="good fixture document passes (no VIOLATION, exit 0)"
    run_check "$GOOD"
    if [ "$RC" -ne 0 ] || has_line '^VIOLATION '; then
        not_ok "$name" "good fixture must pass"
    else
        ok "$name"
    fi
}

case_good_variants() {
    CASE_N=$((CASE_N + 1))
    name="good fixture variants pass (attacker 'and' list, wrapped 026 sentence, F30 next to F3)"
    f=$(mk_sed "$CASE_N.goodvar" \
        's/^| T5 | A5, A6 |/| T5 | A5 and A6 |/' \
        's/edits history (F3)/edits history (F3; see also F30)/')
    run_check "$f"
    if [ "$RC" -ne 0 ] || has_line '^VIOLATION '; then
        not_ok "$name" "variant fixture must pass"
    else
        ok "$name"
    fi
}

case_missing_file() {
    CASE_N=$((CASE_N + 1))
    name="missing document -> VIOLATION, non-zero"
    run_check "$WORK/does-not-exist.md"
    if [ "$RC" -eq 0 ] || ! has_line '^VIOLATION R1 document not found'; then
        not_ok "$name" "expected VIOLATION R1 document not found and non-zero"
    else
        ok "$name"
    fi
}

# --- main ----------------------------------------------------------------------

printf 'TAP version 13\n'
case_real_doc
case_real_needs_you
case_good_fixture
case_good_variants
case_missing_file

# R1 sections
bad "sections out of order" R1 "sections: position 5" \
    's/^## 5\. Forgetting$/## TMP/' 's/^## 6\. Out of scope$/## 5. Forgetting/' 's/^## TMP$/## 6. Out of scope/'
bad "section missing" R1 "sections: expected 7" '/^## 6\. Out of scope$/d'
bad "section heading misspelt" R1 "sections: position 2" 's/^## 2\. Attackers$/## 2. Attacker/'
bad_ins "extra level-2 section" R1 "sections: expected 7" "Implementing mitigations." "## 8. Extra"

# R2 attackers
bad "A1 not prompt-injected" R2 "same-user agent" 's/, including a prompt-injected agent//'
bad "same-user agent not A1" R2 "same-user agent" \
    's/^- \*\*A1\*\*/- **AX**/' 's/^- \*\*A2\*\*/- **A1**/' 's/^- \*\*AX\*\*/- **A2**/'
bad "no poisoned content" R2 "poisoned" 's/^- \*\*A2\*\* .*/- **A2** Bad content: mined or captured content that carries instructions (F10)./'
bad "no in-process embedder" R2 "in-process embedder" 's/^- \*\*A3\*\* .*/- **A3** Host app: links the engine and can write records (F13)./'
bad "no loopback attacker" R2 "loopback" 's/reaches the loopback port/reaches a local port/'
bad "no offline backups attacker" R2 "offline access" 's/offline access to the disk or backups/reads old copies/'
bad "no teammates attacker" R2 "teammates" 's/^- \*\*A6\*\* .*/- **A6** Others: people receiving files (F19)./'
bad "attacker line malformed" R2 "malformed" 's/^- \*\*A4\*\* Local process or browser:/- A4 Local process or browser:/'
bad "attacker line without colon" R2 "malformed" 's/^- \*\*A2\*\* Poisoned content:/- **A2** Poisoned content/'
bad_ins "duplicate attacker id" R2 "duplicate attacker A1" \
    "- **A6** Teammates: teammates and shared repositories receiving compiled files (F19)." \
    "- **A1** Again: a duplicate."

# R3 table
bad "column renamed" R3 "header columns" 's/^| ID | Attacker | Asset | Attack |/| ID | Attacker | Asset | Threat |/'
bad "columns reordered" R3 "header columns" 's/^| ID | Attacker | Asset | Attack |/| ID | Attacker | Attack | Asset |/'
bad "column missing" R3 "header columns" 's/ Verified by |$/|/'
bad "separator missing" R3 "separator" '/^|---|/d'
bad "empty cell" R3 "row 2: empty cell 'Mitigation'" 's/| proposals inactive until accepted |/|  |/'
bad "dash-only cell" R3 "row 1: empty cell 'Impact'" 's/| wrong decisions learned |/| — |/'
bad "row with too few cells" R3 "row 4: expected 8 cells" 's/^| T4 | A4 | local API |/| T4 | A4 |/'
bad "ID gap" R3 "row 5: ID T6, expected T5" 's/^| T5 |/| T6 |/'
bad "ID duplicate" R3 "duplicate ID T2" 's/^| T3 |/| T2 |/'
bad "ID not T<n>" R3 "row 1: ID 'X1' is not T<n>" 's/^| T1 |/| X1 |/'
bad "unknown attacker" R3 "unknown attacker A9" 's/^| T3 | A3 |/| T3 | A9 |/'
bad "attacker cell not ids" R3 "attacker cell 'the agent'" 's/^| T1 | A1 |/| T1 | the agent |/'
bad_ins "two tables in section 3" R3 "more than one table" \
    "| T5 | A5, A6 | forgotten data | reads backups (F9) | data survives forget | limits stated in the UI | open (Q2) | none yet |" \
    "\nA second table:\n\n| a | b |\n|---|---|\n| x | y |"

# R4 status
bad "status mitigated" R4 "status 'mitigated'" 's/| decided (026) |/| mitigated |/'
bad "status wrong case" R4 "status 'Decided \\(026\\)'" 's/| decided (026) |/| Decided (026) |/'
bad "status two-digit decision" R4 "status 'decided \\(26\\)'" 's/| decided (026) |/| decided (26) |/'
bad "status with extra text" R4 "status 'decided \\(026\\) and more'" 's/| decided (026) |/| decided (026) and more |/'
bad "decided with no such decision" R4 "decided \\(999\\) but no docs/decisions/999" 's/| decided (026) |/| decided (999) |/'
bad "planned with unknown backlog id" R4 "planned \\(ZZ9\\) but ZZ9 is not a backlog id" 's/planned (C1)/planned (ZZ9)/'
bad "mitigated but not decided" R4 "row 4: shown as mitigated" 's/| not mitigated yet |/| mitigated by a token |/'

# R9 open-question references (status side)
bad "open question not in section 7" R9 "open \\(Q7\\) but no Q7" 's/| open (Q2) |/| open (Q7) |/'
bad_ins "open question never referenced" R9 "Q3 is never referenced" "- **Q2** How are backups covered?" "- **Q3** Unused question."
bad_ins "open question malformed" R9 "open question malformed" "- **Q2** How are backups covered?" "- Q4 not bold."
bad_ins "open question duplicate" R9 "duplicate open question Q2" "- **Q2** How are backups covered?" "- **Q2** Again."

# R5 verified by
bad "verified-by free text" R5 "verified-by 'tests'" 's/| I1 |$/| tests |/'
bad "verified-by one bad token" R5 "verified-by 'foo'" 's/| S03, I5 |$/| S03, foo |/'
bad "verified-by one-digit scenario" R5 "verified-by 'S3'" 's/| S03, I5 |$/| S3 |/'
bad "verified-by unknown backlog id" R5 "verified-by 'ZZ9'" 's/| C1 |$/| ZZ9 |/'
bad "verified-by none" R5 "verified-by 'none'" 's/| open (Q1) | none yet |$/| open (Q1) | none |/'

# R6 claims
bad "026 wording changed" R6 "lacks decision 026 wording" 's/detectable once anchored;/detectable when anchored;/'
f=$(mk_sed "026moved" '/^Phrone claims: history the agent changes/d' '/^the agent cannot silently promote itself\.$/d')
expect_violation "026 wording only outside section 4" R6 "lacks decision 026 wording" \
    "$(mk_ins "026moved2" "Assets: the decision log, the per-decision keys, compiled files." \
        "history the agent changes is detectable once anchored; the agent cannot silently promote itself" "$f")"
bad "embedded not self-asserted" R6 "self-asserted" 's/Records written in embedded mode are self-asserted:/Records written in embedded mode are signed:/'
for p in "cannot rewrite" "Cannot Rewrite" "can't rewrite" "CAN'T REWRITE" "can’t rewrite" \
    "nobody can rewrite" "Nobody Can Rewrite" "tamper-proof" "Tamper-Proof" "TAMPER-PROOF" \
    "tamper proof" "tamperproof"; do
    bad_ins "forbidden phrase '$p'" R6 "forbidden phrase" "Implementing mitigations." "The log: $p history."
done
f=$(mk_ins "fwrap" "Implementing mitigations." "Nobody can" )
expect_violation "forbidden phrase split across lines" R6 "forbidden phrase 'nobody can rewrite'" \
    "$(mk_ins "fwrap2" "Nobody can" "rewrite the log." "$f")"

# R7 forgetting
bad "no ciphertext statement" R7 "ciphertext statement" 's/^The chain hashes the ciphertext, never the plaintext\.$/The chain hashes the record./'
bad "chain hashes the plaintext only" R7 "ciphertext statement" 's/^The chain hashes the ciphertext, never the plaintext\.$/The chain hashes the plaintext./'
bad "no key destruction" R7 "destroys the per-decision key" 's/^Forget destroys the per-decision key and purges/Forget hides the decision and purges/'
bad "no index purge" R7 "purges derived indexes" 's/and purges derived indexes\./and keeps the rest./'
bad "no 'cannot reach' list" R7 "no 'cannot reach' list" 's/^Forget cannot reach:$/Forget leaves:/'
bad "cannot-reach misses backups" R7 "missing: backups" '/^- backups;$/d'
bad "cannot-reach misses WAL" R7 "missing: SQLite WAL" 's/^- SQLite WAL and free pages;$/- SQLite free pages;/'
bad "cannot-reach misses free pages" R7 "missing: free pages" 's/^- SQLite WAL and free pages;$/- the SQLite WAL;/'
bad "cannot-reach misses compiled files" R7 "missing: compiled files" '/^- compiled files already committed or pushed;$/d'
bad "cannot-reach misses cloud providers" R7 "missing: cloud LLM providers" '/^- cloud LLM providers that saw excerpts\.$/d'
bad "no 'Forget locally'" R7 "Forget locally" 's/it is called "Forget locally"/it is called "Forget"/'
bad "'Forget locally' wrong case" R7 "Forget locally" 's/it is called "Forget locally"/it is called "forget locally"/'

# R8 review coverage
bad "F3 uncited" R8 "F3 not cited" 's/edits history (F3)/edits history/'
bad "F3 only as F30" R8 "F3 not cited" 's/edits history (F3)/edits history (F30)/'
bad "F9 uncited" R8 "F9 not cited" 's/reads backups (F9)/reads backups/'
bad "F10 uncited" R8 "F10 not cited" 's/poisoned excerpt (F10)/poisoned excerpt/'
bad "F13 uncited" R8 "F13 not cited" 's/forges an embedded record (F13)/forges an embedded record/'
bad "F24 uncited" R8 "F24 not cited" 's/calls the loopback port (F24)/calls the loopback port/'
bad "F24 only in Asset cell" R8 "F24 not cited" 's/calls the loopback port (F24)/calls the loopback port/' 's/| local API |/| local API (F24) |/'

printf '1..%d\n' "$CASE_N"
printf '# summary: %d passed, %d failed, %d total\n' "$PASSED" "$FAILED" "$CASE_N"
[ "$FAILED" -eq 0 ]

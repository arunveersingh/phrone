#!/usr/bin/env python3
"""Coverage map (specs/T5; spec/test-harness-v0.md §8.5).

Every invariant (formal-model §11) and every lifecycle transition
(tests/models/mod.rs) must have at least one test tagged `// covers: <id>`.

Usage: python3 scripts/coverage-map.py [--root DIR]
Exit: 0 all covered (pending allowed), 1 uncovered items or tag errors,
      2 the universe cannot be read.
Standard library only.
"""

import argparse
import os
import re
import sys

FORMAL_MODEL = os.path.join("docs", "foundations", "formal-model.md")
MODELS = os.path.join("tests", "models", "mod.rs")
SCAN_DIRS = ("tests", "harness")

TAG = re.compile(r"^//\s*covers:(.*)$")
FN_REST = re.compile(r"^(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?(?:unsafe\s+)?fn\s")
MACHINE_START = re.compile(
    r"(?:pub(?:\([^)]*\))?\s+)?(?:static|const)\s+\w+\s*:\s*Machine\s*=\s*Machine\s*\{"
)
KIND = re.compile(r"\bkind\s*:\s*ObjectKind::(\w+)")
TRANSITION = re.compile(r"\bt\s*\(\s*(\d+)\s*,")
ID_ONE = re.compile(r"^(I\d+|[A-Z][A-Za-z0-9]*#\d+)$")
ID_RANGE = re.compile(r"^([A-Z][A-Za-z0-9]*)#(\d+)-(\d+)$")


class UniverseError(Exception):
    pass


def read(path):
    try:
        with open(path, encoding="utf-8") as f:
            return f.read()
    except OSError as e:
        raise UniverseError(f"cannot read {path}: {e.strerror}") from e
    except UnicodeDecodeError as e:
        raise UniverseError(f"{path} is not UTF-8: {e.reason}") from e


def lex(text):
    """Split Rust source into lines of (code, line_comment).

    `code` has comments removed and string/char contents blanked (quotes kept),
    so braces, attributes and tags inside strings or comments are not seen.
    `line_comment` is the text of a `//` comment on that line ("" if none).
    """
    out = []
    code, comment = [], ""
    i, n = 0, len(text)
    depth = 0  # block comment nesting
    while i < n:
        c = text[i]
        if c == "\n":
            out.append(("".join(code), comment))
            code, comment = [], ""
            i += 1
        elif depth:
            if text.startswith("/*", i):
                depth, i = depth + 1, i + 2
            elif text.startswith("*/", i):
                depth, i = depth - 1, i + 2
            else:
                i += 1
        elif text.startswith("//", i):
            j = text.find("\n", i)
            j = n if j < 0 else j
            comment = text[i:j]
            i = j
        elif text.startswith("/*", i):
            depth, i = 1, i + 2
        elif c == "r" and re.match(r'r#*"', text[i:]) and (i == 0 or not (text[i - 1].isalnum() or text[i - 1] == "_")):
            hashes = len(re.match(r"r(#*)", text[i:]).group(1))
            close = '"' + "#" * hashes
            j = text.find(close, i + 2 + hashes)
            j = n if j < 0 else j
            nl = text.count("\n", i, j)
            code.append('""')
            for _ in range(nl):
                out.append(("".join(code), comment))
                code, comment = [], ""
            i = j + len(close)
        elif c == '"':
            j = i + 1
            while j < n and text[j] != '"':
                j += 2 if text[j] == "\\" else 1
            nl = text.count("\n", i, j)
            code.append('""')
            for _ in range(nl):
                out.append(("".join(code), comment))
                code, comment = [], ""
            i = j + 1
        elif c == "'" and re.match(r"'(\\.[^']*|[^\\'\n])'", text[i:]):
            m = re.match(r"'(\\.[^']*|[^\\'\n])'", text[i:])
            code.append("' '")
            i += m.end()
        else:
            code.append(c)
            i += 1
    out.append(("".join(code), comment))
    return out


def invariants(root):
    """I<n> ids from the rows of the §11 table, in file order."""
    out, in_s11, seen_s11 = [], False, False
    for line in read(os.path.join(root, FORMAL_MODEL)).splitlines():
        if re.match(r"^##\s", line):
            in_s11 = bool(re.match(r"^##\s+11\.", line))
            seen_s11 = seen_s11 or in_s11
            continue
        if not in_s11 or not line.lstrip().startswith("|"):
            continue
        cells = [c.strip() for c in line.strip().strip("|").split("|")]
        first = cells[0].strip("`").strip() if cells else ""
        if first == "#" or re.fullmatch(r":?-+:?", first):
            continue
        m = re.fullmatch(r"I(\d+)", first)
        if not m:
            raise UniverseError(f"unrecognised row in §11 table: {line.strip()}")
        item = f"I{int(m.group(1))}"
        if item not in out:
            out.append(item)
    if not seen_s11:
        raise UniverseError("no '## 11.' section in the formal model")
    return out


def transitions(root):
    """<Kind>#<n> ids from each `static X: Machine = Machine { ... };` block.

    Every `t(<n>, ...)` call in the file must lie in such a block, so a block
    the parser cannot read is an error, never a silently smaller universe.
    """
    code = "\n".join(c for c, _ in lex(read(os.path.join(root, MODELS))))
    out, inside = [], 0
    for m in MACHINE_START.finditer(code):
        depth, j = 1, m.end()
        while j < len(code) and depth:
            depth += {"{": 1, "}": -1}.get(code[j], 0)
            j += 1
        block = code[m.end() : j]
        k = KIND.search(block)
        calls = TRANSITION.findall(block)
        if not k:
            raise UniverseError(f"machine without kind at offset {m.start()}")
        inside += len(calls)
        for num in calls:
            item = f"{k.group(1)}#{int(num)}"
            if item not in out:
                out.append(item)
    total = len(TRANSITION.findall(code))
    if total != inside:
        raise UniverseError(f"{total - inside} t(...) call(s) outside any readable Machine block")
    return out


def parse_ids(text, universe):
    """Expand a tag's id list. Returns (ids, errors)."""
    ids, errors = [], []
    for tok in re.split(r"[,\s]+", text.strip()):
        if not tok:
            continue
        m = ID_RANGE.match(tok)
        if m:
            kind, a, b = m.group(1), int(m.group(2)), int(m.group(3))
            if a > b:
                errors.append(f"bad range {tok}")
                continue
            expanded = [f"{kind}#{n}" for n in range(a, b + 1)]
            missing = [x for x in expanded if x not in universe]
            if missing:
                errors.append(f"unknown id(s) in range {tok}: {', '.join(missing)}")
                continue
            ids.extend(expanded)
        elif ID_ONE.match(tok):
            norm = tok
            if "#" in tok:
                k, num = tok.split("#")
                norm = f"{k}#{int(num)}"
            if norm not in universe:
                errors.append(f"unknown id {tok}")
                continue
            ids.append(norm)
        else:
            errors.append(f"unknown id {tok}")
    if not ids and not errors:
        errors.append("empty covers tag")
    return ids, errors


def source_files(root):
    files = []
    for d in SCAN_DIRS:
        base = os.path.join(root, d)
        for dirpath, dirnames, filenames in os.walk(base):
            dirnames[:] = sorted(x for x in dirnames if x != "target")
            files.extend(os.path.join(dirpath, f) for f in filenames if f.endswith(".rs"))
    return sorted(files)


def test_after(lines, i):
    """Read the item after a tag on line i: only blank lines, comments and
    attributes may come before its `fn`. Returns (is_test, ignored, error)."""
    is_test = ignored = False
    attr, depth = "", 0
    for code, _ in lines[i + 1 :]:
        rest = code.strip()
        while rest:
            if depth:
                for k, ch in enumerate(rest):
                    depth += {"[": 1, "]": -1}.get(ch, 0)
                    if depth == 0:
                        attr += rest[: k + 1]
                        rest = rest[k + 1 :].strip()
                        break
                else:
                    attr += rest + " "
                    rest = ""
                if depth == 0:
                    body = attr.strip()
                    if re.fullmatch(r"#\[\s*(?:\w+::)*test\s*\]", body):
                        is_test = True
                    if re.search(r"\bignore\b", body):
                        ignored = True
                    attr = ""
                continue
            if rest.startswith("#["):
                attr, depth, rest = "#[", 1, rest[2:]
                continue
            if FN_REST.match(rest):
                if not is_test:
                    return False, False, "covers tag is not on a test (no #[test] on this fn)"
                return True, ignored, None
            return False, False, "covers tag is not on a test (an item other than a test fn follows it)"
    return False, False, "covers tag is not followed by a test fn"


def scan(root, universe):
    """Returns ({id: [active_count, pending_count]}, [error lines])."""
    hits = {u: [0, 0] for u in universe}
    errors = []
    for path in source_files(root):
        rel = os.path.relpath(path, root)
        try:
            with open(path, encoding="utf-8", errors="replace") as f:
                lines = lex(f.read())
        except OSError as e:
            errors.append(f"{rel}:0: cannot read: {e.strerror}")
            continue
        for i, (code, comment) in enumerate(lines):
            m = TAG.match(comment)
            if not m or code.strip():
                continue
            where = f"{rel}:{i + 1}"
            ids, errs = parse_ids(m.group(1), universe)
            errors.extend(f"{where}: {e}" for e in errs)
            is_test, ignored, err = test_after(lines, i)
            if err:
                errors.append(f"{where}: {err}")
                continue
            for u in dict.fromkeys(ids):
                hits[u][1 if ignored else 0] += 1
    return hits, errors


def main(argv):
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    default_root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
    ap.add_argument("--root", default=default_root)
    args = ap.parse_args(argv)
    root = args.root
    try:
        if not os.path.isdir(root):
            raise UniverseError(f"root {root} is not a directory")
        universe = invariants(root) + transitions(root)
        if not universe:
            raise UniverseError("no invariants or transitions found")
    except UniverseError as e:
        print(f"coverage: cannot read the universe: {e}")
        return 2

    hits, errors = scan(root, universe)
    covered = pending = uncovered = 0
    for u in universe:
        active, ign = hits[u]
        if active:
            covered += 1
            print(f"COVERED {u} {active + ign} test(s)")
        elif ign:
            pending += 1
            print(f"PENDING {u} {ign} test(s)")
        else:
            uncovered += 1
            print(f"UNCOVERED {u}")
    for e in errors:
        print(f"ERROR {e}")
    print(
        f"coverage: {covered}/{len(universe)} covered, {pending} pending, "
        f"{uncovered} uncovered, {len(errors)} errors"
    )
    return 1 if uncovered or errors else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))

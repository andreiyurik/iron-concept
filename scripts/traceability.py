#!/usr/bin/env python3
import glob
import os
import re
import sys
from dataclasses import dataclass, field

RUST_TEST = re.compile(r"\bfn\s+(req_\w+)")
E2E_TEST = re.compile(r"\btest(?:\.describe)?\(\s*(['\"`])(.*?)\1")
REQ_TOKEN = re.compile(r"\bREQ-[A-Za-z0-9]+(?:-[A-Za-z0-9]+)?")
REQ_ID = re.compile(r"REQ-([A-Z]{3})-(\d{3})")
REQ_RANGE = re.compile(r"\bREQ-([A-Z]{3})-(\d{3})\s+to\s+REQ-([A-Z]{3})-(\d{3})")
RUST_SOURCES = ("crates/**/*.rs", "fuzz/fuzz_targets/**/*.rs", "fuzz/src/**/*.rs")
E2E_SOURCES = ("ui/e2e/**/*.spec.ts",)
VECTOR_SOURCES = ("conformance/**/*.yaml",)
VECTOR_READERS = ("crates/*/tests/**/*.rs",)
VECTOR_REQUIREMENT = re.compile(r"\brequirement:\s*(\S+)")
CHECK_SOURCES =("scripts/*.py", "scripts/check", ".github/workflows/*.yml")
CHECK_LEVEL = "ci"
EXEMPT_LEVELS = {"review", "field"}
IMPLEMENTED, PENDING, UNTESTED, EXEMPT = "implemented", "pending", "untested", "review"
MARKERS = (PENDING, UNTESTED)


@dataclass
class Evidence:
    kind: str
    label: str
    location: str
    ids: list = field(default_factory=list)
    problem: str = ""


@dataclass
class Requirement:
    rid: str
    level: str
    marker: str


def expand(prefix, first, last):
    return [f"REQ-{prefix}-{n:03d}" for n in range(first, last + 1)]


def parse_test_name(name, prefixes):
    tokens = name.split("_")
    if tokens[0] != "req":
        return [], f"'{name}' does not start with req_"
    ids, prefix, i = [], None, 1
    while i < len(tokens):
        token = tokens[i]
        following = tokens[i + 1] if i + 1 < len(tokens) else ""
        if token == "req" and prefix is not None:
            i += 1
            continue
        if re.fullmatch(r"[a-z]{3}", token) and following.isdigit():
            if token.upper() not in prefixes:
                return [], f"'{name}': unknown requirement prefix '{token}'"
            prefix = token.upper()
            i += 1
            continue
        if token.isdigit():
            if prefix is None or len(token) != 3:
                return [], f"'{name}': malformed identifier '{token}' (three digits after a prefix)"
            if following == "to" and i + 2 < len(tokens) and tokens[i + 2].isdigit():
                last = tokens[i + 2]
                if len(last) != 3 or int(last) <= int(token):
                    return [], f"'{name}': malformed range {token}_to_{last}"
                ids += expand(prefix, int(token), int(last))
                i += 3
                continue
            ids.append(f"REQ-{prefix}-{token}")
            i += 1
            continue
        break
    if not ids:
        return [], f"'{name}' names no requirement (req_<prefix>_<nnn>_...)"
    return ids, ""


def parse_text(text, prefixes):
    ids, problems = [], []
    for m in REQ_RANGE.finditer(text):
        first, last = int(m.group(2)), int(m.group(4))
        if m.group(1) != m.group(3) or last <= first:
            problems.append(f"malformed range '{m.group(0)}'")
            continue
        ids += expand(m.group(1), first, last)
    for m in REQ_TOKEN.finditer(text):
        strict = REQ_ID.fullmatch(m.group(0))
        if not strict:
            problems.append(f"malformed identifier '{m.group(0)}'")
        elif strict.group(1) not in prefixes:
            problems.append(f"unknown requirement prefix in '{m.group(0)}'")
        else:
            ids.append(m.group(0))
    return sorted(set(ids)), problems


def files(root, patterns):
    found = set()
    for pattern in patterns:
        for f in glob.glob(os.path.join(root, pattern), recursive=True):
            parts = set(os.path.relpath(f, root).split(os.sep))
            if not parts & {"target", "node_modules"}:
                found.add(f)
    return sorted(found)


def read(path):
    with open(path, encoding="utf-8") as source:
        return source.read()


def line_of(text, offset):
    return text.count("\n", 0, offset) + 1


def collect(root, prefixes):
    evidence = []
    for f in files(root, RUST_SOURCES):
        text = read(f)
        rel = os.path.relpath(f, root)
        for m in RUST_TEST.finditer(text):
            ids, problem = parse_test_name(m.group(1), prefixes)
            evidence.append(Evidence("test", m.group(1), f"{rel}:{line_of(text, m.start())}", ids, problem))
    for f in files(root, E2E_SOURCES):
        text = read(f)
        rel = os.path.relpath(f, root)
        for m in E2E_TEST.finditer(text):
            ids, problems = parse_text(m.group(2), prefixes)
            if ids or problems:
                label = f"{os.path.basename(rel)}: {m.group(2).split(':')[0]}"
                evidence.append(Evidence("test", label, f"{rel}:{line_of(text, m.start())}", ids, "; ".join(problems)))
    test_sources = "".join(read(f) for f in files(root, VECTOR_READERS))
    for f in files(root, VECTOR_SOURCES):
        rel = os.path.relpath(f, root)
        if not re.search(r"[\"/]" + re.escape(os.path.basename(f)) + '"', test_sources):
            continue
        for number, line in enumerate(read(f).splitlines(), 1):
            m = VECTOR_REQUIREMENT.search(line)
            if m:
                ids, problems = parse_text(m.group(1), prefixes)
                evidence.append(Evidence("test", rel, f"{rel}:{number}", ids, "; ".join(problems)))
    for f in files(root, CHECK_SOURCES):
        rel = os.path.relpath(f, root)
        if os.path.basename(rel) == "requirements.py":
            continue
        for number, line in enumerate(read(f).splitlines(), 1):
            ids, problems = parse_text(line, prefixes)
            if ids or problems:
                evidence.append(Evidence("check", rel, f"{rel}:{number}", ids, "; ".join(problems)))
    return evidence


def evaluate(requirements, evidence):
    known = {r.rid: r for r in requirements}
    named = {rid: set() for rid in known}
    errors = []
    for e in evidence:
        if e.problem:
            errors.append(f"{e.location}: {e.problem}")
            continue
        for rid in e.ids:
            if rid not in known:
                errors.append(f"{e.location}: {e.label} names {rid}, which no spec defines")
            elif e.kind == "test" or known[rid].level == CHECK_LEVEL:
                named[rid].add(e.label)
    status = {}
    for r in requirements:
        tests = sorted(named[r.rid])
        if r.level in EXEMPT_LEVELS:
            status[r.rid] = (EXEMPT, tests)
        elif r.marker and tests:
            errors.append(f"{r.rid}: marked {r.marker} but named by {', '.join(tests)}; drop '{r.marker}' from its spec marker")
            status[r.rid] = (IMPLEMENTED, tests)
        elif r.marker:
            status[r.rid] = (r.marker, tests)
        elif tests:
            status[r.rid] = (IMPLEMENTED, tests)
        else:
            hint = f"req_{r.rid[4:7].lower()}_{r.rid[8:]}_..."
            errors.append(f"{r.rid}: no test names it ({hint}) and its spec marker says neither pending nor untested")
            status[r.rid] = (PENDING, tests)
    return status, sorted(set(errors))


def summary(status, errors):
    counts = {k: 0 for k in (IMPLEMENTED, PENDING, UNTESTED, EXEMPT)}
    for state, _ in status.values():
        counts[state] += 1
    return (
        f"{len(status)} requirements: {counts[IMPLEMENTED]} implemented, {counts[PENDING]} pending, "
        f"{counts[UNTESTED]} untested, {counts[EXEMPT]} review-only; {len(errors)} traceability failure(s)"
    )


def trace(requirements, prefixes, root="."):
    return evaluate(requirements, collect(root, prefixes))


def main():
    sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
    import requirements as spec_index

    rows = spec_index.all_rows()
    reqs = [Requirement(rid, level, marker) for rid, level, _, _, marker in rows]
    status, errors = trace(reqs, spec_index.prefixes())
    line = summary(status, errors)
    if errors:
        print(f"❌ {line}")
        for e in errors:
            print("  " + e)
        print("  see REQ-OPS-011 in docs/specs/operations.md#engineering-gates")
        sys.exit(1)
    print(f"✅ {line}")


if __name__ == "__main__":
    main()

#!/usr/bin/env python3
import ast
import glob
import os
import re
import sys
from dataclasses import dataclass, field

REQ_TOKEN = re.compile(r"\bREQ-[A-Za-z0-9]+(?:-[A-Za-z0-9]+)?")
REQ_ID = re.compile(r"REQ-([A-Z]{3})-(\d{3})")
REQ_RANGE = re.compile(r"\bREQ-([A-Z]{3})-(\d{3})\s+to\s+REQ-([A-Z]{3})-(\d{3})")
MAX_RANGE = 8
RUST_SOURCES = ("crates/**/*.rs", "fuzz/fuzz_targets/**/*.rs", "fuzz/src/**/*.rs")
E2E_SOURCES = ("ui/e2e/**/*.spec.ts",)
SCRIPT_TEST_SOURCES = ("scripts/tests/**/*.py",)
VECTOR_SOURCES = ("conformance/**/*.yaml",)
VECTOR_REQUIREMENT = re.compile(r"\brequirement:\s*(\S+)")
BASELINE = "scripts/untested-baseline.txt"
EXEMPT_LEVELS = {"review", "field"}
IMPLEMENTED, PENDING, UNTESTED, EXEMPT, RETIRED = "implemented", "pending", "untested", "review", "retired"
MARKERS = (PENDING, UNTESTED, RETIRED)

RUST_FN = re.compile(r"\bfn\s+([A-Za-z_]\w*)")
RUST_ATTRIBUTE_AT_END = re.compile(r"(#\[[^\[\]]*(?:\[[^\[\]]*\][^\[\]]*)*\])\s*$")
RUST_QUALIFIERS_AT_END = re.compile(r"(?:\bpub(?:\([^)]*\))?|\basync|\bconst|\bextern\s+\"[^\"]*\")\s*$")
RUST_TEST_ATTRIBUTE = re.compile(r"^#\[\s*(?:[A-Za-z_]\w*::)*test\b")
RUST_IGNORE_ATTRIBUTE = re.compile(r"\bignore\b")
RUST_RAW_STRING = re.compile(r"b?r(#*)\"")
RUST_CHAR = re.compile(r"'(?:\\(?:x[0-9a-fA-F]{2}|u\{[0-9a-fA-F]+\}|.)|[^\\'\n])'")
E2E_CALL = re.compile(r"\btest((?:\.[A-Za-z_]\w*)*)\s*\(")
E2E_HOOKS = {"beforeEach", "afterEach", "beforeAll", "afterAll", "use", "extend", "setTimeout", "info", "slow", "fail"}
E2E_SKIPS = {"skip", "fixme"}


@dataclass
class Evidence:
    label: str
    location: str
    ids: list = field(default_factory=list)
    problem: str = ""
    ci_only: bool = False


@dataclass
class Requirement:
    rid: str
    level: str
    marker: str


@dataclass
class RustFn:
    name: str
    line: int
    body: tuple
    is_test: bool
    ignored: bool


def expand(prefix, first, last):
    return [f"REQ-{prefix}-{n:03d}" for n in range(first, last + 1)]


def range_problem(first, last):
    if last <= first:
        return "runs backwards"
    if last - first + 1 > MAX_RANGE:
        return f"is wider than {MAX_RANGE} identifiers; list them or split the test"
    return ""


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
                problem = "is malformed" if len(last) != 3 else range_problem(int(token), int(last))
                if problem:
                    return [], f"'{name}': range {token}_to_{last} {problem}"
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
        if m.group(1) != m.group(3):
            problems.append(f"range '{m.group(0)}' spans more than one spec")
            continue
        problem = range_problem(first, last)
        if problem:
            problems.append(f"range '{m.group(0)}' {problem}")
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
            if not parts & {"target", "node_modules", "fixtures"}:
                found.add(f)
    return sorted(found)


def read(path):
    with open(path, encoding="utf-8") as source:
        return source.read()


def line_of(text, offset):
    return text.count("\n", 0, offset) + 1


def blank(buffer, start, end):
    for k in range(start, end):
        if buffer[k] != "\n":
            buffer[k] = " "


def rust_views(text):
    code, prose = list(text), list(text)
    i, n = 0, len(text)
    while i < n:
        word_start = i == 0 or not (text[i - 1].isalnum() or text[i - 1] == "_")
        if text.startswith("//", i):
            end = text.find("\n", i)
            end = n if end < 0 else end
            blank(code, i, end)
            blank(prose, i, end)
            i = end
            continue
        if text.startswith("/*", i):
            depth, j = 1, i + 2
            while j < n and depth:
                if text.startswith("/*", j):
                    depth, j = depth + 1, j + 2
                elif text.startswith("*/", j):
                    depth, j = depth - 1, j + 2
                else:
                    j += 1
            blank(code, i, j)
            blank(prose, i, j)
            i = j
            continue
        raw = RUST_RAW_STRING.match(text, i) if word_start else None
        if raw:
            close = '"' + raw.group(1)
            end = text.find(close, raw.end())
            end = n if end < 0 else end
            blank(code, raw.end(), end)
            i = min(n, end + len(close))
            continue
        if text[i] == '"':
            j = i + 1
            while j < n and text[j] != '"':
                j += 2 if text[j] == "\\" else 1
            blank(code, i + 1, min(j, n))
            i = j + 1
            continue
        if text[i] == "'":
            char = RUST_CHAR.match(text, i)
            if char:
                blank(code, i + 1, char.end() - 1)
                i = char.end()
                continue
        i += 1
    return "".join(code), "".join(prose)


def matching(code, open_at, opening, closing):
    depth = 0
    for k in range(open_at, len(code)):
        if code[k] == opening:
            depth += 1
        elif code[k] == closing:
            depth -= 1
            if depth == 0:
                return k
    return len(code) - 1


def rust_attributes(code, fn_start):
    before = code[:fn_start]
    attributes = []
    while True:
        qualifier = RUST_QUALIFIERS_AT_END.search(before)
        if qualifier and qualifier.group(0).strip():
            before = before[: qualifier.start()]
            continue
        attribute = RUST_ATTRIBUTE_AT_END.search(before)
        if not attribute:
            return attributes
        attributes.append(re.sub(r"\s+", " ", attribute.group(1)))
        before = before[: attribute.start()]


def rust_functions(code):
    found = []
    for m in RUST_FN.finditer(code):
        brace, semicolon = code.find("{", m.end()), code.find(";", m.end())
        if brace < 0 or 0 <= semicolon < brace:
            continue
        attributes = rust_attributes(code, m.start())
        is_test = any(RUST_TEST_ATTRIBUTE.search(a) for a in attributes)
        ignored = any(RUST_IGNORE_ATTRIBUTE.search(a) for a in attributes if not RUST_TEST_ATTRIBUTE.search(a))
        found.append(RustFn(m.group(1), line_of(code, m.start()), (brace, matching(code, brace, "{", "}")), is_test, ignored))
    return found


def collect_rust(root, prefixes):
    evidence, sources = [], []
    for f in files(root, RUST_SOURCES):
        rel = os.path.relpath(f, root)
        code, prose = rust_views(read(f))
        functions = rust_functions(code)
        sources.append((rel, prose, functions))
        for fn in functions:
            if not fn.name.startswith("req_"):
                continue
            location = f"{rel}:{fn.line}"
            ids, problem = parse_test_name(fn.name, prefixes)
            if not problem and not fn.is_test:
                problem = f"'{fn.name}' is named for a requirement but is not a test (no test attribute directly above it)"
            elif not problem and fn.ignored:
                problem = f"'{fn.name}' is ignored, so it proves nothing; remove #[ignore] or the requirement from its name"
            evidence.append(Evidence(fn.name, location, ids, problem))
    return evidence, sources


def reader_tests(sources, vector):
    pattern = re.compile(r"[\"/]" + re.escape(vector) + '"')
    readers = set()
    for _, prose, functions in sources:
        loaders = []
        for fn in functions:
            if pattern.search(prose, fn.body[0], fn.body[1]):
                if fn.is_test and not fn.ignored:
                    readers.add(fn.name)
                elif not fn.is_test:
                    loaders.append(fn.name)
        for loader in loaders:
            call = re.compile(r"\b" + re.escape(loader) + r"\s*\(")
            for fn in functions:
                if fn.is_test and not fn.ignored and call.search(prose, fn.body[0], fn.body[1]):
                    readers.add(fn.name)
    return readers


def collect_vectors(root, prefixes, sources):
    evidence = []
    for f in files(root, VECTOR_SOURCES):
        rel = os.path.relpath(f, root)
        named_by_readers = set()
        for reader in reader_tests(sources, os.path.basename(f)):
            ids, problem = parse_test_name(reader, prefixes) if reader.startswith("req_") else ([], "x")
            if not problem:
                named_by_readers.update(ids)
        for number, line in enumerate(read(f).splitlines(), 1):
            m = VECTOR_REQUIREMENT.search(line)
            if not m:
                continue
            ids, problems = parse_text(m.group(1), prefixes)
            if problems:
                evidence.append(Evidence(rel, f"{rel}:{number}", [], "; ".join(problems)))
            proven = [rid for rid in ids if rid in named_by_readers]
            if proven:
                evidence.append(Evidence(rel, f"{rel}:{number}", proven))
    return evidence


def js_without_comments(text):
    out, strings = list(text), []
    i, n = 0, len(text)
    while i < n:
        if text.startswith("//", i):
            end = text.find("\n", i)
            end = n if end < 0 else end
            blank(out, i, end)
            i = end
            continue
        if text.startswith("/*", i):
            end = text.find("*/", i + 2)
            end = n if end < 0 else end + 2
            blank(out, i, end)
            i = end
            continue
        if text[i] in "'\"`":
            quote, j = text[i], i + 1
            while j < n and text[j] != quote:
                j += 2 if text[j] == "\\" else 1
            strings.append((i, min(j, n - 1)))
            i = j + 1
            continue
        i += 1
    return "".join(out), strings


def inside(strings, offset):
    return any(a <= offset <= b for a, b in strings)


def js_matching_paren(code, strings, open_at):
    depth, k = 0, open_at
    ends = {a: b for a, b in strings}
    while k < len(code):
        if k in ends:
            k = ends[k] + 1
            continue
        if code[k] == "(":
            depth += 1
        elif code[k] == ")":
            depth -= 1
            if depth == 0:
                return k
        k += 1
    return len(code) - 1


@dataclass
class E2ECall:
    kind: str
    title: str
    line: int
    span: tuple
    declared_skip: bool
    runtime_skip: bool = False


def e2e_calls(code, strings):
    calls = []
    for m in E2E_CALL.finditer(code):
        if inside(strings, m.start()):
            continue
        chain = [c for c in m.group(1).split(".") if c]
        if set(chain) & E2E_HOOKS:
            continue
        open_at = m.end() - 1
        span = (m.start(), js_matching_paren(code, strings, open_at))
        first = re.match(r"\s*(['\"`])", code[open_at + 1 :])
        title = ""
        if first:
            start = open_at + 1 + first.start(1)
            end = next(b for a, b in strings if a == start)
            title = code[start + 1 : end]
        skip = bool(set(chain) & E2E_SKIPS)
        if skip and not first and "describe" not in chain:
            calls.append(E2ECall("runtime-skip", "", line_of(code, m.start()), span, True))
            continue
        kind = "describe" if "describe" in chain else "step" if "step" in chain else "test"
        calls.append(E2ECall(kind, title, line_of(code, m.start()), span, skip))
    return calls


def enclosing(calls, call):
    return [c for c in calls if c is not call and c.kind in ("describe", "test") and c.span[0] < call.span[0] <= c.span[1]]


def e2e_live(calls):
    file_skipped = any(c.kind == "runtime-skip" and not enclosing(calls, c) for c in calls)
    for skip in (c for c in calls if c.kind == "runtime-skip"):
        owners = enclosing(calls, skip)
        if owners:
            min(owners, key=lambda c: c.span[1] - c.span[0]).runtime_skip = True

    def skipped(call):
        own = call.declared_skip or call.runtime_skip
        return file_skipped or own or any(c.declared_skip or c.runtime_skip for c in enclosing(calls, call))

    live_tests = [c for c in calls if c.kind == "test" and not skipped(c)]
    live = list(live_tests)
    for c in calls:
        if c.kind == "step" and not skipped(c) and any(o.kind == "test" for o in enclosing(calls, c)):
            live.append(c)
        if c.kind == "describe" and not skipped(c) and any(c.span[0] < t.span[0] <= c.span[1] for t in live_tests):
            live.append(c)
    return live


def collect_e2e(root, prefixes):
    evidence = []
    for f in files(root, E2E_SOURCES):
        rel = os.path.relpath(f, root)
        code, strings = js_without_comments(read(f))
        for call in e2e_live(e2e_calls(code, strings)):
            ids, problems = parse_text(call.title, prefixes)
            if ids or problems:
                label = f"{os.path.basename(rel)}: {call.title.split(':')[0]}"
                evidence.append(Evidence(label, f"{rel}:{call.line}", ids, "; ".join(problems)))
    return evidence


def skipped_by(decorators):
    return any("skip" in ast.unparse(d) for d in decorators)


def collect_script_tests(root, prefixes):
    evidence = []
    for f in files(root, SCRIPT_TEST_SOURCES):
        rel = os.path.relpath(f, root)
        tree = ast.parse(read(f), filename=rel)
        for cls in [n for n in ast.walk(tree) if isinstance(n, ast.ClassDef)]:
            for fn in [n for n in cls.body if isinstance(n, ast.FunctionDef)]:
                if not fn.name.startswith("test_req_"):
                    continue
                ids, problem = parse_test_name(fn.name[len("test_") :], prefixes)
                if not problem and (skipped_by(cls.decorator_list) or skipped_by(fn.decorator_list)):
                    problem = f"'{fn.name}' is skipped, so it proves nothing"
                evidence.append(Evidence(fn.name, f"{rel}:{fn.lineno}", ids, problem, ci_only=True))
    return evidence


def collect(root, prefixes):
    rust, sources = collect_rust(root, prefixes)
    return rust + collect_vectors(root, prefixes, sources) + collect_e2e(root, prefixes) + collect_script_tests(root, prefixes)


def load_baseline(root):
    path = os.path.join(root, BASELINE)
    if not os.path.exists(path):
        return set()
    return {line.strip() for line in read(path).splitlines() if line.strip()}


def evaluate(requirements, evidence, baseline=frozenset()):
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
            elif e.ci_only and known[rid].level != "ci":
                errors.append(
                    f"{e.location}: {e.label} is a script test, which proves only a ci requirement, "
                    f"and {rid} is {known[rid].level}; name it in a Rust or e2e test"
                )
            else:
                named[rid].add(e.label)
    status = {}
    for r in requirements:
        tests = sorted(named[r.rid])
        if r.marker == RETIRED:
            status[r.rid] = (RETIRED, tests)
        elif r.level in EXEMPT_LEVELS:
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
    untested = {rid for rid, (state, _) in status.items() if state == UNTESTED}
    for rid in sorted(untested - baseline):
        errors.append(f"{rid}: marked untested but not in {BASELINE}; the list only shrinks, so name it in a test")
    for rid in sorted(baseline - untested):
        errors.append(f"{rid}: listed in {BASELINE} but not marked untested; delete the line")
    return status, sorted(set(errors))


def summary(status, errors):
    counts = {k: 0 for k in (IMPLEMENTED, PENDING, UNTESTED, EXEMPT, RETIRED)}
    for state, _ in status.values():
        counts[state] += 1
    return (
        f"{len(status)} requirements: {counts[IMPLEMENTED]} implemented, {counts[PENDING]} pending, "
        f"{counts[UNTESTED]} untested, {counts[EXEMPT]} review-only, {counts[RETIRED]} retired; {len(errors)} traceability failure(s)"
    )


def trace(requirements, prefixes, root="."):
    return evaluate(requirements, collect(root, prefixes), load_baseline(root))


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
        print("  see docs/decisions/0027-requirement-traceability-and-one-check.md")
        sys.exit(1)
    print(f"✅ {line}")


if __name__ == "__main__":
    main()

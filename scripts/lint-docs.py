#!/usr/bin/env python3
import glob
import os
import re
import subprocess
import sys
import tokenize

errors: list[str] = []
VENDORED = {"node_modules", "target"}
DERIVED = os.path.join("site", "src", "content", "docs", "")


def files(pattern: str) -> list[str]:
    return [f for f in glob.glob(pattern, recursive=True) if not VENDORED & set(f.split(os.sep)) and not f.startswith(DERIVED)]


for f in files("**/*.md"):
    d = os.path.dirname(f)
    text = open(f, encoding="utf-8").read()
    stripped = re.sub(r"```.*?```", "", text, flags=re.S)
    for m in re.finditer(r"\]\(([^)\s]+)\)", stripped):
        link = m.group(1).split("#")[0]
        if not link or link.startswith(("http://", "https://", "mailto:")):
            continue
        if not os.path.exists(os.path.join(d, link)):
            errors.append(f"{f}: broken link → {link}")

for pattern in ("**/*.md", "**/*.svg", "**/*.html"):
    for f in files(pattern):
        for i, line in enumerate(open(f, encoding="utf-8", errors="ignore"), 1):
            if re.search(r"[Ѐ-ӿ]", line):
                errors.append(f"{f}:{i}: Cyrillic text (docs are English-only)")

for sub in ("specs", "decisions", "vision", "business", "guides"):
    for f in glob.glob(f"docs/{sub}/**/*.md", recursive=True):
        if os.path.basename(f) == "README.md":
            continue
        head = open(f, encoding="utf-8").read(400)
        if not head.startswith("---") or "status:" not in head or "type:" not in head:
            errors.append(f"{f}: missing frontmatter with status: and type:")

FORBIDDEN = re.compile(
    r"\b(blazing(ly)?[- ]fast|revolutionary|game[- ]chang\w+|"
    r"best[- ]in[- ]class|next[- ]generation|cutting[- ]edge)\b",
    re.I,
)
for f in files("**/*.md"):
    for i, line in enumerate(open(f, encoding="utf-8"), 1):
        if FORBIDDEN.search(line):
            errors.append(f"{f}:{i}: marketing superlative — say what it does instead")

req = subprocess.run(
    [sys.executable, os.path.join(os.path.dirname(__file__), "requirements.py"), "--check"],
    capture_output=True, text=True,
)
if req.returncode != 0:
    errors.extend(l.strip() for l in req.stdout.splitlines()[1:])
    if req.stderr.strip():
        errors.append("scripts/requirements.py crashed: " + req.stderr.strip().splitlines()[-1])

def rust_comment(line: str, state: dict) -> bool:
    i = 0
    while i < len(line):
        c = line[i]
        if state["string"]:
            if c == "\\":
                i += 2
                continue
            if c == '"':
                state["string"] = False
        elif c == '"':
            state["string"] = True
        elif c == "'" and re.match(r"'(\\.|[^\\'])'", line[i:]):
            i += len(re.match(r"'(\\.|[^\\'])'", line[i:]).group(0))
            continue
        elif line.startswith("//", i) or line.startswith("/*", i):
            return True
        i += 1
    return False


for f in glob.glob("crates/**/*.rs", recursive=True) + glob.glob("fuzz/fuzz_targets/*.rs") + glob.glob("fuzz/src/**/*.rs", recursive=True):
    state = {"string": False}
    for i, line in enumerate(open(f, encoding="utf-8"), 1):
        if rust_comment(line, state):
            errors.append(f"{f}:{i}: comment in code (code carries no comments)")

for f in glob.glob("crates/*/Cargo.toml") + ["Cargo.toml", "fuzz/Cargo.toml", "deny.toml"]:
    for i, line in enumerate(open(f, encoding="utf-8"), 1):
        if re.match(r"\s*#(?!\[)", line):
            errors.append(f"{f}:{i}: comment in code (code carries no comments)")

for f in glob.glob("scripts/**/*.py", recursive=True) + ["scripts/check"]:
    with open(f, "rb") as source:
        for token in tokenize.tokenize(source.readline):
            if token.type == tokenize.COMMENT and not (token.start[0] == 1 and token.string.startswith("#!")):
                errors.append(f"{f}:{token.start[0]}: comment in code (code carries no comments)")

if errors:
    print(f"❌ {len(errors)} problem(s):")
    for e in errors:
        print("  " + e)
    sys.exit(1)
print("✅ docs lint clean")

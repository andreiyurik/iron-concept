#!/usr/bin/env python3
import hashlib
import os
import re
import sys
from collections import defaultdict

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SOURCES = "crates"
BASELINE = "scripts/duplicate-baseline.txt"
WINDOW = 8
PUNCTUATION_ONLY = re.compile(r"^[\s{}()\[\];,.]*$")


def rust_files(root):
    for directory, subdirectories, files in os.walk(os.path.join(root, SOURCES)):
        subdirectories[:] = sorted(d for d in subdirectories if d != "target")
        for name in sorted(files):
            if name.endswith(".rs"):
                yield os.path.join(directory, name)


def meaningful_lines(text):
    for number, line in enumerate(text.splitlines(), 1):
        if not PUNCTUATION_ONLY.match(line):
            yield number, line.strip()


def fingerprint(lines):
    return hashlib.sha1("\n".join(lines).encode()).hexdigest()[:12]


def windows(sources):
    found = defaultdict(list)
    for path, text in sources:
        lines = list(meaningful_lines(text))
        for start in range(len(lines) - WINDOW + 1):
            chunk = lines[start : start + WINDOW]
            found[fingerprint([line for _, line in chunk])].append((path, chunk[0][0], chunk[0][1]))
    return found


def duplicated(sources):
    return {key: places for key, places in windows(sources).items() if len(places) > 1}


def copies(duplicates, keys):
    by_files = defaultdict(list)
    for key in keys:
        by_files[tuple(sorted({path for path, _, _ in duplicates[key]}))].append(key)
    for files, group in sorted(by_files.items()):
        first = min((place for key in group for place in duplicates[key]), key=lambda place: place[:2])
        starts = ", ".join(f"{path}:{min(line for key in group for p, line, _ in duplicates[key] if p == path)}" for path in files)
        yield f"{len(group)} repeated {WINDOW}-line window(s) in {starts}, first `{first[2]}`: {' '.join(sorted(group))}"


def evaluate(duplicates, baseline):
    errors = list(copies(duplicates, set(duplicates) - baseline))
    for key in sorted(baseline - set(duplicates)):
        errors.append(f"{key}: no longer duplicated; delete it from {BASELINE}")
    return errors


def load_baseline(root):
    with open(os.path.join(root, BASELINE), encoding="utf-8") as source:
        return {line.strip() for line in source if line.strip()}


def read_sources(root):
    for path in rust_files(root):
        with open(path, encoding="utf-8") as source:
            yield os.path.relpath(path, root), source.read()


def main():
    duplicates = duplicated(read_sources(ROOT))
    errors = evaluate(duplicates, load_baseline(ROOT))
    if errors:
        print(f"❌ duplicated code: move a shared helper into iron-testkit or the owning crate, or delete the copy ({len(errors)}):")
        for error in errors:
            print(f"  {error}")
        sys.exit(1)
    print(f"✅ duplicated code: no {WINDOW}-line window repeats beyond the {len(duplicates)} in {BASELINE}")


if __name__ == "__main__":
    main()

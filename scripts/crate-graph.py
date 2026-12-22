#!/usr/bin/env python3
import json
import os
import re
import subprocess
import sys

WRITE_PATH = {"iron-drivers", "iron-edge"}
WRITE_PATH_PREFIX = "iron-command"
SHARED = {"iron-domain", "iron-config", "iron-transport", "iron-sqlite"}
AGENT_INTERFACE = {"iron-core", "iron-logic"}
AGENT_INTERFACE_CLIENTS = {"iron-cli"}
WIRING = {"iron-cli", "iron-runtime"}
TEST_SUPPORT = {"iron-testkit"}
HANDLE_ALLOWLIST = {("iron-runtime", "crates/iron-runtime/src/commands.rs")}
WRITE_HANDLES = re.compile(r"\b(CommandSender|EdgeCommands)\b")


def is_write_path(name):
    return name in WRITE_PATH or name.startswith(WRITE_PATH_PREFIX)


def metadata():
    out = subprocess.run(
        ["cargo", "metadata", "--format-version", "1", "--all-features", "--locked"],
        cwd=os.path.dirname(os.path.dirname(os.path.abspath(__file__))),
        check=True,
        capture_output=True,
        text=True,
    )
    return json.loads(out.stdout)


def runtime_graph(meta):
    names = {p["id"]: p["name"] for p in meta["packages"]}
    graph = {}
    for node in meta["resolve"]["nodes"]:
        deps = set()
        for dep in node["deps"]:
            kinds = {k["kind"] for k in dep["dep_kinds"]}
            if kinds & {None, "build"}:
                deps.add(names[dep["pkg"]])
        graph.setdefault(names[node["id"]], set()).update(deps)
    return graph


def reachable(graph, start):
    seen, stack, via = set(), [start], {start: None}
    while stack:
        name = stack.pop()
        for dep in graph.get(name, ()):
            if dep not in seen:
                seen.add(dep)
                via[dep] = name
                stack.append(dep)
    return seen, via


def path_to(via, target):
    chain = [target]
    while via[chain[-1]] is not None:
        chain.append(via[chain[-1]])
    return " -> ".join(reversed(chain))


def handle_uses(manifest_path):
    src = os.path.join(os.path.dirname(manifest_path), "src")
    found = []
    for root, _, files in os.walk(src):
        for f in sorted(files):
            if not f.endswith(".rs"):
                continue
            path = os.path.join(root, f)
            with open(path, encoding="utf-8") as source:
                for n, line in enumerate(source, 1):
                    if WRITE_HANDLES.search(line):
                        found.append(f"{os.path.relpath(path)}:{n}")
    return found


def classify(members):
    return sorted(n for n in members if not is_write_path(n) and n not in SHARED | WIRING | TEST_SUPPORT | AGENT_INTERFACE)


def violations(meta, uses=handle_uses):
    graph = runtime_graph(meta)
    members = {p["name"]: p["manifest_path"] for p in meta["packages"] if p["id"] in meta["workspace_members"]}
    read_path = classify(members)
    errors = []
    for name in read_path:
        deps, via = reachable(graph, name)
        for dep in sorted(d for d in deps if is_write_path(d)):
            errors.append(f"{name} is a READ-path crate but depends on the WRITE-path crate {dep}: {path_to(via, dep)}")
        for where in uses(members[name]):
            errors.append(f"{where}: READ-path crate {name} names a command handle (CommandSender or EdgeCommands)")
    for name in sorted(WIRING & set(members)):
        for where in uses(members[name]):
            path = where.rsplit(":", 1)[0]
            if (name, path) not in HANDLE_ALLOWLIST:
                errors.append(
                    f"{where}: wiring crate {name} names a command handle (CommandSender or EdgeCommands); "
                    "only the WRITE path's wiring may, listed in HANDLE_ALLOWLIST with its file"
                )
    for name in sorted(SHARED & set(members)):
        deps, via = reachable(graph, name)
        for dep in sorted(d for d in deps if is_write_path(d)):
            errors.append(f"{name} is shared by both paths but depends on the WRITE-path crate {dep}: {path_to(via, dep)}")
    for name in sorted(n for n in members if n not in AGENT_INTERFACE | AGENT_INTERFACE_CLIENTS):
        deps, via = reachable(graph, name)
        for dep in sorted(deps & AGENT_INTERFACE):
            errors.append(
                f"{name} depends on the agent interface {dep}: {path_to(via, dep)}; "
                "runtime crates read the project through iron-config"
            )
    for name in sorted(AGENT_INTERFACE & set(members)):
        deps, via = reachable(graph, name)
        for dep in sorted(d for d in deps if is_write_path(d)):
            errors.append(f"the agent interface {name} depends on the WRITE-path crate {dep}: {path_to(via, dep)}")
    return errors, read_path, sorted(WIRING & set(members))


def main():
    errors, read_path, wiring = violations(metadata())
    if errors:
        print("❌ READ/WRITE crate graph (REQ-RWS-001):")
        for e in errors:
            print(f"  {e}")
        sys.exit(1)
    allowed = ", ".join(sorted(path for _, path in HANDLE_ALLOWLIST)) or "no file"
    print(
        f"✅ READ/WRITE crate graph: no WRITE-path crate is reachable from {', '.join(read_path)}, "
        f"and {', '.join(wiring)} name a command handle only in {allowed} (REQ-RWS-001); "
        f"{', '.join(sorted(AGENT_INTERFACE))} is reached only from {', '.join(sorted(AGENT_INTERFACE_CLIENTS))} and reaches no WRITE-path crate"
    )


if __name__ == "__main__":
    main()

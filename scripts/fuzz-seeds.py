#!/usr/bin/env python3
import glob
import hashlib
import json
import os
import struct
import sys

import yaml

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
CORPUS = os.path.join(ROOT, "fuzz", "corpus")
EXPRESSION_KEYS = {"expr", "template", "derived", "suppressed_when", "expression"}
EXPRESSION_CHOICES = bytes([0, 1, 2, 3, 6, 7, 8, 9])
PROJECT_PATHS = [
    "config/tags/a.yaml",
    "config/tags/zone/b.yaml",
    "config/commands/c.yaml",
    "config/connections.yaml",
    "config/historian.yaml",
    "config/iron.yaml",
    "test/sim/scenarios/s.yaml",
    "test/sim/scenarios/t.yaml",
]
COIL, DISCRETE, HOLDING, INPUT = 0, 1, 2, 3
TAG_TYPES = ["bool", "int16", "int32", "uint16", "uint32", "float32", "float64"]
BYTE_ORDERS = ["ABCD", "CDAB", "BADC", "DCBA"]
MODBUS_REPLIES = [
    (HOLDING, 3, bytes([0, 1, 0, 0, 0, 9, 1, 3, 6, 0x02, 0x2B, 0, 0, 0, 0x64])),
    (COIL, 19, bytes([0, 1, 0, 0, 0, 6, 1, 1, 3, 0xCD, 0x6B, 0x05])),
    (DISCRETE, 22, bytes([0, 1, 0, 0, 0, 6, 1, 2, 3, 0xAC, 0xDB, 0x35])),
    (INPUT, 1, bytes([0, 1, 0, 0, 0, 5, 1, 4, 2, 0, 0x0A])),
    (INPUT, 1, bytes([0, 1, 0, 0, 0, 3, 1, 0x84, 2])),
    (HOLDING, 2, bytes([0, 1, 0, 0, 0, 7, 1, 3, 4, 0x41, 0x20, 0, 0, 0, 2, 0, 0, 0, 5, 1, 3, 2, 0, 7])),
]


S7_CONFIRM = b"\x03\0\0\x0b\x06\xd0\0\x01\0\x01\0"
S7_SETUP = b"\x32\x03\0\0\0\x01\0\x08\0\0\0\0\xf0\0\0\x01\0\x01\0\xf0"
S7_ITEMS = [b"\xff\x04\0\x20\x41\x48\0\0", b"\x05\0\0\0"]


MINIMAL_PROGRAM = b"""PROGRAM Main
VAR_INPUT a_go : BOOL; END_VAR
VAR_OUTPUT a_out : BOOL; END_VAR
VAR delay : TON; count : INT; END_VAR
delay(IN := a_go, PT := T#200ms);
IF delay.Q THEN count := count + 1; END_IF;
WHILE count > 100 DO count := count - 1; END_WHILE;
a_out := delay.Q;
END_PROGRAM
CONFIGURATION c
RESOURCE r ON PLC
TASK t(INTERVAL := T#100ms, PRIORITY := 1);
PROGRAM m WITH t : Main;
END_RESOURCE
END_CONFIGURATION
"""


def load(path):
    with open(path, encoding="utf-8") as f:
        return yaml.safe_load(f)


def walk(node, key=None):
    if isinstance(node, dict):
        for k, v in node.items():
            yield from walk(v, k)
    elif isinstance(node, list):
        for v in node:
            yield from walk(v, key)
    else:
        yield key, node


def projects(node):
    if isinstance(node, dict):
        files = node.get("files")
        if isinstance(files, dict) and all(isinstance(v, str) for v in files.values()):
            yield files
        for v in node.values():
            yield from projects(v)
    elif isinstance(node, list):
        for v in node:
            yield from projects(v)


def slot(path, n):
    for i, prefix in enumerate(PROJECT_PATHS):
        if path == prefix:
            return i
    if path.startswith("config/tags/"):
        return n % 2
    if path.startswith("config/commands/"):
        return 2
    if path.startswith("test/sim/scenarios/"):
        return 6 + n % 2
    if path.startswith("config/"):
        return 5
    return None


def encode_project(files):
    out = bytearray()
    for n, (path, text) in enumerate(sorted(files.items())):
        i = slot(path, n)
        if i is not None:
            out += bytes([i]) + text.encode("utf-8").replace(b"\0", b"") + b"\0"
    return bytes(out)


def main():
    vectors = {os.path.basename(p): load(p) for p in sorted(glob.glob(os.path.join(ROOT, "conformance", "*.yaml")))}
    greenhouse = {}
    for p in sorted(glob.glob(os.path.join(ROOT, "examples", "greenhouse", "**", "*.yaml"), recursive=True)):
        rel = os.path.relpath(p, os.path.join(ROOT, "examples", "greenhouse")).replace(os.sep, "/")
        with open(p, encoding="utf-8") as f:
            greenhouse[rel] = f.read()

    seeds = {name: set() for name in ["expression", "source", "yaml", "project", "modbus_frame", "modbus_client", "modbus_rtu", "s7_client", "domain", "command_request", "structured_text", "plcopen"]}
    all_projects = [greenhouse] + [files for data in vectors.values() for files in projects(data)]
    parsed_files = [load_text(text) for files in all_projects for text in files.values()]

    for data in list(vectors.values()) + parsed_files:
        for key, value in walk(data):
            if not isinstance(value, str):
                continue
            if key in EXPRESSION_KEYS:
                seeds["expression"].add(EXPRESSION_CHOICES + value.encode("utf-8"))
            if value.startswith(("modbus://", "sim://")):
                seeds["source"].add(value.encode("utf-8"))
    for case in vectors.get("sim.yaml", {}).get("durations", []):
        seeds["source"].add(str(case["text"]).encode("utf-8"))

    for files in all_projects:
        seeds["project"].add(encode_project(files))
        for text in files.values():
            body = text.encode("utf-8")
            for op, value in [(0, b"7"), (1, b"Tank high"), (2, b""), (4, b"0x10")]:
                seeds["yaml"].add(bytes([op, 0, 1]) + b"limit\0" + value + b"\0" + body)

    for table, count, stream in MODBUS_REPLIES:
        seeds["modbus_frame"].add(bytes([table, count >> 8, count & 0xFF, 255]) + stream)
        for chunk in [1, 255]:
            reads = bytes([table, 0, 0, count >> 8, count & 0xFF]) * 2
            seeds["modbus_client"].add(bytes([1, chunk]) + reads + stream + stream.replace(b"\0\x01", b"\0\x02", 1))

    for case in vectors.get("modbus-rtu.yaml", {}).get("answers", []):
        request, arrives = bytes.fromhex(case["pdu"]), bytes.fromhex(case["arrives"])
        seeds["modbus_rtu"].add(bytes([case["unit"], request[0] - 1]) + request[3:5] + arrives)

    for chunk in [1, 255]:
        for item in S7_ITEMS:
            read = b"\x32\x03\0\0\0\x02\0\x02" + struct.pack(">H", len(item)) + b"\0\0\x04\x01" + item
            stream = S7_CONFIRM + b"".join(struct.pack(">BBH", 3, 0, len(m) + 7) + b"\x02\xf0\x80" + m for m in [S7_SETUP, read])
            seeds["s7_client"].add(bytes([chunk, 0, 0, 0, 3]) + stream)
    for case in vectors.get("s7.yaml", {}).get("addresses", []):
        seeds["source"].add(f"s7://plc/{case['text']}".encode("utf-8"))
    for case in vectors.get("mqtt.yaml", {}).get("addresses", []):
        seeds["source"].add(case["text"].encode("utf-8"))

    alarm = struct.pack(">Bd", 0, 180.0) + struct.pack(">HHH", 8, 1000, 0)
    for value in [170.0, 185.0, 190.0, 175.0, 160.0]:
        alarm += struct.pack(">HBdB", 500, 1, value, 0)
    for case in vectors.get("decode.yaml", {}).get("modbus", []):
        registers = case["registers"]
        bit = case.get("bit", 255)
        head = bytes([TAG_TYPES.index(case["type"]), BYTE_ORDERS.index(case.get("order", "ABCD")), bit, len(registers)])
        body = b"".join(struct.pack(">H", r) for r in registers)
        scaling = struct.pack(">dddddd", 4.0, 20.0, 0.0, 200.0, 0.0, 200.0)
        seeds["domain"].add(head + body + scaling + alarm)

    for case in vectors.get("commands.yaml", {}).get("request", {}).get("cases", []):
        request = {"command": "site.vent_setpoint", "value": case["request"]["value"], "request_id": "seed-1"}
        if "confirmed" in case["request"]:
            request["confirmed"] = case["request"]["confirmed"]
        seeds["command_request"].add(json.dumps(request).encode("utf-8"))
    seeds["command_request"].add(b'{"command":"site.vent_setpoint","value":40,"request_id":"has space"}')

    seeds["structured_text"].add(MINIMAL_PROGRAM)
    for deep in (
        b"count := 1" + b" + count" * 240 + b";",
        b"IF a_go THEN " * 120 + b"count := 1;" + b" END_IF;" * 120,
        b"count := 1" + b" + count" * 60 + b" + cou" + b"(" * 104 + b"nt" + b" + count" * 60 + b";",
        b"count := " + b"MAX(count, " * 6 + b"count" + b")" * 6 + b";",
        b"count := " + b"a[1, " * 6 + b"count" + b"]" * 5 + b";",
        b";IF a_go THEN count := (" * 6 + b"1;",
    ):
        seeds["structured_text"].add(MINIMAL_PROGRAM.replace(b"a_out := delay.Q;", deep + b" a_out := delay.Q;"))
    programs = sorted(glob.glob(os.path.join(ROOT, "examples", "*", "plc", "**", "*.st"), recursive=True))
    sources = []
    for p in programs:
        with open(p, "rb") as f:
            sources.append(f.read())
    seeds["structured_text"].update(sources)
    seeds["structured_text"].add(b"\n".join(sources))

    for p in glob.glob(os.path.join(ROOT, "crates", "iron-core", "tests", "fixtures", "*.xml")):
        with open(p, "rb") as f:
            whole = f.read()
        seeds["plcopen"].add(whole)
        seeds["plcopen"].add(whole.replace(b"interfaceasplaintext", b"attributes"))
        seeds["plcopen"].add(whole.replace(b"<ST>", b"<LD>").replace(b"</ST>", b"</LD>"))

    for name, items in seeds.items():
        directory = os.path.join(CORPUS, name)
        os.makedirs(directory, exist_ok=True)
        for item in items:
            with open(os.path.join(directory, hashlib.sha1(item).hexdigest()), "wb") as f:
                f.write(item)
        print(f"{name}: {len(items)} seeds")
        if not items:
            sys.exit(f"no seeds for {name}")


def load_text(text):
    try:
        return yaml.safe_load(text)
    except yaml.YAMLError:
        return None


if __name__ == "__main__":
    main()

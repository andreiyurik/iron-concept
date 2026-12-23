#!/usr/bin/env python3
import argparse
import json
import os
import re
import shutil
import signal
import socket
import subprocess
import sys
import tempfile
import time

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
GUIDES = os.path.join(ROOT, "docs", "guides")
SOLUTIONS = os.path.join(ROOT, "scripts", "tests", "fixtures", "guides", "solutions.json")
FIRST, PLC, INDEX = "first-project.md", "plc-logic.md", "learn/README.md"
PATHS = [
    [(FIRST, None), ("alarms-and-commands.md", "## 4."), (PLC, None)],
    [
        (INDEX, None),
        ("learn/1-a-blinking-lamp.md", None),
        ("learn/2-start-and-stop.md", None),
        (PLC, "## 5."),
        ("learn/3-a-pit-and-a-pump.md", None),
        ("learn/4-protection.md", None),
        ("learn/5-the-pump-station.md", None),
    ],
]
STATION, SUMP, ROOM = "config/tags/station.yaml", "plc/ps_plc/sump.st", "plc/plc/room.st"
BLINK, PIT = "test/sim/scenarios/blink.yaml", "test/sim/scenarios/pit_by_itself.yaml"
UNDO, BLOCK = None, "{block}"
EDITS = {
    FIRST: [
        ("change its limit from 85 to 45", STATION, r"      high:\n        limit: 85\n", BLOCK),
        ("write `limt` instead of `limit`", STATION, r"limit: 45", "limt: 45"),
        ("Write `limit` again", STATION, UNDO, UNDO),
    ],
    PLC: [
        ("Had you typed `sump_leval`", SUMP, r"(?<=  IF )sump_level", "sump_leval"),
        ("## 3. Test it", SUMP, UNDO, UNDO),
        ("change `30.0` to `80.0`", SUMP, r"30\.0", "80.0"),
        ("Write 30 again", SUMP, UNDO, UNDO),
    ],
    "learn/1-a-blinking-lamp.md": [
        ("Add two lines at the end of", BLINK, r"\Z", BLOCK),
        ("Remove the two lines", BLINK, UNDO, UNDO),
        ("First replace the lines under `assertions:`", BLINK, r"(?<=assertions:\n).*", BLOCK),
    ],
    "learn/2-start-and-stop.md": [
        ("Above `VAR_OUTPUT` add", ROOM, r"(?=VAR_OUTPUT\n)", BLOCK),
        ("Under `room_signal : BOOL;` add `room_light : BOOL;`", ROOM, r"(?<=room_signal : BOOL;\n)", "  room_light : BOOL;\n"),
        ("above `END_PROGRAM` a light", ROOM, r"(?=END_PROGRAM)", BLOCK),
        ("Replace `room_light := FALSE;` with", ROOM, r"  room_light := FALSE;\n", BLOCK),
        ("Confuse the buttons", ROOM, r"  room_light := [^\n]*\n", BLOCK),
        ("put the right line back", ROOM, UNDO, UNDO),
    ],
    "learn/3-a-pit-and-a-pump.md": [
        ("Add this line at the end", PIT, r"\Z", BLOCK),
        ("Remove the line", PIT, UNDO, UNDO),
    ],
    "learn/4-protection.md": [
        ("replace everything above the first `IF` with", SUMP, r"\A.*?(?=  IF )", BLOCK),
        ("add `sump_fault := FALSE;` above `END_PROGRAM`", SUMP, r"(?=END_PROGRAM)", "  sump_fault := FALSE;\n"),
        ("Replace everything from the first `IF` down", SUMP, r"  IF .*(?=END_PROGRAM)", BLOCK),
        ("Replace `ELSIF reset_pressed.Q THEN` with `ELSE`", SUMP, r"ELSIF reset_pressed\.Q THEN", "ELSE"),
        ("Put the line back", SUMP, UNDO, UNDO),
    ],
    "learn/5-the-pump-station.md": [
        ("under `IF pump_1.fault THEN`, change `TRUE` to `FALSE`", "plc/ps_plc/station.st", r"(?<=IF pump_1\.fault THEN\n    duty_is_pump_2 := )TRUE", "FALSE"),
        ("Write `TRUE` again", "plc/ps_plc/station.st", UNDO, UNDO),
    ],
}
NOT_RUN = [
    (r"sudo apt install", "installs a package on the machine"),
    (r"curl .*install\.sh", "installs a release; CI runs the installer against a local copy of one"),
    (r"(?s).*cargo install", "builds IRON; the program under test is given"),
    (r"git clone", "needs the network; this checkout stands in for the clone"),
]
TEST, LIMIT = "iron test --sim", 60
BLOCKS = re.compile(r"^```(\w+)\n(.*?)^```$", re.S | re.M)
NOTHING_WRONG = "`iron validate` finds nothing wrong"
WHOLE_FILE = re.compile(r"(name|title): |PROGRAM .*END_PROGRAM\n\Z|CONFIGURATION .*END_CONFIGURATION\n\Z", re.S)
FILE_NAME = re.compile(r"(plc|test|config)/\S+\.(st|yaml)")
PASSED = re.compile(r"\d+ passed(, \d+ failed)?\Z")
COMMAND = re.compile(r"(iron|git|mkdir|cd|nano) \S")
LEFT_OUT = {"alarms-and-commands.md": "from section 4 on only a person at a terminal can accept a change (REQ-AGT-040)"}


class Stale(Exception):
    pass


def steps(guide, text, edits, until=None):
    edges = {edge for block in BLOCKS.finditer(text) for edge in (block.start(), block.end() - 3)}
    for mark in re.finditer(r"^.*(```|~~~).*$", text, re.M):
        if mark.start() not in edges:
            raise Stale(f"{guide}:{text.count(chr(10), 0, mark.start()) + 1}: this fence opens no block of the form the script reads: {mark[0]}")
    text, rest = (text[: text.index("\n" + until) + 1], text[text.index("\n" + until) + 1 :]) if until else (text, "")
    found, position = [], 0
    pending = {anchor: change for anchor, *change in edits}
    named = mentioned = None
    exercise = ran = False
    previous = None
    fences = [*BLOCKS.finditer(text), None]
    for fence in fences:
        prose = " ".join(text[position : fence.start() if fence else len(text)].split())
        line = text.count("\n", 0, fence.start()) + 1 if fence else text.count("\n")
        language, body = fence.groups() if fence else (None, None)
        position = fence.end() if fence else position

        def add(kind, *values):
            found.append((kind, line, *values))

        def forget():
            if mentioned and not ran:
                add("not run", mentioned, "only mentioned in a sentence")

        anchors = [(prose.index(a), "edit", a) for a in pending if a in prose]
        spans = [(m.start(), "span", m[1]) for m in re.finditer(r"`([^`]+)`", prose)]
        placed = False
        heading = [(m.start(), "exercise", "") for m in re.finditer("## Exercise", prose)]
        late = [(m.start(), "fails at", f"at {m[1]}s: ") for m in re.finditer(r"fails at (\d+) s\b", prose)]
        for at, kind, value in sorted(anchors + spans + heading + late):
            if kind == "exercise":
                exercise = True
            elif kind == "edit":
                path, old, new = pending.pop(value)
                if new == BLOCK:
                    new, placed = body, True
                add("edit", path, old, new)
            elif kind == "fails at":
                add(kind, value)
            elif prose.startswith(NOTHING_WRONG, at):
                forget()
                add("run", value, False)
                mentioned, ran = value, True
            elif FILE_NAME.fullmatch(value):
                named = value
            elif value.startswith("applied configuration"):
                add("dev says", value)
            elif value.startswith("✅ ") or PASSED.match(value):
                if exercise and PASSED.match(value):
                    add("solve", "after")
                passed = PASSED.match(value) or mentioned == TEST
                if passed and mentioned != TEST:
                    forget()
                add("answer", TEST if passed else mentioned, value)
                ran = True
            elif value.startswith(("mkdir ", "cd ")):
                add("run", value + "\n", False)
            elif COMMAND.match(value):
                forget()
                mentioned, ran = value, False
        if language == "text":
            passed = PASSED.search(body.rstrip())
            if passed and mentioned not in (None, TEST):
                forget()
            add("expect", TEST if passed and (prose or previous != "bash") else mentioned, body)
        else:
            forget()
        mentioned, ran = None, False
        if language == "bash":
            following = fences[fences.index(fence) + 1]
            fails = bool(following and following[1] == "text" and "❌" in following[2])
            reason = next((why for start, why in NOT_RUN[:2] if re.match(start, body)), None)
            if reason:
                add("not run", body, reason)
            elif guide == INDEX:
                add("after each lesson", body)
            elif body.startswith("iron dev"):
                add("dev", body)
            else:
                clone, why = NOT_RUN[2]
                lines = body.splitlines(keepends=True)
                for skipped in (part for part in lines if re.match(clone, part)):
                    add("not run", skipped, why)
                add("run", "".join(part for part in lines if not re.match(clone, part)), fails)
        elif language in ("yaml", "iecst"):
            if not placed:
                if not (named and WHOLE_FILE.match(body)):
                    raise Stale(f"{guide}:{line}: no rule says what to do with this block; see EDITS in scripts/guides-run.py\n{body}")
                add("write", named, body)
            if exercise:
                add("solve", "before")
                add("test fails")
        elif language not in (None, "text"):
            raise Stale(f"{guide}:{line}: no rule for a block of '{language}'")
        previous = language
    if pending and not until:
        raise Stale(f"{guide}: EDITS in scripts/guides-run.py looks for text that is gone: {', '.join(pending)}")
    if guide in LEFT_OUT:
        found += [("not run", 0, body, LEFT_OUT[guide]) for _, body in BLOCKS.findall(rest)]
    return found


def not_run(guide, found):
    return [f"{guide}: {' && '.join(step[2].split(chr(10))).removesuffix(' && ')} ({step[3]})" for step in found if step[0] == "not run"]


def answers(expected, got):
    pattern = "".join(r"(?:.*\n)*?" if line == "..." else re.escape(line) + "\n" for line in expected.rstrip().split("\n"))
    return re.fullmatch(pattern, "".join(line.rstrip() + "\n" for line in got.rstrip().split("\n")))


class Reader:
    def __init__(self, iron, guides, home, solutions):
        self.guides, self.home, self.cwd, self.solutions = guides, home, home, solutions
        self.dev = self.lesson_end = None
        self.undo, self.last = {}, ""
        os.makedirs(os.path.join(home, "bin"))
        os.symlink(os.path.abspath(iron), os.path.join(home, "bin", "iron"))
        kept = {key: value for key, value in os.environ.items() if not key.startswith(("GIT_", "IRON_"))}
        self.env = kept | {
            "HOME": home,
            "XDG_CONFIG_HOME": os.path.join(home, ".config"),
            "GIT_CONFIG_GLOBAL": os.path.join(home, ".gitconfig"),
            "GIT_CONFIG_NOSYSTEM": "1",
            "PATH": os.path.join(home, "bin") + os.pathsep + os.environ["PATH"],
        }

    def shell(self, commands):
        place = os.path.join(self.home, ".cwd")
        script = f"set -e\ntrap 'pwd > {place}' EXIT\n{commands}"
        process = subprocess.Popen(
            ["bash", "-c", script], cwd=self.cwd, env=self.env, text=True, start_new_session=True,
            stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
        )
        try:
            self.last, _ = process.communicate(timeout=LIMIT)
        except BaseException:
            os.killpg(process.pid, signal.SIGKILL)
            process.communicate()
            raise
        with open(place) as kept:
            self.cwd = kept.read().strip()
        return process.returncode

    def change(self, path, old, new):
        path = os.path.join(self.cwd, path)
        if old is UNDO:
            changed = self.undo.pop(path)
        else:
            with open(path) as source:
                self.undo[path] = source.read()
            changed, count = re.subn(old, lambda _: new, self.undo[path], count=2, flags=re.S)
            if count != 1:
                raise Stale(f"'{old}' is in {path} {count} times, not once")
        with open(path, "w") as target:
            target.write(changed)

    def start_dev(self, command):
        self.stop_dev()
        with socket.socket() as free:
            free.bind(("127.0.0.1", 0))
            self.port = free.getsockname()[1]
        self.log = open(os.path.join(self.home, "dev.log"), "w+")
        command = f"exec {command.strip()} --port {self.port}"
        self.dev = subprocess.Popen(["bash", "-c", command], cwd=self.cwd, env=self.env, stdout=self.log, stderr=self.log)
        self.dev_says("stop with Ctrl-C")

    def dev_says(self, words):
        deadline = time.monotonic() + 20
        while time.monotonic() < deadline and self.dev and self.dev.poll() is None:
            with open(self.log.name) as log:
                self.last = log.read().replace(f":{self.port}", ":4000")
            if words in self.last:
                return
            time.sleep(0.05)
        raise Stale(f"`iron dev` did not print '{words}', it printed:\n{self.last}")

    def stop_dev(self):
        if self.dev:
            process = self.dev
            process.send_signal(signal.SIGINT)
            try:
                status = process.wait(20)
            except subprocess.TimeoutExpired:
                process.kill()
                status = process.wait()
            self.dev = None
            self.log.close()
            if status:
                raise Stale(f"`iron dev` ended with status {status} after Ctrl-C")

    def solve(self, guide, when):
        for item in self.solutions[guide].get(when, []):
            if isinstance(item, str):
                self.must(item)
            else:
                self.change(*item)

    def must(self, commands, fails=False):
        status = self.shell(commands)
        if bool(status) != fails:
            raise Stale(f"status {status} from:\n{commands}\ngot:\n{self.last}")

    def do(self, guide, kind, *values):
        if kind == "run":
            self.must(*values)
        elif kind == "write":
            with open(os.path.join(self.cwd, values[0]), "w") as target:
                target.write(values[1])
        elif kind == "edit":
            self.change(*values)
        elif kind == "dev":
            self.start_dev(*values)
        elif kind == "dev says":
            self.dev_says(*values)
        elif kind == "solve":
            self.solve(guide, *values)
        elif kind == "test fails":
            self.must(TEST, fails=True)
            if "scenarios not run" in self.last:
                raise Stale(f"the exercise's test does not run before the solution:\n{self.last}")
        elif kind == "fails at":
            if values[0] not in self.last:
                raise Stale(f"expected a failure {values[0]}got:\n{self.last}")
        elif kind == "after each lesson":
            self.lesson_end = values[0]
        elif kind in ("expect", "answer"):
            command, expected = values
            if command:
                self.shell(command)
            if not (answers(expected, self.last) if kind == "expect" else expected in self.last.splitlines()):
                raise Stale(f"expected:\n{expected.rstrip()}\ngot:\n{self.last.rstrip()}")

    def read(self, guide, found):
        for kind, line, *values in found:
            try:
                self.do(guide, kind, *values)
            except (Stale, OSError, KeyError, subprocess.TimeoutExpired) as problem:
                raise Stale(f"docs/guides/{guide}:{line}: {problem}") from problem
        self.stop_dev()
        if self.lesson_end and guide.startswith("learn/") and guide != INDEX:
            self.must(self.lesson_end + 'test -z "$(git status --porcelain)"')


def read_path(iron, guides, path, edits, solutions, checkout=ROOT):
    def text(name):
        with open(os.path.join(guides, name), encoding="utf-8") as source:
            return source.read()

    parsed = [(guide, steps(guide, text(guide), edits.get(guide, []), until)) for guide, until in path]
    for guide, found in parsed:
        if guide in solutions and not {("test fails",), ("solve", "after")} <= {(kind, *rest) for kind, _, *rest in found}:
            raise Stale(f"{guide}: the exercise has no test that fails before and a sentence with `N passed` after")
    with tempfile.TemporaryDirectory(prefix="iron-guides-") as home:
        reader = Reader(iron, guides, home, solutions)
        if path[0][0] == INDEX:
            os.makedirs(os.path.join(home, "iron-projects"))
            os.symlink(checkout, os.path.join(home, "iron-projects", "iron-concept"))
            reader.must("".join(re.findall(r"^git config --global .*\n", text(FIRST), re.M)))
        try:
            for guide, found in parsed:
                reader.read(guide, found)
        finally:
            if reader.dev:
                reader.dev.kill()
                reader.dev.wait()
    return [line for guide, found in parsed for line in not_run(guide, found)]


def main():
    parser = argparse.ArgumentParser(description="Do what the beginner's guides say, in their order, and compare every printed answer.")
    parser.add_argument("--iron", required=True, help="the iron program to run")
    args = parser.parse_args()
    if not shutil.which(args.iron):
        sys.exit(f"no program at {args.iron}")
    with open(SOLUTIONS, encoding="utf-8") as source:
        solutions = json.load(source)
    skipped = []
    try:
        for path in PATHS:
            skipped += read_path(args.iron, GUIDES, path, EDITS, solutions)
    except Stale as problem:
        sys.exit(f"❌ {problem}")
    for line in skipped:
        print(f"not run: {line}")
    print("✅ the guides do what they say")


if __name__ == "__main__":
    main()

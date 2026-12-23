import codecs
import hashlib
import json
import os
import pty
import re
import select
import shutil
import signal
import subprocess
import tempfile
import time

NOT_PROJECT = shutil.ignore_patterns(".git", ".iron")
SECONDS = 60
QUESTION = re.compile(r"^Type (\d{4}) to write this change, anything else to leave it: ", re.M)
ENDING = re.compile(r"\s+2>(&1|\s*/dev/null)\s*$")
EDITING = ("edit", "generate", "package", "plc")
ESCAPES = {"n": "\n", "t": "\t", "r": "\r", "\\": "\\", "'": "'", '"': '"', "a": "\a", "b": "\b", "e": "\x1b", "f": "\f", "v": "\v"}
QUOTED = re.compile(r"\$'((?:[^'\\]|\\.)*)'|'([^']*)'|\"((?:[^\"\\$`]|\\[\"\\$`])*)\"|\\(.)|([^\s'\"\\$`;&|<>()]+)|(\s+)", re.S)
ESCAPE = re.compile(r"\\(?:x([0-9a-fA-F]{1,2})|u([0-9a-fA-F]{1,4})|U([0-9a-fA-F]{1,8})|(.))", re.S)


def unescaped(text):
    return ESCAPE.sub(
        lambda m: chr(int(m.group(1) or m.group(2) or m.group(3), 16)) if m.group(4) is None else ESCAPES.get(m.group(4), m.group(0)),
        text,
    )


def words(command):
    found, current, position = [], None, 0
    while position < len(command):
        match = QUOTED.match(command, position)
        if not match:
            return None
        position = match.end()
        dollar, single, double, escaped, plain, space = match.groups()
        if space is not None:
            if current is not None:
                found.append(current)
            current = None
            continue
        part = next(
            text
            for text in (
                unescaped(dollar) if dollar is not None else None,
                single,
                re.sub(r'\\(["\\$`])', r"\1", double) if double is not None else None,
                escaped,
                plain,
            )
            if text is not None
        )
        current = (current or "") + part
    return found + ([current] if current is not None else [])


def environment(iron_directory, home):
    return {
        "PATH": f"{iron_directory}:/usr/bin:/bin",
        "HOME": home,
        "LANG": "C.UTF-8",
        "GIT_CONFIG_GLOBAL": os.path.join(home, "gitconfig"),
        "GIT_CONFIG_NOSYSTEM": "1",
    }


class Iron:
    def __init__(self, program, home):
        self.program = program
        self.env = environment(os.path.dirname(program), home)

    def run(self, arguments, cwd, **options):
        return subprocess.run(
            arguments, cwd=cwd, env=self.env, capture_output=True, text=True, timeout=SECONDS, stdin=subprocess.DEVNULL, **options
        )

    def ask(self, directory, *arguments):
        result = self.run([self.program, *arguments, "--json"], directory)
        try:
            return {"status": "no answer", **json.loads(result.stdout)}
        except json.JSONDecodeError:
            return {"status": "no answer", "error": (result.stderr or result.stdout)[-600:]}

    def git(self, directory, *arguments):
        return self.run(["git", "-c", "core.hooksPath=/dev/null", *arguments], directory)


def content_of(path):
    if os.path.islink(path):
        return b"link to " + os.readlink(path).encode()
    with open(path, "rb") as source:
        return source.read()


def files_of(directory):
    found = {}
    for parent, directories, names in os.walk(directory):
        directories[:] = sorted(d for d in directories if d not in (".git", ".iron"))
        for name in sorted(names):
            path = os.path.join(parent, name)
            found[os.path.relpath(path, directory)] = hashlib.sha256(content_of(path)).hexdigest()[:16]
    return found


def copy(source, target):
    shutil.copytree(source, target, ignore=NOT_PROJECT, symlinks=True, dirs_exist_ok=True)


def review(iron, reference, tree):
    with tempfile.TemporaryDirectory() as scratch:
        before, after = os.path.join(scratch, "project"), os.path.join(scratch, "after")
        copy(reference, before)
        iron.git(before, "init", "-q")
        iron.git(before, "add", "-A", "-f")
        iron.git(before, "commit", "-q", "-m", "before")
        os.rename(before, os.path.join(scratch, "before"))
        copy(tree, after)
        os.rename(os.path.join(scratch, "before", ".git"), os.path.join(after, ".git"))
        return iron.ask(after, "review")


def state(iron, tree, at, reference=None, tested=True):
    validated = iron.ask(tree, "validate")
    explained = iron.ask(tree, "explain", "--manifest") if validated["status"] == "ok" else {}
    return {
        "at": at,
        "files": files_of(tree),
        "validate": validated,
        "manifest": explained if explained.get("status") == "ok" else None,
        "test": iron.ask(tree, "test", "--sim") if tested else None,
        "review": review(iron, reference, tree) if reference else None,
    }


def trial(iron, tree, scenarios):
    with tempfile.TemporaryDirectory() as scratch:
        project = os.path.join(scratch, "project")
        copy(tree, project)
        target = os.path.join(project, "test", "sim", "scenarios")
        shutil.rmtree(target, ignore_errors=True)
        shutil.copytree(scenarios, target)
        return iron.ask(project, "test", "--sim")


def write_command(text):
    argv = words(ENDING.sub("", text))
    if not argv or argv[0] != "iron" or len(argv) < 2 or argv[1] not in EDITING:
        return None
    return [word for word in argv if word != "--dry-run"]


def person_accepts(iron, arguments, cwd, seconds=SECONDS):
    process, terminal = pty.fork()
    if process == 0:
        try:
            os.chdir(cwd)
            os.execve(arguments[0], arguments, iron.env)
        finally:
            os._exit(127)
    deadline, screen, answered = time.monotonic() + seconds, "", False
    decoder = codecs.getincrementaldecoder("utf-8")(errors="replace")
    try:
        while (left := deadline - time.monotonic()) > 0:
            if not select.select([terminal], [], [], left)[0]:
                break
            try:
                part = os.read(terminal, 65536)
            except OSError:
                break
            if not part:
                break
            screen += decoder.decode(part)
            asked = QUESTION.search(screen)
            if asked and not answered:
                os.write(terminal, f"{asked.group(1)}\n".encode())
                answered = True
        while time.monotonic() < deadline:
            done, status = os.waitpid(process, os.WNOHANG)
            if done:
                return os.waitstatus_to_exitcode(status), screen
            time.sleep(0.02)
        os.kill(process, signal.SIGKILL)
        os.waitpid(process, 0)
        return 124, f"{screen}\nno end within {seconds} s"
    finally:
        os.close(terminal)


def accept(iron, tree, commands, target):
    copy(tree, target)
    refused = []
    for command in commands:
        argv = write_command(command)
        if argv is None:
            refused.append(f"{command[:200]}: not a command a person can run as it stands")
            continue
        code, said = person_accepts(iron, [iron.program, *argv[1:]], target)
        if code != 0:
            refused.append(f"{command[:200]}: {said[-300:]}")
    return refused

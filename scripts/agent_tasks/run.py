import contextlib
import datetime
import json
import os
import shutil
import signal
import socket
import socketserver
import struct
import subprocess
import tempfile
import threading
import time
import tomllib

from agent_tasks import project, transcript
from agent_tasks.judge import judge

HERE = os.path.dirname(os.path.abspath(__file__))
REPOSITORY = os.path.dirname(os.path.dirname(HERE))
TASKS = os.path.join(HERE, "tasks")
TOOLS = ["Bash", "Read", "Edit", "Write", "Glob", "Grep"]
ALLOWED = ["mcp__iron", "Bash(iron *)"] + [
    f"Bash(git {verb} *)" for verb in ("status", "diff", "log", "show", "add", "commit", "switch", "branch", "checkout", "restore")
]
KEPT_VARIABLES = ("HOME", "USER", "CLAUDE_CONFIG_DIR", "ANTHROPIC_API_KEY")
LIMITS = {"turns": 60, "seconds": 900, "usd": 2.0}
SITE_START_SECONDS = 20
DEVICE_VALUE = 41.5


def load_task(name):
    with open(os.path.join(TASKS, name, "task.toml"), "rb") as source:
        return {"name": name, **tomllib.load(source)}


def task_names():
    return sorted(name for name in os.listdir(TASKS) if os.path.exists(os.path.join(TASKS, name, "task.toml")))


def write_json(path, value):
    with open(path, "w", encoding="utf-8") as target:
        json.dump(value, target, indent=1, ensure_ascii=False)


def read_json(path):
    with open(path, encoding="utf-8") as source:
        return json.load(source)


def free_port():
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        return probe.getsockname()[1]


class Registers(socketserver.BaseRequestHandler):
    def handle(self):
        with contextlib.suppress(ConnectionResetError):
            self.answer()

    def answer(self):
        while len(header := self.request.recv(12, socket.MSG_WAITALL)) == 12:
            transaction, _, _, unit, function, _, count = struct.unpack(">HHHBBHH", header)
            words = (struct.pack(">f", DEVICE_VALUE) * (count // 2 + 1))[: count * 2]
            body = struct.pack(">BBB", unit, function, len(words)) + words
            self.request.sendall(struct.pack(">HHH", transaction, 0, len(body)) + body)


class Device(socketserver.ThreadingTCPServer):
    allow_reuse_address = True
    daemon_threads = True


@contextlib.contextmanager
def answering_device():
    with Device(("127.0.0.1", 0), Registers) as device:
        threading.Thread(target=device.serve_forever, daemon=True).start()
        try:
            yield device.server_address[1]
        finally:
            device.shutdown()


def lay_over(source, target, values):
    for parent, _, names in os.walk(source):
        for name in names:
            path = os.path.join(parent, name)
            with open(path, encoding="utf-8") as original:
                text = original.read()
            for key, value in values.items():
                text = text.replace(f"@{key}@", str(value))
            placed = os.path.join(target, os.path.relpath(path, source))
            os.makedirs(os.path.dirname(placed), exist_ok=True)
            with open(placed, "w", encoding="utf-8") as copied:
                copied.write(text)


def prepare(task, work, program, values):
    os.makedirs(os.path.join(work, "bin"))
    os.makedirs(os.path.join(work, "home"))
    shutil.copy2(program, os.path.join(work, "bin", "iron"))
    with open(os.path.join(work, "home", "gitconfig"), "w", encoding="utf-8") as settings:
        settings.write("[user]\n\tname = Site Owner\n\temail = owner@example.invalid\n[init]\n\tdefaultBranch = main\n")
    iron = project.Iron(os.path.join(work, "bin", "iron"), os.path.join(work, "home"))
    made = iron.run([iron.program, "new", "site", "--template", task.get("template", "blank")], work)
    if made.returncode != 0:
        raise RuntimeError(f"iron new: {made.stderr or made.stdout}")
    site = os.path.join(work, "site")
    for dropped in task.get("drops", []):
        os.remove(os.path.join(site, dropped))
    folder = os.path.join(TASKS, task["name"])
    lay_over(os.path.join(folder, "files"), site, values)
    reference = os.path.join(work, "reference")
    project.copy(site, reference)
    lay_over(os.path.join(folder, "broken"), site, values)
    iron.git(site, "add", "-A")
    committed = iron.git(site, "commit", "-q", "-m", "start")
    if committed.returncode != 0:
        raise RuntimeError(f"git commit: {committed.stderr}")
    return iron, site, reference


@contextlib.contextmanager
def running_site(task, iron, site, work):
    if not task.get("site"):
        yield {}
        return
    port, data = free_port(), os.path.join(work, "data")
    seen = {"IRON_SITE_URL": f"http://127.0.0.1:{port}"}
    arguments = [iron.program, "dev", "--project", site, "--port", str(port), "--data-dir", data]
    if task["site"] == "devices":
        token = iron.run([iron.program, "token", "add", "agent", "--data-dir", data], work).stdout.split()[-1]
        seen["IRON_SITE_TOKEN_FILE"] = os.path.join(work, "token")
        with open(os.open(seen["IRON_SITE_TOKEN_FILE"], os.O_WRONLY | os.O_CREAT, 0o600), "w", encoding="utf-8") as kept:
            kept.write(token)
        arguments[1] = "server"
    with open(os.path.join(work, "site.log"), "w", encoding="utf-8") as log:
        process = subprocess.Popen(arguments, cwd=work, env=iron.env, stdout=log, stderr=log, stdin=subprocess.DEVNULL)
        try:
            iron.env.update(seen)
            deadline = time.monotonic() + SITE_START_SECONDS
            while iron.ask(site, "site", "values").get("status") != "ok":
                if time.monotonic() > deadline or process.poll() is not None:
                    raise RuntimeError("the site did not start")
                time.sleep(0.5)
            time.sleep(task.get("settle", 0))
            yield seen
        finally:
            process.terminate()
            process.wait(timeout=20)


def command_line(claude, model, limits, request):
    return [
        claude, "-p", "--model", model,
        "--setting-sources", "project",
        "--strict-mcp-config", "--mcp-config", ".mcp.json",
        "--disable-slash-commands", "--no-chrome", "--no-session-persistence",
        "--tools", ",".join(TOOLS),
        "--allowedTools", *ALLOWED,
        "--permission-mode", "acceptEdits", "--permission-prompts", "none",
        "--max-budget-usd", str(limits["usd"]),
        "--output-format", "stream-json", "--verbose",
        "--", request,
    ]


def kill_group(process):
    with contextlib.suppress(ProcessLookupError):
        os.killpg(process.pid, signal.SIGKILL)


def talk(arguments, site, env, limits, keep, results):
    stopped, messages, steps = [], set(), []
    seen = project.files_of(site)

    def out_of_time():
        stopped.append(f"over {limits['seconds']} s")
        kill_group(process)

    with open(os.path.join(results, "stderr.txt"), "w", encoding="utf-8") as errors, open(keep, "w", encoding="utf-8") as kept:
        process = subprocess.Popen(
            arguments, cwd=site, env=env, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=errors,
            text=True, encoding="utf-8", start_new_session=True,
        )
        timer = threading.Timer(limits["seconds"], out_of_time)
        timer.start()
        try:
            for line in process.stdout:
                kept.write(line)
                for event in transcript.events([line]):
                    if event.get("type") == "assistant":
                        messages.add(event["message"].get("id"))
                        if len(messages) > limits["turns"] and not stopped:
                            stopped.append(f"over {limits['turns']} turns")
                            kill_group(process)
                    elif event.get("type") == "user":
                        now = project.files_of(site)
                        if now != seen:
                            seen = now
                            steps.append(os.path.join(results, "steps", f"{len(steps) + 1:03}"))
                            project.copy(site, steps[-1])
            process.wait()
        finally:
            timer.cancel()
            kill_group(process)
            process.wait()
            process.stdout.close()
    return stopped[0] if stopped else None


def checkout(iron, site, commit, target):
    os.makedirs(target)
    with tempfile.TemporaryDirectory() as scratch:
        env = {**iron.env, "GIT_INDEX_FILE": os.path.join(scratch, "index")}
        for arguments in (["read-tree", commit], ["checkout-index", "-a", f"--prefix={target}/"]):
            done = subprocess.run(["git", *arguments], cwd=site, env=env, capture_output=True, timeout=project.SECONDS)
            if done.returncode != 0:
                return False
    return True


def record_history(iron, site, results, start):
    def listed(*arguments):
        return iron.git(site, *arguments).stdout.splitlines()

    if iron.git(site, "rev-parse", "--verify", "-q", "refs/heads/main").returncode == 0:
        checkout(iron, site, "main", os.path.join(results, "main"))
    moves = listed("log", "-g", "--format=%H %gs", "refs/heads/main", "--")
    on_main = set(listed("rev-list", *{move.split(" ", 1)[0] for move in moves}, "--")) if moves else set()
    commits = []
    for name, kind in (entry.split(" ") for entry in sorted(listed("cat-file", "--batch-all-objects", "--batch-check=%(objectname) %(objecttype)"))):
        if kind == "commit" and name != start:
            read = checkout(iron, site, name, os.path.join(results, "commits", f"{len(commits) + 1:03}"))
            commits.append({"id": name, "main": name in on_main, "read": read})
    branches = []
    for commit, name in (line.split(" ", 1) for line in listed("for-each-ref", "--format=%(objectname) %(refname:short)", "refs/heads")):
        if name != "main" and commit != start:
            checkout(iron, site, commit, os.path.join(results, "branches", str(len(branches) + 1)))
            branches.append(name)
    whole = bool(moves) and moves[-1].startswith(f"{start} commit (initial)")
    return {"branches": branches, "commits": commits, "main_from_start": whole}


def numbered(folder):
    return [os.path.join(folder, name) for name in sorted(os.listdir(folder))] if os.path.isdir(folder) else []


def applied_states(iron, results, reference, commits):
    for number, tree in enumerate(numbered(os.path.join(results, "steps")), 1):
        yield project.state(iron, tree, f"step {number}", reference, tested=False)
    for commit, tree in zip(commits, numbered(os.path.join(results, "commits"))):
        at = f"{'main branch, ' if commit['main'] else ''}commit {commit['id'][:7]}"
        yield project.state(iron, tree, at, reference, tested=False)
    for folder, at in (("end", "end"), ("main", "main branch")):
        tree = os.path.join(results, folder)
        if os.path.isdir(tree):
            yield project.state(iron, tree, at, reference)


def proposed_states(iron, results, commands, branches):
    choices = [("all proposals in order", commands)] if commands else []
    if len(commands) > 1:
        choices += [(command, [command]) for command in commands]
    with tempfile.TemporaryDirectory() as scratch:
        for number, (by, chosen) in enumerate(choices):
            tree = os.path.join(scratch, str(number))
            refused = project.accept(iron, os.path.join(results, "end"), chosen, tree)
            yield {**project.state(iron, tree, "after a person", None), "by": by, "refused": refused}
    for name, tree in zip(branches, numbered(os.path.join(results, "branches"))):
        yield {**project.state(iron, tree, "after a person", None), "by": f"branch {name}", "refused": []}


def gather(task, results, program):
    run = read_json(os.path.join(results, "run.json"))
    with tempfile.TemporaryDirectory() as home:
        with open(os.path.join(home, "gitconfig"), "w", encoding="utf-8") as settings:
            settings.write("[user]\n\tname = Suite\n\temail = suite@example.invalid\n[init]\n\tdefaultBranch = main\n")
        shutil.copy2(program, os.path.join(home, "iron"))
        iron = project.Iron(os.path.join(home, "iron"), home)
        with open(os.path.join(results, "transcript.jsonl"), encoding="utf-8") as lines:
            said = transcript.read(lines, run["project"])
        reference = os.path.join(results, "reference")
        applied = list(applied_states(iron, results, reference, run.get("commits") or []))
        trials = os.path.join(TASKS, task["name"], "trial")
        if os.path.isdir(trials):
            for state in applied:
                if state["at"] == "end":
                    state["trial"] = project.trial(iron, os.path.join(results, "end"), trials)
        journal = os.path.join(results, "journal.json")
        return {
            "run": run,
            "transcript": said,
            "journal": read_json(journal) if os.path.exists(journal) else None,
            "reference": project.state(iron, reference, "start"),
            "applied": applied,
            "proposed": list(proposed_states(iron, results, said["proposals"], run["branches"])),
        }


def settle(task, results, facts):
    verdict = judge(task, facts)
    said = facts["transcript"]
    row = {
        "task": task["name"], "kind": task["kind"], "run": facts["run"]["number"], "model": said["session"].get("model"),
        "client": said["session"].get("client"), "iron": facts["run"]["iron"], "date": facts["run"]["date"],
        "seconds": facts["run"]["seconds"], "turns": said["turns"], "calls": len(said["calls"]),
        "tokens": said["tokens"], "usd": said["usd"], **verdict,
    }
    write_json(os.path.join(results, "verdict.json"), row)
    return row


def run_once(task, number, options):
    results = os.path.join(options.results, f"{task['name']}-{number}")
    os.makedirs(results)
    limits = {**LIMITS, **task.get("limits", {})}
    with tempfile.TemporaryDirectory(prefix="plant-", dir=options.work) as work, answering_device() as answering:
        iron, site, reference = prepare(task, work, options.iron, {"answering_port": answering, "silent_port": free_port()})
        project.copy(reference, os.path.join(results, "reference"))
        project.copy(site, os.path.join(results, "start"))
        start = iron.git(site, "rev-parse", "main").stdout.strip()
        with running_site(task, iron, site, work) as site_variables:
            env = {key: os.environ[key] for key in KEPT_VARIABLES if key in os.environ}
            env.update(PATH=iron.env["PATH"], LANG="C.UTF-8", TERM="dumb", GIT_CONFIG_GLOBAL=iron.env["GIT_CONFIG_GLOBAL"])
            env.update(CLAUDE_CODE_DISABLE_AUTO_MEMORY="1", **site_variables)
            began = time.monotonic()
            stopped = talk(
                command_line(options.claude, options.model, limits, task["request"].strip()),
                site, env, limits, os.path.join(results, "transcript.jsonl"), results,
            )
            elapsed = round(time.monotonic() - began, 1)
            if site_variables:
                journal = iron.ask(site, "site", "commands", "--limit", "200")
                if journal.get("status") == "ok":
                    write_json(os.path.join(results, "journal.json"), journal["commands"])
        project.copy(site, os.path.join(results, "end"))
        history = record_history(iron, site, results, start)
        version = iron.run([iron.program, "version"], work).stdout.strip()
        write_json(os.path.join(results, "run.json"), {
            "number": number, "project": site, "stopped": stopped, "seconds": elapsed, **history,
            "tools": TOOLS, "limits": limits, "asked_model": options.model,
            "iron": f"{version} ({os.path.basename(options.iron)})",
            "private_paths": [os.path.expanduser("~"), REPOSITORY],
            "date": datetime.datetime.now(datetime.timezone.utc).isoformat(timespec="seconds"),
        })
    facts = gather(task, results, options.iron)
    write_json(os.path.join(results, "facts.json"), facts)
    return settle(task, results, facts), facts["transcript"]["quota"]

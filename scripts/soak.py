#!/usr/bin/env python3
import argparse
import csv
import hashlib
import importlib.machinery
import importlib.util
import json
import os
import platform
import shutil
import socket
import subprocess
import sys
import tempfile
import time
import urllib.request
from dataclasses import dataclass

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
IMAGE_SOURCE = "https://cloud.debian.org/images/cloud/trixie/latest/"
IMAGE_NAME = "debian-13-genericcloud-amd64.qcow2"
GUEST_USER = "soak"
GUEST_HOME = f"/home/{GUEST_USER}"
PROJECT = "/srv/iron/greenhouse"
API = "http://127.0.0.1:4000/api/v1"
HISTORY_TAG = "zone_1.air_temperature"
RULE_DRIVER = "zone_1.air_temperature=sine:22:32:10m"
DROP_IN = "/etc/systemd/system/iron.service.d/soak.conf"
SSH_READY_SECONDS = 300
SUCCESSFUL_ENDS = ("CONFIRMED", "EXECUTED")
CSV_COLUMNS = (
    "elapsed_s", "running", "restarts", "watchdog", "rss_kib", "memory_bytes", "cpu_percent", "fds",
    "data_bytes", "wal_bytes", "alarms_active", "history_values", "history_gaps", "log_errors", "log_warnings",
)


def load_deb_smoke():
    loader = importlib.machinery.SourceFileLoader("deb_smoke", os.path.join(HERE, "deb-smoke.py"))
    module = importlib.util.module_from_spec(importlib.util.spec_from_loader("deb_smoke", loader))
    loader.exec_module(module)
    return module


smoke = load_deb_smoke()


@dataclass(frozen=True)
class Bounds:
    warmup_s: int
    rss_growth_kib: int
    fd_growth: int


@dataclass
class Vm:
    workdir: str
    port: int
    process: subprocess.Popen


def drop_in_text():
    command = f"/usr/bin/iron server --project {smoke.PROJECT_LINK} --sim --set {RULE_DRIVER}"
    return f"[Service]\nExecStart=\nExecStart={command}\n"


def guest_setup(deb):
    os.environ["DEBIAN_FRONTEND"] = "noninteractive"
    smoke.apt_install(deb)
    smoke.run("iron", "new", PROJECT, "--template", "greenhouse")
    os.symlink(PROJECT, smoke.PROJECT_LINK)
    os.makedirs(os.path.dirname(DROP_IN), exist_ok=True)
    with open(DROP_IN, "w", encoding="utf-8") as drop_in:
        drop_in.write(drop_in_text())
    smoke.run("systemctl", "daemon-reload")
    smoke.run("systemctl", "start", "iron.service")
    smoke.wait_until(smoke.running, 60, "iron runs the greenhouse on the simulator")


def api(path):
    with urllib.request.urlopen(f"{API}/{path}", timeout=10) as response:
        return json.load(response)


def proc_status_kib(pid, field):
    with open(f"/proc/{pid}/status", encoding="utf-8") as status:
        line = next(line for line in status if line.startswith(f"{field}:"))
    return int(line.split()[1])


def number_or_none(text):
    return int(text) if text.isdigit() else None


def journal_lines(priority):
    return len(smoke.query("journalctl", "-u", "iron.service", "-p", priority, "--no-pager", "-o", "cat").splitlines())


def data_files():
    return {name: os.path.getsize(os.path.join(smoke.DATA, name)) for name in sorted(os.listdir(smoke.DATA)) if os.path.isfile(os.path.join(smoke.DATA, name))}


def history_kinds(since_ms, now_ms):
    items = api(f"history?tag={HISTORY_TAG}&from={since_ms}&to={now_ms}")["items"]
    return {kind: sum(item["kind"] == kind for item in items) for kind in ("value", "gap", "lapse")}


def process_sample(pid):
    return {"rss_kib": proc_status_kib(pid, "VmRSS"), "fds": len(os.listdir(f"/proc/{pid}/fd"))}


def api_sample(since_ms, now_ms):
    alarms = api("alarms")["alarms"]
    commands = api("commands")["commands"]
    return {
        "alarms_active": sum(bool(alarm["active"]) for alarm in alarms),
        "commands": [[record["id"], record["state"], record["final"]] for record in commands],
        "history": None if since_ms is None else history_kinds(since_ms, now_ms),
    }


def guest_sample(since_ms):
    now_ms = int(time.time() * 1000)
    files = data_files()
    sample = {
        "ts_ms": now_ms,
        "running": smoke.running(),
        "restarts": int(smoke.unit("NRestarts")),
        "watchdog": smoke.journal().count("Watchdog timeout"),
        "memory_bytes": number_or_none(smoke.unit("MemoryCurrent")),
        "cpu_ns": number_or_none(smoke.unit("CPUUsageNSec")),
        "stores": files,
        "data_bytes": sum(files.values()),
        "wal_bytes": sum(size for name, size in files.items() if name.endswith("-wal")),
        "log_errors": journal_lines("err"),
        "log_warnings": journal_lines("warning"),
    }
    try:
        sample.update(process_sample(smoke.unit("MainPID")))
        sample.update(api_sample(since_ms, now_ms))
    except (OSError, ValueError, KeyError, StopIteration) as failure:
        sample["failure"] = repr(failure)
    return sample


def cached_image(cache):
    path = os.path.join(cache, IMAGE_NAME)
    if os.path.exists(path):
        return path
    os.makedirs(cache, exist_ok=True)
    with urllib.request.urlopen(IMAGE_SOURCE + "SHA512SUMS", timeout=30) as response:
        sums = response.read().decode()
    expected = next(line.split()[0] for line in sums.splitlines() if line.endswith(f" {IMAGE_NAME}"))
    partial = path + ".part"
    digest = hashlib.sha512()
    with urllib.request.urlopen(IMAGE_SOURCE + IMAGE_NAME, timeout=30) as response, open(partial, "wb") as target:
        while chunk := response.read(1 << 20):
            digest.update(chunk)
            target.write(chunk)
    if digest.hexdigest() != expected:
        raise SystemExit(f"{IMAGE_NAME}: SHA-512 does not match {IMAGE_SOURCE}SHA512SUMS")
    os.replace(partial, path)
    return path


def file_sha512(path):
    digest = hashlib.sha512()
    with open(path, "rb") as source:
        while chunk := source.read(1 << 20):
            digest.update(chunk)
    return digest.hexdigest()


def free_port():
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        return probe.getsockname()[1]


def write_seed(workdir):
    seed = os.path.join(workdir, "seed")
    os.makedirs(seed)
    with open(os.path.join(workdir, "key.pub"), encoding="utf-8") as public:
        key = public.read().strip()
    with open(os.path.join(seed, "meta-data"), "w", encoding="utf-8") as meta:
        meta.write("instance-id: iron-soak\nlocal-hostname: iron-soak\n")
    with open(os.path.join(seed, "user-data"), "w", encoding="utf-8") as user:
        user.write(f"#cloud-config\nusers:\n  - name: {GUEST_USER}\n    sudo: ALL=(ALL) NOPASSWD:ALL\n    shell: /bin/bash\n    ssh_authorized_keys:\n      - {key}\n")
    iso = os.path.join(workdir, "seed.iso")
    smoke.run("xorriso", "-as", "mkisofs", "-quiet", "-output", iso, "-volid", "cidata", "-joliet", "-rock", seed)
    return iso


def ssh_options(vm):
    return ["-i", os.path.join(vm.workdir, "key"), "-o", "StrictHostKeyChecking=no", "-o", "UserKnownHostsFile=/dev/null", "-o", "LogLevel=ERROR", "-o", "BatchMode=yes", "-o", "ConnectTimeout=5"]


def ssh(vm, command, timeout=600):
    return subprocess.run(["ssh", *ssh_options(vm), "-p", str(vm.port), f"{GUEST_USER}@127.0.0.1", command], capture_output=True, text=True, timeout=timeout)


def copy_to(vm, *paths):
    smoke.run("scp", *ssh_options(vm), "-P", str(vm.port), *paths, f"{GUEST_USER}@127.0.0.1:{GUEST_HOME}/")


def boot(workdir, image, cpus, memory_mib):
    disk = os.path.join(workdir, "disk.qcow2")
    smoke.run("qemu-img", "create", "-q", "-f", "qcow2", "-F", "qcow2", "-b", os.path.abspath(image), disk, "8G")
    smoke.run("ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-f", os.path.join(workdir, "key"))
    seed = write_seed(workdir)
    port = free_port()
    qemu = [
        "qemu-system-x86_64", "-enable-kvm", "-cpu", "host", "-smp", str(cpus), "-m", str(memory_mib),
        "-drive", f"file={disk},if=virtio", "-drive", f"file={seed},if=virtio,media=cdrom",
        "-netdev", f"user,id=net,hostfwd=tcp:127.0.0.1:{port}-:22", "-device", "virtio-net-pci,netdev=net",
        "-display", "none", "-serial", f"file:{os.path.join(workdir, 'serial.log')}",
    ]
    vm = Vm(workdir, port, subprocess.Popen(qemu, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL))
    smoke.wait_until(lambda: vm.process.poll() is None and ssh(vm, "cloud-init status --wait >/dev/null; true", 60).returncode == 0, SSH_READY_SECONDS, "the VM booted and answers on ssh")
    return vm


def shut_down(vm):
    if vm.process.poll() is None:
        subprocess.run(["ssh", *ssh_options(vm), "-p", str(vm.port), f"{GUEST_USER}@127.0.0.1", "sudo systemctl poweroff"], capture_output=True)
    try:
        vm.process.wait(timeout=60)
    except subprocess.TimeoutExpired:
        vm.process.kill()


def take_sample(vm, since_ms):
    since = "" if since_ms is None else f" --since {since_ms}"
    try:
        done = ssh(vm, f"sudo python3 {GUEST_HOME}/soak.py guest-sample{since}", 120)
        if done.returncode == 0:
            return json.loads(done.stdout)
        failure = done.stderr.strip() or f"status {done.returncode}"
    except (subprocess.TimeoutExpired, ValueError) as error:
        failure = repr(error)
    return {"ts_ms": int(time.time() * 1000), "running": False, "unreachable": failure}


def command_outcomes(samples):
    latest = {}
    for sample in samples:
        for command_id, state, final in sample.get("commands", []):
            latest[command_id] = (state, final)
    return latest


def growth(samples, key, warmup_s):
    measured = [s for s in samples if key in s]
    if not measured:
        return None
    start = measured[0]["ts_ms"]
    warm = [s[key] for s in measured if s["ts_ms"] - start >= warmup_s * 1000]
    return None if not warm else max(warm) - warm[0]


def checks(samples, bounds):
    windows = [s["history"] for s in samples if s.get("history") is not None]
    outcomes = command_outcomes(samples)
    ended = {command_id: state for command_id, (state, final) in outcomes.items() if final}
    unsuccessful = sorted(command_id for command_id, state in ended.items() if state not in SUCCESSFUL_ENDS)
    rss = growth(samples, "rss_kib", bounds.warmup_s)
    fds = growth(samples, "fds", bounds.warmup_s)
    sampled = [s for s in samples if "unreachable" not in s and "failure" not in s]
    return [
        ("every sample reached a running service", len(sampled) == len(samples) and all(s["running"] for s in samples), f"{len(sampled)}/{len(samples)} complete"),
        ("no restart and no watchdog timeout", all(s.get("restarts") == 0 and s.get("watchdog") == 0 for s in samples), f"NRestarts max {max(s.get('restarts', -1) for s in samples)}"),
        (f"RSS grew at most {bounds.rss_growth_kib} KiB after warm-up", rss is not None and rss <= bounds.rss_growth_kib, f"growth {rss} KiB"),
        (f"open fds grew at most {bounds.fd_growth} after warm-up", fds is not None and fds <= bounds.fd_growth, f"growth {fds}"),
        ("history is continuous", bool(windows) and all(w["value"] > 0 and w["gap"] == 0 and w["lapse"] == 0 for w in windows), f"{len(windows)} windows, {sum(w['value'] for w in windows)} values"),
        ("rule commands were confirmed and none ended otherwise", "CONFIRMED" in ended.values() and not unsuccessful, f"{len(outcomes)} issued, unsuccessful: {unsuccessful}"),
        ("no error in the process log", bool(sampled) and sampled[-1]["log_errors"] == 0, f"{sampled[-1]['log_errors'] if sampled else '?'} error lines"),
    ]


def cpu_percent(previous, sample):
    if previous is None or previous.get("cpu_ns") is None or sample.get("cpu_ns") is None:
        return None
    return round(100 * (sample["cpu_ns"] - previous["cpu_ns"]) / ((sample["ts_ms"] - previous["ts_ms"]) * 1_000_000), 2)


def rows(samples):
    start = samples[0]["ts_ms"]
    previous = None
    for sample in samples:
        history = sample.get("history") or {}
        row = dict(sample, elapsed_s=(sample["ts_ms"] - start) // 1000, cpu_percent=cpu_percent(previous, sample), history_values=history.get("value"), history_gaps=history.get("gap"))
        yield {column: row.get(column) for column in CSV_COLUMNS}
        if "unreachable" not in sample:
            previous = sample


def environment(vm, args, image):
    def guest(command):
        return ssh(vm, command, 60).stdout.strip()

    with open("/proc/cpuinfo", encoding="utf-8") as cpuinfo:
        cpu = next(line.split(":", 1)[1].strip() for line in cpuinfo if line.startswith("model name"))
    qemu = subprocess.run(["qemu-system-x86_64", "--version"], capture_output=True, text=True).stdout.splitlines()[0]
    return {
        "host": f"{cpu}, Linux {platform.release()}",
        "hypervisor": f"{qemu}, KVM, x86_64",
        "vm": f"{args.cpus} vCPU, {args.memory_mib} MiB",
        "guest": f"{guest('. /etc/os-release; echo $PRETTY_NAME')}, kernel {guest('uname -r')}",
        "image": f"{IMAGE_NAME} sha512 {file_sha512(image)[:16]}",
        "package": guest("dpkg-query -W -f='${Version}' iron"),
        "workload": f"{PROJECT} (iron new --template greenhouse) on the simulator, --set {RULE_DRIVER}",
    }


def report(samples, env, results, bounds):
    table = list(rows(samples))
    with open(os.path.join(results, "samples.csv"), "w", newline="", encoding="utf-8") as target:
        writer = csv.DictWriter(target, fieldnames=CSV_COLUMNS)
        writer.writeheader()
        writer.writerows(table)
    outcome = checks(samples, bounds)
    cpu = [r["cpu_percent"] for r in table if r["cpu_percent"] is not None]
    last = next((s for s in reversed(samples) if "stores" in s), {})
    lines = ["# IRON soak run", "", "A measurement of this environment only, not of any other hardware.", ""]
    lines += [f"- {name}: {value}" for name, value in env.items()]
    lines += [f"- duration: {table[-1]['elapsed_s']} s, {len(samples)} samples", "", "| metric | first | last | max |", "|---|---|---|---|"]
    for column in ("rss_kib", "memory_bytes", "fds", "data_bytes", "wal_bytes", "alarms_active", "log_warnings"):
        values = [r[column] for r in table if r[column] is not None]
        if values:
            lines.append(f"| {column} | {values[0]} | {values[-1]} | {max(values)} |")
    if cpu:
        lines.append(f"| cpu_percent (one core) | {cpu[0]} | {cpu[-1]} | {max(cpu)} |")
    lines += ["", f"Stores at the end: {last.get('stores')}", "", "| check | result | detail |", "|---|---|---|"]
    lines += [f"| {name} | {'pass' if ok else 'FAIL'} | {detail} |" for name, ok, detail in outcome]
    with open(os.path.join(results, "report.md"), "w", encoding="utf-8") as target:
        target.write("\n".join(lines) + "\n")
    return all(ok for _, ok, _ in outcome)


def record(log, samples, sample):
    samples.append(sample)
    log.write(json.dumps(sample) + "\n")
    log.flush()
    print(f"sample {len(samples) - 1}: running={sample['running']} rss_kib={sample.get('rss_kib')} restarts={sample.get('restarts')}", flush=True)


def soak(vm, args, results):
    samples = []
    with open(os.path.join(results, "samples.jsonl"), "a", encoding="utf-8") as log:
        record(log, samples, take_sample(vm, None))
        deadline = time.monotonic() + args.minutes * 60
        while (remaining := deadline - time.monotonic()) > 0:
            time.sleep(min(args.every * 60, remaining))
            record(log, samples, take_sample(vm, samples[-1]["ts_ms"]))
    return samples


def run_soak(args):
    for tool in ("qemu-system-x86_64", "qemu-img", "xorriso", "ssh", "scp", "ssh-keygen"):
        if shutil.which(tool) is None:
            raise SystemExit(f"soak.py needs {tool} on this host")
    if not os.access("/dev/kvm", os.R_OK | os.W_OK):
        raise SystemExit("soak.py needs KVM: /dev/kvm is not usable by this user")
    results = args.results or os.path.join(ROOT, "target", "soak", time.strftime("%Y%m%dT%H%M%SZ", time.gmtime()))
    os.makedirs(results, exist_ok=True)
    os.makedirs(args.cache, exist_ok=True)
    image = args.image or cached_image(args.cache)
    bounds = Bounds(args.warmup_minutes * 60, args.rss_growth_mib * 1024, args.fd_growth)
    with tempfile.TemporaryDirectory(prefix="iron-soak-", dir=args.cache) as workdir:
        vm = boot(workdir, image, args.cpus, args.memory_mib)
        try:
            copy_to(vm, os.path.abspath(args.deb), os.path.join(HERE, "soak.py"), os.path.join(HERE, "deb-smoke.py"))
            setup = ssh(vm, f"sudo python3 {GUEST_HOME}/soak.py guest-setup {GUEST_HOME}/{os.path.basename(args.deb)}")
            print(setup.stdout + setup.stderr, end="", flush=True)
            if setup.returncode != 0:
                raise SystemExit("the guest setup failed")
            env = environment(vm, args, image)
            passed = report(soak(vm, args, results), env, results, bounds)
        finally:
            shut_down(vm)
    print(f"results in {results}: {'passed' if passed else 'FAILED'}", flush=True)
    return 0 if passed else 1


def main():
    parser = argparse.ArgumentParser(prog="scripts/soak.py", description="Soak the iron .deb: the greenhouse on the simulator in a local QEMU/KVM x86_64 Debian VM, sampled over time.")
    commands = parser.add_subparsers(dest="command", required=True)
    run = commands.add_parser("run", help="boot a VM, install the package, sample it, and write the report")
    run.add_argument("deb", help="the amd64 package to soak, built on glibc 2.41 or older, e.g. the deb workflow's artifact")
    run.add_argument("--minutes", type=float, default=30, help="how long to sample (default 30; 4320 is 72 h)")
    run.add_argument("--every", type=float, default=5, help="minutes between samples (default 5)")
    run.add_argument("--warmup-minutes", type=float, default=10, help="growth is measured from the first sample after this (default 10)")
    run.add_argument("--rss-growth-mib", type=int, default=32, help="the bound on RSS growth after warm-up (default 32)")
    run.add_argument("--fd-growth", type=int, default=8, help="the bound on open-fd growth after warm-up (default 8)")
    run.add_argument("--cpus", type=int, default=2, help="vCPUs of the VM (default 2)")
    run.add_argument("--memory-mib", type=int, default=2048, help="memory of the VM (default 2048)")
    run.add_argument("--image", help=f"a local {IMAGE_NAME} (default: downloaded once into --cache and checked against SHA512SUMS)")
    run.add_argument("--cache", default=os.path.expanduser("~/.cache/iron-soak"), help="where the image and the VM's disk live (default ~/.cache/iron-soak)")
    run.add_argument("--results", help="the results directory (default target/soak/<UTC time>)")
    setup = commands.add_parser("guest-setup", help="inside the VM: install the package and start the greenhouse")
    setup.add_argument("deb")
    sample = commands.add_parser("guest-sample", help="inside the VM: print one sample as JSON")
    sample.add_argument("--since", type=int, help="the previous sample's time in ms, for the history window")
    args = parser.parse_args()
    if args.command == "guest-setup":
        guest_setup(args.deb)
        return 0
    if args.command == "guest-sample":
        print(json.dumps(guest_sample(args.since)))
        return 0
    return run_soak(args)


if __name__ == "__main__":
    sys.exit(main())

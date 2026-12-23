#!/usr/bin/env python3
import argparse
import concurrent.futures
import functools
import http.server
import os
import shutil
import subprocess
import sys
import tempfile
import threading
import time
from dataclasses import dataclass

HERE = os.path.dirname(os.path.abspath(__file__))
INSTALLER = os.path.join(os.path.dirname(HERE), "packaging", "install.sh")
CASE_SECONDS = 240
APT_CURL = "apt-get update -qq >/dev/null && apt-get install -y -qq curl ca-certificates >/dev/null 2>&1"
PLAIN_USER = "useradd -m plain"
AS_PLAIN = "su plain -c"
PROJECT = "cd /tmp && iron new demo --template pump_station >/dev/null && cd demo && iron validate && iron test --sim"


@dataclass(frozen=True)
class Case:
    name: str
    image: str
    script: str
    expected: str
    fails: bool = False
    folder: str = "good"


def piped(arguments=""):
    return f"curl -fsSL $IRON_BASE_URL/install.sh | sh -s -- {arguments}"


CASES = (
    Case("debian 12, package", "debian:12", f"{APT_CURL} && {piped()} && {PROJECT} && dpkg -s iron | grep Status && {piped()} && apt-get remove -y iron >/dev/null && ! test -e /usr/bin/iron && echo removed", "removed"),
    Case("ubuntu 24.04, package", "ubuntu:24.04", f"{APT_CURL} && {piped()} && {PROJECT}", "1 passed"),
    Case("debian 12, no administrator", "debian:12", f"{APT_CURL} && {PLAIN_USER} && {AS_PLAIN} '{piped()} && export PATH=$HOME/.local/bin:$PATH && {PROJECT}'".replace("$HOME", "/home/plain"), "1 passed"),
    Case("fedora 42, not Debian", "fedora:42", f"{piped()} && export PATH=/root/.local/bin:$PATH && {PROJECT}", "1 passed"),
    Case("debian 11, too old", "debian:11", "sh /install.sh", "IRON needs Debian 12", fails=True),
    Case("damaged package", "debian:12", f"{APT_CURL} && {piped()}; code=$?; test -e /usr/bin/iron && echo INSTALLED; exit $code", "does not match its checksum", fails=True, folder="damaged"),
    Case("damaged archive", "debian:12", f"{APT_CURL} && {piped('--user')}; code=$?; test -e /root/.local/bin/iron && echo INSTALLED; exit $code", "does not match its checksum", fails=True, folder="damaged"),
    Case("nothing published", "debian:12", f"{APT_CURL} && export IRON_BASE_URL=$IRON_BASE_URL/none && sh /install.sh", "cannot download", fails=True),
)


def damaged_copy(source, target):
    shutil.copytree(source, target)
    for name in os.listdir(target):
        if name.startswith("iron"):
            with open(os.path.join(target, name), "r+b") as file:
                file.seek(1000)
                file.write(b"damaged")


class Quiet(http.server.SimpleHTTPRequestHandler):
    def log_message(self, *_):
        return


def run(case, address):
    begin = time.monotonic()
    command = [
        "docker", "run", "--rm", "--network", "host", "-v", f"{INSTALLER}:/install.sh:ro",
        "-e", f"IRON_BASE_URL={address}/{case.folder}", case.image, "timeout", str(CASE_SECONDS), "sh", "-c", case.script,
    ]
    result = subprocess.run(command, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    passed = (result.returncode != 0) == case.fails and case.expected in result.stdout and "INSTALLED" not in result.stdout
    return case, passed, result.stdout, time.monotonic() - begin


def main():
    parser = argparse.ArgumentParser(
        prog="scripts/install-smoke.py",
        description="Install a release from a local copy of its files in clean containers: every supported way in, and every refusal.",
    )
    parser.add_argument("assets", help="the directory scripts/release-assets.py wrote")
    parser.add_argument("--show", action="store_true", help="print the output of every case, not only of the failed ones")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="iron-install-") as root:
        shutil.copytree(args.assets, os.path.join(root, "good"))
        damaged_copy(args.assets, os.path.join(root, "damaged"))
        server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), functools.partial(Quiet, directory=root))
        threading.Thread(target=server.serve_forever, daemon=True).start()
        address = f"http://127.0.0.1:{server.server_port}"
        with concurrent.futures.ThreadPoolExecutor(max_workers=4) as pool:
            results = list(pool.map(lambda case: run(case, address), CASES))
        server.shutdown()
    for case, passed, output, seconds in results:
        print(f"{'ok  ' if passed else 'FAIL'} {case.name} ({seconds:.0f} s)")
        if args.show or not passed:
            print("\n".join(f"     {line}" for line in output.splitlines()[-25:]))
    return 0 if all(passed for _, passed, _, _ in results) else 1


if __name__ == "__main__":
    sys.exit(main())

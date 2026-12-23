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
WITH_CURL = "RUN apt-get update -qq && apt-get install -y -qq curl wget ca-certificates sudo systemd && useradd -m plain && useradd -m -s /bin/bash keeper && echo 'keeper ALL=(ALL) NOPASSWD: ALL' > /etc/sudoers.d/keeper"
PREPARED = {"debian:12", "ubuntu:24.04"}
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


REPACK = "cd /root && curl -fsSO $IRON_BASE_URL/iron_amd64.deb && dpkg-deb -R iron_amd64.deb p && sed -i 's/^Version: .*/Version: 9.0.0/' p/DEBIAN/control && sed -i \"s/^VERSION=.*/VERSION='9.0.0'/\" p/DEBIAN/preinst"
NEWER_SITE = f"mkdir -p /var/lib/iron && {REPACK} && dpkg-deb -Zgzip -z1 -b p newer.deb >/dev/null && apt-get install -y ./iron_amd64.deb >/dev/null 2>&1 && echo older > /var/lib/iron/history && apt-get install -y ./newer.deb >/dev/null 2>&1 && echo newer > /var/lib/iron/history"
CASES = (
    Case("debian 12, package", "debian:12", f"{piped()} && {PROJECT} && dpkg -s iron | grep Status && {piped()} && apt-get remove -y iron >/dev/null && ! test -e /usr/bin/iron && echo removed", "removed"),
    Case("ubuntu 24.04, package", "ubuntu:24.04", f"{piped()} && {PROJECT}", "1 passed"),
    Case("debian 12, no administrator", "debian:12", f"{AS_PLAIN} '{piped('--user')} && export PATH=$HOME/.local/bin:$PATH && {PROJECT}'".replace("$HOME", "/home/plain"), "1 passed"),
    Case("fedora 42, not Debian", "fedora:42", f"{piped()} && export PATH=/root/.local/bin:$PATH && {PROJECT}", "1 passed"),
    Case("debian 11, too old", "debian:11", "sh /install.sh", "IRON needs Debian 12", fails=True),
    Case("damaged package", "debian:12", f"{piped()}; code=$?; test -e /usr/bin/iron && echo INSTALLED; exit $code", "does not match its checksum", fails=True, folder="damaged"),
    Case("damaged archive", "debian:12", f"{piped('--user')}; code=$?; test -e /root/.local/bin/iron && echo INSTALLED; exit $code", "does not match its checksum", fails=True, folder="damaged"),
    Case("older than the installed one", "debian:12", f"{NEWER_SITE}; {piped()}; code=$?; grep newer /var/lib/iron/history || exit 0; exit $code", "run this again with --downgrade", fails=True),
    Case("older, as asked", "debian:12", f"{NEWER_SITE}; {piped('--downgrade')}; dpkg-query -W iron | grep -vF 9.0.0 && cat /var/lib/iron/history", "older"),
    Case("removed, its data newer", "debian:12", f"{NEWER_SITE}; apt-get remove -y iron >/dev/null 2>&1; {piped()}; code=$?; test -e /usr/bin/iron && echo INSTALLED; exit $code", "was written by version 9.0.0", fails=True),
    Case("no internet, and an older personal copy", "debian:12", f"mkdir -p /root/.local/bin && printf '#!/bin/sh\\n' > /root/.local/bin/iron && chmod +x /root/.local/bin/iron && echo '127.0.0.1 deb.debian.org' >> /etc/hosts && export PATH=/root/.local/bin:/bin:$PATH && {piped()} && /usr/bin/iron version", "Another copy, /root/.local/bin/iron"),
    Case("its own folder first by another name", "debian:12", f"export PATH=/bin:$PATH && ({piped()}) > said && ! grep 'Another copy' said && cat said", "Installed: iron"),
    Case("an administrator with sudo", "debian:12", f"su keeper -c '{piped()}' && dpkg-query -W iron", "Installed: iron"),
    Case("only wget", "debian:12", "rm /usr/bin/curl && sh /install.sh --user && /root/.local/bin/iron version", "Installed: iron"),
    Case("the advice about the short name works", "debian:12", "su keeper -c 'sh /install.sh --user > ~/said; grep \"^  echo\" ~/said | sh; bash -ic \"command -v iron\"' 2>/dev/null", "/home/keeper/.local/bin/iron"),
    Case("disk nearly full", "debian:12", "mkdir /small && mount -t tmpfs -o size=5m none /small 2>/dev/null; df() { echo x; echo a b c 5000; }; export TMPDIR=/tmp; . /install.sh", "needs 100 MB", fails=True),
    Case("two answers to which version", "debian:12", "IRON_VERSION=0.1.0 sh /install.sh", "leave IRON_VERSION out", fails=True),
    Case("package fails halfway", "debian:12", f"{REPACK} && printf '#!/bin/sh\\nexit 1\\n' > p/DEBIAN/postinst && mkdir m && dpkg-deb -Zgzip -z1 -b p m/iron_amd64.deb >/dev/null && cp /install.sh m && (cd m && sha256sum iron_amd64.deb > SHA256SUMS) && export IRON_BASE_URL=file:///root/m && sh /install.sh", "stopped halfway: version 9.0.0", fails=True),
    Case("no right to use sudo", "debian:12", f"{AS_PLAIN} 'sh /install.sh' </dev/null", "may not install system packages", fails=True),
    Case("nothing published", "debian:12", f"export IRON_BASE_URL=$IRON_BASE_URL/none && sh /install.sh", "cannot download", fails=True),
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


def prepare(image):
    name = f"iron-install-smoke-{image.replace(':', '-')}"
    subprocess.run(["docker", "build", "-q", "-t", name, "-"], input=f"FROM {image}\n{WITH_CURL}\n", text=True, check=True, stdout=subprocess.DEVNULL)
    return image, name


def run(case, address, images):
    begin = time.monotonic()
    command = [
        "docker", "run", "--rm", "--network", "host", "-v", f"{INSTALLER}:/install.sh:ro",
        "-e", f"IRON_BASE_URL={address}/{case.folder}", images.get(case.image, case.image), "timeout", str(CASE_SECONDS), "sh", "-c", case.script,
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
            images = dict(pool.map(prepare, sorted(PREPARED)))
            results = list(pool.map(lambda case: run(case, address, images), CASES))
        server.shutdown()
    for case, passed, output, seconds in results:
        print(f"{'ok  ' if passed else 'FAIL'} {case.name} ({seconds:.0f} s)")
        if args.show or not passed:
            print("\n".join(f"     {line}" for line in output.splitlines()[-25:]))
    return 0 if all(passed for _, passed, _, _ in results) else 1


if __name__ == "__main__":
    sys.exit(main())

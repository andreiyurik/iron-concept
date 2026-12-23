#!/usr/bin/env python3
import argparse
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
PACKAGING = os.path.join(ROOT, "packaging", "deb")
UI_NOTICES = os.path.join(ROOT, "ui", "THIRD-PARTY.md")
HOMEPAGE = "https://github.com/andreiyurik/iron-concept"
ARCHITECTURES = ("amd64", "arm64")
FILES = (
    ("iron.service", "usr/lib/systemd/system/iron.service", 0o644),
    ("sysusers.conf", "usr/lib/sysusers.d/iron.conf", 0o644),
)
DIRECTORIES = ("etc/iron",)
COPYRIGHT = "usr/share/doc/iron/copyright"
MAINTAINER_SCRIPTS = ("preinst", "postinst", "prerm", "postrm")
VERSION_PLACEHOLDER = "@VERSION@"
GLIBC_SYMBOL = re.compile(r"\bGLIBC_(\d+(?:\.\d+)+)\b")
DEBIAN_VERSION = re.compile(r"^[0-9][A-Za-z0-9.+~-]*$")


def cargo_version():
    metadata = subprocess.run(["cargo", "metadata", "--no-deps", "--format-version", "1"], cwd=ROOT, check=True, capture_output=True, text=True)
    return next(p["version"] for p in json.loads(metadata.stdout)["packages"] if p["name"] == "iron-cli")


def debian_upstream_version(cargo):
    return cargo.replace("-", "~")


def git_revision():
    count = subprocess.run(["git", "rev-list", "--count", "HEAD"], cwd=ROOT, check=True, capture_output=True, text=True).stdout.strip()
    commit = subprocess.run(["git", "rev-parse", "--short=12", "HEAD"], cwd=ROOT, check=True, capture_output=True, text=True).stdout.strip()
    return f"+{count}.g{commit}"


def glibc_floor(objdump_output):
    found = {tuple(int(part) for part in v.split(".")) for v in GLIBC_SYMBOL.findall(objdump_output)}
    if not found:
        return None
    return ".".join(str(part) for part in max(found))


def depends(glibc):
    libc = f"libc6 (>= {glibc})" if glibc else "libc6"
    return f"{libc}, libgcc-s1, systemd"


def control(version, architecture, glibc, installed_kib):
    return "\n".join(
        [
            "Package: iron",
            f"Version: {version}",
            f"Architecture: {architecture}",
            "Maintainer: IRON contributors",
            f"Installed-Size: {installed_kib}",
            f"Depends: {depends(glibc)}",
            "Recommends: git",
            "Section: misc",
            "Priority: optional",
            f"Homepage: {HOMEPAGE}",
            "Description: IRON supervisory SCADA in one binary",
            " The iron command and its systemd unit: acquisition, history, alarms,",
            " and the dashboard of one site, run as the iron system user with its",
            " stores in /var/lib/iron. The project is read from /etc/iron/project.",
            "",
        ]
    )


def tree_kib(root):
    total = sum(os.path.getsize(os.path.join(d, f)) for d, _, files in os.walk(root) for f in files)
    return (total + 1023) // 1024


def install(source, target, mode):
    os.makedirs(os.path.dirname(target), exist_ok=True)
    shutil.copyfile(source, target)
    os.chmod(target, mode)


def stage(root, binary, version, licences):
    install(binary, os.path.join(root, "usr/bin/iron"), 0o755)
    install(licences, os.path.join(root, COPYRIGHT), 0o644)
    with open(UI_NOTICES, encoding="utf-8") as notices, open(os.path.join(root, COPYRIGHT), "a", encoding="utf-8") as staged:
        staged.write("\n" + notices.read())
    for name, target, mode in FILES:
        install(os.path.join(PACKAGING, name), os.path.join(root, target), mode)
    for directory in DIRECTORIES:
        os.makedirs(os.path.join(root, directory), mode=0o755, exist_ok=True)
    debian = os.path.join(root, "DEBIAN")
    os.makedirs(debian, mode=0o755)
    for name in MAINTAINER_SCRIPTS:
        with open(os.path.join(PACKAGING, name), encoding="utf-8") as script:
            text = script.read().replace(VERSION_PLACEHOLDER, version)
        target = os.path.join(debian, name)
        with open(target, "w", encoding="utf-8") as staged:
            staged.write(text)
        os.chmod(target, 0o755)


def build(binary, architecture, version, out_dir, licences):
    if not DEBIAN_VERSION.match(version):
        raise SystemExit(f"package-deb: '{version}' is not a Debian version (digits first, then letters, digits, . + ~ -)")
    objdump = subprocess.run(["objdump", "-T", binary], check=True, capture_output=True, text=True).stdout
    os.umask(0o022)
    with tempfile.TemporaryDirectory(prefix="iron-deb-") as root:
        os.chmod(root, 0o755)
        stage(root, binary, version, licences)
        with open(os.path.join(root, "DEBIAN", "control"), "w", encoding="utf-8") as staged:
            staged.write(control(version, architecture, glibc_floor(objdump), tree_kib(root)))
        os.makedirs(out_dir, exist_ok=True)
        deb = os.path.join(out_dir, f"iron_{version}_{architecture}.deb")
        subprocess.run(["dpkg-deb", "--root-owner-group", "-Zxz", "--build", root, deb], check=True)
    return deb


def main():
    parser = argparse.ArgumentParser(prog="scripts/package-deb.py", description="Build the iron .deb from a release binary.")
    parser.add_argument("--binary", required=True, help="the release build of iron, e.g. target/release/iron")
    parser.add_argument("--arch", required=True, choices=ARCHITECTURES, help="the Debian architecture the binary was built for")
    parser.add_argument("--licences", required=True, help="the licences of the crates in the binary, written by cargo about generate")
    parser.add_argument("--version", help="the package version (default: the version of iron-cli, a pre-release such as 0.2.0-rc.1 as 0.2.0~rc.1)")
    parser.add_argument(
        "--git-revision",
        action="store_true",
        help="append +COMMITS.gHASH, so that every later commit of main is a later package version",
    )
    parser.add_argument("--out", default="dist", help="the directory the .deb is written to (default: dist)")
    args = parser.parse_args()
    version = (args.version or debian_upstream_version(cargo_version())) + (git_revision() if args.git_revision else "")
    print(build(args.binary, args.arch, version, args.out, args.licences))
    return 0


if __name__ == "__main__":
    sys.exit(main())

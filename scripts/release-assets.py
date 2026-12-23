#!/usr/bin/env python3
import argparse
import hashlib
import os
import shutil
import subprocess
import sys
import tarfile
import tempfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
INSTALLER = os.path.join(ROOT, "packaging", "install.sh")
MACHINES = {"amd64": "x86_64", "arm64": "aarch64"}
ARCHIVED = {"usr/bin/iron": ("iron/iron", 0o755), "usr/share/doc/iron/copyright": ("iron/LICENCES", 0o644)}


def member(name, mode):
    def owned_by_root(info):
        info.name, info.mode = name, mode
        info.uid = info.gid = 0
        info.uname = info.gname = "root"
        return info

    return owned_by_root


def architecture(deb):
    return subprocess.run(["dpkg-deb", "--field", deb, "Architecture"], check=True, capture_output=True, text=True).stdout.strip()


def assets_of(deb, out):
    arch = architecture(deb)
    if arch not in MACHINES:
        raise SystemExit(f"release-assets: {deb} is for '{arch}', not one of {', '.join(MACHINES)}")
    package = os.path.join(out, f"iron_{arch}.deb")
    shutil.copyfile(deb, package)
    archive = os.path.join(out, f"iron-linux-{MACHINES[arch]}.tar.gz")
    with tempfile.TemporaryDirectory(prefix="iron-release-") as unpacked:
        subprocess.run(["dpkg-deb", "--extract", deb, unpacked], check=True)
        with tarfile.open(archive, "w:gz") as tar:
            for source, (name, mode) in ARCHIVED.items():
                tar.add(os.path.join(unpacked, source), filter=member(name, mode))
    return [package, archive]


def tag_problem(tag):
    import tomllib

    with open(os.path.join(ROOT, "Cargo.toml"), "rb") as manifest:
        version = tomllib.load(manifest)["workspace"]["package"]["version"]
    return None if tag == f"v{version}" else f"release-assets: the tag {tag} does not name the workspace's version {version}"


def newest_notes(changelog):
    sections = changelog.split("\n## ")
    return sections[1].partition("\n")[2].strip() + "\n"


def sha256(path):
    with open(path, "rb") as file:
        return hashlib.sha256(file.read()).hexdigest()


def main():
    parser = argparse.ArgumentParser(
        prog="scripts/release-assets.py",
        description="Turn the packages of one version into the files of a release: stable names, archives, the installer, and checksums.",
    )
    parser.add_argument("debs", nargs="*", help="the packages scripts/package-deb.py built, one per architecture")
    parser.add_argument("--out", default="release", help="a directory for the files; it must be empty or missing (default: release)")
    parser.add_argument("--check-tag", metavar="TAG", help="only check that a Git tag names the version of the workspace")
    parser.add_argument("--notes", action="store_true", help="only print the newest section of CHANGELOG.md")
    args = parser.parse_args()
    if args.notes:
        with open(os.path.join(ROOT, "CHANGELOG.md"), encoding="utf-8") as changelog:
            print(newest_notes(changelog.read()), end="")
        return 0
    if args.check_tag:
        raise SystemExit(tag_problem(args.check_tag))
    if not args.debs:
        parser.error("name the packages of the release")
    os.makedirs(args.out, exist_ok=True)
    if os.listdir(args.out):
        raise SystemExit(f"release-assets: {args.out} is not empty")
    files = [path for deb in args.debs for path in assets_of(deb, args.out)]
    installer = os.path.join(args.out, "install.sh")
    shutil.copyfile(INSTALLER, installer)
    with open(os.path.join(args.out, "SHA256SUMS"), "w", encoding="utf-8") as sums:
        for path in sorted(files + [installer]):
            sums.write(f"{sha256(path)}  {os.path.basename(path)}\n")
    print(args.out)
    return 0


if __name__ == "__main__":
    sys.exit(main())

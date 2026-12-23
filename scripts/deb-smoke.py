#!/usr/bin/env python3
import argparse
import glob
import os
import pwd
import shutil
import subprocess
import sys
import tempfile
import time
import urllib.request

DATA = "/var/lib/iron"
BACKUPS = "/var/backups/iron"
SAVED = os.path.join(BACKUPS, "farm.tar")
PROJECT_LINK = "/etc/iron/project"
PROJECT = "/srv/iron/smoke"
HEALTH = "http://127.0.0.1:4000/api/v1/health"
WATCHDOG_LIMIT = 120
UPGRADE_SUFFIX = "+smoke"


def run(*command, check=True):
    print("$", " ".join(command), flush=True)
    done = subprocess.run(command, capture_output=True, text=True)
    print(done.stdout + done.stderr, end="", flush=True)
    if check and done.returncode != 0:
        raise SystemExit(f"failed with status {done.returncode}: {' '.join(command)}")
    return done


def query(*command):
    return subprocess.run(command, capture_output=True, text=True).stdout.strip()


def unit(prop):
    return query("systemctl", "show", "-P", prop, "iron.service")


def installed_version():
    return query("dpkg-query", "-W", "-f=${Version}", "iron")


def version_of(deb):
    return query("dpkg-deb", "-f", deb, "Version")


def journal():
    return query("journalctl", "-u", "iron.service", "--no-pager", "-o", "cat")


def expect(condition, what):
    if not condition:
        raise SystemExit(f"FAILED: {what}")
    print(f"ok: {what}", flush=True)


def wait_until(predicate, seconds, what):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        if predicate():
            print(f"ok: {what}", flush=True)
            return
        time.sleep(1)
    raise SystemExit(f"FAILED within {seconds}s: {what}")


def healthy():
    try:
        with urllib.request.urlopen(HEALTH, timeout=2) as response:
            return response.status == 200
    except OSError:
        return False


def running():
    return unit("ActiveState") == "active" and unit("SubState") == "running" and healthy()


def as_upgrade(deb, version, workdir):
    upgrade_version = version + UPGRADE_SUFFIX
    tree = os.path.join(workdir, "upgrade")
    run("dpkg-deb", "-R", deb, tree)
    replace(os.path.join(tree, "DEBIAN", "control"), f"Version: {version}\n", f"Version: {upgrade_version}\n")
    replace(os.path.join(tree, "DEBIAN", "preinst"), f"VERSION='{version}'", f"VERSION='{upgrade_version}'")
    upgrade = os.path.join(workdir, f"iron_{upgrade_version}.deb")
    run("dpkg-deb", "--root-owner-group", "--build", tree, upgrade)
    run("dpkg", "--compare-versions", upgrade_version, "gt", version)
    return upgrade, upgrade_version


def replace(path, old, new):
    with open(path, encoding="utf-8") as source:
        text = source.read()
    if old not in text:
        raise SystemExit(f"{path} does not contain {old!r}")
    with open(path, "w", encoding="utf-8") as target:
        target.write(text.replace(old, new))


def apt_install(deb, *flags, check=True):
    return run("apt-get", "install", "-qq", "-y", *flags, os.path.abspath(deb), check=check)


def mark(name):
    path = os.path.join(DATA, name)
    with open(path, "w", encoding="utf-8") as marker:
        marker.write(name)
    shutil.chown(path, "iron", "iron")


def install_and_start(deb):
    apt_install(deb)
    run("getent", "passwd", "iron")
    expect(unit("UnitFileState") == "enabled", "the unit is enabled")
    expect(unit("ActiveState") == "inactive", "without a project the unit does not start")
    run("iron", "new", PROJECT)
    os.symlink(PROJECT, PROJECT_LINK)
    run("systemctl", "start", "iron.service")
    wait_until(running, 30, "iron runs and answers on 127.0.0.1:4000")
    expect(unit("User") == "iron", "the service runs as the iron user")
    expect(unit("WatchdogUSec") == "30s", "the watchdog is 30 s")
    status = unit("StatusText")
    expect(status.startswith("site smoke version ") and " config " in status, f"systemctl status shows the config hash: {status}")
    stat = os.stat(DATA)
    expect(oct(stat.st_mode & 0o777) == "0o700", "the data directory is owner-only")
    expect(os.path.exists(os.path.join(DATA, "historian.db")), "the historian is in the data directory")
    expect("site started site=smoke" in journal(), "the process log is in the journal")


def watchdog_restarts_a_hung_process():
    hung = unit("MainPID")
    restarts = int(unit("NRestarts"))
    run("kill", "-STOP", hung)
    wait_until(lambda: "Watchdog timeout" in journal(), WATCHDOG_LIMIT, "systemd's watchdog fires on the hung process")
    wait_until(lambda: running() and unit("MainPID") != hung, 60, "systemd restarted iron")
    expect(int(unit("NRestarts")) == restarts + 1, "exactly one restart")


def a_link_of_the_service_user_is_not_followed_by_root():
    lock, kept = os.path.join(DATA, "site.lock"), os.path.join(DATA, "site.lock.kept")
    os.rename(lock, kept)
    os.symlink("/root/made-through-a-link", lock)
    refused = run("iron", "restore", SAVED, check=False)
    expect(refused.returncode == 2, "a restore refuses a lock that is a link")
    expect(not os.path.exists("/root/made-through-a-link"), "and creates nothing through it")
    os.rename(kept, lock)


def backup_and_restore_the_running_site():
    run("iron", "backup", SAVED)
    expect(running(), "the site runs on through a backup")
    refused = run("iron", "restore", SAVED, check=False)
    expect(refused.returncode == 2 and "sudo systemctl stop iron" in refused.stderr, "a restore under a running site is refused")
    mark("written-after-backup")
    run("systemctl", "stop", "iron.service")
    a_link_of_the_service_user_is_not_followed_by_root()
    restored = run("iron", "restore", SAVED).stdout
    expect("the configuration here is the one the backup was taken under" in restored, "the configuration was compared")
    owner = pwd.getpwnam("iron").pw_uid
    found = {os.stat(os.path.join(where, name)).st_uid for where, _, names in os.walk(DATA) for name in [*names, "."]}
    expect(found == {owner}, "everything restored belongs to iron")
    expect(len(glob.glob(f"{DATA}.before-restore-*/written-after-backup")) == 1, "the replaced data is kept")
    run("systemctl", "start", "iron.service")
    wait_until(running, 30, "the restored iron runs")


def upgrade_copies_the_stores(upgrade, upgrade_version, version):
    mark("written-before-upgrade")
    apt_install(upgrade)
    expect(installed_version() == upgrade_version, f"{upgrade_version} is installed")
    copy = os.path.join(BACKUPS, version)
    expect(os.path.exists(os.path.join(copy, "copied-at")), f"{copy} records when it was copied")
    expect(os.path.exists(os.path.join(copy, "iron", "historian.db")), "the historian was copied")
    expect(os.path.exists(os.path.join(copy, "iron", "written-before-upgrade")), "the copy holds what was there before")
    expect(os.path.exists(SAVED), "an upgrade keeps the backups a person made")
    wait_until(running, 30, "the upgraded iron runs")


def rollback_restores_the_copy(deb, upgrade_version, version):
    mark("written-after-upgrade")
    apt_install(deb, "--allow-downgrades")
    expect(installed_version() == version, f"{version} is installed again")
    expect(os.path.exists(os.path.join(DATA, "written-before-upgrade")), "the copy is restored")
    expect(not os.path.exists(os.path.join(DATA, "written-after-upgrade")), "what the newer version wrote is not used")
    aside = glob.glob(os.path.join(BACKUPS, f"discarded-{upgrade_version}-*", "written-after-upgrade"))
    expect(len(aside) == 1, "what the newer version wrote is kept aside")
    expect(not os.path.exists(os.path.join(BACKUPS, version)), "the restored copy is consumed")
    wait_until(running, 30, "the rolled-back iron runs")


def rollback_without_a_copy_is_refused(deb, upgrade, upgrade_version, version):
    apt_install(upgrade)
    shutil.rmtree(os.path.join(BACKUPS, version))
    refused = apt_install(deb, "--allow-downgrades", check=False)
    expect(refused.returncode != 0, "a rollback with no copy is refused")
    expect(installed_version() == upgrade_version, f"{upgrade_version} stays installed")
    wait_until(running, 30, "and keeps running")


def remove_keeps_the_data():
    run("apt-get", "purge", "-qq", "-y", "iron")
    expect(unit("LoadState") == "not-found", "the unit is gone")
    expect(os.path.exists(os.path.join(DATA, "historian.db")), "purge keeps the stores")


def main():
    parser = argparse.ArgumentParser(prog="scripts/deb-smoke.py", description="Install, upgrade, and roll back the iron .deb on this host (root, systemd).")
    parser.add_argument("deb", help="the package to test, e.g. dist/iron_0.1.0_amd64.deb")
    args = parser.parse_args()
    if os.geteuid() != 0:
        raise SystemExit("deb-smoke.py installs a package: run it as root on a disposable host")
    os.environ["DEBIAN_FRONTEND"] = "noninteractive"
    version = version_of(args.deb)
    with tempfile.TemporaryDirectory(prefix="iron-smoke-") as workdir:
        upgrade, upgrade_version = as_upgrade(args.deb, version, workdir)
        install_and_start(args.deb)
        watchdog_restarts_a_hung_process()
        os.makedirs(BACKUPS, mode=0o700, exist_ok=True)
        backup_and_restore_the_running_site()
        upgrade_copies_the_stores(upgrade, upgrade_version, version)
        rollback_restores_the_copy(args.deb, upgrade_version, version)
        rollback_without_a_copy_is_refused(args.deb, upgrade, upgrade_version, version)
        remove_keeps_the_data()
    print("deb smoke passed", flush=True)
    return 0


if __name__ == "__main__":
    sys.exit(main())

import argparse
import ast
import datetime
import glob
import importlib.machinery
import importlib.util
import json
import os
import re
import subprocess
import tempfile
import textwrap
import tomllib
import unittest

import requirements
import traceability

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
PERMISSIVE = {"Apache-2.0", "MIT", "BSD-2-Clause", "BSD-3-Clause", "ISC", "Unicode-3.0", "Zlib", "0BSD", "CC0-1.0"}
OPC_UA_CLIENT = {f"async-opcua-{part}" for part in ("client", "core", "crypto", "macros", "nodes", "types")}
COPYLEFT = re.compile(r"GPL|MPL|EPL|CDDL|EUPL|OSL|SSPL|CC-BY-SA")


def load(name, path):
    loader = importlib.machinery.SourceFileLoader(name, os.path.join(ROOT, path))
    spec = importlib.util.spec_from_loader(name, loader)
    module = importlib.util.module_from_spec(spec)
    loader.exec_module(module)
    return module


check = load("check_entry_point", "scripts/check")
crate_graph = load("crate_graph", "scripts/crate-graph.py")
duplicates = load("duplicates", "scripts/duplicates.py")
package_deb = load("package_deb", "scripts/package-deb.py")
deb_smoke = load("deb_smoke", "scripts/deb-smoke.py")
soak = load("soak", "scripts/soak.py")
release_assets = load("release_assets", "scripts/release-assets.py")
install_smoke = load("install_smoke", "scripts/install-smoke.py")


def text(path):
    with open(os.path.join(ROOT, path), encoding="utf-8") as source:
        return source.read()


def toml(path):
    with open(os.path.join(ROOT, path), "rb") as source:
        return tomllib.load(source)


def workflow(path):
    code = [re.sub(r"(^|\s)#.*$", "", line) for line in text(path).splitlines()]
    return "\n".join(line for line in code if line.strip())


def flat(source):
    return " ".join(source.split())


def job(source, name):
    match = re.search(rf"^  {re.escape(name)}:\n((?:    .*\n?|\n)*)", source, re.MULTILINE)
    return match.group(1) if match else ""


def ci_steps():
    planned = dict(check.steps(argparse.Namespace(ci=True, fast=False, fuzz=False)))
    return {name: " ".join(command) if command else None for name, command in planned.items()}


def runs_on_every_pull_request_and_push_to_main(test, source):
    trigger = flat(source.split("jobs:")[0])
    test.assertIn("on: push: branches: [main] pull_request:", trigger)


class TestCheckJob(unittest.TestCase):
    def assert_check_job_runs_the_entry_point(self):
        source = workflow(".github/workflows/rust.yml")
        runs_on_every_pull_request_and_push_to_main(self, source)
        self.assertIn("run: scripts/check --ci", job(source, "check"))

    def test_req_ops_011_ci_fails_on_untraced_requirements(self):
        self.assert_check_job_runs_the_entry_point()
        names = list(ci_steps())
        self.assertIn("scripts/traceability.py", ci_steps()["traceability"])
        self.assertEqual(names.index("traceability"), names.index("requirements") + 1)

    def test_req_ops_012_ci_runs_every_vector_a_built_requirement_has(self):
        self.assert_check_job_runs_the_entry_point()
        self.assertEqual(ci_steps()["test"], "cargo test --locked")
        _, sources = traceability.collect_rust(ROOT, requirements.prefixes())
        unread = {
            os.path.basename(path)
            for path in traceability.files(ROOT, traceability.VECTOR_SOURCES)
            if not traceability.reader_tests(sources, os.path.basename(path))
        }
        self.assertEqual(unread, set())

    def test_req_ops_013_ci_runs_fmt_clippy_tests_and_the_crate_graph(self):
        self.assert_check_job_runs_the_entry_point()
        steps = ci_steps()
        self.assertEqual(steps["fmt"], "cargo fmt --check")
        self.assertEqual(steps["clippy"], "cargo clippy --all-targets --locked -- -D warnings")
        self.assertEqual(steps["test"], "cargo test --locked")
        self.assertIn("scripts/crate-graph.py", steps["crate-graph"])


class TestSite(unittest.TestCase):
    def test_req_ops_026_the_site_is_built_from_docs_and_a_dead_link_fails_ci(self):
        site = os.path.join(ROOT, "site")
        written = subprocess.run(["git", "ls-files", "src/content/docs"], cwd=site, capture_output=True, text=True, check=True).stdout.split()
        self.assertEqual(written, ["src/content/docs/index.mdx"])
        with open(os.path.join(ROOT, ".github/workflows/site.yml"), encoding="utf-8") as file:
            workflow = file.read()
        self.assertIn("run: npm run build", workflow)
        self.assertIn("run: node scripts/links.mjs", workflow)
        publish = workflow[workflow.index("\n  publish:"):]
        self.assertIn("needs: site", publish)
        self.assertIn("if: github.ref == 'refs/heads/main' && github.event.repository.has_pages", publish)
        with open(os.path.join(site, "package.json"), encoding="utf-8") as file:
            self.assertEqual(json.load(file)["scripts"]["build"], "npm run pages && astro build")
        with open(os.path.join(site, "astro.config.mjs"), encoding="utf-8") as file:
            menu = file.read()
        guides = os.path.join(ROOT, "docs", "guides")
        for path in glob.glob(os.path.join(guides, "**", "*.md"), recursive=True):
            name = os.path.relpath(path, guides).removesuffix(".md").removesuffix("/README")
            self.assertRegex(menu, rf"'(guides/)?{re.escape(name)}'", f"{name} is missing from the menu of the site")


class TestUnsafe(unittest.TestCase):
    def test_req_ops_014_every_crate_forbids_unsafe(self):
        workspace = toml("Cargo.toml")
        self.assertEqual(workspace["workspace"]["lints"]["rust"]["unsafe_code"], "forbid")
        manifests = []
        for member in workspace["workspace"]["members"]:
            manifests += glob.glob(os.path.join(ROOT, member, "Cargo.toml"))
        self.assertTrue(manifests)
        for manifest in manifests:
            with open(manifest, "rb") as source:
                self.assertEqual(tomllib.load(source).get("lints"), {"workspace": True}, manifest)
        self.assertEqual(toml("fuzz/Cargo.toml")["lints"]["rust"]["unsafe_code"], "forbid")


class TestDependencies(unittest.TestCase):
    def test_req_ops_016_tst_006_lockfiles_are_committed_and_cargo_deny_runs_on_both(self):
        tracked = subprocess.run(
            ["git", "ls-files", "--error-unmatch", "Cargo.lock", "fuzz/Cargo.lock"], cwd=ROOT, capture_output=True
        )
        self.assertEqual(tracked.returncode, 0, tracked.stderr)
        source = workflow(".github/workflows/deny.yml")
        runs_on_every_pull_request_and_push_to_main(self, source)
        runs = re.findall(r"^\s*run: (.*)$", job(source, "deny"), re.MULTILINE)
        self.assertIn("cargo deny --locked check", runs)
        self.assertIn("cargo deny --locked --manifest-path fuzz/Cargo.toml check", runs)

    def test_req_tst_007_the_license_allow_list_is_permissive_only(self):
        licenses = toml("deny.toml")["licenses"]
        self.assertLessEqual(set(licenses["allow"]), PERMISSIVE)
        for exception in licenses.get("exceptions", []):
            if exception["crate"] in OPC_UA_CLIENT:
                self.assertEqual(exception["allow"], ["MPL-2.0"])
                continue
            for license in exception["allow"]:
                self.assertIsNone(COPYLEFT.search(license), exception)

    def test_req_tst_007_the_package_carries_the_licence_and_the_source_of_every_crate(self):
        package = flat(job(workflow(".github/workflows/deb.yml"), "package"))
        self.assertIn("generate --locked --fail -m crates/iron-cli/Cargo.toml -c packaging/about.toml packaging/about.hbs -o target/licences.txt", package)
        self.assertIn("--licences target/licences.txt", package)
        self.assertIn("https://crates.io/crates/{{{crate.name}}}/{{{crate.version}}}", text("packaging/about.hbs"))
        accepted = set(toml("packaging/about.toml")["accepted"])
        licenses = toml("deny.toml")["licenses"]
        shipped = {l for e in licenses["exceptions"] if e["crate"] != "libfuzzer-sys" for l in e["allow"]}
        self.assertEqual(accepted, set(licenses["allow"]) | shipped)

    def test_req_tst_008_advisories_and_yanked_versions_fail(self):
        advisories = toml("deny.toml")["advisories"]
        self.assertEqual(advisories["yanked"], "deny")
        self.assertEqual(advisories["unmaintained"], "all")
        self.assertEqual(advisories["unsound"], "all")
        self.assertEqual([ignored["id"] for ignored in advisories["ignore"]], ["RUSTSEC-2026-0543", "RUSTSEC-2024-0436"])
        for ignored in advisories["ignore"]:
            self.assertTrue(ignored["reason"])
            datetime.date.fromisoformat(ignored["expiry"])

    def test_req_tst_009_crates_come_from_crates_io_or_the_one_named_repository_at_a_release_tag(self):
        sources = toml("deny.toml")["sources"]
        self.assertEqual(sources["unknown-registry"], "deny")
        self.assertEqual(sources["unknown-git"], "deny")
        self.assertEqual(sources["allow-git"], ["https://github.com/ironplc/ironplc"])
        tags = set()
        for manifest in glob.glob(os.path.join(ROOT, "crates/*/Cargo.toml")):
            with open(manifest, "rb") as source:
                parsed = tomllib.load(source)
            for table in ("dependencies", "dev-dependencies", "build-dependencies"):
                for name, spec in parsed.get(table, {}).items():
                    if isinstance(spec, dict) and "git" in spec:
                        self.assertEqual(set(spec), {"git", "tag"}, name)
                        self.assertIn(spec["git"], sources["allow-git"], name)
                        tags.add(spec["tag"])
        self.assertEqual(len(tags), 1, tags)
        self.assertEqual(sources["allow-registry"], ["https://github.com/rust-lang/crates.io-index"])


class TestFuzzing(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.source = workflow(".github/workflows/fuzz.yml")
        cls.fuzz = job(cls.source, "fuzz")

    def test_req_tst_001_every_fuzz_target_is_built_and_fuzzed(self):
        bins = {b["name"]: b["path"] for b in toml("fuzz/Cargo.toml")["bin"]}
        files = {os.path.relpath(f, os.path.join(ROOT, "fuzz")) for f in glob.glob(os.path.join(ROOT, "fuzz/fuzz_targets/*.rs"))}
        self.assertEqual(set(bins.values()), files)
        steps = flat(self.fuzz)
        self.assertIn('fuzz list > "$RUNNER_TEMP/targets"', steps)
        self.assertRegex(steps, r"xargs -P 4 -I '\{\}' bash -c 'one_target \{\}' < \"\$RUNNER_TEMP/targets\"")

    def test_req_tst_002_004_every_target_runs_60_s_under_the_limits_and_keeps_failures(self):
        runs_on_every_pull_request_and_push_to_main(self, self.source)
        steps = flat(self.fuzz)
        self.assertIn("run: python3 scripts/fuzz-seeds.py", steps)
        self.assertRegex(
            steps,
            r"fuzz run [^\n]*\"\$1\" -- -max_total_time=60 -timeout=10 -malloc_limit_mb=512 -rss_limit_mb=2048",
        )
        self.assertIn(
            "if: failure() uses: actions/upload-artifact@v4 with: name: fuzz-artifacts path: fuzz/artifacts",
            steps,
        )

    def fuzz_with(self, behaviour, targets="abcde"):
        script = textwrap.dedent(self.fuzz.split("- name: Fuzz every target for 60 s")[1].split("run: |\n")[1].split("      - name:")[0])
        with tempfile.TemporaryDirectory() as folder:
            cargo = os.path.join(folder, "cargo")
            with open(cargo, "w") as file:
                file.write(f"#!/bin/sh\nif [ $3 = list ]; then printf '%s' '{chr(10).join(targets)}'; exit; fi\necho $6 >> {folder}/ran\n{behaviour}\n")
            os.chmod(cargo, 0o755)
            env = dict(os.environ, PATH=f"{folder}:{os.environ['PATH']}", RUNNER_TEMP=folder, NIGHTLY="nightly")
            done = subprocess.run(["bash", "-c", script], env=env, capture_output=True, text=True)
            ran = os.path.join(folder, "ran")
            open(ran, "a").close()
            with open(ran) as file:
                return done, sorted(file.read().split())

    def test_req_tst_002_one_failing_target_fails_the_job_and_the_others_still_run(self):
        done, ran = self.fuzz_with("echo 'Done 9 runs in 61 second(s)'")
        self.assertEqual((done.returncode, ran), (0, list("abcde")), done.stderr)
        self.assertNotEqual(self.fuzz_with("echo 'Done 9 runs in 61 second(s)'", targets="")[0].returncode, 0)
        done_then_leak = "echo 'Done 9 runs in 61 second(s)'; [ $6 != b ] || exit 77"
        for behaviour in (done_then_leak, "[ $6 != b ] || exit 77; echo 'Done 9 runs in 61 second(s)'", "[ $6 = b ] || echo 'Done 9 runs in 61 second(s)'"):
            done, ran = self.fuzz_with(behaviour)
            self.assertNotEqual(done.returncode, 0)
            self.assertEqual(ran, list("abcde"))
            self.assertIn("::error::b failed", done.stdout)


def package(name, deps=()):
    return {"id": name, "name": name, "manifest_path": f"/nowhere/{name}/Cargo.toml"}, {
        "id": name,
        "deps": [{"pkg": d, "dep_kinds": [{"kind": None}]} for d in deps],
    }


def metadata(graph):
    packages, nodes = zip(*(package(name, deps) for name, deps in graph.items()))
    return {"packages": list(packages), "resolve": {"nodes": list(nodes)}, "workspace_members": list(graph)}


class TestCrateGraph(unittest.TestCase):
    def violations(self, graph, uses=lambda _: []):
        return crate_graph.violations(metadata(graph), uses)[0]

    def test_req_rws_001_004_the_crates_hosting_alarms_never_reach_the_write_path(self):
        errors, read_path, _ = crate_graph.violations(crate_graph.metadata())
        self.assertEqual(errors, [])
        self.assertIn("iron-server", read_path)
        self.assertIn("iron-domain", crate_graph.SHARED)
        self.assertIn("scripts/crate-graph.py", ci_steps()["crate-graph"])
        clean = {"iron-server": ["iron-domain"], "iron-domain": [], "iron-command": []}
        self.assertEqual(self.violations(clean), [])
        through_shared = {"iron-server": ["iron-domain"], "iron-domain": ["iron-command"], "iron-command": []}
        self.assertEqual(len(self.violations(through_shared)), 2)
        named = self.violations(clean, lambda path: ["src/alarm.rs:1"] if "iron-server" in path else [])
        self.assertEqual(len(named), 1)
        self.assertIn("names a command handle", named[0])

    def test_req_rws_001_runtime_crates_never_reach_the_agent_interface(self):
        self.assertIn("iron-core", crate_graph.AGENT_INTERFACE)
        self.assertNotIn("iron-core", crate_graph.SHARED)
        clean = {"iron-cli": ["iron-core", "iron-server"], "iron-core": ["iron-config"], "iron-server": ["iron-config"], "iron-config": []}
        self.assertEqual(self.violations(clean), [])
        runtime = dict(clean, **{"iron-server": ["iron-config", "iron-core"]})
        errors = self.violations(runtime)
        self.assertEqual(len(errors), 1)
        self.assertIn("iron-server depends on the agent interface iron-core", errors[0])
        reaching = dict(clean, **{"iron-core": ["iron-config", "iron-edge"], "iron-edge": []})
        self.assertTrue(any("the agent interface iron-core depends on the WRITE-path crate iron-edge" in e for e in self.violations(reaching)))



def rust(*lines):
    return "\n".join(lines) + "\n"


class TestDuplicates(unittest.TestCase):
    HELPER = [f"let step_{n} = {n};" for n in range(duplicates.WINDOW)]

    def test_req_ops_019_a_new_repeated_window_fails_and_the_baseline_only_shrinks(self):
        self.assertIn("scripts/duplicates.py", ci_steps()["duplicates"])
        current = duplicates.duplicated(duplicates.read_sources(ROOT))
        self.assertEqual(duplicates.evaluate(current, duplicates.load_baseline(ROOT)), [])
        once = [("a.rs", rust(*self.HELPER)), ("b.rs", rust(*self.HELPER[1:]))]
        self.assertEqual(duplicates.duplicated(once), {})
        spaced = rust("{", *self.HELPER[:4], "", "    });", *self.HELPER[4:], "}")
        twice = [("a.rs", rust(*self.HELPER)), ("b.rs", spaced)]
        found = duplicates.duplicated(twice)
        self.assertEqual(len(found), 1)
        errors = duplicates.evaluate(found, set())
        self.assertEqual(len(errors), 1)
        self.assertIn("a.rs:1, b.rs:2", errors[0])
        self.assertEqual(duplicates.evaluate(found, set(found)), [])
        stale = duplicates.evaluate({}, set(found))
        self.assertEqual(len(stale), 1)
        self.assertIn("no longer duplicated", stale[0])

def unit_settings():
    return {line.strip() for line in text("packaging/deb/iron.service").splitlines() if "=" in line}


class TestDebPackage(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.source = workflow(".github/workflows/deb.yml")
        cls.package = flat(job(cls.source, "package"))

    def test_req_dep_022_ci_builds_the_deb_for_amd64_and_arm64_and_installs_the_amd64_one(self):
        runs_on_every_pull_request_and_push_to_main(self, self.source)
        self.assertIn("- arch: amd64 runner: ubuntu-22.04 - arch: arm64 runner: ubuntu-22.04-arm", self.package)
        self.assertIn("run: npm ci && npm run build", self.package)
        self.assertIn("run: cargo build --release --locked -p iron-cli", self.package)
        self.assertIn("scripts/package-deb.py --binary target/release/iron --arch ${{ matrix.arch }}", self.package)
        self.assertIn("if: matrix.arch == 'amd64' run: sudo python3 scripts/deb-smoke.py dist/iron_*_amd64.deb", self.package)
        self.assertIn("name: iron-deb-${{ matrix.arch }} path: dist/*.deb if-no-files-found: error", self.package)

    def test_req_dep_010_011_023_the_smoke_test_installs_restarts_upgrades_rolls_back_and_purges(self):
        main = next(f for f in ast.walk(ast.parse(text("scripts/deb-smoke.py"))) if isinstance(f, ast.FunctionDef) and f.name == "main")
        called = [c.func.id for c in ast.walk(main) if isinstance(c, ast.Call) and isinstance(c.func, ast.Name)]
        steps = [
            "install_and_start",
            "watchdog_restarts_a_hung_process",
            "upgrade_copies_the_stores",
            "rollback_restores_the_copy",
            "rollback_without_a_copy_is_refused",
            "remove_keeps_the_data",
        ]
        self.assertEqual([name for name in called if name in steps], steps)
        for name in steps:
            self.assertTrue(callable(getattr(deb_smoke, name)), name)

    def test_req_dep_023_the_unit_is_supervised_by_the_watchdog_as_the_iron_user(self):
        self.assertLessEqual(
            {
                "Type=notify",
                "NotifyAccess=main",
                "User=iron",
                "Environment=IRON_DATA_DIR=/var/lib/iron",
                "StateDirectory=iron",
                "StateDirectoryMode=0700",
                "ExecStart=/usr/bin/iron server --project /etc/iron/project",
                "ConditionPathIsDirectory=/etc/iron/project/config",
                "StartLimitIntervalSec=0",
                "WatchdogSec=30s",
                "Restart=on-failure",
                "RestartSec=5s",
                "TimeoutStopSec=90s",
            },
            unit_settings(),
        )

    def test_req_dep_023_the_unit_starts_after_the_restored_clock_and_never_waits_for_ntp(self):
        settings = unit_settings()
        self.assertIn("After=network-online.target time-set.target", settings)
        self.assertFalse(any("time-sync.target" in line for line in settings))


DPKG_COMPARE_VERSIONS = """[ "$2" = "$4" ] && exit 1
low=$(printf '%s\\n%s\\n' "$2" "$4" | sort -V | head -n 1)
case "$3" in lt) [ "$low" = "$2" ] ;; gt) [ "$low" = "$4" ] ;; *) exit 2 ;; esac"""
NO_FREE_SPACE = "printf 'Filesystem 1024-blocks Used Available Capacity Mounted on\\nfull 100 100 0 100%% /\\n'"
OPERATOR_DISABLED = '[ "$2" = was-enabled ] && exit 1; exit 0'


class TestMaintainerScripts(unittest.TestCase):
    def setUp(self):
        self.scratch = tempfile.TemporaryDirectory(prefix="iron-maintainer-test-")
        self.root = self.scratch.name
        self.data = os.path.join(self.root, "data")
        self.backups = os.path.join(self.root, "backups")
        self.systemd = os.path.join(self.root, "run-systemd")
        self.stubs = os.path.join(self.root, "bin")
        self.calls = os.path.join(self.root, "calls")
        os.makedirs(self.stubs)
        for name in ("systemctl", "deb-systemd-helper", "deb-systemd-invoke", "systemd-sysusers"):
            self.stub(name)
        self.stub("dpkg", DPKG_COMPARE_VERSIONS)
        self.write(os.path.join(self.data, "historian.db"))
        self.write(os.path.join(self.backups, "0.9", "copied-at"))
        os.makedirs(os.path.join(self.backups, "discarded-1.5-20260101T000000Z"))

    def tearDown(self):
        self.scratch.cleanup()

    def write(self, path, content=""):
        os.makedirs(os.path.dirname(path), exist_ok=True)
        with open(path, "w", encoding="utf-8") as target:
            target.write(content)

    def stub(self, name, body="exit 0"):
        path = os.path.join(self.stubs, name)
        self.write(path, f'#!/bin/sh\necho "{name} $*" >> "$CALLS"\n{body}\n')
        os.chmod(path, 0o755)

    def under_systemd(self):
        os.makedirs(self.systemd, exist_ok=True)

    def run_script(self, name, *args):
        source = text(f"packaging/deb/{name}").replace(package_deb.VERSION_PLACEHOLDER, "2.0")
        for real, scratch in (("/var/lib/iron", self.data), ("/var/backups/iron", self.backups), ("/run/systemd/system", self.systemd)):
            source = source.replace(real, scratch)
        script = os.path.join(self.root, name)
        self.write(script, source)
        environment = {"PATH": f"{self.stubs}:/usr/bin:/bin", "CALLS": self.calls}
        return subprocess.run(["sh", script, *args], env=environment, capture_output=True, text=True)

    def called(self):
        if not os.path.exists(self.calls):
            return []
        with open(self.calls, encoding="utf-8") as calls:
            return calls.read().splitlines()

    def test_req_dep_010_the_new_copy_replaces_older_ones_only_once_it_is_in_place(self):
        done = self.run_script("preinst", "upgrade", "1.0")
        self.assertEqual(done.returncode, 0, done.stderr)
        self.assertEqual(sorted(os.listdir(self.backups)), ["1.0", "discarded-1.5-20260101T000000Z"])
        self.assertTrue(os.path.exists(os.path.join(self.backups, "1.0", "iron", "historian.db")))
        self.assertTrue(os.path.exists(os.path.join(self.backups, "1.0", "copied-at")))

    def test_req_dep_010_when_the_copy_cannot_be_put_in_place_the_older_copy_stays(self):
        self.stub("mv", "exit 1")
        done = self.run_script("preinst", "upgrade", "1.0")
        self.assertNotEqual(done.returncode, 0)
        self.assertTrue(os.path.exists(os.path.join(self.backups, "0.9", "copied-at")))

    def test_req_dep_010_without_room_for_the_copy_the_upgrade_is_refused_before_the_service_stops(self):
        self.under_systemd()
        self.stub("df", NO_FREE_SPACE)
        done = self.run_script("preinst", "upgrade", "1.0")
        self.assertNotEqual(done.returncode, 0)
        self.assertIn("the upgrade to 2.0 is refused and 1.0 stays installed", done.stderr)
        self.assertNotIn("systemctl stop iron.service", self.called())
        self.assertEqual(sorted(os.listdir(self.backups)), ["0.9", "discarded-1.5-20260101T000000Z"])

    def test_req_dep_023_install_enables_the_unit_without_a_running_systemd(self):
        done = self.run_script("postinst", "configure", "")
        self.assertEqual(done.returncode, 0, done.stderr)
        self.assertIn("deb-systemd-helper enable iron.service", self.called())
        self.assertEqual([c for c in self.called() if c.startswith("systemctl")], [])

    def test_req_dep_023_an_upgrade_keeps_a_unit_the_operator_disabled(self):
        self.stub("deb-systemd-helper", OPERATOR_DISABLED)
        self.under_systemd()
        done = self.run_script("postinst", "configure", "1.0")
        self.assertEqual(done.returncode, 0, done.stderr)
        self.assertNotIn("deb-systemd-helper enable iron.service", self.called())
        self.assertNotIn("systemctl enable iron.service", self.called())
        self.assertIn("deb-systemd-invoke restart iron.service", self.called())

    def test_req_dep_023_removal_goes_on_without_systemd_or_when_the_stop_fails(self):
        self.assertEqual(self.run_script("prerm", "remove").returncode, 0)
        self.assertEqual(self.called(), [])
        self.under_systemd()
        self.stub("systemctl", "exit 1")
        done = self.run_script("prerm", "remove")
        self.assertEqual(done.returncode, 0, done.stderr)
        self.assertIn("systemctl stop iron.service", self.called())

    def test_req_dep_023_purge_forgets_the_enablement_and_keeps_the_data(self):
        done = self.run_script("postrm", "purge")
        self.assertEqual(done.returncode, 0, done.stderr)
        self.assertEqual(self.called(), ["deb-systemd-helper purge iron.service"])
        self.assertTrue(os.path.exists(os.path.join(self.data, "historian.db")))


class TestPackageDeb(unittest.TestCase):
    def test_a_cargo_pre_release_sorts_before_its_release(self):
        self.assertEqual(package_deb.debian_upstream_version("0.2.0-rc.1"), "0.2.0~rc.1")
        self.assertEqual(package_deb.debian_upstream_version("0.2.0"), "0.2.0")

    def test_req_dep_025_ci_installs_a_local_release_in_clean_containers_both_ways_and_sees_each_refusal(self):
        self.assertIn("scripts/release-assets.py dist/*.deb --out release && python3 scripts/install-smoke.py release", text(".github/workflows/deb.yml"))
        refused = {case.expected for case in install_smoke.CASES if case.fails}
        self.assertEqual(refused, {"does not match its checksum", "IRON needs Debian 12", "cannot download", "run this again with --downgrade", "stopped halfway: version 9.0.0", "may not install system packages", "needs 100 MB", "was written by version 9.0.0", "leave IRON_VERSION out"})
        self.assertLessEqual({"debian:12", "ubuntu:24.04", "fedora:42"}, {case.image for case in install_smoke.CASES if not case.fails})

    def test_req_dep_026_the_package_carries_the_notice_of_every_browser_package_in_the_binary(self):
        with tempfile.TemporaryDirectory(prefix="iron-deb-test-") as root:
            crates = os.path.join(root, "crates.txt")
            with open(crates, "w", encoding="utf-8") as licences:
                licences.write("licences of the crates")
            tree = os.path.join(root, "tree")
            package_deb.stage(tree, crates, "1.0", crates)
            with open(os.path.join(tree, package_deb.COPYRIGHT), encoding="utf-8") as copyright_file:
                shipped = copyright_file.read()
        for notice in ("licences of the crates", "Siemens AG", "Svelte Contributors", "Leon Sorokin", "Luke Edwards"):
            self.assertIn(notice, shipped)

    def test_req_dep_027_a_tag_makes_a_draft_only_when_it_names_the_workspace_version(self):
        version = toml("Cargo.toml")["workspace"]["package"]["version"]
        self.assertIsNone(release_assets.tag_problem(f"v{version}"))
        self.assertIn(version, release_assets.tag_problem(f"v{version}1"))
        workflow = text(".github/workflows/release.yml")
        self.assertIn("--check-tag", workflow)
        self.assertRegex(workflow, r"gh release create .* --draft ")

    def test_the_glibc_floor_is_the_newest_symbol_version_the_binary_needs(self):
        objdump = "0 DF *UND* 0 (GLIBC_2.2.5) memcpy\n0 DF *UND* 0 (GLIBC_2.34) pthread_create\n0 DF *UND* 0 GLIBC_2.17 x\n"
        self.assertEqual(package_deb.glibc_floor(objdump), "2.34")
        self.assertIsNone(package_deb.glibc_floor("statically linked"))
        self.assertEqual(package_deb.depends("2.34"), "libc6 (>= 2.34), libgcc-s1, systemd")

    def test_the_package_user_may_open_a_serial_port(self):
        with open(os.path.join(package_deb.PACKAGING, "sysusers.conf"), encoding="utf-8") as sysusers:
            self.assertIn("m iron dialout\n", sysusers.readlines())

    def test_staging_lays_out_the_files_and_bakes_the_version_into_preinst(self):
        with tempfile.TemporaryDirectory(prefix="iron-deb-test-") as root:
            binary = os.path.join(root, "iron")
            with open(binary, "wb") as fake:
                fake.write(b"binary")
            tree = os.path.join(root, "tree")
            package_deb.stage(tree, binary, "1.2.3+4.gabc", binary)
            for path in ("usr/bin/iron", "usr/share/doc/iron/copyright", "usr/lib/systemd/system/iron.service", "usr/lib/sysusers.d/iron.conf", "etc/iron"):
                self.assertTrue(os.path.exists(os.path.join(tree, path)), path)
            self.assertEqual(os.stat(os.path.join(tree, "usr/bin/iron")).st_mode & 0o777, 0o755)
            with open(os.path.join(tree, "DEBIAN", "preinst"), encoding="utf-8") as preinst:
                self.assertIn("VERSION='1.2.3+4.gabc'", preinst.read())
            for name in package_deb.MAINTAINER_SCRIPTS:
                self.assertEqual(os.stat(os.path.join(tree, "DEBIAN", name)).st_mode & 0o777, 0o755, name)
        control = package_deb.control("1.2.3", "arm64", "2.35", 9000)
        self.assertIn("Version: 1.2.3\nArchitecture: arm64\n", control)
        self.assertIn("Depends: libc6 (>= 2.35), libgcc-s1, systemd\n", control)


def soak_sample(minute, **changes):
    sample = {
        "ts_ms": minute * 60_000,
        "running": True,
        "restarts": 0,
        "watchdog": 0,
        "rss_kib": 14_000,
        "fds": 27,
        "log_errors": 0,
        "commands": [["cmd-000001", "CONFIRMED", True]],
        "history": None if minute == 0 else {"value": 30, "gap": 0, "lapse": 0},
    }
    sample.update(changes)
    return sample


class TestSoak(unittest.TestCase):
    bounds = soak.Bounds(warmup_s=600, rss_growth_kib=32 * 1024, fd_growth=8)

    def failed(self, *changed):
        samples = [soak_sample(minute) for minute in range(0, 30, 5)]
        for index, sample in changed:
            samples[index] = sample
        return [name.split(" ")[0:3] for name, ok, _ in soak.checks(samples, self.bounds) if not ok]

    def test_req_tst_011_a_steady_run_passes_every_check(self):
        self.assertEqual(self.failed(), [])

    def test_req_tst_011_an_unreachable_sample_or_a_stopped_service_fails(self):
        self.assertEqual(self.failed((3, {"ts_ms": 900_000, "running": False, "unreachable": "timeout"}))[0], ["every", "sample", "reached"])
        self.assertIn(["every", "sample", "reached"], self.failed((3, soak_sample(15, running=False))))

    def test_req_tst_011_a_restart_or_a_watchdog_timeout_fails(self):
        self.assertEqual(self.failed((4, soak_sample(20, restarts=1))), [["no", "restart", "and"]])
        self.assertEqual(self.failed((4, soak_sample(20, watchdog=1))), [["no", "restart", "and"]])

    def test_req_tst_011_growth_counts_only_after_warm_up_and_fails_beyond_the_bound(self):
        self.assertEqual(self.failed((0, soak_sample(0, rss_kib=1_000, fds=3))), [])
        self.assertEqual(self.failed((5, soak_sample(25, rss_kib=14_000 + 32 * 1024 + 1))), [["RSS", "grew", "at"]])
        self.assertEqual(self.failed((5, soak_sample(25, fds=27 + 9))), [["open", "fds", "grew"]])

    def test_req_tst_011_a_history_gap_a_lapse_or_an_empty_window_fails(self):
        self.assertEqual(self.failed((2, soak_sample(10, history={"value": 30, "gap": 1, "lapse": 0}))), [["history", "is", "continuous"]])
        self.assertEqual(self.failed((2, soak_sample(10, history={"value": 0, "gap": 0, "lapse": 0}))), [["history", "is", "continuous"]])
        self.assertEqual(self.failed((2, soak_sample(10, history={"value": 30, "gap": 0, "lapse": 1}))), [["history", "is", "continuous"]])

    def test_req_tst_011_a_rule_command_that_ends_unconfirmed_or_none_at_all_fails(self):
        without_feedback = soak_sample(25, commands=[["cmd-000002", "EXECUTED", True], ["cmd-000001", "CONFIRMED", True]])
        self.assertEqual(self.failed((5, without_feedback)), [])
        none_confirmed = [(index, soak_sample(index * 5, commands=[["cmd-000001", "EXECUTED", True]])) for index in range(6)]
        self.assertEqual(self.failed(*none_confirmed), [["rule", "commands", "were"]])
        failed = soak_sample(25, commands=[["cmd-000002", "FAILED", True], ["cmd-000001", "CONFIRMED", True]])
        self.assertEqual(self.failed((5, failed)), [["rule", "commands", "were"]])
        in_flight = soak_sample(25, commands=[["cmd-000002", "ISSUED", False]])
        self.assertEqual(self.failed((5, in_flight)), [])
        none = [(index, soak_sample(index * 5, commands=[])) for index in range(6)]
        self.assertEqual(self.failed(*none), [["rule", "commands", "were"]])

    def test_req_tst_011_an_error_line_in_the_log_fails(self):
        self.assertEqual(self.failed((5, soak_sample(25, log_errors=1))), [["no", "error", "in"]])

    def test_req_tst_011_the_guest_runs_the_greenhouse_on_the_simulator_with_the_rule_driven(self):
        self.assertIn("--sim --set zone_1.air_temperature=sine:", soak.drop_in_text())
        self.assertTrue(soak.drop_in_text().startswith("[Service]\nExecStart=\nExecStart=/usr/bin/iron server --project /etc/iron/project"))


if __name__ == "__main__":
    unittest.main()

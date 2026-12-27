"""The routine test command owns its service state but not the toolchain or nextest verdict."""

import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest


RUNNER = Path(__file__).resolve().parents[1] / "routine-test.sh"
KEYS = ("HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME", "XDG_STATE_HOME", "XDG_RUNTIME_DIR")
CARGO = """#!/usr/bin/env python3
import json, os, sys, tempfile
from pathlib import Path
keys = %r
print(json.dumps(dict(argv=sys.argv[1:], dirs=[os.environ[k] for k in keys],
    tmp=str(Path(tempfile.gettempdir()).resolve()),
    tmp_private=Path(tempfile.gettempdir()).stat().st_mode & 0o777,
    tmp_has_repo=any((d / ".git").exists() for d in (Path(tempfile.gettempdir()), *Path(tempfile.gettempdir()).parents)),
    private=Path(os.environ['XDG_RUNTIME_DIR']).stat().st_mode & 0o777,
    existing=all(Path(os.environ[k]).is_dir() for k in keys),
    cargo=os.environ['CARGO_HOME'], rustup=os.environ['RUSTUP_HOME'],
    links={n: [os.readlink(p), os.path.realpath(p)] for n in ('.cargo', '.rustup', '.nvm', '.npm', '.gitconfig')
           for p in [os.path.join(os.environ['HOME'], n)] if os.path.islink(p)},
    home_names=sorted(os.listdir(os.environ['HOME'])),
    absent=all(k not in os.environ for k in ('THESEUS_SOCKET', 'THESEUS_CONFIG', 'THESEUS_STATE_DIR',
               'THESEUS_OP_TOKEN_FILE', 'OP_SERVICE_ACCOUNT_TOKEN', 'GIT_CONFIG_GLOBAL',
               'LISTEN_PID', 'LISTEN_FDS', 'LISTEN_FDNAMES', 'NOTIFY_SOCKET', 'WATCHDOG_USEC')),
    syscfg=os.environ['THESEUS_TEST_SYSTEM_CONFIG'], dbus=os.environ['DBUS_SESSION_BUS_ADDRESS'])))
sys.exit(100)
""" % (KEYS,)


class RoutineTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.tmp = Path(tmp.name)
        cargo = self.tmp / "cargo"
        cargo.write_text(CARGO)
        cargo.chmod(0o755)
        self.env = dict(PATH=f"{self.tmp}:{os.defpath}", HOME=str(self.tmp), TMPDIR=str(self.tmp),
                        CARGO_HOME=str(self.tmp / "build cache"))
        for k in (*KEYS[1:], "THESEUS_SOCKET", "THESEUS_CONFIG", "THESEUS_STATE_DIR", "THESEUS_OP_TOKEN_FILE",
                  "OP_SERVICE_ACCOUNT_TOKEN", "THESEUS_TEST_SYSTEM_CONFIG", "DBUS_SESSION_BUS_ADDRESS",
                  "GIT_CONFIG_GLOBAL", "LISTEN_PID", "LISTEN_FDS", "LISTEN_FDNAMES", "NOTIFY_SOCKET", "WATCHDOG_USEC"):
            self.env[k] = "planted-not-a-fixture"

    def run_it(self, *args):
        return subprocess.run([RUNNER, *args], env=self.env, capture_output=True, text=True, timeout=10)

    def test_arguments_and_failure_pass_through_but_service_state_does_not(self):
        args = ("--workspace", "-E", "test(=a) | test(=b)")
        result = self.run_it(*args)
        self.assertEqual(result.returncode, 100, result.stderr)
        seen = json.loads(result.stdout)
        self.assertEqual(seen["argv"], ["nextest", "run", *args])
        self.assertEqual((seen["cargo"], seen["rustup"]), (self.env["CARGO_HOME"], str(self.tmp / ".rustup")))
        self.assertTrue(seen["absent"] and seen["existing"])
        self.assertEqual(seen["private"], 0o700)
        scratch = Path(seen["dirs"][0]).parent
        self.assertEqual(scratch.parent, self.tmp)
        for d in (*seen["dirs"], seen["syscfg"]):
            self.assertTrue(Path(d).is_relative_to(scratch))
        self.assertEqual(seen["dbus"], f"unix:path={seen['dirs'][-1]}/bus")
        self.assertFalse(scratch.exists(), "clean up even when tests fail")

    def test_child_temps_do_not_inherit_the_callers_repo(self):
        # Discovery by walking ancestors finds a repository even if the test's
        # own fixture is empty. Plant its boundary above the caller's temp root.
        (self.tmp / ".git").mkdir()
        parent = self.tmp / "nested"
        parent.mkdir()
        self.env["TMPDIR"] = str(parent)
        result = self.run_it()
        self.assertEqual(result.returncode, 100, result.stderr)
        seen = json.loads(result.stdout)
        self.assertFalse(seen["tmp_has_repo"])
        self.assertEqual(seen["tmp_private"], 0o700)
        self.assertFalse(Path(seen["tmp"]).exists(), "clean the test fixtures on failure")

    def test_the_test_home_reaches_the_build_tools_by_relative_links_and_nothing_else(self):
        # The self-build view binds the operator's toolchain from HOME; an absolute link would not resolve in it.
        tools = {".cargo": self.tmp / "build cache", ".rustup": self.tmp / ".rustup", ".nvm": self.tmp / ".nvm",
                 ".npm": self.tmp / ".npm"}
        for d in tools.values():
            d.mkdir()
        (self.tmp / ".gitconfig").write_text("[user]\n\tname = the developer\n")
        (self.tmp / ".theseus").mkdir()
        result = self.run_it()
        self.assertEqual(result.returncode, 100, result.stderr)
        seen = json.loads(result.stdout)
        self.assertEqual(set(seen["links"]), set(tools))
        for name, (target, resolved) in seen["links"].items():
            self.assertFalse(os.path.isabs(target), name)
            self.assertEqual(resolved, str(tools[name].resolve()), name)
        self.assertNotIn(".gitconfig", seen["home_names"])
        self.assertNotIn(".theseus", seen["home_names"])
        self.assertTrue(all(d.is_dir() for d in tools.values()), "the cleanup removed the links, not the tools")

    def test_a_cargo_home_of_packages_alone_leaves_the_test_home_the_toolchain(self):
        # The build reads its packages from CARGO_HOME; a program under test finds cargo under its HOME.
        installed = self.tmp / ".cargo" / "bin" / "cargo"
        installed.parent.mkdir(parents=True)
        installed.write_text("#!/bin/sh\n")
        installed.chmod(0o755)
        (self.tmp / "build cache" / "vendor").mkdir(parents=True)
        result = self.run_it()
        self.assertEqual(result.returncode, 100, result.stderr)
        seen = json.loads(result.stdout)
        self.assertEqual(seen["links"][".cargo"][1], str((self.tmp / ".cargo").resolve()))
        self.assertEqual(seen["cargo"], self.env["CARGO_HOME"])

    def test_no_arguments_runs_the_workspace_without_a_filter(self):
        result = self.run_it()
        self.assertEqual(result.returncode, 100, result.stderr)
        self.assertEqual(json.loads(result.stdout)["argv"], ["nextest", "run", "--workspace"])

    def test_an_explicit_real_service_check_is_refused_not_silently_skipped(self):
        self.env["THESEUS_REAL_SYSTEMD_PROOF"] = "1"
        result = self.run_it()
        self.assertEqual(result.returncode, 2)
        self.assertIn("disposable host", result.stderr)
        self.assertFalse(result.stdout, "cargo was never called")


if __name__ == "__main__":
    unittest.main()

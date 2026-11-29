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
import json, os, sys
from pathlib import Path
keys = %r
print(json.dumps(dict(argv=sys.argv[1:], dirs=[os.environ[k] for k in keys],
    private=Path(os.environ['XDG_RUNTIME_DIR']).stat().st_mode & 0o777,
    existing=all(Path(os.environ[k]).is_dir() for k in keys),
    cargo=os.environ['CARGO_HOME'], rustup=os.environ['RUSTUP_HOME'],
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

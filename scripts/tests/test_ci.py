"""scripts/ci: what the public checks say of a change's own tests once its fix is taken out (planted.py, by its exits), and of a manifest
that asks for a package the lock does not name (issue 180). Each case is a small repository of its own, whose HEAD is a merge as
GitHub makes one: main first, the change second."""

import os
import shutil
import subprocess
import sys
import tempfile
import unittest

CI = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "ci")
FIX = {"sail.py": "def sail():\n    return 2\n\n\ndef rope():\n    return 'new'\n"}
HEAD = "import unittest\nimport sail\n\n\nclass T(unittest.TestCase):\n"
FAILS = HEAD + "    def test_it(self):\n        self.assertEqual(sail.sail(), 2)\n"


class Case(unittest.TestCase):
    def fresh(self):
        self.dir = tempfile.mkdtemp()
        self.addCleanup(shutil.rmtree, self.dir)

    def put(self, files):
        for path, text in files.items():
            at = os.path.join(self.dir, path)
            os.makedirs(os.path.dirname(at), exist_ok=True)
            with open(at, "w", encoding="utf-8") as f:
                f.write(text)

    def run_in(self, *args, **more):
        env = {**os.environ, "GIT_CONFIG_GLOBAL": "/dev/null", "GIT_CONFIG_NOSYSTEM": "1", "PYTHONDONTWRITEBYTECODE": "1", **more}
        return subprocess.run(args, cwd=self.dir, env=env, capture_output=True, text=True)

    def git(self, *args):
        r = self.run_in("git", "-c", "user.name=a", "-c", "user.email=a@b", "-c", "commit.gpgsign=false", *args)
        self.assertEqual(r.returncode, 0, r.stderr)

    def planted(self, files):
        self.fresh()
        self.git("init", "-q", "-b", "main")
        self.put({"sail.py": "def sail():\n    return 1\n", "cockpit/sail.ts": "export const sail = 1\n"})
        self.git("add", "-A")
        self.git("commit", "-q", "-m", "main")
        self.git("checkout", "-q", "-b", "change")
        self.put(files)
        self.git("add", "-A")
        self.git("commit", "-q", "-m", "change")
        self.git("checkout", "-q", "main")
        self.git("merge", "-q", "--no-ff", "-m", "merge", "change")
        r = self.run_in(sys.executable, "-I", os.path.join(CI, "planted.py"))
        return r.returncode, r.stdout + r.stderr


class Planted(Case):
    def test_only_a_test_that_ran_and_failed_shows_the_fix(self):
        passes = FAILS.replace("sail.sail(), 2", "len('ab'), 2")
        names = HEAD.replace("import sail\n", "from sail import rope\n") + "    def test_it(self):\n        self.assertEqual(rope(), 'new')\n"
        needs = HEAD + "    def setUp(self):\n        sail.rope()\n\n    def test_it(self):\n        self.assertTrue(sail.sail())\n"
        cases = HEAD + ("    def test_it(self):\n        for n in (0, 1):\n            with self.subTest(n=n):\n"
                        "                self.assertEqual(sail.sail() * n, 2 * n)\n")
        broken = FAILS.replace("sail.sail(), 2", "sail.sail(), 3")
        for what, want, files in (
            ("it fails without the fix", 0, {**FIX, "test_sail.py": FAILS}),
            ("it passes without the fix", 1, {**FIX, "test_sail.py": passes}),
            ("it fails with the fix", 1, {**FIX, "test_sail.py": broken}),
            ("without the fix it does not start", 2, {**FIX, "test_sail.py": names}),
            ("it never starts", 1, {**FIX, "test_sail.py": "import nowhere\n"}),
            ("without the fix it cannot be set up", 2, {**FIX, "test_sail.py": needs}),
            ("with the fix it cannot be set up", 1, {**FIX, "test_sail.py": needs.replace("rope", "nothing")}),
            ("it is skipped", 3, {**FIX, "test_sail.py": FAILS.replace("    def", "    @unittest.skip('no')\n    def")}),
            ("one case of it fails without the fix", 0, {**FIX, "test_sail.py": cases}),
            ("a file with no test in it", 3, {**FIX, "test_sail.py": "nothing = 1\n"}),
            ("a test, and a file with none", 0, {**FIX, "test_sail.py": FAILS, "tests/__init__.py": ""}),
            ("no test", 3, FIX),
            ("tests alone", 3, {"test_sail.py": passes}),
            ("tests alone, and they fail", 1, {"test_sail.py": broken}),
            ("tests and a document", 1, {"test_sail.py": passes, "notes.md": "x\n"}),
        ):
            with self.subTest(what=what):
                code, out = self.planted(files)
                self.assertEqual(code, want, out)

    @unittest.skipUnless(shutil.which("node"), "no node")
    def test_a_test_of_the_page_is_run_by_itself(self):
        test = ("import test from 'node:test'\nimport assert from 'node:assert'\nimport { sail } from '../sail.ts'\n"
                "test('it sails', () => { assert.equal(sail, 2) })\n")
        fix = {"cockpit/sail.ts": "export const sail = 2\nexport const rope = 1\n"}
        hook = test.replace("test('it", "test.before(() => assert.equal(sail, 2))\ntest('it").replace("(sail, 2) })", "(1, 1) })")
        for want, text in ((0, test), (1, test.replace("(sail, 2)", "(sail > 0, true)")), (2, test.replace("{ sail }", "{ sail, rope }")),
                           (3, "export const helper = 1\n"), (3, test.replace("sails',", "sails', { skip: true },")), (2, hook)):
            with self.subTest(want=want, text=text):
                code, out = self.planted({**fix, "cockpit/test/sail.test.ts": text})
                self.assertEqual(code, want, out)


@unittest.skipUnless(shutil.which("cargo"), "no cargo")
class Locked(Case):
    def test_a_package_that_the_lock_does_not_name_stops_the_build(self):
        self.fresh()
        for name in ("a", "b"):
            self.put({f"{name}/Cargo.toml": f'[package]\nname = "{name}"\nversion = "0.1.0"\nedition = "2021"\n', f"{name}/src/lib.rs": ""})
        self.put({"Cargo.toml": '[workspace]\nmembers = ["a"]\nexclude = ["b"]\nresolver = "2"\n'})
        os.makedirs(os.path.join(self.dir, "scripts/ci"))
        shutil.copy(os.path.join(CI, "ci.sh"), os.path.join(self.dir, "scripts/ci/ci.sh"))
        lock = self.run_in("cargo", "generate-lockfile", "--offline")
        self.assertEqual(lock.returncode, 0, lock.stderr)
        locked = lambda: self.run_in("bash", "scripts/ci/ci.sh", "locked", CARGO_NET_OFFLINE="true").returncode
        self.assertEqual(locked(), 0)
        with open(os.path.join(self.dir, "a/Cargo.toml"), "a", encoding="utf-8") as f:
            f.write('[dependencies]\nb = { path = "../b" }\n')
        self.assertNotEqual(locked(), 0)


if __name__ == "__main__":
    unittest.main()

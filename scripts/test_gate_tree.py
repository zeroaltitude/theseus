"""The gate judges the tree it built, or says it could not (theseus-4vsrz).

A gate compiles one tree and then tests whatever tree is there when the tests run. On 2026-11-07 a builder detached
the join's worktree and restored it inside a join gate's window, and the gate reported four red tests that passed 15
of 15 on the identical tree: a false result that looked exactly like a real one. So the gate takes the tree's
identity before its first compile and checks it again before the lock, when it takes the lock, before the suite, and
at the end; a gate that fails is checked too, since a failure on a moved tree is not a verdict. A tree that moved
ABORTS the gate with its own exit status (75) and its own message, never a test failure.

These run the REAL scripts/gate.sh in a throwaway repository whose cargo, node and npm are stand-ins (the gate puts
$HOME/.cargo/bin first on PATH, so a HOME of the test's own is where they go). The stand-in cargo is where the tree
moves: after the test build (the compile phases are done), or inside the suite.

The gate also builds with CARGO_INCREMENTAL=0 from its first cargo (a lane is built once and gated once: 47 GB of a
68 GB target was `debug/incremental`), and the stand-in cargo records what each call saw.

It refuses to start below a disk floor (exit status 73): on 2026-11-07 `/` was 631 GB of 639 GB used and a 40-minute
build began on 2.1 GB free. A stand-in df answers for the filesystem here, so no test depends on the host's own disk;
one test lets the real df answer.
"""

import os
import re
import shutil
import subprocess
import tempfile
import time
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO = HERE.parent
MOVED = 75
FLOOR = 73
GIB = 1048576  # a GB of free space, in the KiB df reports

# A stand-in for cargo: every subcommand passes and prints nothing unless a phase reads its output. It writes one line
# per call to $STUB_LOG ("<what> inc=<CARGO_INCREMENTAL as it saw it>"), and moves the tree where $STUB_MOVE_AT says
# ("build": the test build, the last compile; "suite": the suite), the way $STUB_MOVE says (an edit, or a checkout
# away and back, which leaves the same commit and the same files and a longer reflog).
CARGO = r"""#!/usr/bin/env bash
case " $* " in
  *" --no-run "*) what=build ;;
  *tests_registry*) what=registry ;;
  # Named by the package it filters on, not by " -E " alone: since 2026-11-12 the SUITE can carry an -E too (a
  # self build's withheld set), and a rule that read any -E as the protocol phase would have mislabelled it.
  *"package(theseus-protocol)"*) what=protocol ;;
  *" nextest "*) what=suite ;;
  *) what=$1 ;;
esac
if [ -n "${STUB_HOME_LOG:-}" ]; then
  printf '%s %s\n' "$what" "$HOME" >>"$STUB_HOME_LOG"
fi
echo "$what inc=${CARGO_INCREMENTAL-unset}" >>"$STUB_LOG"
# The argv, in a log of its OWN: several tests compare $STUB_LOG's lines exactly, and widening them there would
# have rewritten a dozen unrelated assertions to buy one. A test that wants the filter reads this file instead.
echo "$what $*" >>"${STUB_ARGV_LOG:-/dev/null}"
move() {
  [ "${STUB_MOVE_AT:-}" = "$1" ] || return 0
  case "$STUB_MOVE" in
    edit) echo "an edit made while the gate ran" >>notes.txt ;;
    smoke-run) mkdir -p bench/smoke/runs/2026-01-01-abcd1234 && echo report >bench/smoke/runs/2026-01-01-abcd1234/report.md ;;
    lock) echo "# rewritten by the first cargo" >>Cargo.lock ;;
    away-and-back) git checkout -q --detach && git checkout -q main ;;
  esac
}
[ "$what" != deny ] || echo "$*" >>"${STUB_DENY_LOG:-/dev/null}"
case "$what" in
  fmt)
    # On request fmt reds, as it does in a throwaway repository with no workspace.
    if [ "${STUB_FMT_FAIL:-}" = 1 ]; then echo "error: a stub fmt failure" >&2; exit 1; fi
    ;;
  clippy)
    [ -z "${STUB_CLIPPY_FAIL:-}" ] || { echo "error: a stub lint" >&2; exit 1; }
    ;;
  deny)
    # On request only advisories fail: the bare `check` reds, and `check bans licenses sources` passes.
    if [ "${STUB_DENY:-}" = advisories ] && [ "${*: -1}" = check ]; then echo "error[vulnerability]: a stub advisory" >&2; exit 1; fi
    ;;
  build)
    for b in theseusd theseus-sim theseus-index; do
      echo "{\"reason\":\"compiler-artifact\",\"executable\":\"$PWD/target/debug/$b\"}"
    done
    move build
    ;;
  registry) echo "     Summary [   0.010s] 3 tests run: 3 passed, 0 skipped" ;;
  protocol)
    [ "${STUB_PROTOCOL:-}" != regenerate ] || echo "// regenerated" >>cockpit/src/protocol.gen/types.ts
    echo "     Summary [   0.010s] 1 test run: 1 passed, 0 skipped"
    ;;
  suite)
    move suite
    if [ "${STUB_SUITE_RC:-0}" != 0 ]; then
      echo "        FAIL [   0.100s] stub::a_test_that_fails_on_the_moved_tree"
      exit "$STUB_SUITE_RC"
    fi
    # A test name the stand-in prints as having RUN, whatever the filter said: the way to prove the gate catches
    # a withheld test that ran anyway, which is the exact state three real self builds were in.
    [ -z "${STUB_SUITE_RAN:-}" ] || echo "        PASS [   0.010s] (1/9) $STUB_SUITE_RAN"
    if [ -n "${STUB_APPLIED:-}" ]; then
      echo "────────────"
      echo "     Starting 9 tests across 1 binaries ($STUB_APPLIED tests skipped, including $STUB_APPLIED tests via profile.default.default-filter)"
    fi
    echo "     Summary [   1.000s] 9 tests run: 9 passed, 0 skipped"
    ;;
esac
exit 0
"""

NODE = "#!/bin/sh\necho v1.2.3\n"
NPM = """#!/bin/sh
what=${*: -1}
[ "$what" != "${STUB_NPM_FAIL:-}" ] || { echo "a stub npm failure"; exit 1; }
[ -z "${STUB_NPM_SLEEP:-}" ] || { sleep 2; touch "$STUB_NPM_SLEEP"; }
[ "$what" != test ] || echo 'ℹ tests 1'
exit 0
""".replace("#!/bin/sh", "#!/bin/bash")
PASSES = "#!/bin/sh\nexit 0\n"
# The same, for a phase the gate invokes through `python3` rather than as a program of its own.
PASSES_PY = "import sys\n\nsys.exit(0)\n"

# A stand-in for `df -Pk -- PATH`: the POSIX report for a filesystem with $STUB_DF_AVAIL_KB available (any text, to
# be unreadable), the real df's when $STUB_DF_REAL is set, a failure when $STUB_DF_FAIL is. Like the real one it fails
# on a path that is not there, and it logs the path it was asked about, one line per call, to $STUB_DF_LOG.
DF = r"""#!/usr/bin/env bash
path=${*: -1}
echo "$path" >>"$STUB_DF_LOG"
if [ -n "${STUB_DF_REAL:-}" ]; then
  real=$(PATH=$(getconf PATH) command -v df)
  exec "$real" "$@"
fi
[ -z "${STUB_DF_FAIL:-}" ] || { echo "df: stub failure" >&2; exit 1; }
[ -e "$path" ] || { echo "df: $path: No such file or directory" >&2; exit 1; }
echo "Filesystem     1024-blocks      Used Available Capacity Mounted on"
echo "stub           1000000000 100000000 $STUB_DF_AVAIL_KB      10% /stub"
"""

# The lane's nextest config: what the ARM runner edits (its sed puts a default-filter after test-threads), with a
# commented default-filter as the real file has in its prose, which is no filter.
NEXTEST = """[profile.default]
test-threads = 8
# default-filter = "not (test(=a_comment_is_no_filter))"
slow-timeout = { period = "60s", terminate-after = 2 }
"""
FILTER = (
    'default-filter = "not (test(=the_owner_starts_asks_answers_joins_pauses_ends_and_finds_two_tasks)'
    ' | test(=rendering_costs_little_per_hundred_lines))"'
)

# These fixtures test the gate's wiring, not a daemon: like the cargo and
# bench-script stand-ins, the new phase needs its three test modules present.
REAL_DAEMON_TEST = "import unittest\nclass RealDaemon(unittest.TestCase):\n    def test_runs(self): pass\n"
REAL_KIT_TEST = "import unittest\nclass RealKit(unittest.TestCase):\n    def test_runs(self): pass\n"

COMMITTED = {
    ".config/nextest.toml": NEXTEST,
    ".gitignore": "target\ncockpit/node_modules\ncrates/theseusd/cockpit/dist\n",
    "notes.txt": "the file a mover edits\n",
    "Cargo.lock": "# a lock\n",
    "cockpit/package.json": "{}\n",
    "cockpit/src/protocol.gen/types.ts": "// generated\n",
    "crates/theseus-core/src/sandbox/self_build.rs": 'pub const NODE_PIN: &str = "1.2.3";\n',
    "scripts/shape.sh": PASSES,
    # A stand-in, like shape.sh's and for the same reason: the `context ceiling` phase is a HARD one, so a
    # real run here would need this throwaway tree to carry context_files.rs and project_context.rs just to
    # declare a ceiling, and would redden the gate for the tree's own shape rather than for the gate's
    # wiring. The script's own logic is covered by scripts/tests/test_context_ceiling.py (24 cases), which
    # is where a ceiling bug should surface. Unlike line-pressure.py below, this phase CAN fail a gate, so
    # the "real script, interesting exit 2" argument does not transfer.
    "scripts/context-ceiling.py": PASSES_PY,
    # The same for the `status page` phase, also HARD: a real run would need a status page, a workspace version and
    # release tags in this tree. Its logic is covered by scripts/tests/test_status_page.py.
    "scripts/status-page.py": PASSES_PY,
    # The same for the `stats` phase, also HARD: this tree has no STATS.md. The real script is run by the test of its
    # phase below; its logic is covered by scripts/tests/test_stats.py.
    "scripts/stats.py": PASSES_PY,
    "scripts/build.sh": PASSES,
    "scripts/features.sh": "#!/bin/bash\nexec cargo tree\n",
    "scripts/recall-tests.sh": PASSES,
    "scripts/size-step.sh": PASSES,
    "scripts/prompt-step.sh": PASSES,
    "scripts/tests/test_view_kit.py": REAL_DAEMON_TEST,
    "scripts/tests/test_view_proof.py": REAL_DAEMON_TEST,
    "scripts/tests/test_view_real.py": REAL_KIT_TEST,
}
# The real scripts the gate runs here. line-pressure.py is real rather than a stand-in because the whole point of
# its phase is that it cannot fail a gate, and the interesting case is the one this repository IS: a tree with
# almost no Rust in it, where the script finds no function and exits 2. A stand-in that passes would prove nothing.
REAL = ("gate.sh", "routine-test.sh", "keel-guard.py", "line-pressure.py")


def run(cmd, cwd, env=None, timeout=300):
    return subprocess.run(cmd, cwd=cwd, env=env, capture_output=True, text=True, timeout=timeout)


class GateTree(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        tmp = Path(self.tmp.name)
        self.home = tmp / "home"
        self.root = tmp / "tree"
        self.log = tmp / "cargo.log"
        self.argv_log = tmp / "cargo-argv.log"
        self.df_log = tmp / "df.log"
        self.git_env = {**os.environ, "HOME": str(self.home), "GIT_CONFIG_GLOBAL": "/dev/null",
                        "GIT_AUTHOR_NAME": "t", "GIT_AUTHOR_EMAIL": "",
                        "GIT_COMMITTER_NAME": "t", "GIT_COMMITTER_EMAIL": ""}
        bin_dir = self.home / ".cargo" / "bin"
        bin_dir.mkdir(parents=True)
        (self.home / ".cache").mkdir()
        for name, text in (("cargo", CARGO), ("node", NODE), ("npm", NPM), ("df", DF)):
            self.put(bin_dir / name, text)
        self.root.mkdir()
        files = dict(COMMITTED)
        for name in REAL:
            files[f"scripts/{name}"] = (HERE / name).read_text()
        for name, text in files.items():
            self.put(self.root / name, text)
        for sh in ("gate.sh", "keel-guard.py", "shape.sh", "features.sh", "build.sh", "recall-tests.sh", "size-step.sh",
                   "prompt-step.sh"):
            (self.root / "scripts" / sh).chmod(0o755)
        self.git("init", "-q", "-b", "main")
        self.git("add", "-A")
        self.git("commit", "-q", "-m", "the tree")
        # What the compile phases and the benches need to find, none of it committed.
        (self.root / "cockpit" / "node_modules").mkdir()
        dist = self.root / "crates" / "theseusd" / "cockpit" / "dist"
        dist.mkdir(parents=True)
        (dist / "index.html").write_text("<html></html>\n")
        for b in ("theseusd", "theseus-sim", "theseus-index"):
            self.put(self.root / "target" / "debug" / b, PASSES, 0o755)

    def put(self, path, text, mode=0o755):
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text)
        path.chmod(mode)

    def git(self, *args):
        p = run(["git", *args], self.root, self.git_env)
        self.assertEqual(p.returncode, 0, p.stderr)
        return p.stdout

    def gate(self, **env):
        """The real gate.sh, with the stand-ins; (exit status, its output, the stand-in cargo's log lines)."""
        # What a door, or a caller judging a moved base, leaves in the environment is the tree it judges and not this one's.
        # THE VIEW'S TWO NAMES BELONG HERE TOO, and this cost a fleet run to find (2026-11-12): these tests run as
        # the gate's own `gate tests` phase, so inside a SELF BUILD the launcher's THESEUS_VIEW_WITHHELD is in the
        # environment of every gate they start. Left in, it filtered the fixture's suite and failed the test that
        # asserts an ordinary lane gate passes no -E -- so a self build that touched gate.sh would red on its own
        # gate tests, for a variable the fixture never set. A test about what a gate does with a variable must be
        # the only thing that sets it.
        outer = ("CARGO_TARGET_DIR", "CARGO_INCREMENTAL", "THESEUS_GATE_ROOT", "THESEUS_GATE_DOOR", "THESEUS_KEEL_BASE",
                 "THESEUS_GATE_MIN_FREE_GB", "THESEUS_VIEW_WITHHELD", "THESEUS_VIEW_GRANTS", "NEXTEST_TEST_THREADS")
        base = {k: v for k, v in self.git_env.items() if k not in outer}
        # The stand-in df has 500 GB free unless a test says otherwise, so the floor is no part of a test about the tree.
        e = {**base, "THESEUS_GATE_NO_BENCH": "1", "THESEUS_GATE_NO_SCRUB": "1", "STUB_LOG": str(self.log),
             "STUB_ARGV_LOG": str(self.argv_log),
             "STUB_DF_LOG": str(self.df_log), "STUB_DF_AVAIL_KB": str(500 * GIB), "STUB_MOVE": "edit", **env}
        self.log.unlink(missing_ok=True)  # the calls of this run, whatever an earlier run of the same test made
        self.argv_log.unlink(missing_ok=True)
        p = run(["bash", "scripts/gate.sh"], self.root, e)
        calls = self.log.read_text().splitlines() if self.log.exists() else []
        return p.returncode, p.stdout + p.stderr, calls

    def test_each_phase_that_executes_nextest_uses_the_routine_home(self):
        homes = self.home / "cargo-homes"
        rc, out, _ = self.gate(STUB_HOME_LOG=str(homes))
        self.assertEqual(rc, 0, out)
        entries = dict(line.split(" ", 1) for line in homes.read_text().splitlines())
        self.assertEqual(entries["build"], str(self.home), "compilation is outside the wrapper")
        for phase in ("registry", "protocol", "suite"):
            self.assertNotEqual(entries[phase], str(self.home), phase)
            self.assertFalse(Path(entries[phase]).exists(), "the test home was cleaned up")

    def test_judging_gate_keeps_its_test_command(self):
        # The developer wrapper in the candidate must not decide the judging gate's verdict.
        self.put(self.root / "scripts" / "routine-test.sh", PASSES)
        self.git("commit", "-qam", "a developer wrapper that does not run cargo")
        rc, out, calls = self.gate(STUB_SUITE_RC="100")
        self.assertNotEqual(rc, 0, out)
        self.assertIn("suite inc=", "\n".join(calls))
        self.assertIn("FAILED in suite", out)

    # ---- the tree moves

    def test_a_tree_that_moved_after_the_test_build_aborts_the_gate_before_its_suite(self):
        rc, out, calls = self.gate(STUB_MOVE_AT="build")
        self.assertEqual(rc, MOVED, out)
        self.assertIn("gate: ABORTED", out)
        self.assertIn("NOT a test failure", out)
        self.assertNotIn("gate: FAILED", out, "an aborted gate is not a failed one")
        self.assertIn("built:", out)
        self.assertIn("found:", out)
        self.assertIn("notes.txt", out, "it names the path whose state changed")
        self.assertNotIn("suite inc=", "\n".join(calls), "no test ran on the other tree")
        self.assertNotIn("registry inc=", "\n".join(calls), "the reader rule is a test too")

    def test_a_tree_detached_and_restored_still_aborts_the_gate(self):
        # The incident itself: the same commit and the same files at the end, but for the window in between.
        rc, out, calls = self.gate(STUB_MOVE_AT="build", STUB_MOVE="away-and-back")
        self.assertEqual(rc, MOVED, out)
        self.assertIn("reflog", out, "the reflog is what saw the detach and the restore")
        self.assertNotIn("suite inc=", "\n".join(calls))

    def test_a_gate_that_failed_on_a_tree_that_moved_is_not_a_failure(self):
        # The move comes inside the suite, which then reds: the failure is the one the incident looked like.
        rc, out, calls = self.gate(STUB_MOVE_AT="suite", STUB_SUITE_RC="100")
        self.assertEqual(rc, MOVED, out)
        self.assertIn("gate: ABORTED", out)
        self.assertIn("a_test_that_fails_on_the_moved_tree", out, "the red is still in the log, for whoever reads it")
        self.assertNotIn("gate: FAILED", out)

    def test_a_tree_that_moved_inside_the_suite_does_not_pass_the_gate(self):
        rc, out, _ = self.gate(STUB_MOVE_AT="suite")
        self.assertEqual(rc, MOVED, out)
        self.assertNotIn("gate: ok", out)

    def test_a_phase_that_exits_75_on_an_unmoved_tree_is_a_failure_and_not_an_abort(self):
        # 75 is also EX_TEMPFAIL: only a move the gate recorded (or re-found) is its abort.
        rc, out, _ = self.gate(STUB_SUITE_RC="75")
        self.assertEqual(rc, 1, out)
        self.assertIn("gate: FAILED in suite", out)
        self.assertIn("a_test_that_fails_on_the_moved_tree", out)
        self.assertIn("on a tree that had not moved", out)
        self.assertNotIn("ABORTED", out)
        self.assertNotIn("THE TREE MOVED", out)

    def test_a_smoke_run_written_beside_the_gate_is_not_a_move(self):
        # scripts/release-smoke.sh writes bench/smoke/runs/<run>/report.md, tracked and not ignored.
        rc, out, calls = self.gate(STUB_MOVE_AT="suite", STUB_MOVE="smoke-run")
        self.assertEqual(rc, 0, out)
        self.assertIn("gate: ok", out)
        self.assertTrue((self.root / "bench/smoke/runs/2026-01-01-abcd1234/report.md").exists(), "the move did happen")
        self.assertTrue(any(c.startswith("suite ") for c in calls), calls)

    def test_a_move_that_is_only_a_rewritten_cargo_lock_says_to_commit_it(self):
        rc, out, _ = self.gate(STUB_MOVE_AT="build", STUB_MOVE="lock")
        self.assertEqual(rc, MOVED, out)
        self.assertIn("gate: ABORTED", out)
        self.assertIn("Cargo.lock", out)
        self.assertIn("the first cargo rewrote a stale Cargo.lock: commit the regenerated Cargo.lock, then rerun", out)
        self.assertNotIn("do not check out, reset or edit a tree", out)

    def test_a_move_of_another_file_keeps_the_old_advice(self):
        rc, out, _ = self.gate(STUB_MOVE_AT="build", STUB_MOVE="edit")
        self.assertEqual(rc, MOVED, out)
        self.assertIn("do not check out, reset or edit a tree while a gate runs in it; rerun the gate", out)
        self.assertNotIn("rewrote a stale Cargo.lock", out)

    # ---- the door's environment

    def test_the_doors_environment_does_not_reach_a_gate_these_tests_run(self):
        # Main's gate judges a branch that changes gate.sh or this file with THESEUS_GATE_ROOT (the tree it judges) and
        # THESEUS_GATE_DOOR=judge in its environment, the door's word to the copy it starts, and its `gate tests` phase
        # runs these: a gate here that took them went to the tree the door judges and ran there, and 7 of the 8 tests of
        # main's own failed on the ARM host that way (2026-11-08, theseus-4vsrz). Seeded here the way a door passes them.
        elsewhere = Path(self.tmp.name) / "elsewhere"
        elsewhere.mkdir()
        self.git_env.update({"THESEUS_GATE_ROOT": str(elsewhere), "THESEUS_GATE_DOOR": "judge", "THESEUS_KEEL_BASE": "no-such-rev"})
        self.git_env["CARGO_TARGET_DIR"] = str(elsewhere / "target")
        rc, out, calls = self.gate()
        self.assertEqual(rc, 0, out)
        self.assertIn("gate: ok", out)
        self.assertTrue(any(c.startswith("suite ") for c in calls), f"the suite did run, in this tree: {calls}")

    def test_the_identity_comment_names_as_many_unseen_paths_as_tree_unseen_holds(self):
        # The comment once named one path over a two-entry list; a count keeps it from drifting again.
        lines = (HERE / "gate.sh").read_text().splitlines()
        arrays = [ln for ln in lines if ln.startswith("tree_unseen=(")]
        self.assertEqual(len(arrays), 1, arrays)
        self.assertEqual(arrays[0].count(":(exclude)"), 2, arrays[0])
        sentence = [ln for ln in lines if "minus " in ln and "tree-stamp" not in ln and "protocol.gen and" in ln]
        self.assertEqual(len(sentence), 1, sentence)
        self.assertIn("minus two paths", sentence[0])
        for path in ("cockpit/src/protocol.gen", "bench/smoke/runs"):
            self.assertIn(path, arrays[0])
            self.assertIn(path, sentence[0])

    # ---- what the suite does not run

    def stale_filter(self, committed=False):
        """A default-filter after test-threads in the lane's config, as the ARM runner's sed puts one."""
        path = self.root / ".config" / "nextest.toml"
        path.write_text(path.read_text().replace("test-threads = 8\n", "test-threads = 8\n" + FILTER + "\n"))
        if committed:
            self.git("add", "-A")
            self.git("commit", "-q", "-m", "a committed default-filter")

    def test_a_default_filter_left_in_the_lane_is_named_by_the_gate(self):
        # 2026-11-07: an uncommitted line a lane kept from an earlier run skipped four tests from every run, nextest
        # counted them as "skipped" with the ignored ones, and the gate said ok: nothing in the result told.
        self.stale_filter()
        rc, out, calls = self.gate()
        self.assertEqual(rc, 0, "a gate never refuses one, the ARM runner sets its known skips this way: " + out)
        self.assertIn("gate: suite filters: ACTIVE", out)
        self.assertIn("test(=the_owner_starts_asks_answers_joins_pauses_ends_and_finds_two_tasks)", out)
        self.assertIn("test(=rendering_costs_little_per_hundred_lines)", out, "the whole expression, not its start")
        self.assertIn("profile default, .config/nextest.toml:3", out, "which profile, and the line to delete")
        self.assertIn("only in the working tree, not in HEAD", out)
        self.assertIn("ran under a default-filter", out, "said again beside the verdict")
        self.assertRegex(out, r"\n  suite filtered +\d+\n", "the table does not call a filtered suite `suite`")
        self.assertTrue(any(c.startswith("suite ") for c in calls), f"the suite did run: {calls}")

    def test_a_default_filter_parked_in_a_profile_the_run_does_not_use_is_named_and_no_mismatch(self):
        # nextest ran the default profile and rightly applied nothing: a filter under [profile.arm] is not this run's.
        path = self.root / ".config" / "nextest.toml"
        path.write_text(path.read_text() + "\n[profile.arm]\n" + FILTER + "\n")
        rc, out, calls = self.gate()
        self.assertEqual(rc, 0, out)
        self.assertNotIn("MISMATCH", out)
        self.assertIn("profile arm", out, "still named, losing it would be the worse bug")
        self.assertIn(".config/nextest.toml:", out)
        self.assertRegex(out, r"\n  suite +\d+\n", "not this run's filter: the phase is plain")
        self.assertTrue(any(c.startswith("suite ") for c in calls), f"the suite did run: {calls}")

    def test_a_committed_default_filter_is_named_as_committed(self):
        self.stale_filter(committed=True)
        rc, out, _ = self.gate()
        self.assertEqual(rc, 0, out)
        self.assertIn("gate: suite filters: ACTIVE", out)
        self.assertIn("committed in HEAD", out)
        self.assertNotIn("not in HEAD", out)

    def test_a_gate_with_no_default_filter_says_none(self):
        # The comment in the fixture's config names a default-filter and is none.
        rc, out, calls = self.gate()
        self.assertEqual(rc, 0, out)
        self.assertIn("gate: suite filters: none", out)
        self.assertNotIn("ACTIVE", out)
        self.assertNotIn("ran under a default-filter", out)
        self.assertRegex(out, r"\n  suite +\d+\n")
        self.assertTrue(any(c.startswith("suite ") for c in calls), f"the suite did run: {calls}")

    def test_a_filter_nextest_applied_that_the_banner_missed_is_a_mismatch(self):
        # The banner re-derives the filter with awk; nextest's own line says what it applied (one set through
        # NEXTEST_PROFILE, a config file passed in, or an overrides table never shows in the awk's reading).
        rc, out, _ = self.gate(STUB_APPLIED="4")
        self.assertEqual(rc, 0, "the exit status never changes: " + out)
        self.assertIn("gate: suite filters: none", out)
        self.assertIn("MISMATCH", out)
        self.assertIn("4 test(s) excluded", out)
        self.assertRegex(out, r"\n  suite filtered +\d+\n")

    def test_a_filter_the_banner_named_and_nextest_applied_prints_its_count_and_no_mismatch(self):
        self.stale_filter()
        rc, out, _ = self.gate(STUB_APPLIED="2")
        self.assertEqual(rc, 0, out)
        self.assertIn("gate: suite filters: ACTIVE", out)
        self.assertIn("2 test(s) excluded", out)
        self.assertNotIn("MISMATCH", out)
        self.assertRegex(out, r"\n  suite filtered +\d+\n")


    # ---- a self build's withheld set: a real exclusion, and a verdict derived from it (theseus-1eemp)
    #
    # Until 2026-11-12 THESEUS_VIEW_WITHHELD carried a SENTENCE, the gate appended it to the verdict's skipped
    # list at summary time -- after every test had run -- and nothing filtered on it. Three self builds
    # (11-11 23:24, 11-11 23:59, 11-12 05:31) closed with that sentence while it was false of all four tests it
    # named: two RAN AND FAILED and were two of each run's own survivors, two RAN AND PASSED. The test that
    # existed over this behaviour asserted only that the gate SAID the sentence, so the lie satisfied it.
    #
    # These hold the MECHANISM: the set reaches nextest as an exclusion, the verdict names every member of that
    # same set, an unset variable changes nothing at all, and a member that runs anyway fails the gate.

    VIEW_SET = ("theseus-sandbox::contract clause_11_not_granted_is_denied\n"
                "theseus-core rpc::tests_self_mint::a_validation_runs_its_tiers_writes_one_row_and_loads_nothing")

    def suite_argv(self, calls):
        """The argv the stand-in cargo was given for the suite phase."""
        lines = self.argv_log.read_text().splitlines() if self.argv_log.exists() else []
        suite = [c for c in lines if c.startswith("suite ")]
        self.assertEqual(len(suite), 1, f"one suite run: {lines} / {calls}")
        return suite[0]

    def test_the_views_withheld_set_is_passed_to_nextest_as_a_real_exclusion(self):
        rc, out, calls = self.gate(THESEUS_VIEW_WITHHELD=self.VIEW_SET)
        self.assertEqual(rc, 0, out)
        argv = self.suite_argv(calls)
        # The exclusion itself, both members, built from the set and nothing else.
        self.assertIn("-E not (", argv, f"the suite ran with no filter at all: {argv}")
        self.assertIn("(binary_id(=theseus-sandbox::contract) & test(=clause_11_not_granted_is_denied))", argv)
        self.assertIn("(binary_id(=theseus-core) & "
                      "test(=rpc::tests_self_mint::a_validation_runs_its_tiers_writes_one_row_and_loads_nothing))",
                      argv)
        # `not (a | b)`, not `not a | b`: the second excludes one test and RUNS ONLY the other, which would turn
        # a gate of 9,884 tests into a gate of one and still print a green verdict.
        after = argv.split("-E ", 1)[1]
        self.assertTrue(after.startswith("not (("), after)
        self.assertIn(") | (", after, "the members are alternatives inside the one `not`")
        self.assertTrue(after.endswith("))"), after)

    def test_the_verdict_names_every_member_of_the_withheld_set(self):
        rc, out, _ = self.gate(THESEUS_VIEW_WITHHELD=self.VIEW_SET)
        self.assertEqual(rc, 0, out)
        verdict = next(l for l in out.split("\n") if l.startswith("gate: what this run did NOT do:"))
        for member in self.VIEW_SET.split("\n"):
            self.assertIn(member, verdict, f"the verdict must name every test the run withheld: {verdict}")
        self.assertIn("2 test(s) this view cannot run", verdict, "the count is derived from the set")
        # And the sentence this replaced is gone: a count the set did not produce is the defect coming back.
        self.assertNotIn("4 tests no grant reaches", out)

    def test_a_lane_gate_sets_neither_variable_and_says_nothing_about_a_view(self):
        rc, out, calls = self.gate()
        self.assertEqual(rc, 0, out)
        self.assertNotIn("-E", self.suite_argv(calls), "an ordinary lane gate passes the suite no filter")
        self.assertNotIn("this view cannot run", out)
        self.assertNotIn("the view this run had", out)
        self.assertNotIn("withheld", out)

    def test_an_empty_withheld_set_prints_no_line_and_filters_nothing(self):
        # A run that withheld nothing must not say that it withheld nothing-in-particular: the line goes away.
        for empty in ("", "\n", "   \n\n  "):
            with self.subTest(empty=repr(empty)):
                rc, out, calls = self.gate(THESEUS_VIEW_WITHHELD=empty)
                self.assertEqual(rc, 0, out)
                self.assertNotIn("-E", self.suite_argv(calls))
                self.assertNotIn("this view cannot run", out)

    def test_a_withheld_test_that_ran_anyway_fails_the_gate_instead_of_being_called_withheld(self):
        # THE DEFECT'S OWN SHAPE, held as a test. The stand-in prints the test as having run; the gate was about
        # to call it withheld. Three real self builds were in exactly this state and said so in their verdict.
        ran = "theseus-sandbox::contract clause_11_not_granted_is_denied"
        rc, out, _ = self.gate(THESEUS_VIEW_WITHHELD=self.VIEW_SET, STUB_SUITE_RAN=ran)
        self.assertNotEqual(rc, 0, "a verdict that would have been false must fail the gate: " + out)
        self.assertIn("MISMATCH", out)
        self.assertIn(ran, out)
        self.assertIn("RAN in the suite above", out)

    def test_a_malformed_withheld_entry_is_refused_rather_than_guessed_at(self):
        # An entry with no test name would build a filter nobody can read back, which is how the sentence this
        # mechanism replaces survived three runs.
        rc, out, _ = self.gate(THESEUS_VIEW_WITHHELD="theseus-sandbox::contract")
        self.assertEqual(rc, 79, out)
        self.assertIn("REFUSED", out)
        self.assertIn("<binary id> <test name>", out)

    def test_a_launchers_view_in_the_outer_environment_does_not_reach_these_tests_own_gates(self):
        # Found by a fleet run on 2026-11-12, not by reading: these tests ARE the gate's `gate tests` phase, so
        # in a self build the launcher's view is in the environment of every gate they start. Left in, it
        # filtered the fixture's suite and reddened the lane-gate test above -- a self build that touched
        # gate.sh would have failed its own gate tests over a variable no test set.
        os.environ["THESEUS_VIEW_WITHHELD"] = self.VIEW_SET
        os.environ["THESEUS_VIEW_GRANTS"] = "a self build's, granting pty"
        self.addCleanup(os.environ.pop, "THESEUS_VIEW_WITHHELD", None)
        self.addCleanup(os.environ.pop, "THESEUS_VIEW_GRANTS", None)
        rc, out, calls = self.gate()
        self.assertEqual(rc, 0, out)
        self.assertNotIn("-E", self.suite_argv(calls), "the outer view filtered this test's own gate")
        self.assertNotIn("this view cannot run", out)
        self.assertNotIn("the view this run had", out)

    def test_the_withheld_set_is_named_test_by_test_before_the_suite_runs(self):
        # Not only in the verdict: a reader watching the run sees what it is about to leave out, and the
        # expression that does it, so the claim is checkable against nextest's own output in the same log.
        rc, out, _ = self.gate(THESEUS_VIEW_WITHHELD=self.VIEW_SET)
        self.assertEqual(rc, 0, out)
        self.assertIn("gate: the view's withheld set is EXCLUDING 2 test(s)", out)
        self.assertIn("gate:   nextest filter: not (", out)

    # ---- cargo deny: the gate's database is a pin, and the gate never fetches into it

    def deny_gate(self, age_days=None, no_fetch_head=False, **env):
        """deny_check through the real gate, with a CARGO_HOME of the test's own; (rc, output, deny argv lines)."""
        cargo_home = self.home / ".cargo"
        if age_days is not None:
            db = cargo_home / "advisory-dbs" / "advisory-db-abcd1234"
            (db / ".git").mkdir(parents=True, exist_ok=True)
            fetch_head = db / ".git" / "FETCH_HEAD"
            fetch_head.write_text("x\n")
            then = time.time() - age_days * 86400
            os.utime(fetch_head, (then, then))
        if no_fetch_head:
            (cargo_home / "advisory-dbs" / "advisory-db-abcd1234").mkdir(parents=True)
        deny_log = Path(self.tmp.name) / "deny.log"
        rc, out, _ = self.gate(CARGO_HOME=str(cargo_home), STUB_DENY_LOG=str(deny_log), **env)
        calls = deny_log.read_text().splitlines() if deny_log.exists() else []
        self.assertFalse([c for c in calls if "fetch" in c.split()], f"the gate fetched: {calls}")
        return rc, out, calls

    BANS = "deny --offline --log-level error check bans licenses sources"
    FULL = "deny --offline --log-level error check"

    def test_deny_without_a_database_says_advisories_were_not_checked_and_runs_no_command_from_its_echo(self):
        rc, out, calls = self.deny_gate()
        self.assertEqual(rc, 0, out)
        self.assertIn("advisories NOT checked (`cargo deny fetch db` makes the gate's pin)", out)
        self.assertEqual(calls, [self.BANS], calls)

    def test_deny_with_an_old_database_names_its_age_and_runs_no_command_from_its_echo(self):
        rc, out, calls = self.deny_gate(age_days=15)
        self.assertEqual(rc, 0, out)
        self.assertIn("is 15 days old", out)
        self.assertIn("`cargo deny fetch db` moves it", out)
        self.assertEqual(calls, [self.FULL], calls)

    def test_deny_with_a_fresh_database_prints_no_age_line(self):
        rc, out, calls = self.deny_gate(age_days=1)
        self.assertEqual(rc, 0, out)
        self.assertNotIn("days old", out)
        self.assertEqual(calls, [self.FULL], calls)

    def test_deny_with_only_advisories_failing_says_so_and_fails_the_gate_in_deny(self):
        rc, out, calls = self.deny_gate(age_days=15, STUB_DENY="advisories")
        self.assertEqual(rc, 1, out)
        self.assertIn("ONLY advisories failed", out)
        self.assertIn("`cargo deny fetch db`", out)
        self.assertIn("gate: FAILED in deny", out)
        self.assertEqual(calls, [self.FULL, self.BANS], calls)

    def test_deny_with_a_database_of_unknown_age_never_says_unknown_days_old(self):
        # One age, through deny_db_age: no FETCH_HEAD reads as a sentence, not "is unknown days old".
        rc, out, calls = self.deny_gate(no_fetch_head=True, STUB_DENY="advisories")
        self.assertEqual(rc, 1, out)
        self.assertIn("ONLY advisories failed", out)
        self.assertNotIn("unknown days old", out)
        self.assertIn("The advisory database's age is unknown (no FETCH_HEAD); it is the gate's pin", out)
        self.assertNotIn("days old; it is the gate's pin, and", out, "no old-database line without an age")
        self.assertEqual(calls, [self.FULL, self.BANS], calls)

    # ---- and what is not a move

    def test_an_unmoved_tree_passes_and_every_cargo_ran_without_incremental(self):
        rc, out, calls = self.gate()
        self.assertEqual(rc, 0, out)
        self.assertIn("gate: ok", out)
        self.assertNotIn("ABORTED", out)
        # A zero is met by an empty set: the calls must be there, and the phases that read them.
        self.assertGreaterEqual(len(calls), 9, calls)
        for phase in ("fmt", "tree", "clippy", "build", "registry", "protocol", "suite", "deny"):
            self.assertTrue(any(c.startswith(phase + " ") for c in calls), f"no `{phase}` call in {calls}")
        self.assertEqual({c.split(" ", 1)[1] for c in calls}, {"inc=0"}, calls)
        # The deny phase ran (a positive), and the stand-in cargo wrote no redirect error into the output.
        self.assertIn("deny: no advisory database", out)
        self.assertNotIn("No such file or directory", out)

    def test_an_incremental_build_the_caller_asked_for_holds_from_the_first_cargo_to_the_last(self):
        # Flipping it half way builds a second complete set of artifacts, so the gate sets one value for all of it.
        rc, out, calls = self.gate(CARGO_INCREMENTAL="1")
        self.assertEqual(rc, 0, out)
        self.assertGreaterEqual(len(calls), 9, calls)
        self.assertEqual({c.split(" ", 1)[1] for c in calls}, {"inc=1"}, calls)

    def test_the_cockpits_generated_types_failing_the_gate_is_still_a_failure_and_not_a_move(self):
        # The protocol phase writes cockpit/src/protocol.gen itself, and fails saying `git add it`: its own write.
        rc, out, _ = self.gate(STUB_PROTOCOL="regenerate")
        self.assertEqual(rc, 1, out)
        self.assertIn("cockpit/src/protocol.gen changed", out)
        self.assertNotIn("ABORTED", out)
        self.assertIn("gate: FAILED in protocol types", out)

    def test_the_tree_is_read_before_the_first_compile_and_checked_at_each_stage(self):
        text = (HERE / "gate.sh").read_text()
        begin = text.index("\ntree_begin\n")
        self.assertLess(begin, text.index("\nphase fmt "), "the identity is read before the first compile")
        self.assertRegex(text, r'\n\s+tree_check "before the lock')
        self.assertRegex(text, r'\n\s+tree_check "when it took the lock')
        before_suite = text.index('tree_check "before the suite"')
        self.assertLess(before_suite, text.index("phase suite suite"))
        self.assertRegex(text, r'\ntree_check "at the end"')

    # ---- the disk floor (a gate that starts on a nearly full disk dies part way and leaves a target nobody can read)

    def df_calls(self):
        return self.df_log.read_text().splitlines() if self.df_log.exists() else []

    def ran_the_suite(self, calls):
        return any(c.startswith("suite ") for c in calls)

    def test_a_disk_below_the_floor_refuses_the_gate_before_any_build(self):
        # 2026-11-07: `/` was 631 GB of 639 GB used, 2.1 GB free, and a 40-minute build began on it.
        rc, out, calls = self.gate(STUB_DF_AVAIL_KB=str(2 * GIB))
        self.assertEqual(rc, FLOOR, out)
        self.assertNotIn(rc, (0, 1, 2, MOVED), "a status of its own: not a failure, not a usage error, not a moved tree")
        self.assertIn("gate: REFUSED: only 2.0 GB free", out, "the number it read")
        self.assertIn("below the disk floor of 10 GB", out, "the floor it compared against")
        self.assertIn(str((self.root / "target").resolve()), out, "which filesystem it read")
        self.assertIn("THESEUS_GATE_MIN_FREE_GB", out, "how to override it, by name")
        self.assertIn("gate: FAILED in disk floor", out, "the phase table names it")
        self.assertNotIn("gate: ok", out)
        self.assertEqual(calls, ["fmt inc=0"], "cargo ran fmt and nothing after it: it refused before the first resolve or compile")
        self.assertEqual(self.df_calls(), ["target"], "and it asked once, about the target")
        # The one call above means something only if this harness records the calls of a gate that runs.
        rc, out, calls = self.gate(STUB_DF_AVAIL_KB=str(40 * GIB))
        self.assertEqual(rc, 0, out)
        self.assertTrue(self.ran_the_suite(calls), f"the same tree, on a roomy disk, ran its suite: {calls}")

    def test_a_disk_exactly_at_the_floor_passes_and_the_gate_says_what_it_read(self):
        rc, out, calls = self.gate(STUB_DF_AVAIL_KB=str(10 * GIB))
        self.assertEqual(rc, 0, out)
        self.assertIn("gate: ok", out)
        self.assertIn(f"gate: disk floor: 10.0 GB free on {(self.root / 'target').resolve()} (floor 10 GB)", out)
        self.assertIn("  disk floor", out, "a phase of the table")
        self.assertTrue(self.ran_the_suite(calls), f"the suite did run: {calls}")
        # One KiB less is under it, and shown as under it (9.9, never a rounded 10.0 below 10).
        rc, out, calls = self.gate(STUB_DF_AVAIL_KB=str(10 * GIB - 1))
        self.assertEqual(rc, FLOOR, out)
        self.assertIn("gate: REFUSED: only 9.9 GB free", out)
        self.assertFalse(self.ran_the_suite(calls), calls)

    def test_the_floor_can_be_overridden_for_a_deliberate_small_disk_run(self):
        low = str(2 * GIB)
        rc, out, calls = self.gate(STUB_DF_AVAIL_KB=low, THESEUS_GATE_MIN_FREE_GB="1")
        self.assertEqual(rc, 0, out)
        self.assertIn("(floor 1 GB)", out, "the gate says which floor it held the disk to")
        self.assertIn("gate: disk floor: 2.0 GB free on ", out)
        self.assertTrue(self.ran_the_suite(calls), f"the suite did run: {calls}")
        self.assertEqual(self.df_calls(), ["target"])
        # An override above the disk refuses, so the number is the one in force and not decoration.
        rc, out, calls = self.gate(STUB_DF_AVAIL_KB=low, THESEUS_GATE_MIN_FREE_GB="3")
        self.assertEqual(rc, FLOOR, out)
        self.assertIn("below the disk floor of 3 GB", out)
        self.assertFalse(self.ran_the_suite(calls), calls)
        # A leading zero is a decimal (bash would read 08 as a bad octal number, and 010 as 8).
        rc, out, calls = self.gate(STUB_DF_AVAIL_KB=str(9 * GIB), THESEUS_GATE_MIN_FREE_GB="010")
        self.assertEqual(rc, FLOOR, out)
        self.assertIn("below the disk floor of 10 GB", out)
        self.assertFalse(self.ran_the_suite(calls), calls)
        # 0 is no floor at all, and then df is not asked.
        asked = len(self.df_calls())
        rc, out, calls = self.gate(STUB_DF_AVAIL_KB=low, THESEUS_GATE_MIN_FREE_GB="0")
        self.assertEqual(rc, 0, out)
        self.assertIn("gate: disk floor: off (THESEUS_GATE_MIN_FREE_GB=0)", out)
        self.assertTrue(self.ran_the_suite(calls), f"the suite did run: {calls}")
        self.assertEqual(len(self.df_calls()), asked, "no floor, no df")

    def test_a_floor_that_is_not_a_whole_number_of_gb_is_a_usage_error(self):
        for bad in ("plenty", "-3", "1.5", "10GB"):
            with self.subTest(bad=bad):
                rc, out, calls = self.gate(THESEUS_GATE_MIN_FREE_GB=bad)
                self.assertEqual(rc, 2, out)
                self.assertIn(f"THESEUS_GATE_MIN_FREE_GB is '{bad}'", out)
                self.assertEqual(calls, [], "it refused before the first compile")
                self.assertNotIn("gate: ok", out)

    def test_measurements_receive_the_resolved_target(self):
        target = str(self.root / "target")
        for script, var in [("size-step.sh", "THESEUS_SIZE_TARGET"),
                            ("prompt-step.sh", "THESEUS_PROMPT_TARGET")]:
            self.put(self.root / "scripts" / script,
                     '#!/bin/sh\nprintf "measurement-' + var + '=%s\\n" "$' + var + '"\n')
        rc, out, _ = self.gate(CARGO_TARGET_DIR=target)
        self.assertEqual(rc, 0, out)
        self.assertIn("measurement-THESEUS_SIZE_TARGET=" + target, out)
        self.assertIn("measurement-THESEUS_PROMPT_TARGET=" + target, out)

    def test_the_floor_uses_an_external_cargo_target(self):
        external = self.root / "elsewhere"
        external.mkdir()
        rc, out, _ = self.gate(STUB_DF_AVAIL_KB=str(2 * GIB), CARGO_TARGET_DIR=str(external / "missing"))
        self.assertEqual(rc, FLOOR, out)
        self.assertEqual(self.df_calls(), [str(external)])

    def test_the_floor_reads_the_filesystem_that_holds_the_target(self):
        self.gate(STUB_DF_AVAIL_KB=str(2 * GIB))
        self.assertEqual(self.df_calls(), ["target"], "a lane's target may be a symlink to another disk: df follows it")
        # A lane that has not built has no target yet: the nearest directory there is is on the disk it will be made on,
        # and a df of the missing path would fail.
        shutil.rmtree(self.root / "target")
        rc, out, calls = self.gate(STUB_DF_AVAIL_KB=str(2 * GIB))
        self.assertEqual(self.df_calls(), ["target", "."])
        self.assertEqual(rc, FLOOR, out)
        self.assertIn(f"only 2.0 GB free on {self.root.resolve()},", out)
        self.assertEqual(calls, ["fmt inc=0"])

    def test_a_gate_that_fails_at_fmt_on_a_small_disk_fails_there_and_does_not_read_the_disk(self):
        # The guard's own tests run this gate in throwaway repositories under the temp directory and expect it to fail at
        # fmt there. That directory can be a small tmpfs (16 GB with 9.5 GB free on the ARM host, 2026-11-09): the first
        # version of the floor stood at the head of the flow, and eight of those tests were refused by it ("only 9.4 GB
        # free on /tmp/keel-...", in the first ARM gate to carry it). So the floor comes after fmt, and a gate that fails
        # at fmt says so whatever the disk.
        rc, out, calls = self.gate(STUB_DF_AVAIL_KB=str(2 * GIB), STUB_FMT_FAIL="1")
        self.assertEqual(rc, 1, out)
        self.assertIn("gate: FAILED in fmt", out)
        self.assertNotIn("REFUSED", out)
        self.assertEqual(self.df_calls(), [], "df was not asked")
        self.assertEqual(calls, ["fmt inc=0"], "fmt ran, and nothing after it")
        # The same tree, fmt passing, is refused by the floor on that disk: the empty df log above is not a gate that never got here.
        rc, out, calls = self.gate(STUB_DF_AVAIL_KB=str(2 * GIB))
        self.assertEqual(rc, FLOOR, out)
        self.assertEqual(self.df_calls(), ["target"])

    def test_the_floor_stands_after_fmt_and_before_the_first_phase_that_resolves_or_compiles(self):
        names = re.findall(r'\nphase\s+(?:"([^"]+)"|(\S+))', (HERE / "gate.sh").read_text())
        order = [a or b for a, b in names]
        self.assertEqual(order.count("disk floor"), 1, order)
        floor = order.index("disk floor")
        self.assertLess(order.index("fmt"), floor, "after fmt, where the guard's own tests stop a throwaway repository")
        for compiles in ("features", "clippy", "test build"):
            self.assertLess(floor, order.index(compiles), f"before `{compiles}`: {order}")

    # ---- the warning phases (theseus-4vsrz): they report, and they never decide

    def test_the_line_pressure_phase_reports_and_cannot_fail_the_gate(self):
        """The owner's ruling, 2026-11-10: line-pressure.py is wired as a warning, so its exit status never
        decides the gate's. This tree has one .rs file holding a `const`, so the real script finds NO function
        and exits 2 — the exact case the ruling has to survive, and the gate still goes green."""
        rc, out, calls = self.gate()
        self.assertEqual(rc, 0, out)
        self.assertTrue(self.ran_the_suite(calls), f"the gate ran on past the phase: {calls}")
        self.assertIn("line pressure", out, "the phase said something")
        self.assertNotIn("FAILED in line pressure", out)
        # The script really did run and really did exit 2 here; the phase turned that into a line, not a verdict.
        p = run(["python3", "scripts/line-pressure.py"], self.root, self.git_env)
        self.assertEqual(p.returncode, 2, p.stdout + p.stderr)

    def test_the_line_warning_runs_between_the_file_ceiling_and_clippys_function_ceiling(self):
        """`shape` holds the file ceiling and `clippy` the function one; the warning about approaching the
        latter is only useful above the failure it predicts, so it runs before clippy and after shape."""
        names = re.findall(r'\nphase\s+(?:"([^"]+)"|(\S+))', (HERE / "gate.sh").read_text())
        order = [a or b for a, b in names]
        warn = "line pressure"
        self.assertEqual(order.count(warn), 1, order)
        self.assertLess(order.index("shape"), order.index(warn), f"`{warn}` after `shape`: {order}")
        self.assertLess(order.index(warn), order.index("clippy"), f"`{warn}` before `clippy`: {order}")

    def test_what_runs_beside_the_compiles_is_waited_for_before_the_lock_and_fails_the_gate_as_before(self):
        rc, out, calls = self.gate()
        self.assertEqual(rc, 0, out)
        before, after = out.split("gate: taking", 1) if "gate: taking" in out else out.split("taking the shared gate lock", 1)
        self.assertIn("gate: cockpit test: ℹ tests 1", before)
        for name in ("script tests", "cockpit", "test build", "suite"):
            self.assertRegex(after, rf"\n  {name} +\d+\n", "in the one table")
        rc, out, calls = self.gate(STUB_NPM_FAIL="build")
        self.assertEqual(rc, 1, out)
        self.assertIn("gate: `npm run build` failed in cockpit/", out)
        self.assertTrue(self.verdict(out).startswith("gate: FAILED in cockpit"), out)
        self.assertNotIn("taking the shared gate lock", out, "and the suite is not run")

    def test_a_gate_that_ends_early_leaves_nothing_running_beside_it(self):
        mark = self.root / "target" / "aside-lives"
        rc, out, _ = self.gate(STUB_CLIPPY_FAIL="1", STUB_NPM_SLEEP=str(mark))
        self.assertEqual(rc, 1, out)
        self.assertTrue(self.verdict(out).startswith("gate: FAILED in clippy"), out)
        time.sleep(3)
        self.assertFalse(mark.exists(), "the cockpit went on after the gate had ended")

    def test_the_suite_takes_half_the_cores_and_never_fewer_than_the_profile_says(self):
        for cores, want in ((4, 8), (16, 8), (32, 16), (64, 32)):
            self.put(self.home / ".cargo" / "bin" / "nproc", f"#!/bin/sh\necho {cores}\n")
            rc, out, _ = self.gate()
            self.assertEqual(rc, 0, out)
            self.assertIn(f"gate: the suite runs {want} tests at a time, on {cores} cores", out)
        rc, out, _ = self.gate(NEXTEST_TEST_THREADS="4")
        self.assertIn("gate: the suite runs 4 tests at a time", out, "the caller's own")

    def script_test(self, name, body):
        self.put(self.root / "scripts" / "tests" / name, "import unittest\n\nclass T(unittest.TestCase):\n"
                 f"    def test_it(self):\n        {body}\n")

    def test_a_failed_helper_script_test_is_named_in_the_verdict_and_the_history_says_warned(self):
        # Issue 14: `script tests: FAILED (...)` printed above a plain `gate: ok`, and the history row said `ok`. The
        # phase stays non-fatal (the owner's decision), and the verdict now says what it found.
        self.script_test("test_bad.py", "self.fail('a helper lies')")
        rc, out, _ = self.gate()
        self.assertEqual(rc, 0, "non-fatal by the owner's decision: " + out)
        self.assertIn("script tests: FAILED (scripts/tests/test_bad.py)", out)
        self.assertIn("(WARNED: script tests failed: scripts/tests/test_bad.py)", self.verdict(out))
        self.assertIn("gate: what this run WARNED of (not fatal by decision): script tests failed: scripts/tests/test_bad.py",
                      out)
        csv = (self.home / ".cache" / "theseus" / "gate-times.csv").read_text()
        self.assertRegex(csv, r"script_tests_warned,\d+,warned\n")
        self.assertNotRegex(csv, r"script_tests_warned,\d+,ok\n")

    def test_a_passing_helper_script_test_leaves_the_verdict_unwarned(self):
        self.script_test("test_good.py", "self.assertTrue(True)")
        rc, out, _ = self.gate()
        self.assertEqual(rc, 0, out)
        self.assertNotIn("WARNED", out)
        self.assertNotRegex((self.home / ".cache" / "theseus" / "gate-times.csv").read_text(), r",warned\n")

    def test_the_context_ceiling_phase_is_wired_beside_the_other_file_ceiling(self):
        """Deleting `phase "context ceiling"` from gate.sh left every other test in this file green
        (theseus-4vsrz, the ceiling review's §5.2), because the phase's own 24 cases test the script and
        nothing tested the wiring. A hard ceiling that nothing runs is the exact shape of defect that row
        exists to close, so the wiring is asserted here rather than left to the next reader to notice."""
        names = re.findall(r'\nphase\s+(?:"([^"]+)"|(\S+))', (HERE / "gate.sh").read_text())
        order = [a or b for a, b in names]
        self.assertEqual(order.count("context ceiling"), 1, order)
        self.assertLess(order.index("shape"), order.index("context ceiling"), order)
        self.assertLess(order.index("context ceiling"), order.index("clippy"), order)

    def test_the_status_page_phase_is_wired_and_hard(self):
        """The status page shipped two releases stale because nothing read it (issue 15; theseus-fly32). Its
        script's cases test the script, so the wiring is asserted here: the phase runs once, among the cheap file
        checks before clippy, and a page the script refuses fails the gate under that phase's name."""
        names = re.findall(r'\nphase\s+(?:"([^"]+)"|(\S+))', (HERE / "gate.sh").read_text())
        order = [a or b for a, b in names]
        self.assertEqual(order.count("status page"), 1, order)
        self.assertLess(order.index("shape"), order.index("status page"), order)
        self.assertLess(order.index("status page"), order.index("clippy"), order)
        # A clone with no tags stands the tag half down; the verdict names it rather than calling it a pass.
        self.put(self.root / "scripts" / "status-page.py", 'print("status page: skipped: no release tag")\n')
        rc, out, _ = self.gate()
        self.assertEqual(rc, 0, out)
        self.assertIn("status page", self.verdict(out).partition("(skipped:")[2], self.verdict(out))
        self.put(self.root / "scripts" / "status-page.py",
                 'print("status page: the page says workspace version 1.0.5")\nraise SystemExit(1)\n')
        rc, out, _ = self.gate()
        self.assertNotEqual(rc, 0, out)
        self.assertEqual("gate: FAILED in status page", self.verdict(out))

    def test_the_stats_phase_is_wired_and_refuses_a_stale_count_on_main(self):
        """Every route that lands on main recounts STATS.md (issue 45); a merge made by hand does not, so the gate
        reads the count back against the tree, among the cheap file checks before clippy. On main a stale count fails
        the gate under the phase's name with the script's one line; a fresh one passes; a branch, which never touches
        STATS.md, stands the phase down and the verdict names it."""
        names = re.findall(r'\nphase\s+(?:"([^"]+)"|(\S+))', (HERE / "gate.sh").read_text())
        order = [a or b for a, b in names]
        self.assertEqual(order.count("stats"), 1, order)
        self.assertLess(order.index("fmt"), order.index("stats"), order)
        self.assertLess(order.index("stats"), order.index("disk floor"), order)
        self.put(self.root / "scripts" / "stats.py", (HERE / "stats.py").read_text())
        self.git("add", "-A")
        self.git("commit", "-q", "-m", "the real counter, and no STATS.md")
        rc, out, calls = self.gate()
        self.assertNotEqual(rc, 0, out)
        self.assertEqual("gate: FAILED in stats", self.verdict(out))
        self.assertIn("STATS.md is stale", out)
        self.assertFalse(any(c.startswith("clippy ") for c in calls), f"it stopped before the compiles: {calls}")
        self.assertFalse((self.root / "STATS.md").exists(), "the gate writes nothing")
        p = run(["python3", "scripts/stats.py"], self.root, self.git_env)
        self.assertEqual(p.returncode, 0, p.stdout + p.stderr)
        self.git("add", "STATS.md")
        self.git("commit", "-q", "-m", "count")
        rc, out, _ = self.gate()
        self.assertEqual(rc, 0, out)
        self.assertNotIn("stats", self.verdict(out).partition("(skipped:")[2], self.verdict(out))
        # A branch's tree, its code moved on and its STATS.md main's: the branch's landing recounts it.
        self.git("checkout", "-q", "-b", "a-branch")
        self.put(self.root / "scripts" / "more.py", "x = 1\n")
        self.git("add", "-A")
        self.git("commit", "-q", "-m", "more code")
        rc, out, _ = self.gate()
        self.assertEqual(rc, 0, out)
        self.assertIn("stats", self.verdict(out).partition("(skipped:")[2], self.verdict(out))

    def test_a_df_that_cannot_be_read_refuses_the_gate_and_says_so(self):
        # A gate that cannot show it has room is not told it has; the override is named, and df is not asked under it.
        for what, env in (("garbage", {"STUB_DF_AVAIL_KB": "n/a"}), ("a failing df", {"STUB_DF_FAIL": "1"})):
            with self.subTest(what=what):
                rc, out, calls = self.gate(**env)
                self.assertEqual(rc, FLOOR, out)
                self.assertIn("gate: REFUSED: could not read the free space on", out)
                self.assertIn("THESEUS_GATE_MIN_FREE_GB", out)
                self.assertEqual(calls, ["fmt inc=0"])
                rc, out, calls = self.gate(THESEUS_GATE_MIN_FREE_GB="0", **env)
                self.assertEqual(rc, 0, out)
                self.assertTrue(self.ran_the_suite(calls), f"the suite did run: {calls}")

    def test_the_number_the_gate_reads_is_the_real_dfs_available_column(self):
        # Every other test answers for df. This one lets the real one answer, so the parse is of what df prints.
        before = shutil.disk_usage(self.root / "target").free / 2**30
        rc, out, calls = self.gate(STUB_DF_REAL="1", THESEUS_GATE_MIN_FREE_GB="1")
        after = shutil.disk_usage(self.root / "target").free / 2**30
        self.assertEqual(rc, 0, out)
        m = re.search(r"gate: disk floor: (\d+)\.(\d) GB free on (\S+) \(floor 1 GB\)", out)
        self.assertIsNotNone(m, out)
        read = float(f"{m[1]}.{m[2]}")
        # Free space moves while the gate runs (other builds write here), so it is held to the readings either side.
        self.assertGreaterEqual(read, min(before, after) - 0.2, (before, read, after))
        self.assertLessEqual(read, max(before, after) + 0.2, (before, read, after))
        self.assertTrue(self.ran_the_suite(calls), f"the suite did run: {calls}")

    # ---- what the verdict line says a green did NOT run (theseus-4vsrz, B7)

    def verdict(self, out):
        """The `gate: ok…`/`gate: FAILED…` line, which is the last thing the gate prints."""
        lines = [l for l in out.split("\n") if l.startswith(("gate: ok", "gate: FAILED"))]
        self.assertEqual(len(lines), 1, f"one verdict line, got {lines}")
        return lines[0]

    def test_a_lane_gates_verdict_names_the_benches_it_did_not_run(self):
        # THE CASE THAT MOTIVATED THE ROW. THESEUS_GATE_NO_BENCH=1 is the NORMAL lane gate, and before this the
        # verdict read `gate: ok (skipped: scrub)` under it -- identical to a run with the benches -- with
        # `lifecycle` and `jobs` sitting in the phase table as though they had run. Both benches live in the
        # locked part, which is ANOTHER PROCESS, so this also holds the record channel that carries a
        # stand-down across the lock: a list kept only in the locked part's own memory would name neither.
        rc, out, calls = self.gate()
        self.assertEqual(rc, 0, out)
        v = self.verdict(out)
        self.assertIn("lifecycle", v, v)
        self.assertIn("jobs", v, v)
        self.assertIn("herdr", v, v)
        self.assertIn("the turn bench's burst and its record", v, v)
        # And the table says it too, for a reader who sees only the tail.
        self.assertIn("gate: what this run did NOT do: ", out)

    def test_the_verdict_names_the_scrub_the_fleet_asks_it_to_skip(self):
        # The fleet and ARM runners both set THESEUS_GATE_NO_SCRUB=1, and on 2026-11-10 a real blocking name hit
        # was caught by a by-hand range scrub that a fleet green had said nothing about.
        rc, out, calls = self.gate()
        self.assertEqual(rc, 0, out)
        self.assertIn("scrub", self.verdict(out))

    def test_the_verdict_never_names_a_phase_that_ran(self):
        rc, out, calls = self.gate()
        self.assertEqual(rc, 0, out)
        v = self.verdict(out)
        for ran in ("fmt", "clippy", "cockpit", "shape", "features", "protocol types", "reader rule"):
            self.assertNotIn(ran, v, f"{ran} ran, so the verdict must not name it: {v}")

    def test_a_phase_whose_own_script_says_it_skipped_is_named_in_the_verdict(self):
        # size-step.sh, recall-tests.sh and prompt-step.sh each decide for themselves whether they can run and
        # say so on stdout, exiting 0 either way: the gate cannot tell from the status, so it reads what they
        # said. `size` is the common one -- a lane that has not made a release build skips it on every gate.
        self.put(self.root / "scripts" / "size-step.sh",
                 '#!/bin/sh\necho "size: skipped: no release build of deadbeef"\nexit 0\n')
        rc, out, calls = self.gate()
        self.assertEqual(rc, 0, out)
        self.assertIn("size", self.verdict(out))

    def test_a_phase_whose_own_script_ran_is_not_named(self):
        # The same wrapper, with a script that did its work: its output still reaches the log, and nothing is
        # registered. A wrapper that registered on the strength of being wrapped would report every run.
        self.put(self.root / "scripts" / "size-step.sh",
                 '#!/bin/sh\necho "size: 61.2 MB, 0.3 MB over the last recorded"\nexit 0\n')
        rc, out, calls = self.gate()
        self.assertEqual(rc, 0, out)
        self.assertIn("size: 61.2 MB", out, "the script's own output still reaches the log")
        self.assertNotIn("size", self.verdict(out))

    def test_a_filtered_suite_is_a_partial_run_and_the_verdict_says_so(self):
        # A default-filter skips tests in every run, which `suite filtered` has long said in the table. The
        # verdict line said nothing, and the table is 20 lines above the line a reader greps for.
        self.stale_filter()
        rc, out, calls = self.gate()
        self.assertEqual(rc, 0, out)
        self.assertIn("some of the suite (a default-filter)", self.verdict(out))

    def test_the_gate_says_which_set_of_tests_it_ran_under_the_table(self):
        # Issue 14: a landing's verdict is a run of the FULL set on the exact tree that lands. One host's default-filter
        # had left a test out of a gate that said `ok`, so the gate names the set beside the table, where the tail is.
        rc, out, _ = self.gate()
        self.assertEqual(rc, 0, out)
        under = out.split("gate: phase times, in seconds", 1)[1]
        self.assertIn("gate: suite set: FULL, no filter and no test left out (9 tests run: 9 passed, 0 skipped)", under)
        self.assertNotIn("PARTIAL", out)

    def test_a_filtered_suite_says_it_is_not_the_full_set(self):
        self.stale_filter()
        rc, out, _ = self.gate()
        self.assertEqual(rc, 0, out)
        under = out.split("gate: phase times, in seconds", 1)[1]
        self.assertIn("gate: suite set: PARTIAL, run under a default-filter (9 tests run:", under)
        self.assertIn("not a landing's verdict", under)
        self.assertNotIn("suite set: FULL", out)

    def test_a_withheld_set_says_the_suite_was_partial(self):
        rc, out, _ = self.gate(THESEUS_VIEW_WITHHELD=self.VIEW_SET)
        self.assertEqual(rc, 0, out)
        self.assertIn("suite set: PARTIAL, run under a withheld set (", out.split("gate: phase times, in seconds", 1)[1])

    def test_the_verdict_names_the_commit_the_gate_judged_and_the_state_of_its_tree(self):
        # Issue 14: nothing recorded whether the commit gated is the commit pushed, so the gate says which commit it
        # judged, under its table, and scripts/gate-judged.sh compares that with the push.
        head = self.git("rev-parse", "HEAD").strip()
        rc, out, _ = self.gate()
        self.assertEqual(rc, 0, out)
        self.assertIn(f"gate: judged commit {head}, tree clean", out.split("gate: phase times, in seconds", 1)[1])
        (self.root / "notes.txt").write_text("an edit beyond HEAD\n")
        rc, out, _ = self.gate()
        self.assertEqual(rc, 0, out)
        self.assertRegex(out, rf"gate: judged commit {head}, tree edited beyond it \([0-9a-f]{{16}}\)\n")

    def test_a_gate_that_could_not_take_the_lock_says_the_suite_did_not_run(self):
        # NOT A SKIP FLAG, AND THE WORST CASE OF THE CLASS (2026-11-10 15:44, the furthest any self build has
        # reached). `flock` execs this script again as the locked part, and the frozen copy it was given had no
        # execute bit, so flock exited 126 ("failed to execute ...: Permission denied") and the part never began.
        # What the gate said then: prose that the tests and benches did not run, a table reading
        # `lock wait 0  <- failed here` for a run that never waited for a lock, and `gate: FAILED in lock wait`.
        # A reader of the tail was sent to the lock, and the lock was fine.
        #
        # WHY A STAND-IN FLOCK AND NOT A CHMOD. Reproducing the cause literally -- `chmod 644` on the gate's own
        # copy, which bash still runs by name and flock still cannot exec -- also makes scripts/gate.sh read as
        # CHANGED, and a changed gate.sh turns on the `keel tests` phase, which runs a suite this harness has no
        # tree for: the gate then dies 1000 lines earlier, on an unrelated phase. So flock's failure is what is
        # stood in for, with its real message and its real status. The gate's input is identical either way, and
        # it is the whole input this test is about: a nonzero flock and a record with no `began` line in it.
        self.put(self.home / ".cargo" / "bin" / "flock",
                 # `flock -o LOCK SELF --locked-part …`, so $3 is the copy it could not exec. Only this one call
                 # exists; the gate refuses outright to be run with a flock around itself.
                 '#!/bin/sh\necho "flock: failed to execute $3: Permission denied" >&2\nexit 126\n')
        rc, out, _ = self.gate()
        self.assertNotEqual(rc, 0, out)
        self.assertIn("the shared lock was not taken, so the tests and benches did not run", out)
        # On a FAILED run the summary names the stand-down too, so the phase name is no longer the only thing a
        # reader of the tail has to go on. (The sibling row's half, landed at 1e3f9976.)
        self.assertIn("gate: what this run did NOT do:", out)
        self.assertIn("the tests and benches (the shared lock was not taken)", out)
        # AND THE NAME ITSELF, which that half deliberately left to this one (theseus-rq78r). An exec failure is
        # reported as an exec failure: nothing waited, so the one-word verdict must not say `lock wait` and send
        # the next reader to a lock that was fine.
        self.assertIn("gate: FAILED in lock exec", self.verdict(out))
        self.assertNotIn("lock wait", self.verdict(out),
                         "nothing waited for the lock, so the verdict must not name a wait")
        self.assertIn("could not be executed (flock exited 126)", out)
        # The table says it too: `lock wait 0  <- failed here` was the other half of the same false sentence.
        #
        # `\d+` AND NOT A LITERAL `0`: the number in that column is a WALL-CLOCK SECONDS count, and this
        # assertion is about WHICH PHASE the table blames, never about how long it took. On a loaded host the
        # phase straddles an epoch-second boundary and the row reads `1`. Measured on the M1 Max 2026-11-12:
        # idle, 10 of 10 runs printed `0`; under a load average of 14, SIX of thirty printed `1`, and this test
        # failed 2 of 30 -- on `origin/main` 9c6434c1, with no branch involved. It cost a departure before it was
        # understood, because this phase runs only when a cut differs from main in one of `gate_tests()`'s own
        # four files (`gate.sh`, `test_gate_tree.py`, `deny-daily.sh`, `build.sh` -- `gate.sh:1039`), so a timing
        # assertion in here can sit unexercised for weeks and then red the one cut that touches them.
        # Its sibling at `shape` below already had this right.
        self.assertRegex(out, r"\n  lock exec +\d+  <- failed here")
        self.assertNotIn("lock wait", out, "no surface of this run names a wait that never happened")

    def test_a_lock_that_could_not_be_opened_is_not_reported_as_a_wait_either(self):
        # THE SECOND STATE THE OLD VERDICT CONFLATED, found by running the defect rather than reading the row:
        # the row's evidence was flock's 126, but every other way the locked part can fail to write its `began`
        # line read `gate: FAILED in lock wait` as well. A flock that ran and could not open the lock file is a
        # lock problem and is still not a wait, so it gets its own words -- and NOT the exec one's, because the
        # distinction a reader needs is which half of the system to go and look at.
        self.put(self.home / ".cargo" / "bin" / "flock",
                 '#!/bin/sh\necho "flock: cannot open lock file $2: Permission denied" >&2\nexit 1\n')
        rc, out, _ = self.gate()
        self.assertNotEqual(rc, 0, out)
        self.assertIn("the shared lock was not taken, so the tests and benches did not run", out)
        self.assertIn("gate: FAILED in lock not taken", self.verdict(out))
        self.assertNotIn("lock wait", out)
        self.assertNotIn("could not be executed", out, "flock ran; it is the lock it could not open")

    def test_a_phase_whose_name_is_true_keeps_it_byte_for_byte(self):
        # THE OTHER SIDE OF THE FIX, and the reason it is a variable of its own rather than phase_label. Every
        # phase that does not correct its own name must read exactly as it read before, because the verdict line
        # is what the fleet runner puts in front of a reader (host/run.sh greps `^gate: (ok|FAILED)`) and what
        # five assertions in scripts/test_keel_guard.py and five more here already hold. phase_label would NOT
        # have kept this: scrub_phase sets `scrub ok` and then runs its driver's tests, and suite() sets
        # `suite filtered` and then runs the suite, so reading phase_label on the failure path would have printed
        # `FAILED in scrub ok` and `FAILED in suite filtered` -- a new false sentence in two more states.
        self.put(self.root / "scripts" / "shape.sh", '#!/bin/sh\necho "shape: over"\nexit 1\n')
        rc, out, _ = self.gate()
        self.assertNotEqual(rc, 0, out)
        self.assertEqual("gate: FAILED in shape", self.verdict(out))
        self.assertRegex(out, r"\n  shape +\d+  <- failed here")

    def test_a_filtered_suite_that_fails_is_still_FAILED_in_suite(self):
        # THE CASE THAT RULED phase_label OUT, run rather than argued. suite() calls suite_filters, which sets
        # the label `suite filtered` for the table, and only THEN runs the suite: a verdict reading the label
        # would say `FAILED in suite filtered` here, which is not a phase and is not what the five existing
        # assertions on `gate: FAILED in <phase>` expect.
        self.stale_filter()
        rc, out, _ = self.gate(STUB_SUITE_RC="1")
        self.assertNotEqual(rc, 0, out)
        self.assertIn("suite filters: ACTIVE", out, "the label is live at the moment the gate dies")
        self.assertEqual("gate: FAILED in suite", self.verdict(out),
                         "the phase is `suite`; `suite filtered` is how a PASSING one is labelled in the table")


class GateJudged(unittest.TestCase):
    """scripts/gate-judged.sh: is the commit a gate judged the commit that is pushed (issue 14)."""

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        tmp = Path(self.tmp.name)
        self.env = {**os.environ, "HOME": str(tmp / "home"), "GIT_CONFIG_GLOBAL": "/dev/null",
                    "GIT_AUTHOR_NAME": "t", "GIT_AUTHOR_EMAIL": "t@example.invalid",
                    "GIT_COMMITTER_NAME": "t", "GIT_COMMITTER_EMAIL": "t@example.invalid"}
        self.remote = tmp / "remote.git"
        self.work = tmp / "work"
        self.git(tmp, "init", "-q", "--bare", "-b", "main", str(self.remote))
        self.git(tmp, "clone", "-q", str(self.remote), str(self.work))
        (self.work / "a.txt").write_text("one\n")
        self.git(self.work, "add", "-A")
        self.git(self.work, "commit", "-q", "-m", "one")
        self.git(self.work, "push", "-q", "origin", "HEAD:main")
        self.log = tmp / "gate.log"

    def git(self, cwd, *args):
        p = subprocess.run(["git", *args], cwd=cwd, env=self.env, capture_output=True, text=True)
        self.assertEqual(p.returncode, 0, p.stderr)
        return p.stdout.strip()

    def judge(self, line):
        self.log.write_text(("gate: ok\n" if line is None else f"gate: judged {line}\ngate: ok\n"))
        p = subprocess.run(["bash", str(HERE / "gate-judged.sh"), str(self.log), "origin", "main"], cwd=self.work,
                           env=self.env, capture_output=True, text=True)
        return p.returncode, p.stdout

    def test_the_commit_that_is_pushed_is_the_commit_judged(self):
        head = self.git(self.work, "rev-parse", "HEAD")
        rc, out = self.judge(f"commit {head}, tree clean")
        self.assertEqual((rc, out.split(":")[1].strip()), (0, "SAME"), out)

    def test_another_commit_pushed_is_not_the_one_judged(self):
        judged = self.git(self.work, "rev-parse", "HEAD")
        (self.work / "a.txt").write_text("two\n")
        self.git(self.work, "commit", "-q", "-am", "two")
        self.git(self.work, "push", "-q", "origin", "HEAD:main")
        rc, out = self.judge(f"commit {judged}, tree clean")
        self.assertEqual(rc, 1, out)
        self.assertIn("DIFFERENT", out)

    def test_a_judged_tree_with_edits_is_not_the_pushed_commit_even_at_the_same_sha(self):
        head = self.git(self.work, "rev-parse", "HEAD")
        rc, out = self.judge(f"commit {head}, tree edited beyond it (0123456789abcdef)")
        self.assertEqual(rc, 1, out)
        self.assertIn("edits beyond it", out)

    def test_a_log_that_names_no_commit_shows_nothing_either_way(self):
        rc, out = self.judge(None)
        self.assertEqual(rc, 2, out)
        self.assertIn("UNKNOWN", out)

    def test_a_remote_that_does_not_answer_shows_nothing_either_way(self):
        head = self.git(self.work, "rev-parse", "HEAD")
        self.log.write_text(f"gate: judged commit {head}, tree clean\n")
        p = subprocess.run(["bash", str(HERE / "gate-judged.sh"), str(self.log), "origin", "no-such-branch"],
                           cwd=self.work, env=self.env, capture_output=True, text=True)
        self.assertEqual(p.returncode, 2, p.stdout)


class DefaultSet(unittest.TestCase):
    """The default set is the full set (issue 14): the owner-journey test, which one host's filter once left out of a
    gate that said `ok` while `main` was red on it, runs everywhere the repository's own configuration is used."""

    def test_the_owner_journey_runs_in_the_default_set(self):
        src = (REPO / "crates/theseusd/tests/acceptance_journey.rs").read_text()
        head = src.split("fn the_owner_starts_asks_answers_joins_pauses_ends_and_finds_two_tasks()", 1)[0]
        attrs = head.rstrip().split("\n")[-3:]
        self.assertIn("#[test]", attrs)
        self.assertFalse([a for a in attrs if a.startswith("#[ignore")], f"the journey is ignored: {attrs}")

    def test_the_repositorys_nextest_config_filters_nothing_out_of_the_default_set(self):
        cfg = (REPO / ".config/nextest.toml").read_text()
        self.assertNotRegex(cfg, r"(?m)^\s*default-filter\s*=")


class SkipRegistry(unittest.TestCase):
    """Every place the gate stands a check down registers itself, or this reddens (theseus-4vsrz, B7).

    `gate: ok` read identically for a run that made every check and one that made most of them. The fix is a
    list the sites write into, and the hazard it brings is that the list is only as honest as its coverage: the
    first draft inferred the list from phase labels, exactly one site sets such a label, and so a lane gate
    under THESEUS_GATE_NO_BENCH=1 -- the normal lane gate -- reported one stand-down out of five and read as
    though that were all of them. A reporting fix that under-reports is a new instance of the defect it fixes.

    So the rule is checked, not trusted. These are static reads of scripts/gate.sh: they cost no gate run and
    they catch the case no passing run can, which is a stand-down nobody wired up.

    THE ONE PHASE DELIBERATELY NOT REGISTERED, and the reason is worth keeping. The gate's first phase -- the
    one that decides which copy of this script judges the tree -- returns early in four places, and NONE of
    them registers. Two are not stand-downs at all: under the `judge` word this copy IS the judge, and under
    the `own` word the first pass already ran it, so its work happened in the process above. The other two (no
    main to compare against; main's copy has no such phase yet) are real weakenings, and the runner that meets
    them says so itself, loudly, in its own log. And registering them is not free: scripts/keel-guard.py holds
    every line of gate.sh matching `keel|door` case-insensitively, each of those four conditions names the
    environment variable, and so every edit that would add a registration to them MODIFIES a held line and
    turns a free change into one needing the owner's signed acknowledgement. That is a real cost against a
    thin benefit, so it is written down here rather than paid. Anyone who wants to pay it should know what the
    bill is before they start.
    """

    GATE = (REPO / "scripts" / "gate.sh").read_text()

    # Lines that print this language but are the REPORTER, or prose about someone else's count, rather than a
    # place that stood a check down. Keyed by their text and not their line number: on 2026-11-10 a review of
    # this very patch cited six reader line numbers and five of the six had already moved.
    REPORTERS = {
        # The two verdict lines and the line under the phase table: where the list is printed.
        'echo "gate: ok (main\'s gate judged this tree)$(skipped_clause)"',
        'echo "gate: ok$(skipped_clause)"',
        'echo "gate: what this run did NOT do: $(skipped_list)"',
        "printf ' (skipped: %s)' \"$(skipped_list)\"",
        # The record that carries a locked-part stand-down across the lock.
        "printf 'skipped 0 %s\\n' \"$s\"",
        # nextest's own "skipped" count, which includes the #[ignore]d tests: prose about the suite's summary,
        # beside a filter whose stand-down is registered where it is detected (suite_filters, suite_applied).
        'echo "gate: the suite above ran under a default-filter (suite filters, above): its \\"skipped\\" count'
        ' includes the tests the filter excluded"',
    }

    # Lines that say a check did not happen AND RED THE GATE on the next statement. These need no registration:
    # the list exists so a GREEN cannot read as more complete than it was, and a run that ends `gate: FAILED`
    # claims no completeness at all. Kept separate from REPORTERS because the reason is different -- a reporter
    # prints the list, these end the run -- and a future line that lands here by mistake should have to argue for
    # itself. Add one only if the `exit` is unconditional and in the same block.
    REDS_THE_GATE = {
        'echo "gate: the generator test did not run once and pass (theseus-5epuo): the files below were not'
        ' regenerated from the Rust types"',
    }

    def functions(self):
        """{name: body} for gate.sh's top-level functions, which all open and close at column 0."""
        out, name, body = {}, None, []
        for line in self.GATE.split("\n"):
            m = re.match(r"^([A-Za-z_][A-Za-z_0-9]*)\(\) \{", line)
            if m:
                name, body = m[1], []
            elif line == "}" and name:
                out[name] = "\n".join(body)
                name = None
            elif name is not None:
                body.append(line)
        return out

    # `skip` as a command word: at the head of a line, or after a separator, a group opener, or a
    # `then`/`else`/`do`. The lookahead keeps the function's own definition (`skip() {`) and the
    # skipped_list/skipped_clause helpers out of it.
    #
    # THE GROUP OPENERS ARE NOT DECORATION. Without them this missed `… && { skip; return 0; }`, which is how
    # a one-line site is most naturally written, and the miss ran in both directions: the inventory below
    # stopped counting that site, and the rule above would have called it unregistered. Found by planting the
    # five defects these tests exist to catch and noticing that the fifth did not red.
    CALL = re.compile(r"(?:^|[;|&({]|\bthen|\belse|\bdo)[ \t]*skip(?=[ \t;]|$)", re.M)

    def registers(self, body):
        return self.CALL.search(body) is not None

    def test_every_place_that_says_it_skipped_registers_itself(self):
        # The rule: a line that TELLS a reader a check did not run must also tell the verdict line. Both halves
        # matter -- a phase that printed its stand-down and registered nothing is exactly what lifecycle and
        # jobs did, in the table, on every lane gate, for as long as the benches have been skippable.
        #
        # `did not run` IS IN THE VOCABULARY BECAUSE A SITE ESCAPED WITHOUT IT. The first version of this
        # pattern held only the word "skipped" and its neighbours, and on 2026-11-10 at 15:44 a self build
        # failed on a site that says "the shared lock was not taken, so the tests and benches did not run"
        # and registered nothing. A rule that reads as a rule about every stand-down, while matching only
        # the ones that use one word for it, is this row's own defect one level up: a guard that names SOME
        # of what it guards. There are exactly two lines in the vocabulary that this word adds; both are
        # accounted for, one by registering and one in REDS_THE_GATE.
        says = re.compile(r"\bskipped\b|\bSKIPPED\b|NOT scrubbed|NOT checked|floor: off|did not run")
        funcs = self.functions()
        unregistered = []
        for line in self.GATE.split("\n"):
            s = line.strip()
            if not s.startswith(("echo ", "printf ")) or not says.search(s):
                continue
            if s in self.REPORTERS or s in self.REDS_THE_GATE:
                continue
            owner = next((n for n, b in funcs.items() if line in b.split("\n")), None)
            if owner is None or not self.registers(funcs[owner]):
                unregistered.append(f"{owner or '(top level)'}: {s[:90]}")
        self.assertEqual(
            unregistered, [],
            "each of these says a check did not run, and nothing registers it, so the verdict line will claim "
            "a completeness the run did not have. Call `skip` at the site (no argument registers the running "
            "phase; a phrase for a partial one), or add the line to REPORTERS above with its reason:\n  "
            + "\n  ".join(unregistered))

    # WHERE THIS RULE'S REACH STOPS, written down rather than overstated. It asks whether the FUNCTION holding a
    # saying-line registers anything, not whether THAT LINE does. For eleven of the twelve sites the two are the
    # same question, because the function exists to run one check. `locked_checks` is the exception and holds two
    # unlike sites: it replays the locked part's `skipped` records (`skip "$name"`), and it has its own stand-down
    # when the lock was never taken. So the second passes this rule on the strength of the first, and would pass
    # it even if it registered nothing -- which is exactly the state the 15:44 build caught it in.
    #
    # The obvious tightening -- demand a `skip` call within N lines of the saying-line, or at the same indent in
    # the same block -- buys that one function at the price of a textual rule over bash layout that can red on a
    # legitimate site (one that registers at the top of its phase and prints later, which two of the twelve do).
    # So the site is held BEHAVIOURALLY instead, by GateTree's
    # test_a_gate_that_could_not_take_the_lock_says_the_suite_did_not_run, which fails the real gate.sh the real
    # way: a copy flock cannot exec. A behavioural test is the better instrument here anyway -- it holds the
    # verdict a reader actually sees, not the shape of the line that produces it.


    def test_a_helper_script_that_says_it_skipped_is_run_through_the_wrapper(self):
        # Three phases are scripts that decide for themselves whether they can run and say so on stdout,
        # exiting 0 either way: size-step.sh, recall-tests.sh, prompt-step.sh. The gate cannot tell from the
        # status, so it runs them through ran_or_skipped, which reads what they said. A fourth such script
        # wired in as a bare command would skip silently and this names it.
        funcs = self.functions()
        phases = re.findall(r"^ *(?:if .*; then +)?phase +(\"[^\"]+\"|'[^']+'|\S+) +(.*)$", self.GATE, re.M)
        missing = []
        for raw, command in phases:
            name = raw.strip("\"'")
            # One level of indirection: `phase size size_step` runs a function that runs the script.
            text = command + "\n" + funcs.get(command.split()[0], "")
            for script in re.findall(r"scripts/[A-Za-z0-9_.-]+\.(?:sh|py)", text):
                path = REPO / script
                if not path.exists():
                    continue
                if not re.search(rf"^ *echo \"{re.escape(name)}: skipped", path.read_text(), re.M):
                    continue
                invocation = next(l for l in text.split("\n") if script in l)
                if "ran_or_skipped" not in invocation:
                    missing.append(f"phase {name}: {script} says `{name}: skipped` and is run bare")
        self.assertEqual(
            missing, [],
            "a phase whose own script decides it cannot run must be invoked through ran_or_skipped, or its "
            "stand-down reaches the log and never the verdict:\n  " + "\n  ".join(missing))

    def test_a_stand_down_under_the_lock_is_carried_back_to_the_gate_above_it(self):
        # Five of the sites run in the locked part, which is another process: the two benches, the turn
        # bench's record, the size check and the suite's filter. They are most of what a lane gate stands
        # down, so a list that did not cross the lock would miss nearly everything this exists to report, and
        # it would do it silently -- the parent's array would simply be shorter. The channel is locked.rec.
        funcs = self.functions()
        self.assertRegex(funcs["save_part_record"], r"printf 'skipped 0 %s\\n'",
                         "the locked part must write its stand-downs into the record it hands back")
        self.assertRegex(funcs["read_part_record"], r"skipped\)\s*\n\s*skip \"\$name\"",
                         "the gate above must read them back into its own list")
        for site in ("lifecycle_bench", "jobs_bench", "turn_step", "herdr_bench", "size_step", "suite_filters"):
            self.assertTrue(self.registers(funcs[site]) or "ran_or_skipped" in funcs[site],
                            f"{site} runs under the lock and must register its stand-down")

    def test_the_clause_is_appended_to_both_verdict_lines_and_replaces_neither(self):
        # The patch this grew from gave one ready-to-paste line for "two call sites", and the two sites are not
        # the same string: one carries a parenthetical that a test asserts verbatim and that the fleet runner
        # greps the log for, as its check that a tree which changed this script was not judged by main's copy
        # alone. Pasting the line at both reddened that test and switched that check off; it would have passed
        # every gate. So both sites keep every word they had, and the clause goes after it.
        self.assertIn('echo "gate: ok (main\'s gate judged this tree)$(skipped_clause)"', self.GATE)
        self.assertIn('echo "gate: ok$(skipped_clause)"', self.GATE)
        self.assertEqual(self.GATE.count("skipped_clause)"), 2, "two verdict lines carry the clause")

    def test_the_registered_sites_are_the_ones_this_test_knows_about(self):
        # The inventory, so that a reader of this file has the whole list in one place and an author who adds a
        # site is made to write it down here. It fails in both directions on purpose.
        expected = {
            "deny_check": 1,          # no advisory database: bans, licences and sources only
            "disk_floor": 1,          # THESEUS_GATE_MIN_FREE_GB=0
            "gate_tests": 1,          # this tree's gate.sh and tests are main's
            "herdr_bench": 1,         # THESEUS_GATE_NO_BENCH=1
            "jobs_bench": 1,          # THESEUS_GATE_NO_BENCH=1
            "keel_tests": 1,          # the guard and its suite are the base's
            "lifecycle_bench": 1,     # THESEUS_GATE_NO_BENCH=1
            "ran_or_skipped": 1,      # whatever the wrapped script said of itself
            "real_daemon_tests": 1,   # no verified binaries for the measuring-kit cases
            "script_tests": 1,        # scripts/tests matched no test at all (a failure there is a `warn`, not a stand-down)
            "scrub_added": 3,         # the flag; no scrubber on the host; nothing added to scan
            "suite_applied": 1,       # nextest says it applied a default-filter
            "suite_filters": 1,       # the banner says one is active
            # The only site whose words come from OUTSIDE the gate. A self build runs below a view that grants
            # it a pty, device nodes and the calls that build a sandbox, so the suite's own subjects can be
            # tested rather than left out; the launcher is the one thing that knows what that view still
            # withholds, and it says so in THESEUS_VIEW_WITHHELD. The gate registers it like any other
            # stand-down, so it reaches the verdict and not only the log. Unset for a lane gate, which
            # registers nothing here (theseus-1eemp).
            "summary": 1,             # THESEUS_VIEW_WITHHELD: what a self build's view withholds
            "turn_step": 1,           # the burst and the history entry, not the bench
            # Not a site: the replay of a part's own registrations, read back from its record.
            "read_part_record": 1,
            # The only one that is not a check standing itself down: the lock was never taken, so the suite and the
            # benches never ran and no site inside them was reached.
            "locked_checks": 1,
        }
        found = {n: len(self.CALL.findall(b)) for n, b in self.functions().items() if self.registers(b)}
        self.assertEqual(found, expected,
                         "a site was added, removed or moved: update this inventory and say what the site is")


class FailureState(unittest.TestCase):
    """Every surface that names the state a gate stopped in reads it from one place (theseus-rq78r, B7).

    `locked_checks` names its phase `lock wait` before the flock, because that is what it is about to do. When
    the flock could not exec the locked part at all the gate still ended `gate: FAILED in lock wait`, with a
    table reading `lock wait 0  <- failed here` for a run that never waited, so an exec failure, a lock that
    could not be opened and a real wait all read alike and the one-word verdict sent the next reader to the
    wrong half of the system. The fix is phase_failed_as, which a site sets when it knows its phase's own name
    would say something untrue, and which every FAILURE surface reads with phase_now as its fallback.

    These are static reads, like SkipRegistry's above, and they exist for the case no passing run can catch: a
    surface added later that prints bare phase_now, which would quietly put the false sentence back in one place
    while the other places stayed honest. `${phase_label:-$phase_now}` is a different thing and stays: that is
    how a phase that PASSED is named in the table, and it is live at moments the gate can still die (`scrub ok`
    before the scrubber's own tests, `suite filtered` before the suite), which is exactly why the failure
    surface has a variable of its own instead of reusing it.
    """

    GATE = (REPO / "scripts" / "gate.sh").read_text()

    # The expression a failure surface must read, in either of its two forms: the clause-printing helper (for the
    # verdict and the abort, which carry ` in <state>`), or the bare expansion (for the table row, the times row
    # and the record the locked part leaves its caller, which carry the state alone).
    READS_IT = ("failed_in", "${phase_failed_as:-$phase_now}", '"$failed_as"', "${failed_as// /_}")

    # Says ABORTED and names no phase at all: it names the PATH in the tree that changed under the run, which is
    # the whole content of that message, and the abort line that does carry the state is the one in on_exit.
    NOT_A_STATE = 'echo "gate: ABORTED, THE TREE MOVED ($where): this is NOT a test failure and no verdict on the code"'

    def lines_naming_a_failures_state(self):
        """gate.sh's lines that print or record WHERE a run stopped, by the text that makes them one."""
        marks = ("gate: FAILED", "gate: ABORTED", "<- failed here", ",failed\\n", "'failed %s %s\\n'")
        return [t.strip() for t in self.GATE.split("\n")
                if any(m in t for m in marks) and not t.strip().startswith("#")
                and t.strip() != self.NOT_A_STATE]

    def test_the_surfaces_exist_and_are_all_accounted_for(self):
        # Six: two verdict lines, the abort, the table's row, the times row, and the locked part's record. If this
        # number moves, a surface was added or removed and the test below is the one that matters.
        found = self.lines_naming_a_failures_state()
        self.assertEqual(len(found), 6, f"the surfaces that name a failure's state: {found}")
        self.assertIn(self.NOT_A_STATE, self.GATE, "the excluded line is still there and still spelled this way")

    def test_no_surface_reads_bare_phase_now(self):
        for line in self.lines_naming_a_failures_state():
            self.assertTrue(any(r in line for r in self.READS_IT),
                            f"this names where a run stopped and must read phase_failed_as first: {line}")
            self.assertNotIn("${phase_now:+", line, f"the bare phase name is the defect: {line}")

    def test_the_variable_is_cleared_for_every_phase(self):
        # A correction that leaked into the next phase would be a new false sentence, so phase() clears it beside
        # phase_label, and nothing else in the file assigns it except the one site that knows.
        self.assertIn("  phase_label=\"\"\n  phase_failed_as=\"\"\n", self.GATE)
        sets = [t.strip() for t in self.GATE.split("\n")
                if "phase_failed_as=" in t and not t.strip().startswith("#")]
        self.assertEqual(sets, ['phase_failed_as=""', 'phase_failed_as=""',
                                'phase_failed_as="lock exec"', '*) phase_failed_as="lock not taken" ;;'],
                         "the declaration, phase()'s reset, and the one site that corrects its phase's name")


# A stand-in cargo for deny-daily.sh: logs its argv and keeps a copy of the --config file it is given (the script deletes it).
DENY_CARGO = r"""#!/usr/bin/env bash
echo "$*" >>"$STUB_CALLS"
while [ $# -gt 0 ]; do
  if [ "$1" = --config ]; then cp "$2" "$STUB_CONFIG_COPY.$(wc -l <"$STUB_CALLS" | tr -d ' ')"; fi
  shift
done
exit 0
"""


class DenyDaily(unittest.TestCase):
    """scripts/deny-daily.sh is the half of the deny contract that must never touch the gate's database."""

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        tmp = Path(self.tmp.name)
        self.home, self.repo = tmp / "home", tmp / "repo"
        bin_dir = self.home / ".cargo" / "bin"
        bin_dir.mkdir(parents=True)
        (bin_dir / "bd").write_text("#!/bin/sh\nexit 0\n")
        (bin_dir / "bd").chmod(0o755)
        (tmp / "cargo").write_text(DENY_CARGO)
        (tmp / "cargo").chmod(0o755)
        self.repo.mkdir()
        self.calls = tmp / "calls.log"
        self.env = {**os.environ, "HOME": str(self.home), "GIT_CONFIG_GLOBAL": "/dev/null", "GIT_AUTHOR_NAME": "t",
                    "GIT_AUTHOR_EMAIL": "", "GIT_COMMITTER_NAME": "t", "GIT_COMMITTER_EMAIL": "",
                    "THESEUS_REPO": str(self.repo), "THESEUS_CARGO": str(tmp / "cargo"), "THESEUS_DENY_DRY_RUN": "1",
                    "THESEUS_DENY_DB": str(tmp / "daily-db"), "THESEUS_DENY_LOG": str(tmp / "daily.log"),
                    "STUB_CALLS": str(self.calls), "STUB_CONFIG_COPY": str(tmp / "cfg"), "TMPDIR": str(tmp)}
        self.tmp_path = tmp

    def repo_with(self, deny_toml):
        (self.repo / "deny.toml").write_text(deny_toml)
        for args in (("init", "-q", "-b", "main"), ("add", "-A"), ("commit", "-q", "-m", "x")):
            p = run(["git", *args], self.repo, self.env)
            self.assertEqual(p.returncode, 0, p.stderr)

    def deny_daily(self):
        p = run(["bash", str(HERE / "deny-daily.sh")], self.repo, self.env)
        calls = self.calls.read_text().splitlines() if self.calls.exists() else []
        return p.returncode, p.stdout + p.stderr, calls

    def test_the_real_deny_toml_gets_the_jobs_own_database_and_both_calls_carry_the_config(self):
        self.repo_with((REPO / "deny.toml").read_text())
        rc, out, calls = self.deny_daily()
        self.assertEqual(rc, 0, out)
        self.assertEqual(len(calls), 2, calls)
        for c in calls:
            self.assertIn("--config", c)
        self.assertIn(" fetch db index", calls[0])
        self.assertTrue(calls[1].endswith(" check"), calls)
        db = str(self.tmp_path / "daily-db")
        for n in (1, 2):
            lines = (self.tmp_path / f"cfg.{n}").read_text().splitlines()
            at = lines.index("[advisories]")
            self.assertEqual(lines[at + 1], f'db-path = "{db}"', "db-path sits directly under [advisories]")
        self.assertFalse((self.home / ".cargo" / "advisory-dbs").exists(), "the gate's database was never created")

    def test_a_deny_toml_without_an_advisories_table_stops_with_exit_3_and_calls_nothing(self):
        self.repo_with('[licenses]\nallow = ["MIT"]\n')
        rc, out, calls = self.deny_daily()
        self.assertEqual(rc, 3, out)
        self.assertIn("has no [advisories] table", out)
        self.assertEqual(calls, [])


# A stand-in cargo for build.sh: makes target/<profile>/theseusd (7 bytes) and, when STUB_BUILD_MOVE is set, edits a tracked file.
BUILD_CARGO = r"""#!/usr/bin/env bash
mkdir -p target/release
printf 'daemon\n' >target/release/theseusd
[ ! -f crates/theseusd/cockpit/dist/index.html ] || : >target/release/cockpit-seen
[ -z "${STUB_BUILD_MOVE:-}" ] || echo "edited during the build" >>notes.txt
exit 0
"""

# Stand-ins for node and npm, which build.sh runs before cargo (the self install shipped a theseusd with no cockpit,
# 2026-12-01). `npm run build` writes crates/theseusd/cockpit/dist/index.html, from cockpit/, unless STUB_NPM_NO_DIST is
# set; STUB_NPM_FAIL says which step fails: "offline" (only `npm ci --offline`), "ci" (every `npm ci`) or "build". Each
# call is one line of $STUB_NPM_LOG.
BUILD_NODE = "#!/usr/bin/env bash\necho v24.18.0\n"
BUILD_NPM = r"""#!/usr/bin/env bash
echo "$*" >>"${STUB_NPM_LOG:-/dev/null}"
case "$1" in
  -v | --version) echo 11.21.1 ;;
  ci)
    case " $* " in *" --offline "*) [ "${STUB_NPM_FAIL:-}" != offline ] || { echo "npm error code ENOTCACHED" >&2; exit 1; } ;; esac
    [ "${STUB_NPM_FAIL:-}" != ci ] || { echo "npm error package.json and the lock file are not in sync" >&2; exit 1; }
    ;;
  run)
    [ "${STUB_NPM_FAIL:-}" != build ] || { echo "vite: the build failed" >&2; exit 1; }
    [ -n "${STUB_NPM_NO_DIST:-}" ] || { mkdir -p ../crates/theseusd/cockpit/dist && echo "<!doctype html>" >../crates/theseusd/cockpit/dist/index.html; }
    ;;
esac
exit 0
"""


class BuildStamp(unittest.TestCase):
    """build.sh stamps the tree it started from, and says so when the tree moved under the build."""

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        tmp = Path(self.tmp.name)
        self.home, self.root = tmp / "home", tmp / "tree"
        bin_dir = self.home / ".cargo" / "bin"
        bin_dir.mkdir(parents=True)
        for name, text in (("cargo", BUILD_CARGO), ("node", BUILD_NODE), ("npm", BUILD_NPM)):
            (bin_dir / name).write_text(text)
            (bin_dir / name).chmod(0o755)
        (self.root / "scripts").mkdir(parents=True)
        for name in ("build.sh", "tree-stamp.sh"):
            (self.root / "scripts" / name).write_text((HERE / name).read_text())
            (self.root / "scripts" / name).chmod(0o755)
        (self.root / "scripts" / "discard-eh-frame.ld").write_text("")
        (self.root / "cockpit").mkdir()
        (self.root / "cockpit" / "package.json").write_text("{}\n")
        (self.root / "notes.txt").write_text("a tracked file\n")
        (self.root / ".gitignore").write_text("target\ndist\n")
        self.env = {k: v for k, v in os.environ.items() if k not in ("CARGO_TARGET_DIR", "CARGO_HOME", "SOURCE_DATE_EPOCH")}
        self.env.update({"HOME": str(self.home), "GIT_CONFIG_GLOBAL": "/dev/null", "GIT_AUTHOR_NAME": "t",
                         "GIT_AUTHOR_EMAIL": "", "GIT_COMMITTER_NAME": "t", "GIT_COMMITTER_EMAIL": ""})
        for args in (("init", "-q", "-b", "main"), ("add", "-A"), ("commit", "-q", "-m", "x")):
            self.assertEqual(run(["git", *args], self.root, self.env).returncode, 0)

    def build(self, **env):
        return run(["bash", "scripts/build.sh"], self.root, {**self.env, **env})

    def test_a_tree_that_moved_during_the_build_gets_no_stamp_and_both_identities_are_printed(self):
        stamp = self.root / "target" / "release" / ".theseus-build-stamp"
        stamp.parent.mkdir(parents=True)
        stamp.write_text("an old stamp\n")
        head = run(["git", "rev-parse", "HEAD"], self.root, self.env).stdout.strip()
        p = self.build(STUB_BUILD_MOVE="1")
        self.assertNotEqual(p.returncode, 0, p.stdout + p.stderr)
        self.assertFalse(stamp.exists(), "no stamp, and the old one is removed")
        self.assertIn(f"before: {head} clean", p.stderr)
        self.assertRegex(p.stderr, r"after:  " + head + r" [0-9a-f]{16}")

    def test_an_unmoved_tree_is_stamped_with_its_before_identity_and_the_byte_count(self):
        head = run(["git", "rev-parse", "HEAD"], self.root, self.env).stdout.strip()
        p = self.build()
        self.assertEqual(p.returncode, 0, p.stdout + p.stderr)
        stamp = (self.root / "target" / "release" / ".theseus-build-stamp").read_text()
        self.assertEqual(stamp, f"{head} clean 7\n")

    def test_a_release_build_records_its_sizes_outside_the_tree_and_a_record_that_fails_fails_nothing(self):
        (self.root / "scripts" / "stats.py").write_text((HERE / "stats.py").read_text())
        (self.root / "crates").mkdir()
        for args in (("add", "-A"), ("commit", "-q", "-m", "counter")):
            self.assertEqual(run(["git", *args], self.root, self.env).returncode, 0)
        head = run(["git", "rev-parse", "HEAD"], self.root, self.env).stdout.strip()
        p = self.build()
        self.assertEqual(p.returncode, 0, p.stdout + p.stderr)
        record = self.home / ".cache" / "theseus" / "stats-sizes.md"
        self.assertIn(f"From the `release` build of {head[:8]} ", record.read_text())
        self.assertEqual(run(["git", "status", "--porcelain"], self.root, self.env).stdout, "", "nothing in the tree")
        # A record that cannot be written (its directory is a file) fails nothing, and says so.
        p = self.build(THESEUS_STATS_SIZES=str(self.root / "notes.txt" / "sizes.md"))
        self.assertEqual(p.returncode, 0, p.stdout + p.stderr)
        self.assertIn("build: the sizes were not recorded", p.stderr)

    def test_a_record_that_fails_is_one_line_of_the_build(self):
        (self.root / "scripts" / "stats.py").write_text((HERE / "stats.py").read_text())
        (self.root / "crates").mkdir()
        for args in (("add", "-A"), ("commit", "-q", "-m", "counter")):
            self.assertEqual(run(["git", *args], self.root, self.env).returncode, 0)
        ok = self.build()
        self.assertEqual(ok.returncode, 0, ok.stdout + ok.stderr)
        # The record's directory is a file: the record fails, and all the build says of it is one line.
        p = self.build(THESEUS_STATS_SIZES=str(self.root / "notes.txt" / "sizes.md"))
        self.assertEqual(p.returncode, 0, p.stdout + p.stderr)
        said = [line for line in (p.stdout + p.stderr).splitlines() if line not in (ok.stdout + ok.stderr).splitlines()]
        self.assertEqual(len(said), 1, said)
        self.assertTrue(said[0].startswith("build: the sizes were not recorded for STATS.md"), said)

    # The cockpit, before cargo (the self install shipped a theseusd with no cockpit, 2026-12-01).

    def npm_calls(self):
        """What build.sh asked npm to do, less the `npm -v` its banner prints."""
        log = self.root.parent / "npm.log"
        return [c for c in log.read_text().splitlines() if c != "-v"] if log.exists() else []

    def test_the_cockpit_is_built_before_cargo_runs_and_cargo_finds_it(self):
        p = self.build(STUB_NPM_LOG=str(self.root.parent / "npm.log"))
        self.assertEqual(p.returncode, 0, p.stdout + p.stderr)
        self.assertEqual(self.npm_calls(), ["ci --offline --no-audit --no-fund", "run -s build"])
        self.assertTrue((self.root / "target" / "release" / "cockpit-seen").exists(), "cargo ran with no cockpit/dist")
        self.assertEqual(run(["git", "status", "--porcelain"], self.root, self.env).stdout, "", "nothing in the tree")
        self.assertIn("build: the cockpit is built: crates/theseusd/cockpit/dist/index.html", p.stdout)

    def test_npm_ci_asks_the_cache_first_and_the_network_second_and_both_failing_stops_the_build(self):
        log = str(self.root.parent / "npm.log")
        p = self.build(STUB_NPM_LOG=log, STUB_NPM_FAIL="offline")
        self.assertEqual(p.returncode, 0, p.stdout + p.stderr)
        self.assertEqual(self.npm_calls(), ["ci --offline --no-audit --no-fund", "ci --no-audit --no-fund", "run -s build"])
        shutil.rmtree(self.root / "target")
        p = self.build(STUB_NPM_FAIL="ci")
        self.assertNotEqual(p.returncode, 0, p.stdout + p.stderr)
        self.assertIn("`npm ci` failed in cockpit/", p.stderr)
        self.assertIn("npm error package.json and the lock file are not in sync", p.stderr)
        self.assertIn("stopped before cargo", p.stderr)
        self.assertFalse((self.root / "target").exists(), "cargo ran after a failed npm ci")

    def test_a_build_with_no_node_or_npm_on_path_stops_before_cargo_and_says_so(self):
        # A directory of links to what build.sh needs and nothing else, so no host's own node or npm is on the PATH.
        tools = self.root.parent / "tools"
        tools.mkdir()
        for tool in ("bash", "dirname", "mktemp", "tail", "sed", "rm", "git", "cut", "sha256sum", "stat", "xargs", "head", "tr", "cat"):
            if shutil.which(tool):
                (tools / tool).symlink_to(shutil.which(tool))
        bin_dir = self.home / ".cargo" / "bin"
        (bin_dir / "npm").unlink()
        (bin_dir / "node").unlink()
        p = self.build(PATH=str(tools))
        self.assertNotEqual(p.returncode, 0, p.stdout + p.stderr)
        self.assertIn("PATH has no node and npm", p.stderr)
        self.assertIn(f"PATH={bin_dir}:{tools}", p.stderr)
        self.assertIn("NODE_PIN", p.stderr)
        self.assertIn("stopped before cargo", p.stderr)
        self.assertFalse((self.root / "target").exists(), "cargo ran with no npm")
        (bin_dir / "node").write_text(BUILD_NODE)
        (bin_dir / "node").chmod(0o755)
        p = self.build(PATH=str(tools))
        self.assertNotEqual(p.returncode, 0, p.stdout + p.stderr)
        self.assertIn("PATH has no npm (", p.stderr)
        self.assertFalse((self.root / "target").exists(), "cargo ran with no npm")

    def test_a_cockpit_build_that_fails_or_leaves_no_index_html_stops_before_cargo(self):
        p = self.build(STUB_NPM_FAIL="build")
        self.assertNotEqual(p.returncode, 0, p.stdout + p.stderr)
        self.assertIn("`npm run build` failed in cockpit/", p.stderr)
        self.assertIn("vite: the build failed", p.stderr)
        self.assertFalse((self.root / "target").exists(), "cargo ran after a failed cockpit build")
        p = self.build(STUB_NPM_NO_DIST="1")
        self.assertNotEqual(p.returncode, 0, p.stdout + p.stderr)
        self.assertIn("crates/theseusd/cockpit/dist/index.html, the shell theseusd embeds, is not there", p.stderr)
        self.assertIn("stopped before cargo", p.stderr)
        self.assertFalse((self.root / "target").exists(), "cargo ran with no cockpit/dist")


if __name__ == "__main__":
    unittest.main()

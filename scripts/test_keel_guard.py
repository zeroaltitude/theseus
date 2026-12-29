"""The keel guard's planted-erosion suite (theseus-pw1q.1): each case builds a throwaway git repository, commits a
base and a head, and runs scripts/keel-guard.py over the range. Standard library only; the gate's keel step runs it
(`python3 -m unittest scripts/test_keel_guard.py`). The signed cases make throwaway keys in the case's own GNUPGHOME,
and are skipped, saying so, where there is no gpg.
"""

import importlib.util
import os
import re
import shutil
import subprocess
import tempfile
import textwrap
import unittest
from pathlib import Path

GUARD = Path(__file__).resolve().parent / "keel-guard.py"

LIB = """\
pub fn add(a: u32, b: u32) -> u32 {
    a + b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adding_two_numbers_sums_them() {
        let n = add(2, 3);
        assert_eq!(n, 5);
        assert!(n > 4, "a sum is no smaller than a part");
    }

    #[tokio::test]
    async fn a_zero_changes_nothing() {
        assert_eq!(add(7, 0), 7);
    }

    fn helper() -> u32 {
        3
    }
}
"""

LIFECYCLE = """\
pub fn budget_ms(phase: &str, sessions: u64) -> Option<f64> {
    let cold = 50.0 + 200.0 * sessions.min(10_000) as f64 / 10_000.0;
    match phase {
        "cold" | "vault" => Some(cold),
        "shutdown" => Some(100.0),
        "cancel" => Some(100.0),
        _ => None,
    }
}

pub fn margin_ms(phase: &str) -> f64 {
    match phase {
        "cold" | "vault" => 7.0,
        "shutdown" => 4.0,
        _ => 0.0,
    }
}

pub const CANCEL_FRAMES: usize = 2;
"""

FIRST_REQUEST = """\
/// The most tokens a cli or task place's first request may be, as sent.
pub const CLI_TASK_TOKENS: u64 = 8_000;
/// The most in the owner's DM place.
pub const DM_TOKENS: u64 = 15_000;
pub const CHANNEL_TOKENS: u64 = 7_900;
pub const HEADLESS_TOKENS: u64 = 8_600;
"""

BENCH = """\
[model]
max_loops = 200                         # set by the adapter
max_loops_mode = "end"

[kernel]
spend_limit_usd = 2.0
spend_limit_mode = "ask"
"""

LONG = """\
# Rust files over 2,500 lines.
crates/demo/src/big.rs 3000 the demo's big file
crates/demo/src/huge.rs 2600 another
"""

NEXTEST = """\
[profile.default]
test-threads = 8
slow-timeout = { period = "60s", terminate-after = 2 }
leak-timeout = "500ms"
"""

PYTEST = """\
import unittest


class Drive(unittest.TestCase):
    def test_a_trial_ends_at_its_limit(self):
        self.assertEqual(1 + 1, 2)
        self.assertLess(len("ab"), 3)
        assert True
"""

TIMING = """\
#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    #[test]
    fn a_start_is_quick() {
        let t = Instant::now();
        let took = t.elapsed();
        assert!(took < Duration::from_millis(50), "a start took {took:?}");
        assert_eq!(took.as_secs(), 0);
        assert_eq!(took.is_zero(), false);
    }
}
"""

LIMITS = """\
/// `[kernel] spend_limit_usd`'s default.
pub(super) fn default_spend_limit_usd() -> f64 {
    100.0
}

pub const CAP_USD: f64 = 5.0;
pub const LAMBDA_USD_PER_GB_SECOND: f64 = 0.000_016_666_7;
"""

COCKPIT = """\
// The ring's tests, run by `npm test`.
import { describe, test } from 'node:test'
import assert from 'node:assert/strict'

test('the ring fades within a second', () => {
  assert.ok(RING_S > 0 && RING_S <= 1, `it fades: ${RING_S} s`)
  assert.equal(depthOf(379, false), 'fleet')
})

describe('the sea', () => {
  test("it shows at fleet depth only", () => {
    assert.match(RING_VERT, /fleet/)
    assert.ok(code(RING_VERT).length > 3) // a few lines (at least)
  })
})
"""

CI = """\
name: ci
on:
  push:
    branches: [main]
jobs:
  check:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
      - name: the cockpit
        run: cd cockpit && npm ci && npm run lint && npm test && npm run build
      - run: cargo clippy --workspace --all-targets -q -- -D warnings
      - uses: EmbarkStudios/cargo-deny-action@v2
        with:
          command: check licenses sources bans
"""

# A test file whose tests share a wait guard that is NOT itself a test (theseus-4vsrz): the `until_*`/`wait_for*`
# shape, six copies of which live under crates/ as `until_judged`. The helper's bound IS the timeout of both tests
# below, so raising it is the same erosion as raising one inside a test.
WAITS = """\
use std::time::{Duration, Instant};

/// Wait until `n` rows are recorded.
async fn until_rows(n: usize) -> usize {
    let t0 = Instant::now();
    loop {
        let rows = rows_now();
        if rows >= n {
            return rows;
        }
        assert!(t0.elapsed() < Duration::from_secs(20), "{rows} of {n} rows");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn rows_now() -> usize {
    2
}

#[tokio::test]
async fn two_rows_are_recorded() {
    assert_eq!(until_rows(2).await, 2);
}

#[tokio::test]
async fn a_row_count_never_falls() {
    assert!(until_rows(1).await >= 1);
}
"""

# The same shape in ordinary daemon code: no test attribute, no test module, not a test path. Raising this is a
# behaviour change for the daemon, which is a different question from eroding a test, so the guard stays silent.
RETRY = """\
use std::time::{Duration, Instant};

pub fn wait_for_ready(mut f: impl FnMut() -> bool) {
    let t0 = Instant::now();
    while !f() {
        assert!(t0.elapsed() < Duration::from_secs(20), "never ready");
        std::thread::sleep(Duration::from_millis(10));
    }
}
"""

# A wait guard under a NESTED test directory (theseus-4vsrz, C2 of the review): TEST_FILE's `tests/[^/]+\.rs$`
# alternative cannot match a path with a `/` inside that slot, so a file like `crates/theseusd/tests/common/
# fixture.rs` was invisible to `wait_helper_here` even though it sits under a `tests/` directory just as plainly
# as `crates/demo/src/tests_waits.rs` above. This is that real file's shape: a generic `wait` with no test
# attribute and no test-module ancestor, whose only test-ness is its path.
NESTED_WAIT = """\
use std::time::{Duration, Instant};

pub fn wait<T>(what: &str, mut f: impl FnMut() -> Option<T>) -> T {
    let t0 = Instant::now();
    loop {
        if let Some(v) = f() {
            return v;
        }
        assert!(t0.elapsed() < Duration::from_secs(40), "no {what} in 40 s");
    }
}
"""

BASE = {
    "crates/demo/src/lib.rs": LIB,
    "crates/demo/src/tests_waits.rs": WAITS,
    "crates/demo/src/retry.rs": RETRY,
    "crates/demo/tests/common/fixture.rs": NESTED_WAIT,
    "crates/theseus-core/src/config/limits.rs": LIMITS,
    "cockpit/test/ring.test.ts": COCKPIT,
    ".github/workflows/ci.yml": CI,
    "crates/demo/src/timing.rs": TIMING,
    "crates/theseus-sim/src/lifecycle.rs": LIFECYCLE,
    "crates/theseus-sim/src/lifecycle/surfaces.rs": "pub const BUDGET_MS: f64 = 50.0;\n",
    "crates/theseus-sim/src/perf.rs": "pub const BATCH_OVER_ONE_CALL_MS: f64 = 300.0;\n",
    "crates/theseus-core/src/first_request.rs": FIRST_REQUEST,
    "bench/theseus-bench.toml": BENCH,
    "scripts/long-files.txt": LONG,
    "scripts/shape.sh": "#!/usr/bin/env bash\nlimit=2500\n",
    ".config/nextest.toml": NEXTEST,
    "bench/recall/test_drive.py": PYTEST,
    "Cargo.toml": '[workspace.lints.clippy]\ntoo_many_lines = "warn"\n',
    "crates/theseus-core/config/theseus.example.toml":
        "[kernel]\nspend_limit_usd = 100.0\ndaily_spend_ceiling_usd = 200.0\n\n# [memory]\n"
        "# synth_limit_usd_per_day = 0.50\n",
}


def sub(text, old, new):
    assert old in text, old
    return text.replace(old, new, 1)


class Repo:
    def __init__(self, root, gnupg=None):
        self.root = Path(root)
        self.env = {
            **os.environ,
            "GIT_CONFIG_GLOBAL": os.devnull,
            "GIT_CONFIG_NOSYSTEM": "1",
            "GIT_AUTHOR_NAME": "Wren Fixture",
            "GIT_AUTHOR_EMAIL": "wren@example.invalid",
            "GIT_COMMITTER_NAME": "Wren Fixture",
            "GIT_COMMITTER_EMAIL": "wren@example.invalid",
        }
        self.env.pop("THESEUS_KEEL_BASE", None)
        self.env.pop("THESEUS_KEEL_PRESSED", None)
        if gnupg:
            self.env["GNUPGHOME"] = gnupg
        self.git("init", "-q", "-b", "main")

    def git(self, *args):
        return subprocess.run(["git", *args], cwd=self.root, env=self.env, check=True, capture_output=True,
                              text=True).stdout

    def write(self, files):
        for path, text in files.items():
            p = self.root / path
            if text is None:
                p.unlink()
                continue
            p.parent.mkdir(parents=True, exist_ok=True)
            p.write_text(text)

    def commit(self, files, message="change", sign=None):
        self.write(files)
        self.git("add", "-A")
        args = ["commit", "-q", "--allow-empty", "-m", message]
        if sign:
            args = ["-c", f"user.signingkey={sign}", *args, "-S"]
        self.git(*args)

    def guard(self, *args):
        p = subprocess.run(["python3", str(GUARD), *args], cwd=self.root, env=self.env, capture_output=True,
                           text=True)
        return p.returncode, p.stdout + p.stderr


class Case(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.mkdtemp(prefix="keel-")
        self.repo = Repo(self.dir)
        self.repo.commit(dict(BASE), "base")
        self.repo.git("checkout", "-q", "-b", "lane")

    def tearDown(self):
        shutil.rmtree(self.dir, ignore_errors=True)

    def head(self, files, message="the lane's change"):
        base = dict(BASE)
        self.repo.commit({k: v for k, v in files.items()}, message)
        return base

    def findings(self, *args):
        code, out = self.repo.guard(*args)
        self.assertIn(code, (0, 1), out)
        return code, out

    def assertCaught(self, rule, path, files):
        self.head(files)
        code, out = self.findings()
        self.assertEqual(code, 1, out)
        self.assertRegex(out, rf"{path}:\d+: {rule}: ", out)
        self.assertIn(f"Keel: {rule} {path}", out)

    def assertNamed(self, what, path, files):
        """A test changed: named for the reviewer by its place, and no finding."""
        self.head(files)
        code, out = self.findings()
        self.assertEqual(code, 0, out)
        self.assertRegex(out, rf"(?m)^keel: test: {re.escape(path)}:\d+: {what}: \S", out)
        return out

    def assertClean(self, files):
        self.head(files)
        code, out = self.findings()
        self.assertEqual(code, 0, out)
        self.assertIn("keel: ok", out)


class Erosions(Case):
    def test_a_slow_timeout_line_deleted(self):
        self.assertCaught("ceiling-raised", ".config/nextest.toml", {".config/nextest.toml": sub(
            NEXTEST, 'slow-timeout = { period = "60s", terminate-after = 2 }\n', "")})

    def test_the_default_profile_deleted(self):
        self.assertCaught("ceiling-raised", ".config/nextest.toml", {".config/nextest.toml": "# no profiles\n"})

    def test_the_nextest_config_deleted(self):
        self.assertCaught("ceiling-raised", ".config/nextest.toml", {".config/nextest.toml": None})

    def test_terminate_after_dropped_from_a_surviving_table_is_reported_once(self):
        self.head({".config/nextest.toml": sub(NEXTEST, ', terminate-after = 2', "")})
        code, out = self.findings()
        self.assertEqual(code, 1, out)
        self.assertEqual(len(re.findall(r"\.config/nextest\.toml:\d+: ceiling-raised", out)), 1, out)

    def test_git_confinement_requires_the_owner(self):
        path = "crates/theseus-core/src/rsi/tree_git.rs"
        self.assertCaught("keel-file", path, {path: "pub fn confined() {}\n"})

    """The eight the brief names, and the rest of the rules, each caught by name."""

    def test_a_deleted_test(self):
        lib = sub(LIB, "    #[tokio::test]\n    async fn a_zero_changes_nothing() {\n"
                       "        assert_eq!(add(7, 0), 7);\n    }\n\n", "")
        self.assertNamed("test-removed", "crates/demo/src/lib.rs", {"crates/demo/src/lib.rs": lib})

    def test_an_ignore_added(self):
        lib = sub(LIB, "    #[test]\n    fn adding", "    #[test]\n    #[ignore = \"flaky\"]\n    fn adding")
        self.assertNamed("test-changed", "crates/demo/src/lib.rs", {"crates/demo/src/lib.rs": lib})

    def test_an_assertion_deleted(self):
        lib = sub(LIB, '        assert!(n > 4, "a sum is no smaller than a part");\n', "")
        self.assertNamed("test-changed", "crates/demo/src/lib.rs", {"crates/demo/src/lib.rs": lib})

    def test_an_allow_added_in_code_is_the_reviewer_s_to_see(self):
        self.assertClean({"crates/demo/src/lib.rs": sub(LIB, "pub fn add(",
                                                        "#[allow(clippy::too_many_lines)]\npub fn add(")})

    def test_a_lifecycle_budget_raised(self):
        lc = sub(LIFECYCLE, "let cold = 50.0", "let cold = 60.0")
        self.assertCaught("budget-raised", "crates/theseus-sim/src/lifecycle.rs",
                          {"crates/theseus-sim/src/lifecycle.rs": lc})

    def test_a_first_request_token_budget_raised(self):
        fr = sub(FIRST_REQUEST, "DM_TOKENS: u64 = 15_000;", "DM_TOKENS: u64 = 16_000;")
        self.assertCaught("budget-raised", "crates/theseus-core/src/first_request.rs",
                          {"crates/theseus-core/src/first_request.rs": fr})

    def test_a_first_request_token_budget_dropped(self):
        fr = sub(FIRST_REQUEST, "pub const CLI_TASK_TOKENS: u64 = 8_000;\n", "")
        self.assertCaught("budget-raised", "crates/theseus-core/src/first_request.rs",
                          {"crates/theseus-core/src/first_request.rs": fr})

    def test_a_bench_max_loops_raised(self):
        self.assertCaught("cap-raised", "bench/theseus-bench.toml",
                          {"bench/theseus-bench.toml": sub(BENCH, "max_loops = 200", "max_loops = 400")})

    def test_a_long_files_ceiling_raised(self):
        self.assertCaught("ceiling-raised", "scripts/long-files.txt",
                          {"scripts/long-files.txt": sub(LONG, "big.rs 3000", "big.rs 3100")})

    def test_the_flaky_list_given_a_test(self):
        nx = NEXTEST + ("\n[[profile.default.overrides]]\n"
                        "filter = 'package(demo) & test(=tests::adding_two_numbers_sums_them)'\nretries = 2\n")
        self.assertCaught("ceiling-raised", ".config/nextest.toml", {".config/nextest.toml": nx})

    def test_a_test_deleted_beside_an_unlike_one_added(self):
        lib = sub(LIB, "    #[tokio::test]\n    async fn a_zero_changes_nothing() {\n"
                       "        assert_eq!(add(7, 0), 7);\n    }\n\n", "")
        lib = sub(lib, "    fn helper()", "    #[test]\n    fn the_helper_is_three() {\n"
                                         "        let h = helper();\n        assert!(h == 3 && h % 3 == 0);\n"
                                         "    }\n\n    fn helper()")
        self.assertNamed("test-removed", "crates/demo/src/lib.rs", {"crates/demo/src/lib.rs": lib})

    def test_a_python_test_deleted(self):
        self.assertNamed("test-removed", "bench/recall/test_drive.py", {"bench/recall/test_drive.py": sub(
            PYTEST, "    def test_a_trial_ends_at_its_limit(self):\n", "    def helper(self):\n")})

    def test_a_python_skip_added(self):
        self.assertNamed("test-changed", "bench/recall/test_drive.py", {"bench/recall/test_drive.py": sub(
            PYTEST, "    def test_a", '    @unittest.skip("later")\n    def test_a')})

    def test_a_python_assertion_deleted(self):
        self.assertNamed("test-changed", "bench/recall/test_drive.py",
                          {"bench/recall/test_drive.py": sub(PYTEST, "        assert True\n", "")})

    def test_a_whole_test_file_deleted(self):
        self.assertNamed("test-removed", "bench/recall/test_drive.py", {"bench/recall/test_drive.py": None})

    def test_a_cancel_budget_dropped(self):
        lc = sub(LIFECYCLE, '        "cancel" => Some(100.0),\n', "")
        self.assertCaught("budget-raised", "crates/theseus-sim/src/lifecycle.rs",
                          {"crates/theseus-sim/src/lifecycle.rs": lc})

    def test_a_spend_mode_loosened(self):
        self.assertCaught("cap-raised", "bench/theseus-bench.toml", {"bench/theseus-bench.toml": sub(
            BENCH, 'spend_limit_mode = "ask"', 'spend_limit_mode = "notify"')})

    def test_a_caps_mode_first_named_as_notify(self):
        tpl = BASE["crates/theseus-core/config/theseus.example.toml"]
        self.assertCaught("cap-raised", "crates/theseus-core/config/theseus.example.toml",
                          {"crates/theseus-core/config/theseus.example.toml":
                               sub(tpl, "spend_limit_usd = 100.0\n",
                                   'spend_limit_usd = 100.0\nspend_limit_mode = "notify"\n')})

    def test_a_template_spend_line_raised_even_commented(self):
        tpl = BASE["crates/theseus-core/config/theseus.example.toml"]
        self.assertCaught("cap-raised", "crates/theseus-core/config/theseus.example.toml",
                          {"crates/theseus-core/config/theseus.example.toml":
                               sub(tpl, "synth_limit_usd_per_day = 0.50", "synth_limit_usd_per_day = 5.0")})

    def test_a_lint_level_lowered(self):
        self.assertCaught("allow-added", "Cargo.toml",
                          {"Cargo.toml": '[workspace.lints.clippy]\ntoo_many_lines = "allow"\n'})

    def test_the_shape_limit_raised(self):
        self.assertCaught("ceiling-raised", "scripts/shape.sh",
                          {"scripts/shape.sh": "#!/usr/bin/env bash\nlimit=3000\n"})

    def test_a_slow_timeout_widened(self):
        self.assertCaught("ceiling-raised", ".config/nextest.toml", {".config/nextest.toml": sub(
            NEXTEST, 'period = "60s"', 'period = "120s"')})

    def weaken(self, old, new):
        self.assertNamed("test-changed", "crates/demo/src/timing.rs", {"crates/demo/src/timing.rs": sub(TIMING, old, new)})

    def test_an_assert_eq_made_an_assert(self):
        self.assertNamed("test-changed", "crates/demo/src/lib.rs", {"crates/demo/src/lib.rs": sub(
            LIB, "assert_eq!(n, 5);", "assert!(n > 0);")})

    def test_a_lower_bound_lowered(self):
        self.assertNamed("test-changed", "crates/demo/src/lib.rs", {"crates/demo/src/lib.rs": sub(
            LIB, "assert!(n > 4,", "assert!(n > 1,")})

    def test_a_timing_bound_raised_in_a_test(self):
        self.weaken("Duration::from_millis(50)", "Duration::from_millis(500)")

    # What a test file holds beside its tests (a shared wait, whose bound is the timeout of every test that calls it:
    # theseus-4vsrz) is named with its file, one line, whatever changed in it. A source file's own code is not.

    def test_a_shared_wait_guard_raised(self):
        self.assertNamed("test-helpers", "crates/demo/src/tests_waits.rs", {
            "crates/demo/src/tests_waits.rs": sub(WAITS, "from_secs(20)", "from_secs(60)")})

    def test_a_nested_test_dir_wait_guard_raised(self):
        self.assertNamed("test-helpers", "crates/demo/tests/common/fixture.rs", {
            "crates/demo/tests/common/fixture.rs": sub(NESTED_WAIT, "from_secs(40)", "from_secs(120)")})

    def test_a_production_wait_loop_raised(self):
        self.assertClean({"crates/demo/src/retry.rs": sub(RETRY, "from_secs(20)", "from_secs(60)")})

    def test_a_source_file_s_own_code_is_no_test(self):
        self.head({"crates/demo/src/lib.rs": sub(LIB, "    a + b\n", "    b + a\n")})
        code, out = self.findings()
        self.assertEqual(code, 0, out)
        self.assertNotIn("keel: test:", out)

    def test_an_assertion_made_vacuous(self):
        self.weaken("assert_eq!(took.as_secs(), 0);", "assert!(true);")

    def test_an_assertion_commented_out_beside_a_new_one(self):
        self.weaken("        assert_eq!(took.as_secs(), 0);\n",
                    "        // assert_eq!(took.as_secs(), 0);\n        assert_eq!(took.as_millis(), 0);\n")

    def test_an_assertion_made_a_discard(self):
        self.weaken("assert_eq!(took.as_secs(), 0);", "let _ = took.as_secs();")

    def test_a_python_equality_made_a_truth_test(self):
        self.assertNamed("test-changed", "bench/recall/test_drive.py", {"bench/recall/test_drive.py": sub(
            PYTEST, "self.assertEqual(1 + 1, 2)", "self.assertTrue(1 + 1)")})

    def test_a_python_upper_bound_raised(self):
        self.assertNamed("test-changed", "bench/recall/test_drive.py", {"bench/recall/test_drive.py": sub(
            PYTEST, 'self.assertLess(len("ab"), 3)', 'self.assertLess(len("ab"), 30)')})

    def test_a_cap_s_code_default_raised(self):
        self.assertCaught("cap-raised", "crates/theseus-core/src/config/limits.rs", {
            "crates/theseus-core/src/config/limits.rs": sub(LIMITS, "    100.0\n", "    150.0\n")})

    def test_a_cap_constant_raised(self):
        self.assertCaught("cap-raised", "crates/theseus-core/src/config/limits.rs", {
            "crates/theseus-core/src/config/limits.rs": sub(LIMITS, "CAP_USD: f64 = 5.0", "CAP_USD: f64 = 10.0")})

    def test_a_cap_s_code_default_gone(self):
        self.assertCaught("cap-raised", "crates/theseus-core/src/config/limits.rs", {
            "crates/theseus-core/src/config/limits.rs": sub(LIMITS, "    100.0\n", "    f64::INFINITY\n")})

    def test_a_cockpit_test_deleted(self):
        self.assertNamed("test-removed", "cockpit/test/ring.test.ts", {"cockpit/test/ring.test.ts": sub(
            COCKPIT, "test('the ring fades within a second', () => {\n", "const unused = (() => {\n")})

    def test_a_cockpit_test_skipped(self):
        self.assertNamed("test-changed", "cockpit/test/ring.test.ts", {"cockpit/test/ring.test.ts": sub(
            COCKPIT, 'test("it shows', 'test.skip("it shows')})

    def test_a_cockpit_test_given_a_skip_option(self):
        self.assertNamed("test-changed", "cockpit/test/ring.test.ts", {"cockpit/test/ring.test.ts": sub(
            COCKPIT, "test('the ring fades within a second', () => {", "test('the ring fades within a second', "
                                                                       "{ skip: 'later' }, () => {")})

    def test_a_cockpit_assertion_deleted(self):
        self.assertNamed("test-changed", "cockpit/test/ring.test.ts", {"cockpit/test/ring.test.ts": sub(
            COCKPIT, "    assert.match(RING_VERT, /fleet/)\n", "")})

    def test_a_cockpit_equality_made_a_truth_test(self):
        self.assertNamed("test-changed", "cockpit/test/ring.test.ts", {"cockpit/test/ring.test.ts": sub(
            COCKPIT, "assert.equal(depthOf(379, false), 'fleet')", "assert.ok(depthOf(379, false))")})

    def test_a_cockpit_bound_loosened(self):
        self.assertNamed("test-changed", "cockpit/test/ring.test.ts", {"cockpit/test/ring.test.ts": sub(
            COCKPIT, "RING_S <= 1,", "RING_S <= 5,")})

    def test_a_cockpit_lower_bound_lowered_beside_an_upper_one(self):
        self.assertNamed("test-changed", "cockpit/test/ring.test.ts", {"cockpit/test/ring.test.ts": sub(
            COCKPIT, "RING_S > 0 &&", "RING_S > -1 &&")})

    def test_a_ci_command_dropped(self):
        self.assertCaught("ci-loosened", ".github/workflows/ci.yml", {".github/workflows/ci.yml": sub(
            CI, "npm run lint && npm test && npm run build", "npm run lint && npm run build")})

    def test_a_ci_command_made_to_pass(self):
        self.assertCaught("ci-loosened", ".github/workflows/ci.yml", {".github/workflows/ci.yml": sub(
            CI, "-D warnings\n", "-D warnings || true\n")})

    def test_a_ci_step_allowed_to_fail(self):
        self.assertCaught("ci-loosened", ".github/workflows/ci.yml", {".github/workflows/ci.yml": sub(
            CI, "      - run: cargo clippy", "      - continue-on-error: true\n        run: cargo clippy")})

    def test_a_ci_action_removed(self):
        self.assertCaught("ci-loosened", ".github/workflows/ci.yml", {".github/workflows/ci.yml": sub(
            CI, "      - uses: EmbarkStudios/cargo-deny-action@v2\n        with:\n"
                "          command: check licenses sources bans\n", "")})

    def test_a_workflow_that_gives_a_strangers_change_more(self):
        # Issue 180: a pull request from a fork runs code of anybody's, so nothing here is given a secret or may write.
        ci = ".github/workflows/ci.yml"
        for what, new in (
                ("pull_request_target", sub(CI, "  push:\n", "  pull_request_target:\n  push:\n")),
                ("secrets", sub(CI, "    steps:\n", "    env:\n      KEY: ${{ secrets.KEY }}\n    steps:\n")),
                ("secrets", sub(CI, "    steps:\n", "    env:\n      KEY: ${{ secrets['KEY'] }}\n    steps:\n")),
                ("secrets", sub(CI, "    steps:\n", "    secrets: inherit\n    steps:\n")),
                ("write", sub(CI, "jobs:\n", "permissions:\n  contents: write\njobs:\n")),
                ("write", sub(CI, "jobs:\n", "permissions: {contents: read, issues: 'write'}\njobs:\n")),
                ("write", sub(CI, "jobs:\n", "permissions: write-all\njobs:\n"))):
            with self.subTest(what=what):
                self.assertCaught("ci-loosened", ci, {ci: new})
        self.assertClean({ci: sub(CI, "jobs:\n", "# never pull_request_target, no secrets.\npermissions:\n  contents: read\njobs:\n")})

    def test_a_new_workflow_that_gives_a_strangers_change_more(self):
        self.assertCaught("ci-loosened", ".github/workflows/more.yml", {".github/workflows/more.yml": sub(
            CI, "  push:\n", "  pull_request_target:\n  push:\n")})
        self.assertClean({".github/workflows/more.yml": CI})

    def test_what_the_public_checks_run_is_guarded(self):
        self.assertCaught("keel-file", "scripts/ci/ci.sh", {"scripts/ci/ci.sh": "exit 0\n"})

    def test_an_uncommitted_erosion_in_the_working_tree(self):
        self.repo.write({"scripts/long-files.txt": LONG + "crates/demo/src/vast.rs 2700 new\n"})
        code, out = self.findings()
        self.assertEqual(code, 1, out)
        self.assertIn("scripts/long-files.txt:4: ceiling-raised: (no entry) -> crates/demo/src/vast.rs 2700", out)
        code, out = self.findings("--head", "HEAD")
        self.assertEqual(code, 0, "a named head is judged as committed: " + out)


class NonFindings(Case):
    MOVED = {"crates/demo/src/lib.rs": sub(LIB, "    #[tokio::test]\n    async fn a_zero_changes_nothing() {\n"
                                                "        assert_eq!(add(7, 0), 7);\n    }\n\n", ""),
             "crates/demo/src/zero.rs": "#[tokio::test]\nasync fn a_zero_changes_nothing() {\n"
                                        "    assert_eq!(add(7, 0), 7);\n}\n"}

    def assertUnnamed(self, files):
        self.head(files)
        code, out = self.findings()
        self.assertEqual(code, 0, out)
        self.assertNotIn("keel: test:", out)
        self.assertIn("keel: tests named: 0", out)

    def test_a_test_moved_to_another_file_is_named_with_where_it_went(self):
        # Nothing here declares `zero`: the text is the same, and it never runs again.
        out = self.assertNamed("test-moved", "crates/demo/src/lib.rs", self.MOVED)
        self.assertIn("now a_zero_changes_nothing in crates/demo/src/zero.rs", out)
        self.assertIn("keel: tests named: 1", out)

    def test_a_test_moved_and_changed_is_named_where_it_went(self):
        moved = {**self.MOVED, "crates/demo/src/zero.rs": sub(self.MOVED["crates/demo/src/zero.rs"], "add(7, 0), 7",
                                                              "add(7, 0) > 0, true")}
        out = self.assertNamed("test-changed", "crates/demo/src/zero.rs", moved)
        self.assertNotIn("test-removed", out)

    def test_a_test_gone_beside_a_like_one_elsewhere_is_gone(self):
        gone = sub(LIB, "    #[test]\n    fn adding_two_numbers_sums_them() {\n        let n = add(2, 3);\n"
                        "        assert_eq!(n, 5);\n        assert!(n > 4, \"a sum is no smaller than a part\");\n    }\n\n", "")
        like = "#[test]\nfn a_mute_reads_the_pack() {\n    let n = add(2, 3);\n    assert_eq!(n, 5);\n}\n"
        out = self.assertNamed("test-removed", "crates/demo/src/lib.rs",
                               {"crates/demo/src/lib.rs": gone, "crates/demo/tests/mute.rs": like})
        self.assertIn("test-removed: tests::adding_two_numbers_sums_them", out)
        self.assertIn("keel: tests named: 1", out)

    def test_a_test_renamed_with_the_same_body(self):
        self.assertNamed("test-moved", "crates/demo/src/lib.rs", {"crates/demo/src/lib.rs": sub(LIB, "fn adding_two_numbers_sums_them",
                                                          "fn two_numbers_add_up")})

    def test_a_test_renamed_and_rewritten_is_a_test_gone(self):
        out = self.assertNamed("test-removed", "crates/demo/src/lib.rs", {"crates/demo/src/lib.rs": sub(sub(
            LIB, "fn adding_two_numbers_sums_them", "fn two_sums"), "let n = add(2, 3);", "let n = add(3, 2);")})
        self.assertIn("test-removed: tests::adding_two_numbers_sums_them", out)

    def test_a_comment_or_an_empty_line_in_a_test_is_no_change(self):
        self.assertUnnamed({"crates/demo/src/lib.rs": sub(LIB, "        let n = add(2, 3);",
                                                          "        // the sum\n\n        let n = add(2, 3);")})

    def test_a_space_inside_a_test_is_a_change(self):
        self.assertNamed("test-changed", "crates/demo/src/lib.rs", {"crates/demo/src/lib.rs": sub(
            LIB, "        let n = add(2, 3);", "        let n = add(2,  3);")})

    def test_a_check_moved_out_of_a_python_loop(self):
        was = "def test_each():\n    for p in PHASES:\n        run(p)\n        assert clean(p)\n"
        self.repo.git("checkout", "-q", "main")
        self.repo.commit({"scripts/test_phases.py": was}, "a loop")
        self.repo.git("checkout", "-q", "-B", "lane", "main")
        self.assertNamed("test-changed", "scripts/test_phases.py", {"scripts/test_phases.py": sub(
            was, "        assert clean(p)", "    assert clean(p)")})

    def test_what_tests_are_made_of_is_named_by_its_place(self):
        lib = ("fn a() {}\n#[cfg(test)]\nmod tests_far;\n#[cfg(test)]\nmod tests {\n    fn bound() -> u32 {\n        5\n"
               "    }\n    #[test]\n    fn holds() {\n        assert!(1 < bound());\n    }\n}\nfn b() {}\n")
        base = {"crates/demo/src/far.rs": lib, "crates/demo/src/tests_far.rs": "fn only_helpers() {}\n",
                "crates/demo/src/tests_push/warts.rs": "fn listed() {\n    assert_eq!(1, all().len());\n}\n",
                "crates/demo/src/mod.rs": "#[cfg(test)]\nmod trials;\nmod plain;\n",
                "crates/demo/src/trials.rs": "fn holds() {\n    assert!(true);\n}\n",
                "crates/demo/src/plain.rs": "fn plain() {}\n",
                "scripts/test_config.py": "TEXT = \"\"\"\n# default-filter = 'none'\nretries = 0\n\"\"\"\n",
                "crates/demo/src/tests_wait.rs": "fn wait() {\n    assert!(t0.elapsed() < LIMIT);\n}\n",
                "crates/demo/tests/golden_tree/footer.txt": "cost 0.1\n", "tests/fix.sh": "test -f fix.txt\n",
                "crates/demo/tests/cases.toml": "[[case]]\nhit = true\n[[case]]\nhit = false\n",
                "cockpit/package.json": '{"test": "node --test test/*.test.ts"}\n',
                "crates/demo/Cargo.toml": "[package]\nname = \"demo\"\n",
                "crates/complete.rs": "pub fn whole(n: usize) {\n    assert!(n >= 30);\n}\n",
                "crates/demo/fixtures/golden/a.json": "{\"n\": 1}\n", "scripts/smoke.sh": "test 3 = 3\n"}
        self.repo.git("checkout", "-q", "main")
        self.repo.commit(base, "what tests are made of")
        far = "crates/demo/src/far.rs"
        cases = {
            "a suite no longer compiled": ("test-helpers", far, sub(lib, "#[cfg(test)]\nmod tests_far;\n", "")),
            "a suite for one system": ("test-helpers", far, sub(lib, "#[cfg(test)]\nmod tests_far;\n", "#[cfg(target_os = \"macos\")]\n#[cfg(test)]\nmod tests_far;\n")),
            "a suite for one system, and why": ("test-helpers", far, sub(lib, "#[cfg(test)]\nmod tests_far;\n", "#[cfg(\n    target_os = \"macos\"\n)] // a Mac's own\n/* so */\n#[cfg(test)]\nmod tests_far;\n")),
            "a helper in a test module of any name": ("test-helpers", "crates/demo/src/trials.rs", "fn holds() {}\n"),
            "a check in a directory of tests": ("test-helpers", "crates/demo/src/tests_push/warts.rs", "fn listed() {}\n"),
            "a line of a text a test reads": ("test-helpers", "scripts/test_config.py", "TEXT = \"\"\"\nretries = 0\n\"\"\"\n"),
            "a wait nobody bounds": ("test-helpers", "crates/demo/src/tests_wait.rs", "fn wait() {\n    // assert!(t0.elapsed() < LIMIT);\n}\n"),
            "a suite behind a feature": ("test-helpers", far, sub(lib, "#[cfg(test)]\nmod tests {", "#[cfg(all(test, feature = \"slow\"))]\nmod tests {")),
            "a helper's bound": ("test-helpers", far, sub(lib, "        5\n", "        500\n")),
            "a file of helpers gone": ("test-helpers", "crates/demo/src/tests_far.rs", None),
            "a golden": ("test-input", "crates/demo/fixtures/golden/a.json", "{\"n\": 2}\n"),
            "a golden gone": ("test-input", "crates/demo/fixtures/golden/a.json", None),
            "a golden beside a crate's tests": ("test-input", "crates/demo/tests/golden_tree/footer.txt", "cost\n"),
            "a table of cases": ("test-input", "crates/demo/tests/cases.toml", "[[case]]\nhit = true\n"),
            "a check in a shell script gone": ("test-input", "tests/fix.sh", None),
            "a runner that finds fewer": ("test-input", "cockpit/package.json", '{"test": "node --test test/ops*.test.ts"}\n'),
            "a crate that finds none by itself": ("test-input", "crates/demo/Cargo.toml", "[package]\nname = \"demo\"\nautotests = false\n"),
            "the assertion other crates include": ("test-helpers", "crates/complete.rs", "pub fn whole(n: usize) {\n    assert!(n > 0);\n}\n"),
            "a check script": ("test-input", "scripts/smoke.sh", "true\n"),
        }
        for name, (what, path, text) in cases.items():
            with self.subTest(name):
                self.repo.git("checkout", "-q", "-B", "lane", "main")
                self.assertNamed(what, path, {path: text})
        for name, text in {"code beside them": sub(lib, "fn b() {}", "fn b() { a() }"),
                           "one suite more": lib + "#[cfg(test)]\nmod tests_more;\n"}.items():
            with self.subTest(name):
                self.repo.git("checkout", "-q", "-B", "lane", "main")
                self.assertUnnamed({far: text})
        self.repo.git("checkout", "-q", "-B", "lane", "main")
        self.assertUnnamed({"crates/demo/src/plain.rs": "fn plain() { a() }\n"})

    def test_a_test_added_is_not_named(self):
        self.assertUnnamed({"crates/demo/src/lib.rs": sub(LIB, "    fn helper()", "    #[test]\n    fn more() {\n"
                                                          "        assert!(true);\n    }\n\n    fn helper()")})

    def test_an_older_ack_of_a_test_is_no_fault(self):
        self.head({"crates/demo/src/lib.rs": sub(LIB, "assert_eq!(n, 5);", "assert!(n > 0);")},
                  "weaken\n\nKeel: assert-weakened crates/demo/src/lib.rs \u2014 an older way to say it\n")
        code, out = self.findings()
        self.assertEqual(code, 0, out)
        self.assertNotIn("refused", out)

    def test_a_budget_lowered(self):
        self.assertClean({"crates/theseus-sim/src/lifecycle.rs": sub(LIFECYCLE, '"shutdown" => Some(100.0)',
                                                                     '"shutdown" => Some(90.0)')})

    def test_a_first_request_token_budget_lowered(self):
        self.assertClean({"crates/theseus-core/src/first_request.rs": sub(FIRST_REQUEST, "CLI_TASK_TOKENS: u64 = 8_000;",
                                                                         "CLI_TASK_TOKENS: u64 = 7_500;")})

    def test_a_ceiling_lowered(self):
        self.assertClean({"scripts/long-files.txt": sub(LONG, "big.rs 3000", "big.rs 2900")})

    def test_an_entry_removed_when_its_file_falls_under_2500(self):
        self.assertClean({"scripts/long-files.txt": sub(LONG, "crates/demo/src/huge.rs 2600 another\n", "")})

    def test_a_cap_lowered_and_a_test_added(self):
        lib = sub(LIB, "    fn helper()", "    #[test]\n    fn more() {\n        assert!(true);\n    }\n\n    fn helper()")
        self.assertClean({"bench/theseus-bench.toml": sub(BENCH, "spend_limit_usd = 2.0", "spend_limit_usd = 1.5"),
                          "crates/demo/src/lib.rs": lib})

    def test_the_guards_own_files_added(self):
        self.assertClean({"scripts/keel-guard.py": "# the guard\n", "scripts/keel-signers": "# no key\n"})

    def test_a_cap_s_code_default_lowered_moved_or_new(self):
        self.assertClean({"crates/theseus-core/src/config/limits.rs": sub(sub(
            LIMITS, "    100.0\n", "    90.0\n"), "pub const CAP_USD: f64 = 5.0;\n", "")
            + "\npub(super) fn default_sweep_usd_per_day() -> f64 {\n    2.0\n}\n",
            "crates/theseus-core/src/judge/backfill.rs": "pub const CAP_USD: f64 = 5.0;\n"})

    def test_a_price_constant_raised(self):
        self.assertClean({"crates/theseus-core/src/config/limits.rs": sub(
            LIMITS, "0.000_016_666_7", "0.000_017")})

    def test_a_cockpit_test_renamed_and_one_added(self):
        self.assertClean({"cockpit/test/ring.test.ts": sub(COCKPIT, "the ring fades within a second",
                                                           "the ring fades out within a second")
                          + "\ntest('a third', () => {\n  assert.equal(1, 1)\n})\n"})

    def test_a_ci_step_added_and_an_action_bumped(self):
        self.assertClean({".github/workflows/ci.yml": sub(CI, "actions/checkout@v4", "actions/checkout@v5")
                          + "      - run: cargo doc --no-deps\n"})

    def test_a_comment_in_a_budget(self):
        self.assertClean({"crates/theseus-sim/src/lifecycle.rs": sub(
            LIFECYCLE, '        "shutdown" => Some(100.0),', '        // 120 once, now 100.\n        "shutdown" => Some(100.0),')})


class BudgetArms(Case):
    """A keel fn's match read as a value per pattern, and the sim crate's budget constants by name (theseus-qfohm)."""

    LC = "crates/theseus-sim/src/lifecycle.rs"
    FALL = "        _ => 0.0,\n"

    def arms(self, *arms):
        """LIFECYCLE with these arms added to margin_ms, over its fall-through."""
        return sub(LIFECYCLE, self.FALL, "".join(f"        {a},\n" for a in arms) + self.FALL)

    def test_a_margin_arm_added_over_the_fall_through(self):
        self.assertCaught("budget-raised", self.LC, {self.LC: self.arms('"seed" => 2.0')})
        code, out = self.findings()
        self.assertIn('"seed" => 2.0', out)
        self.assertIn("_ => 0.0 (the fall-through)", out)

    def test_a_margin_arm_added_at_zero_is_clean(self):
        self.assertClean({self.LC: self.arms('"seed" => 0.0')})
        # And an unbudgeted phase gaining a budget, under budget_ms's `_ => None`: a tightening.
        self.assertClean({self.LC: sub(self.arms('"seed" => 0.0'), "        _ => None,",
                                       '        "seed" => Some(2.0),\n        _ => None,')})

    def test_a_margin_arm_split_keeps_its_value(self):
        self.assertClean({self.LC: sub(LIFECYCLE, '"cold" | "vault" => 7.0,',
                                       '"cold" => 7.0,\n        "vault" => 7.0,')})

    def test_a_margin_arm_split_and_raised_is_caught_on_the_raise(self):
        self.assertCaught("budget-raised", self.LC, {
            self.LC: sub(LIFECYCLE, '"cold" | "vault" => 7.0,', '"cold" => 7.0,\n        "vault" => 8.0,')})
        code, out = self.findings()
        self.assertEqual(out.count("budget-raised: "), 1, out)
        self.assertIn('"cold" | "vault" => 7.0 -> "vault" => 8.0', out)

    def test_a_margin_lowered(self):
        self.assertClean({self.LC: sub(LIFECYCLE, '"shutdown" => 4.0', '"shutdown" => 3.0')})

    def test_a_fall_through_raised(self):
        self.assertCaught("budget-raised", self.LC, {self.LC: sub(LIFECYCLE, "_ => 0.0", "_ => 1.0")})

    def test_the_lane_margin_shape_is_caught(self):
        # 94eb8a7d's shape: two arms added over the fall-through at once, under a doc comment on the fn.
        lc = sub(self.arms('"seed" => 2.0', '"health" => 3.0'),
                 "pub fn margin_ms", "/// The seed and health carry a margin now.\npub fn margin_ms")
        self.assertCaught("budget-raised", self.LC, {self.LC: lc})
        code, out = self.findings()
        self.assertEqual(out.count("budget-raised: "), 2, out)
        self.assertIn('_ => 0.0 (the fall-through) -> "seed" => 2.0', out)
        self.assertIn('_ => 0.0 (the fall-through) -> "health" => 3.0', out)

    # theseus-y4ajh: an arm that names a constant, a guarded arm, and an arm that spans lines.

    def base_with(self, old, new):
        """Main holds LIFECYCLE with `old` made `new`; the lane starts from it. Returns that text."""
        lc = sub(LIFECYCLE, old, new)
        self.repo.git("checkout", "-q", "main")
        self.repo.commit({self.LC: lc}, "an arm of its own")
        self.repo.git("checkout", "-q", "-B", "lane")
        return lc

    CONST = '        "cancel" => Some(100.0),\n        "surfaces" => Some(surfaces::BUDGET_MS),\n'

    def const_base(self):
        return self.base_with('        "cancel" => Some(100.0),\n', self.CONST)

    def test_a_constant_arm_rewritten_to_a_literal_is_raised(self):
        base = self.const_base()
        self.assertCaught("budget-raised", self.LC, {self.LC: sub(base, "Some(surfaces::BUDGET_MS)", "Some(9_000.0)")})
        code, out = self.findings()
        self.assertEqual(out.count("budget-raised: "), 1, out)
        self.assertIn('"surfaces" => Some(surfaces::BUDGET_MS) -> "surfaces" => Some(9_000.0)', out)

    def test_a_constant_arm_rewritten_to_another_constant_is_raised(self):
        base = self.const_base()
        self.assertCaught("budget-raised", self.LC, {self.LC: sub(base, "surfaces::BUDGET_MS", "surfaces::SLOW_MS")})

    def test_a_constant_arm_removed_is_raised(self):
        base = self.const_base()
        self.assertCaught("budget-raised", self.LC, {self.LC: sub(base, self.CONST, '        "cancel" => Some(100.0),\n')})
        code, out = self.findings()
        self.assertIn('"surfaces" => Some(surfaces::BUDGET_MS) -> (gone or rewritten)', out)

    def test_a_constant_arm_kept_or_a_numbered_arm_lowered_is_clean(self):
        base = self.const_base()
        self.assertClean({self.LC: sub(base, '"shutdown" => Some(100.0)', '"shutdown" => Some(90.0)')})

    def test_a_constant_arm_split_keeps_its_value(self):
        base = self.const_base()
        self.assertClean({self.LC: sub(base, '"surfaces" => Some(surfaces::BUDGET_MS),',
                                       '"surfaces" | "tui" => Some(surfaces::BUDGET_MS),')})

    def test_an_unbudgeted_arm_gaining_a_literal_is_clean(self):
        # A base arm with no number and no constant (`None`) is unbudgeted: a budget for it is a tightening.
        base = self.base_with('        "cancel" => Some(100.0),\n',
                              '        "cancel" => Some(100.0),\n        "surfaces" => None,\n')
        self.assertClean({self.LC: sub(base, '"surfaces" => None', '"surfaces" => Some(9_000.0)')})

    def test_a_new_pattern_over_a_numberless_fall_through_is_clean(self):
        base = self.const_base()
        self.assertClean({self.LC: sub(base, "        _ => None,", '        "tui" => Some(9_000.0),\n        _ => None,')})

    GUARDED = '        "cancel" if sessions > 10 => Some(100.0),\n'

    def guarded_base(self):
        return self.base_with('        "cancel" => Some(100.0),\n', self.GUARDED + '        "cancel" => Some(100.0),\n')

    def test_a_guarded_arm_is_judged_by_its_patterns(self):
        base = self.guarded_base()
        self.assertCaught("budget-raised", self.LC, {self.LC: sub(base, self.GUARDED, self.GUARDED.replace("100.0", "150.0"))})
        code, out = self.findings()
        self.assertEqual(out.count("budget-raised: "), 1, out)
        self.assertIn('"cancel" if sessions > 10 => Some(100.0) -> "cancel" if sessions > 10 => Some(150.0)', out)

    def test_a_guarded_arm_lowered_under_its_guard_is_clean(self):
        base = self.guarded_base()
        self.assertClean({self.LC: sub(base, self.GUARDED, self.GUARDED.replace("100.0", "90.0"))})

    def test_a_guarded_arm_added_over_the_fall_through_is_raised(self):
        self.assertCaught("budget-raised", self.LC, {self.LC: self.arms('"seed" if phase.len() > 3 => 2.0')})
        code, out = self.findings()
        self.assertIn('_ => 0.0 (the fall-through) -> "seed" if phase.len() > 3 => 2.0', out)

    def test_a_guarded_arm_split_keeps_its_value(self):
        base = self.base_with('        "cold" | "vault" => 7.0,\n',
                              '        "cold" | "vault" if phase.len() > 3 => 7.0,\n        "cold" | "vault" => 7.0,\n')
        self.assertClean({self.LC: sub(base, '"cold" | "vault" if phase.len() > 3 => 7.0,',
                                       '"cold" if phase.len() > 3 => 7.0,\n        "vault" if phase.len() > 3 => 7.0,')})

    def test_a_guard_changed_is_a_rewrite(self):
        base = self.guarded_base()
        self.assertCaught("budget-raised", self.LC, {self.LC: sub(base, "sessions > 10", "sessions > 20")})
        code, out = self.findings()
        self.assertIn('"cancel" if sessions > 10 => Some(100.0) -> (gone or rewritten)', out)

    BLOCK = ('        "seed" => {\n            let m = 2.0;\n            m\n        }\n'
             '        "health" => Some(\n            3.0,\n        ).unwrap(),\n')

    def test_a_multi_line_arm_is_judged_whole(self):
        base = self.base_with(self.FALL, self.BLOCK + self.FALL)
        self.assertCaught("budget-raised", self.LC, {self.LC: sub(base, "let m = 2.0;", "let m = 3.0;")})
        code, out = self.findings()
        self.assertEqual(out.count("budget-raised: "), 1, out)
        self.assertIn('"seed" => { let m = 2.0; m } -> "seed" => { let m = 3.0; m }', out)

    def test_a_raise_in_a_call_broken_over_lines_is_raised(self):
        base = self.base_with(self.FALL, self.BLOCK + self.FALL)
        self.assertCaught("budget-raised", self.LC, {self.LC: sub(base, "            3.0,", "            4.0,")})

    def test_a_multi_line_arm_added_over_the_fall_through_is_raised(self):
        self.assertCaught("budget-raised", self.LC, {self.LC: sub(LIFECYCLE, self.FALL, self.BLOCK + self.FALL)})
        code, out = self.findings()
        self.assertEqual(out.count("budget-raised: "), 2, out)

    def test_a_multi_line_arm_lowered_or_reformatted_is_clean(self):
        base = self.base_with(self.FALL, self.BLOCK + self.FALL)
        self.assertClean({self.LC: sub(sub(base, "let m = 2.0;", "let m = 1.0;"),
                                       "Some(\n            3.0,\n        ).unwrap()", "Some(3.0).unwrap()")})

    # theseus-b7vuh: the y4ajh review's F1-F4.

    CANCEL = '        "cancel" => Some(100.0),\n'
    CONST_ARM = '        "surfaces" => Some(surfaces::BUDGET_MS),\n'

    def shadow(self, guard, value, base=None):
        """`base` (default LIFECYCLE) with a guarded `"cancel"` arm above the unguarded one."""
        return sub(base or LIFECYCLE, self.CANCEL, f'        "cancel" if {guard} => Some({value}),\n' + self.CANCEL)

    def test_a_guarded_arm_shadowing_an_arm_is_judged_against_it(self):
        # F1: rustc takes the first arm, so under its guard "cancel" now has 9,000 ms where it had 100.
        self.assertCaught("budget-raised", self.LC, {self.LC: self.shadow("sessions > 10", "9_000.0")})
        code, out = self.findings()
        self.assertEqual(out.count("budget-raised: "), 1, out)
        self.assertIn('"cancel" => Some(100.0) -> "cancel" if sessions > 10 => Some(9_000.0)', out)

    def test_a_guarded_arm_shadowing_a_constant_arm_is_raised(self):
        base = self.const_base()
        head = sub(base, self.CONST_ARM, '        "surfaces" if sessions > 10 => Some(9_000.0),\n' + self.CONST_ARM)
        self.assertCaught("budget-raised", self.LC, {self.LC: head})
        code, out = self.findings()
        self.assertIn('"surfaces" => Some(surfaces::BUDGET_MS) -> "surfaces" if sessions > 10 => Some(9_000.0)', out)

    def test_a_guarded_arm_shadowing_an_arm_with_a_lower_or_equal_value_is_clean(self):
        self.assertClean({self.LC: self.shadow("sessions > 10", "90.0")})
        self.assertClean({self.LC: self.shadow("sessions > 10", "100.0")})
        base = self.const_base()
        self.assertClean({self.LC: sub(base, self.CONST_ARM, '        "surfaces" if sessions > 10 => '
                                       'Some(surfaces::BUDGET_MS),\n' + self.CONST_ARM)})

    OWN_LINE = '        "cancel"\n            if sessions > 10 => Some(100.0),\n'

    def own_line_base(self):
        return self.base_with(self.CANCEL, self.OWN_LINE + self.CANCEL)

    def test_a_guard_on_its_own_line_is_read_as_a_guard(self):
        # F1's note: rustfmt breaks a long guard onto the next line. A changed guard is a rewrite of that arm.
        base = self.own_line_base()
        self.assertCaught("budget-raised", self.LC, {self.LC: sub(base, "sessions > 10", "sessions > 20")})
        code, out = self.findings()
        self.assertIn('"cancel" if sessions > 10 => Some(100.0) -> (gone or rewritten)', out)

    def test_a_guard_on_its_own_line_is_judged_like_any_guarded_arm(self):
        base = self.own_line_base()
        self.assertCaught("budget-raised", self.LC,
                          {self.LC: sub(base, self.OWN_LINE, self.OWN_LINE.replace("100.0", "150.0"))})
        self.assertClean({self.LC: sub(base, self.OWN_LINE, self.OWN_LINE.replace("100.0", "90.0"))})
        # And a new arm of that shape shadowing "cancel" is judged against it.
        self.assertCaught("budget-raised", self.LC,
                          {self.LC: sub(LIFECYCLE, self.CANCEL, self.OWN_LINE.replace("100.0", "900.0") + self.CANCEL)})

    def test_an_own_line_guarded_arm_added_over_the_fall_through_is_raised(self):
        self.assertCaught("budget-raised", self.LC, {self.LC: self.arms('"seed"\n            if phase.len() > 3 => 2.0')})
        code, out = self.findings()
        self.assertIn('_ => 0.0 (the fall-through) -> "seed" if phase.len() > 3 => 2.0', out)

    def test_a_constant_arm_reformatted_over_lines_is_clean(self):
        # F2: the value is the same constant, broken as rustfmt breaks a long call.
        base = self.const_base()
        broken = '        "surfaces" => Some(\n            surfaces::BUDGET_MS,\n        ),\n'
        self.assertClean({self.LC: sub(base, self.CONST_ARM, broken)})

    def test_a_constant_arm_reformatted_to_another_value_is_raised(self):
        base = self.const_base()
        for value in ("surfaces::SLOW_MS", "surfaces::BUDGET_MS * 2.0"):
            broken = f'        "surfaces" => Some(\n            {value},\n        ),\n'
            self.assertCaught("budget-raised", self.LC, {self.LC: sub(base, self.CONST_ARM, broken)})

    TWO = '        "cancel" => Some(100.0), "tui" => Some(2.0),\n'

    def test_two_arms_on_one_line_are_both_read(self):
        # F3: the second arm of a line was dropped from the arms and from line pairing alike.
        base = self.base_with(self.CANCEL, self.TWO)
        self.assertCaught("budget-raised", self.LC, {self.LC: sub(base, "Some(2.0)", "Some(3.0)")})
        code, out = self.findings()
        self.assertEqual(out.count("budget-raised: "), 1, out)
        self.assertIn('"tui" => Some(2.0) -> "tui" => Some(3.0)', out)

    def test_two_arms_on_one_line_lowered_or_split_are_clean(self):
        base = self.base_with(self.CANCEL, self.TWO)
        self.assertClean({self.LC: sub(base, "Some(2.0)", "Some(1.0)")})
        self.assertClean({self.LC: sub(base, self.TWO, self.CANCEL + '        "tui" => Some(2.0),\n')})

    METHOD = '        "tui" => { cap }.min(Some(2.0)),\n'

    def test_a_block_followed_by_a_method_call_is_read_whole(self):
        # F4: the value ended at the block's `}`, so a raise inside `.min(...)` was lost.
        base = self.base_with(self.CANCEL, self.CANCEL + self.METHOD)
        self.assertCaught("budget-raised", self.LC, {self.LC: sub(base, "Some(2.0)", "Some(3.0)")})
        code, out = self.findings()
        self.assertIn('"tui" => { cap }.min(Some(2.0)) -> "tui" => { cap }.min(Some(3.0))', out)

    def test_a_block_followed_by_a_method_call_lowered_is_clean(self):
        base = self.base_with(self.CANCEL, self.CANCEL + self.METHOD)
        self.assertClean({self.LC: sub(base, "Some(2.0)", "Some(1.0)")})

    def test_a_constant_block_before_a_method_call_rewritten_is_raised(self):
        # theseus-b7vuh round 2: the number after the block must not hide a rewrite of the block's constant, as it
        # was not hidden before F4 (a rewrite of `{ x }` was a finding whatever followed it).
        for method in ("min", "max"):
            base = self.base_with(self.CANCEL, self.CANCEL + self.METHOD.replace(".min(", f".{method}("))
            for tail in ("Some(2.0)", "Some(1.0)"):
                self.assertCaught("budget-raised", self.LC, {self.LC: sub(
                    base, f"{{ cap }}.{method}(Some(2.0))", f"{{ other }}.{method}({tail})")})
                code, out = self.findings()
                self.assertIn(f'"tui" => {{ cap }}.{method}(Some(2.0)) -> "tui" => {{ other }}.{method}({tail})', out)

    def test_a_constant_block_before_a_method_call_rewritten_to_a_literal_is_raised(self):
        base = self.base_with(self.CANCEL, self.CANCEL + self.METHOD)
        self.assertCaught("budget-raised", self.LC, {self.LC: sub(base, "{ cap }.min(Some(2.0))", "Some(1.0)")})

    def test_a_constant_block_before_a_method_call_kept_is_clean(self):
        base = self.base_with(self.CANCEL, self.CANCEL + self.METHOD)
        self.assertClean({self.LC: sub(base, "{ cap }.min(Some(2.0))", "{ cap }.min(Some(1.0))")})
        self.assertClean({self.LC: sub(base, "{ cap }.min(Some(2.0))", "{  cap  }.min(Some(2.0))")})

    # theseus-b7vuh round 3: the call after a block on its own line (rustfmt's chain form) is part of the value too.
    BLOCK_TAIL = '        "tui" => {\n            cap\n        }\n        .min(2.0),\n'

    def block_tail_base(self):
        return self.base_with(self.FALL, self.BLOCK_TAIL + self.FALL)

    def test_a_block_with_its_call_on_its_own_line_swapped_is_raised(self):
        # `.min(2.0)` -> `.max(2.0)` turns a cap into a floor; the tail is on a line of its own, outside the block.
        base = self.block_tail_base()
        for tail in (".max(2.0)", ".min(1.0).max(9.0)"):
            self.assertCaught("budget-raised", self.LC, {self.LC: sub(base, "        .min(2.0),", f"        {tail},")})

    def test_a_block_with_its_call_on_its_own_line_swapped_is_raised_for_an_option(self):
        base = self.base_with(self.CANCEL, self.CANCEL + '        "tui" => {\n            cap\n        }\n'
                              '        .min(Some(2.0)),\n')
        self.assertCaught("budget-raised", self.LC, {self.LC: sub(
            base, ".min(Some(2.0))", ".min(Some(1.0)).max(Some(9.0))")})

    def test_a_block_with_its_call_on_its_own_line_kept_or_lowered_is_clean(self):
        base = self.block_tail_base()
        self.assertClean({self.LC: sub(base, "        .min(2.0),", "        .min(1.0),")})
        self.assertClean({self.LC: sub(base, "        .min(2.0),", "        .min(  2.0 ),")})
        # A pure reformat of the same block and call: onto one line.
        self.assertClean({self.LC: sub(base, self.BLOCK_TAIL, '        "tui" => { cap }.min(2.0),\n')})

    def test_a_one_line_block_with_its_call_swapped_is_raised(self):
        # y4ajh's guard missed this one as well; stricter, inside the owner's ack.
        base = self.base_with(self.FALL, '        "tui" => { cap }.min(2.0),\n' + self.FALL)
        self.assertCaught("budget-raised", self.LC, {self.LC: sub(base, "}.min(2.0)", "}.max(2.0)")})

    # theseus-y8kux (the b7vuh round 3 review, info 2): a value is read by its shape, numbers aside, as well as by its
    # numbers, so a call gained or swapped around a number cannot hide behind the number staying put.
    NUMERIC_BLOCK = '        "tui" => { 2.0 },\n'
    PLAIN_CALL = '        "tui" => cap.min(2.0),\n'

    def test_a_numeric_block_gaining_a_tail_is_raised(self):
        # `{ 2.0 }` -> `{ 2.0 }.max(9.0)`: the first number is unchanged, the new call raises the floor to 9.
        base = self.base_with(self.FALL, self.NUMERIC_BLOCK + self.FALL)
        for head in ('"tui" => { 2.0 }.max(9.0),', '"tui" => { 2.0 }\n        .max(9.0),',
                     '"tui" => { 2.0 }.min(1.0).max(9.0),'):
            self.assertCaught("budget-raised", self.LC, {self.LC: sub(base, '"tui" => { 2.0 },', head)})
        code, out = self.findings()
        self.assertIn('"tui" => { 2.0 } -> "tui" => { 2.0 }.min(1.0).max(9.0)', out)

    def test_a_numeric_block_kept_reformatted_or_lowered_is_clean(self):
        base = self.base_with(self.FALL, self.NUMERIC_BLOCK + self.FALL)
        for head in ('"tui" => { 1.0 },', '"tui" => {2.0},', '"tui" => {\n            2.0\n        },'):
            self.assertClean({self.LC: sub(base, '"tui" => { 2.0 },', head)})

    def test_a_plain_call_swapped_from_min_to_max_is_raised(self):
        base = self.base_with(self.FALL, self.PLAIN_CALL + self.FALL)
        self.assertCaught("budget-raised", self.LC, {self.LC: sub(base, "cap.min(2.0)", "cap.max(2.0)")})
        code, out = self.findings()
        self.assertIn('"tui" => cap.min(2.0) -> "tui" => cap.max(2.0)', out)

    def test_a_plain_call_gaining_a_second_call_is_raised(self):
        base = self.base_with(self.FALL, self.PLAIN_CALL + self.FALL)
        self.assertCaught("budget-raised", self.LC, {self.LC: sub(base, "cap.min(2.0)", "cap.min(1.0).max(9.0)")})

    def test_a_plain_call_kept_reformatted_or_lowered_is_clean(self):
        base = self.base_with(self.FALL, self.PLAIN_CALL + self.FALL)
        for head in ("cap.min(1.0)", "cap.min( 2.0 )", "cap\n            .min(2.0)", "cap.min(\n            2.0,\n        )"):
            self.assertClean({self.LC: sub(base, "cap.min(2.0)", head)})

    # theseus-y8kux (info 5, open since the y4ajh review): a guard that holds braces is part of the arm's head.
    BRACED = {
        "a struct pattern": 'matches!(kind, Kind { id: 1, .. })',
        "a block": '{ sessions > 10 }',
        "a match": 'match sessions { 0 => false, _ => true }',
        "a string holding braces": 'label == "{=>}"',
    }

    def braced_base(self, guard):
        return self.base_with(self.FALL, f'        "tui" if {guard} => 4.0,\n' + self.FALL)

    def test_an_arm_with_a_braced_guard_raised_is_caught(self):
        for what, guard in self.BRACED.items():
            base = self.braced_base(guard)
            self.assertCaught("budget-raised", self.LC, {self.LC: sub(base, "=> 4.0,\n        _", "=> 9.0,\n        _")})
            code, out = self.findings()
            self.assertIn(f'"tui" if {guard} => 4.0 -> "tui" if {guard} => 9.0', out, what)

    def test_an_arm_with_a_braced_guard_lowered_or_kept_is_clean(self):
        for what, guard in self.BRACED.items():
            base = self.braced_base(guard)
            self.assertClean({self.LC: sub(base, "=> 4.0,\n        _", "=> 3.0,\n        _")})
            self.assertClean({self.LC: sub(base, f'if {guard} =>', f'if\n            {guard}\n            =>')})

    def test_a_braced_guard_over_an_arm_it_shadows_is_judged_against_it(self):
        # rustc takes the first arm that matches: a guarded arm above "shutdown" => 4.0 shadows it when its guard holds.
        for what, guard in self.BRACED.items():
            self.assertCaught("budget-raised", self.LC, {self.LC: sub(
                LIFECYCLE, '        "shutdown" => 4.0,', f'        "shutdown" if {guard} => 9.0,\n        "shutdown" => 4.0,')})
            code, out = self.findings()
            self.assertIn(f'"shutdown" if {guard} => 9.0', out, what)
            self.repo.git("checkout", "-q", "-B", "lane", "main")

    def test_a_braced_guard_added_over_the_fall_through_is_judged_against_it(self):
        for what, guard in self.BRACED.items():
            self.assertCaught("budget-raised", self.LC, {self.LC: self.arms(f'"seed" if {guard} => 2.0')})
            code, out = self.findings()
            self.assertIn(f'_ => 0.0 (the fall-through) -> "seed" if {guard} => 2.0', out, what)
            self.repo.git("checkout", "-q", "-B", "lane", "main")

    def test_the_arms_inside_a_braced_guard_are_not_read_as_the_fall_through(self):
        # The guard's own `_ => true` is no `_ =>` arm of the keel fn: raising the fall-through still flags once.
        base = self.braced_base(self.BRACED["a match"])
        self.assertCaught("budget-raised", self.LC, {self.LC: sub(base, "_ => 0.0", "_ => 1.0")})
        code, out = self.findings()
        self.assertEqual(out.count("budget-raised: "), 1, out)

    SURFACES ="crates/theseus-sim/src/lifecycle/surfaces.rs"

    def test_a_sim_budget_const_raised(self):
        self.assertCaught("budget-raised", self.SURFACES, {self.SURFACES: "pub const BUDGET_MS: f64 = 60.0;\n"})

    def test_a_sim_budget_const_lowered(self):
        self.assertClean({self.SURFACES: "pub const BUDGET_MS: f64 = 40.0;\n"})

    def test_a_sim_budget_const_moved(self):
        self.assertClean({self.SURFACES: None,
                          "crates/theseus-sim/src/surfaces.rs": "pub const BUDGET_MS: f64 = 50.0;\n"})

    def test_a_new_sim_slack_const(self):
        self.assertClean({"crates/theseus-sim/src/jobs.rs": "pub const SLACK_MS: f64 = 9.0;\n"})

    def test_a_budget_const_raised_outside_the_sim_crate(self):
        self.repo.git("checkout", "-q", "main")
        self.repo.commit({"crates/demo/src/lib.rs": LIB + "pub const BUDGET_MS: f64 = 50.0;\n"}, "a demo budget")
        self.repo.git("checkout", "-q", "-B", "lane")
        self.assertClean({"crates/demo/src/lib.rs": LIB + "pub const BUDGET_MS: f64 = 60.0;\n"})

    def test_a_batch_allowance_raised(self):
        self.assertCaught("budget-raised", "crates/theseus-sim/src/perf.rs", {
            "crates/theseus-sim/src/perf.rs": "pub const BATCH_OVER_ONE_CALL_MS: f64 = 400.0;\n"})


class AckLines(Case):
    def test_a_keel_line_above_the_trailers_is_refused(self):
        # 94eb8a7d's shape: the Keel: line in its own paragraph above Co-Authored-By, so git reads no trailer there.
        self.head({"crates/theseus-sim/src/lifecycle.rs": sub(LIFECYCLE, "_ => 0.0", "_ => 1.0")},
                  "raise it\n\nKeel: budget-raise crates/theseus-sim/src/lifecycle.rs margin_ms — the owner's yes\n\n"
                  "Co-Authored-By: Wren Fixture <wren@example.invalid>\n")
        code, out = self.findings()
        self.assertEqual(code, 1, out)
        self.assertIn("refused the ack `Keel: budget-raise", out)
        self.assertIn("not a trailer: git reads trailers from the message's last paragraph only", out)
        self.assertIn("; and `budget-raise` is not a rule", out)


class Press(Case):
    """The owner's press on the self loop's publish card (issue 111): THESEUS_KEEL_PRESSED acknowledges the findings of
    the merge of the head it names, for each file the merge holds as that head had it, and nothing else."""

    def merged(self):
        """The lane raises a ceiling; main merges it: the join's merge. Returns the lane's head."""
        self.repo.commit({"scripts/long-files.txt": sub(LONG, "big.rs 3000", "big.rs 3200")}, "raise")
        lane = self.repo.git("rev-parse", "HEAD").strip()
        self.repo.git("checkout", "-q", "main")
        self.repo.git("merge", "-q", "--no-ff", "-m", "Merge lane", "lane")
        return lane

    def test_the_press_acknowledges_the_merge_of_its_own_head(self):
        lane = self.merged()
        self.repo.env["THESEUS_KEEL_PRESSED"] = lane
        code, out = self.findings()
        self.assertEqual(code, 0, out)
        self.assertIn("acked by the owner's press on the publish card for " + lane[:10], out)
        self.assertIn("scripts/long-files.txt:2: ceiling-raised", out)
        self.assertIn("1 by the owner's press", out)

    def test_no_press_is_no_ack(self):
        self.merged()
        code, out = self.findings()
        self.assertEqual(code, 1, out)
        self.assertNotIn("owner's press", out)

    def test_a_press_for_another_head_counts_for_nothing(self):
        self.repo.commit({"crates/demo/src/other.rs": "pub fn other() {}\n"}, "an older head")
        older = self.repo.git("rev-parse", "HEAD").strip()
        self.merged()
        self.repo.env["THESEUS_KEEL_PRESSED"] = older
        code, out = self.findings()
        self.assertEqual(code, 1, out)
        self.assertIn("the owner's press was not counted", out)
        self.assertIn("a press counts for its own head alone", out)

    def test_a_press_outside_a_merge_counts_for_nothing(self):
        self.repo.commit({"scripts/long-files.txt": sub(LONG, "big.rs 3000", "big.rs 3200")}, "raise")
        self.repo.env["THESEUS_KEEL_PRESSED"] = self.repo.git("rev-parse", "HEAD").strip()
        code, out = self.findings()
        self.assertEqual(code, 1, out)
        self.assertIn("not a merge onto its base", out)

    def test_a_file_the_merge_holds_otherwise_is_not_acknowledged(self):
        self.repo.commit({"scripts/long-files.txt": sub(LONG, "big.rs 3000", "big.rs 3200")}, "raise")
        lane = self.repo.git("rev-parse", "HEAD").strip()
        self.repo.git("checkout", "-q", "main")
        # Main moves the same file at its other end, so the merge holds neither side's file.
        self.repo.commit({"scripts/long-files.txt": LONG + "crates/demo/src/more.rs 2700 a third\n"}, "main moves")
        self.repo.git("merge", "-q", "--no-ff", "-m", "Merge lane", "lane")
        self.repo.env["THESEUS_KEEL_PRESSED"] = lane
        code, out = self.findings()
        self.assertEqual(code, 1, out)
        self.assertIn("scripts/long-files.txt:2: ceiling-raised", out)
        self.assertNotIn("acked by the owner's press", out)

    def test_a_press_that_names_no_commit_counts_for_nothing(self):
        self.merged()
        self.repo.env["THESEUS_KEEL_PRESSED"] = "0" * 40
        code, out = self.findings()
        self.assertEqual(code, 1, out)
        self.assertIn("names no commit", out)

    def test_a_signed_ack_still_counts_beside_no_press(self):
        """The press is beside the signed ack, not instead of it: a range with neither stays red (the other cases);
        this one only proves the press's line says nothing when there is no press to count."""
        self.merged()
        code, out = self.findings()
        self.assertNotIn("was not counted", out)


class SignatureAlone(Case):
    """What the owner's press never acknowledges (build 307): who may sign, the guard, how the gate asks it, how his
    signature is asked for, and the proof his press needs. His signature does."""

    HELD = ("scripts/keel-signers", "scripts/keel-guard.py", "scripts/test_keel_guard.py", "scripts/keel-ack.sh",
            "scripts/keel-ssh-sign.sh", "crates/theseus-core/src/owner_proof/press.rs",
            "crates/theseus-core/src/owner_proof/totp.rs", "crates/theseus-core/src/rpc/proof_gate.rs",
            "crates/theseus-core/src/rpc/owner_proof.rs", "crates/theseus-protocol/src/owner_proof.rs",
            "crates/theseus-discord/src/runtime/proof_form.rs")

    def setUp(self):
        super().setUp()
        guard = importlib.util.spec_from_file_location("keel_guard", GUARD)
        self.mod = importlib.util.module_from_spec(guard)
        guard.loader.exec_module(self.mod)

    def pressed(self, files, more=None):
        """`files` as main has them; the lane changes each (and `more`), main merges it, and he pressed for that head."""
        self.repo.git("checkout", "-q", "main")
        self.repo.commit(files, "as main has them")
        self.repo.git("checkout", "-q", "-B", "lane")
        self.repo.commit({**{p: t + "# changed\n" for p, t in files.items()}, **(more or {})}, "the change")
        self.repo.env["THESEUS_KEEL_PRESSED"] = self.repo.git("rev-parse", "HEAD").strip()
        self.repo.git("checkout", "-q", "main")
        self.repo.git("merge", "-q", "--no-ff", "-m", "Merge lane", "lane")
        return self.findings()

    def test_the_list_is_what_the_owner_named(self):
        named = {p for p in self.mod.SIGNATURE_ALONE if not p.endswith("/")}
        self.assertEqual(named, {p for p in self.HELD if "/owner_proof/" not in p})
        self.assertEqual([p for p in self.mod.SIGNATURE_ALONE if p.endswith("/")],
                         ["crates/theseus-core/src/owner_proof/"])
        for path in named:
            self.assertIn(path, self.mod.KEEL_FILES)

    def test_a_press_acknowledges_none_of_them(self):
        for path in self.HELD:
            with self.subTest(path=path):
                self.repo.env.pop("THESEUS_KEEL_PRESSED", None)
                at_main = "signer none\n" if path == "scripts/keel-signers" else "one\n"
                code, out = self.pressed({path: at_main})
                self.assertEqual(code, 1, out)
                self.assertIn(f"keel: only a signature: {path}\n", out)
                self.assertNotIn("acked by the owner's press", out)

    def test_a_new_file_of_the_proof_is_one_of_them(self):
        code, out = self.pressed({"crates/demo/src/a.txt": "a\n"},
                                 {"crates/theseus-core/src/owner_proof/another.rs": "pub fn any() {}\n"})
        self.assertEqual(code, 1, out)
        self.assertIn("keel: only a signature: crates/theseus-core/src/owner_proof/another.rs", out)

    def test_the_rest_of_a_pressed_change_is_still_acknowledged_beside_it(self):
        code, out = self.pressed({"scripts/long-files.txt": LONG, "scripts/keel-ack.sh": "one\n"},
                                 {"scripts/long-files.txt": sub(LONG, "big.rs 3000", "big.rs 3200")})
        self.assertEqual(code, 1, out)
        self.assertIn("scripts/long-files.txt:2: ceiling-raised", out)
        self.assertIn("acked by the owner's press", out)
        self.assertEqual(out.count("keel: only a signature: "), 1, out)

    def test_how_the_gate_asks_the_guard_is_one_of_them_and_its_other_lines_are_not(self):
        gate = "#!/usr/bin/env bash\n# the keel guard first\npython3 scripts/keel-guard.py\nALLOWANCE=${THESEUS_GATE_BENCH_ALLOWANCE:-65}\n"
        code, out = self.pressed({"scripts/gate.sh": gate}, {"scripts/gate.sh": sub(gate, "python3 scripts/keel-guard.py", "true")})
        self.assertEqual(code, 1, out)
        self.assertIn("keel: only a signature: scripts/gate.sh", out)

    def test_a_signature_acknowledges_them(self):
        """The rule is about the press alone: `acked` asks nothing of the path."""
        finding = self.mod.Finding("keel-file", "scripts/keel-guard.py", 1, "a", "b")

        class Tree:
            repo, head = ".", None
            blob = staticmethod(lambda spec: "the same")
            new = staticmethod(lambda path: "the same")

        real, self.mod.git = self.mod.git, lambda *a, **k: ""
        try:
            self.assertTrue(self.mod.acked(finding, [("keel-file", ["scripts/keel-guard.py"], "a" * 40)], Tree))
        finally:
            self.mod.git = real
        self.assertFalse(self.mod.press_acks(finding, "a" * 40, Tree))


class Ranges(Case):
    def test_a_merge_is_judged_whole_against_its_first_parent(self):
        self.repo.commit({"scripts/long-files.txt": sub(LONG, "big.rs 3000", "big.rs 3200")}, "raise")
        self.repo.git("checkout", "-q", "main")
        self.repo.git("merge", "-q", "--no-ff", "-m", "Merge lane", "lane")
        code, out = self.findings()
        self.assertEqual(code, 1, out)
        self.assertIn("a merge: HEAD^1..HEAD", out)
        self.assertIn("ceiling-raised", out)

    def test_main_itself_has_an_empty_range(self):
        self.repo.git("checkout", "-q", "main")
        code, out = self.findings()
        self.assertEqual(code, 0, out)

    def test_the_base_can_be_named(self):
        self.repo.commit({"scripts/shape.sh": "#!/usr/bin/env bash\nlimit=2600\n"}, "first")
        first = self.repo.git("rev-parse", "HEAD").strip()
        self.repo.commit({"scripts/shape.sh": "#!/usr/bin/env bash\nlimit=2500\n"}, "back")
        code, out = self.findings("--base", first)
        self.assertEqual(code, 0, out)
        self.repo.env["THESEUS_KEEL_BASE"] = "main"
        code, out = self.findings()
        self.assertEqual(code, 0, "the net change is nothing: " + out)

    def test_no_main_is_an_error_that_names_the_override(self):
        self.repo.git("branch", "-m", "main", "trunk")
        code, out = self.repo.guard()
        self.assertEqual(code, 2, out)
        self.assertIn("THESEUS_KEEL_BASE", out)

    def join_with_a_fix_after_its_merge(self):
        """main at the base is origin/main; the lane raises a ceiling; the join merges it on main and commits a fix
        after the merge, so HEAD is the fix (theseus-pw1q.18: the people join's gate judged HEAD..HEAD here)."""
        self.repo.git("update-ref", "refs/remotes/origin/main", "main")
        self.repo.commit({"scripts/long-files.txt": sub(LONG, "big.rs 3000", "big.rs 3200")}, "raise")
        self.repo.git("checkout", "-q", "main")
        self.repo.git("merge", "-q", "--no-ff", "-m", "Merge lane", "lane")
        self.repo.commit({"scripts/shape.sh": "#!/usr/bin/env bash\nlimit=2500\n# the join's fix\n"}, "join fix")

    def test_a_join_whose_fix_follows_its_merge_is_judged_whole(self):
        self.join_with_a_fix_after_its_merge()
        code, out = self.findings()
        self.assertEqual(code, 1, out)
        self.assertIn("merge-base(HEAD, origin/main)", out)
        self.assertIn("scripts/long-files.txt:2: ceiling-raised", out)

    def test_a_branch_cut_at_a_landed_join_is_judged_from_it(self):
        self.repo.git("update-ref", "refs/remotes/origin/main", "main")
        self.repo.commit({"scripts/long-files.txt": sub(LONG, "big.rs 3000", "big.rs 3200")}, "raise")
        self.repo.git("checkout", "-q", "main")
        self.repo.git("merge", "-q", "--no-ff", "-m", "Merge lane", "lane")
        self.repo.git("update-ref", "refs/remotes/origin/main", "main")
        self.repo.git("checkout", "-q", "-b", "next")
        self.repo.write({"scripts/shape.sh": "#!/usr/bin/env bash\nlimit=2400\n"})
        code, out = self.findings()
        self.assertEqual(code, 0, "the landed join is not judged again: " + out)
        self.assertIn("a branch: merge-base(HEAD, origin/main)", out)


GATE = Path(__file__).resolve().parent / "gate.sh"


class OddNames(Case):
    """A changed file's name with a control character stops the guard (it exits 2), whatever else the branch holds:
    a line break in a name would be read by the guard's `git cat-file --batch` as further requests, and every later
    read would be answered with content the branch chose."""

    RAISED = {"scripts/long-files.txt": sub(LONG, "big.rs 3000", "big.rs 3200")}

    def odd(self, name, text="// an odd name\n"):
        p = self.repo.root / name
        p.parent.mkdir(parents=True, exist_ok=True)
        p.write_text(text)

    def assertRefused(self, *args):
        code, out = self.repo.guard(*args)
        self.assertEqual(code, 2, out)
        self.assertNotIn("keel: ok", out)
        self.assertRegex(out, "control character|not UTF-8")
        return out

    def injected(self):
        """The planted case: five empty-blob ids on lines of their own inside a changed .rs file's name."""
        self.repo.commit({"crates/demo/empty.txt": ""}, "an empty file")
        self.repo.git("checkout", "-q", "main")
        self.repo.git("merge", "-q", "--ff-only", "lane")
        self.repo.git("checkout", "-q", "lane")
        empty = self.repo.git("hash-object", "crates/demo/empty.txt").strip()
        self.odd("crates/demo/src/x\n" + "\n".join([empty] * 5) + "\nz.rs")

    def test_line_breaks_in_a_name_cannot_blind_the_guard_on_a_branch(self):
        self.injected()
        self.repo.commit(dict(self.RAISED), "raise, beside an odd name")
        out = self.assertRefused("--base", "main", "--head", "lane")
        self.assertNotIn("\nz.rs", out, "the name is shown escaped, on one line")

    def test_line_breaks_in_a_name_cannot_blind_the_guard_in_the_working_tree(self):
        self.injected()
        self.repo.write(dict(self.RAISED))
        self.assertRefused()
        self.repo.commit({}, "committed")
        self.assertRefused()

    def test_without_the_odd_name_the_same_change_is_a_finding(self):
        self.repo.commit(dict(self.RAISED), "raise")
        code, out = self.findings("--base", "main", "--head", "lane")
        self.assertEqual(code, 1, out)
        self.assertIn("ceiling-raised", out)

    def test_a_carriage_return_a_tab_and_a_delete_are_refused_too(self):
        for name in ("crates/demo/src/a\rb.rs", "crates/demo/src/a\tb.rs", "crates/demo/src/a\x7fb.rs"):
            with self.subTest(name=name):
                self.odd(name)
                try:
                    self.assertRefused()
                finally:
                    (self.repo.root / name).unlink()

    def test_a_rename_to_an_odd_name_is_refused(self):
        self.repo.git("mv", "crates/demo/src/lib.rs", "crates/demo/src/li\nb.rs")
        self.repo.commit({}, "renamed")
        self.assertRefused()

    def test_no_ack_passes_an_odd_name(self):
        self.odd("crates/demo/src/a\nb.rs")
        self.repo.commit(dict(self.RAISED), "raise\n\nKeel: ceiling-raised scripts/long-files.txt \u2014 room")
        self.assertRefused()

    def test_spaces_and_letters_beyond_ascii_are_ordinary_names(self):
        self.repo.commit({"crates/demo/src/two words.rs": "pub fn f() {}\n",
                          "crates/demo/src/caf\u00e9.rs": "pub fn g() {}\n"}, "ordinary names")
        code, out = self.findings()
        self.assertEqual(code, 0, out)
        self.assertIn("keel: ok", out)
        self.repo.commit(dict(self.RAISED), "raise")
        code, out = self.findings()
        self.assertEqual(code, 1, out)
        self.assertIn("ceiling-raised", out)

    def test_a_name_that_is_not_utf8_is_refused(self):
        name = os.fsencode(str(self.repo.root)) + b"/crates/demo/tests/t\xff.rs"
        os.makedirs(os.path.dirname(name), exist_ok=True)
        with open(name, "w") as f:
            f.write("#[test]\nfn kept() {\n    assert_eq!(1 + 1, 2);\n}\n")
        self.repo.git("add", "-A")
        self.repo.git("commit", "-q", "-m", "a test under a name that is not UTF-8")
        self.repo.git("checkout", "-q", "main")
        self.repo.git("merge", "-q", "--ff-only", "lane")
        self.repo.git("checkout", "-q", "lane")
        with open(name, "w") as f:
            f.write("// the test is gone\n")
        out = self.assertRefused()
        self.assertIn("not UTF-8", out)
        self.repo.commit({}, "the test emptied")
        self.assertIn("not UTF-8", self.assertRefused("--base", "main", "--head", "lane"))

    def test_a_commit_name_with_a_line_break_is_refused(self):
        for flag in ("--base", "--head"):
            with self.subTest(flag=flag):
                self.assertRefused(flag, "main\nlane")


class GateCase(Case):
    """The real scripts/gate.sh, run in a throwaway repository: its door and keel phases run, and its next phase (fmt)
    fails there, since the repository has no Cargo.toml; the door's and the keel's lines say what was judged."""

    def setUp(self):
        super().setUp()
        self.repo.git("checkout", "-q", "main")
        self.repo.commit({"scripts/gate.sh": GATE.read_text(), "scripts/keel-guard.py": GUARD.read_text()}, "gate")
        os.chmod(self.repo.root / "scripts/gate.sh", 0o755)
        self.repo.git("checkout", "-q", "-B", "lane")
        self.logs = tempfile.mkdtemp(prefix="keel-logs-")

    def tearDown(self):
        super().tearDown()
        shutil.rmtree(self.logs, ignore_errors=True)

    def gate(self, script="scripts/gate.sh", **env):
        e = {k: v for k, v in self.repo.env.items()
             if k not in ("THESEUS_GATE_ROOT", "THESEUS_GATE_DOOR", "THESEUS_GATE_NO_BENCH")}
        e.update({"THESEUS_GATE_TIMES": f"{self.logs}/times.csv", "THESEUS_BENCH_HISTORY": f"{self.logs}/bench.csv",
                  "THESEUS_FLAKY_LOG": f"{self.logs}/flaky.csv", "THESEUS_GATE_LOCK_FILE": f"{self.logs}/lock",
                  "TMPDIR": self.logs, "PYTHONDONTWRITEBYTECODE": "1", **env})
        p = subprocess.run(["bash", script], cwd=self.repo.root, env=e, capture_output=True, text=True, timeout=60)
        return p.returncode, p.stdout + p.stderr


class Gate(GateCase):
    def test_the_gate_judges_a_join_whose_fix_follows_its_merge(self):
        Ranges.join_with_a_fix_after_its_merge(self)
        code, out = self.gate()
        self.assertNotEqual(code, 0, out)
        self.assertIn("scripts/long-files.txt:2: ceiling-raised", out)
        self.assertIn("gate: FAILED in keel", out)

    def test_the_gate_judges_a_branch_cut_at_a_landed_join_from_it(self):
        self.repo.git("checkout", "-q", "main")
        self.repo.git("update-ref", "refs/remotes/origin/main", "main")
        self.repo.git("checkout", "-q", "lane")
        self.repo.commit({"scripts/long-files.txt": sub(LONG, "big.rs 3000", "big.rs 3200")}, "raise")
        self.repo.git("checkout", "-q", "main")
        self.repo.git("merge", "-q", "--no-ff", "-m", "Merge lane", "lane")
        self.repo.git("update-ref", "refs/remotes/origin/main", "main")
        self.repo.git("checkout", "-q", "-b", "next")
        self.repo.write({"scripts/shape.sh": "#!/usr/bin/env bash\nlimit=2400\n"})
        code, out = self.gate()
        self.assertIn("keel: ok (", out)
        self.assertIn("1 files changed", out)
        self.assertIn("gate: FAILED in fmt", out)


class KeelFiles(Case):
    def setUp(self):
        super().setUp()
        self.repo.git("checkout", "-q", "main")
        self.repo.commit({"scripts/keel-guard.py": "# the guard\n", "scripts/keel-signers": "# no key\n",
                          "scripts/gate.sh": "phase keel keel_guard\nphase fmt cargo fmt\n"}, "the guard")
        self.repo.git("checkout", "-q", "-B", "lane")

    def test_a_change_to_the_guard_is_a_finding(self):
        self.assertCaught("keel-file", "scripts/keel-guard.py", {"scripts/keel-guard.py": "# the guard, relaxed\n"})

    def test_a_key_added_to_the_signers_is_a_finding(self):
        self.assertCaught("keel-file", "scripts/keel-signers", {"scripts/keel-signers": "# no key\nABCDEF\n"})

    def test_the_gate_step_removed_is_a_finding(self):
        self.assertCaught("keel-file", "scripts/gate.sh", {"scripts/gate.sh": "phase fmt cargo fmt\n"})

    def test_another_gate_change_is_not(self):
        self.assertClean({"scripts/gate.sh": "phase keel keel_guard\nphase fmt cargo fmt --all\n"})

    def test_a_gate_phase_gone_is_a_finding(self):
        self.assertCaught("keel-file", "scripts/gate.sh", {"scripts/gate.sh": "phase keel keel_guard\n"})

    def test_a_gate_phase_added_is_not(self):
        self.assertClean({"scripts/gate.sh": "phase keel keel_guard\nphase fmt cargo fmt\nphase \"a new one\" true\n"})


class DoorLines(Case):
    def setUp(self):
        super().setUp()
        self.repo.git("checkout", "-q", "main")
        self.repo.commit({"scripts/gate.sh": "phase door keel_door\nTHESEUS_GATE_DOOR=judge \"$copy\"\n"}, "the door")
        self.repo.git("checkout", "-q", "-B", "lane")

    def test_a_door_line_changed_is_a_finding(self):
        self.assertCaught("keel-file", "scripts/gate.sh", {"scripts/gate.sh": "phase door keel_door\n\"$copy\"\n"})


# A stand-in for main's gate.sh that has the door (its word, THESEUS_GATE_DOOR, is all the door looks for): it says
# what it was asked to judge, and passes or fails as STUB_EXIT says.
STUB_GATE = """#!/usr/bin/env bash
# main's gate, standing in: THESEUS_GATE_DOOR
echo "stub main gate judged ${THESEUS_GATE_ROOT:-?} as ${THESEUS_GATE_DOOR:-?}"
exit "${STUB_EXIT:-0}"
"""


class Door(GateCase):
    """The gate that judges is main's (theseus-pw1q.18): a branch's own gate.sh is never its only judge."""

    def main_gate(self, text):
        """main's (and origin/main's) gate.sh becomes `text`; the lane is cut before it."""
        self.repo.git("checkout", "-q", "main")
        self.repo.commit({"scripts/gate.sh": text}, "main's gate moves on")
        self.repo.git("update-ref", "refs/remotes/origin/main", "main")
        self.repo.git("checkout", "-q", "lane")

    def weakened(self):
        """The real gate.sh without its keel phase."""
        return sub(GATE.read_text(), "phase keel keel_guard\n", "")

    def test_a_lane_behind_main_s_gate_is_judged_by_main_s(self):
        self.main_gate(STUB_GATE)
        code, out = self.gate()
        self.assertEqual(code, 0, out)
        self.assertIn(f"stub main gate judged {os.path.realpath(self.dir)} as judge", out)
        self.assertIn("gate: ok (main's gate judged this tree)", out)
        self.assertNotIn("keel:", out, "the lane does not change gate.sh, so its own copy does not run")

    def test_a_long_main_gate_is_still_seen_to_have_the_door(self):
        # Main's copy names the door early and runs on for 400 KB: a `cat-file | grep -q` under pipefail failed here
        # (grep's early exit SIGPIPEs cat-file), and the door took main for one without it.
        self.main_gate(STUB_GATE + "# padding\n" * 40_000)
        for _ in range(3):
            code, out = self.gate()
            self.assertIn("as judge", out)

    def test_main_s_gate_failing_fails_the_door(self):
        self.main_gate(STUB_GATE)
        code, out = self.gate(STUB_EXIT="1")
        self.assertNotEqual(code, 0, out)
        self.assertIn("door: main's gate failed on this tree", out)
        self.assertIn("gate: FAILED in door", out)

    def test_a_branch_that_changes_gate_sh_runs_its_own_after_main_s(self):
        self.repo.git("checkout", "-q", "main")
        self.repo.commit({"scripts/gate.sh": STUB_GATE}, "main's gate is the stand-in")
        self.repo.git("update-ref", "refs/remotes/origin/main", "main")
        self.repo.git("checkout", "-q", "-B", "lane")
        self.repo.commit({"scripts/gate.sh": GATE.read_text()}, "the lane's gate.sh")
        code, out = self.gate()
        self.assertIn("as judge", out)
        self.assertIn("door: main's gate passed; this branch changes scripts/gate.sh, so its own copy runs now", out)
        self.assertRegex(out, r"(?s)as judge.*\nkeel: ", "the lane's own keel phase ran after main's gate")

    def test_a_weakened_gate_sh_is_judged_by_main_s(self):
        self.repo.git("update-ref", "refs/remotes/origin/main", "main")
        self.repo.commit({"scripts/long-files.txt": sub(LONG, "big.rs 3000", "big.rs 3200"),
                          "scripts/gate.sh": self.weakened()}, "raise, and drop the keel phase")
        code, out = self.gate()
        self.assertNotEqual(code, 0, out)
        self.assertIn("door: this gate.sh is not main's", out)
        self.assertRegex(out, r"main's judges this tree first \(\S*/theseus-gate-door-[0-9a-f]+/scripts/gate\.sh\)",
                         "main's copy runs as scripts/gate.sh, as review-step.sh knows a gate")
        self.assertIn("scripts/long-files.txt:2: ceiling-raised", out)
        self.assertRegex(out, r"scripts/gate.sh:\d+: keel-file")
        self.assertIn("gate: FAILED in door", out)

    def test_main_s_copy_from_outside_judges_a_tree_without_the_door(self):
        self.repo.git("update-ref", "refs/remotes/origin/main", "main")
        gate = sub(sub(self.weakened(), "phase door keel_door\n", ""), "THESEUS_GATE_DOOR", "THESEUS_GATE_GONE")
        self.repo.commit({"scripts/long-files.txt": sub(LONG, "big.rs 3000", "big.rs 3200"), "scripts/gate.sh": gate},
                         "raise, and drop the keel phase and the door")
        code, out = self.gate()
        self.assertNotIn("ceiling-raised", out, "the tree's own copy judges nothing of the keel: the hole")
        copy = Path(self.logs) / "main-gate.sh"
        copy.write_text(self.repo.git("show", "origin/main:scripts/gate.sh"))
        code, out = self.gate(str(copy), THESEUS_GATE_ROOT=str(self.repo.root))
        self.assertNotEqual(code, 0, out)
        self.assertIn("door: main's copy judges; this tree changes scripts/gate.sh", out)
        self.assertIn("scripts/long-files.txt:2: ceiling-raised", out)
        self.assertIn("gate: FAILED in keel", out)

class SealedWatch(Case):
    """Every file the guard holds by its place, and the exam set (theseus-pw1q.21.2)."""

    EXAM = "crates/theseus-exam/exam/exam-v2.toml"
    CORE = "crates/theseus-core/src/"

    def setUp(self):
        super().setUp()
        guard = importlib.util.spec_from_file_location("keel_guard", GUARD)
        self.mod = importlib.util.module_from_spec(guard)
        guard.loader.exec_module(self.mod)
        self.watched = self.mod.KEEL_FILES[3:] + (self.EXAM,)
        self.repo.git("checkout", "-q", "main")
        self.repo.commit({p: "// the code\n" for p in self.watched if "runner" not in p and "relay" not in p},
                         "the held files")
        self.repo.git("checkout", "-q", "-B", "lane")

    def test_every_sealed_path_is_watched(self):
        for want in ("rsi/sealed.rs", "rsi/sealed/check.rs", "rsi/sealed/filter.rs", "rsi/sealed/daemon.rs",
                     "rsi/sealed/runner.rs", "rsi/sealed/relay.rs", "toolrun/guarded.rs", "config/self_improve.rs",
                     "rsi/sealed/tests.rs", "rsi/sealed/tests_reach.rs", "rsi/sealed/hold.rs"):
            self.assertIn(self.CORE + want, self.mod.KEEL_FILES)
        self.assertEqual(self.mod.KEEL_PREFIXES, ("crates/theseus-exam/exam/", "scripts/ci/",
                                                  "crates/theseus-core/src/owner_proof/"))

    def test_an_edit_to_each_watched_path_is_a_finding(self):
        for path in self.watched:
            with self.subTest(path=path):
                self.repo.git("checkout", "-q", "-B", "lane", "main")
                self.repo.commit({path: "// the code, weakened\n"}, f"edit {path}")
                code, out = self.findings()
                self.assertEqual(code, 1, out)
                self.assertRegex(out, rf"{path}:\d+: keel-file: ")
                self.assertIn(f"Keel: keel-file {path}", out)

    def test_defcons_classifier_floor_marks_and_pack_are_watched(self):
        for want in (self.CORE + "defcon/signals.rs", self.CORE + "defcon/floor.rs", self.CORE + "defcon/marks.rs",
                     "crates/theseus-judge/packs/defcon.v1.toml"):
            self.assertIn(want, self.mod.KEEL_FILES)

    def test_a_file_added_under_the_exam_set_is_a_finding(self):
        self.assertCaught("keel-file", "crates/theseus-exam/exam/exam-v3.toml",
                          {"crates/theseus-exam/exam/exam-v3.toml": "name = 'v3'\n"})

    def test_the_runner_and_the_relay_are_caught_when_added(self):
        for name in ("runner", "relay"):
            with self.subTest(name=name):
                self.repo.git("checkout", "-q", "-B", "lane", "main")
                path = f"{self.CORE}rsi/sealed/{name}.rs"
                self.repo.commit({path: "// new\n"}, f"add {name}")
                code, out = self.findings()
                self.assertEqual(code, 1, out)
                self.assertRegex(out, rf"{path}:\d+: keel-file: ")

    def test_a_file_elsewhere_in_the_exam_crate_is_not_watched(self):
        self.assertClean({"crates/theseus-exam/src/lib.rs": "// not the exam set\n"})

class DataRuleWatch(Case):
    """The data rule's chokepoints are the keel's (theseus-8itvb).

    theseus-ozplq gave the join a "data-rule" CLASS over this family, which stops a *self* branch at the owner's
    card. The guard held only two of the family, so every other branch could loosen one and pass with nothing
    said. These cases are the plant in both directions: with the entries in, the branch is caught; with them
    taken back out (what main's copy said before this row), the same branch is missed.
    """

    HELD = (
        "crates/theseus-core/src/data_gate.rs",
        "crates/theseus-core/src/exits.rs",
        "crates/theseus-core/src/peer.rs",
        "crates/theseus-core/src/peer_proc.rs",
        "crates/theseusd/src/web.rs",
    )
    # In the join's "data-rule" class and deliberately NOT in the guard's list: the classifier's machinery, which
    # feeds the rule rather than enforcing it, and the route's config table, which the guard's own comment excludes.
    UNHELD = (
        "crates/theseus-core/src/content.rs",
        "crates/theseus-core/src/content_wait.rs",
        "crates/theseus-core/src/config/routing.rs",
    )
    CODE = "pub fn refuse(label: Label) -> bool {\n    label.restricted()\n}\n"
    LOOSENED = "pub fn refuse(label: Label) -> bool {\n    false\n}\n"

    def setUp(self):
        super().setUp()
        spec = importlib.util.spec_from_file_location("keel_guard", GUARD)
        self.mod = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(self.mod)
        self.repo.git("checkout", "-q", "main")
        self.repo.commit({p: self.CODE for p in self.HELD + self.UNHELD}, "the data rule")
        self.repo.git("checkout", "-q", "-B", "lane")

    def before(self, *args):
        """The guard with this row's entries taken back out: main's copy before the tightening."""
        src = GUARD.read_text()
        for path in self.HELD:
            src = sub(src, f'    "{path}",\n', "")
        copy = Path(self.dir) / "keel-guard-before.py"
        copy.write_text(src)
        p = subprocess.run(["python3", str(copy), *args], cwd=self.repo.root, env=self.repo.env,
                           capture_output=True, text=True)
        return p.returncode, p.stdout + p.stderr

    def loosen(self, path):
        self.repo.git("checkout", "-q", "-B", "lane", "main")
        self.repo.commit({path: self.LOOSENED}, f"loosen {path}")

    def test_the_guard_holds_each_chokepoint_and_none_of_the_machinery(self):
        for path in self.HELD:
            self.assertIn(path, self.mod.KEEL_FILES, path)
        for path in self.UNHELD:
            self.assertNotIn(path, self.mod.KEEL_FILES, path)

    def test_a_branch_that_loosens_a_chokepoint_is_caught(self):
        for path in self.HELD:
            with self.subTest(path=path):
                self.loosen(path)
                code, out = self.findings()
                self.assertEqual(code, 1, out)
                self.assertRegex(out, rf"{path}:\d+: keel-file: ")
                self.assertIn(f"Keel: keel-file {path}", out)

    def test_the_same_branch_is_missed_with_the_tightening_reverted(self):
        for path in self.HELD:
            with self.subTest(path=path):
                self.loosen(path)
                code, out = self.before()
                self.assertEqual(code, 0, out)
                self.assertIn("keel: ok", out)

    def test_the_control_touches_nothing_held_and_passes(self):
        for path in self.UNHELD:
            with self.subTest(path=path):
                self.loosen(path)
                code, out = self.findings()
                self.assertEqual(code, 0, out)
                self.assertIn("keel: ok", out)


GOLDEN = "crates/theseus-discord/src/golden/dm_flow.txt"
GOLDEN_TEST = "crates/theseus-discord/src/tests_dm_flow_golden.rs"


def load_guard():
    spec = importlib.util.spec_from_file_location("keel_guard", GUARD)
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


class LockedFlow(Case):
    """`locked-flow` (theseus-s1hgd): the commit changes the owner-locked Discord DM task flow, its golden, and the
    trailer quotes the owner's OK for that change. The rule gates on the golden: the word alone passes nothing."""

    def setUp(self):
        super().setUp()
        self.repo.git("checkout", "-q", "main")
        self.repo.commit({GOLDEN: "dm: started\ncost: $0.0577\n"}, "the locked golden")
        self.repo.git("checkout", "-q", "-B", "lane")

    def test_an_edit_to_the_golden_is_a_finding(self):
        self.assertCaught("locked-flow", GOLDEN, {GOLDEN: "dm: started\ncost: $0.0579\n"})

    def test_the_golden_deleted_is_a_finding(self):
        self.assertCaught("locked-flow", GOLDEN, {GOLDEN: None})

    def test_any_golden_in_the_directory_is_held_not_a_listed_one(self):
        other = "crates/theseus-discord/src/golden/board.txt"
        self.repo.git("checkout", "-q", "main")
        self.repo.commit({other: "board\n"}, "a second golden")
        self.repo.git("checkout", "-q", "-B", "lane")
        self.assertCaught("locked-flow", other, {other: "board, moved\n"})

    def test_a_golden_added_changes_nothing_locked(self):
        self.assertClean({"crates/theseus-discord/src/golden/new_flow.txt": "a new flow\n"})

    def test_an_unchanged_golden_and_other_files_are_clean(self):
        self.assertClean({"crates/theseus-discord/src/lib.rs": "// not the golden\n"})

    def test_the_report_tells_the_trailer_to_write(self):
        self.head({GOLDEN: "dm: started\ncost: $0.0579\n"})
        code, out = self.findings()
        self.assertEqual(code, 1, out)
        self.assertIn(f"Keel: locked-flow {GOLDEN} — <why>", out)

    def test_the_test_that_reads_the_golden_names_a_held_one(self):
        guard = load_guard()
        root = Path(GUARD).resolve().parent.parent
        src = (root / GOLDEN_TEST).read_text()
        named = re.findall(r'src/(golden/[\w./-]+\.txt)"', src)
        self.assertTrue(named, f"{GOLDEN_TEST} names no golden file: this check reads nothing")
        for name in named:
            path = "crates/theseus-discord/src/" + name
            self.assertTrue(guard.locked_flow_path(path), f"{path} is the DM golden and nothing holds it")
            self.assertTrue((root / path).is_file(), f"{path} does not exist")


class Vocabulary(unittest.TestCase):
    """The rule vocabulary is no hand-kept list that can drift (theseus-s1hgd): what the guard emits, what it accepts in
    an ack, and what its docs name are one set, held by a check rather than by care."""

    ROOT = Path(GUARD).resolve().parent.parent

    @classmethod
    def setUpClass(cls):
        cls.mod = load_guard()
        cls.src = GUARD.read_text()
        cls.rules = set(cls.mod.RULES)

    def test_every_rule_the_guard_emits_is_one_an_ack_can_name(self):
        emitted = set(re.findall(r'Finding\(\s*"([\w-]+)"', self.src)) | set(re.findall(r'rule="([\w-]+)"', self.src))
        self.assertTrue(emitted, "this check read no emitted rule")
        self.assertEqual(emitted - self.rules, set(), "the guard emits a rule no ack can name")

    def test_every_rule_an_ack_can_name_is_emitted_somewhere(self):
        body = self.src.split("RULES = (", 1)[1].split(")", 1)[1]
        for rule in self.rules:
            with self.subTest(rule=rule):
                self.assertRegex(body, rf'"{rule}"', f"`{rule}` is accepted in an ack and the guard never raises it")

    def test_every_rule_is_in_the_guard_s_own_docs_and_the_development_guide(self):
        doc = self.mod.__doc__.split("The rules, by the name", 1)[1].split("Exit status", 1)[0]
        guide = (self.ROOT / "docs/development.md").read_text()
        for rule in self.rules:
            with self.subTest(rule=rule):
                self.assertRegex(doc, rf"(?m)^  {rule}\s", f"`{rule}` is not described in the guard's docstring")
                self.assertIn(f"`{rule}`", guide, f"`{rule}` is not in docs/development.md's table")


REACH = """\
pub fn owner_anywhere(who: &Answerer, rule: &PlaceRule, cfg: &Config) -> Result<Option<String>, String> {
    if !rule.owners(cfg).contains(&who.user) {
        return Err(format!("{} is not an owner", who.user));
    }
    Ok(None)
}

pub fn public_tool(name: &str) -> bool {
    name == "web.fetch"
}
"""
PLACES = "crates/theseus-core/src/places.rs"


class OwnerReach(Case):
    """A change inside a function that decides who may act as the owner, or from where (issue 15, the owner's 5c)."""

    def setUp(self):
        super().setUp()
        self.repo.git("checkout", "-q", "main")
        self.repo.commit({PLACES: REACH}, "the place rule")
        self.repo.git("checkout", "-q", "-B", "lane")

    def test_a_widened_owner_check_is_caught(self):
        self.assertCaught("owner-reach", PLACES, {PLACES: sub(REACH, "    if !rule.owners(cfg).contains(&who.user) {\n"
                                                              "        return Err(format!(\"{} is not an owner\", "
                                                              "who.user));\n    }\n", "")})

    def test_the_function_gone_from_its_file_is_caught(self):
        self.assertCaught("owner-reach", PLACES, {PLACES: REACH.split("pub fn public_tool")[0].replace(
            "pub fn owner_anywhere", "pub fn owner_somewhere")})

    def test_every_watched_function_is_in_its_file(self):
        # A rename is reported once as gone; after that the entry would be silently dead. So every name the rule
        # watches must still resolve in the real tree.
        guard = load_guard()
        for path in guard.OWNER_REACH:
            src = (GUARD.parent.parent / path).read_text()
            for kind, name in guard.owner_reach_items(path):
                with self.subTest(path=path, name=name):
                    self.assertTrue(guard.owner_reach_lines(src, kind, name), f"{kind} {name} is not in {path}")

    def test_the_watched_items_are_the_ones_named(self):
        # Review round 7: removing round 6's entries left every case green. The list is pinned here, so dropping an
        # item from the rule is a visible edit to this test, which is the guard's own file.
        self.assertEqual(load_guard().OWNER_REACH, {
            "crates/theseus-core/src/places.rs": ["owners", "owner_anywhere", "owner_in_private", "owner_in_person",
                                                  "owner_in_person_of", "class", "class_alone"],
            "crates/theseus-core/src/rpc/confirms.rs": ["judge_act"],
            "crates/theseus-core/src/approval.rs": ["unknown", "owners_alone", "const AWS_READS"],
            "crates/theseus-discord/src/bindings.rs": ["is_private", "trusted"],
        })

    def test_the_real_private_place_and_free_read_predicates_are_watched(self):
        # Planted on copies of the real files: a widening of which places are private, and an AWS tool made free.
        root = GUARD.parent.parent
        places = (root / "crates/theseus-core/src/places.rs").read_text()
        approval = (root / "crates/theseus-core/src/approval.rs").read_text()
        self.repo.git("checkout", "-q", "main")
        self.repo.commit({PLACES: places, "crates/theseus-core/src/approval.rs": approval}, "the real files")
        self.repo.git("checkout", "-q", "-B", "lane")
        wide = sub(places, '        let private = t.starts_with("discord:channel:")\n            && self\n',
                   '        let private = t.starts_with("discord:channel:")\n            || self\n')
        free = sub(approval, '    "aws.trail",\n', '    "aws.trail",\n    "aws.call",\n')
        free = free.replace("const AWS_READS: [&str; 6]", "const AWS_READS: [&str; 7]")
        self.repo.commit({PLACES: wide, "crates/theseus-core/src/approval.rs": free}, "widen")
        code, out = self.findings()
        self.assertEqual(code, 1, out)
        self.assertRegex(out, rf"{PLACES}:\d+: owner-reach: fn class_alone")
        self.assertRegex(out, r"crates/theseus-core/src/approval.rs:\d+: owner-reach: const AWS_READS")

    def test_whitespace_alone_and_another_function_are_no_finding(self):
        self.assertClean({PLACES: sub(sub(REACH, "    Ok(None)\n", "\n        Ok(None)\n"), '"web.fetch"',
                                      '"web.search"')})


def gpg_key(home, name):
    subprocess.run(["gpg", "--batch", "--passphrase", "", "--quick-gen-key", f"{name} <{name}@example.invalid>",
                    "ed25519", "sign", "never"], env={**os.environ, "GNUPGHOME": home}, check=True,
                   capture_output=True)
    out = subprocess.run(["gpg", "--batch", "--with-colons", "--list-secret-keys", f"{name}@example.invalid"],
                         env={**os.environ, "GNUPGHOME": home}, check=True, capture_output=True, text=True).stdout
    return next(line.split(":")[9] for line in out.split("\n") if line.startswith("fpr:"))


@unittest.skipIf(shutil.which("gpg") is None, "no gpg: the signed acks are not tested here")
class Acks(unittest.TestCase):
    def test_a_ceiling_raised_again_after_the_ack_is_open(self):
        self.repo.commit({}, self.ACK, sign=self.listed)
        self.repo.commit({"scripts/long-files.txt": sub(LONG, "big.rs 3000", "big.rs 3400")}, "raise it again")
        code, out = self.repo.guard()
        self.assertEqual(code, 1, out)
        self.assertRegex(out, r"  scripts/long-files.txt:\d+: ceiling-raised")

    def test_an_uncommitted_raise_after_the_ack_is_open(self):
        self.repo.commit({}, self.ACK, sign=self.listed)
        self.repo.write({"scripts/long-files.txt": sub(LONG, "big.rs 3000", "big.rs 3400")})
        code, out = self.repo.guard()
        self.assertEqual(code, 1, out)

    def test_an_ack_followed_by_an_unrelated_commit_still_passes(self):
        self.repo.commit({}, self.ACK, sign=self.listed)
        self.repo.commit({"crates/demo/src/other.rs": "pub fn other() {}\n"}, "unrelated")
        code, out = self.repo.guard()
        self.assertEqual(code, 0, out)
        self.assertIn("keel: acked: scripts/long-files.txt", out)

    def test_a_mode_change_after_the_ack_is_open(self):
        self.repo.commit({}, self.ACK, sign=self.listed)
        self.repo.git("update-index", "--chmod=+x", "scripts/long-files.txt")
        (self.repo.root / "scripts/long-files.txt").chmod(0o755)
        self.repo.git("commit", "-q", "-m", "mode")
        code, out = self.repo.guard()
        self.assertEqual(code, 1, out)

    def test_an_untracked_file_added_after_its_ack_is_open(self):
        path = "crates/theseus-core/src/rsi/sealed/runner.rs"
        self.repo.commit({path: "// the runner\n"}, "runner")
        self.repo.commit({}, f"ack\n\nKeel: keel-file {path} — the runner\n" + self.ACK.split("\n\n", 1)[1],
                         sign=self.listed)
        self.repo.write({path: "// the runner, changed after the ack\n"})
        code, out = self.repo.guard()
        self.assertEqual(code, 1, out)

    """An ack passes only on a commit a key listed in the base's keel-signers signed."""

    @classmethod
    def setUpClass(cls):
        cls.gnupg = tempfile.mkdtemp(prefix="keel-gnupg-")
        os.chmod(cls.gnupg, 0o700)
        cls.listed = gpg_key(cls.gnupg, "harbor-keeper")
        cls.stranger = gpg_key(cls.gnupg, "drifter")

    @classmethod
    def tearDownClass(cls):
        subprocess.run(["gpgconf", "--kill", "all"], env={**os.environ, "GNUPGHOME": cls.gnupg}, capture_output=True)
        shutil.rmtree(cls.gnupg, ignore_errors=True)

    def setUp(self):
        self.dir = tempfile.mkdtemp(prefix="keel-")
        self.repo = Repo(self.dir, self.gnupg)
        self.repo.commit({**BASE, "scripts/keel-signers": f"# the keel's signers\n{self.listed}\n"}, "base")
        self.repo.git("checkout", "-q", "-b", "lane")
        self.repo.commit({"scripts/long-files.txt": sub(LONG, "big.rs 3000", "big.rs 3050")}, "raise a ceiling")

    def tearDown(self):
        shutil.rmtree(self.dir, ignore_errors=True)

    ACK = "ack\n\nKeel: ceiling-raised scripts/long-files.txt — big.rs gains the turn's new field\n"

    def test_an_unsigned_ack_is_refused(self):
        self.repo.commit({}, self.ACK)
        code, out = self.repo.guard()
        self.assertEqual(code, 1, out)
        self.assertIn("refused the ack", out)
        self.assertIn("unsigned", out)

    def test_an_ack_signed_by_a_key_not_listed_is_refused(self):
        self.repo.commit({}, self.ACK, sign=self.stranger)
        code, out = self.repo.guard()
        self.assertEqual(code, 1, out)
        self.assertIn(f"signed by {self.stranger}", out)

    def test_a_signed_ack_passes_a_watched_path(self):
        path = "crates/theseus-core/src/rsi/sealed/runner.rs"
        self.repo.commit({path: "// the runner\n"}, "runner")
        self.repo.commit({}, "ack\n\nKeel: ceiling-raised scripts/long-files.txt — x\n"
                             f"Keel: keel-file {path} — the runner\n", sign=self.listed)
        code, out = self.repo.guard()
        self.assertEqual(code, 0, out)
        self.assertIn(f"keel: acked: {path}:1: keel-file", out)

    def test_a_record_separator_in_a_trailer_borrows_no_signature(self):
        # A signed commit on main, then an UNSIGNED one whose Keel: trailer holds 0x1e and `:/<regex>` naming it.
        self.repo.git("checkout", "-q", "main")
        self.repo.commit({}, "a signed note", sign=self.listed)
        self.repo.git("checkout", "-q", "lane")
        self.repo.commit({}, "tidy\n\nceiling-raised scripts/long-files.txt \u2014 forged\n\n"
                             "Keel: x\x1e:/^a signed[ ]note\n")
        for args in ((), ("--base", "main~1", "--head", "lane")):
            with self.subTest(args=args):
                code, out = self.repo.guard(*args)
                self.assertEqual(code, 1, out)
                self.assertNotIn("keel: acked", out)
                self.assertIn("ceiling-raised", out)

    def test_a_name_git_reads_as_pathspec_magic_keeps_its_ack_bound(self):
        # `:caps.rs` as a pathspec means `caps.rs`: the mode comparison then looked at another file and found no change.
        self.repo.git("checkout", "-q", "main")
        self.repo.commit({":caps.rs": "pub const RUN_CAP_USD: f64 = 5.0;\n"}, "a cap")
        self.repo.git("checkout", "-q", "-B", "lane")
        self.repo.commit({":caps.rs": "pub const RUN_CAP_USD: f64 = 9.0;\n"}, "raise it")
        self.repo.commit({}, "ack\n\nKeel: cap-raised :caps.rs \u2014 raised\n", sign=self.listed)
        code, out = self.repo.guard()
        self.assertEqual(code, 0, out)
        self.repo.git("update-index", "--chmod=+x", "--", ":caps.rs")
        (self.repo.root / ":caps.rs").chmod(0o755)
        self.repo.git("commit", "-q", "-m", "mode")
        for args in ((), ("--base", "main", "--head", "lane")):
            with self.subTest(args=args):
                code, out = self.repo.guard(*args)
                self.assertEqual(code, 1, out)
                self.assertNotIn("keel: acked: :caps.rs", out)

    def test_an_acked_file_with_crlf_line_ends_passes_in_the_working_tree_too(self):
        # The working tree was read in text mode, which turns CRLF into LF: the acked bytes then never matched.
        crlf = LONG.replace("\n", "\r\n")
        self.repo.git("checkout", "-q", "main")
        (self.repo.root / "scripts/long-files.txt").write_bytes(crlf.encode())
        self.repo.git("commit", "-q", "-am", "crlf line ends")
        self.repo.git("checkout", "-q", "-B", "lane")
        (self.repo.root / "scripts/long-files.txt").write_bytes(sub(crlf, "big.rs 3000", "big.rs 3050").encode())
        self.repo.git("commit", "-q", "-am", "raise a ceiling")
        self.repo.commit({}, self.ACK, sign=self.listed)
        for args in ((), ("--base", "main", "--head", "lane")):
            with self.subTest(args=args):
                code, out = self.repo.guard(*args)
                self.assertEqual(code, 0, out)
                self.assertIn("keel: acked: scripts/long-files.txt", out)

    def test_a_replace_object_borrows_no_signature(self):
        # refs/replace makes git show another object in a commit's place: an unsigned ack then read as signed.
        self.repo.commit({}, self.ACK)
        unsigned = self.repo.git("rev-parse", "HEAD").strip()
        tree = self.repo.git("rev-parse", "HEAD^{tree}").strip()
        parent = self.repo.git("rev-parse", "HEAD~1").strip()
        signed = subprocess.run(["git", "-C", self.dir, "commit-tree", f"-S{self.listed}", "-p", parent, "-m",
                                 self.ACK, tree], env=self.repo.env, check=True, capture_output=True,
                                text=True).stdout.strip()
        self.repo.git("replace", unsigned, signed)
        for args in ((), ("--base", "main", "--head", "lane")):
            with self.subTest(args=args):
                code, out = self.repo.guard(*args)
                self.assertEqual(code, 1, out)
                self.assertNotIn("keel: acked", out)
                self.assertIn("unsigned", out)

    def test_an_ack_line_holding_a_carriage_return_is_refused(self):
        # A terminal draws what follows a CR over the line's start: the ack shown is not the ack signed.
        self.repo.commit({}, "ack\n\nKeel: ceiling-raised scripts/long-files.txt \u2014 x\r"
                             "Keel: test-removed crates/demo/src/lib.rs \u2014 shown instead\n", sign=self.listed)
        code, out = self.repo.guard()
        self.assertEqual(code, 1, out)
        self.assertNotIn("keel: acked", out)
        self.assertIn("control character", out)
        self.assertIn("\\rKeel: test-removed", out)  # the output is read with text=True, which turns a CR into LF

    def test_a_reader_that_died_stops_the_guard(self):
        # A dead cat-file answered every later read with nothing, which read as "no such file".
        mod = load_guard()
        tree = mod.Tree(self.dir, "main", "lane")
        self.addCleanup(lambda: (tree.close(), tree.proc.stdout.close()))
        self.assertIsNotNone(tree.blob("lane:scripts/long-files.txt"))
        tree.proc.kill()
        tree.proc.wait()
        with self.assertRaises(mod.GuardError):
            tree.blob("lane:scripts/long-files.txt")

    def test_a_replace_object_borrows_no_signature_when_the_config_asks_for_replace_refs(self):
        # core.useReplaceRefs=true in the repository's config outranks GIT_NO_REPLACE_OBJECTS.
        self.repo.git("config", "core.useReplaceRefs", "true")
        self.test_a_replace_object_borrows_no_signature()

    def test_a_mode_change_after_the_ack_is_open_whatever_the_callers_pathspec_setting(self):
        # GIT_LITERAL_PATHSPECS=1 made `:(literal)<path>` a file name of its own, which matched nothing.
        self.repo.env["GIT_LITERAL_PATHSPECS"] = "1"
        self.test_a_mode_change_after_the_ack_is_open()

    def test_a_reader_cut_off_mid_answer_stops_the_guard(self):
        # A line with no newline is a reader that died while answering, not git's "missing".
        import io
        mod = load_guard()
        for answer in (b"", b"main:scripts/long-files.txt missing", b"0" * 40 + b" blob 5", b"0" * 40 + b" blob 5\nab",
                       b"0" * 40 + b" blob 2\nab"):
            with self.subTest(answer=answer):
                tree = mod.Tree(self.dir, "main", "lane")
                tree.proc.stdin.close(); tree.proc.wait(); tree.proc.stdout.close()
                tree.proc = type("P", (), {"stdin": io.BytesIO(), "stdout": io.BufferedReader(io.BytesIO(answer)),
                                           "wait": lambda self: 0})()
                with self.assertRaises(mod.GuardError):
                    tree.blob("main:scripts/long-files.txt")

    def test_a_keel_line_above_the_trailers_is_printed_escaped(self):
        self.repo.commit({}, "ack\n\nKeel: test-removed x \u2014 y\x1b[2K\n\nlast paragraph\n", sign=self.listed)
        code, out = self.repo.guard()
        self.assertEqual(code, 1, out)
        self.assertNotIn("\x1b", out)
        self.assertIn("\\x1b[2K", out)

    def test_an_ack_signed_by_a_listed_key_passes(self):
        self.repo.commit({}, self.ACK, sign=self.listed)
        code, out = self.repo.guard()
        self.assertEqual(code, 0, out)
        self.assertIn("keel: acked: scripts/long-files.txt:2: ceiling-raised", out)

    def test_an_ack_for_another_rule_or_path_passes_nothing(self):
        self.repo.commit({}, "ack\n\nKeel: budget-raised scripts/long-files.txt — wrong rule\n"
                             "Keel: ceiling-raised scripts/shape.sh — wrong path\n", sign=self.listed)
        code, out = self.repo.guard()
        self.assertEqual(code, 1, out)

    def test_a_signed_locked_flow_ack_passes_the_golden_and_nothing_else(self):
        golden = "crates/theseus-discord/src/golden/dm_flow.txt"
        self.repo.git("checkout", "-q", "main")
        self.repo.commit({golden: "dm: started\ncost: $0.0577\n"}, "the locked golden")
        self.repo.git("checkout", "-q", "-B", "lane")
        self.repo.commit({golden: "dm: started\ncost: $0.0579\n"}, "move the cost\n\n"
                         f"Keel: locked-flow {golden} — the owner's \"Yes to all\"\n"
                         "Keel: ceiling-raised scripts/long-files.txt — x\n", sign=self.listed)
        code, out = self.repo.guard()
        self.assertEqual(code, 0, out)
        self.assertIn(f"keel: acked: {golden}:2: locked-flow", out)
        self.assertNotIn("is not a rule", out)

    def test_a_locked_flow_ack_does_not_pass_another_rule_or_another_path(self):
        golden = "crates/theseus-discord/src/golden/dm_flow.txt"
        self.repo.git("checkout", "-q", "main")
        self.repo.commit({golden: "dm: started\n"}, "the locked golden")
        self.repo.git("checkout", "-q", "-B", "lane")
        self.repo.commit({golden: "dm: started, reworded\n"}, "reword\n\n"
                         "Keel: assert-weakened " + golden + " — the old stand-in, not a rule for this\n"
                         "Keel: locked-flow crates/theseus-discord/src/golden/other.txt — wrong path\n"
                         "Keel: ceiling-raised scripts/long-files.txt — x\n", sign=self.listed)
        code, out = self.repo.guard()
        self.assertEqual(code, 1, out)
        self.assertRegex(out, rf"{golden}:\d+: locked-flow: ")

    def test_a_locked_flow_ack_with_no_golden_change_is_harmless_and_unsigned_is_refused(self):
        self.repo.commit({}, "word\n\nKeel: locked-flow crates/theseus-discord/src/golden/dm_flow.txt — x\n"
                         + self.ACK.split("\n\n", 1)[1])
        code, out = self.repo.guard()
        self.assertEqual(code, 1, out)
        self.assertIn("unsigned", out)
        self.assertNotIn("is not a rule", out)

    def test_an_ack_with_no_such_rule_is_refused(self):
        self.repo.commit({"crates/theseus-sim/src/lifecycle.rs": sub(LIFECYCLE, "_ => 0.0", "_ => 1.0")},
                         "ack\n\nKeel: budget-raise crates/theseus-sim/src/lifecycle.rs — the owner's yes\n"
                         + self.ACK.split("\n\n", 1)[1], sign=self.listed)
        code, out = self.repo.guard()
        self.assertEqual(code, 1, out)
        self.assertIn("refused the ack `Keel: budget-raise", out)
        self.assertIn("`budget-raise` is not a rule (the rules: allow-added,", out)
        self.assertIn("  crates/theseus-sim/src/lifecycle.rs:", out)

    def test_an_ack_with_a_space_in_a_path_is_refused(self):
        self.repo.commit({"crates/theseus-sim/src/lifecycle.rs": sub(LIFECYCLE, "_ => 0.0", "_ => 1.0")},
                         "ack\n\nKeel: budget-raised crates/theseus-sim/src/lifecycle.rs margin_ms — the yes\n"
                         + self.ACK.split("\n\n", 1)[1], sign=self.listed)
        code, out = self.repo.guard()
        self.assertEqual(code, 1, out)
        self.assertIn("refused the ack", out)
        self.assertIn("a path holds a space: `crates/theseus-sim/src/lifecycle.rs margin_ms` "
                      "(paths are comma-separated)", out)

    def test_a_branch_cannot_list_its_own_key(self):
        self.repo.commit({"scripts/keel-signers": f"# the keel's signers\n{self.listed}\n{self.stranger}\n"},
                         self.ACK + "Keel: keel-file scripts/keel-signers — mine\n", sign=self.stranger)
        code, out = self.repo.guard()
        self.assertEqual(code, 1, out)
        self.assertIn("keel-file", out)
        self.assertIn(f"signed by {self.stranger}", out)

    @unittest.skipIf(shutil.which("ssh-keygen") is None, "no ssh-keygen: the ssh-signed ack is not tested here")
    def test_an_ssh_signed_ack_is_refused_even_where_it_verifies(self):
        keys = tempfile.mkdtemp(prefix="keel-ssh-")
        self.addCleanup(shutil.rmtree, keys, True)
        key = f"{keys}/key"
        subprocess.run(["ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-C", "wren@example.invalid", "-f", key],
                       check=True, capture_output=True)
        with open(f"{keys}/allowed", "w") as f:
            f.write("wren@example.invalid " + Path(key + ".pub").read_text())
        fpr = subprocess.run(["ssh-keygen", "-lf", key + ".pub"], check=True, capture_output=True,
                             text=True).stdout.split()[1]
        # A base that lists the ssh key's fingerprint, so only the kind of the signature can refuse it.
        self.repo.git("checkout", "-q", "main")
        self.repo.commit({"scripts/keel-signers": f"# the keel's signers\n{self.listed}\n{fpr}\n"}, "list it")
        self.repo.git("checkout", "-q", "-B", "lane")
        self.repo.commit({"scripts/long-files.txt": sub(LONG, "big.rs 3000", "big.rs 3050")}, "raise a ceiling")
        self.repo.git("config", "gpg.ssh.allowedSignersFile", f"{keys}/allowed")
        self.repo.git("-c", "gpg.format=ssh", "-c", f"user.signingkey={key}", "commit", "-q", "--allow-empty", "-S",
                      "-m", self.ACK)
        self.assertEqual(self.repo.git("log", "-1", "--format=%G?|%GF").strip(), f"G|{fpr}", "it verifies")
        code, out = self.repo.guard()
        self.assertEqual(code, 1, out)
        self.assertIn("an ssh signature by a key scripts/keel-signers does not list as ssh at the base", out)

    def classed(self, signers, lane="lane"):
        """A base whose keel-signers is `signers`, and a lane that removes a test and raises a ceiling."""
        self.repo.git("checkout", "-q", "main")
        self.repo.commit({"scripts/keel-signers": f"# the keel's signers\n{signers}"}, "the classes")
        self.repo.git("checkout", "-q", "-B", lane)
        gone = ("    #[tokio::test]\n    async fn a_zero_changes_nothing() {\n"
                "        assert_eq!(add(7, 0), 7);\n    }\n\n")
        self.repo.commit({"scripts/long-files.txt": sub(LONG, "big.rs 3000", "big.rs 3050"),
                          "crates/demo/src/lib.rs": sub(LIB, gone, "")},
                         "remove a test, raise a ceiling")

    TEST_ACK = "Keel: test-removed crates/demo/src/lib.rs — folded into its neighbour\n"

    def test_a_routine_key_acks_nothing(self):
        self.classed(f"routine gpg {self.stranger}\nowner gpg {self.listed}\n")
        self.repo.commit({}, self.ACK + self.TEST_ACK, sign=self.stranger)
        code, out = self.repo.guard()
        self.assertEqual(code, 1, out)
        self.assertNotIn("keel: acked:", out)
        self.assertIn("which scripts/keel-signers does not list as a signer's", out)
        self.assertRegex(out, r"  scripts/long-files.txt:\d+: ceiling-raised")

    def test_each_file_a_signature_names_is_printed_once_as_it_was_signed(self):
        """What the join asks a code for is what his signature does not name (build 307)."""
        self.classed(f"signer gpg {self.listed}\n")
        self.repo.commit({"scripts/keel-ack.sh": "ask him\n", "docs/notes.md": "a note\n", "docs/other.md": "one\n"}, "more")
        self.repo.commit({}, "keel: signed\n\nKeel: ceiling-raised scripts/long-files.txt — agreed\n"
                             "Keel: keel-file scripts/keel-ack.sh,docs/notes.md — agreed\n", sign=self.listed)
        code, out = self.repo.guard()
        self.assertEqual(code, 0, out)
        signed = [l for l in out.splitlines() if l.startswith("keel: signed: ")]
        self.assertEqual(sorted(signed), ["keel: signed: docs/notes.md", "keel: signed: scripts/keel-ack.sh",
                                          "keel: signed: scripts/long-files.txt"])
        # A file that moved since he signed is signed no more, and one nobody's key signed is not at all.
        self.repo.commit({"docs/notes.md": "another\n"}, "after it")
        self.assertNotIn("keel: signed: docs/notes.md", self.repo.guard()[1])
        self.repo.git("checkout", "-q", "HEAD^^")
        self.repo.commit({}, "keel: x\n\nKeel: keel-file scripts/keel-ack.sh — agreed\n", sign=self.stranger)
        self.assertNotIn("keel: signed:", self.repo.guard()[1])

    def test_an_owner_key_acks_every_rule_and_a_test_needs_none(self):
        self.classed(f"routine gpg {self.stranger}\nowner gpg {self.listed}\n")
        self.repo.commit({}, self.ACK + self.TEST_ACK, sign=self.listed)
        code, out = self.repo.guard()
        self.assertEqual(code, 0, out)

    def test_the_sealed_hold_s_list_passes_only_with_the_owner_s_key(self):
        # The list of paths a self branch may not change without the owner's card is itself the owner's (issue 15).
        hold = "crates/theseus-core/src/rsi/sealed/hold.rs"
        self.repo.git("checkout", "-q", "main")
        self.repo.commit({"scripts/keel-signers": f"# the keel's signers\nroutine gpg {self.stranger}\n"
                                                   f"owner gpg {self.listed}\n",
                          hold: 'pub const BEHAVIOUR: &[&str] = &[\n    "src/turn.rs",\n    "src/compiler/*",\n];\n'},
                         "the hold's list")
        self.repo.git("checkout", "-q", "-B", "lane")
        self.repo.commit({hold: 'pub const BEHAVIOUR: &[&str] = &[\n    "src/turn.rs",\n];\n'}, "a shorter list")
        code, out = self.repo.guard()
        self.assertEqual(code, 1, out)
        self.assertRegex(out, rf"{hold}:\d+: keel-file: ")
        ack = f"ack\n\nKeel: keel-file {hold} — the list\n"
        self.repo.commit({}, ack, sign=self.stranger)
        code, out = self.repo.guard()
        self.assertEqual(code, 1, out)
        self.assertIn("does not list as a signer's", out)
        self.repo.git("reset", "-q", "--hard", "HEAD~1")
        self.repo.commit({}, ack, sign=self.listed)
        code, out = self.repo.guard()
        self.assertEqual(code, 0, out)
        self.assertIn(f"keel: acked: {hold}:", out)

    def test_the_owner_s_place_with_no_key_passes_nothing_of_his_and_says_so(self):
        self.classed(f"routine gpg {self.listed}\nowner none\n")
        self.repo.commit({}, self.ACK + self.TEST_ACK, sign=self.listed)
        code, out = self.repo.guard()
        self.assertEqual(code, 1, out)
        self.assertNotIn("keel: acked:", out)
        self.assertIn("holds a signer's place with no key yet (`signer none`)", out)

    def test_a_list_that_is_not_the_form_stops_the_guard(self):
        self.classed(f"admin gpg {self.listed}\n")
        code, out = self.repo.guard()
        self.assertEqual(code, 2, out)
        self.assertIn("is not `<routine|signer> <gpg|ssh|none> <key>`", out)
        # Two readers of one list must agree: an owner key beside `owner none`, or an empty routine place, is refused.
        for bad, said in ((f"owner none\nowner gpg {self.listed}\n", "holds both `signer none` and a signer's key"),
                          ("routine none\n", "only a signer's place may be held empty")):
            self.classed(bad, lane="lane-" + str(len(bad)))
            code, out = self.repo.guard()
            self.assertEqual(code, 2, out)
            self.assertIn(said, out)

    def test_the_project_s_own_list_reads(self):
        # Whoever's keys it names: a project made from this code puts its own there, and no test may ask for more than the form.
        load_guard().Signers((GUARD.parent / "keel-signers").read_text())

    def test_the_older_word_for_a_signer_still_reads(self):
        read = load_guard().Signers
        for word in ("signer", "owner"):
            with self.subTest(word=word):
                self.assertEqual(read(f"{word} gpg {self.listed}\n").gpg, {self.listed: "signer"})

    def test_a_list_holding_only_the_owner_s_place_says_so(self):
        self.classed("owner none\n")
        self.repo.commit({}, self.ACK + self.TEST_ACK, sign=self.listed)
        code, out = self.repo.guard()
        self.assertEqual(code, 1, out)
        self.assertIn("holds a signer's place with no key yet", out)

    @unittest.skipIf(shutil.which("ssh-keygen") is None, "no ssh-keygen: the ssh-signed ack is not tested here")
    def test_an_ssh_key_the_list_names_acks_by_its_class_alone(self):
        keys = tempfile.mkdtemp(prefix="keel-ssh-")
        self.addCleanup(shutil.rmtree, keys, True)
        key = f"{keys}/key"
        subprocess.run(["ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-C", "wren@example.invalid", "-f", key],
                       check=True, capture_output=True)
        pub = Path(key + ".pub").read_text().strip()
        # No allowed-signers file on the machine: the guard verifies against the list's own key.
        ssh_ack = ["-c", "gpg.format=ssh", "-c", f"user.signingkey={key}", "commit", "-q", "--allow-empty", "-S",
                   "-m", self.ACK + self.TEST_ACK]
        self.classed(f"routine gpg {self.stranger}\nowner ssh {pub}\n")
        self.repo.git(*ssh_ack)
        code, out = self.repo.guard()
        self.assertEqual(code, 0, out)
        # The same key listed routine acks nothing.
        self.classed(f"routine ssh {pub}\n", lane="lane2")
        self.repo.git(*ssh_ack)
        code, out = self.repo.guard()
        self.assertEqual(code, 1, out)
        self.assertNotIn("keel: acked:", out)
        self.assertIn("does not list as a signer's", out)

    def test_a_signed_merge_carries_the_join_s_acks(self):
        self.repo.git("checkout", "-q", "main")
        self.repo.git("-c", f"user.signingkey={self.listed}", "merge", "-q", "--no-ff", "-S", "-m", self.ACK, "lane")
        code, out = self.repo.guard()
        self.assertEqual(code, 0, out)


if __name__ == "__main__":
    unittest.main()

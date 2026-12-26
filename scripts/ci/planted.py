#!/usr/bin/env python3
"""Does a pull request's test fail without its fix (issue 180)? Run on GitHub's machine, after the test build, on the merge
that is being tested (HEAD, whose first parent is main).

What Theseus's own join does with a change of its own (crates/theseus-core/src/rsi/join/planted.rs, which says why each
rule is what it is): the new and changed tests are named and run, every change outside a tests file is undone, and those
tests run again. A Rust test asks this of both (tests_planted_script.rs).

    planted.py            exit 0: they passed with the fix, and one of those that passed failed without it
                          1: they do not show the fix. They pass without it, or do not pass with it
                          2: without the fix they are not built, or do not start, which shows only that they name it
                          3: the change brings no test that could be asked, or changes tests alone: there is no fix to take out
    $PLANTED_LEFT_OUT: a filter of nextest's, of the tests that this machine cannot run.
    planted.py --only-undo   undo, print the tests' names, and run nothing

Standard library only. It reads the change with git and writes the tree it stands in, which is thrown away.
"""

import json
import os
import re
import subprocess
import sys

BASE = "HEAD^1"
NONE_RAN, FAILED, BUILD_FAILED = 4, 100, 101  # nextest's own


def git(*args):
    return subprocess.run(["git", *args], check=True, capture_output=True).stdout.decode("utf-8", "replace")


def is_test_path(path):
    *dirs, name = path.split("/")
    return ("tests" in dirs or "test" in dirs or name == "tests.rs"
            or (name.startswith("tests_") and name.endswith(".rs"))
            or name.endswith(("_test.rs", "_tests.rs")) or ".test.ts" in name
            or (name.startswith("test_") and name.endswith(".py")))


def changed():
    """(status, path) of every file the change touches."""
    f = git("diff", "--no-renames", "--name-status", "-z", BASE, "HEAD").split("\0")
    return list(zip([s[:1] for s in f[0::2]], f[1::2]))


def added(path):
    """The lines of HEAD's `path` that the change added or changed: (first, last), from 1."""
    out = []
    for m in re.finditer(r"^@@ -\S+ \+(\d+)(?:,(\d+))? @@", git("diff", "-U0", BASE, "HEAD", "--", path), re.M):
        first, n = int(m.group(1)), int(m.group(2) or 1)
        if n:
            out.append((first, first + n - 1))
    return out


def text_of(path):
    with open(path, encoding="utf-8", errors="replace") as f:
        return f.read()


def rust_tests(path, ranges):
    """The test functions of a Rust file that `ranges` touch; every one where it is None."""
    lines, starts, attr = text_of(path).splitlines(), [], None
    for i, line in enumerate(lines):
        t = line.lstrip()
        if t.startswith("#[") and ("test]" in t or "::test" in t):
            attr = i if attr is None else attr
            continue
        if attr is not None:
            if t.startswith(("#[", "//")):
                continue
            m = re.match(r"(?:pub )*(?:async )*fn ([^(< ]+)", t)
            if m:
                starts.append((attr, m.group(1)))
            attr = None
    out = []
    for k, (start, name) in enumerate(starts):
        end = starts[k + 1][0] if k + 1 < len(starts) else len(lines)
        if ranges is None or any(a <= end and b >= start + 1 for a, b in ranges):
            out.append(name)
    return out


def kept(path, touched):
    """The added lines of a source file that only make a tests file part of the build."""
    lines, ranges = text_of(path).splitlines(), added(path)
    new = lambda i: any(a <= i + 1 <= b for a, b in ranges)
    where, name = os.path.split(path)
    stem = name[:-len(".rs")]
    home = where if name in ("mod.rs", "lib.rs", "main.rs") else os.path.join(where, stem)
    out = []
    for i, line in enumerate(lines):
        m = re.fullmatch(r"mod (\w+);\s*", line)
        if not (m and new(i)):
            continue
        files = (os.path.join(home, m.group(1) + ".rs"), os.path.join(home, m.group(1), "mod.rs"))
        attrs, k = [], i - 1
        while k >= 0 and new(k) and lines[k].lstrip().startswith("#["):
            attrs.insert(0, lines[k])
            k -= 1
        if any(f in touched and is_test_path(f) for f in files) and not any("path" in a for a in attrs):
            out.append(attrs + [line])
    return out


def undo(files):
    touched = {p for s, p in files if s != "D"}
    for status, path in files:
        if is_test_path(path):
            continue
        if status == "A":
            os.remove(path)
            continue
        keep = kept(path, touched) if status == "M" and path.endswith(".rs") else []
        git("checkout", "-q", BASE, "--", path)
        if keep:
            text = text_of(path)
            there = set(text.splitlines())
            more = [x for group in keep if group[-1] not in there for x in group]
            with open(path, "a", encoding="utf-8") as f:
                f.write(("" if text.endswith("\n") else "\n") + "".join(x + "\n" for x in more))


PASSED, FAILS, UNBUILT, NOTHING = "passed", "failed", "not built", "nothing ran"
# Prints what each test of a Python file came to: true when it passed, false when its own body failed, null when it came to neither
# (what it needs could not be set up). One that was skipped is not named; a file that does not load prints null.
PYTHON = """
import json, sys, unittest
class Each(unittest.TestResult):
    came = {}
    def addSuccess(self, t):
        self.came.setdefault(t.id(), True)
    def addFailure(self, t, e):
        super().addFailure(t, e)
        t, own, at = getattr(t, "test_case", t), None, e[2]
        while at and own is None:
            body = getattr(getattr(t, getattr(t, "_testMethodName", ""), None), "__code__", 0)
            own, at = (False if at.tb_frame.f_code is body else None), at.tb_next
        self.came[t.id()] = own
    addError = addFailure
    def addSubTest(self, t, s, e):
        if e:
            self.addFailure(s, e)
load = unittest.defaultTestLoader
suite, each = load.loadTestsFromName(sys.argv[1][:-len(".py")].replace("/", ".")), Each()
if not load.errors:
    suite.run(each)
print(*load.errors, *(why for _, why in each.failures), sep="\\n")
print("@@" + json.dumps(None if load.errors else each.came))
"""
# The same of node's own report. A file that does not load is told of as a test with the file's name.
NODE = re.compile(r"^( *)(not ok|ok) \d+ - (.*?)( # SKIP.*| # TODO.*)?\n(?:\1  ---\n((?:\1  .*\n)*?)\1  \.\.\.\n)?", re.M)


def ran(args, cwd="."):
    print("+", " ".join("..." if "\n" in a else a for a in args), flush=True)
    r = subprocess.run(args, cwd=cwd, stdout=subprocess.PIPE)
    out = r.stdout.decode("utf-8", "replace")
    print(out, flush=True)
    return r.returncode, out


def rust_came_to(names):
    of, left = " | ".join(f"test(/(^|::){re.escape(n)}$/)" for n in names), os.environ.get("PLANTED_LEFT_OUT")
    code, _ = ran(["scripts/gate.sh", "--routine-test", "--workspace", "--no-fail-fast", "--no-tests=fail", "-E",
                   f"({of}) - ({left})" if left else of])
    return {0: PASSED, FAILED: FAILS, BUILD_FAILED: UNBUILT}.get(code, NOTHING)


def file_came_to(path):
    """What each test of a file that is not Rust's came to, by its name (see PYTHON). Empty for a file that holds none; None when it
    does not load."""
    if path.endswith(".py"):
        said = [x for x in ran([sys.executable, "-c", PYTHON, path])[1].splitlines() if x.startswith("@@")]
        return json.loads(said[-1][2:]) if said else None
    if not path.startswith("cockpit/"):
        return None
    name = path.removeprefix("cockpit/")
    _, out = ran(["node", "--experimental-strip-types", "--disable-warning=ExperimentalWarning", "--test",
                  "--test-reporter=tap", name], cwd="cockpit")
    each = {}
    for _, came, test, aside, more in NODE.findall(out):
        if test.endswith(name):
            if came != "ok":
                return None
        elif not aside:
            each[test] = True if came == "ok" else False if "failureType: 'testCodeFailure'" in more else None
    return each


def came_to(rust, others, before=None):
    """What the change's own tests came to, as the tree stands: one word for each run, and what each test of the other files did.
    Without the fix, only a test that passed with it (`before`) and whose body ran can fail: one that does not start shows nothing."""
    out, each = [rust_came_to(rust)] if rust else [], {path: file_came_to(path) for path in others}
    for path, now in each.items():
        if before is None:
            # A file beside the tests that holds none is no test.
            if now != {}:
                out.append(PASSED if now and all(now.values()) else FAILS if now else UNBUILT)
            continue
        asked = [n for n, passed in (before[path] or {}).items() if passed]
        if any((now or {}).get(n) is False for n in asked):
            out.append(FAILS)
        elif asked:
            out.append(PASSED if all((now or {}).get(n) for n in asked) else UNBUILT)
    return out, each


def main():
    files = changed()
    rust, others = [], []
    for status, path in files:
        if status == "D" or not is_test_path(path):
            continue
        if path.endswith(".rs"):
            rust += rust_tests(path, None if status == "A" else added(path))
        elif path.endswith((".py", ".ts", ".tsx")):
            others.append(path)
    rust = list(dict.fromkeys(rust))
    print("its tests:", ", ".join(rust + others) or "none", flush=True)
    if "--only-undo" in sys.argv[1:]:
        undo(files)
        return 0
    if not rust and not others:
        return 3
    with_it, each = came_to(rust, others)
    print("with the fix:", ", ".join(with_it), flush=True)
    if not with_it:
        return 3
    if set(with_it) != {PASSED}:
        return 1
    if all(is_test_path(path) for _, path in files):
        print("it changes tests alone: there is no fix to take out", flush=True)
        return 3
    undo(files)
    without, _ = came_to(rust, others, each)
    print("without the fix:", ", ".join(without), flush=True)
    return 0 if FAILS in without else 2 if UNBUILT in without else 1


if __name__ == "__main__":
    sys.exit(main())

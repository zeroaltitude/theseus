//! A failure that is not the change's fault (issue 20).
//!
//! Two things used to cost an item a try that the change had not earned, twice each in sixteen
//! builds. The owner's decision (2026-11-15, message 1571651038392357007, "A"): an aborted check
//! is not a try and runs again, and when the only failures are tests the change did not touch,
//! those tests are run once more before the build is called red. Both live here, in the
//! pipeline's reading of a verdict, and neither changes `scripts/gate.sh` or the nextest config.
//!
//! **An aborted check** (exit [`tree::GATE_ABORTED`]: the tree moved while it ran, which the
//! gate itself calls "NOT a test failure and no verdict on the code") is run again at once, up
//! to [`ABORT_RERUNS`] more times: two aborts in a row are a pattern, a third would be a loop
//! with nothing learnt. Past that the build ends with the check's own words, "the check kept
//! aborting", which is a **red of that item**: it costs the item one try, as a red does, and
//! `infra::judge` reads it as red, so it is no part of the streak that halts self builds (an
//! abort is about one working copy, something wrote in it while its gate ran, not about the
//! machine). The re-runs inside the bound are free.
//!
//! **A red suite's failures, alone** (issue 112; the owner, 2026-12-12: builds must stop failing for
//! reasons that are not theirs), when and only when all of this holds:
//!
//! - the gate failed in its suite phase and nowhere else (a build, clippy or keel failure is the
//!   code's, and the phases after a failed suite did not run, so the join's own gate on the merge
//!   is what finally judges them);
//! - the suite's log reads whole: one summary, every failed or timed-out test named by its own
//!   status line (`FAIL`, `TIMEOUT`, a signal, `LEAK-FAIL`), the count of those names the summary's
//!   failed and timed out together, and no test that could not be executed. A `LEAK` line is a test
//!   that passed, and the summary's `(N slow, N leaky)` is read, not refused: before issue 112 either
//!   made a log unreadable, so most reds never had a second look;
//! - at most [`MAX_RERUN`] tests failed: more is no flake, and the red stands;
//! - those tests, run again ALONE (only they, one at a time, `--test-threads 1`, in the gate's own
//!   build), all pass.
//!
//! Then the build goes on as green over a recorded flake: the row and the report name each test, so a
//! flaky test is shown and not hidden, and the night files it as an item to fix. A test that fails
//! again alone is red, and goes on to the base-red look (`base_red`), as before. Before issue 112 a
//! test the change could reach was never run again; now it is, since "alone" is the question a flake
//! answers whoever wrote the test, and the record names it either way.
//!
//! The log is the branch's own output, so it is read as untrusted: a test can print any line. A
//! forged status line can only add a name, and a surplus name fails the count against the real
//! summary; a test that really failed always has its own real line. Names are checked against a plain
//! alphabet before they go into a filter. A change written to game this reading is still met by the
//! join's gate on the merge, which runs the whole suite again.
//!
//! **The join's gate gets the same look** (issue 20: a test of main's that fails by chance held a good
//! change for the owner), by the same function. The join's tree is a merge, so a base red is read
//! against the main it was made on (`base`). A keel stop, a build or clippy failure and an aborted
//! check are not given one.

use std::path::Path;

use super::tree::{self, GateRun, Place, Tree, Verdict};

/// How many more times an aborted check is run: three runs in all.
pub const ABORT_RERUNS: u32 = 2;

/// The most failed tests a red suite may have and still be run again alone (issue 112): more is no
/// flake, and the gate is red.
pub const MAX_RERUN: usize = 10;

/// One failed test, as nextest names it: its binary id and its path.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Failed {
    pub binary: String,
    pub test: String,
}

impl Failed {
    /// The package: a binary id is the package's name, then `::` and the test target's.
    pub fn package(&self) -> &str {
        self.binary.split("::").next().unwrap_or_default()
    }

    /// How a row names it.
    pub fn name(&self) -> String {
        format!("{} {}", self.binary, self.test)
    }
}

/// A name nextest prints, in the alphabet of Rust paths and target names: nothing else goes into
/// a filter.
pub(super) fn plain(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | ':' | '-' | '.' | '/'))
}

/// The counts of a nextest summary line (`Summary [ 4.1s] 213 tests run: 212 passed (3 slow, 1 leaky),
/// 1 failed, 1 timed out, 0 skipped`): how many ran, passed, and failed or timed out together. A
/// parenthesis (`(N slow, N leaky)`) qualifies the passed count and is read past. None when the line
/// says anything else: this reads only the plain counts.
pub(super) fn summary(line: &str) -> Option<(u64, u64, u64)> {
    let rest = line.trim().strip_prefix("Summary [")?;
    let (_, rest) = rest.split_once(']')?;
    let (ran, counts) = rest.trim().split_once(':')?;
    let ran: u64 = ran.split_whitespace().next()?.parse().ok()?;
    // The parentheses' own commas are not the counts'.
    let mut plain = String::new();
    let mut depth = 0u32;
    for c in counts.chars() {
        match c {
            '(' => depth += 1,
            ')' => depth = depth.checked_sub(1)?,
            c if depth == 0 => plain.push(c),
            _ => {}
        }
    }
    if depth != 0 {
        return None;
    }
    let (mut passed, mut failed) = (0, 0);
    for part in plain.split(',') {
        let part = part.trim();
        let (n, what) = part.split_once(' ')?;
        let n: u64 = n.parse().ok()?;
        match what.trim() {
            "passed" => passed = n,
            "failed" | "timed out" => failed += n,
            "skipped" => {}
            _ => return None,
        }
    }
    Some((ran, passed, failed))
}

/// The last run of the log: from its last `Starting N tests across` banner, so a phase before the
/// suite that ran nextest (the reader rule's) is not read as it.
pub(super) fn last_run(log: &str) -> &str {
    let (mut at, mut pos) = (0, 0);
    for line in log.split_inclusive('\n') {
        let t = line.trim_start();
        if t.starts_with("Starting ") && t.contains(" tests across ") {
            at = pos;
        }
        pos += line.len();
    }
    &log[at..]
}

/// Whether a line is a status nextest gives a test that this does not read: a test that could not be
/// executed at all. A timeout, a signal and a leak that failed are failures, named ([`failure_word`]);
/// a plain `LEAK` is a test that passed.
pub(super) fn odd(line: &str) -> bool {
    let word = line.split_whitespace().next().unwrap_or_default();
    word == "EXECFAIL"
}

/// Whether `word`, a status line's first, is a failed test's: `FAIL`, `TIMEOUT`, `LEAK-FAIL`, or a
/// signal (`SIGSEGV`, `SIGABRT`, …).
pub(crate) fn failure_word(word: &str) -> bool {
    matches!(word, "FAIL" | "TIMEOUT" | "LEAK-FAIL") || word.starts_with("SIG")
}

/// The failed tests of a suite's log, when the log can be read whole: at least one, the count of
/// distinct `FAIL` lines the summary's `failed`, nothing else in the summary and no odd status.
pub fn suite_failures(log: &str) -> Option<Vec<Failed>> {
    let run = last_run(log);
    let counts = run.lines().rev().find_map(|l| summary(l.trim_start()))?;
    // Only the last summary is the run's: a second would be another run.
    if run
        .lines()
        .filter(|l| l.trim_start().starts_with("Summary ["))
        .count()
        != 1
    {
        return None;
    }
    let mut failed: Vec<Failed> = Vec::new();
    for line in run.lines().map(str::trim) {
        if odd(line) {
            return None;
        }
        let word = line.split_whitespace().next().unwrap_or_default();
        if !(failure_word(word) && line[word.len()..].trim_start().starts_with('[')) {
            continue;
        }
        let mut words = line.split_whitespace().rev();
        let (test, binary) = (words.next()?, words.next()?);
        if !plain(test) || !plain(binary) {
            return None;
        }
        let f = Failed {
            binary: binary.to_string(),
            test: test.to_string(),
        };
        if !failed.contains(&f) {
            failed.push(f);
        }
    }
    (counts.2 > 0 && failed.len() as u64 == counts.2).then(|| {
        failed.sort();
        failed
    })
}

/// A second run's log, read: every one of `tests` ran and passed, and nothing else did.
pub fn all_passed(log: &str, tests: &[Failed]) -> bool {
    let run = last_run(log);
    let counts = run.lines().rev().find_map(|l| summary(l.trim_start()));
    let bad = |l: &str| {
        let w = l.split_whitespace().next().unwrap_or_default();
        odd(l) || failure_word(w)
    };
    !run.lines().any(|l| bad(l.trim()))
        && counts == Some((tests.len() as u64, tests.len() as u64, 0))
}

/// The nextest filter for exactly `tests`.
pub fn filter(tests: &[Failed]) -> String {
    tests
        .iter()
        .map(|t| format!("(binary_id(={}) & test(={}))", t.binary, t.test))
        .collect::<Vec<_>>()
        .join(" | ")
}

/// The tests a red gate failed only in, when the gate went red in its suite and in nothing else.
pub fn failed_in_suite(run: &GateRun) -> Option<Vec<Failed>> {
    let phase = super::pr::failed_phase(&run.tail)?;
    if run.verdict != Verdict::Red
        || run.aborted()
        || !matches!(phase.as_str(), "suite" | "suite filtered")
    {
        return None;
    }
    suite_failures(&std::fs::read_to_string(&run.log).ok()?)
}

/// Whether a red gate failed more tests than are run again alone ([`MAX_RERUN`]): then it is red, and no rescue
/// follows, neither a run alone nor the base-red look (issue 112: more than ten is no flake).
pub fn too_many(run: &GateRun) -> bool {
    failed_in_suite(run).is_some_and(|f| f.len() > MAX_RERUN)
}

/// The tests a red gate failed on, run again alone and all passed: those, for the row (a recorded
/// flake). None when the red stands: any other cause, more than [`MAX_RERUN`] failures, a test that
/// fails again alone, or a second run that could not be made. Whether the change reaches a test is not
/// asked (issue 112): the base-red look that follows a red asks it.
pub async fn second_look(p: &Place, tree: &Tree, run: &GateRun) -> Option<Vec<Failed>> {
    let failed = failed_in_suite(run)?;
    if failed.len() > MAX_RERUN {
        tracing::info!(branch = %tree.branch, tests = failed.len(),
            "self: more failed than are run again alone; the red stands");
        return None;
    }
    tracing::info!(branch = %tree.branch, tests = failed.len(),
        "self: the suite's failures are run again alone");
    let (status, log) = tree::rerun_tests(p, tree, &filter(&failed)).await.ok()?;
    let text = read(&log)?;
    (status == Some(0) && all_passed(&text, &failed)).then_some(failed)
}

fn read(log: &Path) -> Option<String> {
    std::fs::read_to_string(log).ok()
}

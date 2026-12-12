//! A red that is main's, not the branch's (issue 80), through `self.propose_change`: a suite whose failures a test the
//! change cannot reach also has on the unmodified base, in the same words, is green over a known base red; a branch that
//! adds a failure of its own, or fails the same test in other words, is red as before, and a failure the change reaches
//! is run again alone (issue 112) but never run on the base.
//!
//! The harness is the second look's (`super::second_look`): a stand-in gate and a stand-in `cargo`, which answers a
//! run in a base tree (a directory under `self/base`) from `base.log`, and any other run from `rerun.log`.

use super::second_look::{runs, scenario, Scratch};
use super::*;
use crate::rsi::backlog::attempts;
use crate::rsi::tests_base_red::{base_of, suite_of};
use crate::rsi::tests_tree::git;

const AT: &str = "crates/b/src/job.rs:12:5";

/// What a second run prints when the test fails again (no panic block: its words are not read).
fn failed_again(binary: &str, test: &str) -> String {
    format!(
        "    Starting 1 test across 1 binary\n        FAIL [   0.010s] {binary} {test}\n     Summary [   0.010s] 1 test run: 0 passed, 1 failed, 0 skipped\n"
    )
}

/// A rig whose suite failed `fails` and whose base run printed `base`.
fn red(fails: &[(&str, &str, &str, &str)], base: &str, base_status: i32) -> (Rig, String, Scratch) {
    let (first, test) = (fails[0].0, fails[0].1);
    let (r, sid, s) = scenario(
        "suite-red",
        Some(suite_of(3, fails)),
        Some((failed_again(first, test), 100)),
    );
    std::fs::write(s.path.join("base.log"), base).unwrap();
    std::fs::write(s.path.join("base.status"), base_status.to_string()).unwrap();
    (r, sid, s)
}

/// The base run's arguments alone: the `cargo` lines of the runs made in a base tree.
fn base_args(s: &Scratch) -> Vec<String> {
    let read = |f: &str| std::fs::read_to_string(s.path.join(f)).unwrap_or_default();
    let (args, dirs) = (read("cargo.args"), read("cargo.dirs"));
    (args.lines().zip(dirs.lines()))
        .filter(|(_, d)| d.contains("/self/base/"))
        .map(|(a, _)| a.to_string())
        .collect()
}

fn rows_of(r: &Rig, kind: &str) -> Vec<Value> {
    r.core
        .store
        .ledger_tail::<crate::ledger::LedgerRow>(100_000)
        .unwrap()
        .into_iter()
        .filter(|(_, row)| row.kind == kind)
        .map(|(_, row)| row.data)
        .collect()
}

/// KEY: the suite's only failure is a test the change cannot reach, and it fails on the unmodified base in the same
/// words: the build is green over a known base red, with one `self.base.red` row, run in a base tree that is gone after.
#[tokio::test]
async fn a_failure_in_the_same_words_on_the_base_is_green_over_a_known_base_red() {
    let fail = [("b", "job::tests::flaky", AT, "the same words")];
    let (r, sid, s) = red(&fail, &base_of(&fail), 100);
    r.open_and_edit(&sid, "crates/a/src/lib.rs").await;
    let said = r.turn(&sid, WIRE, propose()).await;
    assert!(said.contains("the gate is green"), "{said}");
    let row = &r.rows()[0];
    assert_eq!(row["gate"], "green", "{row}");
    assert_eq!(row["numbers"]["base_red"], json!(["b job::tests::flaky"]));
    let report = std::fs::read_to_string(row["report"].as_str().unwrap()).unwrap();
    assert!(report.contains("green over a known base red"), "{report}");
    assert!(report.contains("b job::tests::flaky"), "{report}");
    let reds = rows_of(&r, "self.base.red");
    assert_eq!(reds.len(), 1, "{reds:?}");
    assert_eq!(reds[0]["binary"], "b");
    assert_eq!(reds[0]["test"], "job::tests::flaky");
    assert_eq!(reds[0]["point"], "gate");
    assert_eq!(reds[0]["item"], "trim-the-sails");
    assert!(reds[0]["base"].as_str().unwrap().len() >= 40, "{reds:?}");
    // The second look ran in the branch's tree, the base run in a tree of its own, and that tree is gone.
    let dirs = std::fs::read_to_string(s.path.join("cargo.dirs")).unwrap();
    let dirs: Vec<&str> = dirs.lines().collect();
    assert_eq!(dirs.len(), 2, "{dirs:?}");
    assert!(
        !dirs[0].contains("/self/base/") && dirs[1].contains("/self/base/"),
        "{dirs:?}"
    );
    let left = std::fs::read_dir(r.f.place.root().join("base")).map_or(0, Iterator::count);
    assert_eq!(left, 0, "the base's tree is removed");
    let list = git(&r.f.place.repo, &["worktree", "list"]);
    assert!(!list.contains("/self/base/"), "{list}");
    assert!(attempts::tries(&task_of(&r), 0).is_empty(), "not a try");
}

/// KEY: a branch that adds a failure of its own beside a base red is red as before, and its red names the base red.
#[tokio::test]
async fn a_branch_that_adds_a_failure_is_red_as_before_and_the_base_red_is_named() {
    let fails = [
        ("b", "job::tests::flaky", AT, "the same words"),
        (
            "c",
            "tests::broken_by_a",
            "crates/c/src/lib.rs:3:9",
            "the branch broke this",
        ),
    ];
    // The base run is asked only for what the change cannot reach (b): c depends on a, which the change edits.
    let (r, sid, s) = red(&fails, &base_of(&fails[..1]), 100);
    r.open_and_edit(&sid, "crates/a/src/lib.rs").await;
    let said = r.turn(&sid, WIRE, propose()).await;
    assert!(said.contains("the gate is red"), "{said}");
    let asked = base_args(&s).join("\n");
    assert!(
        asked.contains("job::tests::flaky") && !asked.contains("broken_by_a"),
        "{asked}"
    );
    let row = &r.rows()[0];
    assert_eq!(row["gate"], "red", "{row}");
    assert_eq!(row["numbers"]["base_red"], json!(["b job::tests::flaky"]));
    let report = std::fs::read_to_string(row["report"].as_str().unwrap()).unwrap();
    assert!(
        report.contains("base red, not this branch's cause"),
        "{report}"
    );
    assert!(report.contains("the others count"), "{report}");
    assert_eq!(rows_of(&r, "self.base.red").len(), 1);
    assert_eq!(attempts::tries(&task_of(&r), 0).len(), 1, "it is a try");
}

/// KEY: the same test failing on the base in other words is not main's: the branch's own cause does not hide behind it.
#[tokio::test]
async fn the_same_test_failing_in_other_words_is_red_as_before() {
    let on_branch = [("b", "job::tests::flaky", AT, "the branch's new cause")];
    let on_base = [("b", "job::tests::flaky", AT, "main's old cause")];
    let (r, sid, _s) = red(&on_branch, &base_of(&on_base), 100);
    r.open_and_edit(&sid, "crates/a/src/lib.rs").await;
    let said = r.turn(&sid, WIRE, propose()).await;
    assert!(said.contains("the gate is red"), "{said}");
    assert!(r.rows()[0]["numbers"]["base_red"].is_null());
    assert!(rows_of(&r, "self.base.red").is_empty());
    assert_eq!(attempts::tries(&task_of(&r), 0).len(), 1);
}

/// A base that does not build, or whose run is cut, proves nothing.
#[tokio::test]
async fn a_base_run_that_cannot_be_read_leaves_the_red_as_it_was() {
    let fail = [("b", "job::tests::flaky", AT, "the same words")];
    let (r, sid, _s) = red(&fail, "error: could not compile `b`\n", 101);
    r.open_and_edit(&sid, "crates/a/src/lib.rs").await;
    let said = r.turn(&sid, WIRE, propose()).await;
    assert!(said.contains("the gate is red"), "{said}");
    assert!(rows_of(&r, "self.base.red").is_empty());
    let left = std::fs::read_dir(r.f.place.root().join("base")).map_or(0, Iterator::count);
    assert_eq!(left, 0, "the base's tree is removed on every path");
}

/// A base run the runner did not end as it ends when tests fail (here, killed) proves nothing, whatever its text says.
#[tokio::test]
async fn a_base_run_that_did_not_end_as_a_failed_suite_ends_leaves_the_red_as_it_was() {
    let fail = [("b", "job::tests::flaky", AT, "the same words")];
    let (r, sid, _s) = red(&fail, &base_of(&fail), 137);
    r.open_and_edit(&sid, "crates/a/src/lib.rs").await;
    let said = r.turn(&sid, WIRE, propose()).await;
    assert!(said.contains("the gate is red"), "{said}");
    assert!(rows_of(&r, "self.base.red").is_empty());
}

/// KEY: a failure the change reaches is never run on the base and never a base red.
#[tokio::test]
async fn a_failure_the_change_reaches_is_never_run_on_the_base() {
    let fail = [("c", "tests::broken_by_a", AT, "the same words")];
    let (r, sid, s) = red(&fail, &base_of(&fail), 100);
    r.open_and_edit(&sid, "crates/a/src/lib.rs").await;
    let said = r.turn(&sid, WIRE, propose()).await;
    assert!(said.contains("the gate is red"), "{said}");
    assert_eq!(runs(&s, "cargo.args"), 1, "run again alone (issue 112)");
    assert!(base_args(&s).is_empty(), "never on the base");
    assert!(rows_of(&r, "self.base.red").is_empty());
}

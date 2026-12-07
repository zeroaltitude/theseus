//! A red that is main's, not the merge's (issue 80), at the join: the final judge. A gate whose only failures are
//! tests the merge cannot reach that fail the same way on the main it was made on is green over a known base red and
//! joins; a merge that changes an input of the checks the failed gate never ran (a manifest, a lock) is held all the
//! same; a failure in other words, or one the merge adds, is held as before.
//!
//! The harness is the second look's (`super::tests_second_look`): a stand-in gate and a stand-in `cargo`, which
//! answers a run in a base tree (a directory under `self/base`) from `base.log`.

use crate::rsi::join::tests_publish::PassYes as _;
use crate::rsi::tests_base_red::{base_of, suite_of};

use super::tests::SONNET;
use super::tests_second_look::{failed_again, scenario, Scratch, EDITS_A};

const AT: &str = "crates/b/src/job.rs:12:5";

fn red(fails: &[(&str, &str, &str, &str)], base: &str) -> (super::tests::Rig, Scratch) {
    let (r, s) = scenario(
        "red-always",
        suite_of(3, fails),
        (failed_again(fails[0].0, fails[0].1), 100),
    );
    std::fs::write(s.path.join("base.log"), base).unwrap();
    std::fs::write(s.path.join("base.status"), "100").unwrap();
    (r, s)
}

/// KEY: the gate's only failure is a test the merge cannot reach, and it fails the same way on the main the merge was
/// made on: the join goes on, with no second gate (it would fail in the same place), a `self.base.red` row at the
/// join, and the row saying so.
#[tokio::test]
async fn a_merge_whose_only_failure_is_a_base_red_joins() {
    let fail = [("b", "job::tests::flaky", AT, "the same words")];
    let (r, s) = red(&fail, &base_of(&fail));
    let (branch, _) = r.seed("trim-the-sails", EDITS_A, SONNET);
    let main = r.upstream_main();
    let pass = r.core.self_join_pass_yes(&r.seams()).await.unwrap();
    assert_eq!(pass.joined.len(), 1, "{pass:?}");
    assert_eq!(pass.joined[0].0, branch);
    assert_ne!(r.upstream_main(), main, "it joined");
    assert!(r.rows("self.join.stopped").is_empty());
    assert_eq!(s.runs("gate.runs"), 1, "no second gate for a base red");
    let j = &r.rows("self.joined")[0];
    assert_eq!(
        j["numbers"]["base_red"],
        serde_json::json!(["b job::tests::flaky"]),
        "{j}"
    );
    let said = j["gate"].as_str().unwrap();
    assert!(
        said.contains("green over a known base red") && said.contains("b job::tests::flaky"),
        "{said}"
    );
    let reds = r.rows("self.base.red");
    assert_eq!(reds.len(), 1, "{reds:?}");
    assert_eq!(reds[0]["point"], "join");
    assert_eq!(reds[0]["test"], "job::tests::flaky");
    let dirs = std::fs::read_to_string(s.path.join("cargo.dirs")).unwrap();
    let dirs: Vec<&str> = dirs.lines().collect();
    assert_eq!(dirs.len(), 2, "the second look, then the base: {dirs:?}");
    assert!(dirs[1].contains("/self/base/"), "{dirs:?}");
    let left = std::fs::read_dir(r.f.place.root().join("base")).map_or(0, Iterator::count);
    assert_eq!(left, 0, "the base's tree is removed");
}

/// KEY: the gate stopped at its suite, so `deny` and the gate's own-copy check never ran: a merge that changes their
/// inputs is not let through on a base red. It is held, naming the file; main is untouched.
#[tokio::test]
async fn a_base_red_does_not_let_a_changed_manifest_through() {
    let fail = [("b", "job::tests::flaky", AT, "the same words")];
    let (r, _s) = red(&fail, &base_of(&fail));
    let mut files = EDITS_A.to_vec();
    files.push((
        "crates/a/Cargo.toml",
        "[package]\nname = \"a\"\nversion = \"1.0.1\"\n",
    ));
    let (branch, _) = r.seed("trim-the-sails", &files, SONNET);
    let main = r.upstream_main();
    let pass = r.core.self_join_pass_yes(&r.seams()).await.unwrap();
    assert_eq!(pass.stopped, [(branch, "gate".to_string())], "{pass:?}");
    assert_eq!(r.upstream_main(), main, "main is untouched");
    let why = r.rows("self.join.stopped")[0]["why"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(
        why.contains("crates/a/Cargo.toml") && why.contains("held all the same"),
        "{why}"
    );
    assert!(why.contains("b job::tests::flaky"), "{why}");
}

/// KEY: the same test in other words on the main the merge was made on is the merge's own: held as before.
#[tokio::test]
async fn the_same_test_in_other_words_is_held_as_before() {
    let on_merge = [("b", "job::tests::flaky", AT, "the merge's new cause")];
    let on_base = [("b", "job::tests::flaky", AT, "main's old cause")];
    let (r, _s) = red(&on_merge, &base_of(&on_base));
    let (branch, _) = r.seed("trim-the-sails", EDITS_A, SONNET);
    let main = r.upstream_main();
    let pass = r.core.self_join_pass_yes(&r.seams()).await.unwrap();
    assert_eq!(pass.stopped, [(branch, "gate".to_string())], "{pass:?}");
    assert_eq!(r.upstream_main(), main);
    assert!(r.rows("self.base.red").is_empty());
}

/// A merge that adds a failure beside a base red is held, and the hold names both.
#[tokio::test]
async fn a_merge_that_adds_a_failure_beside_a_base_red_is_held() {
    let fails = [
        ("b", "job::tests::flaky", AT, "the same words"),
        (
            "c",
            "tests::broken_by_a",
            "crates/c/src/lib.rs:3:9",
            "the merge broke this",
        ),
    ];
    let (r, _s) = red(&fails, &base_of(&fails[..1]));
    let (branch, _) = r.seed("trim-the-sails", EDITS_A, SONNET);
    let main = r.upstream_main();
    let pass = r.core.self_join_pass_yes(&r.seams()).await.unwrap();
    assert_eq!(pass.stopped, [(branch, "gate".to_string())], "{pass:?}");
    assert_eq!(r.upstream_main(), main);
    let why = r.rows("self.join.stopped")[0]["why"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(
        why.contains("c tests::broken_by_a") && why.contains("b job::tests::flaky"),
        "{why}"
    );
    assert!(why.contains("the others count"), "{why}");
}

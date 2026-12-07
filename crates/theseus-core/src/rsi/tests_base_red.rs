//! Telling main's red from the branch's (issue 80): what a failed test's words are, when two failures are the
//! same, and what a red gate's failures split into. The harness tests that run it through `self.propose_change`
//! and the join are `tests_pr::told::base_red` and `join::tests_base_red`; the helpers they share are here.

use super::base_red::{signature, signatures, split, unreached_inputs, whole_failures, Split};
use super::rerun::Failed;

pub(crate) fn failed(binary: &str, test: &str) -> Failed {
    Failed {
        binary: binary.into(),
        test: test.into(),
    }
}

/// One failed test's block, as nextest prints it: the status line, then its output with a panic.
pub(crate) fn block(binary: &str, test: &str, at: &str, message: &str) -> String {
    format!(
        "        FAIL [   0.020s] {binary} {test}\n  stdout ───\n\n    running 1 test\n    test {test} ... FAILED\n\n  \
         stderr ───\n\n    thread '{test}' (77) panicked at {at}:\n    {message}\n    note: run with \
         `RUST_BACKTRACE=1` environment variable to display a backtrace\n\n"
    )
}

/// A suite log of `ran` tests that failed the given blocks: `(binary, test, location, message)`.
pub(crate) fn suite_of(ran: u32, fails: &[(&str, &str, &str, &str)]) -> String {
    let blocks: String = fails.iter().map(|f| block(f.0, f.1, f.2, f.3)).collect();
    let again: String = fails
        .iter()
        .map(|f| format!("        FAIL [   0.020s] {} {}\n", f.0, f.1))
        .collect();
    format!(
        "    Starting {ran} tests across 3 binaries\n        PASS [   0.010s] a tests::ok\n{blocks}        PASS [   \
         0.010s] c tests::fine\n------------\n     Summary [   0.050s] {ran} tests run: {} passed, {} failed, 0 \
         skipped\n{again}error: test run failed\n",
        ran as usize - fails.len(),
        fails.len(),
    )
}

/// What the base run prints for the tests asked of it: the failed ones with their blocks.
pub(crate) fn base_of(fails: &[(&str, &str, &str, &str)]) -> String {
    suite_of(fails.len() as u32, fails)
        .replace("        PASS [   0.010s] a tests::ok\n", "")
        .replace("        PASS [   0.010s] c tests::fine\n", "")
}

const AT: &str = "crates/b/src/job.rs:12:5";

#[test]
fn a_signature_is_the_first_panics_place_and_words() {
    let b = suite_of(3, &[("b", "job::tests::flaky", AT, "assertion failed: ok")]);
    let sigs = signatures(&b);
    assert_eq!(
        sigs[&failed("b", "job::tests::flaky")].as_deref(),
        Some("crates/b/src/job.rs:12:5\nassertion failed: ok")
    );
}

/// What changes from one run to the next is left out: a temporary directory, a loopback port, a hash.
#[test]
fn what_changes_between_runs_is_no_part_of_the_words() {
    let one = suite_of(
        3,
        &[(
            "b",
            "t",
            AT,
            "the join did not land: /tmp/theseus-test-bvFhWv/filter-ran at 127.0.0.1:41233 head 793c912dc3d3",
        )],
    );
    let two = suite_of(
        3,
        &[(
            "b",
            "t",
            AT,
            "the join did not land: /tmp/theseus-test-Zq81xA/filter-ran at 127.0.0.1:50122 head 1ee6909337170083",
        )],
    );
    assert_eq!(signatures(&one), signatures(&two));
    // A different message, a different place and a different number are different words; so is a different stable path.
    for different in ["the join did not land: /tmp/theseus-test-Zq81xA/other-file at 127.0.0.1:50122 head 1ee6909337170083",
                      "the join did not land: /tmp/input/filter-ran at 127.0.0.1:50122 head 1ee6909337170083"] {
        assert_ne!(signatures(&one), signatures(&suite_of(3, &[("b", "t", AT, different)])), "{different}");
    }
    let long = |n: &str| signatures(&suite_of(3, &[("b", "t", AT, &format!("left: {n}"))]));
    assert_ne!(
        long("10000000000000000000000000000000"),
        long("20000000000000000000000000000000"),
        "a plain number of any length is kept"
    );
    let numbers = |n: &str| signatures(&suite_of(3, &[("b", "t", AT, &format!("left: {n}"))]));
    assert_ne!(
        numbers("10000000"),
        numbers("20000000"),
        "a plain number is kept"
    );
    // A different message, a different place, and a count are all different words.
    let message = suite_of(3, &[("b", "t", AT, "the join landed")]);
    let place = suite_of(
        3,
        &[(
            "b",
            "t",
            "crates/b/src/job.rs:13:5",
            "the join did not land: /tmp/x",
        )],
    );
    assert_ne!(signatures(&one), signatures(&message));
    assert_ne!(signatures(&one), signatures(&place));
}

/// A block with no panic (a test that exited, was cut or printed nothing) proves nothing: no signature.
#[test]
fn a_failure_with_no_panic_has_no_words_to_compare() {
    let log = "    Starting 1 test across 1 binary\n        FAIL [ 0.1s] b t\n  stdout ───\n\n  stderr ───\n\n    \
               exited with status 3\n     Summary [ 0.1s] 1 test run: 0 passed, 1 failed, 0 skipped\n        FAIL [ \
               0.1s] b t\n";
    assert_eq!(signatures(log)[&failed("b", "t")], None);
    assert_eq!(signature(&["no panic here"]), None);
}

/// A test's printed text is data: a second panic line, one in the standard output, a message too long to compare
/// whole, and a block with no standard-error section all leave a failure with no words to compare.
#[test]
fn printed_text_cannot_stand_for_the_panic() {
    let panic = "    thread 'x' (7) panicked at crates/b/src/job.rs:12:5:\n    boom\n    note: run with `RUST_BACKTRACE=1`\n";
    let wrap = |out: &str, err: &str| {
        format!("    Starting 1 test across 1 binary\n        FAIL [ 0.1s] b t\n  stdout ───\n\n{out}  stderr ───\n\n{err}     Summary [ 0.1s] 1 test run: 0 passed, 1 failed, 0 skipped\n        FAIL [ 0.1s] b t\n")
    };
    let sig = |log: &str| signatures(log)[&failed("b", "t")].clone();
    assert!(sig(&wrap("", panic)).is_some());
    assert_eq!(
        sig(&wrap(panic, "")),
        None,
        "a panic line printed to the standard output"
    );
    assert_eq!(
        sig(&wrap("", &format!("{panic}{panic}"))),
        None,
        "two panic lines: a printed one hides the real"
    );
    let long = format!(
        "    thread 'x' (7) panicked at a.rs:1:1:\n{}",
        "    line\n".repeat(300)
    );
    assert_eq!(sig(&wrap("", &long)), None, "never a cut message");
    let not_a_thread = "    a log line that says panicked at a.rs:1:1: boom\n";
    assert_eq!(
        sig(&wrap("", not_a_thread)),
        None,
        "not a thread's panic line"
    );
    let no_section = "    Starting 1 test across 1 binary\n        FAIL [ 0.1s] b t\n    thread 'x' panicked at a.rs:1:1:\n    boom\n     Summary [ 0.1s] 1 test run: 0 passed, 1 failed, 0 skipped\n        FAIL [ 0.1s] b t\n";
    assert_eq!(sig(no_section), None);
}

/// The runner's framing is data a test can print: a status word or the hint inside the message, a printed marker, or a
/// printed `PASS` ahead of the real panic leave the failure with no words to compare (never a prefix that matches).
#[test]
fn printed_framing_leaves_no_words_to_compare() {
    let wrap = |out: &str, err: &str| {
        format!("    Starting 1 test across 1 binary\n        FAIL [ 0.1s] b t\n  stdout ───\n\n{out}  stderr ───\n\n{err}     Summary [ 0.1s] 1 test run: 0 passed, 1 failed, 0 skipped\n        FAIL [ 0.1s] b t\n")
    };
    let hint =
        "    note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace\n";
    let head = "    thread 'x' (7) panicked at crates/b/src/job.rs:12:5:\n";
    let sig = |log: &str| signatures(log)[&failed("b", "t")].clone();
    let ok = format!("{head}    common prefix\n    old cause\n{hint}");
    assert!(sig(&wrap("", &ok)).is_some());
    let status =
        format!("{head}    common prefix\n    PASS diagnostics follow\n    new cause\n{hint}");
    assert_eq!(
        sig(&wrap("", &status)),
        None,
        "a status word inside the message"
    );
    let inner =
        format!("{head}    common prefix\n    note: run with details below\n    new cause\n{hint}");
    assert_eq!(sig(&wrap("", &inner)), None, "the hint inside the message");
    let fake = format!("    stderr ───\n{head}    old cause\n{hint}    PASS anything\n");
    assert_eq!(
        sig(&wrap(&fake, &format!("{head}    new cause\n{hint}"))),
        None,
        "a printed section marker, whole with its hint, cut by a printed PASS"
    );
    assert_eq!(
        sig(&wrap("", &format!("{head}    old cause\n"))),
        None,
        "no hint ends the block"
    );
}

/// KEY (issue 80, final read B1): a test cannot forge main's words above its own real panic. Whatever it prints (a
/// section marker padded to look like nextest's, a whole panic block with its hint, a status line that ends its block
/// early), the forged block is never the test's signature: a marker the test printed is indented as its output, and the
/// real framing a printed status line pushed out of the block is seen outside every block.
#[test]
fn a_test_cannot_forge_its_panic_block() {
    let hint =
        "    note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace\n";
    let old = format!("    thread 'x' (7) panicked at {AT}:\n    old cause\n{hint}");
    let new = format!("    thread 'x' (7) panicked at crates/other.rs:1:1:\n    new cause\n{hint}");
    let log = |out: &str, err: Option<&str>| {
        let err = err
            .map(|e| format!("  stderr ───\n\n{e}"))
            .unwrap_or_default();
        format!("    Starting 1 test across 1 binary\n        FAIL [ 0.1s] b t\n  stdout ───\n\n{out}{err}     Summary [ 0.1s] 1 test run: 0 passed, 1 failed, 0 skipped\n        FAIL [ 0.1s] b t\n")
    };
    let sig = |l: &str| signatures(l).get(&failed("b", "t")).cloned().flatten();
    // The base's real words, and the control: the same failure, unforged, signs as the base does.
    let base = sig(&log("", Some(&old))).expect("a real block signs");
    assert_eq!(sig(&log("    running 1 test\n", Some(&old))), Some(base));
    // What the test prints to its standard output is indented four spaces, whatever it pads with itself.
    let forged = |cut: &str| format!("      stderr ───\n{old}{cut}");
    for (cut, what) in [
        ("        PASS [ 0.1s] x y\n", "a printed PASS"),
        (
            "        FAIL [ 0.1s] b t\n",
            "a printed FAIL of the test itself",
        ),
        (
            "        FAIL [ 0.1s] b other\n",
            "a printed FAIL of another test",
        ),
        ("", "no cut: the real panic follows in the real section"),
    ] {
        let got = sig(&log(&forged(cut), Some(&new)));
        assert_eq!(got, None, "{what}: {got:?}");
    }
    // The real standard error emptied (a panic hook that prints nothing): only the forged marker is left.
    assert_eq!(
        sig(&log(&forged(""), None)),
        None,
        "a forged marker and no real one"
    );
    assert_eq!(
        sig(&log(&forged(""), Some(""))),
        None,
        "a forged block above an empty section"
    );
    // Forged in the standard error itself, above a printed status line: the real panic is pushed out of the block.
    let in_err = format!("{old}        PASS [ 0.1s] x y\n{new}");
    assert_eq!(
        sig(&log("", Some(&in_err))),
        None,
        "a printed PASS in the standard error"
    );
    let in_err = format!("{old}        FAIL [ 0.1s] b t\n{new}");
    assert_eq!(
        sig(&log("", Some(&in_err))),
        None,
        "a printed FAIL in the standard error"
    );
}

/// The first block of a test is its own: the summary's repeat of its status line adds none.
#[test]
fn the_summarys_repeat_of_a_failure_adds_no_block() {
    let log = suite_of(3, &[("b", "t", AT, "first"), ("c", "u", AT, "second")]);
    let sigs = signatures(&log);
    assert_eq!(sigs.len(), 2);
    assert!(sigs[&failed("c", "u")]
        .as_deref()
        .unwrap()
        .ends_with("second"));
}

#[test]
fn a_run_that_cannot_be_read_whole_has_no_failures_to_give() {
    let ok = "    Starting 1 test across 1 binary\n        PASS [ 0.1s] b t\n     Summary [ 0.1s] 1 test run: 1 passed, 0 \
              skipped\n";
    assert_eq!(whole_failures(ok), Some(vec![]), "a run that passed");
    let red = base_of(&[("b", "t", AT, "x")]);
    assert_eq!(whole_failures(&red), Some(vec![failed("b", "t")]));
    for (what, log) in [
        ("no summary", "error: could not compile `b`\n".to_string()),
        (
            "a timeout",
            red.replace(
                "FAIL [   0.020s] b t\n  stdout",
                "TIMEOUT [ 9.0s] b t\n  stdout",
            ),
        ),
        ("nothing ran", "error: no tests to run\n".to_string()),
    ] {
        assert_eq!(whole_failures(&log), None, "{what}");
    }
}

const BASE: &str = "0123456789abcdef0123456789abcdef01234567";

fn failures(names: &[(&str, &str)]) -> Vec<Failed> {
    names.iter().map(|(b, t)| failed(b, t)).collect()
}

/// KEY: a failure that is in the same words on the base, and that the change cannot reach, is main's.
#[test]
fn a_failure_in_the_same_words_on_the_base_is_main_s() {
    let on_branch = suite_of(3, &[("b", "t", AT, "the same")]);
    let on_base = base_of(&[("b", "t", AT, "the same")]);
    let f = failures(&[("b", "t")]);
    let s = split(BASE, &f, &f, &on_branch, &on_base).unwrap();
    assert_eq!(s.reds, f);
    assert!(s.own.is_empty());
    assert!(s.green_over_known());
    assert!(
        s.said().contains("green over a known base red"),
        "{}",
        s.said()
    );
    let rows = s.rows("item", "self/b", "gate");
    assert_eq!(rows.len(), 1);
}

/// KEY: the same test failing in other words on the branch is the branch's: its own cause does not hide behind main's.
#[test]
fn a_failure_in_other_words_is_the_branchs_own() {
    let on_branch = suite_of(3, &[("b", "t", AT, "a new cause")]);
    let on_base = base_of(&[("b", "t", AT, "main's old cause")]);
    let f = failures(&[("b", "t")]);
    let s = split(BASE, &f, &f, &on_branch, &on_base).unwrap();
    assert!(s.reds.is_empty());
    assert_eq!(s.own, f);
    assert!(!s.green_over_known());
}

/// KEY: a test that passes on the base, or is not on it, is the branch's.
#[test]
fn a_test_that_passes_on_the_base_or_is_not_there_is_the_branchs() {
    let on_branch = suite_of(3, &[("b", "t", AT, "x"), ("b", "added", AT, "y")]);
    // The base ran `t` (which passed) and had no `added`.
    let on_base = "    Starting 1 test across 1 binary\n        PASS [ 0.1s] b t\n     Summary [ 0.1s] 1 test run: 1 passed, 0 \
                   skipped\n";
    let f = failures(&[("b", "added"), ("b", "t")]);
    let s = split(BASE, &f, &f, &on_branch, on_base).unwrap();
    assert!(s.reds.is_empty(), "{s:?}");
    assert_eq!(s.own.len(), 2);
}

/// KEY: a failure the change can reach is never a base red, whatever the base says of it.
#[test]
fn a_failure_the_change_reaches_is_never_a_base_red() {
    let on_branch = suite_of(3, &[("b", "t", AT, "same"), ("c", "u", AT, "same")]);
    let on_base = base_of(&[("b", "t", AT, "same"), ("c", "u", AT, "same")]);
    let both = failures(&[("b", "t"), ("c", "u")]);
    // Only `b t` was tried on the base: the change cannot reach it.
    let s = split(BASE, &both, &failures(&[("b", "t")]), &on_branch, &on_base).unwrap();
    assert_eq!(s.reds, failures(&[("b", "t")]));
    assert_eq!(s.own, failures(&[("c", "u")]));
    assert!(
        !s.green_over_known(),
        "one failure is the branch's: red as before"
    );
    assert!(s.said().contains("the others count"), "{}", s.said());
}

/// A base that did not build, or whose run was cut, proves nothing.
#[test]
fn a_base_run_that_cannot_be_read_whole_proves_nothing() {
    let on_branch = suite_of(3, &[("b", "t", AT, "x")]);
    let f = failures(&[("b", "t")]);
    assert_eq!(
        split(BASE, &f, &f, &on_branch, "error: could not compile `b`\n"),
        None
    );
}

/// A forged line in a log that is the branch's own output cannot make another test's failure main's: a
/// failure is main's only when the base's own log has it with the same words.
#[test]
fn a_name_only_the_branchs_log_claims_is_not_main_s() {
    let on_branch = suite_of(3, &[("b", "t", AT, "x")]);
    let on_base = base_of(&[("b", "other", AT, "x")]);
    let f = failures(&[("b", "t")]);
    let s = split(BASE, &f, &f, &on_branch, &on_base).unwrap();
    assert!(s.reds.is_empty());
}

/// What a gate that stopped at its suite never checked is judged by its inputs, so a merge that changes any of them
/// is not let through on a base red.
#[test]
fn the_inputs_of_the_checks_after_the_suite_are_named() {
    let p = |s: &str| s.to_string();
    assert_eq!(unreached_inputs(&[p("crates/a/src/lib.rs")]), None);
    for hit in [
        "Cargo.toml",
        "crates/a/Cargo.toml",
        "Cargo.lock",
        "deny.toml",
        "scripts/gate.sh",
        ".cargo/config.toml",
        "crates/a/.cargo/config.toml",
    ] {
        assert_eq!(
            unreached_inputs(&[p("crates/a/src/lib.rs"), p(hit)]),
            Some(p(hit)),
            "{hit}"
        );
    }
}

#[test]
fn a_split_names_its_base_reds_and_says_how_many() {
    let s = Split {
        base: BASE.into(),
        reds: failures(&[("b", "t"), ("b", "u")]),
        own: vec![],
        unreached: None,
    };
    assert_eq!(s.names(), ["b t", "b u"]);
    assert!(
        s.said().contains("2 tests that fail the same way"),
        "{}",
        s.said()
    );
    assert!(s.said().contains(&BASE[..12]));
}

//! Base-red items close on their own once their reds are gone (issue 96), through the whole night,
//! on the recorded shape of the 2026-12-08/09 gates: one self gate recorded nine sudo tests and the
//! process-listing test as base reds (the self build's L1 view showed root's files as the overflow
//! uid, and the listing test raced its child), and the nights filed an item for each. A later
//! green gate that recorded only the sudo reds closes the listing test's item and no other; a
//! green gate with no base red closes the rest; a red gate closes nothing.

use super::*;

/// The base reds the 2026-12-09 gates recorded (`self-20261209-tsk-01a2594bb0e071fdb62f20c5285effa6`'s
/// report names the nine; the listing test is the others' tenth).
const SUDO: [&str; 9] = [
    "sudo::tests::a_password_that_cannot_be_kept_out_of_view_is_refused",
    "sudo::tests::only_a_sudo_root_owns_in_directories_root_owns_is_trusted",
    "sudo::tests::the_argv_is_sudos_and_the_password_goes_to_its_input_alone",
    "sudo::tests::the_shell_given_the_password_is_a_file_root_owns",
    "tests_sudo::a_password_the_command_prints_is_scrubbed_from_its_result",
    "tests_sudo::an_approved_call_does_not_run_after_another_participants_message",
    "tests_sudo::every_call_asks_whatever_would_let_another_run_unasked",
    "tests_sudo::only_the_owners_press_approves_it",
    "tests_sudo::the_owners_press_runs_one_call_and_the_password_goes_to_sudos_input_alone",
];
const LISTING: &str =
    "look::machine::tests::the_real_machine_is_listed_and_an_environment_is_never_in_it";

/// A gate's base-red row for `test`, as `base_red::Split::rows` writes it.
fn base_red(c: &Core, branch: &str, test: &str) {
    let item = branch.trim_start_matches("self/20261209-");
    seed(
        c,
        "self.base.red",
        json!({"item": item, "branch": branch, "base": "30532db5cb12", "binary": "theseus-core",
               "test": test, "point": "gate",
               "what": format!("theseus-core {test} fails the same way on the unmodified base 30532db5cb12"),
               "why": "outside the name-based reach check of the change, and failing the same way on the unmodified base: main's red, not this branch's cause",
               "numbers": null, "undo": null}),
        tick(),
    );
}

/// A branch's `self.branch.built` row with gate `gate`.
fn built(c: &Core, branch: &str, gate: &str) {
    let item = branch.trim_start_matches("self/20261209-");
    let row = SelfBranchBuilt {
        item,
        issue: "recorded",
        branch,
        head: Some("d2926709122b7e1ce031ef357160a0368fc6453a"),
        gate,
        report: None,
        cost_usd: 7.5567,
        stopped_at: None,
        why: "recorded",
        numbers: json!({}),
    };
    c.rec(None).record(&row);
}

fn state_of(c: &Core, test: &str) -> String {
    let title = format!("Base red: theseus-core {test}");
    listed(c)
        .into_iter()
        .find(|i| i.title == title)
        .map(|i| i.state)
        .unwrap_or_else(|| format!("not filed: {test}"))
}

/// KEY: the recorded night files an item a test; a green gate that recorded only the sudo reds
/// closes the listing test's item, done, and leaves the nine open; a green gate with no base red
/// closes the nine. A red gate in between closes nothing. The night's note says what closed.
#[test]
fn the_base_red_items_close_once_a_green_gate_ran_their_tests() {
    let c = acting(0, 40);
    let a = "self/20261209-tsk-01a2594bb0e071fdb62f20c5285effa6";
    for t in SUDO.iter().chain([&LISTING]) {
        base_red(&c, a, t);
    }
    built(&c, a, "red");
    let first = c.backlog_night(step_now()).unwrap();
    assert_eq!(first.filed.len(), 10, "{:?}", listed(&c));
    for t in SUDO.iter().chain([&LISTING]) {
        assert_eq!(state_of(&c, t), "proposed", "{t}");
    }

    // A red gate with none of them recorded is no evidence: nothing closes.
    built(&c, "self/20261209-tsk-red", "red");
    let quiet = c.backlog_night(step_now()).unwrap();
    assert!(quiet.cleared.is_empty(), "{:?}", quiet.cleared);

    // Green over the nine known base reds: the listing test ran and was not red.
    let b = "self/20261209-tsk-01a25aacb55a73aa8874dc523cff23f6";
    for t in SUDO {
        base_red(&c, b, t);
    }
    built(&c, b, "green");
    let second = c.backlog_night(step_now()).unwrap();
    assert_eq!(second.cleared.len(), 1, "{:?}", second.cleared);
    assert_eq!(state_of(&c, LISTING), "done");
    for t in SUDO {
        assert_eq!(state_of(&c, t), "proposed", "{t}");
    }
    let note =
        crate::rsi::backlog::start::night_text(&second, |id| crate::rsi::backlog::start::Item {
            title: id.to_string(),
            count: 1,
            since_ms: 0,
        });
    assert!(note.contains("closed, its red is gone"), "{note}");
    assert!(note.contains("1 closed"), "{note}");

    // A green gate with no base red: the nine close too, and nothing is remembered as dropped.
    built(&c, "self/20261209-tsk-green", "green");
    let third = c.backlog_night(step_now()).unwrap();
    assert_eq!(third.cleared.len(), 9, "{:?}", third.cleared);
    for t in SUDO {
        assert_eq!(state_of(&c, t), "done", "{t}");
    }
    let done = listed(&c)
        .into_iter()
        .find(|i| i.title.ends_with(LISTING))
        .unwrap();
    assert!(
        done.evidence.iter().any(|e| e.starts_with("cleared:night")),
        "{:?}",
        done.evidence
    );

    // The same test red again files afresh: the cause was not remembered.
    let d = "self/20261209-tsk-again";
    base_red(&c, d, LISTING);
    built(&c, d, "red");
    let again = c.backlog_night(step_now()).unwrap();
    assert_eq!(again.filed.len(), 1, "{:?}", again.filed);
}

/// The wall clock a moment on, so a night's rows and its read never share a millisecond.
fn step_now() -> u64 {
    std::thread::sleep(std::time::Duration::from_millis(3));
    tick()
}

//! A base red as an item of its own (issue 80): the cause a `self.base.red` row makes, the open problem its item
//! states (issue 96), and when it closes on its own (issue 96).

use serde_json::json;

use super::base_red::{cause_of, cleared, objective_of, of_row, KEY};
use super::keel;
use super::read::{obs, Obs};
use crate::ledger::LedgerRow;

fn row(binary: &str, test: &str) -> LedgerRow {
    LedgerRow::named(
        "self.base.red",
        None,
        None,
        json!({"binary": binary, "test": test, "what": format!("{binary} {test} fails the same way on the unmodified base"),
               "item": "trim-the-sails", "branch": "self/b", "base": "0123456789ab", "point": "gate"}),
    )
}

fn seen(binary: &str, test: &str) -> Option<Obs> {
    let r = row(binary, test);
    of_row(obs("self.base.red", 9, &r), &r)
}

/// KEY: one test is one cause, wherever it is seen, and no word in its name makes the keel hold it for the owner.
#[test]
fn a_test_is_one_cause_and_no_word_of_its_name_is_a_keel_class() {
    let a = seen(
        "theseus-core",
        "rsi::sealed::tests::format_the_policy_ceiling",
    )
    .unwrap();
    let b = seen(
        "theseus-core",
        "rsi::sealed::tests::format_the_policy_ceiling",
    )
    .unwrap();
    assert_eq!(a.key, b.key);
    assert!(a.key.starts_with(KEY));
    assert_ne!(a.key, seen("theseus-core", "other::test").unwrap().key);
    assert_ne!(
        a.key,
        seen(
            "theseus-store",
            "rsi::sealed::tests::format_the_policy_ceiling"
        )
        .unwrap()
        .key
    );
    assert_eq!(keel::class_of(&a.key), None, "{}", a.key);
    assert_eq!(
        a.title,
        "Base red: theseus-core rsi::sealed::tests::format_the_policy_ceiling"
    );
    assert!(
        a.note.contains("fails the same way on the unmodified base"),
        "{}",
        a.note
    );
    assert_eq!(a.source, "self.base.red");
}

/// A name outside the plain alphabet is never filed: it could carry anything into a title.
#[test]
fn a_name_outside_the_plain_alphabet_is_not_filed() {
    assert!(seen("theseus-core", "ok::test; rm -rf").is_none());
    assert!(seen("theseus core", "ok").is_none());
}

/// Issue 96: the item is an open problem: what is red and where, the evidence, how anyone would know it is fixed,
/// that the whole tree is the builder's, and the call to make; no list of what not to do.
#[test]
fn a_base_reds_item_is_an_open_problem_with_no_prohibition() {
    let o = seen(
        "theseus-core",
        "sudo::tests::the_shell_given_the_password_is_a_file_root_owns",
    )
    .unwrap();
    let c = super::read::group(vec![o]).remove(0);
    let text = objective_of(&c, "tsk_x");
    for want in [
        "The problem: main's test `theseus-core sudo::tests::the_shell_given_the_password_is_a_file_root_owns`",
        "the evidence is on this task",
        "It is fixed when the test passes in the loop's gate for the right reason",
        "you have the whole tree, and you decide",
        "self.propose_change { item: \"tsk_x\"",
    ] {
        assert!(text.contains(want), "{want}: {text}");
    }
    for gone in [
        "Never",
        "never",
        "Do not",
        "do not",
        "in scope for editing",
        "nothing else of a test",
    ] {
        assert!(!text.contains(gone), "{gone}: {text}");
    }
}

fn at(mut r: LedgerRow, ms: u64) -> LedgerRow {
    r.at_unix_ms = ms;
    r
}

fn red(branch: &str, test: &str, ms: u64) -> LedgerRow {
    let mut r = row("theseus-core", test);
    r.data["branch"] = json!(branch);
    at(r, ms)
}

fn built(branch: &str, gate: &str, ms: u64) -> LedgerRow {
    at(
        LedgerRow::named(
            "self.branch.built",
            None,
            None,
            json!({"item": "x", "branch": branch, "head": "d2926709122b7e1ce031ef357160a0368fc6453a",
                   "gate": gate}),
        ),
        ms,
    )
}

/// Issue 96, KEY: an open base-red item clears when a green gate ran after it was last seen and recorded no base red
/// for its test. Green over other known base reds clears it; green over its own does not; a red gate never does; a
/// green gate before its last sighting does not; a cause of another kind is never touched.
#[test]
fn a_base_red_clears_once_a_green_gate_ran_its_test() {
    let (sudo, listing) = (
        "sudo::tests::the_argv_is_sudos_and_the_password_goes_to_its_input_alone",
        "look::machine::tests::the_real_machine_is_listed_and_an_environment_is_never_in_it",
    );
    let (k_sudo, k_list) = (
        cause_of("theseus-core", sudo),
        cause_of("theseus-core", listing),
    );
    let open = vec![
        ("i_sudo".to_string(), k_sudo.clone(), 100),
        ("i_list".to_string(), k_list.clone(), 100),
        (
            "i_other".to_string(),
            "turn.failed:timeout".to_string(),
            100,
        ),
    ];
    // Before: a green gate at 50, before both were last seen, and a red gate after: nothing clears.
    let early = vec![built("self/a", "green", 50), built("self/b", "red", 200)];
    assert!(cleared(&early, &open).is_empty());
    // Green over the sudo test's known red: the listing test ran and passed.
    let over = vec![red("self/c", sudo, 300), built("self/c", "green", 301)];
    let got = cleared(&over, &open);
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0].0, "i_list");
    assert!(
        got[0].1.starts_with(
            "cleared: its test was not red in the green gate of self/c at d2926709122b"
        ),
        "{}",
        got[0].1
    );
    // A green gate with no base red: both clear, and the other cause is untouched.
    let clean = vec![built("self/d", "green", 400)];
    let mut ids: Vec<String> = cleared(&clean, &open).into_iter().map(|(i, _)| i).collect();
    ids.sort();
    assert_eq!(ids, ["i_list", "i_sudo"]);
    // A base red seen at the join is the join's, never charged to the next build of its branch's green.
    let mut joined = red("self/e", sudo, 500);
    joined.data["point"] = json!("join");
    let got = cleared(&[joined, built("self/e", "green", 501)], &open);
    assert_eq!(got.len(), 2, "{got:?}");
}

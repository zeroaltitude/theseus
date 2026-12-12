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
        "you have the whole tree, a keel file included, and you decide",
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

/// A join's row: its branch, whether its gate ran the whole suite, the base reds it recorded.
fn joined(branch: &str, suite: &str, reds: &[&str], ms: u64) -> LedgerRow {
    let reds: Vec<String> = reds.iter().map(|t| format!("theseus-core {t}")).collect();
    at(
        LedgerRow::named(
            "self.joined",
            None,
            None,
            json!({"item": "x", "branch": branch, "head": "d2926709122b",
                   "merge": "5f1e2d3c4b5a69788796a5b4c3d2e1f0aabbccdd", "gate": "green",
                   "numbers": {"suite": suite, "base_red": reds}}),
        ),
        ms,
    )
}

/// Issue 96, KEY: an open base-red item clears only on a join after it was last seen whose gate ran main's whole
/// suite and recorded no base red for its test. A join over the sudo test's known red clears the listing test; a
/// join whose suite was partial (a default-filter, a withheld set) clears nothing; a branch's own green gate is no
/// join and clears nothing; a join before the last sighting clears nothing; another kind of cause is never touched.
#[test]
fn a_base_red_clears_only_at_a_join_whose_whole_suite_ran_its_test() {
    let (sudo, listing) = (
        "sudo::tests::the_argv_is_sudos_and_the_password_goes_to_its_input_alone",
        "look::machine::tests::the_real_machine_is_listed_and_an_environment_is_never_in_it",
    );
    let open = vec![
        ("i_sudo".to_string(), cause_of("theseus-core", sudo), 100),
        ("i_list".to_string(), cause_of("theseus-core", listing), 100),
        (
            "i_other".to_string(),
            "turn.failed:timeout".to_string(),
            100,
        ),
    ];
    let green_build = at(
        LedgerRow::named(
            "self.branch.built",
            None,
            None,
            json!({"item": "x", "branch": "self/b", "gate": "green"}),
        ),
        200,
    );
    let none = vec![
        joined("self/a", "full", &[], 50),
        green_build,
        joined("self/p", "partial", &[], 300),
        joined("self/old", "", &[], 310),
    ];
    assert!(
        cleared(&none, &open).is_empty(),
        "{:?}",
        cleared(&none, &open)
    );
    let over = vec![joined("self/c", "full", &[sudo], 400)];
    let got = cleared(&over, &open);
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0].0, "i_list");
    assert!(
        got[0].1.starts_with("cleared: its test was not red in main's whole suite at the join of self/c as 5f1e2d3c4b5a"),
        "{}",
        got[0].1
    );
    let clean = vec![joined("self/d", "full", &[], 500)];
    let mut ids: Vec<String> = cleared(&clean, &open).into_iter().map(|(i, _)| i).collect();
    ids.sort();
    assert_eq!(ids, ["i_list", "i_sudo"]);
}

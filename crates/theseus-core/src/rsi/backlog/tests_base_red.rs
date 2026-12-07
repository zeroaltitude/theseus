//! A base red as an item of its own (issue 80): the cause a `self.base.red` row makes, the scope its item has, and the
//! files and tests that scope names.

use serde_json::json;
use theseus_protocol::tasks::TaskEvidence;

use super::base_red::{allows, allows_file, cause_of, file_of, of_row, scope_from, KEY};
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

fn evidence(identity: &str, note: &str) -> TaskEvidence {
    TaskEvidence {
        node: None,
        identity: identity.into(),
        note: Some(note.into()),
        by: "self-backlog".into(),
        at_ms: 1,
    }
}

/// KEY: the scope is read from evidence the night wrote, and only when the cause digest says the title is that test's:
/// a title a model or a branch wrote, or a digest of another test, widens nothing.
#[test]
fn the_scope_is_what_the_nights_own_evidence_names_and_nothing_a_word_can_widen() {
    let cause = cause_of("theseus-core", "config_change::tests_own_command::a_test");
    let good = evidence(
        &format!("cause:{cause}"),
        "Base red: theseus-core config_change::tests_own_command::a_test",
    );
    assert_eq!(
        scope_from(&[good.clone()]),
        [(
            "theseus-core".to_string(),
            "config_change::tests_own_command::a_test".to_string()
        )]
    );
    // The title of another test under this cause's digest, a cause that is not a base red's, and no note at all.
    let widened = evidence(
        &format!("cause:{cause}"),
        "Base red: theseus-core rsi::join::tests::everything",
    );
    let other = evidence("cause:turn.failed:timeout", "Base red: theseus-core a::b");
    let none = TaskEvidence {
        note: None,
        ..good.clone()
    };
    assert!(scope_from(&[widened, other, none]).is_empty());
}

/// The night's evidence only: a pair a writer computed correctly but wrote under its own name grants nothing, and a
/// second test in the evidence is no scope at all.
#[test]
fn only_the_nights_own_evidence_names_a_scope_and_only_one_test() {
    let (binary, test) = ("theseus-core", "config_change::tests_own_command::a_test");
    let pair = |by: &str, binary: &str, test: &str| TaskEvidence {
        by: by.into(),
        ..evidence(
            &format!("cause:{}", cause_of(binary, test)),
            &format!("Base red: {binary} {test}"),
        )
    };
    let night = pair("self-backlog", binary, test);
    assert_eq!(scope_from(&[night.clone()]).len(), 1);
    assert!(
        scope_from(&[pair("sess_a_model_s_own_call", binary, test)]).is_empty(),
        "a writer's own name"
    );
    assert!(scope_from(&[pair("owner", binary, test)]).is_empty());
    let second = pair("self-backlog", "theseus-core", "rsi::join::tests::another");
    assert!(
        scope_from(&[night, second]).is_empty(),
        "two tests are no scope"
    );
}

/// The file of a test is named by its package and its whole module ancestry.
#[test]
fn a_tests_file_is_named_by_its_package_and_its_whole_ancestry() {
    let (b, t) = (
        "theseus-core",
        "config_change::tests_own_command::a_daemon_without_the_tool_answers_nothing",
    );
    assert!(file_of(
        "crates/theseus-core/src/config_change/tests_own_command.rs",
        b,
        t
    ));
    assert!(file_of(
        "crates/theseus-core/src/config_change/tests_own_command/mod.rs",
        b,
        t
    ));
    // Another package, another directory, another module of the same file name, and the parent module's own file.
    assert!(!file_of(
        "crates/theseus-store/src/config_change/tests_own_command.rs",
        b,
        t
    ));
    assert!(!file_of(
        "crates/theseus-core/src/other/tests_own_command.rs",
        b,
        t
    ));
    assert!(!file_of(
        "crates/theseus-core/src/tests_own_command.rs",
        b,
        t
    ));
    assert!(!file_of(
        "crates/theseus-core/src/config_change/mod.rs",
        b,
        t
    ));
    assert!(!file_of(
        "crates/theseus-core/src/config_change/tests_other.rs",
        b,
        t
    ));
    // The conventional `tests` module is its own file (`a/tests.rs`); an inline module is never resolved.
    assert!(file_of(
        "crates/theseus-core/src/term/tests.rs",
        b,
        "term::tests::cat_echoes"
    ));
    assert!(file_of(
        "crates/theseus-core/src/term/tests/mod.rs",
        b,
        "term::tests::cat_echoes"
    ));
    assert!(
        !file_of(
            "crates/theseus-core/src/term.rs",
            b,
            "term::tests::cat_echoes"
        ),
        "an inline module"
    );
    assert!(!file_of(
        "crates/theseus-core/src/term/mod.rs",
        b,
        "term::tests::cat_echoes"
    ));
    assert!(!file_of(
        "crates/theseus-core/src/other/term/tests.rs",
        b,
        "term::tests::cat_echoes"
    ));
    // An integration test binary, a bare test name, a file outside `src`, and an empty binary name name no file.
    assert!(!file_of(
        "crates/theseus-core/tests/x.rs",
        "theseus-core::x",
        "t"
    ));
    assert!(!file_of("crates/theseus-core/src/x.rs", b, "bare_test"));
    assert!(!file_of(
        "crates/theseus-core/tests/term.rs",
        b,
        "term::tests::t"
    ));
    assert!(!file_of("x.rs", "", "a::b"));
}

#[test]
fn only_the_named_test_in_its_own_file_is_allowed() {
    let scope = [(
        "theseus-core".to_string(),
        "m::tests_x::the_test".to_string(),
    )];
    let file = "crates/theseus-core/src/m/tests_x.rs";
    assert!(allows(&scope, file, "the_test"));
    assert!(!allows(&scope, file, "another_test"));
    assert!(!allows(
        &scope,
        "crates/theseus-core/src/m/tests_y.rs",
        "the_test"
    ));
    assert!(
        !allows(&scope, "crates/other/src/m/tests_x.rs", "the_test"),
        "another package's file of the same name"
    );
    assert!(allows_file(&scope, file));
    assert!(!allows_file(&scope, "crates/theseus-core/src/m/tests_y.rs"));
    assert!(!allows(&[], file, "the_test"));
}

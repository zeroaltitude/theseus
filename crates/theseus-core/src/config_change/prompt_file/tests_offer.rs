//! The standing records still in force, offered once as lines of the owner's own instruction file (`offer.rs`).

use theseus_protocol::own_file::OwnFileState;
use theseus_protocol::{StandingKind, StandingRecord, StandingScope};

use super::offer::Offer;
use super::own_path;
use crate::rpc::Core;
use crate::tests_layouts::put_standing;

fn rec(n: u64, kind: StandingKind, text: &str, scope: StandingScope) -> StandingRecord {
    StandingRecord {
        id: format!("std_{n}"),
        kind,
        text: text.into(),
        scope,
        since_ms: 1_790_000_000_000 + n,
        until_ms: None,
        source: "the CLI".into(),
        ends: None,
    }
}

/// Three in force, one of them for one place, and one revoked.
fn held(core: &Core) {
    use StandingKind::{Fact, Order, Preference};
    let all = StandingScope::Everywhere;
    let s = &core.store;
    put_standing(s, &rec(1, Order, "never push to main", all.clone()));
    let boats = StandingScope::Place("discord:channel:42".into());
    put_standing(s, &rec(2, Preference, "short  answers\nplease", boats));
    put_standing(s, &rec(3, Fact, "keeps bees", all.clone()));
    put_standing(s, &rec(4, Order, "old and gone", all.clone()));
    let mut end = rec(5, Order, "", all);
    end.ends = Some("std_4".into());
    put_standing(s, &end);
}

const LINES: &str = "- never push to main\n\
    - About the owner: short answers please (only in the place discord:channel:42)\n\
    - About the owner: keeps bees\n";

fn asked(core: &Core) -> String {
    match core.offer_standing_lines(true).unwrap() {
        Offer::Asked(q) => q,
        o => panic!("{o:?}"),
    }
}

fn on_disk(core: &Core) -> String {
    std::fs::read_to_string(own_path(&core.cfg)).unwrap_or_default()
}

/// Every line on one card, asked once; his yes writes and accepts them, and the records are as they were.
#[tokio::test]
async fn the_records_in_force_are_offered_once_and_his_yes_writes_the_lines() {
    let dir = tempfile::tempdir().unwrap();
    let core = crate::tests_small_core::core_in(dir.path());
    held(&core);
    let q = asked(&core);
    let a = core.kernel.action(&q).unwrap().unwrap();
    let card = a.proposal.unwrap().args["question"]
        .as_str()
        .unwrap()
        .to_string();
    for l in LINES.lines() {
        assert!(card.contains(l), "{l}: {card}");
    }
    assert!(
        card.contains("The 3 standing records still in force"),
        "{card}"
    );
    assert!(
        !card.contains("old and gone") && !card.contains("Theseus's reason"),
        "{card}"
    );
    let health = core.health().own_file.unwrap();
    assert!(
        health.contains("3 lines") && health.contains("wait for your yes"),
        "{health}"
    );
    assert_eq!(on_disk(&core), "", "nothing before his yes");
    assert_eq!(
        core.offer_standing_lines(true).unwrap(),
        Offer::Open,
        "asked once"
    );

    core.confirm_action(&q, true, None, "test").unwrap();
    assert_eq!(on_disk(&core), LINES);
    assert_eq!(
        core.own_file_show().state,
        OwnFileState::Same,
        "accepted too"
    );
    assert_eq!(core.health().own_file, None);
    assert_eq!(core.offer_standing_lines(true).unwrap(), Offer::Nothing);
    let l = core.standing_list("the CLI").unwrap();
    assert_eq!(l.records.iter().filter(|r| r.state == "live").count(), 3);
}

/// His no is final; a question nobody answered is asked again at the next start, and not within the run.
#[tokio::test]
async fn a_no_is_final_and_an_unheard_question_is_asked_at_the_next_start() {
    let dir = tempfile::tempdir().unwrap();
    let core = crate::tests_small_core::core_in(dir.path());
    held(&core);
    let q = asked(&core);
    let a = core.kernel.action(&q).unwrap().unwrap();
    let late = crate::config_change::answer::Answer::Expired("nobody answered in 24 hours");
    core.answer_config_change(&a, late, crate::rpc::EXPIRY, crate::rpc::EXPIRY)
        .unwrap();
    assert_eq!(core.offer_standing_lines(false).unwrap(), Offer::Nothing);
    let health = core.health().own_file.unwrap();
    assert!(
        health.contains("3 lines") && health.contains("at the next start"),
        "{health}"
    );
    let again = asked(&core);
    assert_ne!(again, q);
    core.confirm_action(&again, false, None, "test").unwrap();
    assert_eq!(core.offer_standing_lines(true).unwrap(), Offer::Nothing);
    assert_eq!(core.health().own_file, None);
    assert_eq!(on_disk(&core), "");
}

/// A line kept on another card of his while the offer waits: his yes writes nothing, and the lines are asked again in the
/// same run, on the file as it is then.
#[tokio::test]
async fn a_yes_over_a_changed_file_is_asked_again_without_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let core = crate::tests_small_core::core_in(dir.path());
    held(&core);
    let q = asked(&core);
    core.add_own_line("- keep it short", "a test", "the owner", "cli")
        .unwrap();
    let _ = core.confirm_action(&q, true, None, "test");
    assert_eq!(on_disk(&core), "- keep it short\n");
    let health = core.health().own_file.unwrap();
    assert!(
        health.contains("3 lines") && health.contains("offered again in a few minutes"),
        "{health}"
    );
    let Offer::Asked(again) = core.offer_standing_lines(false).unwrap() else {
        panic!("not asked again");
    };
    core.confirm_action(&again, true, None, "test").unwrap();
    assert_eq!(on_disk(&core), format!("- keep it short\n{LINES}"));
    assert_eq!(core.offer_standing_lines(false).unwrap(), Offer::Nothing);
    assert_eq!(core.health().own_file, None);
}

/// While another text lies on disk than the one he accepted, nothing is asked and health says what waits; with none in
/// force, or every line in the file already, nothing is asked, written or said.
#[tokio::test]
async fn it_waits_for_the_files_accept_and_is_silent_with_nothing_to_offer() {
    let dir = tempfile::tempdir().unwrap();
    let core = crate::tests_small_core::core_in(dir.path());
    let at = || core.store.stats().unwrap().last_position;
    let was = at();
    assert_eq!(core.offer_standing_lines(true).unwrap(), Offer::Nothing);
    assert_eq!((at(), core.health().own_file), (was, None));

    held(&core);
    std::fs::write(own_path(&core.cfg), "- somebody else's rule\n").unwrap();
    let was = at();
    assert_eq!(core.offer_standing_lines(true).unwrap(), Offer::Waits);
    assert_eq!(at(), was, "nothing is asked");
    let health = core.health().own_file.unwrap();
    assert!(
        health.contains("3 lines") && health.contains("own-file accept"),
        "{health}"
    );

    std::fs::remove_file(own_path(&core.cfg)).unwrap();
    for l in LINES.lines() {
        core.add_own_line(l, "a test", "the owner", "cli").unwrap();
    }
    assert_eq!(core.offer_standing_lines(true).unwrap(), Offer::Nothing);
    assert_eq!(core.health().own_file, None);
}

/// A rule with an end says when it ends in its line: a file's line does not end by itself. Past its end it is not
/// offered.
#[tokio::test]
async fn a_rule_that_ends_is_offered_with_its_end() {
    let dir = tempfile::tempdir().unwrap();
    let core = crate::tests_small_core::core_in(dir.path());
    let now = theseus_protocol::now_unix_ms();
    let all = StandingScope::Everywhere;
    let ends = |n, text: &str, at| {
        let mut r = rec(n, StandingKind::Order, text, all.clone());
        r.until_ms = Some(at);
        put_standing(&core.store, &r);
    };
    ends(1, "no calls before noon", now + 86_400_000);
    ends(2, "over since yesterday", now - 86_400_000);
    let q = asked(&core);
    core.confirm_action(&q, true, None, "test").unwrap();
    let day = crate::owner_note::day(now + 86_400_000);
    let line = on_disk(&core);
    assert!(
        line.starts_with(&format!("- no calls before noon (only until {day} "))
            && line.lines().count() == 1,
        "{line}"
    );
}

/// A text he has not accepted says nothing for him, though it holds every line; and lines that would pass what is carried
/// of the file are not offered, for they would be accepted and never read. Health says which.
#[tokio::test]
async fn a_text_not_accepted_and_a_full_file_both_wait() {
    let dir = tempfile::tempdir().unwrap();
    let core = crate::tests_small_core::core_in(dir.path());
    held(&core);
    std::fs::write(own_path(&core.cfg), LINES).unwrap();
    assert_eq!(core.offer_standing_lines(true).unwrap(), Offer::Waits);
    let health = core.health().own_file.unwrap();
    assert!(
        health.contains("3 lines") && health.contains("own-file accept"),
        "{health}"
    );

    let full = format!("- {}\n", "w".repeat(crate::context_files::MAX_BYTES - 20));
    std::fs::write(own_path(&core.cfg), &full).unwrap();
    let digest = core.own_file_show().digest;
    core.own_file_accept(&digest, super::tests_own::owner())
        .unwrap();
    let sessions = || {
        core.store
            .list_sessions::<crate::session::SessionRecord>()
            .unwrap()
            .len()
    };
    let was = sessions();
    assert_eq!(core.offer_standing_lines(true).unwrap(), Offer::Waits);
    assert_eq!((sessions(), on_disk(&core)), (was, full.clone()));
    let health = core.health().own_file.unwrap();
    assert!(health.contains("has no room"), "{health}");
    let e = core
        .add_own_line(
            "- a line longer than what is left",
            "a test",
            "the owner",
            "cli",
        )
        .unwrap_err();
    assert!(e.contains("has no room") && e.contains("stays open"), "{e}");
    assert_eq!(on_disk(&core), full, "nothing is written");

    // Accepted, and longer than is carried already: shortening it helps, and no accept does.
    std::fs::write(own_path(&core.cfg), full.repeat(2)).unwrap();
    let digest = core.own_file_show().digest;
    core.own_file_accept(&digest, super::tests_own::owner())
        .unwrap();
    assert_eq!(core.offer_standing_lines(true).unwrap(), Offer::Waits);
    let health = core.health().own_file.unwrap();
    assert!(
        health.contains("is longer than the 65,536 bytes") && !health.contains("own-file accept"),
        "{health}"
    );
}

/// Health names what would help: an accept only where one would. A file that cannot be read, a link in its place, and an
/// accepted version the store cannot say are none of those, and the offer waits in each.
#[tokio::test]
async fn health_says_accept_only_where_an_accept_helps() {
    use crate::project_context::own_file::{now_key, pid, Missed};
    let at = |f: &dyn Fn(&Core)| {
        let dir = tempfile::tempdir().unwrap();
        let core = crate::tests_small_core::core_in(dir.path());
        core.own_file_accept("", super::tests_own::owner()).unwrap();
        held(&core);
        f(&core);
        assert_eq!(core.offer_standing_lines(true).unwrap(), Offer::Waits);
        let health = core.standing_offer_health().unwrap();
        assert!(
            health.contains("3 lines") && health.contains("cannot be offered yet"),
            "{health}"
        );
        health
    };
    let write = |core: &Core, bytes: &[u8]| std::fs::write(own_path(&core.cfg), bytes).unwrap();
    let helps = at(&|core| write(core, b"- by hand\n"));
    assert!(helps.contains("own-file accept"), "{helps}");
    for (health, says) in [
        (at(&|core| write(core, b"- \xff\xfe\n")), "it is not text"),
        (
            at(&|core| {
                let other = own_path(&core.cfg).with_file_name("OTHER.md");
                std::fs::write(&other, "- x\n").unwrap();
                std::os::unix::fs::symlink(other, own_path(&core.cfg)).unwrap();
            }),
            "is a link",
        ),
        (
            at(&|core| {
                write(
                    core,
                    "w".repeat(crate::context_files::MAX_BYTES + 9).as_bytes(),
                )
            }),
            "is longer than",
        ),
        (
            at(&|core| {
                let key = now_key(&pid(&own_path(&core.cfg)));
                core.store.put_meta(&key, &"not a pointer").unwrap();
            }),
            "cannot be read from the store",
        ),
        (
            at(&|core| core.runner.context_files.set_own_missed(Missed::Unknown)),
            "restart it first",
        ),
    ] {
        assert!(
            health.contains(says) && !health.contains("own-file accept"),
            "{says}: {health}"
        );
    }
}

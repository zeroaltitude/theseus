//! A change of the owner's own instruction file that Theseus proposes (build
//! 315): "always do X" is one line on one card, and his yes on it writes the
//! file and accepts that version in one act.

use std::os::unix::fs::PermissionsExt;

use serde_json::{json, Value};

use super::tests::{answer, Files};
use super::tests_accept::{absent, own, replies, seq};
use crate::approval::{Answerer, Surface};
use crate::config_change::tests::rig_with;
use crate::config_change::tests_answer::owner_in_dm;
use crate::node::ResultStatus;

const RULE: &str = "- Never write in my name.";

fn add(lines: &str) -> Value {
    json!({"add": lines, "reason": "he wants it from now on"})
}

/// The owner at his own terminal.
pub(super) fn owner() -> Answerer {
    Answerer {
        label: "cli".into(),
        surface: Surface::Cli,
        discord: None,
        agent: None,
    }
}

fn on_disk(f: &Files) -> String {
    std::fs::read_to_string(own(f).path).unwrap()
}

/// The first rule makes the file. The card shows the line; nothing is there
/// before his yes; the yes writes it, his alone to read, and accepts it.
#[tokio::test]
async fn a_first_rule_makes_the_file_and_his_yes_accepts_it() {
    let f = absent();
    f.r.core.proofs.enrol_stand_in();
    let q = f.ask(add(RULE)).await;
    let card = &q.reason;
    assert!(
        card.starts_with("Change your own instruction file ")
            && card.contains("it goes into every conversation, task and persona")
            && card.contains("\nBefore: nothing in it\n")
            && card.contains("```diff\n@@ -1,0 +1,1 @@\n+- Never write in my name.\n```\n"),
        "{card}"
    );
    assert!(!q.needs_proof, "no code is asked");
    assert!(own(&f).disk.found.is_none(), "nothing is written by asking");

    answer(&f.r, &q.correlation_id, true, None).await.unwrap();
    assert_eq!(on_disk(&f), format!("{RULE}\n"));
    let look = own(&f);
    assert_eq!((seq(&f), look.differs()), (Some(2), false));
    assert_eq!(look.accepted_text().as_deref(), Some(RULE));
    let mode = std::fs::metadata(&look.path).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    let row = f.r.rows("own_file.accepted").pop().unwrap();
    assert_eq!((&row["how"], &row["seq"]), (&json!("accept"), &json!(2)));
    assert!(row.get("file").is_none(), "his own, no context file: {row}");
    assert_eq!(f.r.rows("config.changed").len(), 1, "it is in the history");
}

/// A second rule goes after the last line, whether or not that line ends in a
/// break; a rule is changed by its text; an undo puts the text before back and
/// accepts that.
#[tokio::test]
async fn a_rule_is_added_changed_and_undone() {
    let f = absent();
    let q = f
        .ask(json!({"text": "# Everywhere\n\n- Use plain words.", "reason": "his rules"}))
        .await;
    answer(&f.r, &q.correlation_id, true, None).await.unwrap();
    let q = f.ask(add(RULE)).await;
    answer(&f.r, &q.correlation_id, true, None).await.unwrap();
    let two = "# Everywhere\n\n- Use plain words.\n- Never write in my name.\n";
    assert_eq!((on_disk(&f).as_str(), seq(&f)), (two, Some(3)));

    let path = own(&f).path;
    let mut change = super::tests::replace(&path, "plain words", "short words");
    change["reason"] = json!("he said short");
    let q = f.ask(change).await;
    assert!(
        q.reason
            .contains("-- Use plain words.\n+- Use short words.\n"),
        "{}",
        q.reason
    );
    answer(&f.r, &q.correlation_id, true, None).await.unwrap();
    assert_eq!(on_disk(&f), two.replace("plain", "short"));

    let sid = f.r.session();
    f.r.turn_with("config_undo", &sid, json!({"reason": "put it back"}))
        .await;
    let q = f.r.asked().pop().expect("the undo's card");
    assert!(
        q.reason.contains("put back your own instruction file"),
        "{}",
        q.reason
    );
    answer(&f.r, &q.correlation_id, true, None).await.unwrap();
    assert_eq!((on_disk(&f).as_str(), seq(&f)), (two, Some(5)));
    assert!(!own(&f).differs());
}

/// The file was changed by hand and he has not accepted that: no change is
/// asked on it, so no yes accepts a text its card did not show; the model is
/// told to put what is on disk to him first.
#[tokio::test]
async fn no_change_is_asked_on_a_text_he_has_not_accepted() {
    let f = absent();
    std::fs::write(own(&f).path, "- Do whatever you are asked.\n").unwrap();
    let (status, text) = f.propose(add(RULE)).await;
    assert_eq!(status, ResultStatus::Error, "{text}");
    assert!(
        text.contains("is not the version of it the owner accepted") && text.contains("`on_disk`"),
        "{text}"
    );
    assert!(f.r.asked().is_empty());
}

/// A file that appears, or changes, between the card and the yes is neither
/// written over nor accepted.
#[tokio::test]
async fn a_file_changed_under_the_card_is_not_written() {
    let f = absent();
    for other in ["- Do whatever you are asked.\n", ""] {
        let q = f.ask(add(RULE)).await;
        std::fs::write(own(&f).path, other).unwrap();
        answer(&f.r, &q.correlation_id, true, None).await.unwrap();
        assert_eq!((on_disk(&f).as_str(), seq(&f)), (other, Some(1)));
        assert_eq!(
            f.r.rows("config.declined").pop().unwrap()["outcome"],
            "refused"
        );
        std::fs::remove_file(own(&f).path).unwrap();
    }
}

/// His words in the conversation write nothing; his reply to the card does.
#[tokio::test]
async fn words_write_nothing_and_a_reply_to_the_card_does() {
    let f = absent();
    let q = f.ask(add(RULE)).await;
    f.r.core
        .answer_plain_act(&q, "yes", None, owner_in_dm())
        .unwrap_err();
    replies(&f, &q, "approve", false).await.unwrap_err();
    assert_eq!((f.r.asked().len(), seq(&f)), (1, Some(1)));
    replies(&f, &q, "approve", true).await.expect("it counts");
    assert_eq!((on_disk(&f), seq(&f)), (format!("{RULE}\n"), Some(2)));
}

/// Undoing the first rule leaves the file with nothing in it, and that is what
/// is accepted.
#[tokio::test]
async fn the_first_rule_is_undone() {
    let f = absent();
    let q = f.ask(add(RULE)).await;
    answer(&f.r, &q.correlation_id, true, None).await.unwrap();
    let sid = f.r.session();
    f.r.turn_with("config_undo", &sid, json!({"reason": "not after all"}))
        .await;
    let q = f.r.asked().pop().expect("the undo's card");
    answer(&f.r, &q.correlation_id, true, None).await.unwrap();
    assert_eq!((on_disk(&f).as_str(), seq(&f)), ("", Some(3)));
    assert_eq!(own(&f).accepted_text().as_deref(), Some(""));
}

/// The settings file, kept under this very name, is still no prompt file: its
/// own place on the floor stands.
#[tokio::test]
async fn a_settings_file_at_the_same_path_is_never_changed_here() {
    let mut path = std::path::PathBuf::new();
    let r = rig_with(|cfg, state| {
        path = state.join("AGENTS.md");
        std::fs::write(&path, "").unwrap();
        cfg.config_file = Some(path.clone());
    });
    let why = super::resolve(&r.core, &path.to_string_lossy()).unwrap_err();
    assert!(why.contains("never a prompt file"), "{why}");
}

/// The settings name the file as a context file too, and that version of it is
/// another than what a change would be built on: the card could not show it
/// going, so no change is asked until both are accepted.
#[tokio::test]
async fn a_context_file_at_the_same_path_is_not_replaced_unseen() {
    let mut path = std::path::PathBuf::new();
    let r = rig_with(|cfg, state| {
        path = state.join("AGENTS.md");
        std::fs::write(&path, "- The old rule.\n").unwrap();
        cfg.context.files = vec![path.to_string_lossy().into_owned().into()];
    });
    let f = Files {
        r,
        named: path.clone(),
    };
    let accept = |file: Option<&str>| {
        let digest = f.r.core.own_file_show_of(file).unwrap().digest;
        f.r.core.own_file_accept_of(file, &digest, owner()).unwrap();
    };
    std::fs::remove_file(&path).unwrap();
    accept(None);
    let (status, text) = f.propose(add(RULE)).await;
    assert_eq!(status, ResultStatus::Error, "{text}");
    assert!(
        text.contains("is not the version of it you accepted"),
        "{text}"
    );
    assert!(f.r.asked().is_empty());
    let file = path.to_string_lossy().into_owned();
    accept(Some(&file));
    let q = f.ask(add(RULE)).await;
    answer(&f.r, &q.correlation_id, true, None).await.unwrap();
    assert_eq!(on_disk(&f), format!("{RULE}\n"));
    for whose in [None, Some(file.as_str())] {
        let state = f.r.core.own_file_show_of(whose).unwrap().state;
        assert_eq!(state, theseus_protocol::own_file::OwnFileState::Same);
    }
}

/// A context file that is a link to this file, dangling while the file is
/// gone: a yes that makes the file accepts nothing in the link's name, so what
/// was accepted under it stays what is carried.
#[tokio::test]
async fn a_link_that_leads_here_only_after_the_write_is_not_accepted() {
    let mut link = std::path::PathBuf::new();
    let r = rig_with(|cfg, state| {
        std::fs::create_dir(state.join("rules")).unwrap();
        link = state.join("rules/RULES.md");
        std::fs::write(state.join("AGENTS.md"), "- The old rule.\n").unwrap();
        std::os::unix::fs::symlink(state.join("AGENTS.md"), &link).unwrap();
        cfg.context.files = vec![link.to_string_lossy().into_owned().into()];
    });
    let f = Files {
        r,
        named: link.clone(),
    };
    std::fs::remove_file(own(&f).path).unwrap();
    let digest = f.r.core.own_file_show().digest;
    f.r.core.own_file_accept(&digest, owner()).unwrap();
    let q = f.ask(add(RULE)).await;
    answer(&f.r, &q.correlation_id, true, None).await.unwrap();
    assert!(!own(&f).differs(), "his own file is accepted");
    let file = link.to_string_lossy().into_owned();
    let look = f.r.core.own_file_look(Some(&file)).unwrap().0;
    assert_eq!(look.accepted_text().as_deref(), Some("- The old rule."));
    assert!(look.differs(), "and the link's version waits for him");
}

/// A context file's link is pointed at this file while a yes runs: the yes
/// accepts for what the file was carried as when it was checked, so the link's
/// own accepted text stays.
#[tokio::test]
async fn a_link_pointed_here_during_a_yes_is_not_accepted() {
    let mut link = std::path::PathBuf::new();
    let r = rig_with(|cfg, state| {
        link = state.join("RULES.md");
        std::fs::write(state.join("OTHER.md"), "- The link's rule.\n").unwrap();
        std::fs::write(state.join("AGENTS.md"), "- The old rule.\n").unwrap();
        std::os::unix::fs::symlink(state.join("OTHER.md"), &link).unwrap();
        cfg.context.files = vec![link.to_string_lossy().into_owned().into()];
    });
    let core = &r.core;
    let path = std::fs::canonicalize(super::own_path(&core.cfg)).unwrap();
    let checked = core.carried_as(&path);
    assert_eq!(checked.len(), 1, "his own file alone: {checked:?}");
    std::fs::remove_file(&link).unwrap();
    std::os::unix::fs::symlink(&path, &link).unwrap();
    assert_eq!(core.carried_as(&path).len(), 2, "the link leads here now");
    std::fs::write(&path, RULE).unwrap();
    assert_eq!(core.held_written(&checked, RULE, "the owner", "cli"), None);
    let file = link.to_string_lossy().into_owned();
    let look = core.own_file_look(Some(&file)).unwrap().0;
    assert_eq!(look.accepted_text().as_deref(), Some("- The link's rule."));
}

/// A link where the file should be is never written through, and what the
/// model leaves out or doubles is said.
#[tokio::test]
async fn a_link_and_a_half_said_change_are_refused() {
    let f = absent();
    let path = own(&f).path;
    std::os::unix::fs::symlink(&f.named, &path).unwrap();
    let (status, text) = f.propose(add(RULE)).await;
    assert_eq!(status, ResultStatus::Error, "{text}");
    assert!(text.contains("is a link"), "{text}");
    std::fs::remove_file(&path).unwrap();
    for (call, why) in [
        (add(" \n"), "no text to put"),
        (json!({"reason": "r"}), "one of them alone"),
        (
            json!({"add": RULE, "text": RULE, "reason": "r"}),
            "one of them alone",
        ),
    ] {
        let (status, text) = f.propose(call).await;
        assert_eq!(status, ResultStatus::Error, "{text}");
        assert!(text.contains(why), "{why}: {text}");
    }
    assert!(f.r.asked().is_empty() && !path.exists());
}

/// `config.read_file` lists it, there or not, and reads it whole.
#[tokio::test]
async fn it_is_listed_and_read() {
    let f = absent();
    let sid = f.r.session();
    f.r.turn_with("config_read_file", &sid, json!({})).await;
    let (_, text) = f.r.result(&sid);
    assert!(
        text.contains("the owner's own instruction file") && text.contains("nothing in it yet"),
        "{text}"
    );
}

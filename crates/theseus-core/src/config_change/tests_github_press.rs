//! The GitHub acts' repositories are the owner's own press (issue 94; `config_change::press`),
//! through the whole core: a change Theseus proposes to `[github.acts] repos` is asked as his press
//! of Approve with no code; a press in a DM or at his terminal writes exactly what the card shows;
//! words, an agent's answer and a channel refuse it, and the card keeps waiting; a file that moved
//! under the card is never overwritten; and the owner's own edit of his file is untouched.

use serde_json::json;

use super::tests::{change, rig, FILE};
use super::tests_answer::owner_in_dm;
use super::tests_button::{agent, owner_in_channel};

fn repos(list: &[&str]) -> serde_json::Value {
    json!(list)
}

#[tokio::test]
async fn a_proposed_repository_is_the_owners_press_with_no_code() {
    let r = rig();
    let sid = r.session();
    r.turn(&sid, change("github.acts.repos", repos(&["example/repo"])))
        .await;
    let q = r.asked().remove(0);
    assert_eq!(q.input["press"], json!(true), "marked: {}", q.input);
    assert!(!q.needs_proof, "no authenticator code is asked (issue 94)");
    assert!(
        q.reason
            .contains("These take your own press of Approve, in person")
            && q.reason.contains("github.acts.repos")
            && q.reason
                .contains("repositories added: example/repo; removed: none."),
        "the card names the setting and the repository: {}",
        q.reason
    );
    assert!(!q.reason.contains("second proof"), "{}", q.reason);
    // The owner's DM and his terminal press it; each writes exactly the change shown.
    r.core
        .confirm_action(&q.correlation_id, true, None, owner_in_dm())
        .unwrap();
    let now = r.file_text();
    assert!(
        now.contains("[github.acts]") && now.contains("repos = [\"example/repo\"]"),
        "{now}"
    );
}

#[tokio::test]
async fn the_owners_terminal_presses_it_too() {
    let r = rig();
    let sid = r.session();
    r.turn(&sid, change("github.acts.repos", repos(&["example/repo"])))
        .await;
    let q = r.asked().remove(0);
    r.core
        .confirm_action(&q.correlation_id, true, None, "cli")
        .unwrap();
    assert!(r.file_text().contains("example/repo"), "{}", r.file_text());
}

/// A yes in words, an agent's answer and a press in a channel are each refused, nothing is written
/// and the card keeps waiting.
#[tokio::test]
async fn words_an_agent_and_a_channel_do_not_press_it() {
    let r = rig();
    let sid = r.session();
    r.turn(&sid, change("github.acts.repos", repos(&["example/repo"])))
        .await;
    let q = r.asked().remove(0);
    for who in [agent(), owner_in_channel()] {
        let e = r
            .core
            .confirm_action(&q.correlation_id, true, None, who.clone())
            .unwrap_err();
        assert!(!e.to_string().is_empty(), "{who:?}");
        assert_eq!(r.file_text(), FILE, "nothing written for {who:?}");
    }
    let words = r.core.answer_plain_act(&q, "yes", None, owner_in_dm());
    assert!(words.is_err(), "a yes in words never presses it");
    assert_eq!(r.file_text(), FILE);
    assert_eq!(r.asked().len(), 1, "it still waits");
    assert!(r.rows("approval.refused").len() >= 2);
    assert!(r.rows("config.changed").is_empty());
}

/// One press writes exactly the change the card shows, and only while the file is the one the card
/// was made on: a file edited since is not overwritten.
#[tokio::test]
async fn a_stale_file_is_not_overwritten_by_a_press() {
    let r = rig();
    let sid = r.session();
    r.turn(&sid, change("github.acts.repos", repos(&["example/repo"])))
        .await;
    let q = r.asked().remove(0);
    let edited = FILE.replace("narrative = false", "narrative = true");
    std::fs::write(&r.file, &edited).unwrap();
    let done = r
        .core
        .confirm_action(&q.correlation_id, true, None, owner_in_dm())
        .unwrap();
    assert!(!done.approved);
    assert_eq!(
        r.file_text(),
        edited,
        "the owner's edit stands, nothing added"
    );
    assert!(r.rows("config.changed").is_empty());
}

/// The card says what is added and what is removed, from the list as the file holds it.
#[tokio::test]
async fn a_second_proposal_names_what_it_adds_and_removes() {
    let r = rig();
    let own = format!("{FILE}\n[github.acts]\nrepos = [\"example/old\", \"example/keep\"]\n");
    std::fs::write(&r.file, &own).unwrap();
    let sid = r.session();
    r.turn(
        &sid,
        change("github.acts.repos", repos(&["example/keep", "example/new"])),
    )
    .await;
    let q = r.asked().remove(0);
    assert!(
        q.reason
            .contains("added: example/new; removed: example/old."),
        "{}",
        q.reason
    );
    r.core
        .confirm_action(&q.correlation_id, true, None, "cli")
        .unwrap();
    let now = r.file_text();
    assert!(
        now.contains("example/new") && now.contains("example/keep") && !now.contains("example/old"),
        "{now}"
    );
}

/// The `endpoint` is an address: it keeps the code beside the press.
#[tokio::test]
async fn the_endpoint_keeps_the_code_beside_the_press() {
    let r = rig();
    let sid = r.session();
    r.turn(
        &sid,
        change("github.acts.endpoint", json!("http://127.0.0.1:7498")),
    )
    .await;
    let q = r.asked().remove(0);
    assert_eq!(q.input["press"], json!(true), "{}", q.input);
    assert!(q.needs_proof, "an address keeps the code");
}

/// The owner's own edit of his file is untouched: the list he wrote loads with no card, and a later
/// ordinary change is an ordinary card that keeps his list as he wrote it.
#[tokio::test]
async fn the_owners_own_edit_of_the_list_is_untouched() {
    let r = rig();
    let own = format!("{FILE}\n[github.acts]\nrepos = [\"example/repo\"]\n");
    std::fs::write(&r.file, &own).unwrap();
    crate::Config::parse(&own).expect("his own edit loads, with no card and no press");
    let sid = r.session();
    r.turn(&sid, change("import.notes.enabled", json!(false)))
        .await;
    let q = r.asked().remove(0);
    assert!(q.input.get("press").is_none(), "{}", q.input);
    r.core
        .confirm_action(&q.correlation_id, true, None, "cli")
        .unwrap();
    let now = r.file_text();
    assert!(
        now.contains("enabled = false") && now.contains("repos = [\"example/repo\"]"),
        "{now}"
    );
}

/// A card made by any other road, without the mark, is never written (the write's own wall).
#[test]
fn the_write_refuses_the_repository_list_asked_without_the_mark() {
    use super::{diff, press};
    let s = diff::between("", "[github.acts]\nrepos = [\"example/repo\"]\n").unwrap();
    assert_eq!(press::at_yes(&json!({}), &s), Err(press::NOT_ASKED.into()));
    assert_eq!(press::at_yes(&json!({"press": true}), &s), Ok(()));
}

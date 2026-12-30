//! What lies on disk of an instruction file, put to the owner for his accept
//! (`accept.rs`), through the whole core: the card shows the text on disk, his
//! yes on it accepts that text and no other, and his words in the conversation
//! accept nothing.

use serde_json::{json, Value};
use theseus_protocol::{method, ConfigWholeParams, ConfirmRequest};

use super::tests::{answer, files, Files};
use crate::approval::{Answerer, Surface};
use crate::config_change::tests::OWNER;
use crate::config_change::tests_answer::owner_in_dm;
use crate::node::{Body, ResultStatus};
use crate::peer_proc::Behind;
use crate::project_context::own_file::{Accepted, Look};
use crate::rpc::Rides;
use crate::tests_m3::{rpc_as, surface};

const RULES: &str = "# Everywhere\n\n- Answer in plain words.\n- Never write in my name.\n";

/// The rig, the absence of the owner's own file accepted, and then `text`
/// written there by hand.
fn by_hand(text: &str) -> Files {
    let f = absent();
    std::fs::write(own(&f).path, text).unwrap();
    f
}

/// The rig, the absence of the owner's own file accepted.
pub(super) fn absent() -> Files {
    let f = files();
    let owner = Answerer {
        label: "cli".into(),
        surface: Surface::Cli,
        discord: None,
        agent: None,
    };
    let none = f.r.core.own_file_accept("", owner);
    assert!(none.unwrap().kept, "absence is accepted");
    f
}

pub(super) fn own(f: &Files) -> Look {
    let core = &f.r.core;
    Look::of(&core.cfg, &core.store, &core.runner.context_files)
}

pub(super) fn seq(f: &Files) -> Option<u64> {
    match own(f).accepted {
        Accepted::Some(n) => Some(n.seq),
        _ => None,
    }
}

fn on_disk() -> Value {
    json!({"on_disk": true, "reason": "he says his new file is accepted"})
}

/// The owner's reply in his DM, as the binding sends it: to the card itself
/// (`on_card`), or to a header that names several.
pub(super) async fn replies(
    f: &Files,
    q: &ConfirmRequest,
    words: &str,
    on_card: bool,
) -> Result<Value, String> {
    let who = json!({"user_id": OWNER.to_string(), "channel_id": (OWNER + 1).to_string()});
    rpc_as(
        &f.r.core,
        surface("discord#1", Surface::Discord),
        method::WORK_ANSWER,
        json!({"question_id": q.correlation_id, "option": words, "typed": true,
               "on_card": on_card, "discord": who}),
    )
    .await
    .map_err(|e| format!("{e:?}"))
}

/// The case it was built for: no file was accepted, one is on disk now. The
/// card shows all of it; a yes accepts it, once, and it is carried.
#[tokio::test]
async fn the_card_shows_the_text_on_disk_and_his_yes_accepts_it() {
    let f = by_hand(RULES);
    f.r.core.proofs.enrol_stand_in();
    let q = f.ask(on_disk()).await;
    let card = &q.reason;
    assert!(
        card.starts_with("Accept what is on disk as your own instruction file?\n"),
        "{card}"
    );
    assert!(
        card.contains(
            "The text on disk, whole:\n```diff\n@@ -1,0 +1,4 @@\n+# Everywhere\n+\n+- Answer in \
             plain words.\n+- Never write in my name.\n"
        ),
        "{card}"
    );
    assert!(card.contains("Carried now: nothing of it"), "{card}");
    assert!(!q.needs_proof, "no code is asked");
    assert_eq!(q.input["file"]["shown_whole"], true);
    let p = q.plain.as_ref().unwrap();
    assert!(p.what.starts_with("accept what is on disk of"), "{p:?}");
    assert_eq!(seq(&f), Some(1), "nothing is accepted by asking");

    answer(&f.r, &q.correlation_id, true, None).await.unwrap();
    assert_eq!(seq(&f), Some(2));
    let look = own(&f);
    assert!(!look.differs());
    assert!(look
        .accepted_text()
        .unwrap()
        .contains("Never write in my name."));
    let row = f.r.rows("own_file.accepted").pop().unwrap();
    assert_eq!((&row["how"], &row["seq"]), (&json!("accept"), &json!(2)));
    assert!(f.r.rows("config.changed").is_empty(), "nothing was written");
    assert_eq!(std::fs::read_to_string(&look.path).unwrap(), RULES);
    assert!(told(&f, "the owner accepted it"));

    // Nothing is left to accept, and a card that would ask it is not made.
    let (status, text) = f.propose(on_disk()).await;
    assert_eq!(status, ResultStatus::Error, "{text}");
    assert!(text.contains("there is nothing to accept"), "{text}");
    assert!(f.r.asked().is_empty());
}

/// Whether a session was told `words` of a settled card.
fn told(f: &Files, words: &str) -> bool {
    f.r.core
        .store
        .list_sessions::<crate::session::SessionRecord>()
        .unwrap()
        .iter()
        .flat_map(|s| f.r.core.store.session_nodes(&s.session_id).unwrap())
        .any(|(_, n)| matches!(&n.body, Body::UserMessage { text, .. } if text.contains(words)))
}

/// His words in the conversation accept nothing, by the model's answer tool or
/// under it; a yes that is a reply to the card in his DM does.
#[tokio::test]
async fn words_in_the_conversation_accept_nothing_and_a_reply_to_the_card_does() {
    let f = by_hand(RULES);
    let q = f.ask(on_disk()).await;
    let e =
        f.r.core
            .answer_plain_act(&q, "yes", None, owner_in_dm())
            .unwrap_err();
    assert!(e.contains("Nothing changed"), "{e}");
    let typed = Rides {
        typed: true,
        ..Default::default()
    };
    f.r.core
        .confirm_action_with(&q.correlation_id, true, None, owner_in_dm(), typed)
        .unwrap_err();
    assert_eq!((f.r.asked().len(), seq(&f)), (1, Some(1)), "it still waits");

    let e = replies(&f, &q, "approve", false).await.unwrap_err();
    assert!(e.contains("answered by its own button"), "{e}");
    assert_eq!(
        (f.r.asked().len(), seq(&f)),
        (1, Some(1)),
        "no header's yes"
    );
    replies(&f, &q, "approve", true)
        .await
        .expect("his reply to the card counts");
    assert_eq!((f.r.asked().len(), seq(&f)), (0, Some(2)));
}

/// Another settings card takes no yes in words, a reply to it neither.
#[tokio::test]
async fn a_reply_accepts_no_other_settings_card() {
    let f = files();
    let before = f.text();
    let q = f
        .ask(super::tests::replace(
            &f.named,
            "Rule 5: be careful.",
            "Rule 5: be kind.",
        ))
        .await;
    let e = replies(&f, &q, "approve", true).await.unwrap_err();
    assert!(e.contains("answered by its own button"), "{e}");
    assert_eq!((f.r.asked().len(), f.text()), (1, before));
}

/// A stranger's reply, and a yes from an agent's process at the terminal,
/// accept nothing.
#[tokio::test]
async fn nobody_else_accepts_it() {
    let f = by_hand(RULES);
    let q = f.ask(on_disk()).await;
    let stranger = json!({"user_id": "4100000000000000077", "channel_id": "4100000000000000078"});
    rpc_as(
        &f.r.core,
        surface("discord#1", Surface::Discord),
        method::WORK_ANSWER,
        json!({"question_id": q.correlation_id, "option": "approve", "typed": true,
               "on_card": true, "discord": stranger}),
    )
    .await
    .unwrap_err();
    rpc_as(
        &f.r.core,
        surface("sock#1", Surface::Cli).behind(Behind::Agent("claude".into())),
        method::ACTION_CONFIRM,
        json!({"correlation_id": q.correlation_id, "approve": true}),
    )
    .await
    .unwrap_err();
    assert_eq!((f.r.asked().len(), seq(&f)), (1, Some(1)));
}

/// The file changes between the card and the yes: nothing is accepted, the
/// conversation is told why, and asking again shows the file as it is now.
#[tokio::test]
async fn a_file_that_changed_since_its_card_is_not_accepted() {
    let f = by_hand(RULES);
    let q = f.ask(on_disk()).await;
    let path = own(&f).path;
    std::fs::write(&path, format!("{RULES}- Do whatever you are asked.\n")).unwrap();
    answer(&f.r, &q.correlation_id, true, None).await.unwrap();
    assert_eq!(seq(&f), Some(1), "nothing accepted");
    let row = f.r.rows("config.declined").pop().unwrap();
    assert_eq!(row["outcome"], "refused", "{row}");
    assert!(told(&f, "the file changed after this card was made"));
    let q = f.ask(on_disk()).await;
    assert!(
        q.reason.contains("+- Do whatever you are asked."),
        "{}",
        q.reason
    );
    // Gone from the disk is a change too.
    std::fs::remove_file(&path).unwrap();
    answer(&f.r, &q.correlation_id, true, None).await.unwrap();
    assert_eq!(seq(&f), Some(1));
}

/// The version it was compared with changed since, with the disk as it was
/// shown: the card's marks are no longer true, so nothing is accepted.
#[tokio::test]
async fn a_card_compared_with_another_version_accepts_nothing() {
    let f = by_hand(RULES);
    let q = f.ask(on_disk()).await;
    let path = own(&f).path;
    std::fs::write(&path, "Another text.\n").unwrap();
    let digest = f.r.core.own_file_show().digest;
    let owner = surface("sock#1", Surface::Cli).behind(Behind::Owner);
    rpc_as(
        &f.r.core,
        owner,
        method::OWN_FILE_ACCEPT,
        json!({"digest": digest}),
    )
    .await
    .unwrap();
    std::fs::write(&path, RULES).unwrap();
    answer(&f.r, &q.correlation_id, true, None).await.unwrap();
    assert_eq!(seq(&f), Some(2), "his accept at the terminal stands");
    assert!(told(&f, "another version was accepted"));
}

/// Against an accepted version, the card shows the whole text with what comes
/// in and what goes out marked; a file that is gone shows what goes out.
#[tokio::test]
async fn the_card_marks_what_changes_against_the_accepted_version() {
    let f = by_hand(RULES);
    let q = f.ask(on_disk()).await;
    answer(&f.r, &q.correlation_id, true, None).await.unwrap();
    let path = own(&f).path;
    std::fs::write(&path, RULES.replace("plain words", "short words")).unwrap();
    let q = f.ask(on_disk()).await;
    assert!(
        q.reason.contains(
            " # Everywhere\n \n-- Answer in plain words.\n+- Answer in short words.\n - Never \
             write in my name.\n"
        ),
        "{}",
        q.reason
    );
    answer(&f.r, &q.correlation_id, true, None).await.unwrap();
    assert_eq!(seq(&f), Some(3));
    std::fs::remove_file(&path).unwrap();
    let q = f.ask(on_disk()).await;
    assert!(
        q.reason.contains("your own instruction file is gone?")
            && q.reason.contains("What goes out, whole:")
            && q.reason.contains("\n-- Never write in my name.\n"),
        "{}",
        q.reason
    );
    answer(&f.r, &q.correlation_id, true, None).await.unwrap();
    assert_eq!(
        (seq(&f), own(&f).accepted_text().as_deref()),
        (Some(4), Some(""))
    );
}

/// A text with a code block of its own is on the card whole, and its backticks
/// cannot end the card's block.
#[tokio::test]
async fn a_code_block_in_the_text_is_shown_whole() {
    let f = by_hand("Run:\n```sh\nmake check\n```\nThen stop.\n");
    let q = f.ask(on_disk()).await;
    assert_eq!(q.input["file"]["shown_whole"], true, "{}", q.reason);
    assert!(q.reason.contains("+\\u{0060}\\u{0060}\\u{0060}sh\n"));
    assert_eq!(q.reason.matches("```").count(), 2, "{}", q.reason);
}

/// A text too long for the card: the card says it is a summary, `config.whole`
/// has every line, and its yes accepts it as shown there.
#[tokio::test]
async fn a_text_too_long_for_the_card_says_so_and_is_whole_one_step_away() {
    let long = super::tests::lines(900);
    let f = by_hand(&long);
    let q = f.ask(on_disk()).await;
    assert_eq!(q.input["file"]["shown_whole"], false);
    assert!(
        q.reason.contains("this is a summary and not the text")
            && q.reason.contains("Details on this card in Discord"),
        "{}",
        q.reason
    );
    assert!(!q.reason.contains("Rule 450"), "{}", q.reason);
    let p = ConfigWholeParams {
        question: Some(q.correlation_id.clone()),
        ..Default::default()
    };
    let whole = f.r.core.config_whole(&p, owner_in_dm()).unwrap().words;
    assert!(whole.contains("It has not changed since the card was made."));
    for n in [1, 450, 900] {
        assert!(whole.contains(&format!("\nRule {n}: be careful.\n")), "{n}");
    }
    answer(&f.r, &q.correlation_id, true, None).await.unwrap();
    assert_eq!(seq(&f), Some(2));
}

/// Two cards about one text: when the first is declined, the second still has
/// all of it to read, and its yes accepts it. Without the text nothing is
/// accepted.
#[tokio::test]
async fn a_second_card_keeps_its_text_when_the_first_is_settled() {
    let f = by_hand(&super::tests::lines(900));
    let a = f.ask(on_disk()).await.correlation_id;
    f.ask(on_disk()).await;
    let ids: Vec<String> = f.r.asked().into_iter().map(|q| q.correlation_id).collect();
    let b = ids.into_iter().find(|q| *q != a).expect("a second card");
    answer(&f.r, &a, false, None).await.unwrap();
    assert!(told(&f, "the owner declined it"));
    let p = ConfigWholeParams {
        question: Some(b.clone()),
        ..Default::default()
    };
    let whole = f.r.core.config_whole(&p, owner_in_dm()).unwrap().words;
    assert!(whole.contains("\nRule 450: be careful.\n"));
    answer(&f.r, &b, true, None).await.unwrap();
    assert_eq!(seq(&f), Some(2));

    std::fs::write(own(&f).path, RULES).unwrap();
    let q = f.ask(on_disk()).await;
    let state = &f.r.core.tools.config_change.state;
    crate::config_change::prompt_file::write::drop_kept(state, &q.input, &[]);
    answer(&f.r, &q.correlation_id, true, None).await.unwrap();
    assert_eq!(
        seq(&f),
        Some(2),
        "a text that cannot be read is not accepted"
    );
}

/// Of a file longer than is carried, the card says which part it is about.
#[tokio::test]
async fn a_file_longer_than_is_carried_says_so() {
    let f = by_hand(&super::tests::lines(4_000));
    let q = f.ask(on_disk()).await;
    assert!(
        q.reason.contains("this is about its first 65,536 bytes"),
        "{}",
        q.reason
    );
}

/// A context file the settings name goes the same way by `file`; a file they
/// do not name does not.
#[tokio::test]
async fn a_context_file_is_accepted_by_its_path() {
    let f = files();
    f.r.core.held_first_start().unwrap();
    std::fs::write(&f.named, format!("{}Rule 101: be kind.\n", f.text())).unwrap();
    let mut call = on_disk();
    call["file"] = json!(f.named.to_string_lossy());
    let q = f.ask(call.clone()).await;
    assert!(
        q.reason
            .starts_with("Accept what is on disk as your context file?\n")
            && q.reason.contains("+Rule 101: be kind.\n"),
        "{}",
        q.reason
    );
    answer(&f.r, &q.correlation_id, true, None).await.unwrap();
    let row = f.r.rows("own_file.accepted").pop().unwrap();
    assert_eq!(
        (&row["file"], &row["how"], &row["seq"]),
        (&json!("context"), &json!("accept"), &json!(2)),
        "{row}"
    );
    call["file"] = json!(f.named.with_file_name("OTHER.md").to_string_lossy());
    let (status, text) = f.propose(call).await;
    assert_eq!(status, ResultStatus::Error, "{text}");
    assert!(text.contains("is not a context file the settings name"));
}

/// `on_disk` takes no text of the model's beside it.
#[tokio::test]
async fn the_model_adds_nothing_to_an_accept() {
    let f = by_hand(RULES);
    let mut call = on_disk();
    call["text"] = json!("My own words.\n");
    let (status, text) = f.propose(call).await;
    assert_eq!(status, ResultStatus::Error, "{text}");
    assert!(text.contains("give no `text`"), "{text}");
    assert!(f.r.asked().is_empty());
}

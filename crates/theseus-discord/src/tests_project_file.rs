//! `/project show`, `attach` and `detach` (issue 157) through the interaction path: in the owner's direct messages they
//! act on this conversation or another he picks, in words; in a channel, his own private one too, they say nothing of
//! his projects and change nothing, and their options complete to nothing.

use theseus_core::approval::{Answerer, Surface};
use theseus_core::provider::Scripted;
use theseus_core::session::SessionRecord;
use theseus_protocol::projects::ProjectCreateParams;
use theseus_sim::fake_discord::commands::Sender;

use crate::tests_gateway::{Rig, ANA, ANA_DM, LAB};
use crate::tests_task_threads::rig;
use crate::tests_war_room::answered;

const TITLE: &str = "Quillfeather survey";

/// The owner at the CLI on this machine, who makes the project.
fn owner() -> Answerer {
    Answerer {
        label: "the CLI".into(),
        surface: Surface::Cli,
        discord: None,
        agent: None,
    }
}

async fn with_a_project(private: bool) -> (Rig, String) {
    let r = rig(Vec::<Scripted>::new(), |_| vec![], private).await;
    let p = ProjectCreateParams {
        title: TITLE.into(),
        review: Some("none".into()),
        ..Default::default()
    };
    let id = r.core.project_create(&p, owner()).unwrap().project.id;
    (r, id)
}

fn from(channel: Option<u64>) -> Sender<'static> {
    Sender {
        user: ANA,
        name: "ana",
        channel,
    }
}

async fn typed(r: &Rig, channel: Option<u64>, sub: &str, options: &[(&str, &str)]) -> String {
    let iid = r
        .fake
        .slash_sub(&from(channel), "project", sub, options)
        .unwrap();
    answered(r, &iid).await
}

/// The session of her direct messages, begun by a message.
async fn her_dm(r: &Rig) -> String {
    r.say((ANA, "ana"), None, "good morning");
    let t0 = std::time::Instant::now();
    loop {
        let place = format!("dm:{ANA}");
        if let Some(s) = r.core.outbox.place_session(&place).ok().flatten() {
            return s;
        }
        assert!(
            t0.elapsed().as_secs() < 20,
            "her direct messages began no session"
        );
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
}

fn project_of(r: &Rig, sid: &str) -> Option<String> {
    let rec: Option<SessionRecord> = r.core.store.get_session(sid).unwrap();
    rec.unwrap().project
}

/// What an option completes to.
async fn choices(
    r: &Rig,
    channel: Option<u64>,
    sub: &str,
    option: &str,
    typed: &str,
) -> Vec<String> {
    let iid = r
        .fake
        .autocomplete_sub(&from(channel), "project", (sub, option), typed)
        .unwrap();
    let t0 = std::time::Instant::now();
    loop {
        let done =
            (r.fake.replies().into_iter()).find(|x| x.interaction.as_deref() == Some(iid.as_str()));
        if let Some(x) = done {
            return x.choices.into_iter().map(|(name, _)| name).collect();
        }
        assert!(t0.elapsed().as_secs() < 20, "no choices came");
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
}

/// KEY: this conversation by default, shown, attached and detached, each answer in the words the terminal and the web
/// show; and another one, picked.
#[tokio::test]
async fn in_her_direct_messages_the_commands_show_and_change_it() {
    let (r, id) = with_a_project(true).await;
    let sid = her_dm(&r).await;
    let said = typed(&r, None, "show", &[]).await;
    assert!(said.contains("Project: none"), "{said}");
    let said = typed(&r, None, "attach", &[("project", TITLE)]).await;
    assert!(
        said.contains("now files its work under “Quillfeather survey”."),
        "{said}"
    );
    assert!(said.contains("Future work only."), "{said}");
    assert_eq!(project_of(&r, &sid).as_deref(), Some(id.as_str()));
    let said = typed(&r, None, "show", &[]).await;
    assert!(said.contains("Project: “Quillfeather survey”"), "{said}");
    let said = typed(&r, None, "detach", &[]).await;
    assert!(
        said.contains("is in no project now. It was under"),
        "{said}"
    );
    assert_eq!(project_of(&r, &sid), None);
    // Another conversation, picked by what the option completes to.
    let rec = SessionRecord::new(
        theseus_protocol::SessionKind::Conversation,
        Some("Pier notes".into()),
    );
    r.core.store.put_session(&rec.session_id, &rec).unwrap();
    let other = [
        ("project", id.as_str()),
        ("conversation", rec.session_id.as_str()),
    ];
    let said = typed(&r, None, "attach", &other).await;
    assert!(said.contains("“Pier notes” now files"), "{said}");
    assert_eq!(project_of(&r, &rec.session_id), Some(id));
    assert_eq!(project_of(&r, &sid), None, "and this one stays as it was");
    assert_eq!(
        choices(&r, None, "attach", "project", "quill").await,
        [TITLE]
    );
    let named = choices(&r, None, "detach", "conversation", "pier").await;
    assert_eq!(named.len(), 1, "{named:?}");
    assert!(named[0].starts_with("Pier notes · "), "{named:?}");
}

/// KEY: in a channel, shared or bound private, nothing of his projects is said, completed or changed.
#[tokio::test]
async fn in_a_channel_the_commands_say_and_change_nothing() {
    for private in [false, true] {
        let (r, id) = with_a_project(private).await;
        let sid = her_dm(&r).await;
        r.core
            .store
            .update_session(&sid, |s| {
                s.project = Some(id.clone());
                Ok(vec![])
            })
            .unwrap();
        let other = ("conversation", sid.as_str());
        for (sub, options) in [
            ("show", vec![other]),
            ("detach", vec![other]),
            ("attach", vec![("project", TITLE), other]),
        ] {
            let said = typed(&r, Some(LAB), sub, &options).await;
            assert!(
                said.contains("in your direct messages"),
                "{sub}, private {private}: {said}"
            );
            assert!(!said.contains(TITLE), "{sub}: {said}");
        }
        assert_eq!(project_of(&r, &sid), Some(id), "private {private}");
        for (sub, option) in [("attach", "project"), ("show", "conversation")] {
            let all = choices(&r, Some(LAB), sub, option, "").await;
            assert!(all.is_empty(), "{sub} {option}, private {private}: {all:?}");
        }
        assert!(r.posted(ANA_DM).iter().all(|m| !m.content.contains(TITLE)));
    }
}

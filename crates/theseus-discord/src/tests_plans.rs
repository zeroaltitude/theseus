//! What the owner plans, from his direct messages (issue 157, step 2), through the interaction path: each command is one
//! act, said in the core's words with its Undo; the forms, the close and the menu; in a channel, his own private one too,
//! none of it. And what Theseus changes in a turn he began there: one message for the turn, with one Undo for all of it.

use serde_json::json;
use theseus_core::approval::{Answerer, Surface};
use theseus_core::provider::Scripted;
use theseus_protocol::projects::{MilestoneSpec, ProjectCreateParams};
use theseus_protocol::tasks::{TaskRecord, TaskState};
use theseus_sim::fake_discord::commands::Sender;
use theseus_sim::fake_discord::Modal;

use crate::tests_gateway::{Rig, ANA, ANA_DM, LAB};
use crate::tests_task_threads::rig;
use crate::tests_war_room::answered;

fn from(channel: Option<u64>) -> Sender<'static> {
    Sender {
        user: ANA,
        name: "ana",
        channel,
    }
}

/// `/project task <sub> …`, and what was pressed or said of it: the interaction and its words.
async fn task(r: &Rig, channel: Option<u64>, sub: &str, o: &[(&str, &str)]) -> (String, String) {
    let i = r
        .fake
        .slash_in_group(&from(channel), "project", ("task", sub), o)
        .unwrap();
    let said = answered(r, &i).await;
    (i, said)
}

async fn project(r: &Rig, channel: Option<u64>, sub: &str, o: &[(&str, &str)]) -> (String, String) {
    let i = (r.fake.slash_sub(&from(channel), "project", sub, o)).unwrap();
    let said = answered(r, &i).await;
    (i, said)
}

fn tasks(r: &Rig) -> Vec<TaskRecord> {
    r.core.task_list(Default::default()).unwrap().records
}

fn named(r: &Rig, title: &str) -> TaskRecord {
    let all = tasks(r);
    (all.into_iter().find(|t| t.title == title)).unwrap_or_else(|| panic!("no task {title:?}"))
}

fn harbour(r: &Rig) -> String {
    let p = ProjectCreateParams {
        title: "Harbour survey".into(),
        milestones: vec![MilestoneSpec {
            title: "Charted".into(),
            due: None,
        }],
        ..Default::default()
    };
    let who = Answerer {
        label: "the CLI".into(),
        surface: Surface::Cli,
        discord: None,
        agent: None,
    };
    r.core.project_create(&p, who).unwrap().project.id
}

/// KEY: a line is a task in the Inbox; it is listed, moved, done and opened again, each in the core's words, and Undo
/// under any of them takes it back.
#[tokio::test]
async fn in_his_direct_messages_a_line_is_a_task_and_every_act_has_its_undo() {
    let r = rig(Vec::<Scripted>::new(), |_| vec![], true).await;
    let p = harbour(&r);
    let (_, said) = task(&r, None, "add", &[("title", "Buy salt")]).await;
    assert_eq!(said, "✅ “Buy salt” is added to the Inbox.");
    let id = named(&r, "Buy salt").id;
    let (_, said) = project(&r, None, "inbox", &[]).await;
    assert!(
        said.contains("**Inbox** · 1") && said.contains("Buy salt"),
        "{said}"
    );
    let (_, said) = task(&r, None, "move", &[("task", &id), ("to", &p)]).await;
    assert_eq!(said, "✅ “Buy salt” is in “Harbour survey” now.");
    let (i, said) = task(&r, None, "done", &[("task", &id)]).await;
    assert_eq!(said, "✅ “Buy salt” is done.");
    assert_eq!(named(&r, "Buy salt").state, TaskState::Done);
    let u = r.fake.press_reply(&i, "Undo", ANA, "ana").unwrap();
    assert_eq!(answered(&r, &u).await, "✅ Undone. As before: “Buy salt”.");
    assert_eq!(named(&r, "Buy salt").state, TaskState::Accepted);
    let (_, said) = task(&r, None, "done", &[("task", "nothing")]).await;
    assert!(said.contains("no task is named"), "{said}");
}

/// Several dropped from the list's menu; the form for a task's words; a close that shows what ends and where it goes.
#[tokio::test]
async fn the_menu_the_form_and_the_close() {
    let r = rig(Vec::<Scripted>::new(), |_| vec![], true).await;
    let p = harbour(&r);
    for t in ["Buy salt", "Sweep the stairs", "Oil the hinge"] {
        task(&r, None, "add", &[("title", t)]).await;
    }
    let (i, _) = project(&r, None, "inbox", &[]).await;
    let shown = |t: &TaskRecord| format!("{}:{}", t.id, t.version);
    let ids = [
        shown(&named(&r, "Buy salt")),
        shown(&named(&r, "Oil the hinge")),
    ];
    let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
    let i = r
        .fake
        .pick_in_reply(&i, "plan:drop:", &ids, ANA, "ana")
        .unwrap();
    let said = answered(&r, &i).await;
    assert!(said.starts_with("✅ 2 tasks won't be done"), "{said}");
    assert_eq!(named(&r, "Sweep the stairs").state, TaskState::Accepted);

    // The form shows the task as it is, and sends what changed of it.
    let t = named(&r, "Sweep the stairs");
    let i = r
        .fake
        .slash_in_group(&from(None), "project", ("task", "edit"), &[("task", &t.id)])
        .unwrap();
    let form = || {
        let all = r.fake.replies();
        (all.into_iter()
            .find(|x| x.interaction.as_deref() == Some(&i)))
        .and_then(|x| x.modal)
    };
    r.until("the form", || form().is_some()).await;
    let form = form().unwrap();
    assert_eq!(form["title"], "Edit the task");
    assert_eq!(
        form["components"][0]["component"]["value"],
        "Sweep the stairs"
    );
    let i = r
        .fake
        .modal(&Modal {
            channel: ANA_DM,
            user: ANA,
            name: "ana",
            custom_id: form["custom_id"].as_str().unwrap(),
            fields: &[
                ("title", "Sweep both stairs"),
                ("goal", ""),
                ("means", ""),
                ("date", ""),
            ],
        })
        .unwrap();
    assert_eq!(
        answered(&r, &i).await,
        "✅ “Sweep the stairs” is called “Sweep both stairs” now."
    );

    task(&r, None, "move", &[("task", &t.id), ("to", &p)]).await;
    let (i, said) = project(&r, None, "close", &[("project", "Harbour survey")]).await;
    for shown in [
        "Close “Harbour survey”?",
        "“Sweep both stairs”",
        "“Charted”",
    ] {
        assert!(said.contains(shown), "{said}");
    }
    assert_eq!(named(&r, "Harbour survey").state, TaskState::Accepted);
    let b = "Done, tasks to the Inbox";
    let i = r.fake.press_reply(&i, b, ANA, "ana").unwrap();
    let said = answered(&r, &i).await;
    assert!(
        said.contains("“Harbour survey” is closed as done"),
        "{said}"
    );
    assert!(
        said.contains("“Sweep both stairs” is in the Inbox now"),
        "{said}"
    );
    assert_eq!(named(&r, "Sweep both stairs").state, TaskState::Accepted);
}

/// KEY: his plans are named in his direct messages alone: in a channel, his own private one too, the commands say so and
/// change nothing, and their options complete to nothing.
#[tokio::test]
async fn in_a_channel_nothing_of_it_is_said_or_changed() {
    for private in [true, false] {
        let r = rig(Vec::<Scripted>::new(), |_| vec![], private).await;
        harbour(&r);
        task(&r, None, "add", &[("title", "Buy salt")]).await;
        let id = named(&r, "Buy salt").id;
        let before = tasks(&r);
        let (_, a) = task(&r, Some(LAB), "add", &[("title", "Overheard")]).await;
        let (_, b) = task(&r, Some(LAB), "done", &[("task", &id)]).await;
        let (_, c) = project(&r, Some(LAB), "inbox", &[]).await;
        let (_, d) = project(&r, Some(LAB), "close", &[("project", "Harbour survey")]).await;
        for said in [a, b, c, d] {
            assert!(said.contains("in your direct messages"), "{said}");
            assert!(!said.contains("Buy salt"), "{said}");
        }
        assert_eq!(tasks(&r), before);
        for (channel, some) in [(Some(LAB), false), (None, true)] {
            let i = r
                .fake
                .autocomplete_in_group(&from(channel), "project", ("task", "done", "task"), "salt")
                .unwrap();
            let done = || {
                let all = r.fake.replies();
                all.into_iter()
                    .find(|x| x.interaction.as_deref() == Some(&i))
            };
            r.until("the choices", || done().is_some()).await;
            assert_eq!(!done().unwrap().choices.is_empty(), some, "{channel:?}");
        }
    }
}

/// KEY: he says it, Theseus does it and tells him: one message for the turn, which says the second act too, one Undo for
/// both; and it is no news on Work, since he has it. A press takes both back and leaves no button.
#[tokio::test]
async fn what_theseus_changes_as_he_asks_is_one_message_with_one_undo() {
    let add = |id: &'static str, title: &str| {
        let input = json!({"title": title, "parent": "inbox"});
        Scripted::tools("", &[(id, "task_create", input)])
    };
    let script = vec![
        add("t1", "Buy salt"),
        add("t2", "Sweep the stairs"),
        Scripted::text("Both are in your Inbox."),
    ];
    let r = rig(script, |_| vec![], true).await;
    r.say((ANA, "ana"), None, "put salt and the stairs on my list");
    let note = |all: Vec<theseus_sim::fake_discord::Msg>| {
        let has = |m: &&theseus_sim::fake_discord::Msg| m.content.starts_with("✏️");
        all.iter().filter(has).cloned().collect::<Vec<_>>()
    };
    r.until("both told", || {
        note(r.posted(ANA_DM))
            .iter()
            .any(|m| m.content.contains("Sweep"))
    })
    .await;
    let said = note(r.posted(ANA_DM));
    assert_eq!(said.len(), 1, "one message for the turn: {said:?}");
    assert_eq!(
        said[0].content,
        "✏️ 2 tasks are added to the Inbox: “Buy salt”, “Sweep the stairs”."
    );
    let labels: Vec<&str> = said[0].buttons.iter().map(|b| b.label.as_str()).collect();
    assert_eq!(labels, ["Undo"]);
    r.until("the receipt", || {
        r.core
            .project_changes(&Default::default())
            .unwrap()
            .changes
            .is_empty()
    })
    .await;
    assert!(r.posted(LAB).iter().all(|m| !m.content.contains("salt")));
    // Had it waited while he took it back elsewhere, it would not be sent.
    let all = theseus_protocol::plan::ChangesParams {
        all: true,
        ..Default::default()
    };
    let told = r.core.project_changes(&all).unwrap().changes.remove(0);
    let body = json!({"undo": told.id, "back": told.undo()});
    let stands = |post: &str| theseus_core::project::asked::stands(&r.core, post, &body);
    let post = told.post.clone().unwrap();
    assert!(stands(&post) && !stands("act_an_earlier_one"));
    r.press(&said[0].id, "Undo", (ANA, "ana"));
    // The message itself is written over, with no button left.
    r.until("it is taken back", || {
        r.fake.replies().iter().any(|x| {
            let said = x.content.as_deref().unwrap_or("");
            x.response_type == Some(7)
                && said.starts_with("✅ Undone.")
                && x.components.as_array().is_some_and(Vec::is_empty)
        })
    })
    .await;
    for t in ["Buy salt", "Sweep the stairs"] {
        assert_eq!(named(&r, t).state, TaskState::Abandoned);
    }
    assert!(!stands(&post));
}

/// "Have Theseus do it": the words and the budget come first and nothing starts; the button starts it, once; and his other
/// answers are one command each. In a channel, none of it.
#[tokio::test]
async fn have_theseus_do_it_shows_the_budget_first() {
    let r = rig(Vec::<Scripted>::new(), |_| vec![], true).await;
    task(&r, None, "add", &[("title", "Light the buoys")]).await;
    let t = named(&r, "Light the buoys");
    let (_, said) = project(&r, None, "inbox", &[]).await;
    assert!(said.contains("Yours to do, or Theseus's?"), "{said}");
    let (i, said) = task(&r, None, "do", &[("task", &t.id), ("budget", "2.50")]).await;
    assert!(
        said.contains("a budget of $2.50") && said.contains("Carry this task"),
        "{said}"
    );
    assert_eq!(
        named(&r, "Light the buoys").owner,
        "agent",
        "nothing starts by asking"
    );
    let i = r.fake.press_reply(&i, "Start, $2.50", ANA, "ana").unwrap();
    let said = answered(&r, &i).await;
    assert!(said.contains("Theseus's to do now"), "{said}");
    let runs = |r: &Rig| {
        let of = |x: &&TaskRecord| x.session.is_some() && x.parent.as_deref() == Some(&t.id);
        tasks(r).iter().filter(of).count()
    };
    assert_eq!(runs(&r), 1);
    let (_, said) = task(&r, Some(LAB), "mine", &[("task", &t.id)]).await;
    assert!(said.contains("in your direct messages"), "{said}");
    task(
        &r,
        None,
        "add",
        &[("title", "Buy milk"), ("whose", "owner")],
    )
    .await;
    let milk = named(&r, "Buy milk");
    assert_eq!(milk.owner, "owner");
    for (sub, state) in [
        ("pause", TaskState::Suspended),
        ("resume", TaskState::Accepted),
    ] {
        task(&r, None, sub, &[("task", &milk.id)]).await;
        assert_eq!(named(&r, "Buy milk").state, state, "{sub}");
    }
}

//! Which project a conversation files its work under (issue 157), through the whole core: who may change it, over
//! what, onto what, and that it stays where he put it, with the old project's title in no request after a detach.

use serde_json::json;
use theseus_protocol::projects::{
    ProjectAttachParams, ProjectAttachResult, ProjectAttachmentsParams, ProjectCloseParams,
    ProjectCreateParams, FUTURE_ONLY,
};
use theseus_protocol::DiscordOrigin;

use super::super::server::RpcFailure;
use crate::approval::{Answerer, Surface};
use crate::provider::ProviderRequest;
use crate::session::SessionRecord;
use crate::tests_task_graph::{results, rig, rig_on, rows, session, turn, Rig};

const OLD: &str = "Quillfeather migration";
const NEW: &str = "Harbour survey";

fn project(r: &Rig, title: &str) -> String {
    let p = ProjectCreateParams {
        title: title.into(),
        objective: Some(format!("The goal of {title}")),
        review: Some("none".into()),
        ..Default::default()
    };
    r.core.project_create(&p, "the CLI").unwrap().project.id
}

fn of(r: &Rig, sid: &str) -> Option<String> {
    let rec: SessionRecord = r.core.store.get_session(sid).unwrap().unwrap();
    rec.project
}

fn change(
    r: &Rig,
    sid: &str,
    (was, to): (&str, &str),
    who: impl Into<Answerer>,
) -> Result<ProjectAttachResult, RpcFailure> {
    let p = ProjectAttachParams {
        session: sid.into(),
        project: Some(to.into()),
        was: Some(was.into()),
        ..Default::default()
    };
    r.core.project_attach(&p, who)
}

fn who(surface: Surface, agent: Option<&str>, discord: Option<(&str, Option<&str>)>) -> Answerer {
    Answerer {
        label: "someone".into(),
        surface,
        agent: agent.map(str::to_string),
        discord: discord.map(|(user, guild)| DiscordOrigin {
            user_id: user.into(),
            channel_id: "77".into(),
            guild_id: guild.map(str::to_string),
        }),
    }
}

/// Whether anything of `q` holds `words`: its system blocks, its messages, its tools.
fn holds(q: &ProviderRequest, words: &str) -> bool {
    format!("{q:?}").contains(words)
}

fn last(r: &Rig) -> ProviderRequest {
    r.model.requests.lock().unwrap().last().unwrap().clone()
}

/// The conversation bound to a channel others read.
fn shared(r: &Rig) -> String {
    let rec = SessionRecord::new(theseus_protocol::SessionKind::Conversation, None);
    r.core.store.put_session(&rec.session_id, &rec).unwrap();
    r.core
        .runner
        .place_rule
        .bind_more(crate::places::BoundPlace {
            target: "discord:channel:77".into(),
            name: "#quay".into(),
            guild: Some("9".into()),
            ..Default::default()
        });
    r.core
        .outbox
        .bind_place("channel:77", &rec.session_id)
        .unwrap();
    rec.session_id
}

/// KEY: he takes the conversation out of an old project, and it stays out: through a second message, one that names
/// the project's work, and a restart of the daemon; the words say what stays as it is.
#[tokio::test(flavor = "multi_thread")]
async fn a_detach_stays_through_later_messages_and_a_restart() {
    let r = rig();
    let sid = session(&r.core);
    let old = project(&r, OLD);
    let said = change(&r, &sid, ("none", &old), "the CLI").unwrap().said;
    assert!(said.contains(OLD) && said.ends_with(FUTURE_ONLY), "{said}");
    turn(&r.core, &sid, "good morning").await;
    let said = change(&r, &sid, (&old, "none"), "the CLI").unwrap().said;
    assert!(
        said.contains("is in no project now. It was under"),
        "{said}"
    );
    assert!(said.ends_with(FUTURE_ONLY), "{said}");
    for words in ["and the second message", "the ledger's new store, please"] {
        turn(&r.core, &sid, words).await;
        assert_eq!(of(&r, &sid), None, "after {words:?}");
    }
    let changes = rows(&r.core, "session.project");
    assert_eq!(
        changes.len(),
        2,
        "a row for each change and no other: {changes:?}"
    );
    assert_eq!(changes[1].data["was"], json!(old));
    assert!(!changes[1].data.to_string().contains(OLD), "ids alone");
    let dir = tempfile::tempdir().unwrap();
    let copy = crate::store::Store::open(&dir.path().join("store")).unwrap();
    use theseus_store::Store as _;
    let frame: Vec<theseus_store::NewRecord> = (r.core.store.inner().scan(1, None, usize::MAX))
        .unwrap()
        .iter()
        .map(|rec| theseus_store::NewRecord {
            kind: rec.kind,
            key: rec.key.clone(),
            scope: rec.scope.clone(),
            payload: rec.payload.clone(),
        })
        .collect();
    copy.append(&frame).unwrap();
    drop(copy);
    let again = rig_on(dir, |_| {});
    turn(&again.core, &sid, "after the restart").await;
    assert_eq!(of(&again, &sid), None);
    assert!(!holds(&last(&again), OLD));
}

/// KEY: after a detach the old project's title is in no request: not in the slice, not in the task view (he made it
/// from this very conversation's place, so its record's origin is here), not in an item tool's words. A task that runs
/// is still shown.
#[tokio::test(flavor = "multi_thread")]
async fn the_old_projects_title_is_in_no_request_after_a_detach() {
    let r = rig();
    let old = project(&r, OLD);
    let sid = r.core.home().unwrap().session_id;
    assert_eq!(r.task(&old).origin.session, sid, "made from here");
    r.core
        .project_item_add(
            &theseus_protocol::projects::ProjectItemAddParams {
                project: old.clone(),
                title: "Quillfeather's first step".into(),
                ..Default::default()
            },
            "the CLI",
        )
        .unwrap();
    change(&r, &sid, ("none", &old), "the CLI").unwrap();
    turn(&r.core, &sid, "good morning").await;
    assert!(holds(&last(&r), OLD), "attached, its slice is shown");
    change(&r, &sid, (&old, "none"), "the CLI").unwrap();
    let from = r.model.requests.lock().unwrap().len();
    r.calls(&[(
        "task_create",
        json!({"title": "A loose step of this conversation"}),
    )]);
    turn(&r.core, &sid, "note a step").await;
    turn(&r.core, &sid, "and what is next?").await;
    let after = r.model.requests.lock().unwrap()[from..].to_vec();
    assert!(after.len() >= 3);
    for q in &after {
        assert!(!holds(q, "Quillfeather"), "{:?}", q.messages.last());
    }
    assert!(holds(
        after.last().unwrap(),
        "A loose step of this conversation"
    ));
    // Attached to another, that one is shown and the old one is not.
    let new = project(&r, NEW);
    change(&r, &sid, ("none", &new), "the CLI").unwrap();
    turn(&r.core, &sid, "and now?").await;
    assert!(holds(&last(&r), NEW) && !holds(&last(&r), "Quillfeather"));
}

/// KEY: what a turn that was already running does after the detach: its next request is made without the project and
/// without its item tools, the model's late `project_attach` changes nothing, and its late item is not added.
#[tokio::test(flavor = "multi_thread")]
async fn a_late_model_call_puts_nothing_back() {
    let r = rig();
    let old = project(&r, OLD);
    let sid = session(&r.core);
    change(&r, &sid, ("none", &old), "the CLI").unwrap();
    // The detach lands while the turn's first call is out: the model's calls come back after it.
    let core = r.core.clone();
    let (s, o) = (sid.clone(), old.clone());
    *r.model.before_answer.lock().unwrap() = Some(Box::new(move || {
        let p = ProjectAttachParams {
            session: s.clone(),
            was: Some(o.clone()),
            ..Default::default()
        };
        core.project_attach(&p, "the CLI").unwrap();
    }));
    r.calls(&[
        ("project_attach", json!({"project": old})),
        (
            "project_item_add",
            json!({"title": "Quillfeather's late item"}),
        ),
    ]);
    let from = r.model.requests.lock().unwrap().len();
    turn(&r.core, &sid, "file this where it belongs").await;
    assert_eq!(of(&r, &sid), None);
    let (_, text) = results(&r.core, &sid, "project.attach").pop().unwrap();
    assert!(
        text.starts_with("Nothing changed: only the owner"),
        "{text}"
    );
    assert!(r.tasks().iter().all(|t| !t.title.contains("late item")));
    let asked = r.model.requests.lock().unwrap()[from..].to_vec();
    assert!(asked.len() >= 2, "{}", asked.len());
    assert!(holds(&asked[0], crate::project::slice::HEAD));
    for q in &asked[1..] {
        assert!(
            !holds(q, OLD),
            "its title is told again by nothing, the late call's own answer included"
        );
        assert!(
            !holds(q, crate::project::slice::HEAD),
            "the slice is gone at the next call"
        );
        assert!(
            !format!("{:?}", q.tools).contains("project_item"),
            "and so are its tools"
        );
    }
}

/// KEY: of two changes from one look one wins and the other is told; so is a page drawn before; and a change that
/// does not say what it replaces is refused.
#[tokio::test(flavor = "multi_thread")]
async fn a_change_over_what_moved_is_refused() {
    let r = rig();
    let sid = session(&r.core);
    let (a, b) = (project(&r, OLD), project(&r, NEW));
    let done: Vec<_> = std::thread::scope(|s| {
        let both = [&a, &b].map(|p| s.spawn(|| change(&r, &sid, ("none", p), "the CLI")));
        both.map(|h| h.join().unwrap()).into_iter().collect()
    });
    let won: Vec<_> = done.iter().filter_map(|d| d.as_ref().ok()).collect();
    assert_eq!(won.len(), 1);
    assert_eq!(of(&r, &sid), won[0].project);
    let lost = done.iter().find_map(|d| d.as_ref().err()).unwrap();
    assert!(
        lost.message.contains("It changed since you looked"),
        "{}",
        lost.message
    );
    assert!(
        lost.message.ends_with("Nothing changed."),
        "{}",
        lost.message
    );
    // The page drawn before still says none.
    let before = of(&r, &sid);
    assert!(change(&r, &sid, ("none", "none"), "the CLI").is_err());
    let silent = ProjectAttachParams {
        session: sid.clone(),
        ..Default::default()
    };
    let e = r.core.project_attach(&silent, "the CLI").unwrap_err();
    assert!(
        e.message.contains("names the project it replaces"),
        "{}",
        e.message
    );
    assert_eq!(of(&r, &sid), before);
    // Pressed twice, the second says so and writes nothing.
    let now = before.unwrap();
    let n = rows(&r.core, "session.project").len();
    let same = change(&r, &sid, (&now, &now), "the CLI").unwrap();
    assert!(
        same.said.ends_with("already. Nothing changed."),
        "{}",
        same.said
    );
    assert_eq!(rows(&r.core, "session.project").len(), n);
}

/// A closed project takes no more work, and a conversation still under one, or under one whose record is gone, is
/// shown so and can leave it.
#[tokio::test(flavor = "multi_thread")]
async fn a_closed_project_is_not_attached_and_can_be_left() {
    let r = rig();
    let sid = session(&r.core);
    let other = session(&r.core);
    let old = project(&r, OLD);
    change(&r, &sid, ("none", &old), "the CLI").unwrap();
    let close = ProjectCloseParams {
        project: old.clone(),
        ..Default::default()
    };
    r.core.project_close(&close, "the CLI").await.unwrap();
    let e = change(&r, &other, ("none", &old), "the CLI").unwrap_err();
    assert!(e.message.contains("takes no more work"), "{}", e.message);
    // Two open ones of one title are said to be two, and one that is open is chosen before one that has ended.
    let (one, two) = (project(&r, NEW), project(&r, NEW));
    let e = change(&r, &other, ("none", NEW), "the CLI").unwrap_err();
    assert!(
        e.message.contains("more than one open project"),
        "{}",
        e.message
    );
    let end = |id: &str| ProjectCloseParams {
        project: id.into(),
        ..Default::default()
    };
    r.core.project_close(&end(&one), "the CLI").await.unwrap();
    change(&r, &other, ("none", NEW), "the CLI").unwrap();
    assert_eq!(of(&r, &other), Some(two.clone()));
    change(&r, &other, (&two, "none"), "the CLI").unwrap();
    let e = change(&r, &other, ("none", OLD), "the CLI").unwrap_err();
    assert!(
        e.message.contains("takes no more work"),
        "by its title too: {}",
        e.message
    );
    assert_eq!(of(&r, &other), None);
    let look = |s: &str| {
        let p = ProjectAttachmentsParams {
            session: Some(s.into()),
        };
        r.core
            .project_attachments(&p)
            .unwrap()
            .conversations
            .remove(0)
    };
    assert_eq!(look(&sid).line(), format!("Project: “{OLD}” (closed)"));
    change(&r, &sid, (&look(&sid).seen(), "none"), "the CLI").unwrap();
    r.core
        .store
        .update_session(&sid, |s| {
            s.project = Some("tsk_gone".into());
            Ok(vec![])
        })
        .unwrap();
    assert!(look(&sid).project.unwrap().closed);
    change(&r, &sid, ("tsk_gone", "none"), "the CLI").unwrap();
    assert_eq!(of(&r, &sid), None);
}

/// A conversation others read is attached to nothing, by anyone; one that is attached already is listed, and he can
/// take it out.
#[tokio::test(flavor = "multi_thread")]
async fn a_shared_conversation_is_not_attached_and_can_be_left() {
    let r = rig();
    let old = project(&r, OLD);
    let quay = shared(&r);
    let e = change(&r, &quay, ("none", &old), "the CLI").unwrap_err();
    assert!(e.message.contains("Others can read"), "{}", e.message);
    let listed = || {
        let all = r.core.project_attachments(&Default::default()).unwrap();
        all.conversations
            .into_iter()
            .map(|a| a.session)
            .collect::<Vec<_>>()
    };
    assert!(!listed().contains(&quay));
    r.core
        .store
        .update_session(&quay, |s| {
            s.project = Some(old.clone());
            Ok(vec![])
        })
        .unwrap();
    assert!(listed().contains(&quay), "so that he can take it out");
    change(&r, &quay, (&old, "none"), "the CLI").unwrap();
    assert_eq!(of(&r, &quay), None);
}

/// KEY: only he changes it, in person: his terminal, his page, his direct messages. Not an agent on either, not
/// another program, not a connection no one named, not a channel (his private one included), not another person.
#[tokio::test(flavor = "multi_thread")]
async fn only_the_owner_in_person_changes_it() {
    let r = rig();
    let sid = session(&r.core);
    let old = project(&r, OLD);
    r.core
        .runner
        .place_rule
        .bind_more(crate::places::BoundPlace {
            target: "discord:channel:77".into(),
            name: "#desk".into(),
            private: true,
            guild: Some("9".into()),
            ..Default::default()
        });
    let no = [
        (
            "an agent at the terminal",
            who(Surface::Cli, Some("claude"), None),
        ),
        (
            "a job",
            who(Surface::Cli, Some(crate::peer_proc::JOB), None),
        ),
        ("an agent's page", who(Surface::Web, Some("codex"), None)),
        (
            "a page no one can place",
            who(Surface::Web, Some(crate::peer_proc::UNTRACED), None),
        ),
        ("another program", who(Surface::Mcp, None, None)),
        ("an unnamed connection", who(Surface::Unnamed, None, None)),
        (
            "a private channel",
            who(Surface::Discord, None, Some(("42", Some("9")))),
        ),
        (
            "another person",
            who(Surface::Discord, None, Some(("43", None))),
        ),
    ];
    for (name, w) in no {
        let n = rows(&r.core, "approval.refused").len();
        let e = change(&r, &sid, ("none", &old), w).unwrap_err();
        assert_eq!(
            e.code,
            theseus_protocol::error_code::REFUSED,
            "{name}: {}",
            e.message
        );
        assert!(
            !e.message.contains(OLD),
            "{name} learns no title: {}",
            e.message
        );
        assert_eq!(of(&r, &sid), None, "{name}");
        assert_eq!(rows(&r.core, "approval.refused").len(), n + 1, "{name}");
    }
    let mut at = "none".to_string();
    for (name, w) in [
        ("his terminal", who(Surface::Cli, None, None)),
        ("his page", who(Surface::Web, None, None)),
        (
            "his direct messages",
            who(Surface::Discord, None, Some(("42", None))),
        ),
    ] {
        let to = if at == "none" {
            old.clone()
        } else {
            "none".into()
        };
        change(&r, &sid, (&at, &to), w).unwrap_or_else(|e| panic!("{name}: {}", e.message));
        at = to;
    }
}

/// A conversation others can read by now carries nothing of the project it was attached to: a record of before the rule,
/// or a place that was opened to others since.
#[tokio::test(flavor = "multi_thread")]
async fn a_conversation_others_read_carries_nothing_of_its_project() {
    let r = rig();
    let old = project(&r, OLD);
    let quay = shared(&r);
    r.core
        .store
        .update_session(&quay, |s| {
            s.project = Some(old.clone());
            Ok(vec![])
        })
        .unwrap();
    turn(&r.core, &quay, "good morning").await;
    assert!(!holds(&last(&r), OLD) && !holds(&last(&r), crate::project::slice::HEAD));
}

/// KEY: a task is filed by his pin and by nothing else that comes from a channel: the setter refuses a task's session
/// there as it does a conversation's, to attach and to take out; the pin files a task that is in no project, and no
/// other thing. A task in a project does not have its report moved to where others read.
#[tokio::test(flavor = "multi_thread")]
async fn a_pin_files_a_task_and_a_channel_changes_nothing_else() {
    let r = rig();
    let (old, new) = (project(&r, OLD), project(&r, NEW));
    let sid = session(&r.core);
    let quay = shared(&r);
    r.core
        .runner
        .place_rule
        .bind_more(crate::places::BoundPlace {
            target: "discord:channel:78".into(),
            name: "#desk".into(),
            private: true,
            guild: Some("9".into()),
            ..Default::default()
        });
    let mut desk = who(Surface::Discord, None, Some(("42", Some("9"))));
    desk.discord.as_mut().unwrap().channel_id = "78".into();
    turn(&r.core, &sid, "good morning").await;
    r.model
        .hold_tasks
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let started = crate::tests_m3::rpc_as(
        &r.core,
        crate::approval::Client::new("sock#1", Surface::Cli),
        "task.start",
        json!({"brief": "Chart every buoy.", "home": sid}),
    )
    .await
    .unwrap();
    let task = started["session_id"].as_str().unwrap().to_string();
    for to in [old.as_str(), "none"] {
        let was = of(&r, &task).unwrap_or_else(|| "none".into());
        let e = change(&r, &task, (&was, to), desk.clone()).unwrap_err();
        assert_eq!(
            e.code,
            theseus_protocol::error_code::REFUSED,
            "{}",
            e.message
        );
        assert_eq!(of(&r, &task).unwrap_or_else(|| "none".into()), was);
        if to == old {
            let agent = who(Surface::Discord, Some("codex"), Some(("42", Some("9"))));
            assert!(r.core.project_pin(&task, &old, &agent).is_err());
            assert!(
                r.core.project_pin(&sid, &old, &desk).is_err(),
                "a conversation is no task"
            );
            r.core.project_pin(&task, &old, &desk).unwrap();
            assert_eq!(of(&r, &task).as_deref(), Some(old.as_str()));
        }
    }
    assert!(
        r.core.project_pin(&task, &new, &desk).is_err(),
        "it is in one already"
    );
    // It was shown the project, so its report stays private, also after it is taken out.
    let cli = who(Surface::Cli, None, None);
    let p = serde_json::from_value(json!({"task": task, "home": quay})).unwrap();
    for out in [false, true] {
        if out {
            change(&r, &task, (&old, "none"), cli.clone()).unwrap();
        }
        let e = r.core.task_rehome(&p, &cli).unwrap_err();
        assert!(
            format!("{e:#}").contains("was shown one of your projects"),
            "taken out {out}: {e:#}"
        );
    }
    r.model
        .hold_tasks
        .store(false, std::sync::atomic::Ordering::SeqCst);
}

/// A task that runs, started from his conversation: its session.
async fn running(r: &Rig, sid: &str) -> String {
    turn(&r.core, sid, "good morning").await;
    r.model
        .hold_tasks
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let started = crate::tests_m3::rpc_as(
        &r.core,
        crate::approval::Client::new("sock#1", Surface::Cli),
        "task.start",
        json!({"brief": "Chart every buoy.", "home": sid}),
    )
    .await
    .unwrap();
    started["session_id"].as_str().unwrap().to_string()
}

/// KEY: an attach that waits while a task's report is moved to where others read finds that place, whichever of the
/// two lands first: never a task in a project whose words go to them.
#[tokio::test(flavor = "multi_thread")]
async fn an_attach_beside_a_move_to_others_finds_the_new_place() {
    let r = rig();
    let old = project(&r, OLD);
    let sid = session(&r.core);
    let quay = shared(&r);
    let task = running(&r, &sid).await;
    let late = std::sync::Arc::new(std::sync::Mutex::new(None));
    let (core, t, o, slot) = (r.core.clone(), task.clone(), old.clone(), late.clone());
    *super::super::task_rehome::AFTER_FRAME.lock().unwrap() = Some(Box::new(move || {
        let waits = core.clone();
        let h = std::thread::spawn(move || {
            let p = ProjectAttachParams {
                session: t,
                project: Some(o),
                was: Some("none".into()),
                ..Default::default()
            };
            waits
                .project_attach(&p, "the CLI")
                .map(|_| ())
                .map_err(|e| e.message)
        });
        while core.store.session_writers_waiting() == 0 {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        *slot.lock().unwrap() = Some(h);
    }));
    let p = serde_json::from_value(json!({"task": task, "home": quay})).unwrap();
    let cli = who(Surface::Cli, None, None);
    r.core.task_rehome(&p, &cli).unwrap();
    let h = late.lock().unwrap().take().unwrap();
    let e = h.join().unwrap().unwrap_err();
    assert!(e.contains("Others can read"), "{e}");
    assert_eq!(of(&r, &task), None);
}

/// A task that was put in a project before there was a mark of it keeps its report private too, once it is taken out.
#[tokio::test(flavor = "multi_thread")]
async fn a_task_attached_before_the_mark_keeps_its_report_private() {
    let r = rig();
    let old = project(&r, OLD);
    let sid = session(&r.core);
    let quay = shared(&r);
    let task = running(&r, &sid).await;
    r.core
        .store
        .update_session(&task, |s| {
            s.project = Some(old.clone());
            Ok(vec![])
        })
        .unwrap();
    let cli = who(Surface::Cli, None, None);
    change(&r, &task, (&old, "none"), cli.clone()).unwrap();
    let to = |home: &str| serde_json::from_value(json!({"task": task, "home": home})).unwrap();
    let e = r.core.task_rehome(&to(&quay), &cli).unwrap_err();
    assert!(
        format!("{e:#}").contains("was shown one of your projects"),
        "{e:#}"
    );
    r.core.task_rehome(&to(&sid), &cli).unwrap();
}

/// A run that hangs under a plan is shown its place in it, attached or not: that is where it was started. One whose
/// words go to others is not.
#[tokio::test(flavor = "multi_thread")]
async fn a_run_others_read_is_not_shown_the_plan_it_hangs_under() {
    let r = rig();
    let old = project(&r, OLD);
    let sid = session(&r.core);
    let task = running(&r, &sid).await;
    let mut rec = (r.tasks().into_iter())
        .find(|t| t.session.as_deref() == Some(task.as_str()))
        .unwrap();
    rec.parent = Some(old);
    rec.version += 1;
    r.core
        .store
        .append(&[crate::task_graph::record(&rec).unwrap()])
        .unwrap();
    let own: SessionRecord = r.core.store.get_session(&task).unwrap().unwrap();
    let view = |others: bool| {
        let v = crate::task_graph::view::shown(&r.core.store, &r.core.kernel, &own, others);
        v.map(|v| v.text).unwrap_or_default()
    };
    assert!(view(false).contains(OLD));
    assert!(!view(true).contains(OLD) && view(true).contains(&rec.id));
    // And its report is not moved to them.
    let quay = shared(&r);
    let p = serde_json::from_value(json!({"task": task, "home": quay})).unwrap();
    let e = (r.core.task_rehome(&p, &who(Surface::Cli, None, None))).unwrap_err();
    assert!(
        format!("{e:#}").contains("was shown one of your projects"),
        "{e:#}"
    );
}

/// The read: his private conversations, the one used last first, each by what it is called, and one found by the end
/// of its id or its title. It changes nothing.
#[tokio::test(flavor = "multi_thread")]
async fn the_read_lists_private_conversations_and_finds_one_by_its_name() {
    let r = rig();
    let (first, second) = (session(&r.core), session(&r.core));
    turn(&r.core, &first, "Chart the outer harbour").await;
    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    turn(&r.core, &second, "Paint the lighthouse").await;
    let old = project(&r, OLD);
    change(&r, &first, ("none", &old), "the CLI").unwrap();
    let all = r.core.project_attachments(&Default::default()).unwrap();
    let names: Vec<_> = all
        .conversations
        .iter()
        .map(|a| a.session.as_str())
        .collect();
    assert_eq!(names, [second.as_str(), first.as_str()]);
    let find = |name: &str| {
        let p = ProjectAttachmentsParams {
            session: Some(name.into()),
        };
        r.core
            .project_attachments(&p)
            .map(|l| l.conversations[0].clone())
    };
    for name in [
        first.as_str(),
        &first[first.len() - 6..],
        &all.conversations[1].title,
    ] {
        let a = find(name).unwrap_or_else(|e| panic!("{name}: {}", e.message));
        assert_eq!(
            (a.session.as_str(), a.seen().as_str()),
            (first.as_str(), old.as_str())
        );
    }
    assert!(find("no such conversation").is_err());
    assert_eq!(of(&r, &first), Some(old), "a look detaches nothing");
}

/// One talk is filed by hand (367): it alone, over its conversation's project, with all it cost, and both sums are right at
/// once. Choosing again undoes it. What goes on from it goes with it, and the next talk does not.
#[tokio::test(flavor = "multi_thread")]
async fn one_talk_is_filed_by_hand_with_all_it_cost() {
    let r = rig();
    let sid = session(&r.core);
    let (old, new) = (project(&r, OLD), project(&r, NEW));
    turn(&r.core, &sid, "before all this").await;
    change(&r, &sid, ("none", &old), "the CLI").unwrap();
    turn(&r.core, &sid, "good morning").await;
    turn(&r.core, &sid, "and the tide?").await;
    let paid = |turn: &str, kind: &str, data: serde_json::Value| {
        let row = json!({"at_unix_ms": 1, "kind": kind, "session_id": sid, "turn_id": turn, "data": data});
        r.core.store.append_ledger(&row).unwrap();
    };
    let ids: Vec<String> = crate::test_support::ledger_rows_100k(&r.core, "turn.started")
        .into_iter()
        .filter_map(|row| row.turn_id)
        .collect();
    let mut ids = ids;
    ids.sort_by_key(|t| {
        let x = crate::exchange::exchange(&r.core.store, t)
            .unwrap()
            .unwrap();
        x.start_ms
    });
    let [early, first, second] = &ids[..] else {
        panic!("{ids:?}")
    };
    for (turn, usd) in [(early, 1.0), (first, 2.0), (second, 4.0)] {
        paid(turn, "profile.asked", json!({"cost_usd": usd}));
        // What Jev judged of it is Upkeep's.
        paid(turn, "judge.call", json!({"cost_micros": 64_000_000}));
    }
    let file = |turn: &str, (was, to): (&str, &str), who: Answerer| {
        let p = ProjectAttachParams {
            session: sid.clone(),
            turns: vec![turn.into()],
            project: Some(to.into()),
            was: Some(was.into()),
            ..Default::default()
        };
        r.core.project_attach(&p, who)
    };
    let him = || Answerer::from("the CLI");
    // What the turns themselves cost here is the test model's, a part of a cent.
    let sums = || {
        r.core.beside.read_on(&r.core).unwrap();
        r.core.keep_task_costs().unwrap();
        [&old, &new].map(|p| {
            let t = crate::task_graph::get(&r.core.store, p).unwrap().unwrap();
            t.cost_discussions_usd.map(|c| c.0.round())
        })
    };
    assert_eq!(sums(), [Some(6.0), None]);
    let said = file(first, (&old, &new), him()).unwrap().said;
    assert!(said.contains(NEW), "{said}");
    assert_eq!(sums(), [Some(4.0), Some(2.0)]);
    assert_eq!(of(&r, &sid), Some(old.clone()), "the conversation stays");
    // One from before it was attached, which nothing was kept of.
    file(early, ("none", &new), him()).unwrap();
    assert_eq!(sums(), [Some(4.0), Some(3.0)]);
    let stale = file(first, (&old, "none"), him()).unwrap_err();
    assert!(
        stale.message.contains("changed since you looked"),
        "{stale:?}"
    );
    let agent = who(Surface::Cli, Some("an-agent"), None);
    file(first, (&new, "none"), agent).unwrap_err();
    file("turn_of_another", ("none", &new), him()).unwrap_err();
    // What it pays later goes with it, and so does what goes on from it.
    file(second, (&old, &new), him()).unwrap();
    paid(second, "profile.asked", json!({"cost_usd": 8.0}));
    paid("turn_on", "turn.started", json!({"continuation": true}));
    let on = crate::exchange::exchange(&r.core.store, second).unwrap();
    let on = crate::exchange::Exchange {
        turn_id: "turn_on".into(),
        opened_by: crate::exchange::Opener::Continuation,
        ask: None,
        ..on.unwrap()
    };
    let on = crate::exchange::exchange_record(&on).unwrap();
    r.core.store.append(&[on]).unwrap();
    paid("turn_on", "turn.ended", json!({"cost_usd": 16.0}));
    paid("turn_next", "turn.started", json!({"continuation": false}));
    paid("turn_next", "turn.ended", json!({"cost_usd": 32.0}));
    assert_eq!(sums(), [Some(32.0), Some(31.0)]);
    // And back: by choosing again.
    file(first, (&new, "none"), him()).unwrap();
    file(early, (&new, "none"), him()).unwrap();
    assert_eq!(sums(), [Some(32.0), Some(28.0)]);
    file(first, ("none", &old), him()).unwrap();
    assert_eq!(sums(), [Some(34.0), Some(28.0)]);
}

//! A task's messages as one-tap controls (theseus-bh3t.2), end to end: the
//! owner's reaction in a task's thread acts on the task, the bot adds the
//! controls itself, and a guest's, an unknown emoji and a shared place's do
//! nothing. The rig and the helpers are `tests_task_threads`'.

use theseus_core::provider::{ProviderError, Scripted};
use theseus_sim::fake_discord::{FakeThread, Pressed};

use super::*;

const PAUSE: &str = "\u{23f8}\u{fe0f}";
const RESUME: &str = "\u{25b6}\u{fe0f}";
const STOP: &str = "\u{1f6d1}";
const RETRY: &str = "\u{1f501}";
const FOLLOW: &str = "\u{1f440}";
const PROJECT: &str = "\u{1f4cc}";
const DONE: &str = "\u{2705}";

/// A task working in its thread (gated until the test opens the gate), then
/// reporting; the thread's first message.
async fn working() -> (Rig, FakeThread, String) {
    let r = rig(
        vec![start(&[REEF]), Scripted::text("Started.")],
        |dir| vec![(REEF, vec![gate(dir), Scripted::text("Reef charted.")])],
        true,
    )
    .await;
    r.say((ANA, "ana"), Some(LAB), ASK);
    until(&r, "a thread for the task", || !threads(&r).is_empty()).await;
    let t = threads(&r).remove(0);
    bound(&r, t.id).await;
    until(&r, "the thread's first message", || {
        !r.posted(t.id).is_empty()
    })
    .await;
    let first = r.posted(t.id)[0].id.clone();
    (r, t, first)
}

fn exec_id(r: &Rig) -> String {
    r.core.kernel.tasks(None).unwrap().remove(0).id
}

fn paused_key(r: &Rig) -> Option<bool> {
    r.core
        .store
        .get_meta::<bool>(&format!("task.paused.{}", task_session(r)))
        .unwrap()
}

fn state(r: &Rig) -> String {
    r.core
        .kernel
        .execution(&exec_id(r))
        .unwrap()
        .unwrap()
        .state
        .as_str()
        .to_string()
}

fn react(r: &Rig, user: u64, channel: u64, message: &str, emoji: &str) {
    r.fake.react(user, channel, message, emoji).unwrap();
}

/// A little time for something that should not happen to have happened.
async fn quiet() {
    tokio::time::sleep(Duration::from_millis(1500)).await;
}

#[tokio::test]
async fn the_bot_adds_the_controls_to_a_tasks_first_message_in_order() {
    let (r, _t, first) = working().await;
    until(&r, "the four controls", || {
        r.fake.reactions(&first).len() == 4
    })
    .await;
    assert_eq!(
        r.fake.reactions(&first),
        vec![PAUSE, STOP, FOLLOW, PROJECT],
        "pause, stop, follow, project, in that order"
    );
    open_gate(&r);
}

#[tokio::test]
async fn pause_parks_a_running_task_without_a_report_and_resume_lets_it_report() {
    let (r, t, first) = working().await;
    until(&r, "the controls", || r.fake.reactions(&first).len() == 4).await;
    react(&r, ANA, t.id, &first, PAUSE);
    until(&r, "the hold", || paused_key(&r) == Some(true)).await;
    until(&r, "the owner's tap acknowledged", || {
        r.fake.reactions(&first).contains(&DONE.to_string())
    })
    .await;
    // The pair flips: ▶️ in the place of ⏸.
    until(&r, "the pair flipped", || {
        let held = r.fake.reactions(&first);
        held.contains(&RESUME.to_string()) && !held.contains(&PAUSE.to_string())
    })
    .await;
    // Let its running step end: at its next loop it parks, and reports nothing.
    open_gate(&r);
    until(&r, "the task parks", || state(&r) == "waiting").await;
    quiet().await;
    assert_eq!(state(&r), "waiting");
    assert!(
        !r.posted(LAB).iter().any(|m| m.content.contains("is done")),
        "a paused task reports nothing: {:#?}",
        r.posted(LAB)
    );
    // ▶️: it goes on and reports.
    react(&r, ANA, t.id, &first, RESUME);
    until(&r, "the report", || {
        r.posted(LAB)
            .iter()
            .any(|m| m.content.contains("is done") && m.content.contains("Reef charted."))
    })
    .await;
    assert_eq!(paused_key(&r), Some(false));
}

#[tokio::test]
async fn stop_asks_in_the_place_and_only_yes_stops_the_task() {
    let (r, t, first) = working().await;
    react(&r, ANA, t.id, &first, STOP);
    until(&r, "the question", || {
        r.posted(t.id)
            .iter()
            .any(|m| m.content.contains("Stop **Reef"))
    })
    .await;
    quiet().await;
    assert_ne!(state(&r), "cancelled", "the question stops nothing");
    let exe = exec_id(&r);
    let q = r
        .posted(t.id)
        .into_iter()
        .find(|m| m.content.contains("Stop **Reef"))
        .unwrap();
    r.fake
        .press(&Pressed {
            message: &q.id,
            button: &format!("tb:yes:{exe}"),
            user: ANA,
            name: "ana",
        })
        .unwrap();
    until(&r, "the task cancelled", || state(&r) == "cancelled").await;
}

#[tokio::test]
async fn retry_on_a_failed_task_opens_a_linked_new_one() {
    let r = rig(
        vec![start(&[REEF]), Scripted::text("Started.")],
        |dir| {
            vec![(
                REEF,
                vec![
                    gate(dir),
                    Scripted::Fail(ProviderError::InvalidRequest {
                        status: 400,
                        message: "the tool schema was refused".into(),
                    }),
                ],
            )]
        },
        true,
    )
    .await;
    r.say((ANA, "ana"), Some(LAB), ASK);
    until(&r, "a thread for the task", || !threads(&r).is_empty()).await;
    let t = threads(&r).remove(0);
    bound(&r, t.id).await;
    until(&r, "the thread's first message", || {
        !r.posted(t.id).is_empty()
    })
    .await;
    let first = r.posted(t.id)[0].id.clone();
    let exe = exec_id(&r);
    open_gate(&r);
    until(&r, "the task failed", || state(&r) == "failed").await;
    react(&r, ANA, t.id, &first, RETRY);
    until(&r, "a second task", || {
        r.core.kernel.tasks(None).unwrap().len() == 2
    })
    .await;
    let again = r
        .core
        .kernel
        .tasks(None)
        .unwrap()
        .into_iter()
        .find(|x| x.id != exe)
        .unwrap();
    assert_eq!(
        again.retry_of.as_deref(),
        Some(exe.as_str()),
        "linked to the failed one"
    );
    until(&r, "the tap acknowledged", || {
        r.fake.reactions(&first).contains(&DONE.to_string())
    })
    .await;
}

#[tokio::test]
async fn retry_on_a_cancelled_task_begins_it_again_from_its_brief() {
    let (r, t, first) = working().await;
    let exe = exec_id(&r);
    r.core.task_cancel_by(&exe, "the test").await.unwrap();
    until(&r, "the task cancelled", || state(&r) == "cancelled").await;
    react(&r, ANA, t.id, &first, RETRY);
    until(&r, "a second task", || {
        r.core.kernel.tasks(None).unwrap().len() == 2
    })
    .await;
    let again = r
        .core
        .kernel
        .tasks(None)
        .unwrap()
        .into_iter()
        .find(|x| x.id != exe)
        .unwrap();
    assert_eq!(
        again.retry_of, None,
        "the core does not retry a cancelled task: a new one"
    );
    let brief = theseus_core::task::brief(&r.core.store, &again.session_id)
        .unwrap()
        .expect("a brief");
    assert!(
        format!("{:?}", brief.body).contains("Reef-chart"),
        "{brief:?}"
    );
}

#[tokio::test]
async fn follow_mirrors_the_task_in_the_owners_dm() {
    let (r, t, first) = working().await;
    until(&r, "the controls", || r.fake.reactions(&first).len() == 4).await;
    react(&r, ANA, t.id, &first, FOLLOW);
    until(&r, "a mirror in the DM", || {
        r.posted(ANA_DM)
            .iter()
            .any(|m| m.content.contains("following"))
    })
    .await;
    open_gate(&r);
}

#[tokio::test]
async fn the_pin_makes_a_project_and_attaches_the_task() {
    let (r, t, first) = working().await;
    react(&r, ANA, t.id, &first, PROJECT);
    until(&r, "the task attached to a project", || {
        r.core
            .store
            .get_session::<theseus_core::session::SessionRecord>(&task_session(&r))
            .unwrap()
            .is_some_and(|s| s.project.is_some())
    })
    .await;
    // Again: one quiet line says which, and no second project is made.
    react(&r, ANA, t.id, &first, PROJECT);
    until(&r, "the quiet line", || {
        r.posted(t.id).iter().any(|m| m.content.contains("already"))
    })
    .await;
    assert_eq!(
        theseus_core::task_graph::all(&r.core.store)
            .unwrap()
            .iter()
            .filter(|x| x.kind == theseus_protocol::tasks::TaskKind::Project)
            .count(),
        1
    );
    open_gate(&r);
}

#[tokio::test]
async fn a_guest_an_unknown_emoji_and_a_shared_place_do_nothing() {
    let (r, t, first) = working().await;
    until(&r, "the controls", || r.fake.reactions(&first).len() == 4).await;
    let before = r.posted(t.id).len();
    // A guest of the channel taps ⏸.
    react(&r, CY, t.id, &first, PAUSE);
    // The owner taps something that is no control.
    react(&r, ANA, t.id, &first, "\u{1f642}");
    quiet().await;
    assert_eq!(paused_key(&r), None, "nothing was held");
    assert_eq!(state(&r), "running");
    assert_eq!(r.posted(t.id).len(), before, "nothing was said");
    assert!(!r.fake.reactions(&first).contains(&DONE.to_string()));
    open_gate(&r);
}

const NOT_THIS: &str = "\u{1f44e}";

/// The task's record says it started itself, as a `task.create` in a turn
/// with no owner input would have written it.
fn started_itself(r: &Rig) {
    let id = theseus_core::task_graph::of_session(&task_session(r));
    let mut t = theseus_core::task_graph::all(&r.core.store)
        .unwrap()
        .into_iter()
        .find(|t| t.id == id)
        .unwrap();
    t.origin.self_started = true;
    t.origin.because = Some("the reef survey was left unfinished".into());
    r.core
        .store
        .append(&[theseus_core::task_graph::record(&t).unwrap()])
        .unwrap();
}

fn preferences(r: &Rig) -> usize {
    let all = r.core.runner.standing.all(&r.core.store).unwrap();
    theseus_core::standing::live(&all, None, theseus_protocol::now_unix_ms())
        .into_iter()
        .filter(|p| p.source == theseus_protocol::task_not_this::SOURCE)
        .count()
}

/// 👎 on a task that started itself cancels it and keeps one preference.
#[tokio::test]
async fn a_thumbs_down_on_a_task_that_started_itself_says_not_this() {
    let (r, t, first) = working().await;
    until(&r, "the controls", || r.fake.reactions(&first).len() == 4).await;
    started_itself(&r);
    react(&r, ANA, t.id, &first, NOT_THIS);
    until(&r, "the task is cancelled", || state(&r) == "cancelled").await;
    assert_eq!(preferences(&r), 1);
    open_gate(&r);
}

/// 👎 on a task the owner asked for is no control: nothing happens to it.
#[tokio::test]
async fn a_thumbs_down_on_a_task_the_owner_asked_for_does_nothing() {
    let (r, t, first) = working().await;
    until(&r, "the controls", || r.fake.reactions(&first).len() == 4).await;
    react(&r, ANA, t.id, &first, NOT_THIS);
    quiet().await;
    assert_eq!(state(&r), "running");
    assert_eq!(preferences(&r), 0);
    open_gate(&r);
}

#[tokio::test]
async fn in_a_shared_channel_a_tap_on_a_tasks_thread_does_nothing() {
    let r = rig(
        vec![start(&[REEF]), Scripted::text("Started.")],
        |_| vec![(REEF, answers("Reef charted."))],
        false,
    )
    .await;
    r.say((ANA, "ana"), Some(LAB), ASK);
    until(&r, "a thread for the task", || !threads(&r).is_empty()).await;
    let t = threads(&r).remove(0);
    until(&r, "the thread's first message", || {
        !r.posted(t.id).is_empty()
    })
    .await;
    let first = r.posted(t.id)[0].id.clone();
    until(&r, "the task ended", || state(&r) == "complete").await;
    react(&r, ANA, t.id, &first, PAUSE);
    react(&r, ANA, t.id, &first, STOP);
    quiet().await;
    assert!(
        !r.posted(t.id).iter().any(|m| m.content.contains("Stop **")
            || m.content.contains('⚠')
            || m.reply_to.is_some()),
        "no question, no line: {:#?}",
        r.posted(t.id)
    );
    assert!(!r.fake.reactions(&first).contains(&DONE.to_string()));
    assert_eq!(paused_key(&r), None);
}

/// A pursuit's line as the core posts it, about the working task, in ana's DM: its message.
async fn line_in_dm(r: &Rig, text: &str, controls: &[&str]) -> theseus_sim::fake_discord::Msg {
    let body = serde_json::json!({"kind": "notice", "text": text, "pursuit": exec_id(r), "quiet": true,
        "buttons": controls});
    let target = format!("discord:dm:{ANA}");
    r.core
        .outbox
        .post(&task_session(r), "", &target, body)
        .unwrap();
    let find = || {
        r.posted(ANA_DM)
            .into_iter()
            .find(|m| m.content.contains(text))
    };
    until(r, "the line in the DM", || find().is_some()).await;
    find().unwrap()
}

/// A pursuit's line an earlier process wrote: its message is in the DM and its post is settled in the record, and this
/// process remembers nothing of it.
async fn line_of_an_earlier_process(r: &Rig, text: &str) -> theseus_sim::fake_discord::Msg {
    let dm = format!("discord:dm:{ANA}");
    let note = serde_json::json!({"kind": "notice", "text": text, "quiet": true});
    r.core.outbox.post(&task_session(r), "", &dm, note).unwrap();
    let find = || {
        r.posted(ANA_DM)
            .into_iter()
            .find(|m| m.content.contains(text))
    };
    until(r, "its message", || find().is_some()).await;
    let m = find().unwrap();
    let body =
        serde_json::json!({"kind": "notice", "text": text, "pursuit": exec_id(r), "quiet": true});
    let (post, frame) = r
        .core
        .outbox
        .stage(&task_session(r), "", &dm, body)
        .unwrap();
    r.core.store.append(&frame).unwrap();
    r.core.outbox.dispatch(&post.correlation_id).unwrap();
    let detail =
        serde_json::json!({"messages": [{"key": "note:old", "channel": m.channel, "id": m.id}]});
    r.core
        .outbox
        .settle(
            &post.correlation_id,
            theseus_kernel::Outcome::Succeeded,
            theseus_protocol::outbox::Receipt::Posted,
            Some(m.id.clone()),
            detail,
            "discord",
        )
        .unwrap();
    m
}

fn press_as_ana(r: &Rig, message: &str, button: &str) -> String {
    let p = Pressed {
        message,
        button,
        user: ANA,
        name: "ana",
    };
    r.fake.press(&p).unwrap()
}

/// What only the presser of `interaction` was told.
fn answer(r: &Rig, interaction: &str) -> Option<String> {
    (r.fake.replies().into_iter().rev())
        .filter(|x| x.interaction.as_deref() == Some(interaction))
        .find_map(|x| x.content.filter(|c| !c.is_empty()))
}

async fn answered(r: &Rig, interaction: &str, words: &str) {
    until(r, words, || {
        answer(r, interaction).is_some_and(|c| c.contains(words))
    })
    .await;
}

fn labels(r: &Rig, message: &str) -> Vec<String> {
    let m = r.posted(ANA_DM).into_iter().find(|m| m.id == message);
    m.map_or(vec![], |m| {
        m.buttons.iter().map(|b| b.label.clone()).collect()
    })
}

/// Build 304: a pursuit's line in the DM carries buttons. Before, its controls were emoji in its words: the binding
/// added none to a message of the DM, whose channel it took for a guild's. Each press acts, is answered, and leaves
/// the buttons of what the task does now; one that changes nothing says so.
#[tokio::test]
async fn a_pursuits_line_in_the_dm_has_buttons_that_work_and_never_end_in_silence() {
    let (r, _t, _) = working().await;
    let line = line_in_dm(&r, "reef-line-one", &["pause", "stop"]).await;
    assert_eq!(labels(&r, &line.id), ["Pause", "Stop"]);
    let i = press_as_ana(&r, &line.id, "Pause");
    answered(&r, &i, "Paused").await;
    assert_eq!(paused_key(&r), Some(true));
    until(&r, "Go on in Pause's place", || {
        labels(&r, &line.id) == ["Go on", "Stop"]
    })
    .await;
    // An older copy of the same press: nothing to change, and it says so.
    let other = line_in_dm(&r, "reef-line-two", &["pause", "stop"]).await;
    let i = press_as_ana(&r, &other.id, "Pause");
    answered(&r, &i, "Nothing changed: it was paused already.").await;
    let i = press_as_ana(&r, &line.id, "Go on");
    answered(&r, &i, "It goes on.").await;
    assert_eq!(paused_key(&r), Some(false));
    // The answer to a question, pressed when the task goes on already: said, and the question's buttons go.
    let asked = line_in_dm(&r, "reef-line-three", &["answer", "stop"]).await;
    assert_eq!(labels(&r, &asked.id), ["Go on", "Stop"]);
    let i = press_as_ana(&r, &asked.id, "Go on");
    answered(&r, &i, "Nothing changed: it was going on already.").await;
    until(&r, "its buttons gone", || labels(&r, &asked.id).is_empty()).await;
    // Stop asks once more, under the line; its Yes stops the task.
    let i = press_as_ana(&r, &line.id, "Stop");
    answered(&r, &i, "Press Stop once more, just below").await;
    let q = r
        .posted(ANA_DM)
        .into_iter()
        .find(|m| m.content.contains("Stop **Reef"))
        .expect("the question");
    assert_ne!(state(&r), "cancelled", "the question stops nothing");
    press_as_ana(&r, &q.id, &format!("tb:yes:{}", exec_id(&r)));
    until(&r, "the task cancelled", || state(&r) == "cancelled").await;
    // Too late: said, and the buttons go.
    let i = press_as_ana(&r, &other.id, "Stop");
    answered(&r, &i, "It has ended already").await;
    until(&r, "no buttons are left", || {
        labels(&r, &other.id).is_empty()
    })
    .await;
}

/// Build 304: his reactions on a line of the DM act on its task, also when the process that wrote the line is gone:
/// the task is found by the post's own record. One that changes nothing, comes on a message of no task, or comes too
/// late is answered in one line.
#[tokio::test]
async fn a_reaction_on_an_older_line_finds_its_task_and_one_that_cannot_says_so() {
    let (r, _t, _) = working().await;
    // A line this process knows: buttons, no reactions of the bot's, and his own reaction acts.
    let known = line_in_dm(&r, "reef-line-known", &["pause", "stop"]).await;
    react(&r, ANA, ANA_DM, &known.id, PAUSE);
    until(&r, "the hold", || paused_key(&r) == Some(true)).await;
    react(&r, ANA, ANA_DM, &known.id, RESUME);
    until(&r, "it goes on", || paused_key(&r) == Some(false)).await;
    assert!(
        !r.fake.reactions(&known.id).contains(&STOP.to_string()),
        "buttons, not the bot's own reactions"
    );
    let line = line_of_an_earlier_process(&r, "reef-line-old").await;
    react(&r, ANA, ANA_DM, &line.id, PAUSE);
    until(&r, "the hold", || paused_key(&r) == Some(true)).await;
    until(&r, "the tap acknowledged", || {
        r.fake.reactions(&line.id).contains(&DONE.to_string())
    })
    .await;
    let said = |words: &str| {
        (r.posted(ANA_DM).iter())
            .filter(|m| m.content.contains(words) && m.reply_to.is_some())
            .count()
    };
    react(&r, ANA, ANA_DM, &line.id, PAUSE);
    until(&r, "nothing changed", || {
        said("Nothing changed: it was paused already.") == 1
    })
    .await;
    // A message of the bot's that is about no task.
    let body = serde_json::json!({"kind": "notice", "text": "tide-is-out", "quiet": true});
    let dm = format!("discord:dm:{ANA}");
    r.core
        .outbox
        .post(&task_session(&r), "", &dm, body)
        .unwrap();
    let plain = || {
        r.posted(ANA_DM)
            .into_iter()
            .find(|m| m.content.contains("tide-is-out"))
    };
    until(&r, "a plain note", || plain().is_some()).await;
    react(&r, ANA, ANA_DM, &plain().unwrap().id, RESUME);
    until(&r, "it says why nothing happened", || {
        said("I can't tell which task that message is about") == 1
    })
    .await;
    // His own message, and an ordinary emoji on the bot's: neither is a control.
    react(&r, ANA, ANA_DM, "123456789012345678", STOP);
    react(&r, ANA, ANA_DM, &plain().unwrap().id, FOLLOW);
    react(&r, ANA, ANA_DM, &line.id, RESUME);
    until(&r, "it goes on", || paused_key(&r) == Some(false)).await;
    quiet().await;
    assert_eq!(said("I can't tell which task"), 1);
    open_gate(&r);
}

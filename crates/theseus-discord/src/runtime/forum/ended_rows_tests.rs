//! A task's own thread or channel, whose task ended while no place told of it (`ended.rs`): closed, once whatever held it
//! lets go of it, and with nothing written where others read.

use std::sync::Arc;
use std::time::Duration;

use theseus_protocol::work::{WorkState, WorkView};
use theseus_sim::fake_discord::{FakeDiscord, DEFAULT_GUILD};
use twilight_model::channel::thread::AutoArchiveDuration;

use super::ended_tests::{ended_tasks, until};
use super::{Forum, Origin, Post};
use crate::runtime::task_channels::Why;
use crate::runtime::tests_exits_r3::{parent, rig};
use crate::runtime::threads::{Joined, Made, Next, PlaceKind};
use crate::runtime::Shared;

fn row(v: &WorkView, thread: u64, kind: PlaceKind) -> Made {
    Made {
        task: v.id.clone(),
        session: v.session_id.clone().unwrap(),
        thread,
        kind,
        parent: 42,
        parent_session: "ses_talk".into(),
        name: "reef".into(),
        guild: Some(DEFAULT_GUILD),
        private: true,
        ceiling: None,
        created_ms: 1,
        ended_ms: None,
    }
}

fn running(over: &WorkView) -> WorkView {
    let mut v = over.clone();
    v.state = WorkState::Running;
    v.ended_at_ms = None;
    v
}

fn only_row(s: &Shared) -> Made {
    let mut all = s.task_threads.all();
    assert_eq!(all.len(), 1, "{all:?}");
    all.remove(0)
}

/// A task that ended, with a channel of its own that is open in the list.
async fn open_channel(s: &Arc<Shared>, v: &WorkView) -> u64 {
    let id = s.task_channel_create(DEFAULT_GUILD, "reef", v).await;
    let id = id.unwrap();
    s.task_threads.load(&s.core.store);
    s.task_threads.add(row(v, id, PlaceKind::Channel));
    id
}

fn name_of(fake: &FakeDiscord, channel: u64) -> String {
    let all = fake.made_channels();
    all.iter().find(|c| c.id == channel).unwrap().name.clone()
}

/// A look at the task, over.
async fn looked(s: &Arc<Shared>, task: &str) {
    s.look_for_ends(Some(task));
    until("the look is over", || {
        !s.task_posts.ends.lock().unwrap().goes_on()
    })
    .await;
    assert!(s.task_threads.all().iter().all(|m| m.ended_ms.is_none()));
}

async fn closed(s: &Shared, fake: &FakeDiscord) {
    until("the channel is closed", || only_row(s).ended_ms.is_some()).await;
    let m = only_row(s);
    assert_eq!(m.kind, PlaceKind::Channel);
    assert!(name_of(fake, m.thread).starts_with('❌'));
}

/// Open in the list, its task over: closed at the start.
#[tokio::test]
async fn a_channel_whose_task_ended_untold_is_closed_at_the_start() {
    let (_dir, core, fake, s) = rig();
    let [task] = ended_tasks(&core, ["act_a"]).await;
    open_channel(&s, &core.work_view(&task).unwrap()).await;
    s.look_for_ends(None);
    closed(&s, &fake).await;
}

/// Discord refuses the close, and no place is left to hear that it is due again: the retry closes it by itself.
#[tokio::test]
async fn a_close_that_was_refused_is_made_by_its_retry_with_no_place_left() {
    let (_dir, core, fake, s) = rig();
    let [task] = ended_tasks(&core, ["act_a"]).await;
    let v = core.work_view(&task).unwrap();
    let channel = open_channel(&s, &v).await;
    fake.refuse_channels(true);
    s.look_for_ends(None);
    // Told once the first close was refused, just before its retry is set.
    let target = format!("discord:channel:{channel}");
    let refused = || {
        let said = core.outbox.open_for(&target);
        let text = |a| theseus_core::outbox::body_of(a)["text"].to_string();
        said.iter().any(|a| text(a).contains("Manage Roles"))
    };
    until("the close was refused", refused).await;
    fake.refuse_channels(false);
    let held = s.task_threads.next(&v, None, false);
    assert_eq!(held, Next::Nothing, "held for the retry");
    assert!(only_row(&s).ended_ms.is_none());
    for _ in 0..200 {
        if only_row(&s).ended_ms.is_some() {
            break;
        }
        tokio::time::pause();
        tokio::time::advance(Duration::from_secs(61)).await;
        tokio::time::resume();
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    closed(&s, &fake).await;
}

/// The first look meets the task while its channel is being made: it can do nothing, and the channel is closed as soon as
/// it is made, though the task's end was told before.
#[tokio::test]
async fn a_channel_made_after_its_task_ended_untold_is_closed() {
    let (_dir, core, fake, s) = rig();
    let [task] = ended_tasks(&core, ["act_a"]).await;
    let v = running(&core.work_view(&task).unwrap());
    let next = s.task_threads.next(&v, Some(Why::Long), true);
    assert_eq!(next, Next::Channel(Why::Long));
    looked(&s, &task).await;
    s.make_task_channel(parent(), v, Why::Long).await;
    closed(&s, &fake).await;
}

/// The same while a channel's place is brought back after a restart.
#[tokio::test]
async fn a_channel_whose_place_was_being_brought_back_is_closed() {
    let (_dir, core, fake, s) = rig();
    let [task] = ended_tasks(&core, ["act_a"]).await;
    let v = running(&core.work_view(&task).unwrap());
    open_channel(&s, &v).await;
    let Next::Revive(m) = s.task_threads.next(&v, None, true) else {
        panic!("its place does not run");
    };
    looked(&s, &task).await;
    s.revive_task_thread(parent(), m).await;
    closed(&s, &fake).await;
}

/// The same while a task leaves its thread for a channel.
#[tokio::test]
async fn a_task_that_was_leaving_its_thread_has_its_channel_closed() {
    let (_dir, core, fake, s) = rig();
    let [task] = ended_tasks(&core, ["act_a"]).await;
    let v = running(&core.work_view(&task).unwrap());
    let m = row(&v, 4_242, PlaceKind::Thread);
    s.task_threads.load(&core.store);
    s.task_threads.add(m.clone());
    let tx = tokio::sync::mpsc::unbounded_channel().0;
    s.task_threads.running(&m.session, tx);
    let next = s.task_threads.next(&v, Some(Why::Promoted), true);
    assert!(matches!(next, Next::Promote(..)), "{next:?}");
    looked(&s, &task).await;
    s.promote_task_thread(parent(), m, v, Why::Promoted).await;
    closed(&s, &fake).await;
}

/// A private place's task that is over, whose thread, or post, others can read now: its thread, open in the list yet.
async fn read_by_others(
    s: &Arc<Shared>,
    core: &Arc<theseus_core::Core>,
    in_a_forum: bool,
) -> (WorkView, u64) {
    let [task] = ended_tasks(core, ["act_a"]).await;
    let v = core.work_view(&task).unwrap();
    let made = s.guild_thread_create(42, "reef", "reef", AutoArchiveDuration::Day);
    let made = made.await.unwrap();
    s.task_threads.load(&core.store);
    s.task_threads.add(row(&v, made.0, PlaceKind::Thread));
    if in_a_forum {
        let guild = DEFAULT_GUILD.to_string();
        *s.task_posts.forums.lock().unwrap() = vec![Forum {
            channel: 42,
            guild: guild.clone(),
            private: false,
            default: false,
        }];
        s.task_posts.posts.lock().unwrap().push(Post {
            task,
            forum: 42,
            post: made.0,
            guild,
            created_ms: 1,
            ended_ms: None,
            link: None,
            bound: None,
            read_ms: None,
            archived_ms: None,
            origin: Some(Origin::alone()),
        });
    } else {
        core.bind_places(vec![theseus_core::places::BoundPlace {
            target: "discord:channel:42".into(),
            name: "reef".into(),
            private: false,
            ..Default::default()
        }]);
    }
    (v, made.0)
}

/// A private place's task worked in a thread, or in a post, that others can read now: its place is closed here, and the name
/// it has there does not say how it ended.
#[tokio::test]
async fn a_private_tasks_thread_in_a_channel_that_became_shared_is_not_renamed() {
    for in_a_forum in [false, true] {
        let (_dir, core, fake, s) = rig();
        let (_, thread) = read_by_others(&s, &core, in_a_forum).await;
        s.look_for_ends(None);
        until("its place is closed", || only_row(&s).ended_ms.is_some()).await;
        let t = fake.threads().into_iter().find(|t| t.id == thread);
        assert_eq!(t.unwrap().names.len(), 1, "forum: {in_a_forum}");
    }
}

/// His words there, before any look: the answer says where they went, and neither it nor the place's name says that the task is
/// over or how. Where the owner alone reads, it says so.
#[tokio::test]
async fn words_in_a_private_tasks_thread_that_others_read_are_answered_without_its_end() {
    for in_a_forum in [false, true] {
        let (_dir, core, fake, s) = rig();
        let (v, thread) = read_by_others(&s, &core, in_a_forum).await;
        let target = format!("discord:channel:{thread}");
        let to = Joined {
            task: v.id.clone(),
            session: v.session_id.clone().unwrap(),
            parent_session: "ses_talk".into(),
            title: "reef".into(),
        };
        let said = || -> Vec<String> {
            let all = core.kernel.outbox_actions().unwrap().into_iter();
            let args = all.map(|a| serde_json::to_string(&a).unwrap());
            args.filter(|a| a.contains("Your message")).collect()
        };
        let (over, _) = s.told_if_over(&to, &target, (Some(42), true)).await;
        assert!(over);
        let first = said();
        assert_eq!(first.len(), 1, "{first:?}");
        assert!(first[0].contains("sent to the conversation that started this task"));
        assert!(
            !first[0].contains("is over") && !first[0].contains("stopped"),
            "{first:?}"
        );
        assert!(only_row(&s).ended_ms.is_some(), "its place is closed");
        let t = fake.threads().into_iter().find(|t| t.id == thread);
        assert_eq!(t.unwrap().names.len(), 1, "forum: {in_a_forum}");
        assert!(!s.may_tell_end(&v.id, thread));

        if in_a_forum {
            s.task_posts.forums.lock().unwrap()[0].private = true;
            assert!(s.may_tell_end(&v.id, thread));
            s.told_if_over(&to, &target, (Some(42), true)).await;
            assert!(said()
                .iter()
                .any(|a| a.contains("This task is over: it was stopped")));
        }
    }
}

/// The same end told by a place that runs. A shared place's task ends in its thread as ever.
#[tokio::test]
async fn a_private_tasks_end_told_by_its_place_is_not_said_where_others_read() {
    for (in_a_forum, private) in [(false, true), (true, true), (false, false)] {
        let (_dir, core, fake, s) = rig();
        let (v, thread) = read_by_others(&s, &core, in_a_forum).await;
        s.task_threads.update(&v.id, |m| m.private = private);
        let Next::Finish(m, mark) = s.task_threads.next(&v, None, true) else {
            panic!("its end is not shown yet");
        };
        s.end_told(m, mark, v).await;
        assert!(only_row(&s).ended_ms.is_some(), "its place is closed");
        let t = fake.threads().into_iter().find(|t| t.id == thread).unwrap();
        let names = if private { 1 } else { 2 };
        assert_eq!(
            t.names.len(),
            names,
            "forum: {in_a_forum}, private: {private}"
        );
    }
}

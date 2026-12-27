//! A post whose task ended while nothing told the worker of it (`ended.rs`): brought to its end, never made.

use theseus_kernel::Opening;
use theseus_protocol::SessionKind;

use super::tests::{shared_over, worker_on, worker_over_the_fake, FORUM};
use super::{Post, Tag, Worker};
use crate::tests_gateway::Rig;

/// A task that ended in a store no work view of this binding tells of, under a parent that ended first.
async fn ended_child(r: &Rig) -> String {
    let k = &r.core.kernel;
    let talk = k
        .open_execution(
            "ses_talk",
            SessionKind::Conversation,
            Default::default(),
            Some(1_000_000),
            None,
        )
        .unwrap();
    let how = || Opening {
        start_at_ms: Some(theseus_protocol::now_unix_ms() + 3_600_000),
        ..Default::default()
    };
    let open = |parent: &str, call: &str| {
        let t = k.open_task_owned(parent, call, 1_000, how(), |_| Ok(vec![]));
        t.unwrap().task.id
    };
    let parent = open(&talk.id, "act_parent");
    let child = open(&parent, "act_child");
    k.cancel_execution(&parent, "test").unwrap();
    k.cancel_execution(&child, "test").unwrap();
    // These executions have no session's record, so only the board can give a view: it hears of them a moment later.
    let over = |id: &str| r.core.work_view(id).is_some_and(|v| v.state.ended());
    for _ in 0..1000 {
        if over(&child) {
            return child;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("the board never heard of the task's end");
}

/// The kept row of a post the last run made for `task`, saying it still waits.
async fn stale(r: &Rig, w: &mut Worker, task: &str) -> u64 {
    let mut v = r.core.work_view(task).unwrap();
    v.state = theseus_protocol::work::WorkState::NeedsYou;
    v.ended_at_ms = None;
    w.see(super::Seen {
        views: vec![v],
        private: true,
        guild: None,
        links: Default::default(),
        home: None,
        homed: Default::default(),
        parent: None,
    });
    w.drive().await;
    let rows = rows(w);
    assert_eq!((rows.len(), rows[0].ended_ms), (1, None));
    assert_eq!(tag(r, rows[0].post), Tag::NeedsYou.name());
    rows[0].post
}

fn rows(w: &Worker) -> Vec<Post> {
    w.shared.task_posts.posts.lock().unwrap().clone()
}

/// The name of the last tag the post was given.
fn tag(r: &Rig, post: u64) -> String {
    let t = r.fake.threads().into_iter().find(|t| t.id == post).unwrap();
    let id = t.tag_sets.last().unwrap()[0].clone();
    let tags = r.fake.forum_tags(FORUM);
    tags.into_iter().find(|t| t.id == id).unwrap().name
}

fn posts_made(r: &Rig) -> usize {
    let seen = r.fake.seen();
    (seen.iter())
        .filter(|s| s.method == "POST" && s.outcome == "thread")
        .count()
}

/// The daemon starts again on the store the last run left: the list is read, and what is open there looked at.
async fn restarted(r: &Rig) -> Worker {
    let shared = shared_over(r);
    shared.task_posts.load(&shared.core.store);
    shared.look_for_ends(None);
    for _ in 0..200 {
        if !shared.task_posts.ended.lock().unwrap().is_empty() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    worker_on(shared)
}

async fn passes(w: &mut Worker) {
    for _ in 0..8 {
        w.drive().await;
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    }
}

/// A post left saying "needs you" by an earlier run gets its end's tag, card and name at the start, and is closed in the
/// list; a second look finds nothing to do.
#[tokio::test]
async fn a_stale_post_gets_its_tasks_end_at_the_start_and_no_second_post() {
    let (r, mut w) = worker_over_the_fake().await;
    let task = ended_child(&r).await;
    let post = stale(&r, &mut w, &task).await;
    drop(w);
    let mut w = restarted(&r).await;
    w.drive().await;
    w.drive().await;
    assert_eq!(tag(&r, post), "stopped");
    let t = r.fake.threads().into_iter().find(|t| t.id == post).unwrap();
    assert!(t.names.last().unwrap().starts_with("❌ "), "{:?}", t.names);
    assert!(rows(&w)[0].ended_ms.is_some() && w.slots.is_empty());
    assert_eq!(posts_made(&r), 1, "the same post");
    let again = shared_over(&r);
    again.task_posts.load(&again.core.store);
    again.look_for_ends(None);
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    assert!(again.task_posts.ended.lock().unwrap().is_empty());
}

/// An end waits for the forum its post is in: the default one is found after the start.
#[tokio::test]
async fn an_end_waits_until_its_forum_stands() {
    let (r, mut w) = worker_over_the_fake().await;
    let task = ended_child(&r).await;
    let post = stale(&r, &mut w, &task).await;
    let mut w = restarted(&r).await;
    let forums = std::mem::take(&mut *w.shared.task_posts.forums.lock().unwrap());
    w.drive().await;
    assert_eq!(tag(&r, post), "needs you");
    *w.shared.task_posts.forums.lock().unwrap() = forums;
    w.drive().await;
    w.drive().await;
    assert_eq!(tag(&r, post), "stopped");
}

/// The owner deleted the stale post: its row goes, and none is made for the ended task.
#[tokio::test]
async fn a_stale_post_the_owner_deleted_is_not_made_again() {
    let (r, mut w) = worker_over_the_fake().await;
    let task = ended_child(&r).await;
    let post = stale(&r, &mut w, &task).await;
    r.fake.delete_thread(post);
    let mut w = restarted(&r).await;
    passes(&mut w).await;
    assert!(rows(&w).is_empty(), "{:?}", rows(&w));
    assert_eq!(posts_made(&r), 1, "none made again");
}

/// The place rule holds: a private task's end is shown on the post it has, and in no other forum.
#[tokio::test]
async fn an_end_is_shown_in_the_forum_its_post_is_in_and_in_no_other() {
    let (r, mut w) = worker_over_the_fake().await;
    let task = ended_child(&r).await;
    stale(&r, &mut w, &task).await;
    let mut w = restarted(&r).await;
    let shared_forum = super::Forum {
        channel: crate::tests_gateway::LAB,
        guild: theseus_sim::fake_discord::DEFAULT_GUILD.to_string(),
        private: false,
        default: false,
    };
    (w.shared.task_posts.forums.lock().unwrap()).push(shared_forum);
    passes(&mut w).await;
    assert_eq!(posts_made(&r), 1);
    assert!(rows(&w).iter().all(|p| p.forum == FORUM));
}

/// A task of a shared place has two posts, the private forum's and the shared one's: both come to the end, whichever is
/// listed first, and no third is made.
#[tokio::test]
async fn both_posts_of_a_shared_task_get_its_end() {
    use crate::tests_gateway::LAB;
    let (r, mut w) = worker_over_the_fake().await;
    r.fake.set_forum(LAB);
    let shared_forum = || super::Forum {
        channel: LAB,
        guild: theseus_sim::fake_discord::DEFAULT_GUILD.to_string(),
        private: false,
        default: false,
    };
    (w.shared.task_posts.forums.lock().unwrap()).push(shared_forum());
    let task = ended_child(&r).await;
    let mut v = r.core.work_view(&task).unwrap();
    v.state = theseus_protocol::work::WorkState::NeedsYou;
    v.ended_at_ms = None;
    w.see(super::Seen {
        views: vec![v],
        private: false,
        guild: Some(theseus_sim::fake_discord::DEFAULT_GUILD.to_string()),
        links: Default::default(),
        home: None,
        homed: Default::default(),
        parent: None,
    });
    passes(&mut w).await;
    let made = rows(&w);
    assert_eq!(made.len(), 2, "{made:?}");
    assert_eq!(made[0].forum, FORUM, "the private one is listed first");
    let mut w = restarted(&r).await;
    (w.shared.task_posts.forums.lock().unwrap()).push(shared_forum());
    passes(&mut w).await;
    let after = rows(&w);
    assert!(after.iter().all(|p| p.ended_ms.is_some()), "{after:?}");
    assert_eq!((after.len(), posts_made(&r)), (2, 2));
}

/// A channel made for a task that has ended since, open in the list, and no place that tells of the task.
async fn channel_untold(r: &Rig) -> (std::sync::Arc<crate::runtime::Shared>, String) {
    use crate::runtime::threads::{Made, PlaceKind};
    let task = ended_child(r).await;
    let v = r.core.work_view(&task).unwrap();
    let shared = shared_over(r);
    let guild = theseus_sim::fake_discord::DEFAULT_GUILD;
    let channel = shared.task_channel_create(guild, "reef", &v).await.unwrap();
    shared.task_threads.load(&shared.core.store);
    shared.task_threads.add(Made {
        task: task.clone(),
        session: v.session_id.unwrap(),
        thread: channel,
        kind: PlaceKind::Channel,
        parent: 1,
        parent_session: "ses_talk".into(),
        name: "reef".into(),
        guild: Some(guild),
        private: true,
        ceiling: None,
        created_ms: 1,
        ended_ms: None,
    });
    (shared, task)
}

async fn closed(shared: &crate::runtime::Shared) -> bool {
    for _ in 0..500 {
        let made = shared.task_threads.all().remove(0);
        if made.ended_ms.is_some() {
            return made.name.starts_with('❌');
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    false
}

/// A task's own channel has the same gap and the same repair: open in the list, its task over, it is closed at the start.
#[tokio::test]
async fn a_channel_whose_task_ended_untold_is_closed_at_the_start() {
    let (r, _w) = worker_over_the_fake().await;
    let (shared, _) = channel_untold(&r).await;
    shared.look_for_ends(None);
    assert!(closed(&shared).await, "{:?}", shared.task_threads.all());
}

/// Discord refuses the close the first time: the try after the wait closes it, with no place to tell of the task.
#[tokio::test]
async fn an_untold_channel_whose_close_was_refused_is_closed_by_the_next_try() {
    let (r, _w) = worker_over_the_fake().await;
    let (shared, task) = channel_untold(&r).await;
    r.fake.refuse_channels(true);
    let v = r.core.work_view(&task).unwrap();
    let crate::runtime::threads::Next::Finish(m, mark) = shared.task_threads.next(&v, None, false)
    else {
        panic!("its end is not shown yet");
    };
    shared.finish_task_thread(m, mark, v).await;
    assert!(shared.task_threads.all()[0].ended_ms.is_none(), "refused");
    r.fake.refuse_channels(false);
    shared.close_again(&task);
    assert!(closed(&shared).await, "{:?}", shared.task_threads.all());
}

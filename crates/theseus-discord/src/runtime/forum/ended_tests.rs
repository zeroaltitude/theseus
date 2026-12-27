//! A post whose task ended while nothing told the worker of it (`ended.rs`): brought to its end where its task's place may
//! be read, and never made. The threads and channels are `ended_rows_tests.rs`'s.
//!
//! A test that says a post was left alone waits for a beacon: another task's post that is brought to its end by a look asked
//! for later (`beacon`). Looks go one after the other, and so does what they tell the worker, so by then it was passed over.

use std::sync::Arc;
use std::time::Duration;

use serde_json::json;
use theseus_core::Core;
use theseus_kernel::Opening;
use theseus_protocol::SessionKind;
use theseus_sim::fake_discord::{FakeDiscord, FakeThread, DEFAULT_GUILD};

use super::tests::{shared_over, worker_on, worker_over_the_fake, FORUM};
use super::{Forum, Post, Tag, Worker, OPEN_KEY};
use crate::bindings::Bindings;
use crate::runtime::Shared;
use crate::tests_gateway::Rig;

/// A second forum of the guild.
pub(super) const PIER: u64 = 900_000_000_000_000_031;

/// Wait for `f`, which must come true.
pub(super) async fn until(what: &str, f: impl Fn() -> bool) {
    for _ in 0..6_000 {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("timed out: {what}");
}

/// Tasks that ended in the store, one for each call, under a parent that ended first; the work views say so.
pub(super) async fn ended_tasks<const N: usize>(core: &Arc<Core>, calls: [&str; N]) -> [String; N] {
    core.push.ensure(core).await.unwrap();
    let k = &core.kernel;
    let talk = k
        .open_execution(
            "ses_talk",
            SessionKind::Conversation,
            Default::default(),
            Some(1_000_000),
            None,
        )
        .unwrap();
    let open = |parent: &str, call: &str, usd: u64| {
        let how = Opening {
            start_at_ms: Some(theseus_protocol::now_unix_ms() + 3_600_000),
            ..Default::default()
        };
        let t = k.open_task_owned(parent, call, usd, how, |_| Ok(vec![]));
        t.unwrap().task.id
    };
    let parent = open(&talk.id, "act_parent", 100_000);
    let tasks = calls.map(|c| open(&parent, c, 1_000));
    k.cancel_execution(&parent, "test").unwrap();
    for t in &tasks {
        k.cancel_execution(t, "test").unwrap();
        let over = || core.work_view(t).is_some_and(|v| v.state.ended());
        until("the task's end is on the board", over).await;
        // As a task's start writes it, so that a later process finds the execution by its session.
        let e = k.execution(t).unwrap().unwrap();
        let kind = SessionKind::Conversation;
        let mut rec =
            theseus_core::session::SessionRecord::with_id(e.session_id.clone(), kind, None);
        rec.execution_id = Some(e.id);
        core.store.put_session(&e.session_id, &rec).unwrap();
    }
    tasks
}

fn forum(channel: u64, private: bool) -> Forum {
    Forum {
        channel,
        guild: DEFAULT_GUILD.to_string(),
        private,
        default: false,
    }
}

/// The task `task` told as still waiting, from a private place or from a shared one of the guild.
fn waits(core: &Core, task: &str, private: bool) -> super::Seen {
    let mut v = core.work_view(task).unwrap();
    v.state = theseus_protocol::work::WorkState::NeedsYou;
    v.ended_at_ms = None;
    super::Seen {
        views: vec![v],
        private,
        guild: Some(DEFAULT_GUILD.to_string()),
        links: [(task.to_string(), LINK.to_string())].into(),
        home: None,
        homed: Default::default(),
        parent: None,
    }
}

/// Where the tasks work, as their cards link it.
const LINK: &str = "https://discord.com/channels/1/2";

/// An earlier run, with `forums`: each task (and whether its place is private) was told as waiting, and got its posts.
async fn earlier_run(r: &Rig, forums: &[Forum], tasks: &[(&str, bool)]) {
    r.fake.set_forum(PIER);
    let shared = shared_over(r);
    *shared.task_posts.forums.lock().unwrap() = forums.to_vec();
    let mut w = worker_on(shared);
    for (task, private) in tasks {
        w.see(waits(&r.core, task, *private));
        w.drive().await;
    }
}

/// The posts as the store keeps them.
fn kept(core: &Core) -> Vec<serde_json::Value> {
    core.store.get_meta(OPEN_KEY).unwrap().unwrap_or_default()
}

/// The rows as a build before this one wrote them: whose the task is, is not said.
fn forget_origins(core: &Core) {
    let mut rows = kept(core);
    for p in &mut rows {
        p.as_object_mut().unwrap().remove("origin");
    }
    core.store.put_meta(OPEN_KEY, &rows).unwrap();
}

/// The bindings file, with these forums.
fn binds(forums: &[Forum]) -> Bindings {
    let mut t = format!("guild_id = \"{DEFAULT_GUILD}\"\n[[dm]]\nuser = \"100000000000000007\"\n");
    for f in forums {
        t.push_str(&format!(
            "[[channel]]\nid = \"{}\"\nkind = \"forum\"\nusers = [\"100000000000000007\"]\nprivate = {}\n",
            f.channel, f.private
        ));
    }
    Bindings::parse(&t).unwrap()
}

/// The daemon starts on the store the last run left: the list is read, the worker runs, what is open is looked at.
fn start_on(shared: &Arc<Shared>, forums: &[Forum]) {
    shared.start_task_forums(&binds(forums));
    shared.look_for_ends(None);
}

fn started(r: &Rig, forums: &[Forum]) -> Arc<Shared> {
    let shared = shared_over(r);
    start_on(&shared, forums);
    shared
}

/// Every look asked for so far is over, and the worker did what it said: two beacons, the second asked for after the first
/// is lit, each a task whose post is in a forum of the owner's alone.
async fn beacon(shared: &Arc<Shared>, beacons: &[String]) {
    for task in beacons {
        shared.look_for_ends(Some(task));
        until("the beacon", || {
            let posts = shared.task_posts.posts.lock().unwrap();
            posts
                .iter()
                .any(|p| p.task == *task && p.ended_ms.is_some())
        })
        .await;
    }
}

/// The post of `task` in `forum`, as Discord has it.
fn post(shared: &Shared, fake: &FakeDiscord, task: &str, forum: u64) -> FakeThread {
    let id = {
        let posts = shared.task_posts.posts.lock().unwrap();
        let p = posts.iter().find(|p| p.task == task && p.forum == forum);
        p.expect("a row").post
    };
    fake.threads().into_iter().find(|t| t.id == id).unwrap()
}

/// The name of the last tag of the post, of the names it had, the last, and its card.
fn face(fake: &FakeDiscord, t: &FakeThread) -> (String, String, String) {
    let id = t.tag_sets.last().unwrap()[0].clone();
    let tags = fake.forum_tags(t.parent);
    let tag = tags.into_iter().find(|t| t.id == id).unwrap().name;
    let card = fake.messages(t.id)[0].components_json.to_string();
    (tag, t.names.last().unwrap().clone(), card)
}

fn made_in(fake: &FakeDiscord, forum: u64) -> usize {
    let all = fake.threads().into_iter();
    all.filter(|t| t.parent == forum).count()
}

/// The post says the end: its tag, its name, its card, and its row.
fn says_the_end(shared: &Shared, fake: &FakeDiscord, task: &str, forum: u64) -> bool {
    let (tag, name, _) = face(fake, &post(shared, fake, task, forum));
    let posts = shared.task_posts.posts.lock().unwrap();
    let row = posts.iter().find(|p| p.task == task && p.forum == forum);
    tag == Tag::Stopped.name() && name.starts_with("❌ ") && row.unwrap().ended_ms.is_some()
}

/// A post left saying "needs you" by an earlier run gets its end's tag, card and name at the start, and is closed in the
/// list: the same post, whether its row says whose the task is or is from before that was kept. A later look writes nothing.
#[tokio::test]
async fn a_stale_post_gets_its_tasks_end_at_the_start_and_no_second_post() {
    for legacy in [false, true] {
        let (r, _) = worker_over_the_fake().await;
        let forums = [forum(FORUM, true)];
        let [task, b1, b2] = ended_tasks(&r.core, ["act_a", "act_b", "act_c"]).await;
        let told = [(&*task, true), (&*b1, true), (&*b2, true)];
        earlier_run(&r, &forums, &told).await;
        if legacy {
            forget_origins(&r.core);
        }
        let s = shared_over(&r);
        s.task_posts.load(&r.core.store);
        let (tag, name, card) = face(&r.fake, &post(&s, &r.fake, &task, FORUM));
        assert_eq!(tag, "needs you");
        assert!(!name.starts_with('❌') && card.contains(LINK), "{card}");
        let s = started(&r, &forums);
        until("the end", || says_the_end(&s, &r.fake, &task, FORUM)).await;
        let after = post(&s, &r.fake, &task, FORUM);
        assert_ne!(face(&r.fake, &after).2, card, "the card says the end");
        s.look_for_ends(None);
        beacon(&s, &[b1, b2]).await;
        let again = post(&s, &r.fake, &task, FORUM);
        assert_eq!((again.names, again.tag_sets), (after.names, after.tag_sets));
        assert_eq!(made_in(&r.fake, FORUM), 3, "the same posts");
    }
}

/// An execution this process never held, read from the store alone: the daemon that ran it is gone.
#[tokio::test]
async fn a_task_that_ended_in_an_earlier_process_is_read_from_the_store() {
    let dir = tempfile::tempdir().unwrap();
    let fake = FakeDiscord::start();
    let guild = theseus_sim::fake_discord::Guild::new(DEFAULT_GUILD, (7, "keeper"));
    fake.set_guild(guild.channel(FORUM, "tasks"));
    fake.set_forum(FORUM);
    let core = || {
        let secrets = theseus_core::secrets::SecretBoard::empty();
        crate::runtime::tests::core_with(dir.path(), secrets, |c| {
            c.discord.rest_proxy = Some(fake.addr.clone());
        })
    };
    let earlier = async {
        let first = core();
        let [task] = ended_tasks(&first, ["act_a"]).await;
        let shared = crate::runtime::shared_for_tests(&first);
        *shared.task_posts.forums.lock().unwrap() = vec![forum(FORUM, true)];
        let mut w = worker_on(shared);
        w.see(waits(&first, &task, true));
        w.drive().await;
        first.push.stop();
        (task, Arc::downgrade(&first))
    };
    // A runtime of its own: what the first process left running goes with it.
    let mut rt = tokio::runtime::Builder::new_current_thread();
    let (task, gone) = std::thread::scope(|s| {
        s.spawn(|| rt.enable_all().build().unwrap().block_on(earlier))
            .join()
            .unwrap()
    });
    assert_eq!(gone.strong_count(), 0, "the first process is gone");
    let second = core();
    let s = crate::runtime::shared_for_tests(&second);
    start_on(&s, &[forum(FORUM, true)]);
    assert!(!second.push.seeded(), "no board holds it");
    until("the end", || says_the_end(&s, &fake, &task, FORUM)).await;
}

/// An end waits for the forum its post is in, and is shown as soon as the bindings bind that again; nothing is held for it
/// meanwhile.
#[tokio::test]
async fn an_end_is_shown_once_its_forum_stands_again() {
    let (r, _) = worker_over_the_fake().await;
    let both = [forum(FORUM, true), forum(PIER, true)];
    let [task, b1, b2] = ended_tasks(&r.core, ["act_a", "act_b", "act_c"]).await;
    earlier_run(&r, &both[..1], &[(&task, true)]).await;
    earlier_run_more(&r, &both[1..], &[(&b1, true), (&b2, true)]).await;
    let s = started(&r, &both[1..]);
    beacon(&s, &[b1, b2]).await;
    let stale = post(&s, &r.fake, &task, FORUM);
    assert_eq!(face(&r.fake, &stale).0, "needs you");
    s.task_posts.set_forums(&binds(&both));
    until("the end", || says_the_end(&s, &r.fake, &task, FORUM)).await;
    assert_eq!(made_in(&r.fake, FORUM), 1);
}

/// `earlier_run`, on the list an earlier one left.
async fn earlier_run_more(r: &Rig, forums: &[Forum], tasks: &[(&str, bool)]) {
    let had = kept(&r.core);
    earlier_run(r, forums, tasks).await;
    let mut all = had;
    all.extend(kept(&r.core));
    r.core.store.put_meta(OPEN_KEY, &all).unwrap();
}

/// The owner deleted the stale post: its row goes, and none is made for the ended task.
#[tokio::test]
async fn a_stale_post_the_owner_deleted_is_not_made_again() {
    let (r, _) = worker_over_the_fake().await;
    let forums = [forum(FORUM, true)];
    let [task, b1, b2] = ended_tasks(&r.core, ["act_a", "act_b", "act_c"]).await;
    let told = [(&*task, true), (&*b1, true), (&*b2, true)];
    earlier_run(&r, &forums, &told).await;
    let row = |p: &serde_json::Value| p["task"] == json!(task);
    let gone = kept(&r.core).iter().find(|p| row(p)).unwrap()["post"].as_u64();
    r.fake.delete_thread(gone.unwrap());
    let s = started(&r, &forums);
    until("its row goes", || !kept(&r.core).iter().any(row)).await;
    s.look_for_ends(None);
    beacon(&s, &[b1, b2]).await;
    assert_eq!(made_in(&r.fake, FORUM), 2, "none made again");
}

/// A private task's post is in a forum that was the owner's alone and is shared at the next start: the end is not written
/// there, neither card nor tag nor name, and its row stays open, so that it is shown once the forum is private again. The
/// same for a row that does not say whose the task is.
#[tokio::test]
async fn a_private_tasks_end_is_not_shown_in_a_forum_that_became_shared() {
    for legacy in [false, true] {
        let (r, _) = worker_over_the_fake().await;
        let was = [forum(FORUM, true), forum(PIER, true)];
        let now = [forum(FORUM, false), forum(PIER, true)];
        let [task, b1, b2] = ended_tasks(&r.core, ["act_a", "act_b", "act_c"]).await;
        earlier_run(&r, &was[..1], &[(&task, true)]).await;
        earlier_run_more(&r, &was[1..], &[(&b1, true), (&b2, true)]).await;
        if legacy {
            forget_origins(&r.core);
        }
        let s = shared_over(&r);
        s.task_posts.load(&r.core.store);
        let before = post(&s, &r.fake, &task, FORUM);
        let card = face(&r.fake, &before).2;
        let s = started(&r, &now);
        beacon(&s, &[b1, b2]).await;
        let after = post(&s, &r.fake, &task, FORUM);
        assert_eq!(after.names, before.names, "legacy: {legacy}");
        assert_eq!(after.tag_sets, before.tag_sets, "legacy: {legacy}");
        assert_eq!(face(&r.fake, &after).2, card, "legacy: {legacy}");
        s.task_posts.set_forums(&binds(&was));
        until("the end", || says_the_end(&s, &r.fake, &task, FORUM)).await;
    }
}

/// A task with a post in a private forum and one in a shared, whichever is listed first. A shared place's ends on both. A
/// private place's, whose second forum was private then, ends on the one that still is, and the other is left alone.
#[tokio::test]
async fn each_post_of_a_task_is_judged_by_itself_in_either_order() {
    for turned in [false, true] {
        let (r, _) = worker_over_the_fake().await;
        let was = [forum(FORUM, true), forum(PIER, true)];
        let now = [forum(FORUM, true), forum(PIER, false)];
        let [ours, theirs, b1, b2] =
            ended_tasks(&r.core, ["act_a", "act_b", "act_c", "act_d"]).await;
        earlier_run(&r, &was, &[(&ours, true)]).await;
        earlier_run_more(&r, &now, &[(&theirs, false)]).await;
        earlier_run_more(&r, &was[..1], &[(&b1, true), (&b2, true)]).await;
        if turned {
            let mut rows = kept(&r.core);
            rows.reverse();
            r.core.store.put_meta(OPEN_KEY, &rows).unwrap();
        }
        let s = started(&r, &now);
        for (task, forum) in [(&theirs, FORUM), (&theirs, PIER), (&ours, FORUM)] {
            until("the end", || says_the_end(&s, &r.fake, task, forum)).await;
        }
        beacon(&s, &[b1, b2]).await;
        let left = post(&s, &r.fake, &ours, PIER);
        assert_eq!(face(&r.fake, &left).0, "needs you", "turned: {turned}");
        assert_eq!((left.names.len(), left.tag_sets.len()), (1, 1));
        assert_eq!(made_in(&r.fake, PIER), 2, "none made");
    }
}

/// A task begun and over since the binding began is owed a post where a place tells of it, but the repair is no such place:
/// a forum that would take the task and has no post of it gets none.
#[tokio::test]
async fn a_forum_with_no_post_of_the_task_gets_none() {
    let (r, _) = worker_over_the_fake().await;
    let both = [forum(FORUM, true), forum(PIER, true)];
    let s = shared_over(&r);
    s.task_threads.since();
    let [task, b1, b2] = ended_tasks(&r.core, ["act_a", "act_b", "act_c"]).await;
    let v = r.core.work_view(&task).unwrap();
    assert!(s.task_threads.owed(&v), "a place that told of it would");
    let told = [(&*task, true), (&*b1, true), (&*b2, true)];
    earlier_run(&r, &both[..1], &told).await;
    start_on(&s, &both);
    until("the end", || says_the_end(&s, &r.fake, &task, FORUM)).await;
    beacon(&s, &[b1, b2]).await;
    assert_eq!(made_in(&r.fake, PIER), 0);
}

fn hand_over(w: &mut Worker, task: &str) {
    let v = w.shared.core.work_view(task).unwrap();
    w.over(v);
}

/// The same when a place told the worker of the task earlier in this run: what it said is no leave to make a post now.
#[tokio::test]
async fn a_task_a_place_told_of_before_gets_no_new_post_either() {
    let (r, mut w) = worker_over_the_fake().await;
    r.fake.set_forum(PIER);
    w.shared.task_threads.since();
    let [task] = ended_tasks(&r.core, ["act_a"]).await;
    w.see(waits(&r.core, &task, true));
    w.drive().await;
    (w.shared.task_posts.forums.lock().unwrap()).push(forum(PIER, true));
    hand_over(&mut w, &task);
    w.drive().await;
    assert!(says_the_end(&w.shared, &r.fake, &task, FORUM));
    assert_eq!(made_in(&r.fake, PIER), 0);
    assert!(w.entries.is_empty() && w.over.is_empty() && w.slots.is_empty());
}

/// A place that told of the task as shared and then as private: the later word is kept with the post.
#[tokio::test]
async fn a_place_that_became_private_makes_its_posts_private() {
    let (r, mut w) = worker_over_the_fake().await;
    let origin = |w: &Worker| -> Post { w.shared.task_posts.posts.lock().unwrap()[0].clone() };
    let [task] = ended_tasks(&r.core, ["act_a"]).await;
    w.see(waits(&r.core, &task, false));
    w.drive().await;
    assert!(origin(&w).may_show(&forum(FORUM, false)));
    let elsewhere = Forum {
        guild: "900000000000000009".into(),
        ..forum(FORUM, false)
    };
    assert!(!origin(&w).may_show(&elsewhere), "another guild's");
    w.see(waits(&r.core, &task, true));
    assert!(!origin(&w).may_show(&forum(FORUM, false)));
    w.see(waits(&r.core, &task, false));
    assert!(!origin(&w).may_show(&forum(FORUM, false)), "kept");
    assert_eq!(kept(&r.core)[0]["origin"]["private"], json!(true));
}

/// The place and the forum became shared after the post was made for a private task: the place tells of the task again,
/// and nothing of it is written in the forum, by the slot at hand or by one a start takes up; no other forum that others
/// read gets a post of it either. The owner's own forum goes on.
#[tokio::test]
async fn a_private_tasks_post_is_not_written_where_others_read_now() {
    let (r, mut w) = worker_over_the_fake().await;
    r.fake.set_forum(PIER);
    let [task] = ended_tasks(&r.core, ["act_a"]).await;
    let stand = |w: &Worker, forums: &[Forum]| {
        *w.shared.task_posts.forums.lock().unwrap() = forums.to_vec();
    };
    w.see(waits(&r.core, &task, true));
    w.drive().await;
    let now = |w: &Worker| face(&r.fake, &post(&w.shared, &r.fake, &task, FORUM));
    let was = now(&w);
    let told_over = |w: &mut Worker| {
        let mut s = waits(&r.core, &task, false);
        s.views = vec![r.core.work_view(&task).unwrap()];
        w.see(s);
    };
    let shared = [forum(FORUM, false), forum(PIER, false)];
    stand(&w, &shared);
    told_over(&mut w);
    let writes = r.fake.seen().len();
    w.drive().await;
    let mut again = worker_on(shared_over(&r));
    again.shared.task_posts.load(&r.core.store);
    stand(&again, &shared);
    told_over(&mut again);
    again.drive().await;
    again.drive().await;
    let since: Vec<_> = r.fake.seen().split_off(writes);
    assert!(since.iter().all(|s| s.method == "GET"), "{since:?}");
    assert_eq!((now(&again), made_in(&r.fake, PIER)), (was, 0));
    assert!(again.slots.is_empty() && again.entries.is_empty());

    stand(&again, &[forum(FORUM, true)]);
    told_over(&mut again);
    again.drive().await;
    again.drive().await;
    assert!(says_the_end(&again.shared, &r.fake, &task, FORUM));
}

/// Nothing is held for a post whose forum does not stand, and what is asked while a look goes on is one more look.
#[tokio::test]
async fn nothing_is_held_for_a_forum_that_is_gone_and_looks_are_one() {
    let (r, mut w) = worker_over_the_fake().await;
    let [task] = ended_tasks(&r.core, ["act_a"]).await;
    w.see(waits(&r.core, &task, true));
    w.drive().await;
    w.shared.task_posts.forums.lock().unwrap().clear();
    hand_over(&mut w, &task);
    w.drive().await;
    assert!(w.over.is_empty() && w.slots.is_empty() && w.entries.is_empty());
    let mut l = super::ended::Looks::default();
    for _ in 0..3 {
        l.ask(Some("exe_a"));
    }
    assert_eq!(l.waiting(), (false, 1));
    for only in [None, Some("exe_b"), None] {
        l.ask(only);
    }
    assert_eq!(l.waiting(), (true, 0));
    assert!(l.next().is_some() && l.next().is_none());
}

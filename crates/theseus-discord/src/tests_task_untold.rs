//! A task's post reaches the task's end whoever is left to tell of it, end to end on the rig of `tests_default_forum.rs`.
//! The worker's side alone is `runtime/forum/ended_tests.rs`, and the board's `push/work/tests_keep.rs` in theseus-core.

use theseus_core::provider::Scripted;
use theseus_kernel::Opening;

use crate::tests_default_forum::{bindings, forum_up, last_name, last_tags, posts, rig, tag_id};
use crate::tests_gateway::{Rig, ANA, ANA_DM};
use crate::tests_task_threads::{gate, open_gate, replied, start, until, ASK, REEF};

/// The post of the task whose id ends in `short`.
fn post_of(r: &Rig, forum: u64, task: &str) -> Option<u64> {
    let tail = &task[task.len() - 6..];
    let named = |n: &String| n.contains(tail);
    let all = posts(r, forum).into_iter();
    let mut of: Vec<u64> = all
        .filter(|p| p.names.iter().any(named))
        .map(|p| p.id)
        .collect();
    assert!(of.len() < 2, "one post a task: {of:?}");
    of.pop()
}

/// A task under `parent` that sleeps until next year, so that nothing runs it.
fn asleep(r: &Rig, parent: &str, call: &str) -> String {
    let how = Opening {
        start_at_ms: Some(theseus_protocol::now_unix_ms() + 365 * 24 * 3_600_000),
        ..Default::default()
    };
    let open = (r.core.kernel).open_task_owned(parent, call, 1_000, how, |_| Ok(vec![]));
    open.unwrap().task.id
}

/// The conversation that began the task gave its place to another (`/new`) while the task worked: its post, which is the
/// task's place too, still takes the end's name and tag.
#[tokio::test]
async fn a_task_whose_conversation_left_its_place_still_ends_on_its_post() {
    let r = rig(
        vec![
            start(&[REEF]),
            Scripted::text("Started."),
            Scripted::text("A new day."),
        ],
        |dir| vec![(REEF, vec![gate(dir), Scripted::text("Reef charted.")])],
        &bindings(true, ""),
        |_| {},
        |_| {},
    )
    .await;
    r.say((ANA, "ana"), None, ASK);
    let forum = forum_up(&r).await;
    replied(&r, ANA_DM, "Started.").await;
    until(&r, "the task's post", || !posts(&r, forum).is_empty()).await;
    let post = posts(&r, forum)[0].id;
    r.say((ANA, "ana"), None, "/new");
    until(&r, "a fresh conversation", || {
        let said = |m: &theseus_sim::fake_discord::Msg| {
            m.content.contains("A fresh conversation starts here")
        };
        r.posted(ANA_DM).iter().any(said)
    })
    .await;
    r.say((ANA, "ana"), None, "Good morning");
    // The new conversation takes the place, and the watch is read for it, before its first turn runs (`Place::adopt`): once
    // that turn has answered, no place tells of the old one's task.
    replied(&r, ANA_DM, "A new day.").await;
    open_gate(&r);
    until(&r, "the end's name", || {
        last_name(&r, post).starts_with("✅ ")
    })
    .await;
    let done = [tag_id(&r, forum, "done")];
    until(&r, "the end's tag", || last_tags(&r, post) == done).await;
    assert_eq!(posts(&r, forum).len(), 1, "{:#?}", posts(&r, forum));
}

/// A task's own tasks: the first ends while its parent lives, the next soon after the parent ended, the last long after it,
/// with fifty others ended since. Each has the one post, and it says the end.
#[tokio::test]
async fn a_child_ends_on_its_post_under_a_live_parent_and_long_after_an_ended_one() {
    let r = rig(
        vec![Scripted::text("Hello.")],
        |_| vec![],
        &bindings(true, ""),
        |_| {},
        |_| {},
    )
    .await;
    let forum = forum_up(&r).await;
    r.say((ANA, "ana"), None, "Good morning");
    replied(&r, ANA_DM, "Hello.").await;
    let target = format!("dm:{ANA}");
    let talk = r.core.outbox.place_session(&target).unwrap().unwrap();
    let rec = r
        .core
        .store
        .get_session::<theseus_core::session::SessionRecord>(&talk);
    let talk = rec.unwrap().unwrap().execution_id.unwrap();
    let parent = asleep(&r, &talk, "act_parent");
    let [first, next, last] =
        ["act_first", "act_next", "act_last"].map(|call| asleep(&r, &parent, call));
    until(&r, "four posts", || {
        [&parent, &first, &next, &last].map(|t| post_of(&r, forum, t).is_some()) == [true; 4]
    })
    .await;
    let end = |task: &str| drop(r.core.kernel.cancel_execution(task, "test").unwrap());
    let said = |task: &str| {
        let post = post_of(&r, forum, task).unwrap();
        last_name(&r, post).starts_with("❌ ")
            && last_tags(&r, post) == [tag_id(&r, forum, "stopped")]
    };
    end(&first);
    until(&r, "the first child's end", || said(&first)).await;
    end(&parent);
    until(&r, "the parent's end", || said(&parent)).await;
    end(&next);
    until(&r, "the next child's end", || said(&next)).await;
    assert!(!said(&last), "it waits yet");
    for n in 0..55 {
        end(&asleep(&r, &talk, &format!("act_other{n}")));
    }
    end(&last);
    until(&r, "the last child's end", || said(&last)).await;
}

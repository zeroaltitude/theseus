//! A task's end reaches what it left open here though no place tells of it. A child of `forum`.
//!
//! The worker and the task threads hear of a task from the place of the conversation at the top of its tree. That place may
//! have gone on to another conversation (`/new`) or be bound no more, and a watch read again brings only the newest ended
//! tasks: the post then said "needs you" for good, and the task's own channel was never closed.
//!
//! - **When it looks.** After each read of the watch (`tasks::ask`: at the start, when the places change, after a lost
//!   stream) at every task with an open post, thread or channel, and at one task as the daemon says its execution ended.
//! - **A task a place still tells of is left to it** (`Shared::is_told`): this is only for the others.
//! - **Nothing is made.** Only a listed open post is brought to its end, by the one worker at its own paces, in the forum it
//!   stands in, so the place rule that let it in there holds. One the owner deleted is found gone and stays gone.

use std::collections::HashSet;
use std::sync::Arc;

use theseus_protocol::work::WorkView;
use theseus_protocol::ExecutionView;

use super::{is_item_id, Entry, Forum, Post, Worker};
use crate::runtime::threads::{Made, Next};
use crate::runtime::Shared;

/// Whether `p` is a task's post whose last state is not shown yet (a scheduled item's is `sched.rs`'s).
fn open(p: &Post) -> bool {
    p.ended_ms.is_none() && !is_item_id(&p.task)
}

impl Shared {
    /// The tasks with a post, a thread or a channel here that has not shown their end.
    fn open_tasks(&self) -> HashSet<String> {
        self.task_threads.load(&self.core.store);
        let posts = self.task_posts.posts.lock().unwrap();
        let mut ids: HashSet<String> = (posts.iter().filter(|p| open(p)))
            .map(|p| p.task.clone())
            .collect();
        drop(posts);
        let made = self.task_threads.all().into_iter();
        ids.extend(made.filter(|m| m.ended_ms.is_none()).map(|m| m.task));
        ids
    }

    /// Whether the task has a post, a thread or a channel here that has not shown its end.
    fn is_open(&self, task: &str) -> bool {
        let posts = self.task_posts.posts.lock().unwrap();
        let post = posts.iter().any(|p| p.task == task && open(p));
        drop(posts);
        post || self.task_threads.is_open(task)
    }

    /// Whether a place that runs here tells of the task.
    fn is_told(&self, task: &str) -> bool {
        let over = self.tasks.sessions_over(task);
        let r = self.routes.lock().unwrap();
        over.iter().any(|s| r.by_session.contains_key(s))
    }

    /// The daemon says an execution changed: one that ended is looked at.
    pub(in crate::runtime) fn heard_end(self: &Arc<Self>, x: &ExecutionView) {
        if matches!(x.state.as_str(), "complete" | "failed" | "cancelled") {
            self.look_for_ends(Some(&x.execution_id));
        }
    }

    /// Look at the open tasks no place tells of (or at `only` of them): what ended is shown.
    pub(in crate::runtime) fn look_for_ends(self: &Arc<Self>, only: Option<&str>) {
        // One task's end is asked about at every end: it is looked up, and the lists are not gone through.
        let mut ids = match only {
            Some(id) => self
                .is_open(id)
                .then(|| id.to_string())
                .into_iter()
                .collect(),
            None => self.open_tasks(),
        };
        ids.retain(|id| !self.is_told(id));
        if ids.is_empty() {
            return;
        }
        let s = self.clone();
        tokio::spawn(async move {
            for id in ids {
                let v = theseus_store::blocking(|| s.core.work_view(&id));
                if let Some(v) = v.filter(|v| v.state.ended()) {
                    s.show_end(v).await;
                }
            }
        });
    }

    /// The task `v` is over: its post is the worker's, its thread or channel closed as a place would.
    async fn show_end(self: &Arc<Self>, v: WorkView) {
        let (id, over) = (v.id.clone(), v.clone());
        self.task_posts.ended.lock().unwrap().insert(id, over);
        self.task_posts.nudge();
        if let Next::Finish(m, mark) = self.task_threads.next(&v, None, false) {
            self.finish_task_thread(m, mark, v).await;
        }
    }
}

impl Worker {
    /// The ended tasks handed over, each taken up once a forum its open post is in stands.
    pub(super) fn take_ended(&mut self, forums: &[Forum]) {
        let shared = self.shared.clone();
        let mut ended = shared.task_posts.ended.lock().unwrap();
        if ended.is_empty() {
            return;
        }
        let posts = shared.task_posts.posts.lock().unwrap().clone();
        ended.retain(|id, v| {
            let rows: Vec<&Post> = (posts.iter().filter(|p| open(p) && p.task == *id)).collect();
            if rows.is_empty() {
                return false;
            }
            // A task of a shared place has a post in the private forum as well. Where a post stands in a shared forum, the
            // place rule let the task in there, so the task is a shared one: its posts all come to the end.
            let stands = |p: &&Post| forums.iter().find(|f| f.channel == p.forum);
            let Some(f) = rows.iter().filter_map(stands).min_by_key(|f| f.private) else {
                return true;
            };
            match self.entries.get_mut(id) {
                // What the place said of the task holds; only its state is news.
                Some(e) => e.view = v.clone(),
                None => {
                    let at = |m: &Made| m.task == *id && rows.iter().any(|p| p.post == m.thread);
                    let homed = shared.task_threads.all().iter().any(at);
                    let links = rows.iter().filter_map(|p| p.link.clone());
                    let link = links.into_iter().find(|l| !l.is_empty());
                    self.entries.insert(
                        id.clone(),
                        Entry {
                            view: v.clone(),
                            private: f.private,
                            guild: Some(f.guild.clone()),
                            link: link.or_else(|| shared.task_threads.url_of(id)),
                            home: None,
                            homed,
                            parent: None,
                        },
                    );
                }
            }
            false
        });
    }
}

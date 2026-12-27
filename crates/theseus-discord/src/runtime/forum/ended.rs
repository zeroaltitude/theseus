//! A task's end reaches what it left open here though no place tells of it. A child of `forum`.
//!
//! The worker and the task threads hear of a task from the place of the conversation at the top of its tree. That place may
//! have gone on to another conversation (`/new`) or be bound no more, and a watch read again brings only the newest ended
//! tasks: the post then said "needs you" for good, and the task's own channel was never closed.
//!
//! - **When it looks.** After each read of the watch (`tasks::ask`: at the start, when the places change, after a lost
//!   stream) and when the forums that stand change (`Worker::forums_moved`), at every task with something open; and at one
//!   task, as the daemon says its execution ended or as what held its thread lets go of it (`Shared::release`).
//! - **One look at a time** (`Looks`): what is asked meanwhile is one more look, however often it was asked. The lists are
//!   passed over once a look, and the store is read only for a task with something open that can be brought to its end.
//! - **A task a place still tells of is left to it** (`Shared::is_told`): this is only for the others.
//! - **Nothing is made.** The worker is given posts, `(task, forum)`, not tasks: an open post the list holds is edited, one
//!   the owner deleted is found gone and stays gone, and a forum with no post of the task is not touched.
//! - **The place rule holds, asked of the place the task came from** (`origin.rs`), never guessed from the forum. A post
//!   that may not show the end is left as it is, its tag and name too: `failed` is as much the end as the report is. The
//!   place that was the task's own is then closed here with nothing written in it (`Shared::may_say_end`).
//! - **Nothing is held for a forum that does not stand.** Its posts are looked for again when it does.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use theseus_core::places::PlaceClass;
use theseus_protocol::work::WorkView;
use theseus_protocol::ExecutionView;

use super::{is_item_id, Forum, Post, Seen, TaskPosts, Worker};
use crate::runtime::threads::{Made, Mark, Next, PlaceKind};
use crate::runtime::{PlaceMsg, Shared};

/// What the worker is told, in the order it is said.
pub(super) enum Told {
    /// A place's tasks.
    Seen(Seen),
    /// A task that ended with no place left to tell of it (`ended.rs`).
    Over(Box<WorkView>),
    /// Nothing new: do what is due.
    Nudge,
}

/// Whether `p` is a task's post whose last state is not shown yet (a scheduled item's is `sched.rs`'s).
fn open(p: &Post) -> bool {
    p.ended_ms.is_none() && !is_item_id(&p.task)
}

/// The looks asked for and not yet begun, and whether one goes on.
#[derive(Default)]
pub(super) struct Looks {
    /// At every open task; `ids` then says nothing more.
    all: bool,
    ids: HashSet<String>,
    running: bool,
}

impl Looks {
    pub(super) fn ask(&mut self, only: Option<&str>) {
        match only {
            Some(id) if !self.all => drop(self.ids.insert(id.to_string())),
            Some(_) => {}
            None => {
                self.all = true;
                self.ids.clear();
            }
        }
    }

    /// The next look: all that was asked since the last began.
    pub(super) fn next(&mut self) -> Option<Looks> {
        self.running = self.all || !self.ids.is_empty();
        self.running.then(|| Looks {
            all: std::mem::take(&mut self.all),
            ids: std::mem::take(&mut self.ids),
            running: true,
        })
    }

    #[cfg(test)]
    pub(super) fn goes_on(&self) -> bool {
        self.running
    }

    #[cfg(test)]
    pub(super) fn waiting(&self) -> (bool, usize) {
        (self.all, self.ids.len())
    }
}

impl Shared {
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

    /// What held the task's thread or channel lets go of it. The task may have ended meanwhile, with no place left to tell.
    pub(in crate::runtime) fn release(self: &Arc<Self>, task: &str) {
        self.task_threads.settle(task);
        self.look_for_ends(Some(task));
    }

    /// Look at the open tasks no place tells of (or at `only` of them): what ended is shown.
    pub(in crate::runtime) fn look_for_ends(self: &Arc<Self>, only: Option<&str>) {
        let mut l = self.task_posts.ends.lock().unwrap();
        l.ask(only);
        if std::mem::replace(&mut l.running, true) {
            return;
        }
        let s = self.clone();
        tokio::spawn(async move {
            loop {
                // Its own statement: the lock is not held over the look.
                let next = s.task_posts.ends.lock().unwrap().next();
                match next {
                    Some(l) => s.look(l).await,
                    None => return,
                }
            }
        });
    }

    async fn look(self: &Arc<Self>, mut l: Looks) {
        l.ids.retain(|id| !self.is_told(id));
        if !l.all && l.ids.is_empty() {
            return;
        }
        for id in self.can_end(&l) {
            if self.is_told(&id) {
                continue;
            }
            let v = theseus_store::blocking(|| self.core.work_view(&id));
            if let Some(v) = v.filter(|v| v.state.ended()) {
                self.show_end(v).await;
            }
        }
    }

    /// The tasks of the look `l` with a post, a thread or a channel that has not shown their end and can.
    fn can_end(&self, l: &Looks) -> HashSet<String> {
        self.task_threads.load(&self.core.store);
        let wanted = |id: &str| l.all || l.ids.contains(id);
        let forums = self.task_posts.forums();
        let shows = |p: &Post| {
            let f = forums.iter().find(|f| f.channel == p.forum);
            f.is_some_and(|f| p.may_show(f))
        };
        let mut ids: HashSet<String> = (self.task_posts.posts.lock().unwrap().iter())
            .filter(|p| open(p) && wanted(&p.task) && shows(p))
            .map(|p| p.task.clone())
            .collect();
        let rows = self.task_threads.open_rows(wanted).into_iter();
        ids.extend(
            rows.filter(|m| self.may_say_end(m).is_some())
                .map(|m| m.task),
        );
        ids
    }

    /// Whether the end of its task may be written on the thread or channel `m`. None: it is a post of a forum that does not
    /// stand now, so nobody can say. A task's channel is its owner's own; a private place's thread is written on only while
    /// the channel it is in is known to be private.
    fn may_say_end(&self, m: &Made) -> Option<bool> {
        if m.kind == PlaceKind::Channel {
            return Some(true);
        }
        let post = {
            let posts = self.task_posts.posts.lock().unwrap();
            posts.iter().find(|p| p.post == m.thread).cloned()
        };
        if let Some(p) = post {
            let forums = self.task_posts.forums();
            let f = forums.iter().find(|f| f.channel == p.forum)?;
            return Some(p.may_show(f));
        }
        let parent = format!("discord:channel:{}", m.parent);
        let rule = &self.core.runner.place_rule;
        let class = rule.class(&self.core.cfg, Some(&parent));
        Some(!m.private || class == PlaceClass::Private)
    }

    /// The task `v` is over: its posts are the worker's, its thread or channel closed as a place would.
    async fn show_end(self: &Arc<Self>, v: WorkView) {
        self.task_posts.tell(Told::Over(Box::new(v.clone())));
        let Next::Finish(m, mark) = self.task_threads.next(&v, None, false) else {
            return;
        };
        self.end_row(m, mark, v).await;
    }

    /// The thread or channel `m` of the task `v`, which is over, is closed: with its end said there, or, where that may not be
    /// written, with nothing said. A post whose forum does not stand is left for the look when it does.
    pub(in crate::runtime) async fn end_row(self: &Arc<Self>, m: Made, mark: Mark, v: WorkView) {
        match self.may_say_end(&m) {
            Some(true) => self.finish_task_thread(m, mark, v).await,
            Some(false) => {
                let name = m.name.clone();
                self.close_row(m, name).await;
            }
            None => self.task_threads.settle(&m.task),
        }
    }

    /// The same, told by a place that runs. A shared place's task is ended there as ever; a private one's asks first, since
    /// the thread or post it works in may be one that others read now.
    pub(in crate::runtime) async fn end_told(self: &Arc<Self>, m: Made, mark: Mark, v: WorkView) {
        match m.private {
            true => self.end_row(m, mark, v).await,
            false => self.finish_task_thread(m, mark, v).await,
        }
    }

    /// Whether how the task ended may be said in `channel`, a place or a post of it: as its end may be written there, and in
    /// one no list names, only where nobody else reads.
    pub(in crate::runtime) fn may_tell_end(&self, task: &str, channel: u64) -> bool {
        let made = self.task_threads.all().into_iter();
        if let Some(m) = made
            .into_iter()
            .find(|m| m.task == task && m.thread == channel)
        {
            return self.may_say_end(&m) == Some(true);
        }
        let post = {
            let posts = self.task_posts.posts.lock().unwrap();
            posts.iter().find(|p| p.post == channel).cloned()
        };
        match post {
            Some(p) => {
                let forums = self.task_posts.forums();
                let f = forums.iter().find(|f| f.channel == p.forum);
                f.is_some_and(|f| p.may_show(f))
            }
            None => self.is_private(&format!("discord:channel:{channel}")),
        }
    }
}

impl Worker {
    /// The forums that stand are others than at the last pass: what is open in them is looked at again.
    pub(super) fn forums_moved(&mut self, forums: &[Forum]) {
        if self.known != forums {
            self.known = forums.to_vec();
            self.shared.look_for_ends(None);
            // And by the places that tell of them: an end may have waited for its forum (`Shared::end_row`).
            self.shared.broadcast(|| PlaceMsg::Tasks);
        }
    }

    /// The task `v` is over and no place tells of it: each open post of it in the list is to be brought to the end. What a
    /// place said of it before goes, so that nothing is made for the task any more.
    pub(super) fn over(&mut self, v: WorkView) {
        self.entries.remove(&v.id);
        let posts = self.shared.task_posts.posts.lock().unwrap();
        for p in posts.iter().filter(|p| open(p) && p.task == v.id) {
            self.over.insert((v.id.clone(), p.forum), v.clone());
        }
    }

    /// Bring the posts in hand to their end. How long until the first of those left must be looked at again.
    pub(super) async fn bring_ends(&mut self, forums: &[Forum]) -> Option<Duration> {
        let keys: Vec<(String, u64)> = self.over.keys().cloned().collect();
        let mut held: Option<Duration> = None;
        for key in keys {
            let f = forums.iter().find(|f| f.channel == key.1);
            let post = self.shared.task_posts.open_post(&key);
            let (Some(f), Some(p)) = (f, post) else {
                self.let_go(&key);
                continue;
            };
            if !p.may_show(f) {
                self.let_go(&key);
                continue;
            }
            if let Some(wait) = self.bring_end(&key, f, p).await {
                held = Some(held.map_or(wait, |h| h.min(wait)));
            }
            if !self.slots.contains_key(&key) {
                self.over.remove(&key);
            }
        }
        held
    }

    fn let_go(&mut self, key: &(String, u64)) {
        self.over.remove(key);
        self.slots.remove(key);
    }

    /// The post `p`, which is open and may show it, brought to its task's end. Never a new one.
    async fn bring_end(&mut self, key: &(String, u64), f: &Forum, p: Post) -> Option<Duration> {
        let view = self.over.get(key)?.clone();
        if !self.slots.contains_key(key) {
            self.adopt(key)?;
        }
        let s = &self.shared;
        let moved = s.task_posts.moved.lock().unwrap().get(&key.0).cloned();
        let homed = f.default && s.task_threads.place_of_task("", &key.0) == Some(p.post);
        let index = f.default && (!homed || moved.is_some());
        let link = moved.or_else(|| {
            let kept = p.link.filter(|l| !l.is_empty());
            let url = || s.task_threads.url_of(&key.0);
            kept.or_else(url).filter(|_| !homed)
        });
        self.bring(key, f, (view, link, homed, index)).await
    }
}

impl TaskPosts {
    /// Say `t` to the worker, if it runs.
    pub(super) fn tell(&self, t: Told) {
        if let Some(tx) = self.tx.get() {
            let _ = tx.send(t);
        }
    }

    /// The post of `key` in the list, while its end is not shown.
    fn open_post(&self, key: &(String, u64)) -> Option<Post> {
        let posts = self.posts.lock().unwrap();
        let is = |p: &&Post| p.task == key.0 && p.forum == key.1 && open(p);
        posts.iter().find(is).cloned()
    }
}

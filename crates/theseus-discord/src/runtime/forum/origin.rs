//! Whose task a post shows: the place it came from, kept with the post. A child of `forum`.
//!
//! The place rule (`takes`) is asked of the place a task came from. While that place runs, it says so itself
//! (`Seen::private`). Once it is gone only this record can, and never the forum the post stands in: a forum bound to the
//! owner alone may be shared by the next start, and its posts are then still a private place's.

use serde::{Deserialize, Serialize};
use theseus_protocol::work::WorkView;
use tokio::sync::oneshot;

use super::{takes, Forum, Make, Post, Seen, TaskPosts, Worker};

/// The class and guild of the place a post's task came from, as they were when the post was made. A later word that the
/// place is private is kept too; one that it is shared never is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Origin {
    pub private: bool,
    pub guild: Option<String>,
}

impl Origin {
    /// A place that is the owner's alone; also what is taken of one nothing is known of.
    pub(super) fn alone() -> Self {
        Self {
            private: true,
            guild: None,
        }
    }
}

impl Post {
    /// Whether what its task came to may be shown on it while it stands in `f`. A row that does not say whose it is, is
    /// taken as private: such a post is written to only where the owner alone reads.
    pub(super) fn may_show(&self, f: &Forum) -> bool {
        match &self.origin {
            Some(o) => takes(f, o.private, o.guild.as_deref()),
            None => f.private,
        }
    }
}

impl TaskPosts {
    /// Whether what the posts of the task `id` keep of the place it came from lets it be shown in `f`. A place that is
    /// shared now may tell of a task that was a private one's: nothing of it is written or made where others read. A row
    /// that keeps nothing says nothing here: the place that runs is asked alone, as before.
    pub(super) fn origin_lets(&self, id: &str, f: &Forum) -> bool {
        let posts = self.posts.lock().unwrap();
        let mut kept = posts.iter().filter(|p| p.task == id && p.origin.is_some());
        kept.all(|p| p.may_show(f))
    }

    /// The post that is the task's place, made by the worker, the one maker
    /// of posts: its id and its guild.
    pub(crate) async fn make(
        &self,
        view: WorkView,
        origin: Origin,
    ) -> anyhow::Result<(u64, Option<u64>)> {
        let tx = self
            .make_tx
            .get()
            .ok_or_else(|| anyhow::anyhow!("no forum worker"))?;
        let (reply, rx) = oneshot::channel();
        tx.send(Make {
            view,
            origin,
            reply,
        })
        .map_err(|_| anyhow::anyhow!("the forum worker has stopped"))?;
        rx.await?
    }
}

impl Worker {
    /// The place the task `id` came from, as it was last told.
    pub(super) fn origin_of(&self, id: &str) -> Origin {
        self.entries.get(id).map_or_else(Origin::alone, |e| Origin {
            private: e.private,
            guild: e.guild.clone(),
        })
    }

    /// A place tells of the tasks of `s`: their ends are its to tell again, and a private place's posts are kept as such.
    pub(super) fn told_again(&mut self, s: &Seen) {
        let told = |id: &str| s.views.iter().any(|v| v.id == id);
        self.over.retain(|k, _| !told(&k.0));
        if !s.private {
            return;
        }
        let shared = &self.shared;
        let mut changed = false;
        for p in shared.task_posts.posts.lock().unwrap().iter_mut() {
            if let Some(o) = p.origin.as_mut().filter(|o| !o.private && told(&p.task)) {
                o.private = true;
                changed = true;
            }
        }
        if changed {
            shared.task_posts.save(&shared.core.store);
        }
    }
}

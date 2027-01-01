//! The changes that reached main through the daemon, from the landings' book and rows. What a branch here already shows is not shown twice.

use theseus_protocol::work::changes::ChangeRow;

use super::repo::{self, Known};
use super::scan::{Landed, Seen};
use super::stage::{self, Held, Landing};
use super::{row, Read};
use crate::landing::book::{self, Step};
use crate::landing::Place;
use crate::store::Store;

/// A finished commit that is landed, where the book says more than git does: it is on its way to main, or was stopped.
#[derive(Debug, Clone)]
pub struct Entry {
    pub commit: String,
    pub title: String,
    pub session: Option<String>,
    pub landing: Landing,
}

#[derive(Debug, Default)]
pub struct Book(pub Vec<Entry>);

impl Book {
    pub fn read(store: &Store) -> Self {
        let entry = |l: book::Landing| {
            let landing = match l.step {
                Step::Waits => Landing::Pushing(l.waits),
                Step::Stopped(why) => Landing::Stopped(why),
                _ => return None,
            };
            Some(Entry {
                commit: l.commit,
                title: l.title,
                session: Some(l.session),
                landing,
            })
        };
        let all = book::read(store).unwrap_or_default();
        Self(all.into_iter().filter_map(entry).collect())
    }

    /// The newest landing of a branch whose last commit is `tip`. After a commit made since, it is no longer it.
    pub fn of(&self, known: &Known, p: &Place, tip: &str) -> Option<&Entry> {
        let holds = |e: &&Entry| e.commit == tip || known.contains(p, &e.commit, tip) == Some(true);
        self.0.iter().rfind(holds)
    }
}

impl Read<'_> {
    /// Main's changes with no branch in the rows: a landing whose branch is gone, or was never here.
    pub(super) fn landed(&self, seen: &Seen, book: &Book, rows: &mut Vec<ChangeRow>) {
        let Some(root) = self.core.cfg.landing.repo.as_deref() else {
            return;
        };
        let r = self.repo(&crate::config::expand(root));
        // A bundle that landed is told by the changes in it.
        let bundles: Vec<&String> = seen
            .lanes
            .keys()
            .filter(|(root, branch)| repo::is_bundle(&repo::reflog(root, branch)))
            .filter_map(|(_, branch)| r.tips.get(branch))
            .collect();
        for l in seen.landed.iter().rev() {
            let is = |c: &str| c == l.head || c == l.merge;
            let shown = |x: &ChangeRow| x.commit.as_deref().is_some_and(is);
            if rows.iter().any(shown) || bundles.iter().any(|b| is(b)) {
                continue;
            }
            let live = self.live(&r, &l.merge);
            // The row is the record that main took it, wherever this copy of main stands.
            let main = Held::Yes(Some(l.at_ms));
            let Some(p) = stage::landed(&live, self.installing(&r, &l.merge), &main) else {
                continue;
            };
            rows.push(ChangeRow {
                branch: Some(l.branch.clone()).filter(|b| !b.is_empty()),
                commit: Some(l.head.clone()),
                ..row(format!("landed:{}", l.merge), self.title_of(l), p)
            });
        }
        // One that has not reached main, of a commit no branch here has.
        for e in book.0.iter().rev() {
            let shown = |x: &ChangeRow| {
                let c = x.commit.as_deref();
                c.is_some_and(|c| {
                    c == e.commit
                        || self.known().contains(&r.place, &e.commit, c) == Some(true)
                            && !x.stage.is_over()
                })
            };
            let Landing::Pushing(why) = &e.landing else {
                continue;
            };
            if rows.iter().any(shown) {
                continue;
            }
            let p = stage::merging(why.as_deref());
            rows.push(ChangeRow {
                session_id: e.session.clone(),
                commit: Some(e.commit.clone()),
                ..row(format!("landing:{}", e.commit), e.title.clone(), p)
            });
        }
    }

    fn title_of(&self, l: &Landed) -> String {
        let task = l.item.as_deref();
        let task = task.and_then(|t| crate::task_graph::get(&self.core.store, t).ok()?);
        let said = l.title.clone().or(task.map(|t| t.title));
        said.unwrap_or_else(|| "A change with no title on record".into())
    }
}

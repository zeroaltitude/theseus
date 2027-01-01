//! The changes that reached main through the daemon: the landings on the owner's word, from their book and rows, and
//! the self loop's own, from its queues and rows. What a branch here already shows is not shown twice.

use theseus_protocol::rsi::{SelfMode, SelfPipelineItem, SelfPipelineParams};
use theseus_protocol::work::changes::{ChangeRow, ChangeStage as Stage, ChangeWaits as Waits};

use super::asked::Asked;
use super::repo::{self, Known};
use super::scan::{Landed, Seen};
use super::stage::{self, Held, Landing, Placed};
use super::{row, Read};
use crate::rsi::join::handed::{self, Step};
use crate::rsi::pipeline::view::LATER;
use crate::rsi::tree::Place;
use crate::store::Store;

/// A finished commit that is landed (`join::handed`: what he asked for, and what a builder handed in), where that says more
/// than git does: it is on its way to main, or was stopped.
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
        let entry = |h: handed::Handed| {
            let landing = match h.step {
                Step::Agreed => Landing::Pushing,
                Step::Refused(why) => Landing::Stopped(why),
                _ => return None,
            };
            Some(Entry {
                commit: h.offered.commit,
                title: h.offered.title,
                session: h.offered.by_his_request.map(|by| by.session),
                landing,
            })
        };
        let all = handed::Book::read(store).unwrap_or_default().handed;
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
        let Some(root) = self.core.cfg.self_improve.repo.as_deref() else {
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
            if e.landing != Landing::Pushing || rows.iter().any(shown) {
                continue;
            }
            let p = Placed::at(Stage::Merging, None);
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
        said.unwrap_or_else(|| "A change of the self loop's".into())
    }

    /// The self loop's changes under way, by the queue each is in.
    pub(super) fn looped(
        &self,
        asked: &Asked,
        rows: &mut Vec<ChangeRow>,
        unread: &mut Vec<String>,
    ) {
        if self.core.cfg.self_improve.mode == SelfMode::Off {
            return;
        }
        let q = match self.core.self_pipeline(&SelfPipelineParams::default()) {
            Ok(q) if !q.building_index => q,
            Ok(_) => return unread.push("The self loop's queues are not read yet.".into()),
            Err(e) => {
                return unread.push(format!("The self loop's queues could not be read: {e:#}"))
            }
        };
        let all = [q.building, q.reviewing, q.joining, q.held];
        for i in all.into_iter().flatten() {
            let id = format!("self:{}", i.item);
            // A ticket that is parked, with nothing made of it, is no change.
            let parked = i.queue == "held" && i.branch.is_none();
            if parked || rows.iter().any(|r| r.id == id) {
                continue;
            }
            let asks = asked.about(Some(&i.item), i.branch.as_deref()).is_some();
            rows.push(ChangeRow {
                session_id: i.session.clone(),
                branch: i.branch.clone(),
                ..row(id, i.title.clone(), queued(&i, asks))
            });
        }
    }
}

/// The stage of an item of the loop's, by its queue; `asks`, where a question about it is open.
pub fn queued(i: &SelfPipelineItem, asks: bool) -> Placed {
    let round = Some(i.rejections).filter(|n| *n > 0);
    let at = |stage| Placed::at(stage, i.since_ms);
    let p = match i.queue.as_str() {
        "reviewing" if i.fixing.is_some() => at(Stage::Fixing),
        "reviewing" => {
            let p = at(Stage::InReview).waits(Waits::Review, "the loop's review");
            let round = Some(i.rejections + 1);
            return Placed { round, ..p };
        }
        _ if asks => at(Stage::Ready).waits(Waits::Owner, "the owner"),
        "joining" => at(Stage::Merging),
        // Red on main, and tried again by itself on a later one.
        LATER => at(Stage::Ready).waits(Waits::Change, "main to move on"),
        // Nothing goes on with it by itself, and nothing is asked: its note says why, and what lets it in again.
        "held" => at(Stage::Stopped),
        // The loop's builder writes, builds and tests in one session: its queue says no more than that it works.
        _ if round.is_some() => at(Stage::Fixing),
        _ => at(Stage::Working),
    };
    Placed {
        round: round.filter(|_| p.stage == Stage::Fixing),
        note: i.why.clone(),
        ..p
    }
}

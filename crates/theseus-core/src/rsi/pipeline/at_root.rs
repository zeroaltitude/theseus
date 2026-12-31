//! Whether the root has a fix already (issue 160), asked before one is built: on its main in a commit that the running
//! Theseus does not hold yet, or in an open pull request. Then the item is set aside, and its person is told which one it is:
//! two do not mend one thing.
//!
//! **One that a person closed unmerged is asked about** (build 318): somebody may not have wanted it, and that is his to say, in one
//! question with its two answers on a card of the loop's own ([`Ask::Build`]). Until then the item waits, held for him; a yes
//! builds it, a no drops it. One that Theseus closed itself says nothing (`contribute::offer::closed_itself`): four tickets
//! once stood still for days because of a pull request that it had closed five seconds after opening it, to build it again.
//!
//! Who says that two are about one fault is the judge (`judge/same_fault.rs`), on titles and descriptions, which anybody
//! may have written. Nobody said, or GitHub did not answer: the fix is built, as it was before anybody asked.

use std::time::{Duration, Instant};

use anyhow::Result;
use theseus_judge::builders::{RerankInput, RerankNote, RERANK_NOTES};
use theseus_protocol::tasks::{TaskRecord, TaskState};

use crate::judge::same_fault::PACK;
use crate::owner_note::{detailed, Kind};
use crate::rpc::Core;
use crate::rsi::backlog::aside::root_was_told;
use crate::rsi::join::contribute::book::Book;
use crate::rsi::join::contribute::card::{ask_of, Ask, Card, Stands, BUILD, BUILD_IT};
use crate::rsi::join::contribute::github::Pull;
use crate::rsi::join::contribute::offer::closed_itself;
use crate::rsi::join::contribute::road::Road;
use crate::rsi::join::{blocking, git, refused, remote_of, short};
use crate::rsi::tree::Place;

/// The most changes of the root one item is held against, and how many of them may be closed ones.
const MOST: usize = 200;
const CLOSED: usize = 20;
/// How long all of a tick's looks may take: nothing else starts meanwhile.
const LONGEST: Duration = Duration::from_secs(60);
/// The most characters of a change's text.
const TEXT_CHARS: usize = 700;

/// A change of the root's.
#[derive(Debug, Clone)]
pub(super) struct Theirs {
    /// Its address, or its commit.
    at: String,
    /// What it is, as he is told.
    is: &'static str,
    /// The branch of a pull request, as GitHub names it.
    from: String,
    text: String,
}

/// What the root has, read once a tick, and when that began.
pub(super) type AtRoot = Option<(Instant, Vec<Theirs>)>;

// What the item's note says of it: "Needs you" reads the same words.
// None says more than was seen: a judge compared words, and nobody checked that it is a fix.
use theseus_protocol::needs_reason::{
    ROOT_DECLINED as DECLINED, ROOT_ON_MAIN as ON_MAIN, ROOT_OPEN as OPEN,
};

impl Core {
    /// Whether the root has what `item` is about, and it was set aside for that. `read` keeps what the root has for the next
    /// item of this tick.
    pub(super) async fn pipeline_at_root(
        &self,
        place: &Place,
        item: &str,
        read: &mut AtRoot,
    ) -> Result<bool> {
        let Some(t) = crate::task_graph::get(&self.store, item)? else {
            return Ok(false);
        };
        let book = Book::read(&self.store)?;
        // He was told, and sent it again; or it is on a pull request of ours, and comes back for that.
        if root_was_told(&t) || book.goes_on(item, "").is_some() || !self.cfg.judge.enabled {
            return Ok(false);
        }
        // He was asked: what he said, once he has.
        if let Some((q, url)) = self.root_question(item)? {
            return Ok(match self.contribute_stands(&q)? {
                Stands::Waiting => true,
                Stands::Ended => false,
                Stands::Yes(_) => {
                    let first = crate::ask::chosen(&self.store, &q)?.unwrap_or_default() == 0;
                    self.self_root_answered(item, &url, first)?;
                    !first
                }
                Stands::No => {
                    self.self_root_answered(item, &url, false)?;
                    true
                }
            });
        }
        let (began, all) = match read {
            Some(read) => read,
            None => {
                let began = Instant::now();
                read.insert((began, self.pipeline_root_has(place).await))
            }
        };
        // Not what this item came to before.
        let own = |x: &&Theirs| {
            let branch = x.from.split_once(':').map_or("", |(_, b)| b);
            !(book.changes.iter())
                .any(|c| c.item == item && c.sent().is_some_and(|s| s.branch == branch))
        };
        let all: Vec<&Theirs> = all.iter().filter(own).collect();
        for some in all.chunks(RERANK_NOTES) {
            if began.elapsed() > LONGEST {
                tracing::info!(%item, "self pipeline: the look at the root took too long, and the fix is built");
                return Ok(false);
            }
            let notes = some.iter().enumerate().map(|(n, x)| RerankNote {
                key: n.to_string(),
                text: x.text.clone(),
            });
            let input = RerankInput {
                message: format!("{}\n\n{}", t.title, t.objective),
                notes: notes.collect(),
            };
            let Some(same) = self.runner.judge.judge_same_fault(PACK, item, input).await else {
                tracing::info!(%item, "self pipeline: nobody could say whether the root has it already");
                return Ok(false);
            };
            let one = same.first().and_then(|n| n.parse::<usize>().ok());
            let Some(x) = one.and_then(|n| some.get(n)) else {
                continue;
            };
            if refused(self).is_some() {
                return Ok(true);
            }
            if x.is == DECLINED {
                self.root_asked(&t, &x.at)?;
                return Ok(true);
            }
            let note = format!("{}: {}", x.is, x.at);
            let retry = theseus_protocol::rsi::retry_command(item);
            let text = crate::owner_note::note(
                Kind::Fyi,
                &format!("Not built: {}", t.title),
                x.is,
                &detailed(
                    &x.at,
                    &[&format!("to have it built all the same: `{retry}`")],
                ),
            );
            self.contribute_told(&text, |told| self.self_at_root(item, &x.at, &note, told))?;
            return Ok(true);
        }
        Ok(false)
    }

    /// The question that asks whether `item` is built all the same, and the pull request it is about; none when there is none that
    /// waits or was answered.
    fn root_question(&self, item: &str) -> Result<Option<(String, String)>> {
        let is = |a: &Ask| matches!(a, Ask::Build { item: i, .. } if i == item);
        let Some(q) = self.contribute_last(BUILD, item, is)? else {
            return Ok(None);
        };
        let ask = self.kernel.action(&q)?.as_ref().and_then(ask_of);
        Ok(match ask {
            Some(Ask::Build { url, .. }) => Some((q, url)),
            _ => None,
        })
    }

    /// Whether he is asked about `item` now, and has not answered: it is held for him meanwhile.
    pub(super) fn root_asks(&self, item: &str) -> Result<bool> {
        Ok(match self.root_question(item)? {
            Some((q, _)) => self.contribute_stands(&q)? == Stands::Waiting,
            None => false,
        })
    }

    /// Ask him whether the fix of `t` is built all the same.
    fn root_asked(&self, t: &TaskRecord, url: &str) -> Result<()> {
        let title = crate::rsi::backlog::plain_title(&t.title);
        self.contribute_ask(&Card {
            ask: Ask::Build {
                item: t.id.clone(),
                url: url.into(),
            },
            branch: t.id.clone(),
            head: String::new(),
            item: t.id.clone(),
            opening: String::new(),
            question: format!(
                "Build this fix all the same?\n\n{title}\n\nA pull request that looks like a fix of it was closed without \
                 being merged, and not by Theseus: {url}\nSo somebody may not have wanted it."
            ),
            title,
            protected: String::new(),
            yes: format!(
                "{BUILD_IT}: Theseus writes the fix, and asks you again before anything of it is public."
            ),
            no: "Drop it: it leaves Theseus's list, and the same fault is not filed again.".into(),
        })?;
        Ok(())
    }

    /// The questions about items that wait for no build any more (dropped, set aside, taken up by hand), taken back.
    pub(super) fn root_questions_let_go(&self) -> Result<()> {
        for a in self.kernel.pending_confirms()? {
            let Some(Ask::Build { item, .. }) = ask_of(&a) else {
                continue;
            };
            let waits = crate::task_graph::get(&self.store, &item)?
                .is_some_and(|t| t.state == TaskState::Proposed);
            if !waits {
                let why = "that fix is not waiting to be built any more";
                self.contribute_withdraw(&a.correlation_id, why)?;
            }
        }
        Ok(())
    }

    /// What the root has that this Theseus does not run: open pull requests, those that a person closed last and did
    /// not merge, and the commits on main. What cannot be read is left out, and the log says so.
    async fn pipeline_root_has(&self, place: &Place) -> Vec<Theirs> {
        let mut all = vec![];
        for read in [
            self.pipeline_offered(place).await,
            self.pipeline_unrun(place).await,
        ] {
            match read {
                Ok(some) => all.extend(some),
                Err(e) => {
                    tracing::info!(error = %format!("{e:#}"), "self pipeline: not all of what the root has could be read");
                }
            }
        }
        cut(all)
    }

    /// The commits on the root's main that this Theseus does not run.
    async fn pipeline_unrun(&self, place: &Place) -> Result<Vec<Theirs>> {
        let (p, r, runs) = (place.clone(), remote_of(&self.cfg), self.runs_commit());
        blocking(move || {
            let Some(runs) = runs.filter(|c| git::known(&p, c).unwrap_or(false)) else {
                return Ok(vec![]);
            };
            git::fetch(&p, &r)?;
            let range = format!("{runs}..{}", git::main_of(&p, &r)?);
            let log = p.git_ok(
                &p.repo,
                &[
                    "log",
                    "--no-merges",
                    &format!("--max-count={MOST}"),
                    "--format=%H%x1f%B%x1e",
                    &range,
                ],
            )?;
            let of = |e: &str| {
                let (hash, text) = e.trim().split_once('\x1f')?;
                Some(theirs(short(hash), ON_MAIN, "", text))
            };
            Ok(log.split('\x1e').filter_map(of).collect::<Vec<_>>())
        })
        .await
    }

    /// The root's pull requests, where it is on GitHub.
    async fn pipeline_offered(&self, place: &Place) -> Result<Vec<Theirs>> {
        let (cfg, p, r) = (self.cfg.clone(), place.clone(), remote_of(&self.cfg));
        let Some(l) = blocking(move || Road::of(&cfg, &p, &r)).await? else {
            return Ok(vec![]);
        };
        let way = self.contribute_way(&l, place).await;
        let w = way.map_err(|no| anyhow::anyhow!(no.why))?;
        let (Some(hub), Some(root)) = (&w.hub, &l.root) else {
            return Ok(vec![]);
        };
        let book = Book::read(&self.store)?;
        let itself = |p: &Pull| closed_itself(&book, p);
        let pulls = hub.offered(root, CLOSED, itself).await?;
        let of = |(p, title, text): &(Pull, String, String)| {
            let is = if p.open { OPEN } else { DECLINED };
            theirs(&p.url, is, &p.from, &format!("{title}\n{text}"))
        };
        Ok(pulls.iter().map(of).collect())
    }
}

fn theirs(at: &str, is: &'static str, from: &str, text: &str) -> Theirs {
    Theirs {
        at: at.into(),
        is,
        from: from.into(),
        text: crate::scrub::safe::head_marked(text.trim(), TEXT_CHARS),
    }
}

/// The first [`MOST`] of `all`.
fn cut(mut all: Vec<Theirs>) -> Vec<Theirs> {
    if all.len() > MOST {
        tracing::info!(
            left_out = all.len() - MOST,
            "self pipeline: not every change of the root is looked at"
        );
        all.truncate(MOST);
    }
    all
}

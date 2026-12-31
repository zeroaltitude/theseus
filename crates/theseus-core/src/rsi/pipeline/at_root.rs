//! Whether the root has a fix already (issue 160), asked before one is built: on its main in a commit that the running
//! Theseus does not hold yet, in an open pull request, or in one that was closed unmerged. Then the item is set aside, and
//! its person is told which one it is: two do not mend one thing.
//!
//! Who says that two are about one fault is the judge (`judge/same_fault.rs`), on titles and descriptions, which anybody
//! may have written. Nobody said, or GitHub did not answer: the fix is built, as it was before anybody asked.

use std::time::{Duration, Instant};

use anyhow::Result;
use theseus_judge::builders::{RerankInput, RerankNote, RERANK_NOTES};

use crate::judge::same_fault::PACK;
use crate::owner_note::{detailed, Kind};
use crate::rpc::Core;
use crate::rsi::backlog::aside::AT_ROOT;
use crate::rsi::join::contribute::book::Book;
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
        let told = t.evidence.iter().any(|e| e.identity.starts_with(AT_ROOT));
        if told || book.goes_on(item, "").is_some() || !self.cfg.judge.enabled {
            return Ok(false);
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

    /// What the root has that this Theseus does not run: open pull requests, the closed ones that were touched last and not
    /// merged, and the commits on main. What cannot be read is left out, and the log says so.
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
        let pulls = hub.offered(root, CLOSED).await?;
        let of =
            |(p, title, text): &(crate::rsi::join::contribute::github::Pull, String, String)| {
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

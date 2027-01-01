//! What a landing goes through, one at a time, from its commit to the program that runs. The module's doc has the steps.

use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use serde_json::json;
use theseus_kernel::{wake_id, ExecState};

use super::book::{self, Landing, Step};
use super::gate::{self, Green, Judged};
use super::install::Stage;
use super::public::Found;
use super::{blocking, git, lock, remote_of, short, signers, Place, LAND};
use crate::owner_proof::door::{self, Guarded};
use crate::owner_proof::press::Pressed;
use crate::rpc::Core;

/// How long the pass rests before it looks again at what it waits for: the lock, Jev, a hold, the new daemon's word.
const EVERY: Duration = Duration::from_secs(60);
/// How long an install may take from its restart to a word of it: twice what the restart's own script waits before it goes back.
const UNHEARD: Duration = Duration::from_secs(15 * 60);
/// How often main may move under one landing before it gives way to the next pass.
const TRIES: u32 = 3;

/// What a daemon has of its landings.
#[derive(Debug, Default)]
pub struct Board {
    /// One pass at a time.
    one: tokio::sync::Mutex<()>,
    /// The machine an install is made on.
    pub machine: super::install::Seam,
}

impl Board {
    /// Whether a landing is at work now.
    pub fn runs(&self) -> bool {
        self.one.try_lock().is_err()
    }
}

/// How a try to merge ended.
enum Try {
    /// Main holds this merge.
    Merged(String),
    /// Main moved: once more.
    Moved,
    /// Something it waits for: the next pass tries again.
    Later,
    Stopped(String),
}

impl Core {
    /// Carry on with every landing until none has anything left to do: begun by a call, and by a start.
    pub fn landings_go_on(self: &Arc<Self>) {
        let core = Arc::downgrade(self);
        tokio::spawn(async move {
            while let Some(c) = core.upgrade() {
                let Ok(_one) = c.landing.one.try_lock() else {
                    return;
                };
                match c.landing_pass().await {
                    Ok(0) => return,
                    Ok(_) => {}
                    Err(e) => {
                        tracing::warn!(error = %format!("{e:#}"), "a landing did not go on; tried again")
                    }
                }
                drop(_one);
                drop(c);
                tokio::time::sleep(EVERY).await;
            }
        });
    }

    /// Every landing as far as it goes now. How many are left.
    pub(crate) async fn landing_pass(self: &Arc<Self>) -> Result<usize> {
        let open = |c: &Self| -> Result<Vec<Landing>> {
            let mut all = book::read(&c.store)?;
            all.retain(Landing::goes_on);
            Ok(all)
        };
        for l in open(self)?.iter().filter(|l| l.step == Step::Waits) {
            self.landing_merges(l).await?;
        }
        // Then one install for all that main has of them.
        let merged: Vec<Landing> = open(self)?
            .into_iter()
            .filter(|l| l.step == Step::Merged)
            .collect();
        if !merged.is_empty() {
            self.landings_go_live(&merged).await?;
        }
        Ok(open(self)?.len())
    }

    /// Merge `l` into main, or say why not.
    async fn landing_merges(self: &Arc<Self>, l: &Landing) -> Result<()> {
        let (p, remote) = (self.landing_place()?, remote_of(&self.cfg).to_string());
        let (at, of, r) = (p.clone(), l.clone(), remote.clone());
        let there = blocking(move || {
            git::fetch(&at, &r)?;
            let main = git::main_of(&at, &r)?;
            // A stop came after the push, or its answer was lost.
            let by_us = of
                .merge
                .as_ref()
                .map_or(Ok(false), |m| git::holds(&at, &main, m))?;
            Ok(match by_us || git::holds(&at, &main, &of.commit)? {
                true => Some(of.merge.filter(|_| by_us).unwrap_or(main)),
                false => None,
            })
        });
        if let Some(merge) = there.await? {
            return book::of(&self.store, &l.call, |l| {
                (l.step, l.merge) = (Step::Merged, Some(merge))
            });
        }
        if self.landing_called_off(l)? {
            return self.landing_ends(l, Step::Stopped("it was called off".into()));
        }
        if self.kernel.held_since().is_some() {
            return Ok(());
        }
        let Ok(_held) = lock::take(&lock::dir(&self.cfg), &l.title)? else {
            return Ok(());
        };
        for _ in 0..TRIES {
            // What an earlier try made of it is what this one begins with.
            let now = book::read(&self.store)?
                .into_iter()
                .find(|o| o.call == l.call);
            let Some(now) = now else { return Ok(()) };
            let done = self.landing_tries(&now, &p, &remote).await;
            let at = p.clone();
            blocking(move || git::close(&at)).await?;
            // What went wrong is the caller's to hear: a pass that tried it again by itself would run a gate for an hour each time.
            match done.unwrap_or_else(|e| Try::Stopped(format!("{e:#}"))) {
                Try::Moved => {}
                Try::Later => return Ok(()),
                Try::Stopped(why) => return self.landing_ends(&now, Step::Stopped(why)),
                Try::Merged(merge) => {
                    return book::of(&self.store, &l.call, |l| {
                        (l.step, l.merge) = (Step::Merged, Some(merge))
                    });
                }
            }
        }
        Ok(())
    }

    /// One try under the lock: main of now, the merge, what may be public, the gate, the signature, the push.
    async fn landing_tries(self: &Arc<Self>, l: &Landing, p: &Place, remote: &str) -> Result<Try> {
        let (at, r, c, t) = (
            p.clone(),
            remote.to_string(),
            l.commit.clone(),
            l.title.clone(),
        );
        let made = blocking(move || {
            git::fetch(&at, &r)?;
            merged(&at, &git::main_of(&at, &r)?, &c, &t)
        });
        let m = match made.await? {
            Ok(m) => m,
            Err(why) => return Ok(Try::Stopped(why)),
        };
        book::of(&self.store, &l.call, |l| {
            // Main merged into it clears nothing away: what he or Jev let go was the commit's own.
            l.cleared = l.cleared.take().map(|_| m.commit.clone());
            l.commit.clone_from(&m.commit);
            l.guarded.clone_from(&m.guarded);
        })?;
        if l.cleared.as_ref() != Some(&l.commit) {
            match self.landing_public(p, &m.main, &m.commit, &l.title).await? {
                Found::Nothing => {
                    book::of(&self.store, &l.call, |l| l.cleared = Some(m.commit.clone()))?
                }
                Found::Ask(why) => return Ok(Try::Stopped(why)),
                Found::Later(why) => {
                    tracing::info!(title = %l.title, why, "a landing waits for Jev");
                    return Ok(Try::Later);
                }
            }
        }
        // His request is his word on what is guarded in it, for as long as the record shows that it led here.
        let pressed = match m.guarded.is_empty() {
            true => None,
            false => match Pressed::asked(&self.store, &self.kernel, &l.call)? {
                Ok(his) => Some(his),
                Err(why) => {
                    return Ok(Try::Stopped(format!(
                        "it changes guarded files ({}), and {why}",
                        m.guarded.join(", ")
                    )))
                }
            },
        };
        let (at, main, his) = (p.clone(), m.main.clone(), pressed.clone());
        let log = p.gates().join(format!("landing-{}.log", short(&l.commit)));
        let judged = blocking(move || {
            let j = gate::judge(&at, &main, his.as_ref(), &log)?;
            Ok(match git::untouched(&at, &m.merge)? {
                true => j,
                false => Judged::Red("what ran in its tree changed the tree, so what was tested is not what would land".into()),
            })
        });
        let green = match judged.await? {
            Judged::Green(g) => g,
            Judged::Red(why) => return Ok(Try::Stopped(why)),
            Judged::Stopped => return Ok(Try::Later),
        };
        if self.landing_called_off(l)? {
            return Ok(Try::Stopped("it was called off".into()));
        }
        let (at, main) = (p.clone(), m.main.clone());
        let signed = blocking(move || {
            let merge = git::sign(&at)?;
            Ok((
                merge.clone(),
                door::judged(&at, &main, &merge, pressed.as_ref())?,
            ))
        });
        let (merge, judged) = signed.await?;
        let judged = match judged {
            Ok(j) => j,
            Err(why) => return Ok(Try::Stopped(why)),
        };
        // Before the push: a stop right after it finds the merge on main and goes on from there.
        book::of(&self.store, &l.call, |l| l.merge = Some(merge.clone()))?;
        let (at, r) = (p.clone(), remote.to_string());
        let pushed = blocking(move || door::push_main(&at, (&r, &git::address(&at, &r)?), &judged));
        Ok(match pushed.await? {
            git::Pushed::Done => {
                self.landing_row(l, &merge, &green);
                Try::Merged(merge)
            }
            git::Pushed::Moved(_) => Try::Moved,
            git::Pushed::Unknown(why) => {
                tracing::warn!(title = %l.title, %why, "whether main took a landing is not known yet");
                Try::Later
            }
        })
    }

    /// The row that main took it.
    fn landing_row(&self, l: &Landing, merge: &str, green: &Green) {
        self.rec(Some(&l.session))
            .record(&crate::fact::landing::Landed {
                head: l.commit.clone(),
                merge: merge.into(),
                title: l.title.clone(),
                review: l.review.clone(),
                gate: green.gate.clone(),
                secs: green.secs,
                again: green.again.clone(),
            });
    }

    /// Main holds each of `all`: told once the running program does too, or that it will not.
    async fn landings_go_live(self: &Arc<Self>, all: &[Landing]) -> Result<()> {
        let (p, remote) = (self.landing_place()?, remote_of(&self.cfg).to_string());
        // A program on trial may yet go back.
        let on_trial = self.installing().map(|i| i.merge);
        let mut left = vec![];
        for l in all {
            let merge = l.merge.clone().unwrap_or_default();
            let (at, r, m) = (p.clone(), remote.clone(), merge.clone());
            let runs = blocking(move || {
                let running = crate::build().commit;
                Ok(running.is_some_and(|c| git::runs(&at, &r, &c, &m)))
            });
            match on_trial.as_ref() != Some(&merge) && runs.await? {
                true => self.landing_ends(l, Step::Live)?,
                false => left.push((l, merge)),
            }
        }
        // The newest holds the others, since each was merged onto main.
        let Some((_, newest)) = left.last() else {
            return Ok(());
        };
        let not_live = |why: &str| -> Result<()> {
            let mut each = left.iter();
            each.try_for_each(|(l, _)| self.landing_ends(l, Step::NotLive(why.into())))
        };
        if !self.cfg.landing.install {
            return not_live("installing is off in the settings");
        }
        match self.root_pending() {
            Some(i) if matches!(i.stage, Stage::Restarting | Stage::Started) => {
                let since = theseus_protocol::now_unix_ms().saturating_sub(i.requested_ms);
                match since > UNHEARD.as_millis() as u64 {
                    true => not_live("nothing was heard of the restart onto it"),
                    false => Ok(()),
                }
            }
            // It was tried, and it is not what runs.
            Some(i) if i.merge == *newest => not_live(i.why.as_deref().unwrap_or(
                "the new program did not answer healthy, and the one before serves again",
            )),
            _ => match self.install(newest, &left[left.len() - 1].0.title).await {
                Ok(()) => Ok(()),
                Err(why) => not_live(&format!("{why:#}")),
            },
        }
    }

    /// `l` ends as `step`: written, and told. He hears of what is on main; what was not merged is its caller's to mend.
    fn landing_ends(&self, l: &Landing, step: Step) -> Result<()> {
        let merge = l.merge.as_deref().map_or("", short);
        let guarded = match l.guarded.is_empty() {
            true => String::new(),
            false => format!(" Guarded: {}.", l.guarded.join(", ")),
        };
        let (line, his) = match &step {
            Step::Live => (format!("✅ Live: {} ({merge}). Review: {}.{guarded}", l.title, l.review.trim_end_matches('.')), true),
            Step::NotLive(why) => (format!("⚠️ On main, not live: {} ({merge}). Why: {why}.{guarded}", l.title), true),
            Step::Stopped(why) => (
                format!("\"{}\" is not landed, and main is as it was: {why}. Land it again once that is mended.", l.title),
                false,
            ),
            Step::Waits | Step::Merged => return Ok(()),
        };
        book::of(&self.store, &l.call, |l| l.step = step)?;
        let words = match his {
            true => format!("{line} He has been told."),
            false => line.clone(),
        };
        let heard = self
            .kernel
            .word_wake(&l.execution, &wake_id(&l.call), &words, LAND)
            .unwrap_or(false);
        // A landing that failed after its task had ended is told to him: nobody else is there to hear it.
        if his || !heard {
            self.outbox
                .to_operator(Some(&l.session), json!({"kind": "landed", "text": line}))?;
        }
        Ok(())
    }

    /// Whether `l` was called off: whoever called for it was cancelled or stopped, or goes on without the wake that the call set.
    fn landing_called_off(&self, l: &Landing) -> Result<bool> {
        let e = self.kernel.execution(&l.execution)?;
        Ok(e.is_none_or(|e| {
            let waits = e.wakes.iter().any(|w| w.id == wake_id(&l.call));
            e.state == ExecState::Cancelled
                || !e.state.is_terminal() && (!waits || e.stopped.is_some())
        }))
    }
}

/// A merge in the landing's tree.
struct Merge {
    main: String,
    /// What was merged: the commit, or with main taken into it first.
    commit: String,
    merge: String,
    guarded: Vec<String>,
}

/// The merge of `commit` into `main`, counted, in the landing's tree; or why there is none.
fn merged(p: &Place, main: &str, commit: &str, title: &str) -> Result<Result<Merge, String>> {
    let guarded = match door::guarded(p, main, commit)? {
        Guarded::Files(all) => all,
        Guarded::Signature(all) => {
            return Ok(Err(format!(
                "it changes what only the owner's 1Password signature passes, and is not signed for it: {}",
                all.join(", ")
            )))
        }
    };
    if !guarded.is_empty() && signers::signs(p, main)? != Some(true) {
        return Ok(Err(signers::NOT_LISTED.into()));
    }
    let mut commit = commit.to_string();
    // His word on a guarded file is for it as this commit has it. Where main moved, that is with main in it.
    if !guarded.is_empty() && !git::holds(p, &commit, main)? {
        git::tree(p, &commit)?;
        if let Err(why) = git::merge(p, main, &format!("Merge main into: {title}"))? {
            return Ok(Err(why));
        }
        commit = git::sign(p)?;
    }
    git::tree(p, main)?;
    let message = format!(
        "{title}\n\nThe owner asked for this work. The project's gate accepted this merge."
    );
    if let Err(why) = git::merge(p, &commit, &message)? {
        return Ok(Err(why));
    }
    gate::count(p, main).context("the merge's lines")?;
    let merge = git::fold(p)?;
    Ok(Ok(Merge {
        main: main.into(),
        commit,
        merge,
        guarded,
    }))
}

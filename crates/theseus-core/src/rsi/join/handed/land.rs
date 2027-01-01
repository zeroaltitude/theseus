//! A handed-in branch that he said yes to, merged: the join's own steps (`joining`), with this commit as what is merged.

use std::sync::Arc;

use anyhow::Result;
use serde_json::{json, Value};

use super::{Book, Handed, Offered, Step, NAMED};
use crate::owner_note::Kind as Note;
use crate::owner_proof::press::Pressed;
use crate::rpc::Core;
use crate::rsi::join::contribute::book::Tried;
use crate::rsi::join::contribute::card::Stands;
use crate::rsi::join::contribute::ours::{Installs, Still};
use crate::rsi::join::contribute::road::Road;
use crate::rsi::join::contribute::Kept;
use crate::rsi::join::{blocking, git, keel, remote_of, short, Built, Pass, Run, Seams, Seen};
use crate::rsi::signers;
use crate::rsi::tree::{KeelRange, Place};

/// What a card says of a commit that main was merged into since its review.
const WITH_MAIN: &str =
    "\n\n(Theseus: main moved since. It was merged in cleanly, with no new review.)";

/// What the join merges here instead of a change of its own.
#[derive(Debug, Clone)]
pub(in crate::rsi::join) struct Landing {
    pub offered: Offered,
    pub protected: String,
    /// The address main is pushed to.
    pub own: String,
}

/// The message of the merge of the branch `name`, as main will have it.
pub(super) fn message(name: &str, title: &str, asked: bool) -> String {
    if asked {
        return format!(
            "{title}\n\nThe owner asked for this work. The project's gate accepted this merge."
        );
    }
    format!(
        "Merge {name}: {title}\n\nA builder's finished branch. The owner said yes to this commit, and the project's gate \
         accepted this merge."
    )
}

impl Landing {
    /// The message of the merge: no word of the builder's but the title, which was looked at with the rest.
    pub fn message(&self) -> String {
        self.offered.message()
    }

    /// Whether his yes still is what the book has, and nothing holds all work: read right before the push, so that what he
    /// paused meanwhile is tried again after the resume.
    pub fn still(&self, core: &Core) -> Result<Still> {
        let agreed = Book::read(&core.store)?
            .of(self.offered.id)
            .is_some_and(|h| h.step == Step::Agreed);
        let goes = agreed && core.kernel.held_since().is_none();
        Ok(match goes && !core.land_called_off(&self.offered)? {
            true => Still::Open,
            false => Still::Ended,
        })
    }

    /// The merge that main is about to be moved to, written before the push.
    pub fn tried(&self, core: &Core, t: &Tried) -> Result<()> {
        let installs = self.offered.installs != Installs::No;
        core.handed_kept(&self.offered, vec![], |h| {
            h.merge = Some(t.clone());
            h.installs = installs;
        })
    }
}

impl Core {
    /// [`Self::handed_pass`], whose trouble holds none of the loop's own changes back.
    pub(in crate::rsi::join) async fn handed_first(
        self: &Arc<Self>,
        seams: &Seams,
        place: &Place,
        seen: &Seen,
        pass: &mut Pass,
    ) -> bool {
        match self.handed_pass(seams, place, seen, pass).await {
            Ok(merged) => merged,
            Err(e) => {
                tracing::warn!(error = %format!("{e:#}"), "self-handed: a branch that was handed in did not go on");
                false
            }
        }
    }

    /// Every branch that was handed in, as far as it goes now. True when one was merged.
    async fn handed_pass(
        self: &Arc<Self>,
        seams: &Seams,
        place: &Place,
        seen: &Seen,
        pass: &mut Pass,
    ) -> Result<bool> {
        for h in Book::read(&self.store)?.handed {
            match &h.step {
                Step::Open => {
                    // One that cannot be looked at holds no other back.
                    if let Err(e) = self.handed_cleared(&h, place).await {
                        tracing::warn!(error = %format!("{e:#}"), name = %h.offered.name, "self-handed: not asked about yet");
                    }
                }
                Step::Asked(q) => match self.contribute_stands(q)? {
                    Stands::Waiting => {}
                    Stands::No => self.handed_moves(&h, Step::No)?,
                    // It ended with no answer that counts: asked anew at once.
                    Stands::Ended => self.handed_ask(&h)?,
                    Stands::Yes(_) => self.handed_moves(&h, Step::Agreed)?,
                },
                _ => {}
            }
        }
        // What he asked for has a pass of its own (`asked`).
        let theirs = Book::read(&self.store)?.handed.into_iter();
        for h in theirs.filter(|h| h.offered.by_his_request.is_none()) {
            let mut run = Run::of(self, seams, place, &built(&h), seen, pass);
            let told = |t: &Tried| seen.merges.iter().any(|m| m.merge == t.commit);
            let told = h.merge.as_ref().is_some_and(told);
            let done = match &h.step {
                Step::Agreed => run.handed(&h, told).await?,
                // Merged, and its install was cut off.
                Step::Merged(m) if h.installs => {
                    run.handed_installs(&h, m).await?;
                    false
                }
                _ => false,
            };
            // One merge a pass, as the join's own.
            if done {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Ask him about `h` once Jev has cleared it. One that was handed in while Jev could not be asked waits here.
    async fn handed_cleared(self: &Arc<Self>, h: &Handed, place: &Place) -> Result<()> {
        let (p, r) = (place.clone(), remote_of(&self.cfg));
        let main = blocking(move || git::main_of(&p, &r)).await?;
        match self.handed_still_public(place, &main, &h.offered).await? {
            Ok(()) => self.handed_ask(h),
            Err(Kept::Waits(_)) => Ok(()),
            Err(kept) => {
                self.handed_refused(h, &format!("the project is public, and {}", kept.why()))
            }
        }
    }

    /// `h` goes to `to`, if it still stands where it was read: another hand-in may have taken its place meanwhile.
    fn handed_moves(&self, h: &Handed, to: Step) -> Result<()> {
        let _one = super::intake::one();
        self.handed_kept(&h.offered, vec![], |now| {
            if now.step == h.step {
                now.step = to;
            }
        })
    }

    /// `h` is not merged, `why`: written and told in one frame. The builder reads it in `self handed`.
    pub(super) fn handed_refused(&self, h: &Handed, why: &str) -> Result<()> {
        let o = &h.offered;
        if o.by_his_request.is_some() {
            self.handed_kept(o, vec![], |h| h.step = Step::Refused(why.to_string()))?;
            let words = format!("\"{}\" is not landed, and main is as it was: {why}. Land it again once that is mended.", o.title);
            if !self.land_heard(o, &words) {
                self.outbox
                    .to_operator(None, json!({"kind": "self_join", "text": words}))?;
            }
            return Ok(());
        }
        let note = crate::owner_note::note(
            Note::Fyi,
            &format!("Not merged: {}", o.title),
            why,
            &format!(
                "Main is as it was, and nothing waits for you. Its builder ({}) brings it anew if it is still wanted: branch \
                 {}, commit {}.",
                o.by,
                o.name,
                short(&o.commit)
            ),
        );
        let why = why.to_string();
        self.contribute_told(&note, |frame| {
            self.handed_kept(o, frame, |h| {
                h.installs = false;
                h.step = Step::Refused(why);
            })
        })
    }
}

/// A handed-in branch as the join's steps know a change: it has no item of the backlog.
pub(super) fn built(h: &Handed) -> Built {
    Built {
        branch: format!("{NAMED}{}", h.offered.name),
        head: h.offered.commit.clone(),
        why: h.offered.title.clone(),
        at_ms: h.at_ms,
        ..Built::default()
    }
}

impl Run<'_> {
    /// Merge `h`. True when main holds it.
    pub(super) async fn handed(&mut self, h: &Handed, told: bool) -> Result<bool> {
        if h.merge.is_none() && self.core.kernel.held_since().is_some() {
            return Ok(false);
        }
        let (core, remote) = (self.core.clone(), remote_of(&self.core.cfg));
        let o = &h.offered;
        let (cfg, p, r, c) = (
            core.cfg.clone(),
            self.place.clone(),
            remote.clone(),
            o.commit.clone(),
        );
        let merge = h.merge.as_ref().map(|t| t.commit.clone());
        let of = o.clone();
        let read = blocking(move || {
            let road = Road::of(&cfg, &p, &r)?.and_then(|l| l.own);
            git::fetch(&p, &r)?;
            let main = git::main_of(&p, &r)?;
            let by_us = match &merge {
                Some(m) => git::known(&p, m)? && git::holds(&p, &main, m)?,
                None => false,
            };
            let there = git::holds(&p, &main, &c)?;
            let again = match by_us || there {
                true => None,
                false => super::asked::with_main(&p, &main, &of)?,
            };
            Ok((road, by_us, there, again))
        });
        let (own, by_us, there, again) = read.await?;
        if let (true, Some(t)) = (by_us, &h.merge) {
            // A stop, or a lost answer, came after main was moved.
            self.handed_merged(h, t, told).await?;
            return Ok(true);
        }
        if there {
            core.handed_kept(o, vec![], |h| {
                h.installs = false;
                h.step = Step::Merged(h.offered.commit.clone());
            })?;
            return Ok(false);
        }
        // Only what main does not hold can be called off.
        if core.land_called_off(o)? {
            core.handed_refused(h, "it was called off")?;
            return Ok(false);
        }
        let Some(own) = own else {
            core.handed_refused(
                h,
                "this Theseus does not merge into the project's main any more",
            )?;
            return Ok(false);
        };
        // Main moved under it, in a file of its own that is guarded or a test, and the two fit: merged and tested again with main in
        // it, with no new review. Where his press named the commit before, he is asked about this one.
        if let Some(c) = again {
            core.handed_kept(o, vec![], |h| {
                h.offered.commit = c;
                h.offered.review.push_str(WITH_MAIN);
            })?;
            return Ok(false);
        }
        self.keel = match h.protected.trim().is_empty() || o.signed {
            true => KeelRange::Main,
            false => match core.handed_pressed(o)? {
                Ok(pressed) => KeelRange::Pressed(pressed),
                Err(why) if o.by_his_request.is_some() => {
                    core.handed_refused(h, why)?;
                    return Ok(false);
                }
                Err(why) => {
                    tracing::info!(name = %o.name, why, "self-handed: his yes is asked for again");
                    core.handed_kept(o, vec![], |h| h.step = Step::Open)?;
                    return Ok(false);
                }
            },
        };
        self.handed = Some(Landing {
            offered: o.clone(),
            protected: h.protected.clone(),
            own,
        });
        let merged = self.locked(&remote).await?;
        if let Some(why) = self.held.take() {
            core.handed_refused(h, &why)?;
            return Ok(false);
        }
        if merged.is_none() {
            return Ok(false);
        }
        let now = Book::read(&core.store)?;
        let now = (now.handed.into_iter().rev()).find(|n| n.offered == *o);
        if let Some((now, Some(t))) = now.map(|n| (n.clone(), n.merge)) {
            self.handed_merged(&now, &t, true).await?;
        }
        Ok(true)
    }

    /// Main holds `t`: written, told where it was not before, and its install handed on.
    async fn handed_merged(&mut self, h: &Handed, t: &Tried, row: bool) -> Result<()> {
        if !row {
            self.joined_as(t, None)?;
        }
        let (o, m) = (&h.offered, t.commit.clone());
        let then = match o.installs {
            Installs::Yes => "It is built and installed now, and Theseus restarts on it.",
            Installs::Asks => "A card asks about installing it.",
            Installs::No => "It is not installed.",
        };
        if o.by_his_request.is_some() {
            // He hears once it serves.
            self.core
                .handed_kept(o, vec![], |h| h.step = Step::Merged(m.clone()))?;
            return self.handed_installs(h, &t.commit).await;
        }
        let note = crate::owner_note::note(
            Note::Fyi,
            &format!("Merged: {}", o.title),
            "main's gate was green on the merge",
            &format!("As {}. {then}", short(&m)),
        );
        self.core.contribute_told(&note, |frame| {
            self.core
                .handed_kept(o, frame, |h| h.step = Step::Merged(m.clone()))
        })?;
        self.handed_installs(h, &t.commit).await
    }

    pub(super) async fn handed_installs(&mut self, h: &Handed, merge: &str) -> Result<()> {
        let remote = remote_of(&self.core.cfg);
        if (self.install_agreed(merge, &remote, h.offered.installs)).await? {
            (self.core).handed_kept(&h.offered, vec![], |h| h.installs = false)?;
        }
        Ok(())
    }

    /// Whether what the commit touches is what his card named, by the guard of the main it is merged on. If not he is asked anew.
    pub(in crate::rsi::join) async fn handed_named(
        &mut self,
        l: &Landing,
        main: &str,
    ) -> Result<bool> {
        let hits = self.protected(main, &l.offered.commit).await?;
        let (now, signed) = (keel::card_lines(&hits), keel::all_signed(&hits));
        let (p, m) = (self.place.clone(), main.to_string());
        if blocking(move || signers::signs(&p, &m)).await? != Some(true) {
            self.hold("keel", signers::NOT_LISTED, Value::Null);
            return Ok(false);
        }
        if now == l.protected && signed == l.offered.signed {
            return self.handed_may_go(l, main).await;
        }
        let why = "main names other protected things in it than his card did, so he is asked again";
        self.stop("merge", why, Value::Null);
        self.core.handed_kept(&l.offered, vec![], |h| {
            h.protected = now;
            h.offered.signed = signed;
            if h.offered.by_his_request.is_none() {
                h.step = Step::Open;
            }
        })?;
        Ok(false)
    }

    /// Whether all of it may be public. What Jev cleared as it was handed in, to the letter, is not asked about again.
    async fn handed_may_go(&mut self, l: &Landing, main: &str) -> Result<bool> {
        let (core, place) = (self.core.clone(), self.place.clone());
        match core.handed_still_public(&place, main, &l.offered).await? {
            Ok(()) => return Ok(true),
            Err(kept @ Kept::Waits(_)) => self.stop("merge", kept.why(), Value::Null),
            Err(kept) => self.hold("merge", kept.why(), Value::Null),
        }
        Ok(false)
    }
}

impl Core {
    fn handed_pressed(&self, o: &Offered) -> Result<Result<Pressed, &'static str>> {
        if o.by_his_request.is_some() {
            return Pressed::asked(&self.store, &self.kernel, o);
        }
        self.contribute_pressed_as("handed", &o.name, &o.commit)
    }
}

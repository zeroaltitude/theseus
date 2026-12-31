//! The revert itself (theseus-pw1q.10), under the join lock the self-join
//! holds, by the road every change of the loop goes (issue 172): fetch, `git
//! revert -m 1 <merge>` as one commit on main (`join::contribute::sending`), its
//! branch and its pull request, a merge of it in a detached tree, main's gate on
//! that through the door with the benches, the signature, the push of main
//! (never forced; main moved merges the same commit again), the row and the
//! owner's notice in one frame, and the install by the self-join's path. One
//! undo for one merge: the book keeps its commit, so a try after a cut one goes
//! on with it.
//!
//! An automatic revert asks `rsi::gate` before every phase and stops on
//! anything but `Allowed`; the owner's veto asks nothing, it is their act. A
//! revert that cannot reach main (a conflict, a red gate, a keel finding, no
//! signing key, main moving every try) posts the owner's card and holds: the
//! change is still on main, and the owner decides.

use std::sync::Arc;

use anyhow::{bail, Result};
use serde_json::{json, Value};
use theseus_protocol::rsi::SelfMode;

use super::attribute::Joined;
use super::{Cause, Seams, UNDOES};
use crate::fact::rsi_join::{SelfJoinReopened, SelfJoinStopped};
use crate::fact::rsi_revert::{SelfReverted, SelfVetoed};
use crate::owner_proof::door;
use crate::rpc::Core;
use crate::rsi::join::contribute::book::{Book, Change, Opened, PullState, Step, Tried};
use crate::rsi::join::contribute::card::Ask;
use crate::rsi::join::contribute::offer::{self, End, Up};
use crate::rsi::join::contribute::ours::{Installs, Joins, Put, Undoing};
use crate::rsi::join::contribute::road::{address, Road};
use crate::rsi::join::contribute::sending::{self, Sending};
use crate::rsi::join::contribute::{undoing, yes};
use crate::rsi::join::install::Started;
use crate::rsi::join::{blocking, git, keel, lock, lock_dir, refused, remote_of, short, TRIES};
use crate::rsi::launch::Launcher;
use crate::rsi::tree::{self, Place, Tree, Verdict};

/// The phase of a revert that waits for GitHub or its key: nothing of it failed, and it goes on when that answers.
pub(super) const WAITS: &str = "pull request";

/// How a revert ended.
#[derive(Debug, Clone, PartialEq)]
pub enum Done {
    /// The revert commit is on main.
    Reverted(String),
    /// It stopped before main, and why. With a `card` the owner's card says so
    /// and the revert is theirs; without one (a halt, a lock that stayed held,
    /// a gate that did not run) nothing was decided and it may be tried again.
    Held {
        phase: String,
        why: String,
        card: bool,
    },
}

/// What there is to do about an undo, on main of now.
enum Undo {
    /// Main holds it: the merge that was about to be pushed when Theseus stopped.
    There(Tried),
    /// A hand merged its pull request, as this commit.
    Hand(String),
    /// The commit that takes the merge back.
    Commit(Sending),
}

impl Core {
    /// Revert `j` off main under the join lock. `fresh` is his own word, just now.
    pub(super) async fn revert_join(
        self: &Arc<Self>,
        seams: &Seams,
        j: &Joined,
        cause: &Cause,
        fresh: bool,
    ) -> Result<Done> {
        let Some(repo) = self.cfg.self_improve.repo.clone() else {
            bail!("[self] repo is not set, so there is no repository to revert in");
        };
        let mut place = self.tools.self_pr.place(&repo);
        let remote = remote_of(&self.cfg);
        let auto = matches!(cause, Cause::Auto { .. });
        if !auto {
            place.launcher = place.launcher.map(Launcher::first);
        }
        let core = self.clone();
        let holder = format!(
            "theseusd self-revert {} (pid {})",
            short(&j.merge),
            std::process::id()
        );
        let held = lock::take(
            &lock_dir(&self.cfg),
            &holder,
            seams.lock_wait,
            seams.lock_every,
            move || auto.then(|| refused(&core)).flatten(),
        )
        .await?;
        let held = match held {
            Ok(h) => h,
            Err(why) => return Ok(self.revert_held(j, "lock", &why, false)),
        };
        // Asked again under the lock: another may have ended it while this one waited.
        if let Some(done) = self.revert_ended(j, fresh)? {
            held.release(&format!("{} had come to its end", short(&j.merge)))?;
            return Ok(done);
        }
        // His word of now lifts what held it before, for every reader: the join's own pass would close it again else.
        if fresh {
            let rec = self.rec(None);
            let lifts = SelfJoinReopened {
                item: j.item.clone(),
                branch: undoing(&j.merge),
                head: j.merge.clone(),
                by: "the owner".into(),
            };
            self.store.append(&[rec.row(&lifts)?])?;
        }
        let done = self.reverting(seams, &place, &remote, j, cause).await;
        // Its pull request and its branch are cleared under the lock: nobody else's look at it could be of before now.
        // GitHub shows a pull request merged a little after main moved.
        for wait in [0, 2, 4] {
            tokio::time::sleep(std::time::Duration::from_secs(wait)).await;
            self.contribute_tidy_undos(&place).await?;
            let open = |u: &Undoing| u.merge == j.merge && !u.gone;
            let ended = matches!(&done, Ok(Done::Reverted(_)));
            if !ended || !self.contribute_undoing()?.iter().any(open) {
                break;
            }
        }
        let said = match &done {
            Ok(Done::Reverted(r)) => format!("reverted {} as {r}", short(&j.merge)),
            Ok(Done::Held { phase, .. }) => {
                format!("stopped reverting {} at {phase}", short(&j.merge))
            }
            Err(e) => format!("failed reverting {}: {e:#}", short(&j.merge)),
        };
        if let Err(e) = held.release(&said) {
            tracing::warn!(error = %format!("{e:#}"), "self-revert: the join lock was not released");
        }
        let done = done?;
        let due = |u: &Undoing| u.merge == j.merge && u.installs;
        if let (Done::Reverted(r), true) = (&done, self.contribute_undoing()?.iter().any(due)) {
            self.undo_installed(seams, j, r, cause).await?;
        }
        Ok(done)
    }

    /// How the revert of `j` ended already, if it did: made, or held for the owner, whose own word of now (`fresh`) lifts
    /// that.
    fn revert_ended(&self, j: &Joined, fresh: bool) -> Result<Option<Done>> {
        let Some(seen) = super::seen(self)? else {
            return Ok(None);
        };
        if let Some((_, revert)) = seen.undone.iter().find(|(m, _)| *m == j.merge) {
            return Ok(Some(Done::Reverted(revert.clone())));
        }
        Ok(
            (!fresh && seen.held.contains(&j.merge)).then(|| Done::Held {
                phase: "lock".into(),
                why: "it was held for the owner meanwhile".into(),
                card: true,
            }),
        )
    }

    /// Under the lock: the tries.
    async fn reverting(
        self: &Arc<Self>,
        seams: &Seams,
        place: &Place,
        remote: &str,
        j: &Joined,
        cause: &Cause,
    ) -> Result<Done> {
        let auto = matches!(cause, Cause::Auto { .. });
        if let Some(held) = self.revert_phase(seams, j, "revert", auto) {
            return Ok(held);
        }
        let mut c = self.undo_change(j, cause)?;
        let cause = &c.undo.clone().unwrap_or_else(|| cause.clone());
        let (cfg, p, r) = (self.cfg.clone(), place.clone(), remote.to_string());
        let l = match blocking(move || Road::of(&cfg, &p, &r)).await {
            Ok(Some(l)) if l.ours() => l,
            Ok(_) => bail!("this install moves no main, so there is none to revert on"),
            Err(e) => return self.undo_waits(j, &mut c, &format!("{e:#}")),
        };
        // Nobody is asked about an undo, so it goes where his yes sent the change, and nowhere the clone was led to since.
        let joined = Book::read(&self.store)?;
        let joined = joined
            .find(&j.branch, &j.head)
            .and_then(|c| c.agreed.as_ref());
        if [joined, c.agreed.as_ref()]
            .into_iter()
            .flatten()
            .any(|a| !a.goes_by(&l))
        {
            let why = format!(
                "the change was joined to another place than {}, which main is pushed to now",
                l.home
            );
            return self.undo_waits(j, &mut c, &why);
        }
        let w = match self.contribute_way(&l, place).await {
            Ok(w) => w,
            Err(no) => return self.undo_waits(j, &mut c, &no.why),
        };
        if joined.is_some_and(|a| !a.still(&l, &w.by)) {
            let why = "the name or the address a commit is made with is not the one his card of that change showed";
            return self.undo_waits(j, &mut c, why);
        }
        let mut put = Put {
            l,
            w,
            s: Sending::default(),
            c,
        };
        for attempt in 1..=TRIES {
            if attempt > 1 {
                if let Some(held) = self.revert_phase(seams, j, "revert", auto) {
                    return Ok(held);
                }
            }
            // A hand may have merged it while nobody looked. That it was closed is for the lookup before it goes up, which
            // knows the one closing that his word lifted.
            if let Some(Ask::Send { sending: s, .. }) = &put.c.agreed {
                let was = put.c.pull.as_ref();
                match offer::stands(&put.l, &put.w, s, was).await {
                    Ok((None, Some(now))) if matches!(now.state, PullState::Accepted(_)) => {
                        put.c.pull = Some(now);
                    }
                    Ok(_) => {}
                    Err(e) => return self.undo_waits(j, &mut put.c, &e.message),
                }
            }
            let undo = {
                let (p, r, jj, put) = (place.clone(), remote.to_string(), j.clone(), put.clone());
                let why = reason(cause);
                let theirs = self.takes_on_main()?;
                blocking(move || undo_of(&p, &r, &jj, &put, why, &theirs)).await?
            };
            match undo {
                Err(why) => return Ok(self.revert_held(j, "revert", &why, true)),
                Ok(Undo::There(t)) => {
                    let secs = t.numbers["gate_secs"].as_u64().unwrap_or(0);
                    self.revert_recorded(j, cause, &t.commit, Some(secs))?;
                    return Ok(Done::Reverted(t.commit));
                }
                // Taken back all the same: nothing is said of a gate, and nothing is installed that none judged.
                Ok(Undo::Hand(m)) => {
                    put.c.here = Step::Done;
                    Book::update(&self.store, |b| b.pass(&put.c))?;
                    self.revert_recorded(j, cause, &m, None)?;
                    return Ok(Done::Reverted(m));
                }
                Ok(Undo::Commit(s)) => {
                    if let Some(done) = self.undo_up(place, j, &mut put, s).await? {
                        return Ok(done);
                    }
                }
            }
            if let Some(done) = self
                .undo_landed(seams, place, remote, (j, cause), &mut put)
                .await?
            {
                return Ok(done);
            }
        }
        let why = format!("main moved before each of {TRIES} pushes");
        Ok(self.revert_held(j, "push", &why, true))
    }

    /// The undo of `j` as the book has it, or a new one.
    fn undo_change(&self, j: &Joined, cause: &Cause) -> Result<Change> {
        let branch = undoing(&j.merge);
        let known = Book::read(&self.store)?.find(&branch, &j.merge).cloned();
        // The owner's word stays his, whatever turns red meanwhile.
        let his = known.as_ref().and_then(|c| c.undo.clone());
        let his = his.filter(|u| matches!(u, Cause::Veto { .. }));
        let c = Change {
            undo: Some(his.unwrap_or_else(|| cause.clone())),
            ..known.unwrap_or(Change {
                branch,
                head: j.merge.clone(),
                item: j.item.clone(),
                title: format!("the undo of {}", short(&j.merge)),
                at_ms: theseus_protocol::now_unix_ms(),
                ..Change::default()
            })
        };
        Book::update(&self.store, |b| b.pass(&c))?;
        Ok(c)
    }

    /// It waits for GitHub or its key: the owner is told once for each reason, with the way to do it by hand.
    fn undo_waits(&self, j: &Joined, c: &mut Change, why: &str) -> Result<Done> {
        if c.waits.as_deref() != Some(why) {
            c.waits = Some(why.to_string());
            Book::update(&self.store, |b| b.pass(c))?;
            let said = crate::owner_note::note(
                crate::owner_note::Kind::Action,
                &format!(
                    "Theseus has not taken back its change {} yet",
                    crate::owner_note::change_called(&j.branch)
                ),
                &format!("It waits: {why}."),
                match self.cfg.self_improve.mode == SelfMode::Act {
                    true => "The change is still in. Theseus goes on by itself; if it cannot wait, take it out by hand.",
                    false => "The change is still in. Self-improvement is off, so say it again once that is mended, or take \
                              it out by hand.",
                },
            );
            let by_hand = format!("`git revert -m 1 {}`", j.merge);
            self.revert_card(crate::owner_note::detailed(&said, &[&by_hand]));
        }
        Ok(self.revert_held(j, WAITS, why, false))
    }

    /// The undo's branch and pull request, as every change's (`offer`). None when they are there.
    async fn undo_up(
        &self,
        place: &Place,
        j: &Joined,
        put: &mut Put,
        s: Sending,
    ) -> Result<Option<Done>> {
        let is = matches!(&put.c.agreed, Some(a @ Ask::Send { sending, .. })
            if *sending == s && a.still(&put.l, &put.w.by));
        let ask = if is {
            put.c.agreed.clone()
        } else {
            // Another commit than the one that is up: that one is told so first.
            if put.c.agreed.is_some() && !put.c.gone {
                let end = End::Out(offer::REPLACED);
                let down = self.contribute_ended(&put.l, &put.w, place, &put.c, &end);
                if !down.await? {
                    return self
                        .undo_waits(j, &mut put.c, "GitHub did not answer")
                        .map(Some);
                }
            }
            Some(Ask::Send {
                login: put.w.by.0.clone(),
                root: put.l.root.clone().unwrap_or_default(),
                fork: put.l.home.clone(),
                propose: put.l.proposes(),
                body: s.text.clone(),
                tests: Box::default(),
                sending: s.clone(),
                joins: Some(Box::new(Joins {
                    address: put.w.by.1.clone(),
                    protected: String::new(),
                    installs: Installs::No,
                    unread: false,
                })),
            })
        };
        if let Some(ask) = ask {
            put.c.agree(ask);
        }
        put.s = s;
        Book::update(&self.store, |b| b.pass(&put.c))?;
        let known = put.c.pull.as_ref().map(|p| p.number);
        let what = (&put.s, put.s.text.as_str());
        let up = offer::put_up(
            &put.l,
            &put.w,
            place,
            what,
            (known, put.c.again.as_deref()),
            &yes::pressed(),
        )
        .await?;
        let why = match up {
            Up::There(p) => {
                let root = put.l.root.clone().unwrap_or_default();
                put.c.is_up(p.map(|p| Opened::of(&root, &p)));
                Book::update(&self.store, |b| b.pass(&put.c))?;
                return Ok(None);
            }
            // Which one, and which closing, is kept: his next word lifts this one.
            Up::Closed(p) => {
                let root = put.l.root.clone().unwrap_or_default();
                put.c.pull = Some(Opened::of(&root, &p));
                Book::update(&self.store, |b| b.pass(&put.c))?;
                format!("its pull request was closed on GitHub ({})", p.url)
            }
            Up::Another(p) => format!("the pull request GitHub names is not this one's: {}", p.url),
            Up::Branch(offer::TAKEN) => offer::TAKEN.words().to_string(),
            Up::Branch(why) => return self.undo_waits(j, &mut put.c, why.words()).map(Some),
            Up::Refused(e) if e.status == Some(422) => {
                format!("GitHub did not take its pull request ({})", e.message)
            }
            Up::Refused(e) | Up::Unknown(e) => {
                let why = self.tools.scrubber.scrub(&e.message).0;
                return self.undo_waits(j, &mut put.c, &why).map(Some);
            }
        };
        Ok(Some(self.revert_held(j, "push", &why, true)))
    }

    /// The merge of an undo that is up, its gate, its signature and the push. None when main moved and it is to be merged
    /// again.
    async fn undo_landed(
        self: &Arc<Self>,
        seams: &Seams,
        place: &Place,
        remote: &str,
        (j, cause): (&Joined, &Cause),
        put: &mut Put,
    ) -> Result<Option<Done>> {
        let auto = matches!(cause, Cause::Auto { .. });
        let (t, base) = {
            let (p, r, s, m) = (
                place.clone(),
                remote.to_string(),
                put.s.commit.clone(),
                put.undo_message(),
            );
            let name = j.branch.clone();
            blocking(move || {
                let base = git::main_of(&p, &r)?;
                let t = git::detached(&p, "revert", &name, &base)?;
                match git::merge(&p, &t, &s, &m) {
                    Ok(_) => Ok((t, base)),
                    Err(e) => {
                        let _ = tree::close(&p, &t);
                        Err(e)
                    }
                }
            })
            .await?
        };
        let done = self.undo_gated(seams, place, j, (auto, &base), &t).await;
        let (signed, secs) = match done {
            Ok(Ok(s)) => s,
            Ok(Err(held)) => {
                let _ = tree::close(place, &t);
                return Ok(Some(held));
            }
            Err(e) => {
                let _ = tree::close(place, &t);
                return Err(e);
            }
        };
        let stop = match self.revert_phase(seams, j, "push", auto) {
            Some(held) => Some(held),
            None => match offer::stands(&put.l, &put.w, &put.s, put.c.pull.as_ref()).await {
                Ok((None, now)) => {
                    put.c.pull = now.or(put.c.pull.take());
                    // Merged by a hand while the gate ran: the next try finds how.
                    if put.c.by_hand().is_some() {
                        let _ = tree::close(place, &t);
                        return Ok(None);
                    }
                    None
                }
                Ok((Some(why), _)) => Some(self.revert_held(j, "push", &why, true)),
                Err(e) => Some(self.undo_waits(j, &mut put.c, &e.message)?),
            },
        };
        if let Some(held) = stop {
            let _ = tree::close(place, &t);
            return Ok(Some(held));
        }
        let (p, b, s) = (place.clone(), base.clone(), signed.clone());
        let judged = match blocking(move || door::judged(&p, &b, &s, None, None)).await? {
            Ok(judged) => judged,
            Err(why) => {
                let _ = tree::close(place, &t);
                return Ok(Some(self.revert_held(j, "keel", &why, true)));
            }
        };
        put.c.merge = Some(Tried {
            commit: signed.clone(),
            gate: Verdict::Green.name().into(),
            numbers: json!({"gate_secs": secs, "base": base}),
        });
        put.c.here = Step::Agreed;
        Book::update(&self.store, |b| b.pass(&put.c))?;
        let (p, r) = (place.clone(), remote.to_string());
        let to = put.l.own.clone().unwrap_or_else(|| r.clone());
        let pushed = blocking(move || door::push_main(&p, (&r, &to), &judged)).await;
        let _ = tree::close(place, &t);
        Ok(match pushed {
            Ok(git::Pushed::Done) => {
                self.revert_recorded(j, cause, &signed, Some(secs))?;
                Some(Done::Reverted(signed))
            }
            Ok(git::Pushed::Moved(_)) => None,
            Ok(git::Pushed::Unknown(why)) => Some(self.undo_waits(j, &mut put.c, &why)?),
            Err(e) => Some(self.revert_held(j, "push", &format!("{e:#}"), true)),
        })
    }

    /// Main's gate on an undo's merge in `t`, then its signature: the signed commit and the gate's seconds, or where it
    /// stopped.
    async fn undo_gated(
        self: &Arc<Self>,
        seams: &Seams,
        place: &Place,
        j: &Joined,
        (auto, base): (bool, &str),
        t: &Tree,
    ) -> Result<std::result::Result<(String, u64), Done>> {
        if let Some(held) = self.revert_phase(seams, j, "gate", auto) {
            return Ok(Err(held));
        }
        if auto {
            // No review reads an undo, so nobody has said that the tests it takes away may go (issue 174). His own
            // word is one.
            let (p, dir, b) = (place.clone(), t.dir.clone(), base.to_string());
            let named = blocking(move || {
                let head = p.git_ok(&dir, &["rev-parse", "HEAD"])?;
                keel::tests_named(&p, &b, &b, &head)
            });
            let named: Vec<String> = named.await?.into_iter().map(|t| t.said).collect();
            if !named.is_empty() {
                let why = format!(
                    "it takes away or changes tests, so it needs the owner's yes: {}",
                    named.join("; ")
                );
                return Ok(Err(self.revert_held(j, "keel", &why, true)));
            }
        }
        let run = match tree::gate_with_benches(place, t).await {
            Ok(tree::Gated::Ran(r)) => r,
            Ok(tree::Gated::Stopped(why)) => {
                let why = format!("stopped while main's gate on the revert waited: {why}");
                return Ok(Err(self.revert_held(j, "gate", &why, false)));
            }
            Err(e) => {
                let why = format!("main's gate on the revert did not run: {e:#}");
                return Ok(Err(self.revert_held(j, "gate", &why, false)));
            }
        };
        if run.verdict != Verdict::Green {
            let phase = if run.verdict == Verdict::Keel {
                "keel"
            } else {
                "gate"
            };
            let why = format!(
                "main's gate on the revert is {} (exit {:?}), so it needs the owner's yes; \
                 gate log {}",
                run.verdict.name(),
                run.exit,
                run.log.display()
            );
            return Ok(Err(self.revert_held(j, phase, &why, true)));
        }
        if let Some(held) = self.revert_phase(seams, j, "sign", auto) {
            return Ok(Err(held));
        }
        let Some(key) = git::signing_key(place) else {
            let why = "[self] repo names no user.signingkey, and an unsigned commit never \
                       reaches main";
            return Ok(Err(self.revert_held(j, "sign", why, true)));
        };
        let (p, tt) = (place.clone(), t.clone());
        Ok(match blocking(move || git::sign(&p, &tt, &key)).await {
            Ok(s) => Ok((s, run.secs)),
            Err(e) => Err(self.revert_held(j, "sign", &format!("{e:#}"), true)),
        })
    }

    /// Before a phase: the test's hook, then (an automatic revert) the gate.
    fn revert_phase(&self, seams: &Seams, j: &Joined, name: &str, auto: bool) -> Option<Done> {
        if let Some(f) = &seams.on_phase {
            f(name);
        }
        let why = if auto { refused(self) } else { None }?;
        Some(self.revert_held(j, name, &why, false))
    }

    /// A stop: the row, and (`card`) the owner's card.
    fn revert_held(&self, j: &Joined, phase: &str, why: &str, card: bool) -> Done {
        self.rec(None).record(&SelfJoinStopped {
            branch: format!("revert {}", short(&j.merge)),
            head: j.merge.clone(),
            phase: phase.into(),
            why: why.into(),
            numbers: if card {
                json!({"held": true})
            } else {
                Value::Null
            },
        });
        if card {
            self.revert_card(held_text(j, phase, why));
        }
        Done::Held {
            phase: phase.into(),
            why: why.into(),
            card,
        }
    }

    fn revert_card(&self, text: String) {
        let sent = (|| -> Result<()> {
            let (post, frame) = self
                .outbox
                .stage_to_operator(None, json!({"kind": "self_join", "text": text}))?;
            self.store.append(&frame)?;
            self.outbox.posted(&post);
            Ok(())
        })();
        if let Err(e) = sent {
            tracing::warn!(error = %format!("{e:#}"), "self-revert: the owner's card was not posted");
        }
    }

    /// The row and the owner's notice, in one frame; then the fact's sentences. No seconds of a gate: a hand merged it.
    fn revert_recorded(
        &self,
        j: &Joined,
        cause: &Cause,
        revert: &str,
        gate_secs: Option<u64>,
    ) -> Result<()> {
        let window = self.cfg.self_improve.revert_window_hours;
        match cause {
            Cause::Auto {
                signal,
                detail,
                tested,
            } => {
                let f = SelfReverted {
                    merge: j.merge.clone(),
                    revert: revert.into(),
                    signal: signal.clone(),
                    window,
                    branch: j.branch.clone(),
                    item: j.item.clone(),
                    numbers: json!({"detail": detail, "bisected": tested, "by_hand": gate_secs.is_none(),
                                    "gate_secs": gate_secs.unwrap_or(0).to_string()}),
                };
                let text = reverted_text(
                    j,
                    revert,
                    signal,
                    window,
                    detail,
                    *tested,
                    gate_secs.map(|_| self.cfg.self_improve.install.standing_ok()),
                );
                self.write_with_notice(&f, text, false)
            }
            Cause::Veto { by, place, dropped } => {
                let f = SelfVetoed {
                    merge: j.merge.clone(),
                    revert: revert.into(),
                    by: by.clone(),
                    place: place.clone(),
                    branch: j.branch.clone(),
                    item: j.item.clone(),
                    dropped: *dropped,
                };
                let text = vetoed_text(j, revert);
                // The answer to his own veto: the conversation's, in his DM (issue 100).
                self.write_with_notice(&f, text, true)
            }
        }
    }

    fn write_with_notice<F: crate::fact::Fact>(
        &self,
        fact: &F,
        text: String,
        conversational: bool,
    ) -> Result<()> {
        let rec = self.rec(None);
        let mut body = json!({"kind": "self_join", "text": text});
        if conversational {
            body[crate::outbox::ANNOUNCE_KEY] = false.into();
        }
        // Not written, it is not done: the next try finds main as it is, and writes it then.
        let (post, mut frame) = self.outbox.stage_to_operator(None, body)?;
        frame.push(rec.row(fact)?);
        self.store.append(&frame)?;
        self.outbox.posted(&post);
        rec.announce(fact);
        Ok(())
    }

    /// What is left of an undo that came to its end (`revert`, or empty for one that is held): its pull request, its branch
    /// and its install, under the lock. Nothing when another holds that: whoever does clears it.
    pub(super) async fn undo_finished(
        self: &Arc<Self>,
        seams: &Seams,
        j: &Joined,
        revert: &str,
    ) -> Result<()> {
        let Some(u) = (self.contribute_undoing()?.into_iter()).find(|u| u.merge == j.merge) else {
            return Ok(());
        };
        let Some(repo) = self.cfg.self_improve.repo.clone() else {
            return Ok(());
        };
        if !u.gone {
            let holder = format!(
                "theseusd self-revert {} (pid {})",
                short(&j.merge),
                std::process::id()
            );
            let dir = lock_dir(&self.cfg);
            if let Ok(held) = blocking(move || lock::try_take(&dir, &holder)).await? {
                let done = self
                    .contribute_tidy_undos(&self.tools.self_pr.place(&repo))
                    .await;
                held.release("what was left of it was cleared")?;
                done?;
            }
        }
        match u.installs && !revert.is_empty() {
            true => self.undo_installed(seams, j, revert, &u.cause).await,
            false => Ok(()),
        }
    }

    /// Hand the undo `revert` to its install, when the setting has it and it is not there yet: while it is main's head, is
    /// not what runs, and no other install is under way.
    pub(super) async fn undo_installed(
        self: &Arc<Self>,
        seams: &Seams,
        j: &Joined,
        revert: &str,
        cause: &Cause,
    ) -> Result<()> {
        let auto = matches!(cause, Cause::Auto { .. });
        let Some(repo) = self.cfg.self_improve.repo.clone() else {
            return Ok(());
        };
        let place = self.tools.self_pr.place(&repo);
        if self.install_blocked().is_some() || (auto && refused(self).is_some()) {
            return Ok(());
        }
        let (p, r, m) = (place.clone(), remote_of(&self.cfg), revert.to_string());
        let newest = blocking(move || {
            git::fetch(&p, &r)?;
            Ok(git::main_of(&p, &r)? == m)
        })
        .await?;
        let runs = self.runs_commit().as_deref() == Some(revert);
        if newest && !runs && self.cfg.self_improve.install.standing_ok() {
            let (p, i, r) = (place, seams.installer.clone(), revert.to_string());
            let what = crate::rsi::pipeline::Installing {
                item: j.item.clone(),
                title: format!("the undo of {}", short(&j.merge)),
                branch: undoing(&j.merge),
                merge: revert.to_string(),
                since_ms: theseus_protocol::now_unix_ms(),
                unit: None,
                root_helper: false,
            };
            match self.install_started(what, move || i.start(&p, &r)).await {
                Ok(Started::Unit(_)) => {}
                // The service runs a build the loop cannot replace: the revert is on main and
                // is not what runs, and the owner is told so, with the one step.
                Ok(Started::NotInstalled(n)) => {
                    if let Err(e) = self.self_install_not_installed("", "", revert, &n) {
                        tracing::warn!(error = %format!("{e:#}"),
                            "self-revert: the not-installed notice was not written");
                    }
                }
                Err(e) => {
                    let why = format!("the install did not start: {e:#}");
                    self.revert_held(j, "install", &why, false);
                }
            }
        }
        self.contribute_installed(&j.merge)
    }
}

/// Why, as anybody may read it: the signal's own words stay in the owner's notice.
fn reason(cause: &Cause) -> &'static str {
    match cause {
        Cause::Veto { .. } => "on the maintainer's word",
        Cause::Auto { signal, .. } => match signal.as_str() {
            "gate" => "because the project's checks went red after it",
            "bench" => "because a measured time went over its limit after it",
            _ => "because errors rose after it",
        },
    }
}

/// What a merge on main is called, from its own first line, which is public: no branch and no item of the loop's.
fn called(p: &Place, j: &Joined) -> Result<String> {
    let line = p.git_ok(&p.repo, &["show", "-s", "--format=%s", &j.merge])?;
    let title = line.split_once(": ").map_or("", |(_, t)| t);
    Ok(sending::title_of(title, &j.item))
}

/// Whether `commit` came to main with one of the takes `theirs`, and not before it.
fn came_with(p: &Place, commit: &str, theirs: &[(String, String)]) -> Result<bool> {
    for (merge, head) in theirs {
        let known = git::known(p, merge)? && git::known(p, head)?;
        if known && git::holds(p, head, commit)? && !git::holds(p, &format!("{merge}^1"), commit)? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Fetch, check the merge is on main, and find or make the commit that takes it back; or why not (a conflict, or not on
/// main). The one the book has is used again while it still fits main. `theirs`: what was taken from other people, as its merge and what
/// was offered.
fn undo_of(
    p: &Place,
    remote: &str,
    j: &Joined,
    put: &Put,
    why: &str,
    theirs: &[(String, String)],
) -> Result<std::result::Result<Undo, String>> {
    git::fetch(p, remote)?;
    // The undo is made on what came, so that came from where the undo goes: GitHub was asked since the address was read.
    if put.l.own.as_deref() != Some(address(p, remote)?.as_str()) {
        bail!("the clone was led to another address of main meanwhile");
    }
    let base = git::main_of(p, remote)?;
    if !git::holds(p, &base, &j.merge)? {
        return Ok(Err(format!("{} is not on main", short(&j.merge))));
    }
    if let Some(t) = &put.c.merge {
        if git::known(p, &t.commit)? && git::holds(p, &base, &t.commit)? {
            return Ok(Ok(Undo::There(t.clone())));
        }
    }
    let up = put.c.agreed.as_ref().filter(|a| a.still(&put.l, &put.w.by));
    if let Some(m) = put.c.by_hand().filter(|_| up.is_some()) {
        return match git::known(p, &m)? && git::holds(p, &base, &m)? {
            true => Ok(Ok(Undo::Hand(m))),
            false => bail!("GitHub says it was merged as {m}, which main does not hold yet"),
        };
    }
    // A revert whose row was never written must not be made again: its message names the join it undoes. The words of a commit that came
    // with somebody else's pull request undo nothing (issue 180).
    let named = p.git_ok(
        &p.repo,
        &[
            "log",
            "--format=%H",
            "--fixed-strings",
            &format!("--grep={UNDOES} {}", j.merge),
            &base,
        ],
    )?;
    let mut undone = None;
    for x in named.lines() {
        if !came_with(p, x, theirs)? {
            undone = Some(x);
            break;
        }
    }
    if let Some(undone) = undone {
        return Ok(Err(format!(
            "{} is already reverted on main by {}, though no row says so: check main, and do \
             not revert it again",
            short(&j.merge),
            short(undone)
        )));
    }
    // The one that is up, where it is up: what it stands on is part of what is sent, so main holds that, or it is made anew.
    let stands = |s: &Sending| -> Result<bool> {
        Ok(git::known(p, &s.base)? && git::holds(p, &base, &s.base)?)
    };
    if let Some(Ask::Send { sending: s, .. }) = up {
        if git::known(p, &s.commit)? && stands(s)? && git::dry_run(p, &base, &s.commit)?.is_ok() {
            return Ok(Ok(Undo::Commit(s.clone())));
        }
    }
    let t = git::detached(p, "revert", &j.branch, &base)?;
    let made = (|| -> Result<std::result::Result<String, String>> {
        let who = p.ident_args();
        let mut args: Vec<&str> = who.iter().map(String::as_str).collect();
        args.extend(["-c", "commit.gpgsign=false"]);
        args.extend(["revert", "-m", "1", "--no-commit", &j.merge]);
        if p.git(&t.dir, &args)?.status.success() {
            return Ok(Ok(p.git_ok(&t.dir, &["write-tree"])?));
        }
        let paths = p
            .git_ok(&t.dir, &["diff", "--name-only", "--diff-filter=U"])
            .unwrap_or_default();
        let _ = p.git(&t.dir, &["revert", "--abort"]);
        Ok(Err(format!(
            "reverting {} conflicts with what came after it, in {}",
            short(&j.merge),
            paths.lines().collect::<Vec<_>>().join(", ")
        )))
    })();
    let _ = tree::close(p, &t);
    let tree = match made? {
        Ok(tree) => tree,
        Err(why) => return Ok(Err(why)),
    };
    let title = format!("Take back: {}", called(p, j)?);
    let text = format!(
        "This {UNDOES} {}, {why}. Everything in it was public before.",
        j.merge
    );
    let by = (put.w.by.0.as_str(), put.w.by.1.as_str());
    let s = sending::undoing(p, (&tree, &base), (&title, &text), by)?;
    Ok(Ok(Undo::Commit(s)))
}

/// The card for a revert that stopped (theseus-x8b9k).
pub(crate) fn held_text(j: &Joined, phase: &str, why: &str) -> String {
    let said = crate::owner_note::note(
        crate::owner_note::Kind::Action,
        &format!(
            "Theseus could not take back its change {}",
            crate::owner_note::change_called(&j.branch)
        ),
        &format!("The change is still in. Taking it back stopped at the {phase}: {why}."),
        "If you agree that it should go, take it out by hand.",
    );
    crate::owner_note::detailed(
        &said,
        &[
            &format!("`git revert -m 1 {}`", j.merge),
            &format!("branch {}, item {}", j.branch, j.item),
        ],
    )
}

/// The notice of an automatic revert.
pub(crate) fn reverted_text(
    j: &Joined,
    revert: &str,
    signal: &str,
    window: impl std::fmt::Display,
    detail: &str,
    tested: u32,
    install: Option<bool>,
) -> String {
    let found = match tested {
        0 => "by time: nothing else came between".to_string(),
        n => format!(
            "by testing {}",
            crate::narrative::count(u64::from(n), "commit", "commits")
        ),
    };
    // An FYI: the loop's own act, on its own signal, asking nothing (issue 100).
    let said = crate::owner_note::note(
        crate::owner_note::Kind::Fyi,
        &format!(
            "Theseus took back its own change {}",
            crate::owner_note::change_called(&j.branch)
        ),
        &format!("Within {window} hours of it something went wrong: {detail}."),
        match install {
            Some(true) => "It is undone, tested and joined, and is being installed now. Nothing waits for you.",
            Some(false) => "It is undone, tested and joined. Nothing waits for you.",
            None => "It is undone, by the merge you made of it on GitHub. What runs has the change still, until the next install.",
        },
    );
    let (m, r) = (short(&j.merge), short(revert));
    crate::owner_note::detailed(
        &said,
        &[
            &format!("the {signal} signal, found {found}"),
            &format!(
                "branch {}, item {}, joined as {m}, undone as {r}",
                j.branch, j.item
            ),
            &format!("to put it back: `git revert -m 1 {r}`"),
        ],
    )
}

/// The notice of the owner's veto, done.
pub(crate) fn vetoed_text(j: &Joined, revert: &str) -> String {
    let said = crate::owner_note::note(
        crate::owner_note::Kind::Fyi,
        &format!(
            "As you said, Theseus's change {} is taken back",
            crate::owner_note::change_called(&j.branch)
        ),
        "It is out again, and Theseus will not try it a second time.",
        "",
    );
    crate::owner_note::detailed(
        &said,
        &[&format!(
            "branch {}, item {}, joined as {}, undone as {}",
            j.branch,
            j.item,
            short(&j.merge),
            short(revert)
        )],
    )
}

//! The road where the root is this install's own (issue 172): the same commit made for sending, the same check, the same
//! branch and pull request as a contributor's, on one card; and then the merge, which is Theseus's here (`joining`).
//!
//! The card is the one publication the owner is asked about (issue 53): no branch, pull request or title is on GitHub
//! before his yes, no setting answers it, and nothing expires it. His yes is for exactly what it named ([`Joins`] and the
//! rest of the [`Ask`]); whatever of that is another by the time it is used is asked again. His no holds the head in the
//! answer's own frame (`card::contribute_settle`).

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::book::{Book, Change, Opened, PullState, Step, Tried};
use super::card::{Ask, Stands};
use super::offer::{self, End, Up};
use super::push::Pushed;
use super::road::{Road, Way};
use super::sending::{self, Sending, Unfit};
use super::{yes, Kept, PHASE};
use crate::fact::rsi_join::{SelfJoinStopped, SelfJoined};
use crate::rpc::Core;
use crate::rsi::join::{blocking, git, keel, Run};
use crate::rsi::signers;

/// What the owner's yes does after main is moved (issue 111): the card says it at its top.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Installs {
    /// `[self] install = "auto"` (or the legacy standing word where the loop can install): the
    /// change is installed and Theseus restarts on it, with no second card.
    Yes,
    /// A root-owned layout under `"ask"`: the install is a second card.
    Asks,
    /// Not installed by this yes.
    #[default]
    No,
}

impl Installs {
    /// From the setting and whether the install needs the administrator's helper.
    pub fn of(install: crate::config::self_improve::SelfInstall, root: bool) -> Self {
        use crate::config::self_improve::SelfInstall;
        match (install, root) {
            (SelfInstall::Off, _) => Installs::No,
            (SelfInstall::Auto, _) => Installs::Yes,
            (SelfInstall::Ask | SelfInstall::Legacy, true) => Installs::Asks,
            (SelfInstall::Legacy, false) => Installs::Yes,
            (SelfInstall::Ask, false) => Installs::No,
        }
    }

    /// The card's first words.
    pub fn first(self) -> &'static str {
        match self {
            Installs::Yes => {
                "Yes publishes this change to main AND installs it: Theseus builds it and restarts on \
                 it, with no second card."
            }
            Installs::Asks => {
                "Yes publishes this change to main. Installing it is a second card (the \
                 administrator's helper asks)."
            }
            Installs::No => "Yes publishes this change to main. It is not installed by this yes.",
        }
    }
}

/// What a yes is for besides what is sent, where Theseus merges it itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Joins {
    /// The address the commit is by.
    pub address: String,
    /// Every protected thing it touches, in plain words (`keel::card_lines`); empty for none (issue 111). The press on a
    /// card that names any is main's keel guard's acknowledgement for this commit alone.
    pub protected: String,
    pub installs: Installs,
    /// No second model read it (`join::unreviewed`): a yes to one that was read is none to this.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unread: bool,
}

/// How the names end of those who say what may be public, and are no reviewers of the code.
pub(in crate::rsi::join) const PUBLIC: &str = "what may be public";
/// Why a change gets no card at all.
const ALONE: &str =
    "it changes what only your 1Password signature passes, at the PC, and no press in Discord does";

/// What the card says of the checks before it, which it came through or was never asked.
const CHECKED: &str = "Checked first: it holds none of the secrets Theseus knows; and Jev, who was asked about every added line, every \
                       file's name and every word of its text, judged that it reveals nothing private about you, another person or \
                       an organization. That is a judgment, and it can be wrong.";

impl Joins {
    /// The card's first words, its last, and what a yes does in one line.
    pub(super) fn words(&self, l: &Road, s: &Sending) -> (String, String, String) {
        let to = &l.home;
        let at = match &l.root {
            Some(root) => format!(
                "a branch and a pull request on {root}, on GitHub, where anyone can read them, then main"
            ),
            None => format!(
                "a branch on {to}, then main (it is not on GitHub, so there is no pull request)"
            ),
        };
        let touches = match self.protected.trim().is_empty() {
            false => format!(
                "It changes guarded code. Approve asks for the code from your authenticator app; with it your yes stands \
                 for your signature on each of these, for this commit only:\n{}",
                self.protected.trim_end()
            ),
            true => "It touches nothing protected.".to_string(),
        };
        let first = format!(
            "{}\n{touches}\n{CHECKED}\n\nMerge this fix into main? {}\n\nYes: {at}, once the project's gate has accepted the \
             merge. No: nothing is sent, and you are not asked again. This answer is for this commit only.",
            self.installs.first(),
            s.asked()
        );
        let ends = match &l.root {
            Some(_) => format!(
                "\n\nLater the pull request ends with one of these lines:\n{}",
                offer::ends()
            ),
            None => "\n".into(),
        };
        let last = format!(
            "{ends}\nOn main it is one signed merge commit, with this message:\n\n{}",
            message(
                s,
                l.root.as_ref().map(|_| "(its number)".to_string()),
                self.unread
            )
        );
        let yes = match self.installs {
            Installs::Yes => format!("puts it on {to}, merges it into main, and installs it."),
            _ => format!("puts it on {to} and merges it into main."),
        };
        (first, last, yes)
    }
}

/// The message of the merge of `s`, whole.
fn message(s: &Sending, pull: Option<String>, unread: bool) -> String {
    let read = match unread {
        true => "no other model reviewed it",
        false => "another model reviewed it",
    };
    format!(
        "{}\n\nTheseus's own change: {read}, its test fails without it, and the project's gate accepted \
         this merge.",
        title_of_merge(s, pull)
    )
}

/// The first line of the merge of `s`.
fn title_of_merge(s: &Sending, pull: Option<String>) -> String {
    let pull = pull
        .map(|n| format!(" (pull request #{n})"))
        .unwrap_or_default();
    format!("Merge {}{pull}: {}", s.branch, s.title)
}

/// A change of ours that was agreed to and is on GitHub: what the merge works from.
#[derive(Clone)]
pub(in crate::rsi) struct Put {
    pub l: Road,
    pub w: Way,
    pub s: Sending,
    pub c: Change,
}

/// How a change that is up stands, asked again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::rsi::join) enum Still {
    /// As he agreed to it.
    Open,
    /// A hand merged it: main says how.
    Merged,
    /// It ended, or cannot be said just now; that is written.
    Ended,
}

impl Put {
    /// The merge commit's message: nothing in it that was not on the card.
    pub fn message(&self) -> String {
        let unread = matches!(&self.c.agreed, Some(Ask::Send { joins: Some(j), .. }) if j.unread);
        let pull = self.c.pull.as_ref().map(|p| p.number.to_string());
        message(&self.s, pull, unread)
    }

    /// The same, of an undo.
    pub fn undo_message(&self) -> String {
        let pull = self.c.pull.as_ref().map(|p| p.number.to_string());
        format!(
            "{}\n\nTheseus took back a change of its own, and the project's gate accepted this merge.",
            title_of_merge(&self.s, pull)
        )
    }
}

impl Run<'_> {
    /// An accepted change to this install's own root, as far as it goes now: its card, its pull request, its merge and
    /// its install. True when it was merged.
    pub(super) async fn ours(&mut self, l: &Road, remote: &str) -> Result<bool> {
        if !self.phase("keel") || self.on_main(remote).await? {
            return Ok(false);
        }
        let mut c = self.change()?;
        // Main may hold it already, by the merge that was about to be pushed when Theseus stopped or lost the answer: that
        // is written before anything is asked of anybody.
        if let Some(t) = self.landed_before(&c, remote).await? {
            let pull = c.pull.as_ref().map(|p| p.url.clone());
            self.joined_as(&t, pull)?;
            self.installs_left(&t.commit, remote).await?;
            return Ok(true);
        }
        // His no holds the head; one that is here again was lifted by his own retry, and is asked anew.
        if let Step::Asked(q) = &c.send {
            if self.core.contribute_stands(q)? == Stands::No {
                // Said since this pass began, it holds the head now.
                let now = crate::rsi::join::seen_in(&self.core.store)?;
                let is = |h: &crate::rsi::join::Held| h.is(&c.branch, &c.head);
                if now.is_none_or(|s| s.held.iter().any(is)) {
                    return Ok(false);
                }
                c.send = Step::Open;
            }
        }
        let w = match self.core.contribute_way(l, &self.place).await {
            Ok(w) => w,
            Err(no) => return self.ours_waits(&mut c, &no.why, no.his),
        };
        let Some(ask) = self.ours_ask(l, &w, &mut c, remote).await? else {
            return Ok(false);
        };
        if !self.phase(PHASE) {
            return Ok(false);
        }
        self.pressed_or_again(&mut c, &ask)?;
        if c.agreed.as_ref() != Some(&ask) {
            // What was put up on other terms is taken down before he is asked about these.
            if c.agreed.is_some() && !c.gone {
                let end = End::Out(offer::ASKED_AGAIN);
                let down = self.core.contribute_ended(l, &w, &self.place, &c, &end);
                if !down.await? {
                    return self.ours_waits(&mut c, "GitHub did not answer", false);
                }
                c = self.change()?;
                c.gone = true;
            }
            if !matches!(c.send, Step::Asked(_)) {
                c.send = Step::Open;
            }
            let card = self.send_card(l, &c, ask.clone()).await?;
            let yes = self.asked(&mut c.send, card)?.is_some();
            self.keep(&c)?;
            if !yes {
                return Ok(match c.send {
                    Step::Asked(_) => self.parked(),
                    _ => false,
                });
            }
        }
        c.agree(ask);
        self.keep(&c)?;
        match self.ours_up(l, &w, &mut c).await? {
            Some(s) => {
                let put = Put {
                    l: l.clone(),
                    w,
                    s,
                    c,
                };
                self.put = Some(put);
                self.landed(remote).await
            }
            None => Ok(false),
        }
    }

    /// A yes to something protected is his press with a code (build 307). One from before that is asked for again, as if it had
    /// not been given; what is up already stays there meanwhile.
    fn pressed_or_again(&self, c: &mut Change, ask: &Ask) -> Result<()> {
        if let Some(commit) = c.pressed().filter(|_| c.agreed.as_ref() == Some(ask)) {
            if let Err(why) = self.core.contribute_pressed(&c.branch, commit)? {
                tracing::info!(branch = %c.branch, why, "self-join: his yes is asked for again");
                c.agreed = None;
                c.send = Step::Open;
            }
        }
        Ok(())
    }

    /// It waits for GitHub or its key: said once in the log for each reason, and to him where it is `his` to mend.
    pub(super) fn ours_waits(&mut self, c: &mut Change, why: &str, his: bool) -> Result<bool> {
        let new = c.waits.as_deref() != Some(why);
        self.waits(c, PHASE, why);
        self.keep(c)?;
        if new && his {
            self.core.contribute_tell(
                crate::owner_note::Kind::Action,
                &format!("A fix waits: {}", c.title),
                why,
                &crate::owner_note::detailed(
                    "Theseus joins none of its fixes until it can open a pull request. It goes on by itself once that is \
                     mended.",
                    &[&format!(
                        "the key: [secrets] {}, by [github] token_secret",
                        self.core.cfg.github.token_secret
                    )],
                ),
            );
        }
        Ok(self.parked())
    }

    /// What a yes to this change is a yes to, now. None when it goes back to its builder, or cannot be said yet.
    async fn ours_ask(
        &mut self,
        l: &Road,
        w: &Way,
        c: &mut Change,
        remote: &str,
    ) -> Result<Option<Ask>> {
        // What was agreed stays what it was, while it goes to the same place by the same name.
        let agreed = match &c.agreed {
            Some(
                a @ Ask::Send {
                    sending,
                    body,
                    tests,
                    ..
                },
            ) if a.still(l, &w.by) => {
                let (p, s) = (self.place.clone(), sending.clone());
                let there = blocking(move || git::known(&p, &s.commit)).await?;
                there.then(|| (sending.clone(), (body.clone(), tests.clone())))
            }
            _ => None,
        };
        let (s, body) = match agreed {
            Some((s, body)) => (s, Some(body)),
            None => {
                let (p, r) = (self.place.clone(), remote.to_string());
                let main = blocking(move || git::main_of(&p, &r)).await?;
                match self.prepared(l, &main, &w.by).await? {
                    Ok(s) => (s, None),
                    Err(kept) => {
                        self.kept_back(c, &kept)?;
                        return Ok(None);
                    }
                }
            }
        };
        // The guard reads the commit that is sent: what the builder's own commits acknowledged does not go along.
        let main = self.main_now(remote).await?;
        let hits = self.protected(&main, &s.commit).await?;
        // What no press passes gets no card: a card he could press for nothing would be a trap (build 307).
        let alone = keel::unsigned_alone(&hits).join(", ");
        if !alone.is_empty() {
            self.keep(c)?;
            self.held_for_him(&format!("{ALONE}: {alone}"));
            return Ok(None);
        }
        let protected = keel::card_lines(&hits);
        // His press would stand for a signer's yes, which it is only on an install whose key is on the project's list.
        if !protected.is_empty() {
            let (p, m) = (self.place.clone(), main.clone());
            if blocking(move || signers::signs(&p, &m)).await? == Some(false) {
                self.keep(c)?;
                self.held_for_him(signers::NOT_LISTED);
                return Ok(None);
            }
        }
        let mut ask = self.ask_of(l, w, &s, &protected).await?;
        // Its text says which tests the review answered for: with other answers, it is another text, and he is asked.
        if let (Some((was, answers)), Ask::Send { body, tests, .. }) = (body, &mut ask) {
            if *tests == answers {
                *body = was;
            }
        }
        // Jev's to clear before he is asked and before it goes. What is up is looked up too: a branch that is gone is put up again.
        if let Err(kept) = self.may_go(&ask, &main).await? {
            self.kept_back(c, &kept)?;
            return Ok(None);
        }
        Ok(Some(ask))
    }

    /// It may not be public as it is, or nobody has said yet that it may: back to its builder, held for him, or it waits for Jev.
    pub(in crate::rsi::join) fn kept_back(&mut self, c: &mut Change, kept: &Kept) -> Result<()> {
        match kept {
            // Asked again Jev says the same of the same words, so one he is not sure of is written again too.
            Kept::Holds(_) | Kept::Private(_) | Kept::Unsure(_) => return self.private(kept),
            Kept::Unread(why) => {
                self.keep(c)?;
                self.held_for_him(why);
            }
            Kept::Waits(why) => {
                self.waits(c, PHASE, why);
                self.keep(c)?;
                self.parked();
            }
        }
        Ok(())
    }

    /// Held, `why`, which is his to mend, and told: it holds no other back.
    fn held_for_him(&mut self, why: &str) {
        self.hold(PHASE, why, Value::Null);
        self.core.contribute_tell(
            crate::owner_note::Kind::Action,
            &format!(
                "A fix is held: {}",
                sending::title_of(&self.b.why, &self.b.item)
            ),
            why,
            &crate::owner_note::detailed(
                "Nothing was sent.",
                &[&format!(
                    "to try it again: `{}`",
                    theseus_protocol::rsi::retry_command(&self.b.item)
                )],
            ),
        );
    }

    /// The merge of `c` that main holds, and that no row tells of.
    async fn landed_before(&self, c: &Change, remote: &str) -> Result<Option<Tried>> {
        let Some(t) = c.merge.clone() else {
            return Ok(None);
        };
        let (p, r, m) = (self.place.clone(), remote.to_string(), t.commit.clone());
        let held =
            blocking(
                move || Ok(git::known(&p, &m)? && git::holds(&p, &git::main_of(&p, &r)?, &m)?),
            );
        Ok(held.await?.then_some(t))
    }

    /// Its branch and its pull request, as agreed. What is to be merged; none when it waits or is held.
    async fn ours_up(&mut self, l: &Road, w: &Way, c: &mut Change) -> Result<Option<Sending>> {
        let Some(Ask::Send {
            sending: s, body, ..
        }) = c.agreed.clone()
        else {
            return Ok(None);
        };
        if !self.phase("push") {
            return Ok(None);
        }
        let on = self.goes_on()?.filter(|_| s.after.is_some());
        let known = (c.pull.as_ref()).or(on.as_ref().and_then(|on| on.pull.as_ref()));
        let known = known.map(|p| p.number);
        let new = c.send != Step::Done;
        let up = offer::put_up(
            l,
            w,
            &self.place,
            (&s, &body),
            (known, c.again.as_deref()),
            &yes::pressed(),
        )
        .await?;
        let root = l.root.clone().unwrap_or_default();
        let held = match up {
            Up::There(p) => {
                // The version it goes on is not joined any more: this one is, in its place.
                if let Some(on) = on {
                    self.takes_over(&on)?;
                    self.core.rec(None).record(&SelfJoinStopped {
                        branch: on.branch,
                        head: on.head,
                        phase: PHASE.into(),
                        why: "a new version of it is on its pull request".into(),
                        numbers: json!({"held": true, "conflict": true}),
                    });
                }
                c.is_up(p.map(|p| Opened::of(&root, &p)));
                self.keep(c)?;
                if new {
                    self.core.contribute_look_soon()?;
                }
                return Ok(Some(s));
            }
            Up::Closed(p) => {
                c.pull = Some(Opened::of(&root, &p));
                format!("its pull request was closed on GitHub ({})", p.url)
            }
            Up::Another(p) => format!(
                "the pull request GitHub names is not this change's: {}",
                p.url
            ),
            Up::Branch(offer::TAKEN) => offer::TAKEN.words().to_string(),
            Up::Refused(e) if e.status == Some(422) => {
                format!("GitHub did not take its pull request ({})", e.message)
            }
            Up::Branch(why) => {
                self.ours_waits(c, why.words(), why != Pushed::NoAnswer)?;
                return Ok(None);
            }
            Up::Unknown(e) => {
                let why = self.core.tools.scrubber.scrub(&e.message).0;
                self.ours_waits(c, &why, false)?;
                return Ok(None);
            }
            Up::Refused(e) => {
                let his = matches!(e.status, Some(401 | 403 | 404));
                let why = match his {
                    true => format!(
                        "a pull request needs a GitHub key that may open one on {root}, and the one Theseus reads its \
                         issues with may not ({})",
                        e.message
                    ),
                    false => self.core.tools.scrubber.scrub(&e.message).0,
                };
                self.ours_waits(c, &why, his)?;
                return Ok(None);
            }
        };
        // What goes on the pull request of another version ends here, and that one is followed on.
        if s.after.is_some() {
            c.send = Step::Stopped(held.clone());
        }
        self.keep(c)?;
        self.hold(
            PHASE,
            &held,
            json!({"pull": c.pull.as_ref().map(|p| &p.url)}),
        );
        Ok(None)
    }

    /// Whether all he agreed to still is so, asked under the lock before the merge is made and again once its gate is done:
    /// somebody may have closed the pull request meanwhile, or merged it, and the merge must be by the name his card showed.
    pub(in crate::rsi::join) async fn still_agreed(&mut self) -> Result<Still> {
        if let Some(l) = &self.handed {
            return l.still(self.core);
        }
        // Dropped or set aside while the gate ran.
        if self.he_stopped_it()? {
            self.hold(PHASE, super::STOPPED, Value::Null);
            return Ok(Still::Ended);
        }
        let Some(put) = &self.put else {
            return Ok(Still::Ended);
        };
        let (p, by) = (self.place.clone(), put.w.by.clone());
        let named = blocking(move || Ok(p.identity() == by));
        if !named.await? {
            let why = "the clone's name changed while the gate ran, so its merge is made again";
            self.stop("sign", why, Value::Null);
            return Ok(Still::Ended);
        }
        let stands = offer::stands(&put.l, &put.w, &put.s, put.c.pull.as_ref()).await;
        match stands {
            Ok((None, now)) => {
                let merged = matches!(&now, Some(p) if matches!(p.state, PullState::Accepted(_)));
                if let (false, Some(hub), Some(p)) = (merged, &put.w.hub, &now) {
                    let since = self.core.contribute_said_since(hub, &put.c.head, p).await;
                    if since != Ok(false) {
                        let why = match since {
                            Err(e) => format!(
                                "GitHub did not say what was said on its pull request: {}",
                                e.message
                            ),
                            _ => "something was said on its pull request, and is read first".into(),
                        };
                        self.stop("push", &why, Value::Null);
                        return Ok(Still::Ended);
                    }
                }
                if let (Some(put), Some(now)) = (&mut self.put, now) {
                    put.c.pull = Some(now);
                }
                Ok(match merged {
                    true => Still::Merged,
                    false => Still::Open,
                })
            }
            Ok((Some(why), _)) => {
                self.hold(PHASE, &why, Value::Null);
                Ok(Still::Ended)
            }
            Err(e) => {
                let why = format!(
                    "GitHub did not say how its pull request stands: {}",
                    e.message
                );
                self.stop("push", &why, Value::Null);
                Ok(Still::Ended)
            }
        }
    }

    /// Whether what the commit touches is what his card named, by the guard of the `main` it is to be merged on: that may
    /// have learned more since.
    pub(in crate::rsi::join) async fn still_named(&mut self, main: &str) -> Result<bool> {
        if let Some(l) = self.handed.clone() {
            return self.handed_named(&l, main).await;
        }
        let Some((commit, named)) = self.put.as_ref().and_then(|p| match &p.c.agreed {
            Some(Ask::Send { joins: Some(j), .. }) => {
                Some((p.s.commit.clone(), j.protected.clone()))
            }
            _ => None,
        }) else {
            return Ok(false);
        };
        let now = keel::card_lines(&self.protected(main, &commit).await?);
        if now != named {
            let why =
                "main names other protected things in it than his card did, so he is asked again";
            self.stop("merge", why, Value::Null);
            return Ok(false);
        }
        // His yes stands for a signer's while main's list names this clone's key, and that list may be another by now.
        let (p, m) = (self.place.clone(), main.to_string());
        if !now.is_empty() && blocking(move || signers::signs(&p, &m)).await? == Some(false) {
            self.held_for_him(signers::NOT_LISTED);
            return Ok(false);
        }
        Ok(true)
    }

    /// The merge main is about to be moved to, written before the push; and that its install is still to come.
    pub(in crate::rsi::join) fn tried(&mut self, t: &Tried) -> Result<()> {
        if let Some(l) = &self.handed {
            return l.tried(self.core, t);
        }
        if let Some(put) = &mut self.put {
            put.c.merge = Some(t.clone());
            put.c.here = Step::Agreed;
            Book::update(&self.core.store, |b| b.pass(&put.c))?;
        }
        Ok(())
    }

    /// The row of a join: main holds `t`. Nothing is announced or installed that is not written.
    pub(in crate::rsi::join) fn joined_as(
        &mut self,
        t: &Tried,
        pull: Option<String>,
    ) -> Result<String> {
        let mut numbers = t.numbers.clone();
        if let Some(url) = pull {
            numbers["pull"] = json!(url);
        }
        let fact = SelfJoined {
            item: self.b.item.clone(),
            branch: self.b.branch.clone(),
            head: self.b.head.clone(),
            merge: t.commit.clone(),
            gate: t.gate.clone(),
            cost_usd: self.b.cost_usd,
            why: self.b.why.clone(),
            numbers,
        };
        let rec = self.core.rec(None);
        self.core.store.append(&[rec.row(&fact)?])?;
        rec.announce(&fact);
        self.pass
            .joined
            .push((self.b.branch.clone(), t.commit.clone()));
        Ok(t.commit.clone())
    }

    /// The install of a join, right after it or by a later pass when it was cut off: made if his card said that it would be,
    /// while `merge` is main's head, is not what runs, and nothing asks about it already. A later one holds it, whatever
    /// becomes of this. Where his card said that a second one would ask, nothing is installed without one.
    pub(in crate::rsi::join) async fn installs_left(
        &mut self,
        merge: &str,
        remote: &str,
    ) -> Result<()> {
        let c = self.change()?;
        let agreed = match &c.agreed {
            Some(Ask::Send { joins: Some(j), .. }) => j.installs,
            _ => Installs::No,
        };
        match self.install_agreed(merge, remote, agreed).await? {
            true => self.core.contribute_installed(&self.b.head),
            false => Ok(()),
        }
    }

    /// The install that `agreed` says of `merge`. False when it could not be begun just now, and is still to come.
    pub(in crate::rsi::join) async fn install_agreed(
        &mut self,
        merge: &str,
        remote: &str,
        agreed: Installs,
    ) -> Result<bool> {
        let agreed = match agreed {
            Installs::Yes => true,
            Installs::Asks => self.core.root_install_applies().await,
            Installs::No => false,
        };
        let (p, r, m) = (self.place.clone(), remote.to_string(), merge.to_string());
        let newest = blocking(move || {
            git::fetch(&p, &r)?;
            Ok(git::main_of(&p, &r)? == m)
        })
        .await?;
        let runs = self.core.runs_commit().as_deref() == Some(merge);
        if agreed && newest && !runs && !self.core.helper_asks(merge)? {
            let standing = self.core.cfg.self_improve.install.standing_ok();
            return self.installs(merge.to_string(), standing).await;
        }
        Ok(true)
    }

    /// What it holds that must not be public: it goes back to its builder as a review's rejection does, with the kind and
    /// the place and never the words. Where Jev refused it or was not sure, that is said, so that nobody takes it for the review of the code; and the
    /// owner is told, without its title, which can be what is private.
    pub(in crate::rsi::join) fn private(&mut self, kept: &Kept) -> Result<()> {
        let why = kept.why();
        let jev = matches!(kept, Kept::Private(_) | Kept::Unsure(_));
        let again = "Write it again in words of your own, about the program and nothing else: nobody's affairs, no word on how it came up. \
                     People and matters that a test makes up may stay";
        let reason = match jev {
            _ if why == Unfit::Empty.to_string() => why.to_string(),
            true => format!(
                "it is not sent, because this repository is public and {why}. That is Jev's answer to whether it may be public, \
                 and not the review of the code. {again}"
            ),
            false => format!("it is not sent, because this repository is public and {why}. {again}"),
        };
        // One of his own asking is told by the card that goes with its verdict.
        if jev && !self.owners() {
            self.core.contribute_tell(
                crate::owner_note::Kind::Fyi,
                "Jev kept a fix back",
                why,
                &crate::owner_note::detailed(
                    "Nothing was sent. It is not the review of the code that kept it back. It goes to its builder again, to be written without that.",
                    &[&format!("the item: {}", self.b.item)],
                ),
            );
        }
        self.verdict(super::super::Said {
            lines: None,
            reviewer: match jev {
                true => "Jev, on what may be public",
                false => "Theseus's check of what may be public",
            }
            .into(),
            model: String::new(),
            asked: String::new(),
            verdict: "reject",
            planted: "not-run",
            checked: None,
            tests: vec![],
            reasons: vec![reason],
            cost_usd: 0.0,
        })
    }

    pub(super) async fn installs_then(&self) -> Installs {
        Installs::of(
            self.core.cfg.self_improve.install,
            self.core.root_install_applies().await,
        )
    }
}

/// An undo that was begun: the merge it takes back, whose word it was, and what is still to come.
pub(in crate::rsi) struct Undoing {
    pub merge: String,
    pub cause: crate::rsi::revert::Cause,
    pub installs: bool,
    /// Its branch is gone, and its pull request was told.
    pub gone: bool,
}

impl Core {
    /// Its install was handed on, or none is due.
    pub(in crate::rsi) fn contribute_installed(&self, head: &str) -> Result<()> {
        Book::update(&self.store, |b| {
            if let Some(c) = b.of(head) {
                c.here = Step::Done;
            }
        })
    }

    /// The undos that were begun. Which of them are over is the ledger's to say (`rsi::revert`).
    pub(in crate::rsi) fn contribute_undoing(&self) -> Result<Vec<Undoing>> {
        let all = Book::read(&self.store)?.changes.into_iter();
        Ok(all
            .filter_map(|c| {
                Some(Undoing {
                    installs: c.here == Step::Agreed,
                    gone: c.gone || c.agreed.is_none(),
                    merge: c.head,
                    cause: c.undo?,
                })
            })
            .collect())
    }

    /// The joins among `merges` whose install was not handed on when Theseus stopped: the branch and the head of each, and
    /// its merge.
    pub(in crate::rsi::join) fn contribute_uninstalled(
        &self,
        merges: &[crate::rsi::join::Merged],
    ) -> Result<Vec<(String, String, String)>> {
        let book = Book::read(&self.store)?;
        Ok((book.changes.iter())
            .filter(|c| c.here == Step::Agreed && c.undo.is_none())
            .filter_map(|c| {
                let t = c.merge.as_ref()?;
                let written =
                    (merges.iter()).any(|m| m.is(&c.branch, &c.head) && m.merge == t.commit);
                written.then(|| (c.branch.clone(), c.head.clone(), t.commit.clone()))
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The card's first words say what a yes does, for every install (issue 111).
    #[test]
    fn a_yes_says_what_it_installs() {
        let s = Sending {
            commit: "c".repeat(40),
            after: None,
            base: "b".repeat(40),
            branch: "self/cccccccc".into(),
            title: "Trim the sails".into(),
            text: String::new(),
            files: 1,
            size: String::new(),
        };
        let l = Road {
            root: Some("ship/yard".into()),
            home: "ship/yard".into(),
            own: Some("x".into()),
            keep: crate::config::contribute::Choice::Ask,
            propose: crate::config::contribute::Choice::Ask,
        };
        let j = |installs| Joins {
            address: String::new(),
            protected: String::new(),
            installs,
            unread: false,
        };
        assert!(j(Installs::Yes).words(&l, &s).0.contains("AND installs it"));
        assert!(j(Installs::Asks).words(&l, &s).0.contains("second card"));
        assert!(j(Installs::No)
            .words(&l, &s)
            .0
            .contains("not installed by this yes"));
        let (first, last, _) = j(Installs::No).words(&l, &s);
        assert!(
            first.contains("a branch and a pull request on ship/yard"),
            "{first}"
        );
        assert!(
            last.contains("Merge self/cccccccc (pull request #(its number)): Trim the sails"),
            "{last}"
        );
    }
}

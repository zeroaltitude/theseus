//! What becomes of a reviewed change (issues 160 and 172): one road for every install. After its person's yes a change
//! goes to GitHub as one commit made for sending ([`sending`]), on a branch, with a pull request ([`offer`]), and from
//! there into the root's main. [`road::Road`] says whose repository the branch is in and who merges:
//!
//! - **the root is this install's own** ([`ours`]): one card for all of it, and Theseus merges what it named itself, under
//!   the join's lock, main's gate and its signature (`joining`);
//! - **the root is somebody else's**: the card or the person's standing yes sends it from their fork, never what touches
//!   a guarded part, and at most [`MAX_OPEN`] open at once; a second question is whether to **use it here** ([`line`]),
//!   the root's main of now with every change in use, gated and installed as a join's merge is, by `[self] install`.
//!
//! Nothing of a change is on GitHub before the yes, and nothing at all before Jev has judged that it reveals nothing private ([`private`]).
//!
//! What became of each is in the [`book`], written as each step ends, and in the ledger: `self.joined` where it was merged
//! here, `self.contributed` where it was not. A contributor's Theseus pushes no main: [`Road::ours`](road::Road::ours) is
//! what leads to the merge, `joins_the_root` is asked at the revert's two ways and before main is pushed, and the clone the
//! setup made says so too (`git::push_main`).
//!
//! [`Core::contribute_follow`] asks GitHub about the open pull requests once an hour: how each of a contributor's ended, and
//! what was said on it, which [`talk`] answers to.

use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context as _, Result};
use serde_json::{json, Value};

use self::book::{Always, Book, Change, Opened, PullState, Step};
use self::card::{Answers, Ask, Card, Stands};
use self::offer::Up;
use self::road::{Road, Way};
use self::sending::Sending;
use super::install::Started;
use super::takes::rules::{Rules, Touches};
use super::{blocking, git, keel, lock, lock_dir, refused, remote_of, short, Run, Seams};
use crate::config::contribute::Choice;
use crate::config::self_improve::SelfInstall;
use crate::fact::rsi_contribute::SelfContributed;
use crate::fact::rsi_join::TestSaid;
use crate::rpc::Core;
use crate::rsi::changes::{listed, Brought};
use crate::rsi::launch::Launcher;
use crate::rsi::tree::{self, Verdict};

pub mod book;
pub mod card;
mod chat;
#[cfg(test)]
pub(in crate::rsi) mod fake;
pub mod fetch;
pub mod github;
mod line;
pub(in crate::rsi) mod offer;
pub(in crate::rsi) mod ours;
pub mod private;
pub mod push;
pub mod report;
pub(crate) mod road;
pub mod sending;
pub mod talk;
#[cfg(test)]
pub(in crate::rsi) mod tests;
#[cfg(test)]
mod tests_ours;
#[cfg(test)]
mod tests_private;
#[cfg(test)]
mod tests_report;
#[cfg(test)]
mod tests_talk;
pub(in crate::rsi) mod yes;

/// The most pull requests of one install open at once.
pub const MAX_OPEN: usize = 3;
/// How often GitHub is asked about the open pull requests.
const FOLLOW_EVERY_MS: u64 = 60 * 60 * 1000;
/// How long a step waits for the key to resolve.
const KEY_WAIT: Duration = Duration::from_secs(30);
/// The phase a stop's row names while a change waits for its answer, and when the answer was no.
pub const PHASE: &str = "publish";
/// The name the book and the ledger give the change that takes the merge `m` back (`rsi::revert`).
pub(in crate::rsi) fn undoing(m: &str) -> String {
    format!("revert {}", short(m))
}

/// Why nothing more becomes of a change whose item he dropped or set aside.
const STOPPED: &str = "you stopped it";
/// The most changed lines a card shows whole.
const SHOWN_LINES: usize = 200;
/// What the list says of the changes a yes installs beside the one it asks about.
const WITH_IT: &str = "Installing it also brings what main has and does not run here yet";
/// What stands before the change's own lines on a card, down to where they begin. The last thing on the card that begins so
/// is the change: each of its lines begins with a sign of its own, and what comes after it is the merge's message.
pub const CHANGE_WHOLE: &str = "The change, whole:\n\n```diff\n";

/// What a verdict's row says of the tests its change removes or changes.
fn tests_of(row: Option<&Value>) -> Answers {
    row.and_then(|d| serde_json::from_value(d["tests"].clone()).ok())
        .unwrap_or_default()
}

impl Core {
    /// What a pass does before it looks at any change: where nothing is built, a fault at a time is offered to the
    /// root, and that is the whole pass (true); else the open pull requests are followed.
    pub(super) async fn contribute_first(self: &Arc<Self>, seams: &Seams) -> Result<bool> {
        // Nothing of a pass begins while he holds everything.
        if self.kernel.held_since().is_some() {
            return Ok(true);
        }
        if self.cfg.contribute.only_report {
            self.contribute_reports(seams).await;
            return Ok(true);
        }
        let now = theseus_protocol::now_unix_ms();
        self.contribute_follow(now, seams).await?;
        // A fault that no fix came of is told where the root is somebody else's; what others tell comes to whoever keeps it.
        match self.cfg.contribute.joins_the_root() {
            true => self.takes_pass(now, seams).await,
            false => self.contribute_reports(seams).await,
        }
        Ok(false)
    }

    /// A line to the owner's DM.
    pub(super) fn contribute_tell(
        &self,
        kind: crate::owner_note::Kind,
        title: &str,
        why: &str,
        text: &str,
    ) {
        let text = crate::owner_note::note(kind, title, why, text);
        let told = (|| -> Result<()> {
            let (post, frame) = self
                .outbox
                .stage_to_operator(None, json!({"kind": "self_join", "text": text}))?;
            self.store.append(&frame)?;
            self.outbox.posted(&post);
            Ok(())
        })();
        if let Err(e) = told {
            tracing::warn!(error = %format!("{e:#}"), "self-contribute: the owner's note was not posted");
        }
    }
}

/// How a step of the pass ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Went {
    /// Settled, or nothing to wait for.
    On,
    /// It waits for the person, or for another try.
    Waits,
}

/// Why a change is not to be sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Kept {
    /// What it holds: its kind and its place, never the words.
    Holds(String),
    /// Jev judged that it reveals something private: what kind of thing and where, never the words.
    Private(String),
    /// Jev was asked, and is not sure.
    Unsure(String),
    /// Jev has not judged it: he is asked again.
    Waits(String),
    /// Something that decides it could not be read just now.
    Unread(String),
}

impl Kept {
    fn of(e: &anyhow::Error) -> Self {
        match e.is::<sending::Unfit>() {
            true => Self::Holds(format!("{e:#}")),
            false => Self::Unread(format!("{e:#}")),
        }
    }

    pub(super) fn why(&self) -> &str {
        match self {
            Self::Holds(why)
            | Self::Private(why)
            | Self::Unsure(why)
            | Self::Waits(why)
            | Self::Unread(why) => why,
        }
    }
}

impl Run<'_> {
    /// The change this run is about, as the book has it, or new.
    pub(super) fn change(&self) -> Result<Change> {
        let book = Book::read(&self.core.store)?;
        if let Some(c) = book.find(&self.b.branch, &self.b.head) {
            return Ok(c.clone());
        }
        // The branch moved on: a card that still waits for an earlier head asks about what is not there.
        for old in book.changes.iter().filter(|o| o.branch == self.b.branch) {
            let mut old = old.clone();
            for step in [&mut old.send, &mut old.here] {
                if let Step::Asked(q) = step {
                    let why = "the change was made anew after this was asked";
                    self.core.contribute_supersede(q, why)?;
                    *step = Step::Stopped(why.into());
                }
            }
            self.keep(&old)?;
        }
        Ok(Change {
            branch: self.b.branch.clone(),
            head: self.b.head.clone(),
            item: self.b.item.clone(),
            title: sending::title_of(&self.b.why, &self.b.item),
            at_ms: theseus_protocol::now_unix_ms(),
            ..Change::default()
        })
    }

    /// An accepted change, as far along its road as it goes now. True once nothing more is asked of it.
    pub(super) async fn contribute(&mut self, remote: &str) -> Result<bool> {
        // He may have held everything while its review ran: the verdict is kept, and no join begins.
        if self.core.kernel.held_since().is_some() {
            return Ok(false);
        }
        let (cfg, p, r) = (
            self.core.cfg.clone(),
            self.place.clone(),
            remote.to_string(),
        );
        let l = match blocking(move || Road::of(&cfg, &p, &r)).await {
            Ok(Some(l)) => l,
            Ok(None) => return Ok(false),
            Err(e) => {
                let mut c = self.change()?;
                return self.ours_waits(&mut c, &format!("{e:#}"), true);
            }
        };
        if let Some((on, why, stopped)) = self.goes_nowhere()? {
            if stopped || l.ours() {
                return self.ends_here(&on, why, l.ours());
            }
        }
        match l.ours() {
            true => self.ours(&l, remote).await,
            false => self.offered(&l, remote).await,
        }
    }

    /// This pass's join waits: the pass goes on with the rest. False, as the pass reads it.
    fn parked(&mut self) -> bool {
        self.pass
            .parked
            .push((self.b.branch.clone(), self.b.head.clone()));
        false
    }

    /// Both questions of a change to somebody else's root, as far as they go now. True once both are settled.
    async fn offered(&mut self, l: &Road, remote: &str) -> Result<bool> {
        if !self.phase(PHASE) {
            return Ok(false);
        }
        let mut c = self.change()?;
        // His no is taken first: it needs no key, no network and no look at the change.
        for step in [&mut c.send, &mut c.here] {
            if let Step::Asked(q) = step {
                if self.core.contribute_stands(q)? == Stands::No {
                    *step = Step::No;
                }
            }
        }
        // A build that was handed on is looked at first: until it has come to its end, nothing else is built.
        let under_way = c.here == Step::Handed && !self.core.contribute_ran(&mut c)?;
        self.keep(&c)?;
        let hits = match c.send.settled() && (under_way || c.here.settled()) {
            true => vec![],
            false => {
                let main = self.main_now(remote).await?;
                self.protected(&main, &self.b.head.clone()).await?
            }
        };
        let protected = keel::card_lines(&hits);
        let sent = match c.send.settled() {
            true => Went::On,
            false => self.send(l, remote, &mut c, hits).await?,
        };
        self.keep(&c)?;
        let here = match c.here.settled() {
            true => Went::On,
            false if under_way => Went::Waits,
            false => self.use_here(remote, &mut c, &protected).await?,
        };
        self.keep(&c)?;
        if matches!(sent, Went::Waits) || matches!(here, Went::Waits) {
            return Ok(self.parked());
        }
        if !c.ended {
            c.ended = true;
            self.contributed(&c, None, true);
            self.keep(&c)?;
        }
        Ok(true)
    }

    /// The version of this change that is on a pull request, which this one goes on.
    pub(super) fn goes_on(&self) -> Result<Option<Change>> {
        let book = Book::read(&self.core.store)?;
        let Some(on) = book.goes_on(&self.b.item, &self.b.head) else {
            return Ok(None);
        };
        // What he sent again after its pull request had ended is new work.
        let t = crate::task_graph::get(&self.core.store, &self.b.item)?;
        let anew = t.is_some_and(|t| {
            let last = crate::rsi::backlog::attempts::last_retry([&t]);
            talk::asked_at(&t).is_some_and(|at| at < last)
        });
        Ok((on.open_pull().is_some() || !anew).then(|| on.clone()))
    }

    /// Whether he dropped the item of this change, or set it aside.
    pub(super) fn he_stopped_it(&self) -> Result<bool> {
        let t = crate::task_graph::get(&self.core.store, &self.b.item)?;
        Ok(t.is_some_and(|t| talk::stopped(&t)))
    }

    /// The version this one was to go on, why it does not, and whether he stopped it: what was asked for on a pull request goes
    /// nowhere else.
    fn goes_nowhere(&self) -> Result<Option<(Change, &'static str, bool)>> {
        let Some(on) = self.goes_on()? else {
            return Ok(None);
        };
        let stopped = self.he_stopped_it()?;
        let why = match (on.open_pull().is_some(), stopped) {
            (_, true) => STOPPED,
            (false, _) => "its pull request has ended",
            (true, false) => return Ok(None),
        };
        Ok(Some((on, why, stopped)))
    }

    /// This version, which was to go on `on`, is neither sent nor used, `why`: its cards end, and it is told once.
    fn ends_here(&mut self, on: &Change, why: &'static str, ours: bool) -> Result<bool> {
        let mut c = self.change()?;
        for step in [&mut c.send, &mut c.here] {
            if let Step::Asked(q) = step {
                self.core.contribute_supersede(q, why)?;
            }
            if !step.settled() {
                *step = Step::Stopped(why.into());
            }
        }
        let at = on.pull.as_ref().map_or("", |p| p.url.as_str());
        self.not_sent(
            &mut c,
            why,
            &format!("Nothing was sent. It was to go on {at}"),
        );
        c.ended = true;
        match ours {
            true => self.hold(PHASE, why, Value::Null),
            false => self.contributed(&c, None, true),
        }
        self.keep(&c)?;
        Ok(!ours)
    }

    /// This version is on the pull request of `on`: the question that waited about that one is over.
    pub(super) fn takes_over(&self, on: &Change) -> Result<()> {
        match &on.talk.answer {
            Some((Step::Asked(q), _)) => {
                let why = "a new version of it is on its pull request";
                self.core.contribute_supersede(q, why).map(drop)
            }
            _ => Ok(()),
        }
    }

    /// What this pass knows of `c`, written.
    pub(super) fn keep(&self, c: &Change) -> Result<()> {
        Book::update(&self.core.store, |b| b.pass(c))
    }

    /// The row of what happened to `c`: `built` when it was built in here, `done` when both questions are settled.
    fn contributed(&self, c: &Change, built: Option<Value>, done: bool) {
        self.core.rec(None).record(&SelfContributed {
            item: c.item.clone(),
            branch: c.branch.clone(),
            head: c.head.clone(),
            why: self.b.why.clone(),
            cost_usd: self.b.cost_usd,
            pull: c.pull.as_ref().map(|p| p.url.clone()),
            fork: match (&c.send, &c.agreed) {
                (Step::Done, Some(Ask::Send { sending, .. })) => Some(sending.branch.clone()),
                _ => None,
            },
            merge: c.built.clone().filter(|_| built.is_some()),
            built: built.unwrap_or(Value::Null),
            done,
        });
    }

    /// Ask `card`, or go on waiting for it: `step` moves with the answer. The question's own words of what a yes
    /// does, once it is yes.
    fn asked(&mut self, step: &mut Step, card: Card) -> Result<Option<Ask>> {
        // One that was asked and not written down is that question still, not a second one.
        if *step == Step::Open {
            if let Some(q) = self.core.contribute_asked(&card)? {
                *step = Step::Asked(q);
            }
        }
        if let Step::Asked(q) = step {
            let q = q.clone();
            match self.core.contribute_stands(&q)? {
                Stands::Waiting if self.asks_the_same(&q, &card)? => return Ok(None),
                Stands::Waiting => {
                    let why = "what it would do changed after this was asked; a new card asks";
                    self.core.contribute_supersede(&q, why)?;
                }
                // A yes counts for exactly what its card named: anything else is asked again.
                Stands::Yes(ask) if *ask == card.ask => {
                    *step = Step::Agreed;
                    return Ok(Some(*ask));
                }
                Stands::No => {
                    *step = Step::No;
                    return Ok(None);
                }
                Stands::Yes(_) | Stands::Ended => {}
            }
        }
        let q = self.core.contribute_ask(&card)?;
        self.stop(
            PHASE,
            "it waits for the owner's answer",
            json!({"parked": true, "question": q}),
        );
        *step = Step::Asked(q);
        Ok(None)
    }

    /// Whether the question `q` asks what `card` would ask, guarded parts included.
    fn asks_the_same(&self, q: &str, card: &Card) -> Result<bool> {
        let a = self.core.kernel.action(q)?;
        Ok(a.is_some_and(|a| {
            card::ask_of(&a).as_ref() == Some(&card.ask)
                && self.core.contribute_marked(&a)
                && (a.proposal.as_ref())
                    .is_some_and(|p| p.args["protected"].as_str() == Some(card.protected.as_str()))
        }))
    }

    /// It waits for something that clears by itself, or by `theseus self setup`: said once for each reason.
    fn waits(&mut self, c: &mut Change, phase: &str, why: &str) -> Went {
        if c.waits.as_deref() != Some(why) {
            c.waits = Some(why.to_string());
            self.stop(phase, why, Value::Null);
        }
        Went::Waits
    }

    /// The change is not sent, for good: why, in the record and to the person.
    fn not_sent(&mut self, c: &mut Change, why: &str, text: &str) {
        let title = format!("A fix stays with you: {}", c.title);
        self.stays(c, &title, why, text);
    }

    fn stays(&mut self, c: &mut Change, title: &str, why: &str, text: &str) {
        c.send = Step::Stopped(why.into());
        self.stop(PHASE, why, json!({"sent": false}));
        (self.core).contribute_tell(crate::owner_note::Kind::Fyi, title, why, text);
    }

    /// The change may not be public as it is, or nobody has said yet that it may: it waits, or it stays here for good.
    async fn send_kept(&mut self, l: &Road, w: &Way, c: &mut Change, kept: &Kept) -> Result<Went> {
        if let Kept::Waits(why) = kept {
            return Ok(self.waits(c, PHASE, why));
        }
        if let Step::Asked(q) = &c.send {
            self.core.contribute_supersede(q, kept.why())?;
        }
        // One that was cut off may have put something up: it goes away again.
        if c.send == Step::Agreed && c.agreed.is_some() && !c.gone {
            let end = offer::End::Out(offer::KEPT_BACK);
            let down = self.core.contribute_ended(l, w, &self.place, c, &end);
            if !down.await? {
                return Ok(self.waits(c, PHASE, push::Pushed::NoAnswer.words()));
            }
            c.gone = true;
        }
        let text = "Nothing was sent. You may still use it here.";
        match kept {
            // Its title is not said: it can be what is private.
            Kept::Private(why) => self.stays(c, "A fix stays with you", why, text),
            _ => self.not_sent(c, kept.why(), text),
        }
        Ok(Went::On)
    }

    /// Whether all that `ask` puts on GitHub may be public: the change, and the pull request's text with what the review says in it.
    /// What Jev cleared before, to the letter, is not asked about again.
    pub(super) async fn may_go(&self, ask: &Ask, main: &str) -> Result<Result<(), Kept>> {
        let Ask::Send { sending, body, .. } = ask else {
            return Ok(Ok(()));
        };
        let (p, s) = (sending::as_sent(&self.place), sending.clone());
        let parts = match blocking(move || Ok(sending::parts(&p, &s))).await? {
            Ok(parts) => parts,
            Err(e) => return Ok(Err(Kept::of(&e))),
        };
        if let Err(kept) = self.asks_jev(parts, main).await? {
            return Ok(Err(kept));
        }
        match *body == sending.text || body.is_empty() {
            true => Ok(Ok(())),
            false => {
                let body = vec![("the pull request's text".to_string(), body.clone())];
                self.asks_jev(body, main).await
            }
        }
    }

    /// Jev's word on `parts` of this change, which stands on the root's `main`.
    async fn asks_jev(&self, parts: private::Parts, main: &str) -> Result<Result<(), Kept>> {
        let l = private::Leaving {
            parts,
            goes_as: private::CHANGE,
            at: Some((sending::as_sent(&self.place), main.to_string())),
            of: self.b.item.clone(),
            called: Some("a fix".into()),
            ..private::Leaving::default()
        };
        self.core.contribute_private(l).await
    }

    /// What was agreed of `c` is up: written, followed and told.
    fn went_up(&mut self, l: &Road, c: &mut Change, pull: Option<github::Pull>) -> Result<Went> {
        c.send = Step::Done;
        let Some(Ask::Send { sending: s, .. }) = c.agreed.clone() else {
            return Ok(Went::On);
        };
        let Some(p) = pull else {
            self.told_sent(c, &format!("It is on {}, branch {}.", l.home, s.branch));
            return Ok(Went::On);
        };
        let root = l.root.clone().unwrap_or_default();
        // How one ended is told by the hourly look, so one that ended already is written as open.
        c.pull = Some(Opened {
            state: PullState::Open,
            ..Opened::of(&root, &p)
        });
        if let Some(on) = self.goes_on()?.filter(|_| s.after.is_some()) {
            self.takes_over(&on)?;
        }
        // Written before it is told: the version before it hands the pull request over in this very frame.
        self.keep(c)?;
        self.core.contribute_look_soon()?;
        let url = p.url;
        let text = match s.after.is_some() {
            true => format!("It is on the pull request: {url}"),
            false => format!("It is proposed to {root}: {url}"),
        };
        self.told_sent(c, &text);
        Ok(Went::On)
    }

    /// Whether the very commit that was agreed of `c` is where it was to go, and its pull request with it: looked at, and nothing is
    /// put anywhere. The pull request, where there is to be one.
    async fn up_already(
        &self,
        l: &Road,
        w: &Way,
        c: &Change,
    ) -> Result<Option<Option<github::Pull>>, String> {
        let agreed = c.agreed.as_ref().filter(|a| a.goes_by(l));
        let (Some(Ask::Send { sending: s, .. }), Some(root)) = (agreed, &l.root) else {
            return Ok(None);
        };
        if let Some(hub) = w.hub.as_ref().filter(|_| l.proposes()) {
            let there = hub.pull_from(root, l.owner(), &s.branch).await;
            let there = there.map_err(|e| self.core.tools.scrubber.scrub(&e.message).0)?;
            return Ok(there
                .filter(|p| p.is_of(l, s) && p.head == s.commit)
                .map(Some));
        }
        if l.proposes() {
            return Ok(None);
        }
        // Asked to push and told not to, it says whether the branch holds it already.
        let (p, s, to) = (self.place.clone(), s.clone(), w.to.clone());
        match blocking(move || push::push(&p, &s, &to, &|| false)).await {
            Ok(push::Pushed::Done) => Ok(Some(None)),
            Ok(push::Pushed::Halted | push::Pushed::Taken | push::Pushed::NotFound) => Ok(None),
            Ok(why) => Err(why.words().into()),
            Err(e) => Err(format!("{e:#}")),
        }
    }

    /// The project's own list says `not` to it as it is: it stays here.
    async fn not_taken(&mut self, l: &Road, c: &mut Change, not: &[String]) -> Result<Went> {
        if let Step::Asked(q) = &c.send {
            self.core.contribute_supersede(q, offer::NOT_TAKEN)?;
        }
        // One that was cut off may have put something up, and the book does not know: it goes away again.
        let cut = c.send == Step::Agreed && c.agreed.is_some() && !c.gone;
        if cut {
            let w = match self.core.contribute_way(l, &self.place).await {
                Ok(w) => w,
                Err(no) => return Ok(self.waits(c, PHASE, &no.why)),
            };
            // What he agreed to is done already, and only the answer was lost: it stands, and is followed.
            match self.up_already(l, &w, c).await {
                Ok(Some(pull)) => return self.went_up(l, c, pull),
                Ok(None) => {}
                Err(why) => return Ok(self.waits(c, PHASE, &why)),
            }
            let end = offer::End::Out(offer::NOT_TAKEN);
            let down = self.core.contribute_ended(l, &w, &self.place, c, &end);
            if !down.await? {
                return Ok(self.waits(c, PHASE, push::Pushed::NoAnswer.words()));
            }
            c.gone = true;
        }
        let sent = match cut {
            true => {
                "It was cut off on its way, and what was up of this version is taken away again."
            }
            false => "Nothing was sent.",
        };
        let not: String = not.iter().map(|l| format!("- {l}\n")).collect();
        let text = format!(
            "{sent} What the project's own list says of it:\n{not}You may still use it here."
        );
        self.not_sent(c, offer::NOT_TAKEN, &text);
        Ok(Went::On)
    }

    /// Send it: the checks, the card or the standing yes, the push and the pull request.
    async fn send(
        &mut self,
        l: &Road,
        remote: &str,
        c: &mut Change,
        hits: Vec<keel::Hit>,
    ) -> Result<Went> {
        if l.keep == Choice::No {
            c.send = Step::Stopped("[contribute] keep is \"no\"".into());
            return Ok(Went::On);
        }
        if let Some((on, why, _)) = self.goes_nowhere()? {
            let at = on.pull.map(|p| p.url).unwrap_or_default();
            if let Step::Asked(q) = &c.send {
                self.core.contribute_supersede(q, why)?;
            }
            self.not_sent(c, why, &format!("Nothing was sent. It was to go on {at}"));
            return Ok(Went::On);
        }
        // What is public is the root's main of now, read from the root's own address.
        let root = l.root.clone().unwrap_or_default();
        let url = github::git_url(self.core.cfg.contribute.git_base.as_deref(), &root);
        let p = sending::as_sent(&self.place);
        let Ok(main) = blocking(move || sending::root_main(&p, &url)).await else {
            let why = format!("{root} could not be read just now");
            return Ok(self.waits(c, PHASE, &why));
        };
        // Asked each time, a second try too: the project may say something else by now.
        match self.taken_there(&main, hits).await {
            Ok(not) if not.is_empty() => {}
            Ok(not) => return self.not_taken(l, c, &not).await,
            Err(e) => return Ok(self.waits(c, PHASE, &format!("{e:#}"))),
        }
        let w = match self.core.contribute_way(l, &self.place).await {
            Ok(w) => w,
            Err(no) => return Ok(self.waits(c, PHASE, &no.why)),
        };
        // Agreed to and cut off: exactly that goes on, unless the places, the steps or the review's answers are others now.
        let answers = tests_of(self.core.passed_row(&c.branch, &c.head)?.as_ref());
        let agreed = c.agreed.as_ref().is_some_and(|a| {
            let steps = matches!(a, Ask::Send { propose, tests, .. }
                if *propose == l.proposes() && **tests == answers);
            c.send == Step::Agreed && steps && a.still(l, &w.by)
        });
        if agreed {
            if let Some(ask) = c.agreed.clone() {
                if let Err(kept) = self.may_go(&ask, &main).await? {
                    return self.send_kept(l, &w, c, &kept).await;
                }
            }
            if self.yes_holds(l, c)? {
                return self.sent(l, &w, c).await;
            }
            // The standing yes it rested on has ended. What went out before that stays and is followed; the rest is asked.
            match self.up_already(l, &w, c).await {
                Ok(Some(pull)) => return self.went_up(l, c, pull),
                Ok(None) => {}
                Err(why) => return Ok(self.waits(c, PHASE, &why)),
            }
        }
        // The look at the guarded parts was of what the checkout calls its main: the two leave from one commit, or what
        // was looked at is not what would be sent.
        let (p, r, h, m) = (
            self.place.clone(),
            remote.to_string(),
            c.head.clone(),
            main.clone(),
        );
        let one = blocking(move || {
            let looked = git::merge_base(&p, &git::main_of(&p, &r)?, &h)?;
            Ok(looked == git::merge_base(&p, &m, &h)?)
        });
        if !one.await? {
            let why = format!(
                "the checkout's main holds commits that are not on {root}'s: point its {remote} at the shared Theseus, or \
                 run `theseus self setup`"
            );
            return Ok(self.waits(c, PHASE, &why));
        }
        let s = match self.prepared(l, &main, &w.by).await? {
            Ok(s) => s,
            Err(kept) => return self.send_kept(l, &w, c, &kept).await,
        };
        let ask = self.ask_of(l, &w, &s, "").await?;
        if let Err(kept) = self.may_go(&ask, &main).await? {
            return self.send_kept(l, &w, c, &kept).await;
        }
        // One that was cut off on other terms leaves what it put up, if anything, behind it first.
        if c.agreed.is_some() && !c.gone && c.send == Step::Agreed {
            let end = offer::End::Out(offer::ASKED_AGAIN);
            let down = self.core.contribute_ended(l, &w, &self.place, c, &end);
            if !down.await? {
                return Ok(self.waits(c, PHASE, push::Pushed::NoAnswer.words()));
            }
            c.gone = true;
            c.send = Step::Open;
        }
        if matches!(c.send, Step::Asked(_)) || !self.stands_always(l, &w, &s)? {
            let card = self.send_card(l, c, ask.clone()).await?;
            if self.asked(&mut c.send, card)?.is_none() {
                return Ok(match c.send {
                    Step::No => Went::On,
                    _ => Went::Waits,
                });
            }
        }
        c.agree(ask);
        self.keep(c)?;
        self.sent(l, &w, c).await
    }

    /// What the project's own list says against a pull request of this change (`takes::rules`), as the root's `main` has it, which touches `hits`: nothing when it
    /// is one the project takes.
    async fn taken_there(&self, main: &str, hits: Vec<keel::Hit>) -> Result<Vec<String>> {
        let (p, main, h) = (self.place.clone(), main.to_string(), self.b.head.clone());
        blocking(move || {
            let paths = git::paths(&p, &main, &h)?;
            let says = Rules::at(&p, &main)?.say(&Touches {
                paths: paths.into_iter().map(|(_, path)| path).collect(),
                hits,
                // What is no text is not sent whoever takes it (`sending::parts`).
                not_text: vec![],
            });
            Ok(says.never.into_iter().chain(says.ask_first).collect())
        })
        .await
    }

    /// What a yes to `s` would be a yes to, whole.
    pub(super) async fn ask_of(
        &self,
        l: &Road,
        w: &Way,
        s: &Sending,
        protected: &str,
    ) -> Result<Ask> {
        let read = self.core.accepted_by(&self.b.branch, &self.b.head, s)?;
        let joins = match l.ours() {
            true => Some(Box::new(ours::Joins {
                address: w.by.1.clone(),
                protected: protected.to_string(),
                installs: self.installs_then().await,
                unread: self.unread,
            })),
            false => None,
        };
        Ok(Ask::Send {
            login: w.by.0.clone(),
            root: l.root.clone().unwrap_or_default(),
            fork: l.home.clone(),
            propose: l.proposes(),
            sending: s.clone(),
            body: sending::with_review(s, &read),
            tests: Box::new(tests_of(
                self.core.passed_row(&self.b.branch, &self.b.head)?.as_ref(),
            )),
            joins,
        })
    }

    /// What would be public of this change and its whole difference, for its review. None where it could not be made
    /// ready (its card then asks, whatever the standing yes). An error is what a change to this install's own root must
    /// not hold, found before its review is paid for.
    pub(super) async fn public_text(&self) -> Result<Result<Option<(Sending, String)>, Kept>> {
        let (cfg, p, r) = (
            self.core.cfg.clone(),
            self.place.clone(),
            remote_of(&self.core.cfg),
        );
        let Ok(Some(l)) = blocking(move || Road::of(&cfg, &p, &r)).await else {
            return Ok(Ok(None));
        };
        let p = sending::as_sent(&self.place);
        let (main, by) = if l.ours() {
            let (r, h) = (remote_of(&self.core.cfg), self.b.head.clone());
            let read = blocking(move || {
                let main = git::main_of(&p, &r)?;
                Ok((git::holds(&p, &main, &h)?, main, p.identity()))
            });
            match read.await? {
                // It is on main already: there is nothing to send.
                (true, ..) => return Ok(Ok(None)),
                (false, main, by) => (main, by),
            }
        } else {
            let root = l.root.clone().unwrap_or_default();
            let url = github::git_url(self.core.cfg.contribute.git_base.as_deref(), &root);
            let Ok(w) = self.core.contribute_way(&l, &self.place).await else {
                return Ok(Ok(None));
            };
            match blocking(move || sending::root_main(&p, &url)).await {
                Ok(main) => (main, w.by),
                Err(_) => return Ok(Ok(None)),
            }
        };
        let s = match self.prepared(&l, &main, &by).await? {
            Ok(s) => s,
            Err(why) if l.ours() => return Ok(Err(why)),
            Err(_) => return Ok(Ok(None)),
        };
        let (p, sc) = (sending::as_sent(&self.place), s.clone());
        let diff = blocking(move || sending::diff(&p, &sc, &[])).await;
        Ok(Ok(diff.ok().map(|d| (s, d))))
    }

    /// What would be sent, made and checked; or why it is not to be sent.
    pub(super) async fn prepared(
        &self,
        l: &Road,
        main: &str,
        by: &(String, String),
    ) -> Result<Result<Sending, Kept>> {
        let p = sending::as_sent(&self.place);
        let (main, by, ours, b) = (main.to_string(), by.clone(), l.ours(), self.b.clone());
        let unread = self.unread;
        let core = self.core.clone();
        let on = self.goes_on()?;
        let at = main.clone();
        let made = blocking(move || {
            let of = sending::Of {
                head: &b.head,
                why: &b.why,
                item: &b.item,
                by: (&by.0, &by.1),
                ours,
                unread,
                on: on.as_ref().and_then(Change::sent),
            };
            let s = match sending::make(&p, &main, &of) {
                Ok(s) => s,
                // A git that failed says nothing of the change: the next pass asks again.
                Err(e) if ours && !e.is::<sending::Unfit>() => return Err(e),
                Err(e) => return Ok(Err(Kept::of(&e))),
            };
            core.contribute_checked(&p, &s, (&b.branch, &b.head))
                .map(|r| r.map(|parts| (s, parts)))
        });
        Ok(match made.await? {
            Ok((s, parts)) => self.asks_jev(parts, &at).await?.map(|()| s),
            Err(kept) => Err(kept),
        })
    }

    /// Whether the person's standing yes covers sending `s`: the settings' or a card's, and only when the review that
    /// accepted the change read this very commit, whole.
    fn stands_always(&self, l: &Road, w: &Way, s: &Sending) -> Result<bool> {
        let always = Always::read(&self.core.store)?;
        let root = l.root.as_deref().unwrap_or_default();
        let yes =
            l.standing() || always.is_some_and(|a| a.covers(&w.by.0, root, &l.home, l.proposes()));
        Ok(yes
            && (self.core.accepted_row(&self.b.branch, &self.b.head)?)
                .is_some_and(|d| d["public"] == s.commit.as_str()))
    }

    /// A card's first words, its last, and what a yes does in one line.
    fn first_words(
        &self,
        l: &Road,
        (s, login): (&Sending, &str),
        joins: Option<&ours::Joins>,
    ) -> Result<(String, String, String)> {
        let root = l.root.as_deref().unwrap_or_default();
        let on = self.goes_on()?.filter(|_| s.after.is_some());
        let on = on.map(|on| {
            let said = [on.talk.hold, on.talk.asked.map(|(said, _)| said)];
            let said: Vec<String> = said.into_iter().flatten().collect();
            let url = on.pull.map(|p| p.url).unwrap_or_default();
            let there = match said.is_empty() {
                true => String::new(),
                false => format!("\n\nThere: {}", said.join("\n\n")),
            };
            (url, there)
        });
        let (first, last, yes) = match (joins, l.proposes()) {
            (Some(j), _) => j.words(l, s),
            (None, true) if on.is_some() => (
                format!(
                    "Put the new version of this fix on your pull request to {root}?\n\nYes: it goes there as one more commit on \
                     your fork {fork}, where anyone can read it, under your name ({login}). No: nothing is sent, and the pull \
                     request stays as it is.",
                    fork = l.home,
                ),
                String::new(),
                format!("puts it on your pull request to {root}."),
            ),
            (None, true) => (
                format!(
                    "Propose this fix to {root}?\n\nYes: it goes to your fork {fork}, where anyone can read it, and a \
                     pull request is opened on {root} under your name ({login}). No: nothing is sent, and you are not \
                     asked again.",
                    fork = l.home,
                ),
                String::new(),
                format!("puts it on {} and opens a pull request on {root}.", l.home),
            ),
            (None, false) => (
                format!(
                    "Keep this fix on your fork {fork}?\n\nYes: it goes to {fork}, where anyone can read it, under your \
                     name ({login}). No: nothing is sent, and you are not asked again.",
                    fork = l.home,
                ),
                String::new(),
                format!("puts it on {}.", l.home),
            ),
        };
        let first = match on {
            Some((url, asked)) => {
                let text = match s.unread_line() {
                    Some(line) => format!(
                        "whose title stays as it is. Its text stays too, and gets this line at its end first:\n\n{line}"
                    ),
                    None => "whose title and text stay as they are.".into(),
                };
                format!("{first}\n\nIt goes on {url}, {text}{asked}")
            }
            None => first,
        };
        Ok((first, last, yes))
    }

    /// The card that asks `ask`: what a yes does, then exactly what is sent.
    async fn send_card(&self, l: &Road, c: &Change, ask: Ask) -> Result<Card> {
        let Ask::Send {
            login,
            sending: s,
            body,
            tests,
            joins,
            ..
        } = &ask
        else {
            anyhow::bail!("this card is for a change that is sent");
        };
        let (p, sc) = (sending::as_sent(&self.place), s.clone());
        let (names, diff) = blocking(move || {
            Ok((
                sending::diff(&p, &sc, &["--stat"])?,
                sending::diff(&p, &sc, &[])?,
            ))
        })
        .await?;
        let whole = diff.lines().count() <= SHOWN_LINES;
        let (first, last, yes) = self.first_words(l, (s, login), joins.as_deref())?;
        let shown = match whole {
            true => format!("{CHANGE_WHOLE}{diff}\n```"),
            false => format!(
                "The change is long. Read it whole with:\n\ngit --no-replace-objects -C {} diff --no-ext-diff \
                 --no-textconv {} {}",
                self.place.repo.display(),
                s.base,
                s.commit
            ),
        };
        let by = blocking({
            let (p, s) = (sending::as_sent(&self.place), s.clone());
            move || sending::by_of(&p, &s)
        })
        .await?;
        let tests: String = (tests.0.iter())
            .map(|t| format!("\n- {}: {}", t.test, t.why))
            .collect();
        let first = match tests.as_str() {
            "" => first,
            _ if self.unread => format!(
                "{first}\n\nTests it removes or changes. No reviewer answered for them: this is what the model that handed the \
                 change in says of each itself:{tests}"
            ),
            _ => format!("{first}\n\nTests it removes or changes, and why the review says each is right:{tests}"),
        };
        // A yes that installs brings in what main has gained since the build that runs, too.
        let brings = match joins.as_ref().map(|j| j.installs) {
            Some(ours::Installs::Yes) => {
                let (core, p, r) = (
                    self.core.clone(),
                    self.place.clone(),
                    remote_of(&self.core.cfg),
                );
                let brings = blocking(move || {
                    let main = git::main_of(&p, &r)?;
                    Ok(core.install_brings(&p, &main, (WITH_IT, 0)))
                });
                brings.await?
            }
            _ => String::new(),
        };
        let first = match brings.as_str() {
            "" => first,
            b => format!("{first}\n\n{b}"),
        };
        let question = format!(
            "{first}\n\nWhat is sent is exactly this, and nothing else.\n\nTitle: {}\n\n{body}\n\n---\n\nAs: {by}\nBranch: {} \
             (commit {})\n{names}\n\n{shown}{last}",
            s.title,
            s.branch,
            short(&s.commit),
        );
        Ok(Card {
            branch: c.branch.clone(),
            head: c.head.clone(),
            item: c.item.clone(),
            title: s.asked(),
            opening: self.core.what_why_of(&c.branch, &c.head),
            question,
            protected: joins
                .as_ref()
                .map(|j| j.protected.clone())
                .unwrap_or_default(),
            yes,
            no: "sends nothing; you are not asked again.".into(),
            ask,
        })
    }

    /// What was agreed, put on GitHub (`offer`): a contributor's change, which ends here for the loop.
    async fn sent(&mut self, l: &Road, w: &Way, c: &mut Change) -> Result<Went> {
        let Some(Ask::Send {
            sending: s, body, ..
        }) = c.agreed.clone()
        else {
            return Ok(Went::Waits);
        };
        // One agreed to before a review was named on it has the commit's own text.
        let body = match body.is_empty() {
            true => s.text.clone(),
            false => body,
        };
        let book = Book::read(&self.core.store)?;
        if s.after.is_none() && l.proposes() && book.open_pulls() >= MAX_OPEN {
            let why = format!("{MAX_OPEN} of your pull requests are open; it waits for one to end");
            return Ok(self.waits(c, PHASE, &why));
        }
        if !self.phase("push") {
            return Ok(Went::Waits);
        }
        let on = self.goes_on()?.filter(|_| s.after.is_some());
        let known = on.as_ref().and_then(|on| on.pull.as_ref());
        let known = known.or(c.pull.as_ref()).map(|p| p.number);
        let may = self.core.contribute_may(l, c);
        let up = offer::put_up(l, w, &self.place, (&s, &body), (known, None), &may).await?;
        match up {
            // Nothing more went, and the next pass asks him.
            Up::Branch(push::Pushed::Halted) => Ok(self.waits(c, PHASE, yes::ENDED)),
            Up::Closed(p) if s.after.is_some() => {
                let why = "its pull request was closed meanwhile";
                self.not_sent(c, why, &format!("Nothing was sent. It was {}", p.url));
                Ok(Went::On)
            }
            Up::There(p) => self.went_up(l, c, p),
            Up::Closed(p) => self.went_up(l, c, Some(p)),
            Up::Branch(push::Pushed::NoAnswer) => {
                Ok(self.waits(c, PHASE, push::Pushed::NoAnswer.words()))
            }
            Up::Branch(why) => {
                self.not_sent(
                    c,
                    why.words(),
                    "Nothing was sent. `theseus self setup` checks the key and the fork.",
                );
                Ok(Went::On)
            }
            Up::Another(p) => {
                let why = "the pull request GitHub names is not the one you agreed to";
                self.not_sent(c, why, &format!("Look at it: {}", p.url));
                Ok(Went::On)
            }
            Up::Unknown(e) => {
                let why = self.core.tools.scrubber.scrub(&e.message).0;
                Ok(self.waits(c, PHASE, &why))
            }
            // A key that may not open one (a narrower key, a project that takes none): GitHub's own page does.
            Up::Refused(e) if matches!(e.status, Some(403 | 404 | 422)) => {
                let root = l.root.as_deref().unwrap_or_default();
                let page = github::compare_page(root, l.owner(), &s.branch, &s.title, &body);
                c.send = Step::Done;
                self.told_sent(
                    c,
                    &format!(
                        "It is on your fork {}. The key may not open the pull request, so the last press is yours, on \
                         GitHub's page, filled in: {page}",
                        l.home
                    ),
                );
                Ok(Went::On)
            }
            Up::Refused(e) => {
                let why = self.core.tools.scrubber.scrub(&e.message).0;
                Ok(self.waits(c, PHASE, &why))
            }
        }
    }

    fn told_sent(&self, c: &Change, text: &str) {
        self.contributed(c, None, false);
        self.core.contribute_tell(
            crate::owner_note::Kind::Fyi,
            &format!("Sent: {}", c.title),
            "you said yes to it",
            text,
        );
    }

    /// Use it here: the card or `[self] install = "auto"`, the line in use, its gate, its install.
    async fn use_here(&mut self, remote: &str, c: &mut Change, protected: &str) -> Result<Went> {
        let install = self.core.cfg.self_improve.install;
        if install == SelfInstall::Off {
            c.here = Step::Stopped("[self] install is \"off\"".into());
            return Ok(Went::On);
        }
        // One that nobody but its maker has read is asked about, whatever the setting.
        let auto = install == SelfInstall::Auto && protected.is_empty() && !self.unread;
        if c.here != Step::Agreed && !auto {
            let card = self.use_card(c, protected).await;
            if self.asked(&mut c.here, card)?.is_none() {
                return Ok(match c.here {
                    Step::No => Went::On,
                    _ => Went::Waits,
                });
            }
        }
        c.here = Step::Agreed;
        self.keep(c)?;
        // An install under way ends first; this one is then made on what it left.
        if let Some(why) = self.core.install_blocked() {
            return Ok(self.waits(c, "install", &why));
        }
        if !self.phase("lock") {
            return Ok(Went::Waits);
        }
        // One join or install at a time on this machine, as today.
        let core = self.core.clone();
        let holder = format!(
            "theseusd self-use {} (pid {})",
            c.branch,
            std::process::id()
        );
        let held = lock::take(
            &lock_dir(&core.cfg),
            &holder,
            self.seams.lock_wait,
            self.seams.lock_every,
            || refused(&core),
        )
        .await?;
        let held = match held {
            Ok(h) => h,
            Err(why) => {
                self.stop("lock", &why, Value::Null);
                return Ok(Went::Waits);
            }
        };
        let done = self.built_here(remote, c).await;
        let said = match &done {
            Ok(Some(m)) => format!("built {} into {m}", c.branch),
            Ok(None) => format!("stopped {}", c.branch),
            Err(e) => format!("failed {}: {e:#}", c.branch),
        };
        if let Err(e) = held.release(&said) {
            tracing::warn!(error = %format!("{e:#}"), "self-contribute: the join lock was not released");
        }
        let Some(commit) = done? else {
            return Ok(match c.here.settled() {
                true => Went::On,
                false => Went::Waits,
            });
        };
        self.hand_on(c, commit).await
    }

    /// Give the build to what installs it: the administrator's helper, else the join's own unit. What then runs says
    /// whether it took (`Core::contribute_ran`); a build nothing took is made again.
    async fn hand_on(&mut self, c: &mut Change, commit: String) -> Result<Went> {
        if !self.phase("install") {
            return Ok(Went::Waits);
        }
        if self.he_stopped_it()? {
            c.here = Step::Stopped(STOPPED.into());
            self.stop("install", STOPPED, Value::Null);
            return Ok(Went::On);
        }
        // Written before it is handed on, so a stop in between is found as a build nothing took.
        c.here = Step::Handed;
        self.keep(c)?;
        if self.core.root_install_applies().await {
            let (core, place) = (self.core.clone(), self.place_to_install());
            if core
                .root_install_after_join(&place, &commit, &c.branch, &c.title)
                .await
            {
                return Ok(Went::Waits);
            }
        }
        let (p, i, m) = (
            self.place_to_install(),
            self.seams.installer.clone(),
            commit.clone(),
        );
        let started = self.start_install(&commit, move || i.start(&p, &m)).await;
        match started {
            Ok(Started::Unit(unit)) => {
                tracing::info!(%unit, "self-contribute: the install is handed to its unit");
                Ok(Went::Waits)
            }
            // The owner is told the one step that installs it: it is his now, and the next build has it too.
            Ok(Started::NotInstalled(n)) => {
                self.core
                    .self_install_not_installed(&c.branch, &c.item, &commit, &n)?;
                c.here = Step::Done;
                Ok(Went::On)
            }
            Err(e) => {
                self.stop(
                    "install",
                    &format!("the install did not start: {e:#}"),
                    Value::Null,
                );
                Ok(Went::Waits)
            }
        }
    }

    /// The fixes that are in use already and come along with `c`, for its card.
    fn along_with(&self, c: &Change) -> String {
        let used = match self.core.contribute_line(Some(&c.head)) {
            Ok(used) => used,
            Err(e) => return format!("\n\n{}", crate::rsi::changes::unread(&e)),
        };
        let one = |u: &Change| {
            let item = crate::task_graph::get(&self.core.store, &u.item);
            let item = item
                .ok()
                .flatten()
                .map(|t| crate::rsi::backlog::plain_title(&t.title));
            Brought {
                name: item.unwrap_or_else(|| u.title.clone()),
                does: u.title.clone(),
            }
        };
        match used.iter().map(one).collect::<Vec<_>>().as_slice() {
            [] => String::new(),
            all => format!(
                "\n\n{}",
                listed("The fixes you use already, which it keeps", all)
            ),
        }
    }

    async fn use_card(&self, c: &Change, protected: &str) -> Card {
        let along = self.along_with(c);
        let title = match sending::title_of(&self.b.why, &self.b.item) == c.title {
            true => sending::asked_of(&self.b.why, &self.b.item),
            false => c.title.clone(),
        };
        let asks = self.core.cfg.self_improve.install.asks();
        let helper = match (self.core.root_install_applies().await, asks) {
            (true, true) => " The administrator's helper asks once more before it installs.",
            _ => " Nothing asks again before it restarts.",
        };
        let touches = match protected.is_empty() {
            true => String::new(),
            false => format!(
                "\n\nIt touches guarded parts of Theseus, so only your own press in your DM says yes:\n{protected}"
            ),
        };
        let read = match self.unread {
            true => "no second model has read it",
            false => "a second model read and accepted it",
        };
        let question = format!(
            "Use this fix in your own Theseus now?\n\nYes: Theseus is built from the shared Theseus of today with this fix \
             and the ones you use already, checked, and restarts on it.{helper} No: it is not used here, and you are not \
             asked again.{touches}\n\n{title}{along}\n\nIts test fails without it, and {read}. To read \
             it:\n\ngit -C {} log --reverse --patch --stat origin/main..{}",
            self.place.repo.display(),
            c.head
        );
        Card {
            ask: Ask::Use {
                head: c.head.clone(),
            },
            branch: c.branch.clone(),
            head: c.head.clone(),
            item: c.item.clone(),
            title,
            opening: self.core.what_why_of(&c.branch, &c.head),
            question,
            protected: protected.to_string(),
            yes: "builds it into your Theseus and restarts on it.".into(),
            no: "leaves your Theseus as it is; you are not asked again.".into(),
        }
    }

    /// Under the lock: the line in use with `c`, its gate, and the record of it. The commit to install.
    async fn built_here(&mut self, remote: &str, c: &mut Change) -> Result<Option<String>> {
        if !self.phase("merge") {
            return Ok(None);
        }
        let used = self.core.contribute_line(Some(&c.head))?;
        let (p, r, new) = (self.place.clone(), remote.to_string(), c.clone());
        let line = match blocking(move || line::make(&p, &r, &used, Some(&new))).await? {
            Ok(l) => l,
            Err(line::Unmade::Held) => {
                c.here = Step::Stopped("the shared Theseus has it already".into());
                return Ok(None);
            }
            Err(line::Unmade::Conflict(why)) => {
                c.here = Step::Stopped(why.clone());
                self.conflicted(remote, &why).await?;
                return Ok(None);
            }
            Err(line::Unmade::Older(old, why)) => {
                let why = older_words(&old, &why);
                let new = c.waits.as_deref() != Some(why.as_str());
                self.waits(c, "merge", &why);
                if new {
                    let title = format!("Not built yet: {}", c.title);
                    self.core.contribute_tell(
                        crate::owner_note::Kind::Action,
                        &title,
                        "a fix you use is in its way",
                        &why,
                    );
                }
                return Ok(None);
            }
        };
        let close = |r: &Self| {
            let _ = tree::close(&r.place, &line.t);
        };
        if !self.phase("gate") {
            close(self);
            return Ok(None);
        }
        let run = match tree::gate(&self.place, &line.t).await {
            Ok(tree::Gated::Ran(r)) => r,
            Ok(tree::Gated::Stopped(why)) => {
                close(self);
                self.stop("gate", &why, Value::Null);
                return Ok(None);
            }
            Err(e) => {
                close(self);
                self.stop("gate", &format!("the gate did not run: {e:#}"), Value::Null);
                return Ok(None);
            }
        };
        close(self);
        if run.verdict != Verdict::Green {
            let why = format!(
                "the gate on the shared Theseus with your fixes is {}",
                run.verdict.name()
            );
            c.here = Step::Stopped(why.clone());
            self.stop("gate", &why, json!({"log": run.log, "used": false}));
            self.core.contribute_tell(
                crate::owner_note::Kind::Fyi,
                &format!("Not used here: {}", c.title),
                &why,
                &crate::owner_note::detailed(
                    "Your Theseus is as it was.",
                    &[&format!("the log: {}", run.log.display())],
                ),
            );
            return Ok(None);
        }
        self.core.contribute_held(&line)?;
        c.built = Some(line.commit.clone());
        // Before the install, which restarts Theseus: the next start finds what was built, and of what.
        self.keep(c)?;
        self.contributed(
            c,
            Some(json!({
                "base": line.base, "heads": line.heads, "gate_secs": run.secs,
                "gate": format!("{} (the gate, blob {})", run.verdict.name(), run.blob),
            })),
            false,
        );
        Ok(Some(line.commit))
    }
}

/// What the person is told when a fix in use is in the way of a new build.
fn older_words(old: &Change, why: &str) -> String {
    format!(
        "\"{}\", which you use here, no longer fits the shared Theseus of today ({why}). Your Theseus stays as it is until \
         you take that one out: `theseus self revert {}`",
        old.title,
        old.commit().map_or("", short)
    )
}

impl Core {
    /// Everything of `s`, the change `(branch, head)`, that would be public, once the checks by code let it go: `Err` with the reason,
    /// which names kinds and places and never the words. Whether it reveals something private is Jev's to say
    /// ([`Core::contribute_private`]).
    fn contribute_checked(
        &self,
        p: &tree::Place,
        s: &Sending,
        (branch, head): (&str, &str),
    ) -> Result<Result<private::Parts, Kept>> {
        let parts = match sending::parts(p, s) {
            Ok(parts) => parts,
            Err(e) => return Ok(Err(Kept::of(&e))),
        };
        // The project's own scrub and the exam rule, on the reviewed head itself, as before any push.
        let t = git::detached(p, "publish", branch, head)?;
        let cleared = tree::cleared(p, &t, branch, &|s| self.tools.scrubber.scrub(s).1);
        let _ = tree::close(p, &t);
        Ok(match cleared {
            Ok(_) => Ok(parts),
            Err(e @ tree::Refused::Git(_)) => Err(Kept::Unread(e.to_string())),
            Err(e) => Err(Kept::Holds(e.to_string())),
        })
    }

    /// Whether the administrator's helper has its card out for `commit`: the card itself, not what was written of it, since
    /// a stop between the two leaves one without the other.
    pub(in crate::rsi) fn helper_asks(&self, commit: &str) -> Result<bool> {
        Ok((self.kernel.pending_confirms()?.iter()).any(|a| {
            a.tool == super::root_install::ACK
                && (a.proposal.as_ref()).is_some_and(|p| p.args["merge"] == commit)
        }))
    }

    /// Whether the build `c` was handed on with has come to its end, and to which: it runs, the owner declined it at the
    /// helper's card, or nothing took it. False while it is still under way.
    fn contribute_ran(&self, c: &mut Change) -> Result<bool> {
        let built = c.built.clone().unwrap_or_default();
        let kinds = [
            "self.root_install",
            "self.install.not_installed",
            "self.install.mismatch",
        ];
        let rows = super::rows_of(&self.store, &kinds)?;
        let Some(rows) = rows else {
            return Ok(false);
        };
        let of = |kind: &str| {
            let mine =
                |r: &&crate::ledger::LedgerRow| r.kind == kind && r.data["merge"] == built.as_str();
            rows.iter().rev().find(mine)
        };
        let helper = of("self.root_install").and_then(|r| r.data["step"].as_str());
        let waits = self.helper_asks(&built)?;
        if self.runs_commit().as_deref() == Some(built.as_str()) {
            c.here = Step::Done;
        } else if waits || self.install_blocked().is_some() {
            return Ok(false);
        } else if matches!(helper, Some("declined" | "expired")) {
            c.here = Step::No;
        } else if of("self.install.not_installed").is_some() {
            c.here = Step::Done;
        } else if of("self.install.mismatch").is_some()
            || matches!(
                helper,
                Some("failed" | "refused" | "rolled_back" | "unhealthy")
            )
            || c.tries >= 2
        {
            c.here = Step::Stopped("it was built, and its install did not take".into());
            self.contribute_tell(
                crate::owner_note::Kind::Action,
                &format!("Not used here: {}", c.title),
                "it was built, and its install did not take",
                "Your Theseus is as it was. `theseus self log` has what the install said.",
            );
        } else {
            // One that his halt ended (issue 171) did not fail.
            c.tries += u32::from(helper != Some("halted"));
            c.here = Step::Agreed;
        }
        Ok(true)
    }

    /// The changes in what this Theseus runs or is about to, without `but`.
    fn contribute_line(&self, but: Option<&str>) -> Result<Vec<Change>> {
        let all = Book::read(&self.store)?.changes.into_iter();
        Ok(all
            .filter(|c| c.in_line() && Some(c.head.as_str()) != but)
            .collect())
    }

    /// The changes the root's main holds by now need no place in the line any more.
    fn contribute_held(&self, line: &line::Line) -> Result<()> {
        if line.held.is_empty() {
            return Ok(());
        }
        Book::update(&self.store, |b| {
            for h in &line.held {
                if let Some(c) = b.of(&h.head) {
                    c.out = true;
                }
            }
        })
    }

    /// This Theseus runs `commit`, the build `row` tells of: every change in it is in use.
    pub(super) fn contribute_runs(&self, commit: &str, row: &Value) -> Result<()> {
        let heads: Vec<&str> = (row["numbers"]["heads"].as_array().into_iter().flatten())
            .filter_map(Value::as_str)
            .collect();
        Book::update(&self.store, |b| {
            for h in heads {
                if let Some(c) = b.of(h) {
                    c.used = Some(commit.to_string());
                    c.here = Step::Done;
                }
                b.replaces(h);
            }
        })
    }

    /// The row by which `head` went on to its card: the review that accepted it, or the word that it had none.
    fn passed_row(&self, branch: &str, head: &str) -> Result<Option<Value>> {
        let rows = super::rows_of(&self.store, &["self.review.verdict"])?.unwrap_or_default();
        let is = |d: &Value| {
            d["branch"] == branch
                && d["head"] == head
                && (d["verdict"].as_str()).is_some_and(super::unreviewed::goes_on)
                && !super::unproven_accept(d)
        };
        Ok(rows.into_iter().rev().map(|r| r.data).find(is))
    }

    /// The row of the review that accepted `head`, the newest that counts. A change with no review has none.
    fn accepted_row(&self, branch: &str, head: &str) -> Result<Option<Value>> {
        let rows = super::rows_of(&self.store, &["self.review.verdict"])?.unwrap_or_default();
        let is = |d: &Value| {
            d["branch"] == branch
                && d["head"] == head
                && d["verdict"] == "accept"
                && !super::unproven_accept(d)
        };
        Ok(rows.into_iter().rev().map(|r| r.data).find(is))
    }

    /// The review that accepted `head`, in words that may be public: which model read `s`, whether whole, and, for each
    /// test the change removes or changes, that it answered for it by name. Why it said so is on the card and stays
    /// here, since it was given what the fix was made from.
    fn accepted_by(&self, branch: &str, head: &str, s: &Sending) -> Result<String> {
        let accepted = self.passed_row(branch, head)?;
        let accepted = accepted.as_ref();
        let named = |t: &TestSaid| format!("\n- {}", t.test);
        let tests: String = tests_of(accepted).0.iter().map(named).collect();
        if accepted.is_some_and(|d| d["verdict"] == super::unreviewed::WORD) {
            let tests = match tests.as_str() {
                "" => String::new(),
                _ => format!(
                    "\n\nThis change removes or changes tests. The model that made it says of each that what it held is still \
                     held, or need not be any more; nobody else has read that.{tests}"
                ),
            };
            return Ok(format!(
                "The review: none. The model that made this change decided that it needs no review.{tests}"
            ));
        }
        // A model by the name everybody knows it by; one of the person's own may be called anything.
        let everybodys = crate::catalog::Catalog::builtin();
        let model = accepted
            .and_then(|d| d["model"].as_str())
            .filter(|m| everybodys.get(m).is_some())
            .unwrap_or("a second model");
        let whole = match accepted.is_some_and(|d| d["public"] == s.commit.as_str()) {
            true => "the whole change",
            false => "the change",
        };
        let tests = match tests.as_str() {
            "" => String::new(),
            _ => format!(
                "\n\nThis change removes or changes tests. The review answered for each: what it held is still held, or \
                 need not be any more.{tests}"
            ),
        };
        Ok(format!(
            "The review: {model} read {whole} and accepted it.{tests}"
        ))
    }

    /// What he said to the cards about his pull requests, carried out; and, at most once an hour, how the open ones stand and
    /// what was said there. What ended is told, once: of a change that Theseus merges itself, by its join.
    pub(super) async fn contribute_follow(
        self: &Arc<Self>,
        now_ms: u64,
        seams: &Seams,
    ) -> Result<()> {
        let Some(repo) = self.cfg.self_improve.repo.clone() else {
            return Ok(());
        };
        let place = self.tools.self_pr.place(&repo);
        self.contribute_kept_or_not()?;
        self.contribute_answers(&place).await?;
        let book = Book::read(&self.store)?;
        let is = |c: &Change| c.opened_by_hand() || (c.open_pull().is_some() && c.undo.is_none());
        if !book.changes.iter().any(is) || now_ms.saturating_sub(book.asked_ms) < FOLLOW_EVERY_MS {
            return Ok(());
        }
        Book::update(&self.store, |b| b.asked_ms = now_ms)?;
        let (cfg, p, r) = (self.cfg.clone(), place.clone(), remote_of(&self.cfg));
        let Ok(Some(l)) = blocking(move || Road::of(&cfg, &p, &r)).await else {
            return Ok(());
        };
        let Ok(Some(to)) = self.contribute_hub(&l, &place).await else {
            return Ok(());
        };
        let hub = &to.hub;
        for mut c in book.changes.into_iter().filter(is) {
            found_by_hand(hub, &mut c).await;
            let Some(p) = c.pull.clone().filter(|p| p.state == PullState::Open) else {
                continue;
            };
            // Another place's, by settings that changed since: `offer` says so.
            if !c.agreed.as_ref().is_some_and(|a| a.goes_by(&l)) {
                continue;
            }
            let Ok(now) = hub.pull(&p.root, p.number).await else {
                continue;
            };
            if c.joins() {
                if now.open {
                    self.contribute_hear(&to, &place, (&c.head, &now), seams)
                        .await?;
                    continue;
                }
                // Nothing more is waited for: the join finds how it ended.
                Book::update(&self.store, |b| {
                    if let Some(c) = b.of(&c.head) {
                        c.pull = Some(Opened::of(&p.root, &now));
                        c.talk.hold = None;
                    }
                })?;
                continue;
            }
            match (now.open, now.merged.clone()) {
                (_, Some(m)) => self.contribute_over(&c, &p, PullState::Accepted(m))?,
                (false, None) => self.contribute_over(&c, &p, PullState::Declined)?,
                (true, None) => {
                    Book::update(&self.store, |b| {
                        b.of(&c.head).map(|o| o.pull = c.pull.clone())
                    })?;
                    self.contribute_hear(&to, &place, (&c.head, &now), seams)
                        .await?;
                }
            }
        }
        Ok(())
    }

    /// The pull request `p` of a contributor's change `c` came to its end: told, and acted on.
    fn contribute_over(&self, c: &Change, p: &Opened, state: PullState) -> Result<()> {
        let accepted = matches!(state, PullState::Accepted(_));
        Book::update(&self.store, |b| {
            if let Some(c) = b.of(&c.head) {
                c.pull = Some(Opened { state, ..p.clone() });
            }
            // The root has it, so no version of it has a place of its own here.
            if accepted {
                b.replaces(&c.head);
            }
        })?;
        // The version in use may be one before the one that was declined.
        let all = Book::read(&self.store)?.changes.into_iter().rev();
        let same = |o: &Change| o.head == c.head || (!c.item.is_empty() && o.item == c.item);
        let used = all.filter(same).find(Change::in_line);
        let (kind, title, why, text) = match (accepted, used) {
            (true, _) => (
                crate::owner_note::Kind::Fyi,
                format!("Your fix is in the shared Theseus: {}", c.title),
                "the project accepted it",
                format!("Thank you. {}", p.url),
            ),
            (false, Some(c)) => {
                let q = self.contribute_ask(&Card {
                    ask: Ask::Keep {
                        head: c.head.clone(),
                    },
                    branch: c.branch.clone(),
                    head: c.head.clone(),
                    item: c.item.clone(),
                    title: c.title.clone(),
                    opening: self.what_why_of(&c.branch, &c.head),
                    question: format!(
                        "{} did not take this fix. Go on using it here?\n\n{}\n\nWhy is on GitHub: {}\n\nYes: your \
                         Theseus keeps it. No: it is left out at the next build.",
                        p.root, c.title, p.url
                    ),
                    protected: String::new(),
                    yes: "keeps it in your Theseus.".into(),
                    no: "leaves it out at the next build.".into(),
                })?;
                return Book::update(&self.store, |b| {
                    if let Some(c) = b.of(&c.head) {
                        c.kept = Some(q);
                    }
                });
            }
            (false, None) => (
                crate::owner_note::Kind::Fyi,
                format!("Not taken: {}", c.title),
                "the project closed the pull request",
                format!("Why is on GitHub: {}", p.url),
            ),
        };
        self.contribute_tell(kind, &title, why, &text);
        Ok(())
    }

    /// The one change `want` names: by the build that brought it in, else by a commit that ran with it.
    fn contribute_named(&self, want: &str) -> Result<Change> {
        let bad = |why: String| anyhow::Error::from(crate::rsi::revert::BadMerge(why));
        let book = Book::read(&self.store)?;
        // By the build that brought it in, which is its own; a commit that ran may hold several.
        let is = |c: &Option<String>| c.as_deref().is_some_and(|u| u.starts_with(want));
        let by = |of: fn(&Change) -> &Option<String>| -> Vec<&Change> {
            book.changes.iter().filter(|c| is(of(c))).collect()
        };
        let mut named = by(|c| &c.built);
        if named.is_empty() {
            named = by(|c| &c.used);
        }
        match named.as_slice() {
            [c] => Ok((*c).clone()),
            [] => Err(bad(format!(
                "no change used here was built as {want}: `theseus self log` lists them"
            ))),
            more => Err(bad(format!(
                "{want} names {} changes: use more of it",
                more.len()
            ))),
        }
    }

    /// The owner's word that a change used here is not to be used any more (`theseus self revert`): it leaves the
    /// line in use, which is built again without it and installed. Nothing is sent.
    pub(crate) async fn contribute_take_out(
        self: &Arc<Self>,
        want: &str,
        seams: &crate::rsi::revert::Seams,
    ) -> Result<theseus_protocol::rsi::SelfRevertResult> {
        // Never beside a pass, which may be building the line this changes.
        let _one = self.rsi.pipeline.joins.lock().await;
        let c = self.contribute_named(want)?;
        let built = c.commit().unwrap_or_default().to_string();
        let answer = |changed: bool, revert: String| theseus_protocol::rsi::SelfRevertResult {
            merge: built.clone(),
            revert,
            item: Some(c.item.clone()),
            changed,
        };
        // Said before: nothing is left to do, unless what runs has it still, because no build without it was made.
        let runs = self.runs_commit();
        if c.out && (runs.is_none() || c.used != runs) {
            return Ok(answer(false, String::new()));
        }
        // One was made, and what installs it has it: it is that one's turn, not another's.
        let rows = super::rows_of(&self.store, &["self.contributed"])?
            .context("the ledger's index is still being built: ask again in a minute")?;
        let made = (rows.iter().rev())
            .find(|r| r.data["numbers"]["without"] == c.head.as_str())
            .and_then(|r| r.data["merge"].as_str());
        if let Some(made) = made.filter(|_| c.out) {
            if self.helper_asks(made)? || self.install_blocked().is_some() {
                return Ok(answer(false, made.to_string()));
            }
        }
        let repo = (self.cfg.self_improve.repo.clone())
            .context("[self] repo is not set, so nothing can be built")?;
        let mut place = self.tools.self_pr.place(&repo);
        place.launcher = place.launcher.map(Launcher::first);
        let holder = format!(
            "theseusd self-revert {} (pid {})",
            short(&built),
            std::process::id()
        );
        let held = lock::take(
            &lock_dir(&self.cfg),
            &holder,
            seams.lock_wait,
            seams.lock_every,
            || None,
        )
        .await?
        .map_err(anyhow::Error::msg)?;
        // His word stands from here, whatever the build then says: two that are in each other's way go one after the other.
        Book::update(&self.store, |b| {
            if let Some(o) = b.of(&c.head) {
                o.out = true;
            }
        })?;
        let done = self.without(&place, &c).await;
        let said = match &done {
            Ok(l) => format!("built {} without {}", l.commit, c.branch),
            Err(e) => format!("failed without {}: {e:#}", c.branch),
        };
        if let Err(e) = held.release(&said) {
            tracing::warn!(error = %format!("{e:#}"), "self-contribute: the join lock was not released");
        }
        let line = done.with_context(|| {
            format!(
                "your own copy of \"{}\" is out of every build from now on, and what runs is as it was, because no build \
                 without it could be made yet",
                c.title
            )
        })?;
        let revert = line.commit.clone();
        let result = answer(true, revert.clone());
        self.contribute_held(&line)?;
        self.rec(None).record(&SelfContributed {
            item: c.item.clone(),
            branch: c.branch.clone(),
            head: c.head.clone(),
            why: "the owner took it out".into(),
            cost_usd: 0.0,
            pull: c.pull.as_ref().map(|p| p.url.clone()),
            fork: None,
            merge: Some(revert.clone()),
            built: json!({"base": line.base, "heads": line.heads, "without": c.head}),
            done: false,
        });
        let what = (
            c.branch.clone(),
            format!("without your own copy of \"{}\"", c.title),
        );
        if !self
            .root_install_after_join(&place, &revert, &what.0, &what.1)
            .await
        {
            let (p, i, m) = (place.clone(), seams.installer.clone(), revert);
            match blocking(move || i.start(&p, &m)).await? {
                super::install::Started::Unit(unit) => {
                    tracing::info!(%unit, "self-contribute: the install without it is handed to its unit");
                }
                super::install::Started::NotInstalled(n) => {
                    self.self_install_not_installed(&c.branch, &c.item, &result.revert, &n)?;
                }
            }
        }
        Ok(result)
    }

    /// The line in use without `c`, green at its gate.
    async fn without(&self, place: &tree::Place, c: &Change) -> Result<line::Line> {
        let used = self.contribute_line(Some(&c.head))?;
        let (p, r) = (place.clone(), super::remote_of(&self.cfg));
        let line = match blocking(move || line::make(&p, &r, &used, None)).await? {
            Ok(l) => l,
            Err(line::Unmade::Held) => anyhow::bail!("the shared Theseus holds it"),
            Err(line::Unmade::Conflict(why)) => anyhow::bail!("{why}"),
            Err(line::Unmade::Older(old, why)) => anyhow::bail!(older_words(&old, &why)),
        };
        let run = tree::gate(place, &line.t).await;
        let _ = tree::close(place, &line.t);
        let run = run?.ran()?;
        if run.verdict != Verdict::Green {
            anyhow::bail!(
                "the build without it is {} at its gate ({}): your Theseus is as it was",
                run.verdict.name(),
                run.log.display()
            );
        }
        Ok(line)
    }

    /// The answers to "go on using it?": a no takes the change out of the line in use.
    fn contribute_kept_or_not(&self) -> Result<()> {
        for c in Book::read(&self.store)?.changes {
            let Some(q) = c.kept else { continue };
            let stands = self.contribute_stands(&q)?;
            if stands == Stands::Waiting {
                continue;
            }
            Book::update(&self.store, |b| {
                if let Some(o) = b.of(&c.head) {
                    o.kept = None;
                    o.out |= stands == Stands::No;
                }
            })?;
        }
        Ok(())
    }
}

/// The pull request of a change whose last press was left to the person, on GitHub's own page, once they made it.
async fn found_by_hand(hub: &github::GitHub, c: &mut Change) {
    if !c.opened_by_hand() {
        return;
    }
    let Some(Ask::Send {
        root,
        fork,
        sending,
        ..
    }) = &c.agreed
    else {
        return;
    };
    let owner = fork.split_once('/').map_or("", |(o, _)| o);
    if let Ok(Some(p)) = hub.pull_from(root, owner, &sending.branch).await {
        c.pull = Some(Opened {
            state: PullState::Open,
            ..Opened::of(root, &p)
        });
    }
}

//! What other people offer to the project (issue 180): their pull requests and their reports of a fault, read as outside text,
//! held against what they claim, and put before the maintainer, who alone decides. `docs/design/taking-in.md`.
//!
//! - **Where**: on an install that merges into the root itself, whose key is on the project's list (`rsi::signers`) and whose GitHub
//!   key may write there. Nobody else's Theseus speaks for a project.
//! - **Who reads**: code says what an offer touches and how its public checks came out ([`look`], [`rules`]); one turn with no tool
//!   but its form says whether it does what it says ([`reader`]). At most [`READS`] a day, [`OF_ONE`] of one writer's, the oldest
//!   first, each inside the self budget: a flood costs no more than a day's.
//! - **What he gets**: one card a day, from the morning on, and only when there is something new; after his answer the next one.
//!   Each has its own answers ([`Offer`]); what would be said in his name stands on it word for word.
//! - **What is done**: what he pressed, once, and only while the offer is as that card showed it. Nothing is said, merged, closed or
//!   filed without it, and there is no answer for always.
//! - **Nothing of an offer is built or run on this machine.** A take ([`land`]) merges files and signs a commit; what runs it is the
//!   project's public checks.

pub mod book;
mod land;
pub mod look;
pub mod reader;
pub mod rules;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_land;

use std::sync::Arc;

use anyhow::{Context as _, Result};
use serde::{Deserialize, Serialize};
use theseus_store::NewRecord;

use self::book::{Book, Kind, Step, Taking, Theirs};
use self::look::{digest, Facts, Gate};
use self::reader::{Ask as ReadAsk, Made};
use self::rules::Rules;
use super::contribute::card::{Ask, Card, Stands};
use super::contribute::github::{Entry, Failed, GitHub, Word, COMMENT};
use super::contribute::road::Road;
use super::contribute::sending::BY;
use super::contribute::Kept;
use super::{blocking, git, refused, remote_of, Seams};
use crate::owner_note::{detailed, Kind as Note};
use crate::rpc::Core;
use crate::rsi::signers;
use crate::rsi::tree::Place;

/// The most offers read in a day, and the most of one writer's.
pub const READS: usize = 5;
pub const OF_ONE: usize = 2;
/// The most offers whose public checks are asked about at one look, those not asked about for longest first.
const POLLS: usize = 20;
/// How often GitHub is asked what there is.
const LOOK_EVERY_MS: u64 = 60 * 60 * 1000;
/// How long an offer waits for its public checks before it is read without them.
const CHECKS_MS: u64 = 6 * 60 * 60 * 1000;
/// How long one that has no checks yet waits for some to begin.
const BEGIN_MS: u64 = 60 * 60 * 1000;
/// How long `Later` is.
const LATER_MS: u64 = 7 * 24 * 60 * 60 * 1000;

/// One answer of a card about an offer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum Offer {
    /// Merge the pull request.
    Take,
    /// Put the report into the backlog, as `says` and nothing else.
    File {
        says: String,
    },
    /// Say `text` there.
    Ask {
        text: String,
    },
    /// Say `text` there and close it.
    Decline {
        text: String,
    },
    Later,
}

impl Offer {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Take => "Take it",
            Self::File { .. } => "Take it into the backlog",
            Self::Ask { .. } => "Ask",
            Self::Decline { .. } => "Decline",
            Self::Later => "Later",
        }
    }
}

/// `s` as somebody else's words stand in a line of ours: one line, in code marks, with nothing in it that does not show.
pub(in crate::rsi::join) fn quoted(s: &str) -> String {
    let shown: String = (s.chars().filter(|c| !look::shows_not(*c)))
        .map(|c| if c == '`' { '\'' } else { c })
        .collect();
    let line: Vec<&str> = shown.split_whitespace().collect();
    format!("`{}`", crate::scrub::safe::head(&line.join(" "), 120).0)
}

/// GitHub as the maintainer's account, and the place the merges are made in.
pub(super) struct At {
    pub hub: GitHub,
    pub login: String,
    pub root: String,
    pub road: Road,
    pub place: Place,
    pub remote: String,
}

/// The day of `now_ms` on this machine's clock, and its hour.
fn day_of(now_ms: u64) -> (String, u32) {
    let l = crate::wake::local(now_ms);
    (format!("{:04}-{:02}-{:02}", l.year, l.month, l.day), l.hour)
}

impl Core {
    /// Whether he answered a card about an offer, and nothing was made of it yet.
    pub(in crate::rsi) fn takes_answered(&self) -> Result<bool> {
        let book = Book::read(&self.store)?;
        for t in book.theirs.iter().filter(|_| !book.shut) {
            if let Step::Asked(q) = &t.step {
                if self.contribute_stands(q)? != Stands::Waiting {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    /// What was taken from other people: each as the merge that main moved to, and the commit that was offered.
    pub(in crate::rsi) fn takes_on_main(&self) -> Result<Vec<(String, String)>> {
        let rows = crate::rsi::join::rows_of(&self.store, &["self.taken"])?;
        let rows = rows.context("the ledger's index is still being made")?;
        let text = |v: &serde_json::Value| v.as_str().unwrap_or_default().to_string();
        Ok((rows.iter())
            .map(|r| (text(&r.data["merge"]), text(&r.data["head"])))
            .collect())
    }

    /// One look at what was offered: his answers carried out, what is under way brought on, once an hour what is new, a few of
    /// them read, and the next card asked. Its trouble is its own: the join's pass goes on.
    pub(in crate::rsi::join) async fn takes_pass(self: &Arc<Self>, now_ms: u64, seams: &Seams) {
        if let Err(e) = self.takes(now_ms, seams).await {
            tracing::warn!(error = %format!("{e:#}"), "self-takes: a look at what others offer failed");
        }
    }

    async fn takes(self: &Arc<Self>, now_ms: u64, seams: &Seams) -> Result<()> {
        let Some(repo) = self.cfg.self_improve.repo.clone() else {
            return Ok(());
        };
        if !self.cfg.contribute.joins_the_root() {
            return Ok(());
        }
        self.takes_found()?;
        let book = Book::read(&self.store)?;
        let due = now_ms.saturating_sub(book.looked_ms) >= LOOK_EVERY_MS;
        if !due && book.shut {
            return Ok(());
        }
        if !due && !book.theirs.iter().any(Theirs::under_way) && !self.takes_answered()? {
            return self.takes_ask(now_ms);
        }
        let place = self.tools.self_pr.place(&repo);
        let Some(at) = self.takes_at(&place).await? else {
            // Asked again in an hour: nothing here is this install's to say.
            return Book::update(&self.store, |b| (b.looked_ms, b.shut) = (now_ms, true));
        };
        Book::update(&self.store, |b| b.shut = false)?;
        self.takes_here(&at)?;
        self.takes_answers(&at, now_ms)?;
        self.takes_do(&at).await?;
        self.takes_land(&at, now_ms, seams).await?;
        if due {
            Book::update(&self.store, |b| b.looked_ms = now_ms)?;
            self.takes_look(&at, now_ms).await?;
            self.takes_read(&at, now_ms, seams).await?;
        }
        self.takes_swept(&at).await?;
        self.takes_ask(now_ms)
    }

    /// A card that was asked when Theseus stopped, before the book had it: found by its number, and answered or not, it is the card.
    fn takes_found(&self) -> Result<()> {
        for t in Book::read(&self.store)?.theirs {
            let (Some(round), Step::Open) = (t.round, &t.step) else {
                continue;
            };
            let is = |ask: &Ask| matches!(ask, Ask::Theirs { round: r, .. } if *r == round);
            if let Some(q) = self.contribute_last("theirs", &branch_of(&t), is)? {
                self.takes_kept(t.key(), |t| t.step = Step::Asked(q))?;
            }
        }
        Ok(())
    }

    /// GitHub as the one who may take something in for the project; none where this install may not.
    async fn takes_at(&self, place: &Place) -> Result<Option<At>> {
        let (cfg, p, r) = (self.cfg.clone(), place.clone(), remote_of(&self.cfg));
        let road = blocking(move || {
            let Some(l) = Road::of(&cfg, &p, &r)?.filter(|l| l.ours() && l.root.is_some()) else {
                return Ok(None);
            };
            git::fetch(&p, &r)?;
            // A project that names nobody has nobody who takes for it.
            let signs = signers::signs(&p, &git::main_of(&p, &r)?)?;
            Ok((signs == Some(true)).then_some(l))
        });
        let Some(road) = road.await? else {
            return Ok(None);
        };
        // Its key may write to the root, or there is no way (`Road`).
        let to = match self.contribute_hub(&road, place).await {
            Ok(Some(to)) => to,
            Ok(None) => return Ok(None),
            Err(no) => {
                tracing::info!(why = %no.why, "self-takes: GitHub is not to be asked just now");
                return Ok(None);
            }
        };
        Ok(Some(At {
            hub: to.hub,
            login: to.login,
            root: road.root.clone().unwrap_or_default(),
            road,
            place: place.clone(),
            remote: remote_of(&self.cfg),
        }))
    }

    /// Change what the book has of the offer `key`.
    pub(super) fn takes_kept(
        &self,
        key: (Kind, u64),
        change: impl FnOnce(&mut Theirs),
    ) -> Result<()> {
        Book::update(&self.store, |b| b.change(key, change))
    }

    /// Tell him `text` about the offer `t`, and change the book, in one frame.
    pub(super) fn takes_told(
        &self,
        t: &Theirs,
        (kind, title, why, text): (Note, &str, &str, &str),
        more: Vec<NewRecord>,
        change: impl FnOnce(&mut Theirs),
    ) -> Result<()> {
        let title = format!("{title}: {} #{}", t.kind.words(), t.number);
        let body = detailed(&format!("{}\n{text}", quoted(&t.title)), &[&t.url]);
        let note = crate::owner_note::note(kind, &title, why, &body);
        self.contribute_told(&note, |mut frame| {
            frame.extend(more);
            Book::update_with(&self.store, frame, |b| b.change(t.key(), change))
        })
    }

    /// What there is, and what changed of what was known.
    async fn takes_look(&self, at: &At, now_ms: u64) -> Result<()> {
        let mut now: Vec<(Kind, Entry)> = vec![];
        for kind in [Kind::Pull, Kind::Report] {
            let all = at.hub.entries(&at.root, kind.pull()).await?;
            now.extend(
                all.into_iter()
                    .filter(|e| is_theirs(at, e))
                    .map(|e| (kind, e)),
            );
        }
        let mut answered = vec![];
        for t in Book::read(&self.store)?.theirs {
            let here = now.iter().find(|(k, e)| t.is((*k, e.number)));
            let changed = here.is_none_or(|(_, e)| digest(e) != t.seen);
            if let Step::Asked(q) = &t.step {
                // Where his answer came first it stands, and who carries it out sees that this is another by now, and tells him.
                let why = "it is not what it was when this was asked";
                if !changed || !self.contribute_supersede(q, why)? {
                    continue;
                }
                self.takes_kept(t.key(), |t| t.goes_on(Step::Open))?;
            }
            if let (Step::Rests { at: since, closed }, Some((_, e))) = (&t.step, here) {
                // A thumb or a label touches it too: what counts is a word of somebody else's.
                let since = (e.touched != t.touched).then_some(since.as_str());
                if *closed || self.takes_said_since(at, &t, since).await? {
                    answered.push(t.key());
                }
            }
            // So does what he pressed.
            if here.is_none() && !t.under_way() {
                Book::update(&self.store, |b| b.theirs.retain(|o| !o.is(t.key())))?;
            }
        }
        Book::update(&self.store, |b| {
            for (kind, e) in &now {
                match b.of((*kind, e.number)) {
                    Some(t) => t.stands_now(e, answered.contains(&(*kind, e.number)), now_ms),
                    None => b.theirs.push(Theirs::found(*kind, e, now_ms)),
                }
            }
            // GitHub counts both in one row, so this is their age.
            b.theirs.sort_by_key(|t| t.number);
        })
    }

    /// Whether somebody else wrote under `t` since then; nobody, where there is no such time.
    async fn takes_said_since(&self, at: &At, t: &Theirs, since: Option<&str>) -> Result<bool> {
        let Some(since) = since else {
            return Ok(false);
        };
        // The answer to a question about a line of a pull request stands on that line.
        let said = match t.kind.pull() {
            true => at.hub.words(&at.root, t.number).await?,
            false => at.hub.said_under(&at.root, t.number, Some(since)).await?,
        };
        let theirs = |w: &Word| !w.by.eq_ignore_ascii_case(&at.login) && w.at.as_str() >= since;
        Ok(said.iter().any(theirs))
    }

    /// Read a few: what code can say of each whose checks have come out, and what a reader makes of it. One that cannot be read holds no
    /// other back.
    async fn takes_read(self: &Arc<Self>, at: &At, now_ms: u64, seams: &Seams) -> Result<()> {
        let (day, _) = day_of(now_ms);
        let (p, r) = (at.place.clone(), at.remote.clone());
        let main = blocking(move || git::main_of(&p, &r)).await?;
        let (p, m) = (at.place.clone(), main.clone());
        let rules = blocking(move || Rules::at(&p, &m)).await?;
        let all = Book::update(&self.store, |b| {
            b.on(&day);
            b.theirs.clone()
        })?;
        let gates = self.takes_polled(at, &all, now_ms).await?;
        for t in all.iter().filter(|t| t.waits()) {
            if refused(self).is_some() {
                return Ok(());
            }
            let gate = gates.get(&t.number);
            if t.made.is_some() {
                if let Some(gate) = gate.filter(|_| t.kind.pull()) {
                    self.takes_again(t, gate)?;
                }
                continue;
            }
            if t.kind.pull() {
                let age = now_ms.saturating_sub(t.seen_ms);
                let early = match gate {
                    None => true,
                    Some((Gate::Running, _)) => age < CHECKS_MS,
                    Some((Gate::None, _)) => age < BEGIN_MS,
                    _ => false,
                };
                if early {
                    continue;
                }
            }
            let reads = Book::read(&self.store)?.reads;
            let of_one = reads.iter().filter(|by| **by == t.by).count();
            if t.read_day == day || reads.len() >= READS || of_one >= OF_ONE {
                continue;
            }
            if let Err(e) = self
                .takes_made_of(at, (&main, &rules), t, &day, seams)
                .await
            {
                tracing::warn!(error = %format!("{e:#}"), number = t.number, "self-takes: an offer was not read");
            }
        }
        Ok(())
    }

    /// How the public checks of some of `all` stand now, by their numbers. One that was green may have run again since.
    async fn takes_polled(&self, at: &At, all: &[Theirs], now_ms: u64) -> Result<Gates> {
        let mut some: Vec<&Theirs> = (all.iter())
            .filter(|t| t.kind.pull() && t.waits())
            .collect();
        some.sort_by_key(|t| t.polled_ms);
        some.truncate(POLLS);
        let mut gates = Gates::new();
        for t in some {
            match look::gate(&at.hub, &at.root, &t.head).await {
                Ok(gate) => drop(gates.insert(t.number, gate)),
                Err(e) => {
                    tracing::warn!(why = %e.message, number = t.number, "self-takes: how the public checks stand is not known");
                }
            }
            self.takes_kept(t.key(), |t| t.polled_ms = now_ms)?;
        }
        Ok(gates)
    }

    /// Read `t`, by code and by its reader.
    async fn takes_made_of(
        self: &Arc<Self>,
        at: &At,
        (main, rules): (&str, &Rules),
        t: &Theirs,
        day: &str,
        seams: &Seams,
    ) -> Result<()> {
        let entry = at.hub.entry(&at.root, t.number, t.kind.pull()).await?;
        if digest(&entry) != t.seen {
            return Ok(());
        }
        let offer = look::offer(&at.hub, &at.root, rules, entry).await?;
        // Counted before it is asked: a reader that fails costs what one that answers does.
        Book::update(&self.store, |b| {
            b.reads.push(t.by.clone());
            b.of(t.key()).map(|t| t.read_day = day.to_string())
        })?;
        let live = self.live_profile().0;
        let ask = ReadAsk {
            kind: t.kind,
            offer: &offer,
            target: self.runner.resolve_target(&live, None, None, None)?,
        };
        let made = match seams.takes.read(self, &ask).await {
            Ok(made) => made.placed(&offer),
            // A model may refuse to read it, too. He is not to miss it for that.
            Err(e) if t.unread => {
                tracing::warn!(error = %format!("{e:#}"), number = t.number, "self-takes: an offer goes before him unread");
                Made::nobody()
            }
            Err(e) => {
                self.takes_kept(t.key(), |o| o.unread = o.seen == t.seen)?;
                return Err(e);
            }
        };
        let made = self.takes_sayable(at, main, &offer, made).await?;
        self.takes_kept(t.key(), |o| {
            if o.seen == t.seen {
                (o.facts, o.made) = (Some(offer.facts.clone()), Some(made));
            }
        })
    }

    /// The public checks of `t`, which was read, stand as `gate` now: when its card says otherwise, it is asked anew. A reader need not
    /// read it again, and what he put off stays put off.
    fn takes_again(&self, t: &Theirs, (gate, planted): &(Gate, Option<bool>)) -> Result<()> {
        let one = |f: &Facts| f.gate == *gate && f.planted == *planted;
        if t.facts.as_ref().is_some_and(one) {
            return Ok(());
        }
        if let Step::Asked(q) = &t.step {
            // He answered first: his answer is carried out, or not, by who looks at the checks again.
            if !self.contribute_supersede(q, "its public checks came out since")? {
                return Ok(());
            }
        }
        Book::update(&self.store, |b| {
            b.listed.retain(|k| *k != t.key());
            let Some(o) = b.of(t.key()) else { return };
            if let Some(f) = &mut o.facts {
                (f.gate, f.planted) = (gate.clone(), *planted);
            }
            if matches!(o.step, Step::Asked(_)) {
                o.goes_on(Step::Open);
            }
        })
    }

    /// `made`, without words to its writer that may not be public. Those that wait for Jev stay: none is sent before he has cleared it.
    async fn takes_sayable(
        self: &Arc<Self>,
        at: &At,
        main: &str,
        offer: &look::Offer,
        mut made: Made,
    ) -> Result<Made> {
        let there = reader::prompt(Kind::Pull, offer);
        for text in [&mut made.question, &mut made.decline] {
            let Some(whole) = signed(text) else { continue };
            let to = (&at.place, main);
            let Err(kept) = (self.contribute_may_say(to, there.clone(), &whole, "")).await? else {
                continue;
            };
            made.kept = Some(match kept {
                Kept::Waits(why) => format!("{why}. After your yes they go there only once he has"),
                kept => {
                    text.clear();
                    format!("they are not offered, because {}", kept.why())
                }
            });
        }
        Ok(made)
    }

    /// Put the next one before him. A new list is one card a day, from the morning hour on, and only when something on it is new; it
    /// goes on from card to card as he answers.
    fn takes_ask(&self, now_ms: u64) -> Result<()> {
        let book = Book::read(&self.store)?;
        let (day, hour) = day_of(now_ms);
        let ready = |t: &&Theirs| t.ready(now_ms);
        let on_list = |t: &&Theirs| book.listed.contains(&t.key());
        let standing = book
            .theirs
            .iter()
            .find(|t| matches!(t.step, Step::Asked(_)));
        let new = book.theirs.iter().filter(ready).any(|t| !on_list(&t));
        if new && book.listed_day != day && hour >= self.cfg.initiative.morning_hour {
            if let Some((t, Step::Asked(q))) = standing.map(|t| (t, &t.step)) {
                if !self.contribute_supersede(q, "a new list takes its place")? {
                    // He answered it just now, and that comes first.
                    return Ok(());
                }
                self.takes_kept(t.key(), |t| t.goes_on(Step::Open))?;
            }
            Book::update(&self.store, |b| {
                b.listed_day = day;
                let ready = b.theirs.iter().filter(|t| t.ready(now_ms));
                b.listed = ready.map(Theirs::key).collect();
            })?;
        } else if standing.is_some() {
            return Ok(());
        }
        let book = Book::read(&self.store)?;
        let left: Vec<&Theirs> = (book.listed.iter())
            .filter_map(|k| book.theirs.iter().find(|t| t.is(*k)))
            .filter(|t| t.ready(now_ms))
            .collect();
        let Some(t) = left.first() else {
            return Ok(());
        };
        let unread = book.theirs.iter().filter(|t| t.made.is_none()).count();
        // Its number is written first: what was asked under it and not written down is found by it, and an answer to an older card,
        // which reads the same, is not.
        let round = match t.round {
            Some(round) => round,
            None => Book::update(&self.store, |b| {
                b.rounds += 1;
                let round = b.rounds;
                if let Some(t) = b.of(t.key()) {
                    (t.step, t.round) = (Step::Open, Some(round));
                }
                round
            })?,
        };
        let by = (book.login.as_str(), book.root.as_str());
        let Some(card) = takes_card(t, by, round, &left[1..], unread) else {
            return Ok(());
        };
        let q = self.contribute_ask(&card)?;
        self.takes_kept(t.key(), |t| t.step = Step::Asked(q))
    }

    /// The book is of the root and the account of now: what was offered to another root is none of this one's.
    fn takes_here(&self, at: &At) -> Result<()> {
        let book = Book::read(&self.store)?;
        if (&book.root, &book.login) == (&at.root, &at.login) {
            return Ok(());
        }
        if book.root != at.root {
            for t in &book.theirs {
                if let Step::Asked(q) = &t.step {
                    self.contribute_supersede(q, "this Theseus belongs to another project now")?;
                }
            }
        }
        Book::update(&self.store, |b| {
            if b.root != at.root {
                *b = Book {
                    rounds: b.rounds,
                    ..Book::default()
                };
            }
            (b.root, b.login) = (at.root.clone(), at.login.clone());
        })
    }

    /// What he answered to the cards: written as what is to be done, and done from there.
    fn takes_answers(&self, at: &At, now_ms: u64) -> Result<()> {
        for t in Book::read(&self.store)?.theirs {
            let Step::Asked(q) = &t.step else { continue };
            let step = match self.contribute_stands(q)? {
                Stands::Waiting => continue,
                // His no without a number is no word to anybody.
                Stands::No => Step::Later(now_ms + LATER_MS),
                Stands::Ended => Step::Open,
                Stands::Yes(ask) => self.takes_chosen(at, &t, q, *ask, now_ms)?,
            };
            self.takes_kept(t.key(), |t| {
                t.goes_on(step);
                t.speaks.clone_from(&at.login);
            })?;
        }
        Ok(())
    }

    /// What the answer to `q` about `t` asks to be done; to be asked anew, where the card was for another account, place or version.
    fn takes_chosen(&self, at: &At, t: &Theirs, q: &str, ask: Ask, now_ms: u64) -> Result<Step> {
        let Ask::Theirs {
            login,
            root,
            seen,
            offers,
            ..
        } = ask
        else {
            return Ok(Step::Open);
        };
        if (&login, &root, &seen) != (&at.login, &at.root, &t.seen) {
            return Ok(Step::Open);
        }
        let chosen = crate::ask::chosen(&self.store, q)?.and_then(|n| offers.into_iter().nth(n));
        let say = |text, close| Step::Say {
            text,
            close,
            since: String::new(),
        };
        Ok(match chosen {
            None => Step::Open,
            Some(Offer::Later) => Step::Later(now_ms + LATER_MS),
            Some(Offer::Ask { text }) => say(text, false),
            Some(Offer::Decline { text }) => say(text, true),
            Some(Offer::File { says }) => Step::File {
                says,
                asked: q.to_string(),
            },
            Some(Offer::Take) => Step::Take(Taking::default()),
        })
    }

    /// `t` as GitHub has it now; none when it is not there any more.
    async fn takes_there(&self, at: &At, t: &Theirs) -> Result<Option<Entry>> {
        match at.hub.entry(&at.root, t.number, t.kind.pull()).await {
            Ok(e) => Ok(Some(e)),
            Err(e) if e.gone() => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    /// Whether `t` stands on GitHub as his card showed it, to the account that he said yes for. Asked right before each thing that is
    /// done there. One that does not is told, and comes again as it is now.
    pub(super) async fn takes_still(&self, at: &At, t: &Theirs) -> Result<Option<Entry>> {
        let e = self.takes_there(at, t).await?.filter(|e| e.open);
        let same = e.as_ref().is_some_and(|e| digest(e) == t.seen);
        if same && t.speaks == at.login {
            return Ok(e);
        }
        let why = match (same, e.is_some()) {
            (true, _) => "the GitHub key is another account's than the one you said yes for",
            (_, true) => "it was changed after you decided; it comes again as it is now",
            (_, false) => "it was closed after you decided",
        };
        let what = match &t.step {
            Step::Close { tried: false, .. } => "Your words are there. It was not closed.",
            Step::Close { .. } => {
                "Your words are there. Whether it was closed before that is not known."
            }
            _ => "Nothing was done.",
        };
        self.takes_told(t, (Note::Fyi, "Not done", why, what), vec![], |t| {
            t.goes_on(Step::Open);
            if !same {
                (t.made, t.facts) = (None, None);
            }
        })?;
        // Seen at the next look, which is due.
        Book::update(&self.store, |b| b.looked_ms = 0)?;
        Ok(None)
    }

    /// Carry out what he pressed, a take aside. One that GitHub refuses is told, and holds no other back.
    async fn takes_do(self: &Arc<Self>, at: &At) -> Result<()> {
        let closing = "(Your words are there already: it is only still to be closed.)".to_string();
        for t in Book::read(&self.store)?.theirs {
            if refused(self).is_some() {
                return Ok(());
            }
            let (done, text) = match &t.step {
                Step::File { says, asked } => (self.takes_file(at, &t, (says, asked)).await, says),
                Step::Say { text, close, since } => {
                    (self.takes_say(at, &t, (text, *close, since)).await, text)
                }
                Step::Close { .. } => (self.takes_close(at, &t).await, &closing),
                _ => continue,
            };
            let Err(e) = done else { continue };
            // His words may be there by now, and only the close did not come about.
            let now = Book::read(&self.store)?.of(t.key()).map(|t| t.step.clone());
            let text = match now {
                Some(Step::Close { .. }) => &closing,
                _ => text,
            };
            tracing::warn!(error = %format!("{e:#}"), number = t.number, "self-takes: what he pressed was not done");
            let never = (e.downcast_ref::<Failed>())
                .filter(|f| matches!(f.status, Some(403 | 404 | 410 | 422)));
            // Anything else may be otherwise at the next look, which tries again.
            if let Some(f) = never {
                let text = format!(
                    "It comes back on the list. What you said yes to, to send by hand:\n{text}"
                );
                let note = (Note::Action, "Not done", f.message.as_str(), text.as_str());
                self.takes_told(&t, note, vec![], |t| t.goes_on(Step::Open))?;
                Book::update(&self.store, |b| b.listed.retain(|k| *k != t.key()))?;
            }
        }
        Ok(())
    }

    /// Say `text` under `t`, once; then close it, where he declined it.
    async fn takes_say(
        self: &Arc<Self>,
        at: &At,
        t: &Theirs,
        (text, close, since): (&str, bool, &str),
    ) -> Result<()> {
        // A try before this one may have said it, and the answer was lost.
        let mut there = None;
        if !since.is_empty() {
            let said = at.hub.said_under(&at.root, t.number, Some(since)).await?;
            let mine = said.into_iter().find(|w| {
                w.what == COMMENT && w.by.eq_ignore_ascii_case(&at.login) && w.text == text.trim()
            });
            there = mine.map(|w| w.at);
        }
        if there.is_none() {
            let Some(e) = self.takes_still(at, t).await? else {
                return Ok(());
            };
            // One he agreed to before Jev had judged it, or that was made ready by an older check.
            let (p, r) = (at.place.clone(), at.remote.clone());
            let main = blocking(move || git::main_of(&p, &r)).await?;
            let to = (&at.place, main.as_str());
            match (self.contribute_may_say(to, String::new(), text, "")).await? {
                Ok(()) => {}
                Err(Kept::Waits(_)) => return Ok(()),
                Err(kept) => {
                    let note = (
                        Note::Fyi,
                        "Not sent",
                        kept.why(),
                        "Nothing was said there. It comes back on the list without those words.",
                    );
                    return self.takes_told(t, note, vec![], |t| {
                        if let Some(made) = &mut t.made {
                            made.question.clear();
                            made.decline.clear();
                            made.kept =
                                Some(format!("they are not offered, because {}", kept.why()));
                        }
                        t.goes_on(Step::Open);
                    });
                }
            }
            if refused(self).is_some() {
                return Ok(());
            }
            self.takes_kept(t.key(), |t| {
                if let Step::Say { since, .. } = &mut t.step {
                    if since.is_empty() {
                        since.clone_from(&e.touched);
                    }
                }
            })?;
            there = Some(at.hub.comment(&at.root, t.number, text).await?.1);
        }
        let said = there.unwrap_or_default();
        if !close {
            return self.takes_said(t, "Asked", text, (said, false));
        }
        let mut t = t.clone();
        t.step = Step::Close {
            text: text.to_string(),
            at: said,
            tried: false,
        };
        self.takes_kept(t.key(), |o| o.step.clone_from(&t.step))?;
        self.takes_close(at, &t).await
    }

    /// Close `t`, under which his words are. One that is closed by now is what he wanted, whoever did it.
    async fn takes_close(&self, at: &At, t: &Theirs) -> Result<()> {
        let Step::Close {
            text,
            at: said,
            tried,
        } = &t.step
        else {
            return Ok(());
        };
        if self.takes_there(at, t).await?.is_some_and(|e| e.open) {
            if *tried {
                // The answer to that was lost, and it is open: it may have been closed, and opened again since. He is asked.
                let why = "GitHub did not say whether it closed it, and it is open";
                let note = (
                    Note::Fyi,
                    "It is open",
                    why,
                    "Your words are there. It comes back on the list.",
                );
                return self.takes_told(t, note, vec![], |t| t.goes_on(Step::Open));
            }
            if self.takes_still(at, t).await?.is_none() || refused(self).is_some() {
                return Ok(());
            }
            let tries = |now: bool| {
                self.takes_kept(t.key(), |t| {
                    if let Step::Close { tried, .. } = &mut t.step {
                        *tried = now;
                    }
                })
            };
            tries(true)?;
            if let Err(e) = at.hub.close(&at.root, t.number, t.kind.pull()).await {
                if !e.unknown {
                    tries(false)?;
                }
                return Err(e.into());
            }
        }
        self.takes_said(t, "Declined", text, (said.clone(), true))
    }

    fn takes_said(
        &self,
        t: &Theirs,
        title: &str,
        text: &str,
        (at, closed): (String, bool),
    ) -> Result<()> {
        let note = (Note::Fyi, title, "you said yes to these words", text);
        self.takes_told(t, note, vec![], |t| {
            // Looked at once whatever GitHub's list says of it: an answer may be there already.
            t.touched.clear();
            t.goes_on(Step::Rests { at, closed });
        })
    }

    /// The report `t` becomes an item of the backlog: the words that stood on his card, and nothing else of it.
    async fn takes_file(&self, at: &At, t: &Theirs, (says, asked): (&str, &str)) -> Result<()> {
        if self.takes_still(at, t).await?.is_none() || refused(self).is_some() {
            return Ok(());
        }
        let title = format!("A fault that was reported to the project (#{})", t.number);
        self.backlog_file_theirs(&title, says, (&t.url, asked), |item, more| {
            let why = "it is in the backlog, and is built like any other";
            let note = (Note::Fyi, "Taken", why, says);
            self.takes_told(t, note, more, |t| t.goes_on(Step::Done(item)))
        })
    }
}

/// How the public checks stand, by the pull request's number.
type Gates = std::collections::BTreeMap<u64, (Gate, Option<bool>)>;

/// The card about `t`, the `round`th, for `login` at `root`, with the `others` of today's list in a line each.
fn takes_card(
    t: &Theirs,
    (login, root): (&str, &str),
    round: u64,
    others: &[&Theirs],
    unread: usize,
) -> Option<Card> {
    let (facts, made) = (t.facts.as_ref()?, t.made.as_ref()?);
    let withheld = withheld(t, facts);
    let mut offers = vec![];
    match t.kind {
        Kind::Pull if withheld.is_empty() => offers.push(Offer::Take),
        Kind::Pull => {}
        // Its words are what would be filed, and there are none.
        Kind::Report if !made.read() => {}
        Kind::Report => offers.push(Offer::File {
            says: made.says.clone(),
        }),
    }
    offers.extend(signed(&made.question).map(|text| Offer::Ask { text }));
    offers.extend(signed(&made.decline).map(|text| Offer::Decline { text }));
    offers.push(Offer::Later);
    let question = words(
        t,
        (facts, made),
        &withheld,
        (&offers, login),
        others,
        unread,
    );
    // The one that merges opens as every card of a merge does.
    let opening = match offers.contains(&Offer::Take) {
        true => crate::rsi::what_why::THEIRS.into(),
        false => String::new(),
    };
    Some(Card {
        opening,
        ask: Ask::Theirs {
            login: login.into(),
            root: root.into(),
            what: t.kind,
            number: t.number,
            url: t.url.clone(),
            seen: t.seen.clone(),
            round,
            offers,
        },
        branch: branch_of(t),
        head: t.head.clone(),
        item: String::new(),
        title: format!("{} #{}", t.kind.words(), t.number),
        question,
        protected: String::new(),
        yes: String::new(),
        no: String::new(),
    })
}

/// What its card's question is kept under.
fn branch_of(t: &Theirs) -> String {
    format!("{}-{}", t.kind.words().replace(' ', "-"), t.number)
}

/// Words to a writer as they are sent; none where there are none.
fn signed(text: &str) -> Option<String> {
    (!text.is_empty()).then(|| format!("{text}\n\n{BY}"))
}

/// Why taking `t` is not offered; empty when it is.
fn withheld(t: &Theirs, facts: &Facts) -> Vec<String> {
    let mut why = facts.withheld();
    if t.made.as_ref().is_some_and(|m| !m.read()) {
        why.push("nobody read it".into());
    }
    why.extend(
        t.refused
            .iter()
            .filter(|(_, again)| !again)
            .map(|(why, _)| why.clone()),
    );
    why
}

/// Whether `e` is somebody else's to begin with: not by who keeps the project or this account, and not from a branch that only those
/// can make.
fn is_theirs(at: &At, e: &Entry) -> bool {
    let own = e.of_the_root() || e.by.eq_ignore_ascii_case(&at.login);
    let to_main = e
        .pull
        .as_ref()
        .is_none_or(|p| p.base == "main" && !p.draft && !p.from.eq_ignore_ascii_case(&at.root));
    e.open && !own && to_main
}

impl Theirs {
    fn found(kind: Kind, e: &Entry, now_ms: u64) -> Self {
        let first = !matches!(e.standing.as_str(), "CONTRIBUTOR");
        Self {
            kind,
            number: e.number,
            url: e.url.clone(),
            title: e.title.clone(),
            by: e.by.clone(),
            first,
            head: e.pull.as_ref().map(|p| p.head.clone()).unwrap_or_default(),
            seen: digest(e),
            seen_ms: now_ms,
            touched: e.touched.clone(),
            ..Self::default()
        }
    }

    /// It stands as `e` now. Another version is a new offer; so is one that was `answered` after something was said there.
    fn stands_now(&mut self, e: &Entry, answered: bool, now_ms: u64) {
        let another = digest(e) != self.seen;
        let settled = self.under_way() || matches!(self.step, Step::Done(_) | Step::Asked(_));
        if (another || answered) && !settled {
            *self = Self {
                read_day: std::mem::take(&mut self.read_day),
                polled_ms: self.polled_ms,
                ..Self::found(self.kind, e, now_ms)
            };
        }
        self.touched.clone_from(&e.touched);
    }
}

/// The card's words. What somebody else wrote stands in marks of its own; the rest is code's, and the reader's by its name.
fn words(
    t: &Theirs,
    (facts, made): (&Facts, &Made),
    withheld: &[String],
    (offers, login): (&[Offer], &str),
    others: &[&Theirs],
    unread: usize,
) -> String {
    let what = match t.kind {
        Kind::Pull => "offers a change",
        Kind::Report => "reports a fault",
    };
    let new = if t.first {
        ", for the first time here"
    } else {
        ""
    };
    let mut lines = vec![
        format!(
            "Somebody {what} ({} left on today's list)\n",
            others.len() + 1
        ),
        format!(
            "#{} {} by {}{new}\n{}\n",
            t.number,
            quoted(&t.title),
            quoted(&t.by),
            t.url
        ),
        format!(
            "What it is, as a reader without any tool told it:\n{}\n",
            made.says
        ),
    ];
    let mut say = |l: String| lines.push(format!("- {l}"));
    let shown = match made.shown_place.is_empty() {
        true => String::new(),
        false => format!(" ({}: {})", quoted(&made.shown_place), made.shown_why),
    };
    match t.kind {
        Kind::Pull => {
            say(format!("It does what it says: {}{shown}", made.does));
            say(match facts.planted {
                Some(true) => "A test of its own fails without the fix: the public checks took the fix out and saw it".into(),
                Some(false) => "No test of its own was seen to fail without the fix: the public checks took the fix out and ran them".into(),
                None => "Whether a test of its own fails without the fix: the public checks did not say".into(),
            });
            say(match &facts.gate {
                Gate::Green => "The whole public gate is green".into(),
                Gate::Red(jobs) => format!("The public gate is red: {}", jobs.join(", ")),
                Gate::Running => "The public gate still runs".into(),
                Gate::Waits(_) | Gate::None => "The public gate has not run".into(),
            });
            say(format!(
                "Size: {} file(s), +{} -{}",
                facts.files, facts.added, facts.removed
            ));
        }
        Kind::Report => {
            say(format!("Its case shows the fault: {}{shown}", made.does));
            if facts.thumbs > 0 {
                say(format!("{} more say that they see it too", facts.thumbs));
            }
        }
    }
    if facts.said > reader::WORDS {
        say(format!(
            "Its reader was given the last {} of {} comments",
            reader::WORDS,
            facts.said
        ));
    }
    if facts.commits > 1 {
        say(format!(
            "It comes in {} commits, and main keeps each of them as it is, also what a later one took out again: {}/commits",
            facts.commits, t.url
        ));
    }
    for l in look_twice(facts, made) {
        say(l);
    }
    if t.kind.pull() {
        for why in withheld {
            say(format!("Taking it is not offered: {why}"));
        }
        if let Some((why, true)) = &t.refused {
            say(format!(
                "You said yes to taking it before, and it came to nothing: {why}"
            ));
        }
    }
    lines.push(match made.read() {
        true => format!(
            "\nThe reader would {}: {}\n",
            advice(t, facts, made, withheld),
            made.why
        ),
        false => String::new(),
    });
    lines.extend(answers(offers, login));
    lines.extend(rest(others, unread));
    lines.join("\n")
}

/// What to look at twice, and why words to its writer are missing.
fn look_twice(facts: &Facts, made: &Made) -> Vec<String> {
    let places =
        (made.twice.iter()).map(|p| format!("Look twice at {}: {}", quoted(&p.place), p.why));
    let kept = (made.kept.iter()).map(|why| format!("The words to its writer: {why}"));
    places
        .chain(facts.look_twice.iter().map(|l| format!("Look twice: {l}")))
        .chain(kept)
        .collect()
}

/// What else is there: the others of today's list, and how many wait for a reader.
fn rest(others: &[&Theirs], unread: usize) -> Vec<String> {
    let mut lines = vec![];
    if !others.is_empty() {
        lines.push("\nAlso on the list:".into());
        lines.extend(
            others
                .iter()
                .map(|o| format!("- {} #{}: {}", o.kind.words(), o.number, quoted(&o.title))),
        );
    }
    if unread > 0 {
        lines.push(format!(
            "\n{unread} more wait to be read ({READS} a day are)."
        ));
    }
    lines
}

/// Each answer, by its number, and all that it does.
fn answers<'a>(offers: &'a [Offer], login: &'a str) -> impl Iterator<Item = String> + 'a {
    let does = move |o: &Offer| {
        match o {
        Offer::Take => "it is merged with main, the project's public gate runs on that merge, and once that is green main moves to it \
             under your signature. Until then nothing of it is built or run on this machine. From then on it is Theseus's own code, \
             which this Theseus builds and tests with all of main."
            .to_string(),
        Offer::File { .. } => {
            "the words above, and nothing else of it, become an item of Theseus's backlog. Nothing is said there.".into()
        }
        Offer::Ask { text } => format!("this goes there under your name ({login}):\n{}", quote_block(text)),
        Offer::Decline { text } => {
            format!("this goes there under your name ({login}), and it is closed:\n{}", quote_block(text))
        }
        Offer::Later => "nothing; it comes back in a week, or when it changes.".into(),
    }
    };
    let numbered = offers.iter().enumerate();
    numbered.map(move |(n, o)| format!("{}. {}: {}", n + 1, o.label(), does(o)))
}

/// What the reader advises, once code has had its say: nothing that is withheld is advised, and no fix without its proof.
fn advice(t: &Theirs, facts: &Facts, made: &Made, withheld: &[String]) -> &'static str {
    let may = !t.kind.pull()
        || (withheld.is_empty() && t.refused.is_none() && facts.planted == Some(true));
    match (made.verdict.as_str(), may && made.does != "no") {
        ("take", true) => "take it",
        ("decline", _) => "decline it",
        _ => "ask first",
    }
}

fn quote_block(text: &str) -> String {
    let lines: Vec<String> = text.lines().map(|l| format!("> {l}")).collect();
    lines.join("\n")
}

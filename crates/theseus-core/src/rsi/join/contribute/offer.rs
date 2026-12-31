//! A change on GitHub, from its yes to its end (issue 172): its branch and its pull request, each looked up before it is
//! made, so that a try after a cut one makes nothing twice ([`put_up`]); and, once it is known what became of it, one
//! closing line in the pull request's own text, and the branch gone ([`Core::contribute_tidy`]).
//!
//! What a pull request is told is one of the sentences here ([`End::line`]). Why it stopped, in the join's own words, is
//! the owner's to read, on his card and in his log: it names tests, logs and paths.

use anyhow::Result;

use super::book::{Book, Change, Opened, PullState, Shut};
use super::card::Ask;
use super::github::{Failed, Pull};
use super::push::{self, May, Pushed};
use super::road::{Road, Way};
use super::sending::Sending;
use super::PHASE;
use crate::rpc::Core;
use crate::rsi::join::{blocking, remote_of, short, Seen};
use crate::rsi::tree::Place;

/// Where a change stands on GitHub once it was put up.
pub enum Up {
    /// Its branch is there, and its pull request where the root is GitHub's.
    There(Option<Pull>),
    /// The branch was not put there.
    Branch(Pushed),
    /// Somebody closed its pull request.
    Closed(Pull),
    /// Its pull request holds another commit than the one agreed to.
    Another(Pull),
    /// GitHub did not say what there is: nothing was made.
    Unknown(Failed),
    /// The branch is there, and its pull request could not be opened.
    Refused(Failed),
}

/// A branch of that name holds something else.
pub const TAKEN: Pushed = Pushed::Taken;

/// The branch of `s` and its pull request with `body`, made where they are missing. What GitHub has is asked first, so
/// that a change that ended there meanwhile gets no second branch: by the number of the one the book `known`s, else by
/// the branch. One that was closed is opened again only when that very closing is the one to be lifted (`again`): one change,
/// one pull request, and nobody's later word undone. `may` is asked right before the branch goes and again before the pull
/// request is opened: [`Pushed::Halted`] says that nothing more went.
pub async fn put_up(
    l: &Road,
    w: &Way,
    p: &Place,
    (s, body): (&Sending, &str),
    (known, again): (Option<u64>, Option<&str>),
    may: &May,
) -> Result<Up> {
    let hub = match (&w.hub, &l.root) {
        (Some(hub), Some(root)) if l.proposes() => Some((hub, root.as_str())),
        _ => None,
    };
    let from = (l.owner(), s.branch.as_str());
    let mut found = None;
    if let Some((hub, root)) = hub {
        // With a closing to be lifted another may have taken its place already: the newest of the branch is the one. What goes
        // on a pull request goes on that one alone.
        let there = match (known, again.filter(|_| s.after.is_none())) {
            (Some(n), None) => hub.pull(root, n).await.map(Some),
            (None, None) if s.after.is_some() => Ok(None),
            _ => hub.pull_from(root, from.0, from.1).await,
        };
        found = match there {
            Ok(there) => there,
            Err(e) => return Ok(Up::Unknown(e)),
        };
        match &found {
            Some(p) if !p.is_of(l, s) => return Ok(Up::Another(p.clone())),
            Some(p) if p.merged.is_some() && p.head == s.commit => return Ok(Up::There(found)),
            Some(p) if !p.open && (s.after.is_some() || again != Some(p.closed.as_str())) => {
                return Ok(Up::Closed(p.clone()))
            }
            // None is opened in its place, and no other is taken for it.
            None if s.after.is_some() => {
                return Ok(Up::Unknown(Failed {
                    message: "GitHub does not know the pull request it goes on".into(),
                    status: None,
                    unknown: false,
                }))
            }
            _ => {}
        }
    }
    // Said before the version is there, so that nobody merges it under words of a review it never had. What the text says
    // already stays: it may be somebody's by now.
    if let (Some((hub, root)), Some(there), Some(line)) = (hub, &found, s.unread_line()) {
        if there.head != s.commit && !there.text.contains(&line) {
            if !may() {
                return Ok(Up::Branch(Pushed::Halted));
            }
            let text = format!("{}\n\n---\n\n{line}", there.text);
            if let Err(e) = hub.set_pull(root, there.number, &text, None).await {
                return Ok(Up::Unknown(e));
            }
        }
    }
    let (pc, sc, to, ask) = (p.clone(), s.clone(), w.to.clone(), may.clone());
    let put = blocking(move || {
        let put = push::push(&pc, &sc, &to, &*ask)?;
        if put == Pushed::Done {
            push::keep(&pc, &sc)?;
        }
        Ok(put)
    });
    match put.await? {
        Pushed::Done => {}
        why => return Ok(Up::Branch(why)),
    }
    let Some((hub, root)) = hub else {
        return Ok(Up::There(None));
    };
    let pull = match found {
        Some(p) if p.open => Ok(p),
        _ if !may() => return Ok(Up::Branch(Pushed::Halted)),
        Some(old) => match hub.set_pull(root, old.number, body, Some(true)).await {
            // It may not be opened any more: a new one takes its place, unless one did already.
            Err(e) if e.status == Some(422) => match hub.pull_from(root, from.0, from.1).await {
                Ok(Some(p)) if !p.is_of(l, s) => return Ok(Up::Another(p)),
                Ok(Some(p)) if (p.number, &p.closed) != (old.number, &old.closed) => {
                    match p.open || p.merged.is_some() {
                        true => Ok(p),
                        false => return Ok(Up::Closed(p)),
                    }
                }
                Ok(_) => hub.open_pull(root, from, &s.title, body).await,
                Err(e) => return Ok(Up::Unknown(e)),
            },
            opened => opened,
        },
        None => hub.open_pull(root, from, &s.title, body).await,
    };
    Ok(match pull {
        Err(e) => Up::Refused(e),
        Ok(p) if !p.is_of(l, s) => Up::Another(p),
        Ok(p) => Up::There(Some(p)),
    })
}

/// Why the pull request `was` of `s` may not be merged any more, or none while it stands as it was agreed to; and how it
/// stands now.
pub async fn stands(
    l: &Road,
    w: &Way,
    s: &Sending,
    was: Option<&Opened>,
) -> Result<(Option<String>, Option<Opened>), Failed> {
    let (Some(hub), Some(root), Some(was)) = (&w.hub, &l.root, was) else {
        return Ok((None, None));
    };
    let now = hub.pull(root, was.number).await?;
    let why = match (now.is_of(l, s), now.open || now.merged.is_some()) {
        (false, _) => Some(format!(
            "its pull request is not of this change any more ({})",
            was.url
        )),
        (true, false) => Some(format!(
            "its pull request was closed on GitHub ({})",
            was.url
        )),
        (true, true) => None,
    };
    Ok((why, Some(Opened::of(root, &now))))
}

impl Pull {
    /// Whether it asks for `s`, or what `s` goes on, and nothing else to come into main.
    pub(super) fn is_of(&self, l: &Road, s: &Sending) -> bool {
        let (owner, branch) = self.from.split_once(':').unwrap_or_default();
        (self.head == s.commit || Some(&self.head) == s.after.as_ref())
            && self.base == "main"
            && owner.eq_ignore_ascii_case(l.owner())
            && branch == s.branch
    }
}

impl Opened {
    /// `p` of `root`, as it stands.
    pub fn of(root: &str, p: &Pull) -> Self {
        Self {
            root: root.into(),
            number: p.number,
            url: p.url.clone(),
            state: match (&p.merged, p.open) {
                (Some(m), _) => PullState::Accepted(m.clone()),
                (None, true) => PullState::Open,
                (None, false) => PullState::Declined,
            },
            closed: p.closed.clone(),
        }
    }
}

/// Whether this very closing of a pull request was Theseus's own act, by what it wrote down as it did it (`Change::shut`). Nothing
/// else says so: the line it ends one with can be written by anybody into a text of theirs, and GitHub's own name for who closed
/// it is the maintainer's either way. One that was opened and closed again since, or that another install closed, is asked about.
pub fn closed_itself(book: &Book, p: &Pull) -> bool {
    let mut shut = book.changes.iter().flat_map(|c| &c.shut);
    !p.closed.is_empty() && shut.any(|s| s.url == p.url && s.closed == p.closed)
}

/// What became of a change that was put up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum End {
    /// Main holds it, by this merge.
    In(String),
    /// Main holds it by a hand's merge: GitHub says so itself.
    Hand,
    /// It is not merged, and why, in a sentence that may be public.
    Out(&'static str),
}

impl End {
    /// The line its pull request ends with.
    pub fn line(&self) -> String {
        match self {
            Self::In(merge) => format!(
                "Merged into main as {}. The project's gate accepted the merge first.",
                short(merge)
            ),
            Self::Hand => String::new(),
            Self::Out(why) => format!("Not merged: {why}. Main is as it was."),
        }
    }

    /// The end of a join that stopped at `phase`, for good.
    pub fn stopped(phase: &str, conflict: bool) -> Self {
        Self::Out(match phase {
            _ if conflict => {
                "something else changed the same place first, so it is built again on top of that"
            }
            "gate" => "the gate was red on the merge with main",
            "keel" => "it touches a guarded part in a way the yes did not cover",
            "sign" => "the merge could not be signed",
            "push" => "main could not be moved",
            PHASE => "the maintainer took it back",
            _ => "it was stopped",
        })
    }
}

/// Every sentence a pull request may end with, for the card.
pub fn ends() -> String {
    let phases = ["gate", "keel", "sign", "push", PHASE, "", "conflict"];
    let mut all = vec![End::In("(the commit)".into()).line()];
    all.extend(phases.map(|p| End::stopped(p, p == "conflict").line()));
    all.extend([REPLACED, ASKED_AGAIN, NOT_TAKEN, KEPT_BACK].map(|why| End::Out(why).line()));
    all.iter().map(|l| format!("- {l}\n")).collect()
}

pub const REPLACED: &str = "the change was made again, and a new pull request takes its place";
pub const NOT_TAKEN: &str = "the project does not take such a change as it is";
pub const KEPT_BACK: &str = "it is held back by the Theseus that made it";
pub const ASKED_AGAIN: &str = "what it would do changed, and the maintainer is asked again";

/// What became of `c`, as the ledger and the book say; none while it is on its way.
fn end_of(seen: &Seen, book: &Book, c: &Change) -> Option<End> {
    let joins = matches!(&c.agreed, Some(Ask::Send { joins: Some(_), .. }));
    // Its pull request is open for what comes next on it.
    if joins && c.talks() {
        return None;
    }
    if !joins {
        // The people who keep the root said how it ended, on the pull request itself.
        return match &c.pull.as_ref()?.state {
            PullState::Open => None,
            PullState::Accepted(m) => Some(End::In(m.clone())),
            PullState::Declined => Some(End::Out("")),
        };
    }
    // Its own end, and never that of a later try of the same branch.
    let (b, h) = (&c.branch, &c.head);
    if let Some(m) = seen.merges.iter().rev().find(|m| m.is(b, h)) {
        // An undo that a hand merged is an undo; of the project's gate nothing is known.
        let ours = c.undo.is_none() || c.merge.as_ref().is_some_and(|t| t.commit == m.merge);
        return Some(match ours {
            true => End::In(m.merge.clone()),
            false => End::Hand,
        });
    }
    if seen.by_hand.iter().any(|(ob, oh)| (ob, oh) == (b, h)) {
        return Some(End::Hand);
    }
    if let Some(held) = seen.held.iter().find(|x| x.is(b, h)) {
        return Some(End::stopped(&held.phase, held.conflict));
    }
    let newer = |o: &&Change| o.branch == c.branch && o.head != c.head && o.at_ms > c.at_ms;
    book.changes.iter().find(newer).map(|_| End::Out(REPLACED))
}

impl Core {
    /// Every change that was put up and has ended: its pull request told so and its branch gone, once each. What GitHub
    /// does not answer to is tried again at the next pass.
    pub(in crate::rsi::join) async fn contribute_tidy(&self, seen: &Seen, p: &Place) -> Result<()> {
        self.contribute_tidied(seen, p, false).await
    }

    /// The same of the undos, which are cleared by whoever holds the join lock for one: another's look could be of before
    /// the owner's word lifted what held it.
    pub(in crate::rsi) async fn contribute_tidy_undos(&self, p: &Place) -> Result<()> {
        match crate::rsi::join::seen_in(&self.store)? {
            Some(seen) => self.contribute_tidied(&seen, p, true).await,
            None => Ok(()),
        }
    }

    async fn contribute_tidied(&self, seen: &Seen, p: &Place, undos: bool) -> Result<()> {
        let book = Book::read(&self.store)?;
        let ended: Vec<(Change, End)> = (book.changes.iter())
            .filter(|c| !c.gone && c.agreed.is_some() && c.undo.is_some() == undos)
            .filter_map(|c| Some((c.clone(), end_of(seen, &book, c)?)))
            .collect();
        if ended.is_empty() {
            return Ok(());
        }
        let Ok(Some(l)) = Road::of(&self.cfg, p, &remote_of(&self.cfg)) else {
            return Ok(());
        };
        let w = match self.contribute_way(&l, p).await {
            Ok(w) => w,
            Err(no) => {
                tracing::info!(why = %no.why, "self-contribute: a pull request that ended waits to be told");
                return Ok(());
            }
        };
        for (c, end) in ended {
            self.contribute_ended(&l, &w, p, &c, &end).await?;
        }
        Ok(())
    }

    /// Tell the pull request of `c` how it `end`ed and take its branch away. Whether both are done.
    pub(in crate::rsi) async fn contribute_ended(
        &self,
        l: &Road,
        w: &Way,
        p: &Place,
        c: &Change,
        end: &End,
    ) -> Result<bool> {
        let Some(Ask::Send {
            sending: s, body, ..
        }) = &c.agreed
        else {
            return Ok(true);
        };
        // The settings name another place by now: nothing of this change is looked for there, and nothing is written to
        // what stands there under the same number. What was left where it went is his to clear, and he is told once.
        if !c.agreed.as_ref().is_some_and(|a| a.goes_by(l)) {
            let left = c
                .pull
                .as_ref()
                .map_or(s.branch.as_str(), |p| p.url.as_str());
            let why = "your settings name another place for Theseus's fixes now";
            return self.contribute_left(c, left, why);
        }
        let mut pull = c.pull.clone();
        let mut shut = None;
        if let (true, Some(hub), Some(root)) = (l.ours(), &w.hub, &l.root) {
            // A stop between opening one and writing that down leaves one the book does not know.
            let now = match &c.pull {
                Some(o) => hub.pull(root, o.number).await.map(Some),
                None => hub.pull_from(root, l.owner(), &s.branch).await,
            };
            let now = match now {
                Ok(now) => now,
                Err(_) => return Ok(false),
            };
            // Another's by now, or to go elsewhere than into main: it and its branch are whoever's did that.
            if let Some(now) = now.as_ref().filter(|p| !p.is_of(l, s)) {
                return self.contribute_left(
                    c,
                    &now.url,
                    "somebody changed what its pull request is of",
                );
            }
            if let Some(now) = now {
                // The text of one that this only went on is somebody's by now.
                let body = if s.after.is_some() { &now.text } else { body };
                let text = match body.ends_with(&end.line()) {
                    true => body.clone(),
                    false => format!("{body}\n\n---\n\n{}", end.line()),
                };
                let closes = matches!(end, End::Out(_)) && now.open;
                let told = match end {
                    // GitHub shows it merged a little after main moved. A branch that goes before that would close it.
                    End::In(_) | End::Hand if now.open => return Ok(false),
                    End::Hand => Ok(now),
                    End::In(_) => hub.set_pull(root, now.number, &text, None).await,
                    End::Out(_) if now.open => {
                        hub.set_pull(root, now.number, &text, Some(false)).await
                    }
                    // Somebody closed it first: their word stands there.
                    End::Out(_) => Ok(now),
                };
                match told {
                    Ok(now) => {
                        shut = (closes && !now.open).then(|| Shut {
                            url: now.url.clone(),
                            closed: now.closed.clone(),
                        });
                        pull = Some(Opened::of(root, &now));
                    }
                    Err(_) => return Ok(false),
                }
            }
        }
        let (pc, sc, to) = (p.clone(), s.clone(), w.to.clone());
        let gone = blocking(move || {
            // One that holds something else by now is somebody's, and stays.
            let gone = push::take_away(&pc, &sc, &to)?;
            let gone = matches!(gone, Pushed::Done | Pushed::Taken);
            if gone {
                push::let_go(&pc, &sc)?;
            }
            Ok(gone)
        })
        .await?;
        Book::update(&self.store, |b| {
            if let Some(o) = b.of(&c.head) {
                o.pull = pull;
                o.gone = gone;
                o.shut.extend(shut);
            }
        })?;
        Ok(gone)
    }

    /// What `c` put up is not followed any more, `why`: said once, with where it is.
    fn contribute_left(&self, c: &Change, left: &str, why: &str) -> Result<bool> {
        Book::update(&self.store, |b| b.of(&c.head).map(|o| o.gone = true))?;
        self.contribute_tell(
            crate::owner_note::Kind::Action,
            &format!("Left where it was: {}", c.title),
            why,
            &format!("What was put up before is not followed any more: {left}. Close it there if you want it gone."),
        );
        Ok(true)
    }
}

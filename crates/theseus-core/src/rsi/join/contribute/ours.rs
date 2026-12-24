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
use super::sending::Sending;
use super::{Kept, PHASE};
use crate::fact::rsi_join::SelfJoined;
use crate::rpc::Core;
use crate::rsi::join::{blocking, git, keel, Run};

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
}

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
                "It touches what is protected. Your yes is also the keel's acknowledgement of each of \
                 these, for this commit only, and only as a press in your DM:\n{}",
                self.protected.trim_end()
            ),
            true => "It touches nothing protected.".to_string(),
        };
        let first = format!(
            "{}\n{touches}\n\nMerge this fix into main: {}?\n\nYes: {at}, once the project's gate has accepted the \
             merge. No: nothing is sent, and you are not asked again. This answer is for this commit only.",
            self.installs.first(),
            s.title
        );
        let ends = match &l.root {
            Some(_) => format!(
                "\n\nLater the pull request ends with one of these lines:\n{}",
                offer::ends()
            ),
            None => "\n".into(),
        };
        let last = format!(
            "{ends}\nOn main it is one signed merge commit: \"{}\"",
            title_of_merge(s, l.root.as_ref().map(|_| "(its number)".to_string()))
        );
        let yes = match self.installs {
            Installs::Yes => format!("puts it on {to}, merges it into main, and installs it."),
            _ => format!("puts it on {to} and merges it into main."),
        };
        (first, last, yes)
    }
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

impl Put {
    /// The merge commit's message: nothing in it that was not on the card.
    pub fn message(&self) -> String {
        let pull = self.c.pull.as_ref().map(|p| p.number.to_string());
        format!(
            "{}\n\nTheseus's own change: another model reviewed it, its test fails without it, and the project's gate \
             accepted this merge.",
            title_of_merge(&self.s, pull)
        )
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
        // His no holds the head; one that is here again was lifted by his own retry, and is asked anew.
        if let Step::Asked(q) = &c.send {
            if self.core.contribute_stands(q)? == Stands::No {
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
        if c.agreed.as_ref() != Some(&ask) {
            // What was put up on other terms is taken down before he is asked about these.
            if c.agreed.is_some() && !c.gone {
                let end = End::Out(offer::ASKED_AGAIN);
                let down = self.core.contribute_ended(l, &w, &self.place, &c, &end);
                if !down.await? {
                    return self.ours_waits(&mut c, "GitHub did not answer", false);
                }
                c = self.change()?;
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
        // Closed by us once, for a stop he has lifted since, or by his retry: the same pull request goes on.
        let again =
            self.reopened || matches!(&c.pull, Some(p) if p.state == PullState::Declined && c.gone);
        c.send = Step::Agreed;
        c.gone = false;
        c.agreed = Some(ask);
        self.keep(&c)?;
        match self.ours_up(l, &w, &mut c, again).await? {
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
                "Theseus joins none of its fixes until it can open a pull request. It goes on by itself once that is mended.",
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
        // What was agreed stays what it was, whatever a newer Theseus would write today.
        let agreed = match &c.agreed {
            Some(Ask::Send { sending, body, .. }) => {
                let (p, s) = (self.place.clone(), sending.clone());
                let there = blocking(move || git::known(&p, &s.commit)).await?;
                there.then(|| (sending.clone(), body.clone()))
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
                    Err(Kept::Holds(why)) => {
                        self.private(&why)?;
                        return Ok(None);
                    }
                    // What decides it is not there to be read: his to look at, and no reason to hold the others.
                    Err(Kept::Unread(why)) => {
                        self.keep(c)?;
                        self.hold(PHASE, &why, Value::Null);
                        self.core.contribute_tell(
                            crate::owner_note::Kind::Action,
                            &format!("A fix is held: {}", c.title),
                            &why,
                            &format!(
                                "Nothing was sent. To try it again: `{}`",
                                theseus_protocol::rsi::retry_command(&self.b.item)
                            ),
                        );
                        return Ok(None);
                    }
                }
            }
        };
        // The guard reads the commit that is sent: what the builder's own commits acknowledged does not go along.
        let protected = keel::card_lines(&self.protected(remote, &s.commit).await?);
        let mut ask = self.ask_of(l, w, &s, &protected).await?;
        if let (Some(was), Ask::Send { body, .. }) = (body, &mut ask) {
            *body = was;
        }
        Ok(Some(ask))
    }

    /// Its branch and its pull request, as agreed. What is to be merged; none when it waits or is held.
    async fn ours_up(
        &mut self,
        l: &Road,
        w: &Way,
        c: &mut Change,
        again: bool,
    ) -> Result<Option<Sending>> {
        let Some(Ask::Send {
            sending: s, body, ..
        }) = c.agreed.clone()
        else {
            return Ok(None);
        };
        if !self.phase("push") {
            return Ok(None);
        }
        let known = c.pull.as_ref().map(|p| p.number);
        let up = offer::put_up(l, w, &self.place, (&s, &body), (known, again)).await?;
        let root = l.root.clone().unwrap_or_default();
        let held = match up {
            Up::There(p) => {
                c.pull = p.map(|p| Opened::of(&root, &p));
                c.send = Step::Done;
                c.waits = None;
                self.keep(c)?;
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
            Up::Refused(e) => {
                let his = matches!(e.status, Some(401 | 403 | 404));
                let why = match his {
                    true => format!(
                        "a pull request needs a GitHub key that may open one on {root}, and the one your settings name \
                         `{}` may not ({})",
                        self.core.cfg.github.token_secret, e.message
                    ),
                    false => self.core.tools.scrubber.scrub(&e.message).0,
                };
                self.ours_waits(c, &why, his)?;
                return Ok(None);
            }
        };
        self.keep(c)?;
        self.hold(
            PHASE,
            &held,
            json!({"pull": c.pull.as_ref().map(|p| &p.url)}),
        );
        Ok(None)
    }

    /// Whether the pull request still stands as he agreed to it, asked again once the gate is done and before main is
    /// pushed: somebody may have closed it meanwhile.
    pub(in crate::rsi::join) async fn still_agreed(&mut self) -> bool {
        let Some(put) = &self.put else { return false };
        let stands = offer::stands(&put.l, &put.w, &put.s, put.c.pull.as_ref()).await;
        match stands {
            Ok(None) => true,
            Ok(Some(why)) => {
                self.hold(PHASE, &why, Value::Null);
                false
            }
            Err(e) => {
                let why = format!(
                    "GitHub did not say how its pull request stands: {}",
                    e.message
                );
                self.stop("push", &why, Value::Null);
                false
            }
        }
    }

    /// The merge main is about to be moved to, written before the push; and that its install is still to come.
    pub(in crate::rsi::join) fn tried(&mut self, t: &Tried) -> Result<()> {
        if let Some(put) = &mut self.put {
            put.c.merge = Some(t.clone());
            put.c.here = Step::Agreed;
            Book::update(&self.core.store, |b| b.pass(&put.c))?;
        }
        Ok(())
    }

    /// The row of a join: main holds `t`.
    pub(in crate::rsi::join) fn joined_as(&mut self, t: &Tried) -> String {
        let mut numbers = t.numbers.clone();
        if let Some(p) = self.put.as_ref().and_then(|p| p.c.pull.as_ref()) {
            numbers["pull"] = json!(p.url);
        }
        self.core.rec(None).record(&SelfJoined {
            item: self.b.item.clone(),
            branch: self.b.branch.clone(),
            head: self.b.head.clone(),
            merge: t.commit.clone(),
            gate: t.gate.clone(),
            cost_usd: self.b.cost_usd,
            why: self.b.why.clone(),
            numbers,
        });
        self.pass
            .joined
            .push((self.b.branch.clone(), t.commit.clone()));
        t.commit.clone()
    }

    /// The install of a join that was written and then cut off: made now, while `merge` is still main's head and is not
    /// what runs. A later one holds it, whatever becomes of this.
    pub(in crate::rsi::join) async fn installs_left(
        &mut self,
        merge: String,
        remote: &str,
    ) -> Result<()> {
        let (p, r, m) = (self.place.clone(), remote.to_string(), merge.clone());
        let newest = blocking(move || {
            git::fetch(&p, &r)?;
            Ok(git::main_of(&p, &r)? == m)
        })
        .await?;
        if newest && self.core.runs_commit().as_deref() != Some(merge.as_str()) {
            tracing::info!(%merge, "self-join: its install was cut off, and is made now");
            let standing = self.core.cfg.self_improve.install.standing_ok();
            self.installs(merge, standing).await?;
        }
        self.core.contribute_installed(&self.b.head)
    }

    /// What it holds that must not be public: it goes back to its builder as a review's rejection does, with the kind and
    /// the place and never the words.
    pub(in crate::rsi::join) fn private(&mut self, why: &str) -> Result<()> {
        self.verdict(super::super::Said {
            reviewer: "Theseus's check of what may be public".into(),
            model: String::new(),
            asked: String::new(),
            verdict: "reject",
            planted: "not-run",
            checked: None,
            reasons: vec![format!(
                "it is not sent, because this repository is public and {why}. Write it again in words of your own, about \
                 the fault and nothing else"
            )],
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

impl Core {
    /// Its install was handed on, or none is due.
    pub(in crate::rsi::join) fn contribute_installed(&self, head: &str) -> Result<()> {
        Book::update(&self.store, |b| {
            if let Some(c) = b.of(head) {
                c.here = Step::Done;
            }
        })
    }

    /// The undos that were begun and are not cleared yet: the merge each takes back, and whose word it was.
    pub(in crate::rsi) fn contribute_undoing(
        &self,
    ) -> Result<Vec<(String, crate::rsi::revert::Cause)>> {
        let book = Book::read(&self.store)?;
        let open = book.changes.into_iter().filter(|c| !c.gone);
        Ok(open.filter_map(|c| Some((c.head, c.undo?))).collect())
    }

    /// The joins of `rows` whose install was not handed on when Theseus stopped: the head and the merge of each.
    pub(in crate::rsi::join) fn contribute_uninstalled(
        &self,
        merges: &[(String, String)],
    ) -> Result<Vec<(String, String)>> {
        let book = Book::read(&self.store)?;
        Ok((book.changes.iter())
            .filter(|c| c.here == Step::Agreed && c.undo.is_none())
            .filter_map(|c| {
                let t = c.merge.as_ref()?;
                let written = merges.iter().any(|(b, m)| *b == c.branch && *m == t.commit);
                written.then(|| (c.branch.clone(), t.commit.clone()))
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

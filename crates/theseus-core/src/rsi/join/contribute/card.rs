//! The cards of a change (issues 160 and 172): send it, and merge it where the root is this install's own; use it here, go
//! on using it once it was declined, report a fault. Each is a question of the daemon's own, planned on a session of
//! theirs, so a restart keeps it and nothing answers it by time. What a yes does is read from the question itself, never
//! worked out again.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::json;
use theseus_kernel::{Action, ActionState, RetryClass, TurnEnd, Wake};
use theseus_protocol::grants::{GrantAnswer, GrantOffer};
use theseus_protocol::{ConfirmRequest, PlainWords, Proposal, SessionOpenParams};
use theseus_store::{kinds, NewRecord};

use super::book::{self, Always, Said};
use super::ours::{Installs, Joins};
use super::sending::Sending;
use super::PHASE;
use crate::approval::{Answerer, Refusal, Surface};
use crate::fact::answer::CallAnswered;
use crate::fact::rsi_join::{SelfJoinStopped, TestSaid};
use crate::outbox::Closed;
use crate::owner_proof::press::Pressed;
use crate::rpc::{Act, Core};
use crate::session::SessionRecord;
use crate::turn::OPERATOR;

/// The question's name.
pub const ACK: &str = theseus_protocol::work::ask::OWN_CARD;
/// The name of the card a join asked before there was one road (issue 172). One that waits is ended at the first pass
/// after the update, and the change is asked about anew: that card named other content.
const OLD_ACK: &str = theseus_protocol::work::ask::OLD_OWN_CARD;
/// The META key prefix of the question last asked of a branch, written in the frame that plans it.
const ASKED: &str = "self.contribute.asked.";
/// The meta key of the session the questions are planned on.
const SESSION: &str = "self.publish.session";
/// Who ends a question whose change moved on.
const SUPERSEDED: &str = "superseded";
/// What an agent's process is told when it says yes.
pub const AGENT_REFUSAL: &str =
    "an agent's process is not the owner, and only the owner answers this: press it in the DM, or answer from \
     your own terminal";
/// The same, on a card that names guarded parts: no terminal is named, for a yes there counts no more than the agent's. (The
/// terminal adds "ask them to run it" to what says `agent's process`, so this does not.)
pub const AGENT_NOT_THE_PRESS: &str =
    "an agent is not the owner, and this change touches what is protected: a yes to it counts only as the owner's own press of \
     Approve on its card in their Discord DM with Theseus, not at a terminal and not in the web UI";
/// The same, for a yes that somebody wants to give in his name.
pub const NOT_IN_WORDS: &str =
    "this change touches what is protected, so a yes to it counts only as the owner's own press of Approve on its card in his \
     Discord DM with Theseus: not in words, not at a terminal, not in the web UI";
/// What an answer that is not the press in the DM is told, on a card that names guarded parts: that press is the keel's
/// acknowledgement (issue 111), and no other answer is.
pub const NOT_THE_PRESS: &str =
    "this change touches what is protected, and your yes to it stands for your signature on this commit: only your own press \
     on its card in your DM answers it yes";

/// What words in a chat are told, on a card with numbered answers: some of them are said in public under his name, or move main.
pub const BY_PRESS: &str =
    "this card has answers of its own: only the owner's own press on one of them answers it, or \
     `theseus answer` with its number in his own terminal";

/// The kind of the question whether a fix is built all the same, and its two answers, in order.
pub const BUILD: &str = "build";
pub const BUILD_IT: &str = "Build it anyway";
pub const DROP_IT: &str = "Drop it";

/// Whether `tool` is one of these questions.
pub fn is(tool: &str) -> bool {
    tool == ACK || tool == OLD_ACK
}

/// A review's answers for the tests a change removes or changes (issue 174).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Answers(pub Vec<TestSaid>);

impl Answers {
    fn none(&self) -> bool {
        self.0.is_empty()
    }
}

/// What a card asks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "ask", rename_all = "snake_case")]
pub enum Ask {
    /// Send the change: a branch where it goes, and a pull request on the root when `propose`.
    Send {
        /// Who it is by: the GitHub account whose key sends it, or the name the clone of a root of our own commits by.
        login: String,
        root: String,
        /// Where the branch goes: the fork, or the root itself.
        fork: String,
        propose: bool,
        sending: Sending,
        /// The pull request's whole text.
        #[serde(default)]
        body: String,
        /// What the review said of each test it removes or changes, which the card shows whole and nothing sent does.
        #[serde(default, skip_serializing_if = "Answers::none")]
        tests: Box<Answers>,
        /// Theseus merges it itself, on these terms: the root is this install's own.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        joins: Option<Box<Joins>>,
    },
    /// Build it into this Theseus.
    Use { head: String },
    /// It was declined: go on using it (yes), or let it go (no).
    Keep { head: String },
    /// Write `text` under the pull request `url`, for the words that were read there. With no text it is whether Theseus goes
    /// on with the merge of a change of ours after what was said there.
    Answer {
        login: String,
        root: String,
        number: u64,
        url: String,
        /// Theseus merges that change itself.
        ours: bool,
        /// What was said, in a sentence.
        said: String,
        /// The words it is for.
        of: Vec<String>,
        text: String,
    },
    /// What becomes of somebody else's pull request or report (issue 180): one of `offers`, by its number.
    Theirs {
        /// The account that would speak.
        login: String,
        root: String,
        what: crate::rsi::join::takes::book::Kind,
        number: u64,
        url: String,
        /// What was read of it: with anything else there, nothing here is done.
        seen: String,
        /// Which asking this is: an answer to one is none to the next, though it reads the same.
        round: u64,
        offers: Vec<crate::rsi::join::takes::Offer>,
    },
    /// Say on the report `url`, which tells of this fault already, that it is seen here too.
    MeToo {
        login: String,
        root: String,
        number: u64,
        url: String,
        seen: String,
    },
    /// The long parts of the setup's plan of this id.
    Setup { id: String },
    /// Whether the fix of the backlog's `item` is built all the same, though somebody closed `url`, a pull request for that fault,
    /// without merging it (build 318).
    Build { item: String, url: String },
    /// Merge a builder's finished branch, as the very commit it is (`join::handed`, build 307).
    Handed(Box<crate::rsi::join::handed::Offered>),
    /// Open an issue on the root with exactly this.
    Report {
        /// The account that would speak; none on a card of before there were two to tell apart.
        #[serde(default)]
        login: String,
        root: String,
        title: String,
        text: String,
    },
}

impl Ask {
    /// Whether what was agreed goes by `l`: the same places, the same way.
    pub fn goes_by(&self, l: &super::road::Road) -> bool {
        match self {
            Self::Send {
                root, fork, joins, ..
            } => {
                // GitHub's names are one in any case; another place's are not.
                let one = |a: &str, b: &str| match l.root.is_some() {
                    true => a.eq_ignore_ascii_case(b),
                    false => a == b,
                };
                one(root, l.root.as_deref().unwrap_or_default())
                    && one(fork, &l.home)
                    && joins.is_some() == l.ours()
            }
            _ => false,
        }
    }

    /// The commit a yes to it merges into main; none for one that merges nothing.
    pub fn merges(&self) -> Option<&str> {
        match self {
            Self::Send {
                sending,
                joins: Some(_),
                ..
            } => Some(&sending.commit),
            Self::Handed(o) => Some(&o.commit),
            _ => None,
        }
    }

    /// Whether it was agreed to go by `l` as `by`, as a commit that is still the one to send: its text and its files are
    /// what they were, whatever a newer Theseus would write today.
    pub fn still(&self, l: &super::road::Road, by: &(String, String)) -> bool {
        let same = match self {
            Self::Send { login, joins, .. } => {
                *login == by.0 && joins.as_ref().is_none_or(|j| j.address == by.1)
            }
            _ => false,
        };
        same && self.goes_by(l)
    }
}

/// A card, before it is asked.
#[derive(Debug, Clone)]
pub struct Card {
    pub ask: Ask,
    pub branch: String,
    pub head: String,
    pub item: String,
    pub title: String,
    /// What it opens with, above everything else: what the change does for him and why (`rsi::what_why`). Empty on a card
    /// that is about no change of Theseus's.
    pub opening: String,
    /// The whole words after that, as every surface shows them.
    pub question: String,
    /// The guarded parts it touches, or empty.
    pub protected: String,
    pub yes: String,
    pub no: String,
}

fn key_of(what: &str, branch: &str) -> String {
    format!("{ASKED}{what}.{branch}")
}

impl Ask {
    /// The answers of a card that has more than a yes and a no.
    fn choices(&self) -> Vec<String> {
        match self {
            Self::Theirs { offers, .. } => offers.iter().map(|o| o.label().to_string()).collect(),
            Self::Build { .. } => vec![BUILD_IT.into(), DROP_IT.into()],
            _ => vec![],
        }
    }
}

impl Card {
    /// Where the question last asked of this kind for this branch is kept.
    pub(super) fn asked_key(&self) -> String {
        let kind = match &self.ask {
            Ask::Send { .. } => "send",
            Ask::Use { .. } => "use",
            Ask::Keep { .. } => "keep",
            Ask::Answer { .. } => "answer",
            Ask::Setup { .. } => "setup",
            Ask::Build { .. } => BUILD,
            Ask::Report { .. } => "report",
            Ask::MeToo { .. } => "me_too",
            Ask::Theirs { .. } => "theirs",
            Ask::Handed(_) => "handed",
        };
        key_of(kind, &self.branch)
    }
}

/// How a question stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stands {
    Waiting,
    Yes(Box<Ask>),
    No,
    /// It ended with no answer of the person's: ask again.
    Ended,
}

/// What the question `a` asks.
pub fn ask_of(a: &Action) -> Option<Ask> {
    serde_json::from_value(a.proposal.as_ref()?.args["what"].clone()).ok()
}

/// The commit that a yes to `a` stands for his signature on: then the yes is his press with a fresh code (`owner_proof::press`),
/// and no other. None for a card that merges nothing or names nothing protected, and for one whose protected things he has
/// signed already.
pub fn signs_for(a: &Action) -> Option<String> {
    let protected = a.proposal.as_ref()?.args["protected"].as_str()?;
    let ask = ask_of(a)?;
    let signed = matches!(&ask, Ask::Handed(o) if o.signed);
    let takes = !protected.trim().is_empty() && !signed;
    ask.merges().filter(|_| takes).map(str::to_string)
}

/// The third button of a card that sends: the same, for every change from now on.
pub fn offer(a: &Action) -> Option<GrantOffer> {
    match ask_of(a)? {
        Ask::Send {
            root,
            fork,
            propose,
            joins: None,
            ..
        } => Some(GrantOffer::contribute(&root, &fork, propose)),
        Ask::Answer {
            root, ours: false, ..
        } => Some(GrantOffer::contribute_answers(&root)),
        _ => None,
    }
}

impl Core {
    /// The questions' own session, opened at the first card and kept while it is open.
    fn publish_session(&self) -> Result<SessionRecord> {
        if let Some(id) = self.store.get_meta::<String>(SESSION)? {
            if let Some(rec) = self.store.get_session::<SessionRecord>(&id)? {
                let open = (rec.execution_id.as_deref())
                    .and_then(|x| self.kernel.execution(x).ok().flatten())
                    .is_some_and(|e| !e.state.is_terminal());
                if open {
                    return Ok(rec);
                }
            }
        }
        let rec = self.open_session(SessionOpenParams {
            dir: None,
            kind: None,
            label: Some("self-publish: changes waiting on the owner's yes".into()),
            opened_from: None,
            persona: None,
        })?;
        self.store.put_meta(SESSION, &rec.session_id)?;
        Ok(rec)
    }

    /// The question that was asked last of the kind `what` for `branch`, if it `is` the one looked for and has not ended with no answer:
    /// asked in one frame with its key, it is found again after a stop before anything else had it.
    pub(in crate::rsi) fn contribute_last(
        &self,
        what: &str,
        branch: &str,
        is: impl Fn(&Ask) -> bool,
    ) -> Result<Option<String>> {
        let Some(id) = self.store.get_meta::<String>(&key_of(what, branch))? else {
            return Ok(None);
        };
        let asks = self.kernel.action(&id)?.as_ref().and_then(ask_of);
        let there = asks.is_some_and(|a| is(&a)) && self.contribute_stands(&id)? != Stands::Ended;
        Ok(there.then_some(id))
    }

    /// The question last asked of these kinds for `branch` is over, and is not found again.
    pub(super) fn contribute_let_go(&self, kinds: &[&str], branch: &str) -> Result<()> {
        for what in kinds {
            self.store.put_meta(&key_of(what, branch), &String::new())?;
        }
        Ok(())
    }

    /// The question that asks `card` already, waiting or answered yes: one that was asked when Theseus stopped, before the
    /// book had it.
    pub(in crate::rsi::join) fn contribute_asked(&self, card: &Card) -> Result<Option<String>> {
        let Some(id) = self.store.get_meta::<String>(&card.asked_key())? else {
            return Ok(None);
        };
        let Some(a) = self.kernel.action(&id)? else {
            return Ok(None);
        };
        let same = ask_of(&a).as_ref() == Some(&card.ask)
            && self.contribute_marked(&a)
            && (a.proposal.as_ref())
                .is_some_and(|p| p.args["protected"] == card.protected.as_str());
        let stands = self.contribute_stands(&id)?;
        Ok((same && matches!(stands, Stands::Waiting | Stands::Yes(_))).then_some(id))
    }

    /// A card as a join asked it before there was one road, for the test of what becomes of it.
    #[cfg(test)]
    pub(super) fn contribute_plan_old(&self, branch: &str, head: &str, protected: &str) -> String {
        let rec = self.publish_session().unwrap();
        let exec = rec.execution_id.unwrap();
        let proposal = Proposal {
            tool: OLD_ACK.into(),
            args: json!({"question": "Yes publishes this change to main.", "branch": branch, "head": head,
                         "title": "Trim the sails", "protected": protected, "installs": false}),
            resource: None,
            policy_context: json!({}),
        };
        let guard = self.kernel.admit_input(&exec).unwrap();
        let a = (self.kernel)
            .plan_confirm_with(&guard, &proposal, RetryClass::NonRepeatable, None, |_| {
                Ok(vec![])
            })
            .unwrap();
        self.kernel
            .end_turn(guard, TurnEnd::Wait { wake: Wake::Input })
            .unwrap();
        a.correlation_id
    }

    /// End every card of the kind a join asked before there was one road.
    pub(in crate::rsi::join) fn contribute_retire_old(&self) -> Result<()> {
        let all = self.kernel.pending_confirms()?;
        for a in all.iter().filter(|a| a.tool == OLD_ACK) {
            let why = "Theseus's fixes go by another road now; a new card asks";
            self.contribute_settle(a, false, Some(why), (SUPERSEDED, SUPERSEDED), (None, None))?;
        }
        Ok(())
    }

    /// Ask `card`: its question's id.
    pub(in crate::rsi) fn contribute_ask(&self, card: &Card) -> Result<String> {
        let rec = self.publish_session()?;
        let exec = rec
            .execution_id
            .clone()
            .context("the publish session has no execution")?;
        let mut args = json!({
            "what": card.ask, "question": card.question, "branch": card.branch, "head": card.head, "item": card.item,
            "title": card.title, "protected": card.protected, "yes": card.yes, "no": card.no, "opening": card.opening,
        });
        let choices = card.ask.choices();
        if !choices.is_empty() {
            args["choices"] = json!(choices);
        }
        let proposal = Proposal {
            tool: ACK.into(),
            args,
            resource: Some(format!("self-contribute:{}", card.branch)),
            policy_context: json!({}),
        };
        let guard = self.kernel.admit_input(&exec)?;
        let key = card.asked_key();
        let planned = self.kernel.plan_confirm_with(
            &guard,
            &proposal,
            RetryClass::NonRepeatable,
            None,
            |a| {
                let mut records =
                    vec![NewRecord::json(kinds::META, Some(&key), &a.correlation_id)?];
                // Where his yes stands for his signature, it takes a fresh code each time (build 307).
                if signs_for(a).is_some() {
                    records.push(crate::owner_proof::mark(&a.correlation_id, true)?);
                }
                Ok(records)
            },
        );
        let ended = self
            .kernel
            .end_turn(guard, TurnEnd::Wait { wake: Wake::Input });
        let a = planned?;
        ended?;
        let ttl = self.kernel.config().confirm_ttl_ms;
        self.session_rec(&rec.session_id)
            .record(&crate::fact::tool::CallAsked {
                request: &confirm_request(&a, &rec, ttl),
            });
        tracing::info!(branch = %card.branch, question = %a.correlation_id, "self-contribute: the owner is asked");
        Ok(a.correlation_id)
    }

    /// How the question `id` stands.
    pub(in crate::rsi) fn contribute_stands(&self, id: &str) -> Result<Stands> {
        let Some(a) = self.kernel.action(id)? else {
            return Ok(Stands::Ended);
        };
        let said = book::answer(&self.store, id)?;
        // A yes from before the code was asked, or whose code is not on record, is asked for again (build 307).
        if let (Some(Said::Yes), Some(commit)) = (said, signs_for(&a)) {
            if let Err(why) = Pressed::of(&self.store, &self.kernel, id, &commit)? {
                tracing::info!(
                    question = id,
                    why,
                    "self-contribute: a yes that does not count is asked again"
                );
                return Ok(Stands::Ended);
            }
        }
        Ok(match (said, ask_of(&a)) {
            (Some(Said::Yes), Some(ask)) => Stands::Yes(Box::new(ask)),
            (Some(Said::No), _) => Stands::No,
            (None, Some(_)) if a.state == ActionState::Planned => Stands::Waiting,
            _ => Stands::Ended,
        })
    }

    /// Whether the card `a` asks for the code it must ask for.
    pub(super) fn contribute_marked(&self, a: &Action) -> bool {
        signs_for(a).is_none()
            || crate::owner_proof::marked(&self.store, &a.correlation_id) == Some(true)
    }

    /// His press for `commit`, the change `branch` that is sent and merged; or why there is none.
    pub(in crate::rsi::join) fn contribute_pressed(
        &self,
        branch: &str,
        commit: &str,
    ) -> Result<Result<Pressed, &'static str>> {
        self.contribute_pressed_as("send", branch, commit)
    }

    /// The same, of the kind of card `what`.
    pub(in crate::rsi::join) fn contribute_pressed_as(
        &self,
        what: &str,
        branch: &str,
        commit: &str,
    ) -> Result<Result<Pressed, &'static str>> {
        match self.store.get_meta::<String>(&key_of(what, branch))? {
            Some(id) => Pressed::of(&self.store, &self.kernel, &id, commit),
            None => Ok(Err("no card of it is on record")),
        }
    }

    /// End the question `id`, still waiting, because what it asked is not what would be done any more. False when he answered it
    /// first.
    pub(in crate::rsi::join) fn contribute_supersede(&self, id: &str, why: &str) -> Result<bool> {
        match self.contribute_stands(id)? {
            Stands::Waiting => {}
            Stands::Ended => return Ok(true),
            Stands::Yes(_) | Stands::No => return Ok(false),
        }
        self.contribute_withdraw(id, why)
    }

    /// The question `id`, which was read as waiting, is ended with no answer of his. False when he answered it since: that
    /// stands, whatever was about to take its place.
    pub(in crate::rsi) fn contribute_withdraw(&self, id: &str, why: &str) -> Result<bool> {
        let Some(a) = self.kernel.action(id)? else {
            return Ok(true);
        };
        let by = (SUPERSEDED, SUPERSEDED);
        match self.contribute_settle(&a, false, Some(why), by, (None, None)) {
            Ok(()) => Ok(true),
            Err(_) if book::answer(&self.store, id)?.is_some() => Ok(false),
            Err(e) => Err(e),
        }
    }

    /// `Err` when `who` may not say yes to `a`: an agent's process never may, and a card that names guarded parts
    /// takes the owner's own press in the DM alone, as the publish card does (issue 111).
    pub(crate) fn judge_contribute(
        &self,
        a: &Action,
        who: &Answerer,
        approve: bool,
        typed: bool,
    ) -> Result<()> {
        let protected = (a.proposal.as_ref())
            .is_some_and(|p| theseus_protocol::work::ask::press_alone(&a.tool, &p.args));
        // Words are no press, also in his DM.
        let pressed = who.surface == Surface::Discord && who.via() == "discord:dm" && !typed;
        let by_words = typed && !crate::ask::choices_in(a).is_empty();
        let why = match (who.agent.is_some(), protected && !pressed) {
            _ if !approve => return Ok(()),
            (true, true) => AGENT_NOT_THE_PRESS,
            (true, false) => AGENT_REFUSAL,
            _ if by_words => BY_PRESS,
            (false, true) => NOT_THE_PRESS,
            (false, false) => return Ok(()),
        };
        let r = Refusal {
            who: who.who(),
            via: who.via(),
            why: why.to_string(),
        };
        self.refused(Act::Answer { action: a, approve }, who, &r)?;
        Err(r.into())
    }

    /// The person's answer: kept in the answer's own frame, with the standing yes when the third button gave it, or which of the
    /// numbered answers it is (`chosen`).
    /// Nothing is sent or built from here: the loop's next pass reads it (the setup's own card aside).
    pub(crate) fn answer_contribute(
        &self,
        a: &Action,
        approve: bool,
        note: Option<&str>,
        (by, via): (&str, &str),
        always: Option<&GrantAnswer>,
        chosen: Option<NewRecord>,
    ) -> Result<theseus_protocol::ActionConfirmResult> {
        let always = match (always, offer(a), ask_of(a)) {
            (None, _, _) => None,
            (
                Some(g),
                Some(o),
                Some(Ask::Send {
                    login,
                    root,
                    fork,
                    propose,
                    joins: None,
                    ..
                }),
            ) if g.pattern == o.pattern => Some(Always {
                id: format!("grt_{}", uuid::Uuid::now_v7().simple()),
                login,
                root,
                fork,
                propose,
                answers: false,
            }),
            (Some(g), Some(o), Some(Ask::Answer { login, root, .. })) if g.pattern == o.pattern => {
                Some(Always {
                    id: format!("grt_{}", uuid::Uuid::now_v7().simple()),
                    login,
                    root,
                    answers: true,
                    ..Always::default()
                })
            }
            _ => anyhow::bail!(
                "this card offers no such grant: approve it without one. Nothing changed."
            ),
        };
        self.contribute_settle(a, approve, note, (by, via), (always, chosen))?;
        // The setup's own card: carried out at once, since no pass of the loop runs before it.
        if let (true, Some(Ask::Setup { id }), Some(core)) =
            (approve, ask_of(a), self.tools.self_pr.core())
        {
            core.self_setup_go(id);
        }
        self.rsi.pipeline.kick();
        Ok(theseus_protocol::ActionConfirmResult {
            correlation_id: a.correlation_id.clone(),
            approved: approve,
            session_id: a.session_id.clone(),
            execution_id: a.execution_id.clone(),
            resumes: false,
        })
    }

    fn contribute_settle(
        &self,
        a: &Action,
        approve: bool,
        note: Option<&str>,
        (by, via): (&str, &str),
        (always, chosen): (Option<Always>, Option<NewRecord>),
    ) -> Result<()> {
        let corr = a.correlation_id.as_str();
        let answered = CallAnswered {
            action: a,
            approve,
            note,
            by,
            via,
            option: Some(match (approve, always.is_some()) {
                (true, true) => theseus_protocol::grants::APPROVE_GRANT,
                (true, false) => "approve",
                (false, _) => "decline",
            }),
        };
        let mut rows = vec![crate::fact::row(
            &answered,
            Some(a.session_id.as_str()),
            None,
        )?];
        // A question ended because the change moved on is no answer of the person's.
        if by != SUPERSEDED {
            rows.push(book::answer_row(
                corr,
                if approve { Said::Yes } else { Said::No },
            )?);
        }
        if let Some(g) = &always {
            rows.push(g.row()?);
        }
        rows.extend(chosen);
        let proposal = a.proposal.clone().unwrap_or_default();
        // His no to a merge holds the head, in this frame, until his own `self retry`.
        let joins =
            a.tool == OLD_ACK || matches!(ask_of(a), Some(Ask::Send { joins: Some(_), .. }));
        if joins && !approve && by != SUPERSEDED {
            let text = |k: &str| proposal.args[k].as_str().unwrap_or_default().to_string();
            let stop = SelfJoinStopped {
                branch: text("branch"),
                head: text("head"),
                phase: PHASE.into(),
                why: format!(
                    "the owner said no to publishing it{}",
                    note.map(|n| format!(": {n}")).unwrap_or_default()
                ),
                numbers: json!({"held": true, "question": corr}),
            };
            rows.push(crate::fact::row(&stop, None, None)?);
        }
        // A standing yes replaces the one in its slot: not between another's read and its clear (`contribute_end_always`).
        let slot = always.is_some().then(standing);
        self.kernel.frame(&[&a.execution_id], |k| {
            match approve {
                true => k.bind_confirm(corr, OPERATOR, &proposal).map(drop)?,
                // Read under the lock his answer is written under: one that came first stands (build 307).
                false if by == SUPERSEDED && book::answer(&self.store, corr)?.is_some() => {
                    anyhow::bail!("{corr} was answered meanwhile")
                }
                false => {
                    k.decline_action(corr, by, note.unwrap_or("the owner declined"))
                        .map(drop)?;
                }
            }
            k.stage(&rows)
        })?;
        drop(slot);
        self.session_rec(&a.session_id).announce(&answered);
        let closed = match (approve, by) {
            (true, _) => Closed::new("approved", Some(by)),
            (false, SUPERSEDED) => Closed {
                note: note.map(str::to_string),
                ..Closed::new("expired", None)
            },
            (false, _) => Closed {
                note: note.map(str::to_string),
                ..Closed::new("declined", Some(by))
            },
        };
        self.card_closed(corr, closed);
        Ok(())
    }

    /// End the standing yes `id`: its words, or none when it is not one of these. Read and cleared under one lock, so it
    /// never clears a yes that took its slot since.
    pub(crate) fn contribute_end_always(&self, id: &str) -> Option<String> {
        let _slot = standing();
        let all = Always::all(&self.store).ok()?;
        let a = all.into_iter().find(|a| a.id == id)?;
        let ended = Always {
            answers: a.answers,
            ..Always::default()
        };
        self.store.append(&[ended.row().ok()?]).ok()?;
        Some(a.words())
    }
}

/// Held while a standing yes is written or ended: its slot holds one, whichever was given last. Taken before any
/// execution's lock, and nothing else is taken under it but the frame's own.
pub(super) fn standing() -> std::sync::MutexGuard<'static, ()> {
    static SLOT: std::sync::Mutex<()> = std::sync::Mutex::new(());
    SLOT.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// What a yes does, in a line, and why it is his alone to say.
fn in_plain(ask: Option<Ask>, title: &str) -> (String, &'static str) {
    match ask {
        Some(Ask::Send { joins: Some(j), .. }) => (
            match j.installs {
                Installs::Yes => format!("merge and install its own fix: {}", title),
                _ => format!("merge its own fix: {}", title),
            },
            "it publishes a change of Theseus and moves main, so only you may allow it",
        ),
        Some(Ask::Send {
            root,
            propose: true,
            ..
        }) => (
            format!("propose a fix to {root}: {}", title),
            "it puts a change where anyone can read it, under your name, so only you may allow it",
        ),
        Some(Ask::Send { fork, .. }) => (
            format!("put a fix on {fork}: {}", title),
            "it puts a change where anyone can read it, under your name, so only you may allow it",
        ),
        Some(Ask::Report { root, .. }) => (
            format!("report a fault to {root}: {}", title),
            "it writes where anyone can read it, under your name, so only you may allow it",
        ),
        Some(Ask::MeToo { root, number, .. }) => (
            format!("say on report #{number} of {root} that it is seen here too"),
            "it is a mark under your name where anyone can see it, so only you may allow it",
        ),
        Some(Ask::Handed(o)) => (
            match o.installs {
                Installs::Yes => format!("merge and install a builder's branch: {}", title),
                _ => format!("merge a builder's branch: {}", title),
            },
            "it moves main, so only you may allow it",
        ),
        // Nothing that somebody else wrote stands in this line: it is read in more places than the card.
        Some(Ask::Theirs {
            root, what, number, ..
        }) => (
            format!("have you decide on {} #{number} of {root}", what.words()),
            "only you say what this project takes, and what is said there in your name",
        ),
        Some(Ask::Answer { text: t, .. }) if t.is_empty() => (
            format!("go on with the merge of its own fix: {}", title),
            "somebody of the project said something about it, so you choose",
        ),
        Some(Ask::Answer { root, .. }) => (
            format!("answer on a pull request to {root}: {}", title),
            "it writes where anyone can read it, under your name, so only you may allow it",
        ),
        Some(Ask::Keep { .. }) => (
            format!("go on using a fix that was declined: {}", title),
            "it is your own Theseus, so you choose",
        ),
        Some(Ask::Build { .. }) => (
            format!("know whether it builds a fix that was turned down before: {title}"),
            "somebody closed the earlier change without merging it, so you choose",
        ),
        Some(Ask::Setup { .. }) => (
            "set up self-improvement".to_string(),
            "it installs and builds on your machine, so only you may allow it",
        ),
        _ => (
            format!("use a fix in your own Theseus: {}", title),
            "it changes what your Theseus runs, so only you may allow it",
        ),
    }
}

/// The words of a card, whole and the same on every surface: what it opens with, then its question. One about a change that was
/// asked before cards opened so says that it has no such lines.
fn opened(ask: Option<&Ask>, args: &serde_json::Value) -> String {
    let question = args["question"].as_str().unwrap_or_default();
    let of_change = match ask {
        Some(Ask::Answer { text, .. }) => text.is_empty(),
        Some(
            Ask::Theirs { .. }
            | Ask::MeToo { .. }
            | Ask::Setup { .. }
            | Ask::Report { .. }
            | Ask::Build { .. },
        ) => false,
        _ => true,
    };
    let opening = match args["opening"].as_str() {
        None if of_change => crate::rsi::what_why::NONE,
        o => o.unwrap_or_default(),
    };
    match opening {
        "" => question.to_string(),
        o => format!("{o}\n\n{question}"),
    }
}

/// The question as the person sees it: its card, `confirm.list`.
pub fn confirm_request(a: &Action, session: &SessionRecord, ttl_ms: u64) -> ConfirmRequest {
    let args = a
        .proposal
        .as_ref()
        .map(|p| p.args.clone())
        .unwrap_or_default();
    let text = |k: &str| args[k].as_str().unwrap_or_default().to_string();
    let question = opened(ask_of(a).as_ref(), &args);
    let (what, held) = in_plain(ask_of(a), &text("title"));
    let plain = PlainWords {
        who: "Theseus".into(),
        what,
        why: String::new(),
        held: held.into(),
        risk: "network".into(),
        yes: text("yes"),
        no: text("no"),
        detail: question.clone(),
    };
    crate::rpc::offer(ConfirmRequest {
        correlation_id: a.correlation_id.clone(),
        session_id: session.session_id.clone(),
        execution_id: a.execution_id.clone(),
        turn_id: None,
        tool: ACK.into(),
        reason: question.clone(),
        input: args,
        resource: a.resource.clone(),
        by: OPERATOR.into(),
        requested_at_ms: a.planned_at_ms,
        expires_at_ms: a.planned_at_ms + ttl_ms,
        floor: false,
        budget: None,
        task: crate::task::task_ref(session),
        change: None,
        options: Vec::new(),
        may_answer: None,
        preview: Some(theseus_protocol::ConfirmPreview {
            kind: theseus_protocol::ConfirmPreview::POST.into(),
            body: question,
        }),
        grant_offer: offer(a),
        plain: Some(plain),
        needs_proof: false,
        needs_fresh_proof: false,
        proof: None,
    })
}

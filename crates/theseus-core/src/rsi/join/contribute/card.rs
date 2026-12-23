//! The cards of a change that is not joined to a main of the person's own (issue 160): send it, use it here, go on
//! using it once it was declined, report a fault. Each is a question of the daemon's own, planned on the session the
//! publish cards use, so a restart keeps it and nothing answers it by time. What a yes does is read from the
//! question itself, never worked out again.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::json;
use theseus_kernel::{Action, ActionState, RetryClass, TurnEnd, Wake};
use theseus_protocol::grants::{GrantAnswer, GrantOffer};
use theseus_protocol::{ConfirmRequest, PlainWords, Proposal};

use super::book::{self, Always, Said};
use super::sending::Sending;
use crate::approval::{Answerer, Refusal, Surface};
use crate::fact::answer::CallAnswered;
use crate::outbox::Closed;
use crate::rpc::{Act, Core};
use crate::session::SessionRecord;
use crate::turn::OPERATOR;

/// The question's name.
pub const ACK: &str = "self.contribute.ack";
/// Who ends a question whose change moved on.
const SUPERSEDED: &str = "superseded";
/// What an agent's process is told when it says yes.
pub const AGENT_REFUSAL: &str =
    "an agent's process is not the owner, and this is the owner's own to allow: press it in the DM, or answer from \
     your own terminal";
/// What an answer that is not the press in the DM is told, on a card that names guarded parts.
pub const NOT_THE_PRESS: &str =
    "this change touches what is protected, so only your own press on its card in your DM answers it yes";

/// What a card asks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "ask", rename_all = "snake_case")]
pub enum Ask {
    /// Send the change to the fork, and propose it to the root when `propose`.
    Send {
        /// The GitHub account whose key sends it.
        login: String,
        root: String,
        fork: String,
        propose: bool,
        sending: Sending,
    },
    /// Build it into this Theseus.
    Use { head: String },
    /// It was declined: go on using it (yes), or let it go (no).
    Keep { head: String },
    /// The long parts of the setup's plan of this digest.
    Setup { digest: String },
    /// Open an issue on the root with exactly this.
    Report {
        root: String,
        title: String,
        text: String,
    },
}

/// A card, before it is asked.
#[derive(Debug, Clone)]
pub struct Card {
    pub ask: Ask,
    pub branch: String,
    pub item: String,
    pub title: String,
    /// The whole words, as every surface shows them.
    pub question: String,
    /// The guarded parts it touches, or empty.
    pub protected: String,
    pub yes: String,
    pub no: String,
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

/// The third button of a card that sends: the same, for every change from now on.
pub fn offer(a: &Action) -> Option<GrantOffer> {
    match ask_of(a)? {
        Ask::Send {
            root,
            fork,
            propose,
            ..
        } => Some(GrantOffer::contribute(&root, &fork, propose)),
        _ => None,
    }
}

impl Core {
    /// Ask `card`: its question's id.
    pub(super) fn contribute_ask(&self, card: &Card) -> Result<String> {
        let rec = self.publish_session()?;
        let exec = rec
            .execution_id
            .clone()
            .context("the publish session has no execution")?;
        let proposal = Proposal {
            tool: ACK.into(),
            args: json!({
                "what": card.ask, "question": card.question, "branch": card.branch, "item": card.item,
                "title": card.title, "protected": card.protected, "yes": card.yes, "no": card.no,
            }),
            resource: Some(format!("self-contribute:{}", card.branch)),
            policy_context: json!({}),
        };
        let guard = self.kernel.admit_input(&exec)?;
        let planned = self.kernel.plan_confirm_with(
            &guard,
            &proposal,
            RetryClass::NonRepeatable,
            None,
            |_| Ok(vec![]),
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
    pub(super) fn contribute_stands(&self, id: &str) -> Result<Stands> {
        let Some(a) = self.kernel.action(id)? else {
            return Ok(Stands::Ended);
        };
        Ok(match (book::answer(&self.store, id)?, ask_of(&a)) {
            (Some(Said::Yes), Some(ask)) => Stands::Yes(Box::new(ask)),
            (Some(Said::No), _) => Stands::No,
            (None, Some(_)) if a.state == ActionState::Planned => Stands::Waiting,
            _ => Stands::Ended,
        })
    }

    /// End the question `id`, still waiting, because what it asked is not what would be done any more.
    pub(super) fn contribute_supersede(&self, id: &str, why: &str) -> Result<()> {
        if self.contribute_stands(id)? != Stands::Waiting {
            return Ok(());
        }
        match self.kernel.action(id)? {
            Some(a) => self.contribute_settle(&a, false, Some(why), (SUPERSEDED, SUPERSEDED), None),
            None => Ok(()),
        }
    }

    /// `Err` when `who` may not say yes to `a`: an agent's process never may, and a card that names guarded parts
    /// takes the owner's own press in the DM alone, as the publish card does (issue 111).
    pub(crate) fn judge_contribute(&self, a: &Action, who: &Answerer, approve: bool) -> Result<()> {
        let protected = (a.proposal.as_ref())
            .and_then(|p| p.args["protected"].as_str())
            .is_some_and(|t| !t.trim().is_empty());
        let pressed = who.surface == Surface::Discord && who.via() == "discord:dm";
        let why = match (who.agent.is_some(), protected && !pressed) {
            _ if !approve => return Ok(()),
            (true, _) => AGENT_REFUSAL,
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

    /// The person's answer: kept in the answer's own frame, with the standing yes when the third button gave it.
    /// Nothing is sent or built from here: the loop's next pass reads it (the setup's own card aside).
    pub(crate) fn answer_contribute(
        &self,
        a: &Action,
        approve: bool,
        note: Option<&str>,
        (by, via): (&str, &str),
        always: Option<&GrantAnswer>,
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
                    ..
                }),
            ) if g.pattern == o.pattern => Some(Always {
                id: format!("grt_{}", uuid::Uuid::now_v7().simple()),
                login,
                root,
                fork,
                propose,
            }),
            _ => anyhow::bail!(
                "this card offers no such grant: approve it without one. Nothing changed."
            ),
        };
        self.contribute_settle(a, approve, note, (by, via), always)?;
        // The setup's own card: carried out at once, since no pass of the loop runs before it.
        if let (true, Some(Ask::Setup { digest }), Some(core)) =
            (approve, ask_of(a), self.tools.self_pr.core())
        {
            core.self_setup_go(digest);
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
        always: Option<Always>,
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
        let proposal = a.proposal.clone().unwrap_or_default();
        self.kernel.frame(&[&a.execution_id], |k| {
            match approve {
                true => k.bind_confirm(corr, OPERATOR, &proposal).map(drop)?,
                false => {
                    k.decline_action(corr, by, note.unwrap_or("the owner declined"))
                        .map(drop)?;
                }
            }
            k.stage(&rows)
        })?;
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

    /// End the standing yes `id`: its words, or none when it is not one of these.
    pub(crate) fn contribute_end_always(&self, id: &str) -> Option<String> {
        let a = Always::read(&self.store).ok().flatten()?;
        if a.id != id {
            return None;
        }
        self.store.append(&[Always::default().row().ok()?]).ok()?;
        Some(a.words())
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
    let question = text("question");
    let (what, held) = match ask_of(a) {
        Some(Ask::Send {
            root,
            propose: true,
            ..
        }) => (
            format!("propose a fix to {root}: {}", text("title")),
            "it puts a change where anyone can read it, under your name, so only you may allow it",
        ),
        Some(Ask::Send { fork, .. }) => (
            format!("put a fix on {fork}: {}", text("title")),
            "it puts a change where anyone can read it, under your name, so only you may allow it",
        ),
        Some(Ask::Report { root, .. }) => (
            format!("report a fault to {root}: {}", text("title")),
            "it writes where anyone can read it, under your name, so only you may allow it",
        ),
        Some(Ask::Keep { .. }) => (
            format!("go on using a fix that was declined: {}", text("title")),
            "it is your own Theseus, so you choose",
        ),
        Some(Ask::Setup { .. }) => (
            "set up self-improvement".to_string(),
            "it installs and builds on your machine, so only you may allow it",
        ),
        _ => (
            format!("use a fix in your own Theseus: {}", text("title")),
            "it changes what your Theseus runs, so only you may allow it",
        ),
    };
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

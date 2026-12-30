//! The owner card's methods (theseus-slvl.6): `card.propose`, `card.list`,
//! `card.answer` and `card.done`. The job,
//! the reads and the writes are `card/`; each method is the owner's act from a
//! private place (`judge_act`), and the CLI refuses the
//! writes inside a job. A keep writes a line of his own instruction file and
//! accepts it (`prompt_file::direct`), by this one press.

use anyhow::anyhow;
use serde_json::{json, Value};
use theseus_protocol::card::card_line;
use theseus_protocol::{
    error_code, method, CardAnswerParams, CardAnswerResult, CardDoneParams, CardDoneResult,
    CardKept, CardListParams, CardObservedParams, CardProposeParams, ObservationState,
    StandingScope,
};

use super::confirms::Act;
use super::server::{parse, reply, Conn, RpcFailure};
use super::Core;
use crate::approval::{Answerer, Refusal};
use crate::card::answer::{option_of, shows_its_line, Keep};
use crate::config_change::prompt_file::{direct, own_path};

/// A write's error on the wire: a judged refusal is `REFUSED`.
fn failure(e: anyhow::Error) -> RpcFailure {
    match e.downcast::<Refusal>() {
        Ok(r) => RpcFailure {
            code: error_code::REFUSED,
            message: format!(
                "a card act from {} does not count: {}. Nothing was written.",
                r.who, r.why
            ),
            data: json!({"who": r.who, "via": r.via, "why": r.why}),
        },
        Err(e) => RpcFailure::invalid(e),
    }
}

impl Core {
    pub(super) async fn rpc_card(
        &self,
        name: &str,
        params: Value,
        conn: Conn<'_>,
    ) -> Result<Value, RpcFailure> {
        match name {
            method::CARD_PROPOSE => {
                let p: CardProposeParams = parse(params)?;
                let who = conn.answerer(p.author.clone(), p.discord.clone());
                reply(self.card_propose(&p, who).await?)
            }
            method::CARD_LIST => {
                let p: CardListParams = parse(params)?;
                let who = conn.answerer(p.author.clone(), p.discord.clone());
                reply(self.card_list(&p, who).await?)
            }
            method::CARD_ANSWER => {
                let p: CardAnswerParams = parse(params)?;
                let who = conn.answerer(p.author.clone(), p.discord.clone());
                reply(self.card_answer(&p, who).await?)
            }
            method::CARD_DONE => {
                let p: CardDoneParams = parse(params)?;
                let who = conn.answerer(p.author.clone(), p.discord.clone());
                reply(self.card_done(&p, who).await?)
            }
            method::CARD_OBSERVED => {
                let p: CardObservedParams = parse(params)?;
                let who = conn.answerer(p.author.clone(), p.discord.clone());
                reply(self.card_observed(&p, who)?)
            }
            other => Err(RpcFailure::new(
                error_code::METHOD_NOT_FOUND,
                format!("unknown method {other:?}"),
            )),
        }
    }

    fn judge_card(
        &self,
        who: &Answerer,
        method: &'static str,
        what: &str,
    ) -> Result<(), RpcFailure> {
        self.judge_act(who, Act::Owners { method, what })
            .map_err(failure)
    }

    /// `card.propose`: run the job now (or only say what it would send).
    pub async fn card_propose(
        &self,
        p: &CardProposeParams,
        who: impl Into<Answerer>,
    ) -> Result<theseus_protocol::CardProposeResult, RpcFailure> {
        self.judge_card(&who.into(), method::CARD_PROPOSE, "the card's proposals")?;
        let mut out = self
            .card_run(p.dry_run)
            .await
            .map_err(RpcFailure::invalid)?;
        // The live pass runs second: the archive's result stands if it fails.
        if let Err(e) = self.card_live_run(p.dry_run, &mut out).await {
            out.stopped.get_or_insert(format!("the live pass: {e:#}"));
        }
        Ok(out)
    }

    /// `card.list`: what waits, what was kept and declined, the spend.
    pub async fn card_list(
        &self,
        p: &CardListParams,
        who: impl Into<Answerer>,
    ) -> Result<theseus_protocol::CardListResult, RpcFailure> {
        self.judge_card(&who.into(), method::CARD_LIST, "the card's proposals")?;
        if let Some(id) = &p.id {
            return self.card_view_of(id).map_err(RpcFailure::invalid);
        }
        self.card_view().await.map_err(RpcFailure::invalid)
    }

    /// `card.observed`: what the observer kept about the owner, by state,
    /// newest first, with the counts of each (a read, as `card.list` is).
    pub fn card_observed(
        &self,
        p: &CardObservedParams,
        who: impl Into<Answerer>,
    ) -> Result<theseus_protocol::CardObservedResult, RpcFailure> {
        self.judge_card(
            &who.into(),
            method::CARD_OBSERVED,
            "the card's observations",
        )?;
        let all = theseus_store::blocking(|| crate::card::state::observations(&self.store, None))
            .map_err(RpcFailure::invalid)?;
        let count = |s: ObservationState| all.iter().filter(|o| o.state == s).count() as u32;
        let want = p.state.unwrap_or_default();
        let mut observations: Vec<_> = all.iter().filter(|o| o.state == want).cloned().collect();
        if let Some(n) = p.limit {
            observations.truncate(n as usize);
        }
        Ok(theseus_protocol::CardObservedResult {
            observations,
            open: count(ObservationState::Open),
            used: count(ObservationState::Used),
            dropped: count(ObservationState::Dropped),
            observe: self.cfg.card.observe,
        })
    }

    /// `card.done`: the card is done (or not): the nightly run stops (or resumes).
    pub async fn card_done(
        &self,
        p: &CardDoneParams,
        who: impl Into<Answerer>,
    ) -> Result<CardDoneResult, RpcFailure> {
        self.judge_card(&who.into(), method::CARD_DONE, "the card's nightly run")?;
        self.card_set_done(p.done)
            .await
            .map_err(RpcFailure::invalid)?;
        Ok(CardDoneResult { done: p.done })
    }

    /// `card.answer`: keep, edit or decline one proposal.
    pub async fn card_answer(
        &self,
        p: &CardAnswerParams,
        who: impl Into<Answerer>,
    ) -> Result<CardAnswerResult, RpcFailure> {
        let who = who.into();
        self.judge_card(&who, method::CARD_ANSWER, "an answer to a card proposal")?;
        let option = option_of(&p.option).ok_or_else(|| {
            RpcFailure::invalid(anyhow!(
                "{:?} is not one of the question's options: keep, edit, or decline (\"Not this\")",
                p.option
            ))
        })?;
        if option == "end" {
            return Err(RpcFailure::invalid(anyhow!(
                "that question was about a standing record, and those are retired (build 315): \
                 your rules are lines of your own instruction file, which you change there"
            )));
        }
        // The owner's scope is read before anything is written.
        let scope = p
            .scope
            .as_deref()
            .map(StandingScope::from_words)
            .transpose()
            .map_err(|e| RpcFailure::invalid(anyhow!(e)))?;
        if option == "decline" && scope.is_some() {
            return Err(RpcFailure::invalid(anyhow!("a decline takes no scope")));
        }
        let prop = self.card_open(&p.id).await.map_err(RpcFailure::invalid)?;
        let (by, via) = (who.who(), who.via());
        if option == "decline" {
            let (proposal, _) = self
                .card_settle(&prop, option, None, &by, &via)
                .await
                .map_err(RpcFailure::invalid)?;
            return Ok(CardAnswerResult {
                proposal,
                kept: None,
            });
        }
        let text = match (option, p.text.as_deref().map(str::trim)) {
            ("edit", Some(t)) if !t.is_empty() => {
                t.split_whitespace().collect::<Vec<_>>().join(" ")
            }
            ("edit", _) => {
                return Err(RpcFailure::invalid(anyhow!(
                    "an edit gives the words to keep: --text"
                )))
            }
            _ => prop.text.clone(),
        };
        // His press is the yes to the line, so it is his own: no agent's process gives it.
        if let Some(agent) = &who.agent {
            let r = Refusal {
                who: by,
                via,
                why: format!(
                    "a line of the owner's own instruction file is kept by his own answer, and this \
                     one came from an agent's process ({agent})"
                ),
            };
            let act = Act::Owners {
                method: method::CARD_ANSWER,
                what: "an answer to a card proposal",
            };
            self.refused(act, &who, &r).map_err(RpcFailure::invalid)?;
            return Err(failure(r.into()));
        }
        // A question from before a Keep changed a file never said that it would.
        if !shows_its_line(&prop) {
            let now = self
                .card_ask_anew(&prop)
                .await
                .map_err(RpcFailure::invalid)?;
            return Err(RpcFailure::invalid(anyhow!(
                "nothing was kept yet: this question is from before a kept answer became a line of your own \
                 instruction file. It asks now: {now} Answer once more if you want that"
            )));
        }
        let scope = scope.unwrap_or_else(|| prop.scope.clone());
        let line = direct::line_of(&card_line(&text, &scope));
        let kept = Keep {
            text,
            scope,
            line: line.clone(),
        };
        let (proposal, change) = self
            .card_settle(&prop, option, Some(kept), &by, &via)
            .await
            .map_err(RpcFailure::invalid)?;
        Ok(CardAnswerResult {
            proposal,
            kept: Some(CardKept {
                line,
                file: own_path(&self.cfg).display().to_string(),
                change,
            }),
        })
    }
}

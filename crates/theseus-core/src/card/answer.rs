//! The owner's answers to the card (theseus-slvl.6): the reads and writes
//! behind `card.list`, `card.answer` and `card.done` (`rpc/card.rs` judges
//! the act and calls these).
//!
//! - **Keep and Edit** write a line of the owner's own instruction file and
//!   accept it (`prompt_file::direct`: its own copy, row and undo), then the
//!   proposal as kept and a `card.answered` row naming the episodes it rests
//!   on (`settle`). A crash between the two leaves the line and an open
//!   proposal; answering again finds the line there and settles the proposal.
//!   The scope, his or the proposal's, is words of the line.
//! - **Not this** is the same key written again as declined: the sources are
//!   seen for good, and the statement's words are never proposed again.
//! - **Expiry** is applied when the card is read or the job runs
//!   (`card_expire`): an open proposal past its `expires_ms` becomes declined,
//!   by `expiry`, in one frame with its row. No timer.

use anyhow::{anyhow, bail, Result};
use theseus_protocol::card::{card_line, card_question};
use theseus_protocol::{
    CardListResult, CardProposal, ProposalState, StandingScope, CARD_LIST_ANSWERED,
};

use super::state::{self, State};
use crate::fact::card::CardAnswered;
use crate::judge::spend;
use crate::rpc::Core;
use theseus_protocol::{CardAsk, CardObservation, ObservationState};
use theseus_store::NewRecord;

/// An option's word, any case: `keep`, `edit`, `decline`; or `end`, the button
/// of a question about a standing record, which `card.answer` answers in words.
pub fn option_of(s: &str) -> Option<&'static str> {
    match s.trim().to_lowercase().replace(['_', '-'], " ").as_str() {
        "keep" | "k" | "yes" | "1" => Some("keep"),
        "edit" | "e" | "2" => Some("edit"),
        "decline" | "not this" | "no" | "drop" | "3" => Some("decline"),
        "end" | "end it" => Some("end"),
        _ => None,
    }
}

/// What the owner keeps: the words, where they hold, and the line of his own
/// instruction file they become.
pub(crate) struct Keep {
    pub text: String,
    pub scope: StandingScope,
    pub line: String,
}

/// Whether `p`'s question shows the line a Keep writes. One asked before build
/// 315 speaks of the card, where a Keep changed no file.
pub(crate) fn shows_its_line(p: &CardProposal) -> bool {
    p.question.contains(&card_line(&p.text, &p.scope))
}

impl Core {
    /// The card as the list shows it: what waits, what was kept and
    /// declined, and the spend. Expires what is due first.
    pub(crate) async fn card_view(&self) -> Result<CardListResult> {
        let now = theseus_protocol::now_unix_ms();
        self.card_expire(now).await?;
        let (all, st) = theseus_store::blocking(|| {
            Ok::<_, anyhow::Error>((state::proposals(&self.store)?, State::read(&self.store)?))
        })?;
        let today = spend::local_day(now);
        let newest = |s: ProposalState| {
            let mut v: Vec<CardProposal> = state::in_state(&all, s).cloned().collect();
            v.sort_by(|a, b| b.answered_ms.cmp(&a.answered_ms).then(b.id.cmp(&a.id)));
            let total = v.len() as u64;
            v.truncate(CARD_LIST_ANSWERED);
            (v, total)
        };
        let (kept, kept_total) = newest(ProposalState::Kept);
        let (declined, declined_total) = newest(ProposalState::Declined);
        Ok(CardListResult {
            open: state::in_state(&all, ProposalState::Open)
                .cloned()
                .collect(),
            kept,
            declined,
            kept_total,
            declined_total,
            spent_today_usd: st.spent_on(&today),
            spent_total_usd: st.total_usd,
            day_usd: self.cfg.card.day_usd,
            max_open: u64::from(self.cfg.card.max_open),
            last_run_ms: st.last_run_ms,
            done: st.done,
            every_days: u64::from(self.cfg.card.every_days),
        })
    }

    /// One proposal as it stands, in the list's shape and with nothing
    /// expired (theseus-5pypl): a read of the proposal the DM Edit press
    /// names, which must not sweep the card, or a proposal due this instant
    /// would be declined inside the call that fetches its words.
    pub(crate) fn card_view_of(&self, id: &str) -> Result<CardListResult> {
        let all = theseus_store::blocking(|| state::proposals(&self.store))?;
        let p = state::resolve(&all, id).map_err(|e| anyhow!(e))?.clone();
        let mut out = CardListResult::default();
        match p.state {
            ProposalState::Open => out.open.push(p),
            ProposalState::Kept => out.kept.push(p),
            ProposalState::Declined => out.declined.push(p),
        }
        Ok(out)
    }

    /// The open proposal `id` names (after expiry), or why there is none.
    pub(crate) async fn card_open(&self, id: &str) -> Result<CardProposal> {
        self.card_expire(theseus_protocol::now_unix_ms()).await?;
        let all = theseus_store::blocking(|| state::proposals(&self.store))?;
        let p = state::resolve(&all, id).map_err(|e| anyhow!(e))?;
        if p.state != ProposalState::Open {
            bail!("{} is already {}", p.id, p.state.name());
        }
        Ok(p.clone())
    }

    /// `prop`'s question in today's words, for one asked before a Keep wrote a
    /// line of the owner's own file ([`shows_its_line`]): what it asks now.
    pub(crate) async fn card_ask_anew(&self, prop: &CardProposal) -> Result<String> {
        self.card_frame(|all| {
            let mut next = state::resolve(all, &prop.id)
                .map_err(|e| anyhow!(e))?
                .clone();
            next.question = card_question(&next.text, &next.scope, next.support);
            let said = next.question.clone();
            let open = next.state == ProposalState::Open;
            let frame = open.then(|| state::record(&next)).transpose()?;
            Ok((frame.into_iter().collect(), said))
        })
        .await
    }

    /// Write `prop`'s answer: for a keep, the line of the owner's own file
    /// first, once the proposal is seen to be open still, under the one card
    /// lock that holds to the end, so no other answer comes between; then the
    /// proposal as `state` with the words kept (when they were edited) and the
    /// scope they hold in, and its row. The change the line made is the row's.
    pub(crate) async fn card_settle(
        &self,
        prop: &CardProposal,
        option: &str,
        kept: Option<Keep>,
        by: &str,
        via: &str,
    ) -> Result<(CardProposal, Option<u32>)> {
        let episodes: Vec<String> = prop.sources.iter().map(|s| s.episode.clone()).collect();
        let answered_ms = theseus_protocol::now_unix_ms();
        let (next, change) = self
            .card_frame(|all| {
                // The proposal as it stands now, not as the caller read it
                // (theseus-kxb8d): between that read and here the DM post may
                // have stamped `posted_ms`, and another answer may have
                // settled it. Writing the caller's clone back reverted either.
                let fresh = state::resolve(all, &prop.id).map_err(|e| anyhow!(e))?;
                if fresh.state != prop.state || fresh.answered_ms != prop.answered_ms {
                    bail!(
                        "{} is already {}: it was answered while this answer was being made, \
                         so nothing was written. Read the card again.",
                        fresh.id,
                        fresh.state.name()
                    );
                }
                let change = match &kept {
                    Some(k) => {
                        let asked = format!("card:{}", prop.id);
                        self.add_own_line(&k.line, &asked, by, via)
                            .map_err(|e| anyhow!(e))?
                            .0
                    }
                    None => None,
                };
                let mut next = fresh.clone();
                next.answered_ms = Some(answered_ms);
                next.answered_by = Some("owner".into());
                match kept {
                    Some(k) => {
                        if k.text != next.text {
                            next.kept_text = Some(k.text);
                        }
                        // The scope it holds in: the owner's, when he named one.
                        next.scope = k.scope;
                        next.state = ProposalState::Kept;
                    }
                    None => next.state = ProposalState::Declined,
                }
                let f = CardAnswered {
                    id: &prop.id,
                    option,
                    by,
                    via,
                    episodes: &episodes,
                    change,
                };
                let mut frame = vec![state::record(&next)?, crate::fact::row(&f, None, None)?];
                frame.extend(self.obs_moves(prop, option)?);
                Ok((frame, (next, change)))
            })
            .await?;
        self.rec(None).announce(&CardAnswered {
            id: &prop.id,
            option,
            by,
            via,
            episodes: &episodes,
            change,
        });
        Ok((next, change))
    }

    /// The records that move the observations `prop` rests on once it is
    /// answered with `option` (theseus-6f8t0): they were `used` when it was
    /// made, and stay so for one that was kept or edited; a Not this and an
    /// expiry set them aside (`dropped`), so none is asked again.
    fn obs_moves(&self, prop: &CardProposal, option: &str) -> Result<Vec<NewRecord>> {
        let mut out = Vec::new();
        if matches!(option, "keep" | "edit") {
            return Ok(out);
        }
        for id in &prop.observations {
            // Called only from inside a `card_frame` builder, which is already
            // a blocking section: nesting another would re-enter
            // `block_in_place` for nothing.
            let held = self
                .store
                .get_meta::<CardObservation>(&state::obs_key(id))?;
            if let Some(o) = held.filter(|o| {
                o.state == ObservationState::Used && o.proposal.as_deref() == Some(&prop.id)
            }) {
                let to = super::live::moved(&o, ObservationState::Dropped, Some(&prop.id));
                out.push(state::obs_record(&to)?);
            }
        }
        Ok(out)
    }

    /// The card is done (or not): the nightly run stops (or resumes).
    pub(crate) async fn card_set_done(&self, done: bool) -> Result<()> {
        let mut st = theseus_store::blocking(|| State::read(&self.store))?;
        st.done = done;
        self.people_write(&[st.record()?]).await
    }

    /// Open proposals past their expiry become "Not this" (by `expiry`), each
    /// with its row, in one frame; and so does an old question about a standing
    /// record, whose subject is retired. How many.
    pub(crate) async fn card_expire(&self, now: u64) -> Result<usize> {
        // Read and written under the one card lock (theseus-kxb8d): expiry and
        // an answer landing together used to revert each other.
        let expired: Vec<(String, Vec<String>)> = self
            .card_frame(|all| {
                let due: Vec<&CardProposal> = state::in_state(all, ProposalState::Open)
                    .filter(|p| p.expires_ms <= now || p.ask == CardAsk::Stale)
                    .collect();
                if due.is_empty() {
                    return Ok((Vec::new(), Vec::new()));
                }
                let episodes: Vec<Vec<String>> = due
                    .iter()
                    .map(|p| p.sources.iter().map(|s| s.episode.clone()).collect())
                    .collect();
                let facts: Vec<CardAnswered<'_>> = due
                    .iter()
                    .zip(&episodes)
                    .map(|(p, e)| CardAnswered {
                        id: &p.id,
                        option: "expire",
                        by: "expiry",
                        via: "clock",
                        episodes: e,
                        change: None,
                    })
                    .collect();
                let mut frame = Vec::new();
                for p in &due {
                    let mut next = (*p).clone();
                    next.state = ProposalState::Declined;
                    next.answered_ms = Some(now);
                    next.answered_by = Some("expiry".into());
                    frame.push(state::record(&next)?);
                }
                for p in &due {
                    frame.extend(self.obs_moves(p, "expire")?);
                }
                for f in &facts {
                    frame.push(crate::fact::row(f, None, None)?);
                }
                let announced = due
                    .iter()
                    .zip(episodes)
                    .map(|(p, e)| (p.id.clone(), e))
                    .collect();
                Ok((frame, announced))
            })
            .await?;
        for (id, episodes) in &expired {
            self.rec(None).announce(&CardAnswered {
                id,
                option: "expire",
                by: "expiry",
                via: "clock",
                episodes,
                change: None,
            });
        }
        Ok(expired.len())
    }
}

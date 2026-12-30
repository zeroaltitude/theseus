//! The standing records still in force when they were retired (build 315), offered to the owner once as lines of his own
//! instruction file. No request carries a record any more, so without this his rules would be gone from every
//! conversation with no word said.
//!
//! - **One card with every line**, the same as for a change Theseus proposes there (`put::proposal`): it shows the
//!   lines, his yes writes the file and accepts it, and nothing else does. The records themselves are not touched.
//! - **Asked by the daemon**, after it serves, on a session of its own (as a pack's promotion is, `rpc/packs.rs`), so it
//!   goes where every question of the daemon's goes: his direct messages, the web UI, the terminal's lists.
//! - **Once.** The mark is a META record in the question's own frame. His no is final. A yes that could not be written,
//!   because the file had changed under the card (a card's Keep writes it too), is asked again within [`EVERY`]; a
//!   question he left to expire, at the next start.
//! - **It waits** while another text lies on disk than the one he accepted, since a yes would accept that text too, and
//!   while the file has no room for the lines (`direct::no_room`). Until then `theseus health` says which ([`Core::standing_offer_health`]).
//! - No record in force: nothing is asked, written or said.

use std::sync::atomic::Ordering::SeqCst;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{anyhow, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::json;
use theseus_kernel::{ActionState, RetryClass, TurnEnd, Wake};
use theseus_protocol::SessionOpenParams;
use theseus_store::{kinds, NewRecord};

use super::put::{self, Ask, By};
use super::{direct, own_path, resolve, text_of, tools, Named};
use crate::rpc::Core;
use crate::standing;

/// The META key of what was asked.
const MARK: &str = "standing.offered";
/// How often a daemon whose offer is not settled looks again.
const EVERY: Duration = Duration::from_secs(600);

/// The question that offered the lines.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Offered {
    question: String,
    lines: usize,
    at_ms: u64,
}

/// What a look came to.
#[derive(Debug, PartialEq, Eq)]
pub enum Offer {
    /// No record in force that the file does not say already, or it was asked and that is settled.
    Nothing,
    /// Asked before, and the question waits for him.
    Open,
    /// Asked now: the question's id.
    Asked(String),
    /// Not yet: another text lies on disk than the one he accepted, or the file cannot be read or has no room for the
    /// lines ([`Core::standing_offer_health`] says which).
    Waits,
}

/// What waits to be offered.
struct Ready {
    lines: Vec<String>,
    /// The file, its text and the text with the lines; or why not now.
    change: Result<(Named, String, String), String>,
}

/// Why not now, when his accept of what is on disk is what it waits for.
const ACCEPT: &str =
    "the text on disk is not the one you accepted, so accept it first (`theseus own-file accept`)";

/// How the last question stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stands {
    Never,
    Open,
    /// His yes could not be written: the file had changed.
    Unwritten,
    Expired,
    Settled,
}

/// The card's own first lines.
fn preface(n: usize) -> String {
    let what = match n {
        1 => "The standing record still in force when they were retired is".to_string(),
        n => format!("The {n} standing records still in force when they were retired are"),
    };
    format!(
        "{what} offered here as lines of this file: no conversation carries a standing record any more, so what you \
         leave out holds no longer. `theseus standing` keeps them all to read.\n"
    )
}

impl Core {
    /// After serving, once the instruction files' own start step has ended: ask, and look again until it is settled.
    pub fn standing_offer_after_serving(self: &Arc<Self>) {
        let core = Arc::downgrade(self);
        tokio::spawn(async move {
            let mut start = true;
            loop {
                let Some(c) = core.upgrade() else { return };
                match theseus_store::blocking(|| c.offer_standing_lines(start)) {
                    Ok(Offer::Nothing) => return,
                    Ok(Offer::Waits) => {}
                    Ok(Offer::Asked(_) | Offer::Open) => start = false,
                    Err(e) => {
                        tracing::warn!(error = %format!("{e:#}"),
                            "the standing records in force were not offered as lines of the owner's own instruction file: tried again");
                    }
                }
                drop(c);
                tokio::time::sleep(EVERY).await;
            }
        });
    }

    /// The lines still to offer, in the records' order: those the file does not say already.
    fn standing_lines(&self, text: &str) -> Result<Vec<String>> {
        let all = standing::read_all(&self.store)?;
        let live = standing::live(&all, theseus_protocol::now_unix_ms());
        let mut out: Vec<String> = Vec::new();
        for r in live {
            let line = direct::line_for(r);
            if !out.contains(&line) && !text.lines().any(|l| l.trim_end() == line) {
                out.push(line);
            }
        }
        Ok(out)
    }

    fn offer_stands(&self) -> Result<Stands> {
        let Some(m) = self.store.get_meta::<Offered>(MARK)? else {
            return Ok(Stands::Never);
        };
        let open = self.kernel.pending_confirms()?;
        if open.iter().any(|a| a.correlation_id == m.question) {
            return Ok(Stands::Open);
        }
        let ended = (self.kernel.action(&m.question)?)
            .filter(|a| a.state == ActionState::Cancelled)
            .and_then(|a| a.resolution)
            .unwrap_or_default();
        Ok(if ended.contains("so nothing was written") {
            Stands::Unwritten
        } else if ended.starts_with(&format!("declined by {}", crate::rpc::EXPIRY)) {
            Stands::Expired
        } else {
            Stands::Settled
        })
    }

    /// The lines to offer and the change that adds them, or why they cannot be offered now, in words that say what
    /// would help: what the offer does and what health says of it are both read from here. None with nothing to offer.
    fn standing_ready(&self) -> Result<Option<Ready>> {
        let all = self.standing_lines("")?;
        if all.is_empty() {
            return Ok(None);
        }
        let not_yet = |lines, why| {
            Ok(Some(Ready {
                lines,
                change: Err(why),
            }))
        };
        let path = own_path(&self.cfg).display().to_string();
        let named = match resolve(self, &path) {
            Ok(named) => named,
            Err(why) => return not_yet(all, why),
        };
        let before = match text_of(&named) {
            Ok(text) => text,
            Err(why) => return not_yet(all, format!("{path}: {why}")),
        };
        // Before what the file says counts: a text he has not accepted says nothing for him.
        if let Some(why) = put::held_base(self, &self.carried_as(&named.path), &before) {
            let why = self.held_past_an_accept(&before, why);
            return not_yet(all, why.unwrap_or_else(|| ACCEPT.into()));
        }
        let lines = self.standing_lines(&before)?;
        if lines.is_empty() {
            return Ok(None);
        }
        let after = match tools::added(&before, &lines.join("\n")) {
            Ok(after) => after,
            Err(why) => return not_yet(lines, why),
        };
        if let Some(why) = direct::no_room(&after) {
            return not_yet(lines, why);
        }
        let change = Ok((named, before, after));
        Ok(Some(Ready { lines, change }))
    }

    /// Offer the lines, once. `start`: the daemon's start, when a question nobody heard is asked again.
    pub fn offer_standing_lines(&self, start: bool) -> Result<Offer> {
        match self.offer_stands()? {
            Stands::Open => return Ok(Offer::Open),
            Stands::Settled => return Ok(Offer::Nothing),
            Stands::Expired if !start => return Ok(Offer::Nothing),
            Stands::Never | Stands::Unwritten | Stands::Expired => {}
        }
        let Some(ready) = self.standing_ready()? else {
            return Ok(Offer::Nothing);
        };
        let lines = ready.lines;
        let Ok((named, before, after)) = ready.change else {
            return Ok(Offer::Waits);
        };
        let rec = self.open_session(SessionOpenParams {
            dir: None,
            kind: None,
            label: Some(
                "your standing records, offered as lines of your own instruction file".into(),
            ),
            opened_from: None,
            persona: None,
        })?;
        let exec = rec
            .execution_id
            .clone()
            .context("the offer's session has no execution")?;
        let ask = Ask {
            named: &named,
            before: &before,
            after: &after,
            reason: "",
            undoes: None,
            preface: Some(preface(lines.len())),
        };
        let by = By {
            asked_by: json!({"session_id": rec.session_id, "execution_id": exec}),
            ..By::default()
        };
        let (proposal, _, _) = put::proposal(self, &ask, by).map_err(|e| anyhow!(e))?;
        let guard = self.kernel.admit_input(&exec)?;
        let planned = self.kernel.plan_confirm_with(
            &guard,
            &proposal,
            RetryClass::NonRepeatable,
            None,
            |a| {
                let mark = Offered {
                    question: a.correlation_id.clone(),
                    lines: lines.len(),
                    at_ms: a.planned_at_ms,
                };
                Ok(vec![NewRecord::json(kinds::META, Some(MARK), &mark)?])
            },
        );
        let ended = self
            .kernel
            .end_turn(guard, TurnEnd::Wait { wake: Wake::Input });
        let a = planned?;
        ended?;
        let ttl = self.kernel.config().confirm_ttl_ms;
        self.tools
            .question_due
            .fetch_min(a.planned_at_ms + ttl, SeqCst);
        self.session_rec(&rec.session_id)
            .record(&crate::fact::tool::CallAsked {
                request: &crate::config_change::confirm_request(&a, &rec, ttl),
            });
        Ok(Offer::Asked(a.correlation_id))
    }

    /// `theseus health`'s line until the offer is settled.
    pub(crate) fn standing_offer_health(&self) -> Option<String> {
        let stands = self.offer_stands().ok()?;
        if stands == Stands::Settled {
            return None;
        }
        let ready = self.standing_ready().ok()??;
        let what = match (stands, ready.change) {
            (Stands::Open, _) => {
                "wait for your yes on a card (`theseus status` names it)".to_string()
            }
            (_, Err(why)) => {
                format!("cannot be offered yet: {why} (`theseus standing` lists them)")
            }
            (Stands::Unwritten, _) => {
                "were not written, since the file had changed under the card: they are offered again in a few minutes"
                    .into()
            }
            (Stands::Expired, _) => {
                "were on a card that ended without your answer: they are offered again at the next start".into()
            }
            _ => "are offered to you in a few minutes".into(),
        };
        let n = crate::narrative::count(ready.lines.len() as u64, "line", "lines");
        Some(format!(
            "your own instruction file: {n} from the standing records you had in force {what}"
        ))
    }
}

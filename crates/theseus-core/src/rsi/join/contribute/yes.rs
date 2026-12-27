//! Whether the yes that a sending rests on still holds, asked again where it is about to go out. A change or an answer that
//! was agreed to may wait for long: GitHub did not answer, three pull requests were open, the loop was halted. If what agreed
//! to it was his standing yes, and he has ended that meanwhile, it goes nowhere without his own.
//!
//! Which yes it was is read from what is there, and nothing is written for it: his press is the answer to the card that asked
//! exactly this. What no such answer stands for was agreed to by a standing yes, and needs one now.

use std::sync::Arc;

use anyhow::Result;

use super::book::{Always, Change};
use super::card::{Ask, Stands};
use super::push::May;
use super::road::Road;
use super::Run;
use crate::rpc::Core;

/// Why what was agreed to under a standing yes waits.
pub(super) const ENDED: &str = "the standing yes it was going out on has ended";

/// For what only his own press sends: nothing takes that back here.
pub(in crate::rsi) fn pressed() -> May {
    Arc::new(|| true)
}

impl Core {
    /// Whether a yes to `ask`, about the change on `branch`, holds now: his own press on its card, or a standing yes that
    /// covers it. `settings` is whether his settings say yes to it by themselves.
    pub(super) fn contribute_yes_holds(
        &self,
        branch: &str,
        ask: &Ask,
        settings: bool,
    ) -> Result<bool> {
        let kind = match ask {
            Ask::Send { .. } => "send",
            Ask::Answer { .. } => "answer",
            _ => return Ok(false),
        };
        if settings {
            return Ok(true);
        }
        if let Some(q) = self.contribute_last(kind, branch, |a| a == ask)? {
            if matches!(self.contribute_stands(&q)?, Stands::Yes(_)) {
                return Ok(true);
            }
        }
        let all = Always::all(&self.store)?;
        Ok(match ask {
            Ask::Send {
                login,
                root,
                fork,
                propose,
                joins: None,
                ..
            } => (all.iter()).any(|a| !a.answers && a.covers(login, root, fork, *propose)),
            Ask::Answer {
                login,
                root,
                ours: false,
                ..
            } => all.iter().any(|a| a.answers_on(login, root)),
            _ => false,
        })
    }

    /// [`Self::contribute_yes_holds`] of what is agreed of `c`, to be asked right before each thing that goes out. One that
    /// cannot be read is no yes.
    pub(super) fn contribute_may(self: &Arc<Self>, l: &Road, c: &Change) -> May {
        let (core, branch, settings) = (self.clone(), c.branch.clone(), l.standing());
        let ask = c.agreed.clone();
        Arc::new(move || {
            ask.as_ref().is_some_and(|ask| {
                core.contribute_yes_holds(&branch, ask, settings)
                    .unwrap_or(false)
            })
        })
    }
}

impl Run<'_> {
    /// Whether the yes to what is agreed of `c` holds now.
    pub(super) fn yes_holds(&self, l: &Road, c: &Change) -> Result<bool> {
        match &c.agreed {
            Some(ask) => (self.core).contribute_yes_holds(&c.branch, ask, l.standing()),
            None => Ok(false),
        }
    }
}

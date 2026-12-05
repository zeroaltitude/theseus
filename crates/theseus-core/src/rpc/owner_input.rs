//! Whose input a task takes as a steer (theseus-slmj1).

use theseus_protocol::TurnSubmitParams;

use crate::approval::Answerer;
use crate::Core;

impl Core {
    /// Whether this `turn.submit`, made by `who`, is the owner's own typed
    /// input: the owner, from a private place (the judgement `work.answer`
    /// makes; on Discord, `who` carries the origin the binding names in
    /// `speaking`), and neither a job's (`opened_from`) nor a prompt's. A
    /// task's turn takes only this as a steer; anyone else's queues.
    pub(crate) fn owner_input(&self, p: &TurnSubmitParams, who: &Answerer) -> bool {
        p.opened_from.is_none()
            && p.prompt.is_none()
            && crate::places::owner_in_private(who, &self.runner.place_rule, &self.cfg).is_ok()
    }

    /// Whether this `turn.submit` is an MCP prompt the owner chose himself (issue 76): a
    /// prompt, from the owner in a private place as `owner_input` judges him, with no job behind
    /// it (`opened_from`, which `theseus prompt` in a job keeps) and no agent's process behind the
    /// connection, on a surface that is ever his. A prompt's words are the server's and carry no
    /// mark, so only this says its turn is his own: another prompt's (a job's, a guest's, an
    /// agent's) is another participant's turn (`exchange::others_in`).
    pub(crate) fn owner_prompt(&self, p: &TurnSubmitParams, who: &Answerer) -> bool {
        use crate::approval::Surface;
        p.prompt.is_some()
            && p.opened_from.is_none()
            && who.agent.is_none()
            && !matches!(who.surface, Surface::Mcp | Surface::Unnamed)
            && crate::places::owner_in_private(who, &self.runner.place_rule, &self.cfg).is_ok()
    }
}

#[cfg(test)]
#[path = "tests_owner_input.rs"]
mod owner_tests;

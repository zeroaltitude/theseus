//! Whose input a task takes as a steer (theseus-slmj1), and whose input is
//! another participant's from the moment it reaches the daemon (issue 93).

use serde_json::Value;
use theseus_protocol::{method, TurnSubmitParams};

use super::server::Conn;
use crate::approval::Answerer;
use crate::Core;

/// The fields of a `turn.submit` that say who sent it: read without its input
/// and files, which can be large.
const WHO: [&str; 6] = [
    "author",
    "speaking",
    "prompt",
    "opened_from",
    "surface",
    "via",
];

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

    /// Count a request that is another participant's input to the session it names from its line's
    /// arrival until it is answered (issue 93; `toolrun::waits::inbound`): a `turn.submit` judged as
    /// its node will be once written (`exchange::others_in`), so a prompt the owner did not choose,
    /// or a message whose mark is another's (a job's, a chat author who is not the owner, a
    /// transport's with no named author). One whose params cannot be read counts: it is refused
    /// soon after. A submission that names no session opens a new one, which holds no call.
    pub(super) fn enter_inbound(
        &self,
        name: &str,
        params: &Value,
        conn: Conn<'_>,
    ) -> Option<crate::toolrun::waits::inbound::Entered> {
        if name != method::TURN_SUBMIT {
            return None;
        }
        let session = params.get("session_id").and_then(Value::as_str)?;
        let mut who: serde_json::Map<String, Value> = WHO
            .iter()
            .filter_map(|k| Some(((*k).to_string(), params.get(*k)?.clone())))
            .collect();
        who.insert("input".into(), Value::String(String::new()));
        let others = match serde_json::from_value::<TurnSubmitParams>(Value::Object(who)) {
            Ok(p) => self.others_submit(&p, conn, session),
            Err(_) => true,
        };
        others.then(|| self.runner.tools.job_waits.steers.inbound.enter(session))
    }

    /// Whether `p`, a `turn.submit` to `session`, is another participant's input (`enter_inbound`).
    fn others_submit(&self, p: &TurnSubmitParams, conn: Conn<'_>, session: &str) -> bool {
        if p.prompt.is_some() {
            let discord = p.speaking.as_ref().map(|s| s.discord.clone());
            return !self.owner_prompt(p, &conn.answerer(p.author.clone(), discord));
        }
        self.arrival_of(p, conn, (session, String::new()), session)
            .is_none_or(|m| crate::exchange::other_mark(&m))
    }
}

#[cfg(test)]
#[path = "tests_owner_input.rs"]
mod owner_tests;

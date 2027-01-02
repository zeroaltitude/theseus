//! `partner.ask` and `partner.tell` (374): Theseus asks another server that his is paired with, or leaves a message for its owner.
//!
//! - **The same road as `theseus partner ask`** (`rpc::partners`): over the line that stands, and the words of a refusal are its.
//! - **Nobody is asked first, and no word here says when it is fitting** (the owner, 2027-01-01). Both are public tools in no place, so
//!   they are there in the owner's own places and in his tasks. Each call is a notice like any act, and a line in the Log.
//! - **What comes back is another's words**: outside text, by `external::PLACED`.
//! - **Neither is ever sent twice.** A call that a restart broke off is not known, and is not made again.
//! - A server without a name cannot be paired, and has neither tool.

use std::sync::Arc;

use serde::Deserialize;
use serde_json::{json, Value};
use theseus_tools::{Backend, Plan, Retry, Tool, ToolClass, ToolCtx};

use crate::toolrun::ToolRuntime;

pub const ASK: &str = "partner.ask";
pub const TELL: &str = "partner.tell";
pub const NAMES: [&str; 2] = [ASK, TELL];

/// The tool of the other server that each is.
pub(crate) const THEIRS_ASK: &str = "ask";
pub(crate) const THEIRS_TELL: &str = "tell_owner";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    partner: String,
    text: String,
}

fn parse(input: &Value) -> Result<Input, String> {
    serde_json::from_value(input.clone()).map_err(|e| format!("invalid input: {e}"))
}

pub fn register(cfg: &crate::Config, r: &mut theseus_tools::Registry) {
    if cfg.server.name.is_some() {
        r.register(Arc::new(Words { ask: true }));
        r.register(Arc::new(Words { ask: false }));
    }
}

/// Both tools: a partner, and the words for it.
struct Words {
    ask: bool,
}

impl Tool for Words {
    fn name(&self) -> &str {
        match self.ask {
            true => ASK,
            false => TELL,
        }
    }

    fn description(&self) -> &str {
        match self.ask {
            true => {
                "Ask the Theseus of a partner, another server that this one is paired with. He answers in words, which may take minutes. \
                 He sees what you write here and nothing else of this conversation, and remembers what was asked before. He can read the \
                 web. His answer is another server's words."
            }
            false => {
                "Leave a message for the owner of a partner, another server that this one is paired with. It is shown to that person as \
                 from this server. What comes back says only that it was left; an answer, if there is one, does not come here."
            }
        }
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "partner": {"type": "string", "description": "The partner's name. One that is not known is answered with those there are."},
                "text": {"type": "string", "description": "What to say."}
            },
            "required": ["partner", "text"],
            "additionalProperties": false
        })
    }

    fn class(&self) -> ToolClass {
        ToolClass::Write
    }

    fn backend(&self) -> Backend {
        Backend::Harness
    }

    fn retry(&self) -> Retry {
        Retry::NonRepeatable
    }

    fn plan(&self, input: &Value, _ctx: &ToolCtx) -> Result<Plan, String> {
        let i = parse(input)?;
        Ok(Plan {
            summary: match self.ask {
                true => format!("ask the partner {}", i.partner),
                false => format!("leave a message for the owner of {}", i.partner),
            },
            ..Default::default()
        })
    }
}

/// What a call that a restart broke off answers.
pub fn again() -> Result<(String, Value), String> {
    let said = "Theseus stopped while this was under way, so whether it reached the other server is not known. It was not sent again.";
    Ok((said.into(), json!({"outcome_unknown": true})))
}

/// Run one of the two. The wait is a task that a cancel reaches; what was sent stays sent.
pub async fn run(
    rt: &ToolRuntime,
    (tool, input): (&str, &Value),
    correlation_id: &str,
) -> Result<(String, Value), String> {
    let i = parse(input)?;
    let core = rt.config_change.core().ok_or("Theseus is stopping")?;
    let theirs = match tool {
        ASK => THEIRS_ASK,
        _ => THEIRS_TELL,
    };
    let mut task =
        tokio::spawn(async move { core.partner_says(&i.partner, theirs, &i.text).await });
    let _stoppable = rt.stops.track(correlation_id, task.abort_handle());
    match (&mut task).await {
        Ok(said) => said.map(|(name, text)| (text, json!({"partner": name}))),
        Err(e) if e.is_cancelled() => Err(crate::extend::STOPPED.into()),
        Err(e) => Err(format!("the call failed: {e}")),
    }
}

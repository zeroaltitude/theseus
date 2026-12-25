//! `chat.task_help` (issue 167): his answer, in his own words, to the question about what he mentioned: "Saturday", "look into
//! both", "no, just leave it". A chat act like the rest: it is in no place's catalog, and is offered only in a turn that his
//! own typed message began, in private, while such a question of the last day is open: this conversation's, and in his direct
//! messages those of anywhere, since that is where he was asked. Its description names the tasks and what he was offered.
//!
//! It is the same act as a press (`PlanAct::Answer`): one answer to one question, and only while the task stands as it stood.
//! What his words mean is the model's to read; which task they mean it must say by its id, and it asks where that is not
//! plain.

use serde::Deserialize;
use serde_json::{json, Value};
use theseus_protocol::help::HelpHow;
use theseus_protocol::plan::PlanAct;
use theseus_protocol::Plan;
use theseus_tools::{parse, Backend, Retry, Tool, ToolClass, ToolCtx};

use super::{Board, TASK_HELP};
use crate::project::acts::{self, Asked};
use crate::project::asked;
use crate::task_graph::tools::Done as Planned;
use crate::toolrun::TurnCtx;
use crate::Core;

/// As a request names it.
pub(crate) const WIRE: &str = "chat_task_help";
/// How long an open question may be answered in words.
const OPEN_MS: u64 = 24 * 3_600_000;
/// The most that are named; the newest.
const MOST: usize = 8;

/// An open question, as the turn was told of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct HelpOffer {
    /// The change that asked.
    pub change: String,
    pub task: String,
    pub title: String,
    /// What he was offered, in words.
    pub choices: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Args {
    answers: Vec<One>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct One {
    task: String,
    how: String,
    #[serde(default)]
    when: Option<String>,
}

pub struct TaskHelp;

impl Tool for TaskHelp {
    fn name(&self) -> &'static str {
        TASK_HELP
    }
    fn description(&self) -> &'static str {
        "Take the operator's answer to what he was asked about a task he mentioned."
    }
    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {"answers": {"type": "array", "minItems": 1, "items": {
                "type": "object",
                "properties": {
                    "task": {"type": "string", "description": "The task, by its id from the list."},
                    "how": {"type": "string", "enum": ["keep", "remind", "look", "do"],
                        "description": "keep: only on his list; remind; look: find out about it, reading only; do: Theseus does it."},
                    "when": {"type": "string", "description": "For remind: when, as `sat 9:00`, `tomorrow 18:00`, `2026-10-14 09:00`."}
                },
                "required": ["task", "how"],
                "additionalProperties": false
            }}},
            "required": ["answers"],
            "additionalProperties": false
        })
    }
    fn class(&self) -> ToolClass {
        ToolClass::Read
    }
    fn backend(&self) -> Backend {
        Backend::Harness
    }
    fn retry(&self) -> Retry {
        // Said again, it finds the question answered and says so.
        Retry::SafeToRepeat
    }
    fn plan(&self, input: &Value, _ctx: &ToolCtx) -> Result<Plan, String> {
        let a: Args = parse(input)?;
        if a.answers.is_empty() {
            return Err("say what he answered, and of which task".into());
        }
        for one in &a.answers {
            let how = HelpHow::named(&one.how)
                .ok_or_else(|| format!("`how` is keep, remind, look or do, not `{}`", one.how))?;
            let when = one.when.as_deref().is_some_and(|w| !w.trim().is_empty());
            if how == HelpHow::Remind && !when {
                return Err("a reminder needs `when`: ask him if he did not say".into());
            }
        }
        Ok(Plan {
            summary: format!("take his answer about {} tasks", a.answers.len()),
            ..Default::default()
        })
    }
}

/// The tool as this turn is offered it; none with no open question.
pub(crate) fn definition(open: &[HelpOffer]) -> Option<Value> {
    if open.is_empty() {
        return None;
    }
    let list: String = open
        .iter()
        .map(|o| {
            format!(
                "\n- `{}`: “{}” (offered: {})",
                crate::task::short(&o.task),
                o.title,
                o.choices.join("; ")
            )
        })
        .collect();
    Some(json!({
        "name": WIRE,
        "description": format!(
            "The operator was asked what you should do about things he mentioned, and has not answered yet. If this message \
             of his answers that, in whatever words, take the answer with this tool: it sets the reminder itself, so set none. \
             If it could mean more than one of them, ask which. If it is about something else, leave this alone and do not \
             bring it up. Open:{list}"
        ),
        "input_schema": TaskHelp.input_schema(),
    }))
}

impl Board {
    /// The questions that a turn of `session` may answer in words.
    pub(crate) fn help_offer(core: &Core, session: &str) -> Vec<HelpOffer> {
        let here = core.outbox.target(session);
        let dm = here.is_some_and(|t| t.starts_with("discord:dm:"));
        let reached = |post: &str| asked::reached(&core.kernel, post);
        let all = crate::project::kept::changes(&core.store, &reached).unwrap_or_else(|e| {
            tracing::warn!(error = %format!("{e:#}"), "what he was asked could not be read, so no answer is offered");
            vec![]
        });
        let now = core.kernel.now_ms();
        let mut open: Vec<HelpOffer> = (all.iter().rev())
            .filter(|c| !c.undone && c.at_ms + OPEN_MS > now)
            .filter(|c| dm || c.session.as_deref() == Some(session))
            .flat_map(|c| {
                c.asks.iter().filter(|a| a.open()).map(|a| HelpOffer {
                    change: c.id.clone(),
                    task: a.task.clone(),
                    title: a.title.clone(),
                    choices: a.choices.iter().map(|c| c.label.clone()).collect(),
                })
            })
            .collect();
        if open.is_empty() {
            return open;
        }
        let tasks = crate::task_graph::all(&core.store).unwrap_or_default();
        open.retain(|o| tasks.iter().any(|t| t.id == o.task && !t.state.is_closed()));
        open.truncate(MOST);
        open
    }

    /// Whether this turn was offered the answer: a short reply to it needs the tool, however quick it could be.
    pub(crate) fn help_offered(&self, session: &str, turn: &str) -> bool {
        self.offered(session, turn)
            .is_some_and(|o| !o.help.is_empty())
    }

    /// His answers, each to the question that was open when the turn began.
    pub(crate) fn task_help<'a>(
        &self,
        tc: &TurnCtx<'a>,
        input: &Value,
        call: &str,
    ) -> Result<Planned<'a>, String> {
        let (_, offered) = self.standing(tc)?;
        if tc.class == crate::places::PlaceClass::Shared || !offered.said.owner_input {
            return Err(
                "this is the operator's own to answer, in private. Nothing changed.".into(),
            );
        }
        let a: Args = parse(input)?;
        let mut acts = Vec::new();
        for one in a.answers {
            let want = one.task.trim().trim_matches('`').to_lowercase();
            let of = |o: &&super::help::HelpOffer| {
                let id = o.task.to_lowercase();
                id == want || (want.len() >= 3 && id.ends_with(&want))
            };
            let mut found = offered.help.iter().filter(of);
            let (Some(o), None) = (found.next(), found.next()) else {
                let list: Vec<String> = (offered.help.iter())
                    .map(|o| format!("`{}` “{}”", crate::task::short(&o.task), o.title))
                    .collect();
                return Err(format!(
                    "`{}` names none, or more than one, of what is open. Nothing changed. Open: {}",
                    one.task,
                    list.join(", ")
                ));
            };
            acts.push(PlanAct::Answer {
                id: o.change.clone(),
                task: o.task.clone(),
                choice: None,
                how: Some(one.how),
                when: one.when,
            });
        }
        let plan = tc.store.lock_task(acts::LOCK);
        let mut done = asked::act(tc, &acts, &Asked::default(), call, None, None)?;
        done.locks.push(plan);
        Ok(done)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_there_only_with_an_open_question_and_names_it() {
        assert!(definition(&[]).is_none());
        let d = definition(&[HelpOffer {
            change: "und_1".into(),
            task: "tsk_0123456789abcdef".into(),
            title: "Buy rope".into(),
            choices: vec!["This evening, 18:00".into(), "Just keep it".into()],
        }])
        .unwrap();
        assert_eq!(d["name"], WIRE);
        assert_eq!(theseus_tools::wire_name(TASK_HELP), WIRE);
        let said = d["description"].as_str().unwrap();
        assert!(
            said.contains("“Buy rope” (offered: This evening, 18:00; Just keep it)"),
            "{said}"
        );
    }

    /// A reminder with no time is asked for, and never guessed.
    #[test]
    fn a_reminder_says_when() {
        let ctx = ToolCtx::default();
        let plan = |v: Value| TaskHelp.plan(&v, &ctx);
        assert!(plan(json!({"answers": [{"task": "abc", "how": "remind"}]})).is_err());
        assert!(plan(json!({"answers": [{"task": "abc", "how": "fetch"}]})).is_err());
        assert!(plan(json!({"answers": []})).is_err());
        assert!(
            plan(json!({"answers": [{"task": "abc", "how": "remind", "when": "sat 9:00"}]}))
                .is_ok()
        );
    }
}

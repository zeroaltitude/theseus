//! What the owner sets going again, from his conversation and not only from his terminal (build 307): self-improvement after a
//! halt (`self.resume`), a change of Theseus's own that stopped (`self.retry`), a task that is paused (`task.resume`).
//!
//! Each is the function its terminal command calls. They let work and spending go on, so their cards take his second proof
//! (`OwnerAct::code`): the first in a place asks for the code from his authenticator app, and Approve is enough there for the
//! time a code holds (`[owner_proof] window_hours`).

use serde::Deserialize;
use serde_json::{json, Value};
use theseus_protocol::rsi::{
    SelfBacklogParams, SelfPipelineParams, SelfResumeParams, SelfRetryParams,
};
use theseus_protocol::tasks::TaskState;

use super::{choose, dollars, id_ok, when, Answer, Card, OwnerAct, Pressed};
use crate::approval::Answerer;
use crate::rpc::Core;

pub const RESUME: &str = "self.resume";
pub const RETRY: &str = "self.retry";
pub const TASK: &str = "task.resume";

pub const SELF_RESUME: OwnerAct = OwnerAct {
    tool: RESUME,
    wire: "self_resume",
    what: "let self-improvement go on after a halt",
    code: true,
    description:
        "Release self-improvement's kill switch after a halt, when the owner asks for it in his own private conversation. He \
         gets a card that says who halted it, when and why; his own press of Approve releases it, with the code from his \
         authenticator app if he gave none here today. Not for a pause: that is self.pause. Not in a task or a shared place.",
    schema: || json!({"type": "object", "properties": {}, "additionalProperties": false}),
    summary: |_| Ok("let self-improvement go on".into()),
    look: look_self,
    act: act_self,
};

pub const SELF_RETRY: OwnerAct = OwnerAct {
    tool: RETRY,
    wire: "self_retry",
    what: "have a change of Theseus's own tried again",
    code: true,
    description:
        "Have one of Theseus's own changes tried again, when the owner asks for it in his own private conversation: one that \
         failed or was set aside is built anew, and a finished one that its join held is checked again from the first check. He \
         gets a card with the change and why it stopped; his own press of Approve does it, with the code from his authenticator \
         app if he gave none here today. With no `item`, it lists what can be tried again. Not in a task or a shared place.",
    schema: || {
        json!({
            "type": "object",
            "properties": {
                "item": {"type": "string", "description": "The change's id (tsk_…). Leave it out to list those that stopped."}
            },
            "additionalProperties": false
        })
    },
    summary: |i| {
        Ok(match named(i, "item")? {
            Some(id) => format!("try {id} again"),
            None => "try a change of Theseus's own again".into(),
        })
    },
    look: look_retry,
    act: act_retry,
};

pub const TASK_RESUME: OwnerAct = OwnerAct {
    tool: TASK,
    wire: "task_resume",
    what: "let a paused task go on",
    code: true,
    description:
        "Let one of the owner's paused tasks go on, when he asks for it in his own private conversation. He gets a card with \
         the task, what it spent and its limit; his own press of Approve lets it go on, with the code from his authenticator app \
         if he gave none here today. With no `task`, it lists the paused ones. Not in a task or a shared place.",
    schema: || {
        json!({
            "type": "object",
            "properties": {
                "task": {"type": "string", "description": "The task's id. Leave it out to list the paused ones."}
            },
            "additionalProperties": false
        })
    },
    summary: |i| {
        Ok(match named(i, "task")? {
            Some(id) => format!("let the task {id} go on"),
            None => "let a paused task go on".into(),
        })
    },
    look: look_task,
    act: act_task,
};

/// The one id a call may name, in `field`.
fn named(input: &Value, field: &str) -> Result<Option<String>, String> {
    #[derive(Default, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Input {
        #[serde(default)]
        item: Option<String>,
        #[serde(default)]
        task: Option<String>,
    }
    let i: Input = match input {
        Value::Null => Input::default(),
        v => serde_json::from_value(v.clone()).map_err(|e| format!("invalid input: {e}"))?,
    };
    let id = if field == "item" { i.item } else { i.task };
    id.as_deref().map_or(Ok(()), |id| id_ok(field, id))?;
    Ok(id)
}

/// Him, as the row names him: with the card he pressed.
fn hand(p: &Pressed) -> Answerer {
    Answerer {
        label: p.by(),
        ..p.who.clone()
    }
}

fn failed(e: &anyhow::Error) -> String {
    format!("Refused: {e:#}; nothing changed")
}

fn look_self(core: &Core, _: &Value) -> Result<Card, String> {
    let s = core.self_state();
    if !s.halted {
        return Err("Self-improvement is not halted: there is nothing to resume".into());
    }
    let since = match (s.never_resumed, s.at_ms) {
        (true, _) | (_, None) => "it has never been let go on this install".to_string(),
        (false, Some(at)) => format!(
            "halted {} by {}{}",
            when(at),
            s.by.as_deref().unwrap_or("somebody"),
            s.why.as_deref().map_or(String::new(), |w| format!(": {w}"))
        ),
    };
    Ok(Card {
        body: format!(
            "Let self-improvement go on.\n- now: {since}\nAfter Approve: Theseus builds, reviews and joins his own changes \
             again, and spends on them within his limits. What takes your yes still asks for it."
        ),
        facts: json!({"at_ms": s.at_ms, "by": s.by, "why": s.why}),
    })
}

fn act_self(core: &Core, _: &Value, p: &Pressed) -> Answer {
    let r = core
        .self_resume(&SelfResumeParams::default(), &hand(p))
        .map_err(|e| failed(&e))?;
    let words = match r.changed {
        true => "Self-improvement goes on, on the owner's press.",
        false => "Self-improvement was not halted any more; nothing changed.",
    };
    Ok((words.into(), json!({"changed": r.changed})))
}

/// One change that stopped, and why.
struct Stopped {
    id: String,
    title: String,
    /// Its finished change is held at the join, and is checked again; else it is built anew.
    held: bool,
    why: String,
}

/// Every change of Theseus's own that his word would set going again.
fn stopped(core: &Core) -> Result<Vec<Stopped>, String> {
    let say = |e: anyhow::Error| format!("Refused: {e:#}");
    let line = core
        .self_pipeline(&SelfPipelineParams::default())
        .map_err(say)?;
    if line.building_index {
        return Err(
            "The record of the changes is still being read after a start: ask again in a minute"
                .into(),
        );
    }
    let all = core
        .self_backlog(&SelfBacklogParams { all: true })
        .map_err(say)?;
    let mut out: Vec<Stopped> = (line.held.into_iter())
        .map(|h| Stopped {
            id: h.item,
            title: h.title,
            held: true,
            why: h.why.unwrap_or_else(|| "it was held".into()),
        })
        .collect();
    for i in all.items {
        let Ok(Some(t)) = crate::task_graph::get(&core.store, &i.id) else {
            continue;
        };
        let aside = crate::rsi::backlog::aside::is_set_aside(&t);
        if out.iter().any(|s| s.id == t.id) || (t.state != TaskState::Failed && !aside) {
            continue;
        }
        let last = (t.evidence.iter().rev()).find_map(|e| e.note.clone());
        out.push(Stopped {
            id: t.id,
            title: t.title,
            held: false,
            why: last.unwrap_or_else(|| match aside {
                true => "it was set aside".into(),
                false => "it failed".into(),
            }),
        });
    }
    Ok(out)
}

fn look_retry(core: &Core, input: &Value) -> Result<Card, String> {
    let all = stopped(core)?;
    let Some(id) = named(input, "item")? else {
        let lines: Vec<String> = (all.iter())
            .map(|s| format!("{}: \"{}\"; {}", s.id, s.title, s.why))
            .collect();
        return Err(choose(
            "What stopped",
            "No change of Theseus's own has stopped: there is nothing to try again",
            &lines,
        ));
    };
    let s = (all.iter()).find(|s| s.id == id).ok_or_else(|| {
        format!("{id} has not stopped: only a change that failed, was set aside or is held can be tried again")
    })?;
    let after = match s.held {
        true => {
            "his finished change is checked again from the first check, with no new build. It comes to your card if it changes \
             something guarded, joins only if nothing stops it, and is held again if something does"
        }
        false => "he builds it anew when a place is free, within his limits. If it takes your yes, a card asks you",
    };
    Ok(Card {
        body: format!(
            "Try a change of Theseus's own again.\n- change: \"{}\" ({id})\n- it stopped: {}\nAfter Approve: {after}.",
            s.title, s.why
        ),
        facts: json!({"item": id, "held": s.held, "why": s.why}),
    })
}

fn act_retry(core: &Core, input: &Value, p: &Pressed) -> Answer {
    let item = named(input, "item")?.ok_or("Refused: the call names no change; nothing changed")?;
    let asked = SelfRetryParams {
        item,
        ..SelfRetryParams::default()
    };
    let r = core.self_retry(&asked, &hand(p)).map_err(|e| failed(&e))?;
    let words = match r.rechecked {
        true => format!(
            "{} ({}) is checked again, on the owner's press.",
            r.item, r.title
        ),
        false => format!(
            "{} ({}) is ready to be built again, on the owner's press.",
            r.item, r.title
        ),
    };
    Ok((words, json!({"item": r.item, "rechecked": r.rechecked})))
}

/// The paused tasks that have not ended: each with its title.
fn paused(core: &Core) -> Result<Vec<(theseus_kernel::Execution, String)>, String> {
    let all = core
        .kernel
        .tasks(None)
        .map_err(|e| format!("Refused: {e:#}"))?;
    Ok((all.into_iter())
        .filter(|e| !e.state.is_terminal() && core.runner.task_paused(&e.session_id))
        .map(|e| {
            let title = (core.store)
                .get_session::<crate::session::SessionRecord>(&e.session_id)
                .ok()
                .flatten()
                .and_then(|s| s.title.or(s.label))
                .unwrap_or_else(|| "a task with no title".into());
            (e, title)
        })
        .collect())
}

fn look_task(core: &Core, input: &Value) -> Result<Card, String> {
    let all = paused(core)?;
    let Some(name) = named(input, "task")? else {
        let lines: Vec<String> = (all.iter())
            .map(|(e, title)| {
                format!(
                    "{}: \"{title}\"; it spent {} of {}",
                    crate::task::short(&e.session_id),
                    dollars(e.budget.spent_micros),
                    dollars(e.budget.limit_micros)
                )
            })
            .collect();
        return Err(choose(
            "The paused tasks",
            "No task is paused: there is nothing to let go on",
            &lines,
        ));
    };
    let of: Vec<theseus_kernel::Execution> = all.iter().map(|(e, _)| e.clone()).collect();
    let e = crate::task::resolve(&of, &name)
        .map_err(|_| format!("{name} is no paused task: with no `task` this lists them"))?;
    let title = (all.iter())
        .find(|(o, _)| o.id == e.id)
        .map_or("", |(_, t)| t.as_str());
    let (spent, limit) = (e.budget.spent_micros, e.budget.limit_micros);
    let raise = core.pursuit_raise(&e.session_id, e);
    let more = raise.map_or(String::new(), |to| {
        format!(
            "\n- it stopped because that is used up: your yes sets its budget to {}",
            dollars(to)
        )
    });
    Ok(Card {
        body: format!(
            "Let a paused task go on.\n- task: \"{title}\" ({})\n- it spent {} of its limit of {}{more}\nAfter Approve: it goes \
             on where it stopped, and spends on.",
            crate::task::short(&e.session_id),
            dollars(spent),
            dollars(limit)
        ),
        facts: json!({"task": e.session_id, "spent": spent, "limit": limit, "raise": raise}),
    })
}

fn act_task(core: &Core, input: &Value, p: &Pressed) -> Answer {
    let name = named(input, "task")?.ok_or("Refused: the call names no task; nothing changed")?;
    let r = core
        .task_let_go(&name, &hand(p), p.facts["raise"].as_u64())
        .map_err(|why| format!("Refused: {why}; nothing changed"))?;
    Ok((
        format!(
            "The task {} goes on, on the owner's press.",
            crate::task::short(&r.task_id)
        ),
        serde_json::to_value(&r).unwrap_or_default(),
    ))
}

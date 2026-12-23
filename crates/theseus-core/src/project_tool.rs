//! `project.attach`, as the model has it (theseus-n5ui2; issue 157): it says which project fits this conversation, and
//! nothing changes. Where a conversation files its work is the owner's own to change (`rpc::project_attach`), so the
//! answer gives the model the words and the control that he presses. It once wrote the session itself.
//!
//! Private places only, as the other tools that speak of what the owner planned are (`places::public_tool` does not
//! list it).

use serde::Deserialize;
use serde_json::{json, Value};
use theseus_tools::{parse, Backend, Plan, Retry, Tool, ToolClass, ToolCtx};

use crate::toolrun::TurnCtx;

pub const ATTACH: &str = "project.attach";
/// The tools this module adds, for the template's `[policy.tools]` list.
pub const NAMES: [&str; 1] = [ATTACH];

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    /// A project's id (`tsk_…`, or the end of it), or `none` to detach.
    project: String,
}

/// The tool: the harness runs it.
pub struct ProjectAttach;

impl Tool for ProjectAttach {
    fn name(&self) -> &'static str {
        ATTACH
    }

    fn description(&self) -> &'static str {
        "Propose the project (kind `project`) this conversation's work belongs under, or `none`. Only \
         the owner attaches or detaches: this changes nothing and gives you what to tell him."
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "project": {"type": "string", "description": "A project id, or none."}
            },
            "required": ["project"],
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
        Retry::SafeToRepeat
    }

    fn plan(&self, input: &Value, _ctx: &ToolCtx) -> Result<Plan, String> {
        let i: Input = parse(input)?;
        Ok(Plan {
            summary: match i.project.trim() {
                "none" => "propose that this conversation leaves its project".into(),
                p => format!("propose project {p} for this conversation"),
            },
            ..Default::default()
        })
    }
}

/// Run `project.attach` (the harness's side): what the model may say, and no write. It names the project by its id
/// alone: the owner may have taken the conversation out since the call was made, and then its title is not told again.
pub fn attach(tc: &TurnCtx<'_>, input: &Value) -> Result<(String, Value), String> {
    if let Some(why) = crate::places::refusal(tc.class, ATTACH, &Plan::default(), &[]) {
        return Err(format!("Refused: {why}."));
    }
    let i: Input = parse(input)?;
    let name = i.project.trim();
    let target = if name == "none" {
        None
    } else {
        let all = crate::task_graph::all(tc.store).map_err(|e| format!("{e:#}"))?;
        let p = crate::task_graph::resolve(&all, name)?;
        if !crate::project::is_project(p) {
            return Err(format!(
                "task {} is a {}, not a project: make one with task_create `kind: project`",
                p.id,
                p.kind.as_str()
            ));
        }
        Some(p.clone())
    };
    if let Some(p) = target.as_ref().filter(|p| p.state.is_closed()) {
        return Err(format!(
            "project {} is {}: it takes no more work",
            p.id,
            p.state.as_str()
        ));
    }
    let end = crate::task::short(tc.session_id);
    let (what, chat, shell) = match &target {
        Some(p) => {
            let id = crate::task::short(&p.id);
            (
                format!("attach this conversation to project {id}"),
                format!("`/project attach project:{id}`"),
                format!("`theseus project attach {end} {id}`"),
            )
        }
        None => (
            "detach this conversation from its project".into(),
            "`/project detach`".into(),
            format!("`theseus project detach {end}`"),
        ),
    };
    let text = format!(
        "Nothing changed: only the owner can {what}. If it fits, tell him so and why in one line, and how: {chat} in \
         his Discord messages, the project control on this conversation's page on the web, or {shell}."
    );
    Ok((
        text,
        json!({"proposed": target.as_ref().map_or("none", |p| p.id.as_str())}),
    ))
}

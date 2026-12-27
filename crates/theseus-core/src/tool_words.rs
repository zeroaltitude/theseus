//! What a question and a finished edit show of a call (theseus-z6au): the
//! preview a `confirm.requested` carries, computed when the call is planned,
//! and the diff a `tool.ended` carries, which is the node's. The
//! diffs themselves are theseus-tools' `change`, so a preview of an edit is the
//! diff its run makes when the file did not change between.

use serde_json::Value;
use theseus_protocol::ConfirmPreview;
use theseus_tools::{Plan, ToolCtx};

use crate::narrative;
use crate::toolrun::ToolRuntime;

/// A word as a shell would take it: bare when it is safe, else in single
/// quotes.
fn quoted(w: &str) -> String {
    let safe = !w.is_empty()
        && w.chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_./:=@%+,".contains(c));
    if safe {
        w.to_string()
    } else {
        format!("'{}'", w.replace('\'', r"'\''"))
    }
}

/// A command as a shell line, with its directory under it.
fn command(input: &Value, ctx: &ToolCtx) -> Option<ConfirmPreview> {
    let argv = input.get("argv").and_then(Value::as_array)?;
    let line = argv
        .iter()
        .filter_map(Value::as_str)
        .map(quoted)
        .collect::<Vec<_>>()
        .join(" ");
    let dir = input
        .get("cwd")
        .and_then(Value::as_str)
        .map(|d| ctx.resolve(d))
        .unwrap_or_else(|| ctx.cwd.clone());
    Some(ConfirmPreview {
        kind: ConfirmPreview::COMMAND.into(),
        body: format!("{line}\nin {}", dir.display()),
    })
}

/// A plan's steps as its question shows them.
fn plan_text(input: &Value) -> Option<ConfirmPreview> {
    let steps: Vec<String> = input
        .get("steps")?
        .as_array()?
        .iter()
        .filter_map(|s| s.as_str().map(str::to_string))
        .collect();
    Some(ConfirmPreview {
        kind: ConfirmPreview::TEXT.into(),
        body: theseus_protocol::modes::plan_text(&steps),
    })
}

/// A send's question: the card of the draft the call's digest names, as the
/// tool's own plan makes it (no network: the plan reads what was shown).
fn mail(rt: &ToolRuntime, tool: &str, input: &Value, ctx: &ToolCtx) -> Option<ConfirmPreview> {
    let card = rt.registry.get(tool)?.plan(input, ctx).ok()?.card?;
    let digest = card["digest"].as_str()?;
    let body = crate::google::mail::card_text(&card);
    Some(ConfirmPreview {
        kind: ConfirmPreview::MAIL.into(),
        // plain cut: a digest's first twelve characters
        body: format!("{body}\nDraft {}", digest.get(..12).unwrap_or(digest)),
    })
}

impl ToolRuntime {
    /// A question's preview of the call it asks about, from the files as they
    /// are now, scrubbed as the model's copy is.
    pub(crate) fn preview(
        &self,
        dir: Option<&str>,
        tool: &str,
        input: &Value,
        asked: (&str, u64),
    ) -> Option<ConfirmPreview> {
        let mut ctx = self.ctx.clone();
        ctx.cwd = self.cwd_for(dir);
        let ctx = &ctx;
        let mut p = match tool {
            "proc.run" => command(input, ctx),
            // A command as root: its line, directory and time limit (lane D).
            crate::sudo::TOOL => crate::sudo::preview(input, ctx),
            // The plan is the question (theseus-lyxy): the steps, numbered.
            crate::policy::modes::PLAN_PRESENT => plan_text(input),
            crate::google::mail::SEND => mail(self, tool, input, ctx),
            // A GitHub reply or comment: the words it posts, whole (issue 93).
            t if crate::github_acts::is_act(t) => crate::github_acts::tool::preview(t, input),
            // DEFCON's acknowledgement: every signal it covers, whole, bounded by the call's own time (issue 102).
            crate::defcon::ack_tool::TOOL => crate::defcon::ack_tool::preview(
                self.config_change.core().as_deref(),
                input,
                asked.0,
                asked.1,
            ),
            // Judging recorded history: what goes to the judge, how much, and the cost (issue 125).
            crate::learning::backfill_tool::TOOL => crate::learning::backfill_tool::preview(
                self.config_change.core().as_deref(),
                input,
                asked.0,
                asked.1,
            ),
            // Importing agent notes: every note, its reading, and whether it is written (issue 127).
            crate::import::notes_tool::TOOL => crate::import::notes_tool::preview(
                self.config_change.core().as_deref(),
                input,
                asked.0,
                asked.1,
            ),
            // An owner's act: the exact item, and what his press does to it (`owner_acts`).
            t if crate::owner_acts::of(t).is_some() => {
                crate::owner_acts::preview(self.config_change.core().as_deref(), t, input, asked.0)
            }
            // A Rex call: the exact text, the pane and the server (issue 83).
            t if crate::rex::is_tool(t) => {
                let core = self.config_change.core();
                let store = core.as_deref().map(|c| &c.store);
                crate::rex::tools::preview(&self.rex, store, t, input, asked.0)
            }
            _ => theseus_tools::change::preview(tool, input, ctx),
        }?;
        p.body = self.scrubber.scrub(&p.body).0;
        Some(p)
    }

    /// A call's main resource for the narrative, as it was asked for.
    pub(crate) fn subject(&self, tool: &str, plan: &Plan) -> String {
        match &plan.url {
            // A network call's subject is what it asks for (DD5).
            Some(url) => format!("{tool} {url}"),
            None => narrative::subject(
                tool,
                plan.argv.as_deref(),
                plan.resources.first().map(|r| r.path.as_path()),
                &self.ctx.cwd,
            ),
        }
    }
}

//! Task sessions (DD7, theseus-qn2; spec §3.2a, §3.5): `task.create` opens a
//! child session that works on its own and reports back to the place.
//!
//! - **The tool.** `task.create { brief, budget_usd? }` is a tool the harness
//!   runs (`Backend::Harness`). It opens the child in one kernel frame
//!   (`Kernel::open_task`) and returns at once with the task's id, and the
//!   parent's turn goes on. The driver takes the child's first turn, whose
//!   input is the brief.
//! - **What the child inherits.** The parent's authority (the kernel copies
//!   it), its persona and context files (the config's, for every session),
//!   its postures (the daemon has one tool runtime), and its model: the
//!   child's turns run on the parent's target. Its cards and its budget
//!   question go where the parent's go, and name the task.
//! - **Its budget** is carved from what the parent has left: `budget_usd`, or
//!   a quarter of what is left, capped at all of it. Under a limit that
//!   notifies, a quarter of the parent's whole limit by default (theseus-usei), and a
//!   `budget_usd` or the sum in the owner's quoted yes is what was asked, even past
//!   the parent's limit (issue 90); the result says so. Its spend counts against the
//!   parent (the kernel's carve and carry), and the hard multiple still ends a runaway.
//!   A running task's budget is changed with `task.update`'s `budget_usd`
//!   (`task_graph/budget.rs`).
//! - **Its arrangement** (M5 27, theseus-vug.2; `arrangement.rs`). A task
//!   starts only from quoted pieces of this session: the messages that define
//!   the work, resolved to nodes and written into the child after the brief,
//!   with the fidelity check for a one-line brief from a long discussion.
//! - **Depth.** Tasks may go `[kernel] task_depth` (10) deep; `task_lineage.rs`.
//! - **The report.** A task whose turn has nothing left to wait on is done,
//!   and its last message is its report. The frame that ends it carries one
//!   outbox post naming it; a failed turn or a cancel reports so, once. The
//!   parent's next turn writes the report into the parent's session as a
//!   node, before its new input.
//! - **A task's own wakes** (37b, theseus-7kg). A task may set one-shot
//!   wakes (`wake.at`). A turn of it that has nothing left to wait on but a
//!   pending wake parks on input instead of ending (`parks_on_wake`), and the
//!   wake's turn continues it; the turn that would wait with no wake left
//!   ends it, and it reports then, once. Its cancel drops its wakes in the
//!   cancel's frame, so none fires after.
//! - **Joining** (theseus-slmj1). The owner's typed input to a running task is
//!   a steer (`turn/join_step.rs`): it joins the task at its next loop
//!   boundary. A message that comes during the task's last call parks the task
//!   on input instead of reporting, and that turn's message is the report. A
//!   task that ended stays ended (`execution_complete`); each surface sends the
//!   message to the mainline with `task_redirect_line`. The report's node ends
//!   `(you joined: 2 messages)` when the owner did.
//! - **The report's wake** (W1, theseus-lji). With `wake_parent: true`, the
//!   report also starts that turn: the frame that ends the task queues the
//!   parent, as a due wake does, unless the task was cancelled. The turn runs
//!   in the parent's session, under its authority and budget, and its reply
//!   says which report started it (`📋 task a1b2c3 reported`). It is for a
//!   chain: the parent reviews each result and starts the next.

use serde::Deserialize;
use serde_json::{json, Value};
use theseus_kernel::{
    micros_to_usd, task_ids, usd, usd_to_micros, ExecState, Execution, KernelError, Micros,
    SessionKind,
};
use theseus_store::{kinds, NewRecord};
use theseus_tools::{parse, Backend, Plan, Retry, Tool, ToolClass, ToolCtx};

use crate::narrative;
use crate::node::{Body, Node, Origin};
use crate::session::{title_from, SessionRecord, TargetRef, TaskOf};
use crate::toolrun::TurnCtx;

pub mod informs;

/// The one `task.*` verb needed now.
pub const CREATE: &str = "task.create";
/// `task.wait` (theseus-z9mze.2): the turn's wait on its tasks (`task_wait.rs`).
pub const WAIT: &str = "task.wait";
/// The family both are named by.
pub const FAMILY: &str = "task";
/// The tools this module adds, for the template's `[policy.tools]` list.
pub const NAMES: [&str; 5] = [CREATE, WAIT, FAN_OUT, MESSAGE, PANEL];
/// `task.message` (issue 148): a message into a running task (`task_message.rs`).
pub const MESSAGE: &str = "task.message";
/// `task.panel` (issue 148): named roles in rounds, one wave a call (`task_panel.rs`).
pub const PANEL: &str = "task.panel";
/// A task's budget when the call names none: this share of what the parent
/// has left.
pub const DEFAULT_SHARE: (u64, u64) = (1, 4);
/// The longest brief a task takes, in characters.
pub const MAX_BRIEF_CHARS: usize = 32_000;
/// `task.fan_out` (theseus-z9mze.3): helpers that read one area each and report
/// in the turn that started them (`task_fan_out.rs`).
pub const FAN_OUT: &str = "task.fan_out";
/// The most of a report's text the parent's node carries, in characters.
pub const REPORT_NODE_CHARS: usize = 8_000;

/// `open` (theseus-a1wvq.6): an open task read its brief alone, compiled in the
/// open view. That view is gone (theseus-9ymz0), so both task paths refuse it
/// with these words.
pub const OPEN_RETIRED: &str = "Not started: open tasks are retired. A task runs as any other \
    does, and what keeps a session off a model outside the owner's trust is the labels on it. \
    Start it without `open`.";

/// What a task is carved when the call names no budget: `DEFAULT_SHARE` of what the parent has left. Under a
/// limit that notifies, of the parent's limit, even once the parent has passed it (theseus-usei). A
/// conversation's left is what its limit leaves in its window (issue 75, `Kernel::room`).
pub(crate) fn default_carve(kernel: &theseus_kernel::Kernel, parent: &Execution) -> Micros {
    kernel.carve_pool(parent) / DEFAULT_SHARE.1 * DEFAULT_SHARE.0
}

/// How people name a task: the last six characters of its id.
pub fn short(task_id: &str) -> String {
    let n = task_id.chars().count();
    // plain cut: a task id's last six characters
    task_id.chars().skip(n.saturating_sub(6)).collect()
}

/// `task.create`'s input.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    /// The work a task session does; without it, the call records a plan
    /// item (39a, M7 Q12).
    #[serde(default)]
    brief: Option<String>,
    /// The task's title (39a): the brief's first line when not given.
    #[serde(default)]
    title: Option<String>,
    /// The task's objective and acceptance (39a), when no arrangement's
    /// pieces give them.
    #[serde(default)]
    objective: Option<String>,
    #[serde(default)]
    acceptance: Vec<String>,
    /// The task it goes under, and the tasks it waits on (39a).
    #[serde(default)]
    parent: Option<String>,
    /// Whose the plan item is to do, by the owner's words (issue 167).
    #[serde(default)]
    owner: Option<String>,
    #[serde(default)]
    deps: Vec<String>,
    #[serde(default)]
    budget_usd: Option<f64>,
    /// Its report starts this conversation's next turn (W1).
    #[serde(default)]
    wake_parent: bool,
    /// Tell the owner when it is done: its finish pings (theseus-j7cje).
    #[serde(default)]
    notify_done: bool,
    /// Why the model starts it, when no one asked this turn (theseus-o1h3f.1);
    /// a refusal names it (`task_self::REFUSAL`), so the schema declares it.
    #[serde(default)]
    because: Option<String>,
    /// Its expected length (theseus-bh3t.1).
    #[serde(default)]
    expect: Option<theseus_protocol::task_start::Expect>,
    /// The messages that define the work (M5 27).
    #[serde(default)]
    arrangement: Option<crate::arrangement::Input>,
    /// A one-line brief from a long discussion, with one piece, on purpose.
    #[serde(default)]
    fidelity_ack: bool,
    /// The task this one checks, by its claim (M5 28a, `check.rs`).
    #[serde(default)]
    check_of: Option<String>,
    /// The work this task reviews (`task_review`).
    review_of: Option<String>,
    /// The task's model: a profile's name (M5 28a for a check; issue 148 for any task).
    #[serde(default)]
    profile: Option<String>,
    /// Retired with the open view: a task that sets it is refused.
    #[serde(default)]
    open: bool,
    /// A deferred task (theseus-rcgph): it opens asleep and starts then.
    #[serde(default)]
    start_at: Option<String>,
    #[serde(default)]
    start_after: Option<String>,
    /// `project` or `milestone` (theseus-n5ui2): a plan item of a long-term
    /// kind. A project takes `milestones` and a weekly `review`; a milestone
    /// takes `parent` (its project) and `due`.
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    due: Option<String>,
    /// Of a plan item: `first`, `normal` or `later`.
    #[serde(default)]
    priority: Option<String>,
    #[serde(default)]
    milestones: Vec<theseus_protocol::projects::MilestoneSpec>,
    #[serde(default)]
    review: Option<String>,
    /// The pursuit (issue 73, Phase 2; `pursuit.rs`): the owner's yes,
    /// `approval` quoting it, pursued to its end. `plan` becomes plan items
    /// under its record; `lane` and `scope` ride its record and its lines.
    #[serde(default)]
    pursue: bool,
    #[serde(default)]
    approval: Option<String>,
    #[serde(default)]
    plan: Vec<String>,
    #[serde(default)]
    lane: Option<String>,
    #[serde(default)]
    scope: Option<String>,
}

/// A plan item's long-term kind (theseus-n5ui2) and what only it takes.
fn parse_kind(i: &Input) -> Result<theseus_protocol::tasks::TaskKind, String> {
    use theseus_protocol::tasks::TaskKind;
    let kind = match i.kind.as_deref() {
        None => TaskKind::Item,
        Some(k) => TaskKind::parse(k)
            .ok_or_else(|| format!("kind is `item`, `project`, or `milestone`, not `{k}`"))?,
    };
    if kind != TaskKind::Project && (!i.milestones.is_empty() || i.review.is_some()) {
        return Err("`milestones` and `review` belong to `kind: project`".into());
    }
    // A step of the conversation's own list has no date: a task that is somebody's, or in the plan, has.
    if kind == TaskKind::Item && i.due.is_some() && i.owner.is_none() && i.parent.is_none() {
        return Err("a task with a date is somebody's: say whose in `owner`".into());
    }
    Ok(kind)
}

fn input_of(input: &Value) -> Result<Input, String> {
    let i: Input = parse(input)?;
    if i.open {
        return Err(OPEN_RETIRED.into());
    }
    crate::pursuit::check_input(
        i.pursue,
        i.approval.as_deref(),
        i.plan.len(),
        i.lane.is_some() || i.scope.is_some(),
        i.brief.is_some(),
    )?;
    let Some(brief) = &i.brief else {
        if i.check_of.is_some() {
            return Err("a check (`check_of`) is a task session: give it a `brief`".into());
        }
        if i.profile.is_some() {
            return Err("`profile` is a task's model: give it a `brief`".into());
        }
        if i.start_after.is_some() {
            return Err("`start_after` defers a task session: give it a `brief`".into());
        }
        if i.title.as_deref().is_none_or(|t| t.trim().is_empty()) {
            return Err("give a `brief` to start a task session, or a `title` to record a plan                         item"
                .into());
        }
        parse_kind(&i)?;
        return Ok(i);
    };
    if i.kind.is_some()
        || i.due.is_some()
        || i.priority.is_some()
        || !i.milestones.is_empty()
        || i.review.is_some()
    {
        return Err(
            "`kind`, `due`, `milestones` and `review` shape a plan item: leave `brief` out to \
             record a project or a milestone"
                .into(),
        );
    }
    if brief.trim().is_empty() {
        return Err("the brief is empty: say what the task should do".into());
    }
    let n = brief.chars().count();
    if n > MAX_BRIEF_CHARS {
        return Err(format!(
            "the brief is {n} characters, over the {MAX_BRIEF_CHARS} a task takes"
        ));
    }
    if let Some(b) = i.budget_usd {
        if !(b.is_finite() && b > 0.0) {
            return Err(format!("budget_usd must be more than $0, not {b}"));
        }
    }
    Ok(i)
}

/// The toollet side of `task.create`: its name, description, and schema, and
/// the plan the gate reads. The harness runs it (`create`).
pub struct TaskCreate;

impl Tool for TaskCreate {
    fn name(&self) -> &'static str {
        CREATE
    }

    fn description(&self) -> &'static str {
        "Start a background task: a new session that works on `brief` by itself, with your tools, \
         postures, and context files, and reports back here when it is done. It returns at once \
         with the task's id, and you carry on. The task sees only the brief, not this \
         conversation, so write the brief as a complete instruction: what to do, where, and what \
         to report. Its budget is `budget_usd`, capped at what this session has left unless its limit \
         only notifies; without it, a quarter of what is left. What it spends counts against this session. Its report \
         reaches the person at once, and you read it at this conversation's next turn. With \
         `wake_parent: true`, the report starts that turn by itself, so you can review the result \
         and start the next task of a chain; leave it off for work the person will ask about. A \
         task may start tasks too. \
         For work on a day that needs judgment, give `start_after` or \
         `start_at`: the task sleeps, its budget is carved now, and it starts then; a reminder \
         to the owner is a `wake_at` instead.\n\n\
         Every task needs an `arrangement`: quote the messages of this conversation that define \
         the work, rather than paraphrasing them into the brief. Each piece is an exact quote \
         from one message (the person's, your own earlier replies, or a tool result) with its \
         role: `objective` (what to do), `acceptance` (how to know it is done), `design` (how \
         it was decided it should be done), or `context`. At least one piece is an `objective` \
         or a `design`. The task reads each quoted message whole and verbatim, after the brief, \
         with who said it and when. `trust` and `supersedes` mark testimony and replaced \
         messages. A quote that matches no message, or more than one, fails with the reason: \
         quote again, longer or exactly. A short brief drawn from a long discussion with a \
         single piece fails too: attach the design, or say `fidelity_ack: true` if the one \
         piece really is the whole work.\n\n\
         Every task is a record in the task graph. Without `brief`, the call writes a task down (`title`, \
         `owner`, `due`, `acceptance`, `parent`, `deps`; no arrangement): what the person has to do, or \
         wants done apart.\n\n\
         To check a task's work independently, start a check: `check_of` names a task this \
         conversation started that has reported. The check reads its brief, that task's \
         objective and acceptance pieces, and its report as a claim, and nothing else of its \
         session, so write the brief from the claim and the goal, not from how the task worked. \
         It needs no arrangement of its own (you may add pieces). `profile` runs any task on \
         another model.\n\n\
         Work the owner said yes to that outlasts this turn: start it at once with `pursue: \
         true` and `approval`, his yes quoted exactly, with its `plan` and `lane`. The harness \
         drives it turn after turn until it closes itself, he stops it, or it asks him one \
         question; do not build it here, and never ask him again whether to start."
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "brief": {
                    "type": "string",
                    "description": "The complete instruction for the task: what to do, where, and what to report."
                },
                "budget_usd": {
                    "type": "number",
                    "exclusiveMinimum": 0,
                    "description": "Spend limit in US dollars, capped at what this session has left unless its limit only notifies, when it is what you ask (default: a quarter of the session's limit)."
                },
                "wake_parent": {
                    "type": "boolean",
                    "description": "Its report, done or failed, starts this conversation's next turn (default: false; a cancel wakes nothing)."
                },
                "because": {"type": "string", "maxLength": 160, "description": "One line, up to 160 characters, of why you start it. Required when no one asked this turn (a wake, a report, a continuation)."},
                "notify_done": {
                    "type": "boolean",
                    "description": "Its finish notifies the owner, wherever they are (default: false)."
                },
                "expect": {"type": "string", "enum": ["short", "long"], "description": "long: likely over 10 minutes"},
                "arrangement": {
                    "type": "object",
                    "description": "The messages of this conversation that define the work, quoted exactly; the task reads each whole, verbatim, after the brief.",
                    "properties": {
                        "pieces": {
                            "type": "array",
                            "minItems": 1,
                            "maxItems": crate::arrangement::MAX_PIECES,
                            "items": {
                                "type": "object",
                                "properties": {
                                    "quote": {
                                        "type": "string",
                                        "description": "An exact span of one message of this conversation, at least 20 characters, copied character for character (whitespace runs count as one space)."
                                    },
                                    "node": {
                                        "type": "string",
                                        "description": "Instead of a quote: the message's node id, when a failed call named it."
                                    },
                                    "role": {
                                        "type": "string",
                                        "enum": ["objective", "acceptance", "design", "context"]
                                    }
                                },
                                "required": ["role"],
                                "additionalProperties": false
                            }
                        },
                        "trust": {
                            "type": "array",
                            "items": {"type": "integer", "minimum": 0},
                            "description": "Pieces (indexes from 0) the task reads as trusted testimony."
                        },
                        "supersedes": {
                            "type": "array",
                            "items": {"type": "array", "items": {"type": "integer", "minimum": 0}, "minItems": 2, "maxItems": 2},
                            "description": "[older, newer] pairs of piece indexes: the older is shown by reference only."
                        }
                    },
                    "required": ["pieces"],
                    "additionalProperties": false
                },
                "fidelity_ack": {
                    "type": "boolean",
                    "description": "Start it anyway when the fidelity check fails: a brief under 200 characters, from a long discussion, with a single piece (default: false)."
                },
                "title": {"type": "string", "description": "Its title in the task graph (default: the brief's first line)."},
                "objective": {"type": "string", "description": "What the task is for, when no `objective` piece says it."},
                "acceptance": {"type": "array", "items": {"type": "string"}, "description": "How to know it is done, one line each, beside any `acceptance` pieces."},
                "parent": {"type": "string", "description": "What it goes under (tsk_…), or `inbox`."},
                "owner": {"type": "string", "enum": ["owner", "theseus"], "description": "Without `brief`, who does it: the operator, or a run of Theseus's own, on `due`. Unclear: `parent` \"inbox\" alone. Your own step: neither."},
                "deps": {"type": "array", "items": {"type": "string"}, "description": "The tasks it waits on (tsk_…)."},
                "review_of": {"type": "string", "description": "For every task that reviews: the branch or work it reviews, by one name. Each has one review and one look at its mends."},
                "check_of": {"type": "string", "description": "Check this task (its id or its end): one this conversation started that has reported."},
                "profile": {"type": "string", "description": "The task's model: a configured profile's name (default: this conversation's)."},
                "start_after": {"type": "string", "description": "Start this long from now: 2h, 1d (1 second to 365 days)."},
                "kind": {"type": "string", "enum": ["item", "project", "milestone"], "description": "Without `brief`: `project` (`objective`, `milestones`, a weekly `review` if asked) or `milestone` (`parent` a project, `due`; the owner is reminded)."},
                "due": {"type": "string", "description": "A date: `2026-11-03`, `fri 09:00`, `in 3d`."},
                "priority": {"enum": ["first", "normal", "later"]},
                "milestones": {"type": "array", "maxItems": 32, "items": {"type": "object", "properties": {"title": {"type": "string"}, "due": {"type": "string"}}, "required": ["title"]}},
                "review": {"type": "string"},
                "start_at": {"type": "string", "description": "Start at this RFC 3339 time with its offset: 2026-10-16T09:00:00-07:00 (up to 365 days ahead)."},
                "pursue": {"type": "boolean", "description": "Pursue the owner's approved work to its end (needs `approval`)."},
                "approval": {"type": "string", "description": "The owner's yes in this conversation, quoted exactly (\"Please do\"), or its node id (msg_…) when it is too short to quote."},
                "plan": {"type": "array", "maxItems": crate::pursuit::MAX_PLAN, "items": {"type": "string"}, "description": "A pursuit's steps: each becomes a plan item under it."},
                "lane": {"type": "string", "description": "Where a pursuit works: a path and a branch."},
                "scope": {"type": "string", "description": "What the yes did not cover, quoted from your proposal."}
            },
            "additionalProperties": false
        })
    }

    fn class(&self) -> ToolClass {
        // It starts work that runs on its own, and runs alone in a batch.
        ToolClass::Run
    }

    fn backend(&self) -> Backend {
        Backend::Harness
    }

    fn retry(&self) -> Retry {
        // Run again after a crash, it finds the task it opened (`task_ids`).
        Retry::NonRepeatable
    }

    fn plan(&self, input: &Value, ctx: &ToolCtx) -> Result<Plan, String> {
        let i = input_of(input)?;
        let Some(brief) = &i.brief else {
            let title = i.title.as_deref().unwrap_or_default().trim().to_string();
            parse_kind(&i)?;
            let what = i
                .kind
                .as_deref()
                .filter(|k| matches!(*k, "project" | "milestone"))
                .unwrap_or("plan item");
            return Ok(Plan {
                summary: format!("record a {what}: {title}"),
                ..Default::default()
            });
        };
        // The notice says so when the task will start a turn by itself (W1).
        let how = match (&i.check_of, i.wake_parent) {
            (Some(c), _) => format!("start a check of task {c}"),
            (None, true) => "start a task whose report starts this conversation's next turn".into(),
            (None, false) => "start a task".into(),
        };
        Ok(Plan {
            summary: format!(
                "{how}: {}",
                i.title
                    .as_deref()
                    .unwrap_or(&crate::session::title_cut(brief, ctx.cut.get()))
            ),
            ..Default::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the gate's notice says of a task start (W1): whether its report
    /// starts the conversation's next turn.
    #[test]
    fn a_task_starts_notice_says_when_its_report_wakes_the_conversation() {
        let ctx = ToolCtx::for_tests(&std::env::temp_dir());
        let summary = |input: Value| TaskCreate.plan(&input, &ctx).unwrap().summary;
        assert_eq!(
            summary(json!({"brief": "Run the gate"})),
            "start a task: Run the gate"
        );
        assert_eq!(
            summary(json!({"brief": "Run the gate", "wake_parent": true})),
            "start a task whose report starts this conversation's next turn: Run the gate"
        );
        assert!(TaskCreate
            .plan(&json!({"brief": "x", "wake_parent": "yes"}), &ctx)
            .is_err());
    }
}

/// The child's first input: what it is, and then the brief.
pub(crate) fn brief_text(task_session: &str, parent_session: &str, brief: &str) -> String {
    brief_text_in(task_session, parent_session, brief, None)
}

/// `brief_text` with the task's place in its tree (theseus-tecj5): its depth,
/// and below the first level the root goal and the chain. The header stays one
/// paragraph (`task_lineage::brief_of` finds the brief after it).
pub(crate) fn brief_text_in(
    task_session: &str,
    parent_session: &str,
    brief: &str,
    lineage: Option<&crate::task_lineage::Lineage>,
) -> String {
    let place = match lineage {
        Some(l) => l.note(&short(task_session)),
        None => "You may start tasks of your own, down to the depth limit.".to_string(),
    };
    format!(
        "[Task {}: a background task started by session {}. Work on the brief below on your \
         own. Nobody reads this session while you work, and a question asked in words goes \
         unanswered: when a decision is truly the owner's, ask with `owner_ask`; otherwise \
         decide and say what you decided. Your last message is your report to the \
         conversation that started you, so end with what you did and what you found. \
         {plan} \
         The task graph is the system's business: your own task's record closes when you \
         report, so do not report on it; open your report with the result itself (what you found or made), never with \
         that you are done or what you left unchanged. \
         {place}]\n\n{brief}",
        short(task_session),
        narrative::short(parent_session),
        plan = crate::task_graph::PLAN_GUIDE.replace("{id}", &short(task_session)),
    )
}

#[cfg(test)]
pub(crate) fn brief_text_for_tests(task: &str, parent: &str, brief: &str) -> String {
    brief_text(task, parent, brief)
}

/// The parent's reply that holds the call `correlation_id` (12a): its call
/// node, written when the call was planned, names it. The reply, not the
/// call node, is what the parent's contexts carry. None when no call node
/// names it.
pub(crate) fn holder_of(nodes: &crate::store::Transcript, correlation_id: &str) -> Option<String> {
    let mut calls = nodes
        .iter()
        .rev()
        .filter(|(_, n)| n.kind == crate::stub::Kind::ToolCall);
    calls.find_map(|(_, n)| match &n.body {
        Body::ToolCall {
            correlation_id: Some(c),
            assistant_node,
            ..
        } if c == correlation_id => Some(assistant_node.clone()),
        _ => None,
    })
}

/// What opens the error of a `task.create` that the harness itself failed.
/// Every other error of the call is its answer to the model: a refusal.
const FAULT: &str = "Not started, the harness failed: ";

/// A fault of the harness's own inside `task.create`, as the model reads it.
pub(crate) fn fault(e: impl std::fmt::Display) -> String {
    format!("{FAULT}{e:#}")
}

/// A harness call's completion detail. A task tool's `Err` is the tool's own answer to the model (a
/// held claim, a stale version, a quote that matches no message), as an in-process tool's refusal
/// is: the detail says so, and the nightly read files no cause for it. `task.create`'s faults are
/// not refusals, and keep their words for whoever reads the cause.
pub(crate) fn completion_detail(
    tool: &str,
    duration_ms: u64,
    done: &Result<(String, Value), String>,
) -> Value {
    let why = match done {
        Ok((_, meta)) => return json!({"duration_ms": duration_ms, "meta": meta}),
        Err(why) => why,
    };
    let refused = crate::task_graph::tools::NAMES.contains(&tool)
        || (tool == CREATE && !why.starts_with(FAULT));
    if refused {
        json!({"duration_ms": duration_ms, "error": why, "meta": {"refusal": true}})
    } else if tool == CREATE {
        json!({"duration_ms": duration_ms, "error": why, "meta": null})
    } else {
        json!({"duration_ms": duration_ms, "meta": null})
    }
}

/// `task.create`'s run for its own call: the call's id is the task's.
pub fn create_call<'a>(
    tc: &TurnCtx<'a>,
    input: &Value,
    correlation_id: &str,
    a: (
        &std::collections::BTreeMap<String, TargetRef>,
        crate::project::Ext<'_>,
    ),
    b: &crate::forecast::Book,
) -> Result<crate::task_graph::tools::Done<'a>, String> {
    create(
        tc,
        input,
        (correlation_id, correlation_id, None),
        a,
        b,
        None,
    )
}

/// The model a task handed to a profile runs on (issue 28, `profile.run`), and the only tools it is offered, where
/// the call named them (issue 132): none, the profile's own set.
#[derive(Clone, Copy)]
pub struct On<'a> {
    pub target: &'a TargetRef,
    pub tools: Option<&'a [String]>,
}

/// Run `task.create` for the call `call_id` of the turn `tc` (the harness's
/// side): open the child, and say what was opened. An error is the result the
/// model reads. `open_id` is the id the task's execution and session come from
/// (`act_X` gives `exe_X`): the call's own for `task.create`, and for each helper
/// of a `task.fan_out` call `act_Xh<i>` (theseus-z9mze.3), `helper` being that
/// call, which groups them (`Opening::helper`).
///
/// `on` (issue 28, `profile.run`) is the model the task runs on, named by the caller as a check's profile is, and None
/// for every other task. It is an argument and not a field of the input, so no call a model
/// writes can name one: only a tool that has judged the profile passes it. The task is pinned to
/// it (no brief verdict picks its model) and carries the marker that makes its end speak in the
/// conversation (`profile_tool::run`). Its `tools`, where given, are the only tools the task is offered (issue
/// 132, `tool_allow`), kept in the frame that opens it.
#[expect(clippy::too_many_lines, reason = "shape budget: split it")]
pub fn create<'a>(
    tc: &TurnCtx<'a>,
    input: &Value,
    (call_id, open_id, helper): (&str, &str, Option<&str>),
    (profiles, ext): (
        &std::collections::BTreeMap<String, TargetRef>,
        crate::project::Ext<'_>,
    ),
    forecasts: &crate::forecast::Book,
    on: Option<On<'_>>,
) -> Result<crate::task_graph::tools::Done<'a>, String> {
    let i = input_of(input)?;
    if i.brief.is_some() && i.owner.is_some() {
        return Err("`owner` is of a task written down, without `brief`".into());
    }
    let Some(brief) = i.brief.as_deref() else {
        let own = crate::task_self::Own::read(tc, call_id, i.because.as_deref())?;
        // A plan item (39a): a record, and no session.
        return crate::task_graph::tools::create_item(
            tc,
            &crate::task_graph::tools::Item {
                kind: parse_kind(&i)?,
                due: i.due.as_deref(),
                milestones: &i.milestones,
                review: i.review.as_deref(),
                ext: Some(ext),
                title: i.title.as_deref(),
                objective: i.objective.as_deref(),
                acceptance: &i.acceptance,
                parent: i.parent.as_deref(),
                owner: i.owner.as_deref(),
                budget_usd: i.budget_usd,
                deps: &i.deps,
                more: theseus_protocol::plan::MorePatch {
                    priority: i.priority.clone(),
                    start: i.start_at.clone(),
                    ..Default::default()
                },
                arrangement: i.arrangement.as_ref(),
                own: Some(&own),
            },
            call_id,
        );
    };
    // The run of a task that is Theseus's does it itself, out of the one budget the task has.
    let all = crate::task_graph::all(tc.store).map_err(|e| format!("{e:#}"))?;
    if crate::project::drive::task_of(&all, tc.store, tc.session_id).is_some() {
        return Err("Not started: this run does its task itself, out of the one budget that has: do the work here".into());
    }
    let parent = tc
        .kernel
        .execution(tc.execution_id)
        .map_err(fault)?
        .ok_or_else(|| fault("this session has no execution"))?;
    let lineage = crate::task_lineage::Lineage::of(tc.kernel, tc.store, &parent)?;
    if let Some((twin, depth)) = lineage.repeat_of(brief) {
        return Err(crate::task_lineage::cycle_refusal(twin, depth));
    }
    let own = crate::task_self::Own::read(tc, call_id, i.because.as_deref())?;
    let nodes = tc
        .store
        .transcript(tc.session_id)
        .map_err(|e| format!("Not started: {e:#}"))?;
    // The brief copies the call's input, which the parent's reply holds
    // (12a): the brief is `derived_from` that reply.
    let holder = holder_of(&nodes, call_id);
    // A check's pieces are the checked task's and its own, and its claim
    // (M5 28a); every other task's, its arrangement's (M5 27).
    let check = match i.check_of.as_deref() {
        Some(name) => Some(crate::check::prepare(
            tc,
            &crate::check::Ask {
                name,
                profile: i.profile.as_deref(),
                arrangement: i.arrangement.as_ref(),
                brief,
            },
            &nodes,
            holder.as_deref(),
            profiles,
        )?),
        None => None,
    };
    // Any task's model (issue 148): a check's is its basis's; every other task's is named here.
    let own_model = match (&check, i.profile.as_deref()) {
        (None, Some(p)) => Some(crate::check::named_profile(profiles, p)?),
        _ => None,
    };
    let (pieces, humans) = match &check {
        Some(c) => (c.pieces.clone(), 0),
        None => arranged(tc, &i, &nodes, holder.as_deref())?,
    };
    // The pursuit (issue 73, Phase 2): the owner's yes proved; the same yes is told its pursuit.
    let (yes, in_line) = match i.approval.as_deref().filter(|_| i.pursue) {
        Some(q) => match crate::pursuit::prepare(tc, q, &nodes, holder.as_deref())? {
            crate::pursuit::Prepared::Same(text) => {
                return Ok(crate::task_graph::tools::Done {
                    text,
                    ..Default::default()
                });
            }
            crate::pursuit::Prepared::New { yes, in_line } => (Some(yes), in_line),
        },
        None => (None, false),
    };
    // What a pursuit starts wakes it, and its reviews are counted by the name of the work (branch 333).
    let for_pursuit = (crate::pursuit::read(tc.store, tc.session_id))
        .map_err(|e| format!("Not started: {e:#}"))?
        .is_some_and(|p| p.is_open());
    // A panel counts its own rounds, and its roles have no such field.
    let of_panel = || crate::task_panel::membership(tc.store, &task_ids(open_id).1).is_some();
    if for_pursuit && check.is_some() && i.review_of.is_none() && !of_panel() {
        return Err(
            "Not started: name what this check reviews in `review_of`, the same name each time."
                .into(),
        );
    }
    // A sum his yes names is a limit he set: the work gets that, whatever the call asked for (build 304).
    let named = yes.as_ref().and_then(|y| y.sum_micros);
    let want = match (named, i.budget_usd) {
        (Some(his), _) => his,
        (None, Some(b)) => usd_to_micros(b),
        (None, None) => default_carve(tc.kernel, &parent),
    };
    let now = tc.kernel.now_ms();
    let start = match (&i.start_at, &i.start_after) {
        (None, None) => None,
        (at, after) => Some(
            crate::task_start::due(
                at.as_deref(),
                after.as_deref(),
                now,
                tc.kernel.config().wakes.max_ahead_ms,
            )
            .map_err(|e| format!("Not started: {e}"))?,
        ),
    };
    let sleeps = match in_line {
        true => Some(theseus_protocol::task_pause::IN_LINE_AT_MS),
        false => start,
    };
    let (target, home) = tc.outbox.report_target(tc.outbox.target(tc.session_id));
    let title = i
        .title
        .clone()
        .unwrap_or_else(|| title_from(brief, &tc.scrubber.cuts()));
    let (_, task_session) = task_ids(open_id);
    let review = (i.review_of.as_deref())
        .map(|work| crate::task_review::round(tc, work, &task_session))
        .transpose()?;
    let mut text = brief_text_in(&task_session, tc.session_id, brief, Some(&lineage));
    if let Some((say, _)) = &review {
        text.push_str(say);
    }
    // Its record (39a), written with its session: its objective and
    // acceptance are the arrangement's pieces when they say them.
    // What it goes under is read, and the run opened, under the lock a plan is ended under (issue 157).
    let plan_lock = tc.store.lock_task(crate::project::acts::LOCK);
    let graph = graph_record(tc, &i, &own, &pieces, &title, &task_session)?;
    let pursuit = yes.map(|yes| crate::pursuit::Pursuit {
        session: task_session.clone(),
        execution: task_ids(open_id).0,
        record: graph.id.clone(),
        conversation: tc.session_id.into(),
        title: title.clone(),
        yes,
        scope: i.scope.clone(),
        lane: i.lane.clone(),
        budget_micros: want,
        his: Some(named.is_some()),
        opened_ms: now,
        state: match in_line {
            true => crate::pursuit::State::Queued,
            false => Default::default(),
        },
        items: i.plan.iter().filter(|s| !s.trim().is_empty()).count() as u32,
        day: crate::pursuit::day_of(now),
        ..Default::default()
    });
    let created =
        crate::task_graph::tools::change(tc, &graph, None, json!({"session": task_session}));
    let created_row = crate::fact::task_graph::row_of(&tc.rec(), "created", &created)
        .map_err(|e| format!("Not started: {e:#}"))?;
    let opening = theseus_kernel::Opening {
        reports_to: target.clone(),
        wake_parent: i.wake_parent || for_pursuit,
        start_at_ms: sleeps,
        helper: helper.map(str::to_string),
    };
    let opened = tc
        .kernel
        .open_task_at(tc.guard, open_id, want, opening, |task| {
            let mut rec = SessionRecord::with_id(
                task.session_id.clone(),
                SessionKind::Task,
                Some("task".into()),
            );
            rec.title = Some(title.clone());
            rec.execution_id = Some(task.id.clone());
            // A task works where its parent does (theseus-aab7).
            rec.dir = tc.dir.map(str::to_string);
            rec.last_target = tc.target.map(|t| TargetRef {
                profile: t.profile.clone(),
                provider: t.provider.clone(),
                model: t.model.clone(),
            });
            let author = format!("session:{}", tc.session_id);
            let mut arrangement = Some(Node::arrangement(
                &task.session_id,
                &author,
                crate::arrangement::stored(pieces.clone()),
                i.fidelity_ack,
            ));
            // A task started on a profile runs on it (issue 148): no brief mark, so nothing moves it.
            if let Some(t) = &own_model {
                rec.last_target = Some(t.clone());
            }
            // A task handed to a profile runs on it, and its end speaks in the conversation.
            if let Some(o) = &on {
                rec.last_target = Some(o.target.clone());
            }
            // A check runs on its profile, and reads its claim (M5 28a).
            if let Some(c) = &check {
                if let Some(t) = &c.target {
                    rec.last_target = Some(t.clone());
                }
                if let Some(Body::Arrangement { claim, .. }) =
                    arrangement.as_mut().map(|a| &mut a.body)
                {
                    *claim = Some(c.claim.clone());
                }
            }
            rec.task = Some(TaskOf {
                parent_session: tc.session_id.into(),
                parent_execution: tc.execution_id.into(),
                by: open_id.into(),
                target: target.clone(),
                arrangement: arrangement.as_ref().map(|a| a.id.clone()),
                check: check.as_ref().map(|c| c.basis.clone()),
                notify_done: i.notify_done,
            });
            // A pursuit's brief opens with the owner's yes and its budget as carved (issue 73).
            let pursued = pursuit.clone().map(|p| crate::pursuit::Pursuit {
                budget_micros: task.budget.limit_micros,
                ..p
            });
            let text = match &pursued {
                Some(p) => format!("{}\n\n{text}", crate::pursuit::header(p)),
                None => text.clone(),
            };
            let brief = Node::relayed(&task.session_id, None, Origin::Agent, &author, &text);
            let mut records = vec![NewRecord::json(
                kinds::SESSION,
                Some(&rec.session_id),
                &rec,
            )?];
            records.push(brief.record()?);
            // Started with no model named: Jev is asked about its brief on its first turn, and again when it stalls,
            // as about a task the owner starts himself. A check, and a task on a named profile, keep theirs.
            if own_model.is_none() && on.is_none() && check.is_none() {
                records.push(crate::turn::brief_step::mark(&task.session_id)?);
            }
            if let Some(o) = &on {
                records.push(crate::profile_tool::run::marker(
                    &task.session_id,
                    o.target,
                    tc,
                )?);
                if let Some(names) = o.tools {
                    records.push(crate::tool_allow::task_record(&task.session_id, names)?);
                }
            }
            if let Some(reply) = &holder {
                records.push(
                    crate::graph::Edge::new(
                        crate::graph::EdgeKind::DerivedFrom,
                        &brief.id,
                        reply,
                        crate::graph::VIA_BRIEF,
                    )
                    .record()?,
                );
            }
            // The arrangement reads after the brief, and copies each piece's
            // node (M5 27).
            if let Some(arrangement) = &arrangement {
                records.push(arrangement.record()?);
                for p in &pieces {
                    records.push(
                        crate::graph::Edge::new(
                            crate::graph::EdgeKind::DerivedFrom,
                            &arrangement.id,
                            &p.node,
                            crate::graph::VIA_ARRANGEMENT,
                        )
                        .record()?,
                    );
                }
                if let Some(c) = &check {
                    records.push(
                        crate::graph::Edge::new(
                            crate::graph::EdgeKind::DerivedFrom,
                            &arrangement.id,
                            &c.claim.node,
                            crate::graph::VIA_CLAIM,
                        )
                        .record()?,
                    );
                }
            }
            if let Some(t) = &target {
                records.push(tc.outbox.task_record(&task.session_id, t)?);
            }
            records.push(crate::task_graph::record(&graph)?);
            records.push(created_row.clone());
            if let Some(p) = &pursued {
                records.push(p.record()?);
                records.extend(crate::pursuit::plan_records(tc, p, &i.plan, call_id)?);
            }
            records.extend(review.iter().flat_map(|(_, r)| r.clone()));
            records.extend(expect_record(&task.session_id, i.expect)?);
            if let Some(due) = start {
                let d = crate::task_start::Deferred {
                    set_at_ms: now,
                    due_at_ms: due,
                    started_ms: None,
                };
                records.push(crate::task_start::record(&task.session_id, &d)?);
            }
            Ok(records)
        });
    let opened = match opened {
        Ok(o) => o,
        Err(e) => {
            return Err(match e.downcast_ref::<KernelError>() {
                Some(KernelError::TaskDepth { depth, limit, .. }) => {
                    crate::task_lineage::depth_refusal(*depth, *limit)
                }
                Some(KernelError::NothingToCarve { .. }) => {
                    format!("Not started: {e}. Finish the work here instead.")
                }
                _ => fault(e),
            });
        }
    };
    drop(plan_lock);
    let task = &opened.task;
    let s = short(&task.session_id);
    let limit = task.budget.limit_micros;
    if opened.opened {
        tc.commitments
            .scheduled_one(crate::commitments::Scheduled::task(
                &task.id,
                format!("task {s} started"),
            ));
        if let Some(t) = &target {
            tc.outbox.task_bound(&task.session_id, t);
        }
        tc.record(&crate::fact::tool::TaskStarted {
            short: &s,
            title: &title,
            session_id: &task.session_id,
            limit,
            available_before: opened.available_before,
            target: target.as_deref(),
            pieces: pieces.len(),
            starts_at_ms: start,
        });
        tc.record(&crate::fact::arrangement::TaskArranged {
            short: &s,
            session_id: &task.session_id,
            pieces: &pieces,
            fidelity_ack: i.fidelity_ack,
            humans,
            brief_chars: brief.trim().chars().count(),
        });
        if let Some(c) = &check {
            tc.record(&crate::fact::check::TaskCheckOpened {
                short: &s,
                session_id: &task.session_id,
                basis: &c.basis,
            });
        }
        crate::fact::task_graph::announce(&tc.rec(), "created", &created);
        if let Some(p) = &pursuit {
            let p = crate::pursuit::Pursuit {
                budget_micros: limit,
                ..p.clone()
            };
            crate::pursuit::opened(tc, &p);
        }
    }
    // Under a limit that asks, a budget past what the session has left is capped at it. Under one that
    // notifies it is what was asked, even past the session's limit (issue 90), and the words say so.
    let capped = (i.budget_usd.is_some() || named.is_some()) && want > limit;
    let past = !parent.budget.unlimited()
        && limit > parent.budget.limit_micros
        && tc.kernel.overdraws(&parent);
    let budget = if capped {
        format!(
            "{} (you asked for {}, and this session had {} left)",
            usd(limit),
            usd(want),
            usd(opened.available_before)
        )
    } else if past {
        format!(
            "{} (past this session's limit of {}: that limit only notifies, the task's spend counts \
             in this session's as it is spent, and the hard multiple still stops a runaway)",
            usd(limit),
            usd(parent.budget.limit_micros)
        )
    } else {
        usd(limit)
    };
    let here = home.map_or("here".to_string(), |l| format!("to {l}"));
    let text = if let (true, Some(at)) = (opened.opened, start) {
        format!(
            "Scheduled task {s} (\"{title}\") to start {} with a budget of {budget}, carved \
             from this session now. It sleeps until then, takes no turn before, and reports \
             {here} when it finishes{}. Cancel it before then with task_close, and the budget \
             comes back. Its id is {}.",
            crate::task_start::day_hm(at),
            if task.wake_parent {
                ", and its report starts this conversation's next turn"
            } else {
                "; its report reaches a later turn of this conversation"
            },
            task.session_id
        )
    } else if opened.opened && task.wake_parent {
        format!(
            "Started task {s} (\"{title}\") with a budget of {budget}. It works on its own and \
             reports {here} when it finishes, and its report starts this conversation's next turn, \
             so you read it then without waiting for the person. Its id is {}.",
            task.session_id
        )
    } else if opened.opened {
        format!(
            "Started task {s} (\"{title}\") with a budget of {budget}. It works on its own and \
             reports {here} when it finishes; its report reaches a later turn of this \
             conversation. Its id is {}.",
            task.session_id
        )
    } else {
        format!(
            "Task {s} (\"{title}\") was already started by this call; it is {} now. Its id is {}.",
            task.state.as_str(),
            task.session_id
        )
    };
    // The model it runs on, when the call named one (issue 148).
    let text = match &own_model {
        Some(t) => format!(
            "{text}\nIt runs on the profile {} ({}), as asked.",
            t.profile, t.model
        ),
        None => text,
    };
    let text = format!(
        "{text}\n\nIts arrangement, {}, which it reads whole after the brief:\n{}{}",
        crate::narrative::count(pieces.len() as u64, "piece", "pieces"),
        crate::arrangement::resolved_lines(&pieces),
        if i.fidelity_ack {
            "\nThe fidelity check was acknowledged (`fidelity_ack`), and the task's lines say so."
        } else {
            ""
        }
    );
    let meta = json!({
        "task_id": task.session_id,
        "short": s,
        "execution_id": task.id,
        "limit_usd": micros_to_usd(limit),
        "asked_usd": micros_to_usd(want),
        "left_usd": theseus_kernel::left_usd(opened.available_before),
        "capped": capped,
        "past_parent_limit": past,
        "opened": opened.opened,
        "wake_parent": task.wake_parent,
        "starts_at_ms": start,
        "arrangement": crate::arrangement::meta(&pieces),
        "fidelity_ack": i.fidelity_ack,
        "record": graph.id,
    });
    let mut meta = meta;
    if let Some(t) = &own_model {
        meta["profile"] = json!(t.profile);
    }
    let text = format!(
        "{text}\nIts record in the task graph: {}",
        crate::task_graph::line(&graph)
    );
    let (text, meta) = match &check {
        Some(c) => crate::check::said(text, meta, &c.basis),
        None => (text, meta),
    };
    // The task's first line: what tasks like it cost and took (theseus-zz752).
    let text = format!(
        "{}\n{text}",
        crate::forecast::first_line(&s, &title, &forecasts.for_task(&graph))
    );
    let text = match &pursuit {
        Some(_) if in_line => format!("{}\n{text}", crate::pursuit::IN_LINE),
        Some(_) => format!("{}\n{text}", crate::pursuit::STARTED),
        None => text,
    };
    Ok(crate::task_graph::tools::Done {
        text,
        meta,
        ..Default::default()
    })
}

/// The input of one helper's `task.create` (theseus-z9mze.3): its wrapped brief
/// and title, the turn's own message `node` as its objective piece (the model
/// quotes nothing), the shared `objective` if one was given, and its share of
/// the budget. The fidelity check is acknowledged: a helper's brief is short
/// on purpose, and the objective is the message itself.
pub(crate) fn helper_input(
    brief: &str,
    title: &str,
    objective: Option<&str>,
    (node, because): (&str, Option<&str>),
    budget_usd: f64,
) -> Result<Value, String> {
    let mut v = json!({"brief": brief, "title": title, "budget_usd": budget_usd,
        "arrangement": {"pieces": [{"node": node, "role": "objective"}]},
        "fidelity_ack": true,
        // Every helper is visible from the start (issue 148): Discord gives a long task its own channel at once.
        "expect": "long"});
    if let Some(o) = objective {
        v["objective"] = json!(o);
    }
    if let Some(b) = because {
        v["because"] = json!(b);
    }
    input_of(&v)?;
    Ok(v)
}

/// A task session's record (39a): new at version 1, `in_progress`, with
/// its session, under `parent` when the call names one.
fn graph_record(
    tc: &TurnCtx<'_>,
    i: &Input,
    own: &crate::task_self::Own,
    pieces: &[crate::arrangement::Piece],
    title: &str,
    task_session: &str,
) -> Result<crate::task_graph::TaskRecord, String> {
    use crate::task_graph as g;
    let all = g::tools::nameable(tc)?;
    let parent = match i.parent.as_deref() {
        Some(p) => {
            let under = crate::project::planned::takes_a_run(g::resolve(&all, p)?)?;
            // What he gave to another is not done twice.
            let known = (tc.store, tc.kernel);
            let kept =
                crate::project::given::kept_for(tc.places.cfg, known, &under.id, tc.session_id);
            if let Some(why) = kept {
                return Err(why);
            }
            Some(under.id.clone())
        }
        None => None,
    };
    for d in &i.deps {
        if !all.iter().any(|t| &t.id == d) {
            return Err(format!("no task is named `{d}` (deps name tasks by id)"));
        }
    }
    let objective = i.objective.as_deref();
    let (objective, acceptance) = g::tools::from_pieces(pieces, objective, &i.acceptance, title);
    let mut origin = g::TaskOrigin {
        session: tc.session_id.into(),
        principal: g::principal_of(tc.kernel, tc.execution_id),
        // The owner's unless it started itself: its objective and
        // acceptance are the arrangement's.
        by_model: false,
        project: crate::project::involved::attached(tc.store, tc.session_id),
        ..Default::default()
    };
    own.apply(&mut origin);
    Ok(g::NewTask {
        id: g::of_session(task_session),
        title,
        objective,
        acceptance,
        parent,
        deps: i.deps.clone(),
        session: Some(task_session.into()),
        origin,
        state: g::TaskState::InProgress,
    }
    .build(theseus_protocol::now_unix_ms()))
}

/// The call's arrangement, resolved against the calling session's transcript
/// `nodes`, and the fidelity check passed (M5 27): its pieces, and the
/// operator's messages since the session's last task. A refusal is ledgered
/// (`task.arrangement_refused`), and the model reads why.
fn arranged(
    tc: &TurnCtx<'_>,
    i: &Input,
    nodes: &crate::store::Transcript,
    holder: Option<&str>,
) -> Result<(Vec<crate::arrangement::Piece>, usize), String> {
    use crate::arrangement::{self as arr, Refused};
    let given = i.arrangement.as_ref().map_or(0, |a| a.pieces.len());
    let refuse = |r: Refused| {
        tc.record(&crate::fact::arrangement::TaskArrangementRefused {
            class: r.class,
            pieces: given,
            reason: &r.message,
        });
        r.message
    };
    let Some(a) = &i.arrangement else {
        return Err(refuse(Refused {
            class: "missing",
            message: format!(
                "{} Add `arrangement.pieces`: at least one exact quote, with the role \
                 `objective` or `design`, of the message that asked for it.",
                arr::REFUSAL
            ),
        }));
    };
    a.check().map_err(|message| {
        refuse(Refused {
            class: if message.starts_with(arr::REFUSAL) {
                "no_objective"
            } else {
                "invalid"
            },
            message,
        })
    })?;
    let pieces =
        arr::resolve_shown(tc.store, a, nodes, holder, &tc.scrubber.cuts()).map_err(refuse)?;
    let humans = arr::human_messages_since_last_task(nodes);
    let brief = i.brief.as_deref().unwrap_or_default();
    arr::fidelity(brief, humans, &pieces, i.fidelity_ack).map_err(refuse)?;
    Ok((pieces, humans))
}

/// The last thing a session's model said: the id and text of its last
/// assistant node with any text. A task's report.
pub fn last_message<'a>(
    nodes: impl DoubleEndedIterator<Item = &'a Node>,
) -> Option<(String, String)> {
    nodes.rev().find_map(|n| match &n.body {
        Body::AssistantMessage { blocks, .. } => {
            let text = crate::provider::text_of(blocks);
            (!text.is_empty()).then(|| (n.id.clone(), text))
        }
        _ => None,
    })
}

/// A task's report, as its post and its parent's node say it (DD7).
#[derive(Debug, Clone)]
pub struct Report {
    pub task: String,
    pub short: String,
    pub execution_id: String,
    pub title: Option<String>,
    /// `complete`, `failed`, or `cancelled`.
    pub outcome: &'static str,
    /// Its last message, for a task that finished: the node and its text.
    pub node: Option<String>,
    pub text: Option<String>,
    /// Why it failed, or who cancelled it.
    pub reason: Option<String>,
    pub spent_micros: Micros,
    pub limit_micros: Micros,
    pub turns: u64,
    pub elapsed_ms: u64,
    /// Where it reports: where its parent posted when it started.
    pub target: Option<String>,
    /// A check's basis, as its line (M5 28a): shown beside its report.
    pub check: Option<String>,
    /// The profile, provider and model the task ran on last (issue 28): a task is a subagent, and
    /// its report names, in the footer's model part, the model that gave it.
    pub ran_on: Option<crate::session::TargetRef>,
    /// The messages the owner joined it with (theseus-slmj1): the parent's
    /// node says its brief was changed by its owner.
    pub joined: u32,
    /// Who sent it the messages it ended without reading (issue 152: its budget, a failure or a cancel ended it first),
    /// by name, one for each message.
    pub unread: Vec<String>,
    /// The budget, in whole dollars, to try it again with, where its own is what stopped it (`one_call::more_for`).
    pub more_usd: Option<u64>,
}

/// [`Report::unread`] of a task whose inbox could not be read.
const UNREADABLE: &str = "?";

/// The META key of the count of messages the owner joined a task with.
pub fn joined_key(task_session: &str) -> String {
    format!("task.joined.{task_session}")
}

/// The META key of a task's expected length (theseus-bh3t.1): a key, not a
/// field of its session record, so no store format.
pub fn expect_key(task_session: &str) -> String {
    format!("task.expect.{task_session}")
}

/// The record that holds a `long` expectation, written in the frame that
/// opens the task; none for a short one, the default.
pub fn expect_record(
    task_session: &str,
    expect: Option<theseus_protocol::task_start::Expect>,
) -> anyhow::Result<Option<NewRecord>> {
    use theseus_protocol::task_start::Expect;
    (expect == Some(Expect::Long))
        .then(|| NewRecord::json(kinds::META, Some(&expect_key(task_session)), &Expect::Long))
        .transpose()
}

/// The META key of a task the owner started to tell nobody (`report_to: board`).
fn board_only_key(task_session: &str) -> String {
    format!("task.board_only.{task_session}")
}

pub fn board_only_record(task_session: &str) -> anyhow::Result<NewRecord> {
    NewRecord::json(kinds::META, Some(&board_only_key(task_session)), &true)
}

/// Whether the owner started this task to tell nobody: its start and its end are on the board alone. If it fails, he is told
/// (issue 163, [`failed_unheard`]).
pub fn is_board_only(store: &crate::store::Store, task_session: &str) -> bool {
    matches!(
        store.get_meta(&board_only_key(task_session)),
        Ok(Some(true))
    )
}

/// The notice that a task which tells nobody has failed, for the frame that ends it; none for any other.
pub fn failed_unheard(
    outbox: &crate::outbox::Outbox,
    store: &crate::store::Store,
    e: &Execution,
    report: &Report,
) -> anyhow::Result<Option<(theseus_kernel::Action, Vec<NewRecord>)>> {
    if report.outcome != "failed" || !is_board_only(store, &e.session_id) {
        return Ok(None);
    }
    let name = report.title.as_deref().unwrap_or("A task");
    let why = report.reason.as_deref().unwrap_or("It did not say why");
    let (why, class) = crate::owner_note::plain_why(why);
    let said = crate::owner_note::note(
        crate::owner_note::Kind::Alert,
        &format!("{name} did not finish"),
        &format!(
            "{}.",
            crate::owner_note::sentence(why).trim_end_matches('.')
        ),
        "You asked for no word of it unless it failed. Its card on the board has the rest: try it again there, or let it go.",
    );
    let text = crate::owner_note::detailed(
        &said,
        &[class.unwrap_or(""), &format!("task {}", report.short)],
    );
    outbox
        .stage_to_operator(Some(&e.session_id), json!({"kind": "notice", "text": text}))
        .map(Some)
}

/// The record that holds the count, written in the frame that ends the task;
/// none for a task the owner did not join.
pub fn joined_record(task_session: &str, n: u32) -> anyhow::Result<Option<NewRecord>> {
    (n > 0)
        .then(|| NewRecord::json(kinds::META, Some(&joined_key(task_session)), &n))
        .transpose()
}

/// Whether a task's turn that would end it parks instead (37b): its
/// execution still holds a pending wake, whose turn continues the task. Only
/// the task's own turns set its wakes; a cancel that takes the last one as
/// the turn ends leaves the kernel to queue it (`wakes::task_unparked`), so
/// it is never left waiting with nothing to wake it. Unreadable, and it ends
/// as before 37b, its wakes dropped by the end's frame.
pub fn parks_on_wake(kernel: &theseus_kernel::Kernel, execution_id: &str) -> bool {
    kernel
        .execution(execution_id)
        .ok()
        .flatten()
        .is_some_and(|e| !e.wakes.is_empty())
}

/// Whether `e` is parked on the owner's hold (`task.pause`): waiting on the
/// far-future due time a held task's turn ends on. Its hold may be gone by
/// now (a resume that raced the park), and then nothing else would wake it.
pub fn parked_on_hold(e: &Execution) -> bool {
    e.state == ExecState::Waiting
        && e.wake
            == Some(theseus_kernel::Wake::DueAt {
                at_ms: theseus_protocol::task_pause::PAUSED_AT_MS,
            })
}

/// What a task that finished with nothing to report says (theseus-mgs4m).
pub const NO_REPORT: &str = "closed with no report";

/// What a task's own `task.close` said, as the report of a task that wrote no
/// message of its own: each piece of evidence it gave, by its note, else its
/// identity. None when it closed nothing (a report's own evidence is not it).
pub fn close_summary(rec: &crate::task_graph::TaskRecord) -> Option<String> {
    let said: Vec<String> = rec
        .evidence
        .iter()
        .filter(|e| e.by != "report")
        .filter_map(|e| {
            let note = e.note.as_deref().map(str::trim).filter(|n| !n.is_empty());
            let identity = e.identity.trim();
            match (note, identity.is_empty()) {
                (Some(n), false) => Some(format!("{n} ({identity})")),
                (Some(n), true) => Some(n.to_string()),
                (None, false) => Some(identity.to_string()),
                (None, true) => None,
            }
        })
        .collect();
    (!said.is_empty()).then(|| said.join("\n"))
}

/// A task's own record, as the report reads its close from.
pub fn close_of(store: &crate::store::Store, session_id: &str) -> Option<String> {
    let rec = crate::task_graph::get(store, &crate::task_graph::of_session(session_id))
        .ok()
        .flatten()?;
    close_summary(&rec)
}

/// The line a turn that a report started shows above its reply (W1), as a
/// wake's turn shows its wake's line.
pub fn woke_line(short: &str) -> String {
    format!("📋 task {short} reported")
}

impl Report {
    /// From the task's execution as it ends, its title, and its last message.
    pub fn new(e: &Execution, title: Option<String>, last: Option<(String, String)>) -> Self {
        let outcome = match e.state {
            ExecState::Complete if theseus_protocol::sent_back(e.ended_reason.as_deref()) => {
                "sent_back"
            }
            ExecState::Complete => "complete",
            ExecState::Cancelled => "cancelled",
            _ => "failed",
        };
        let (node, text) = match (outcome, last) {
            ("complete" | "sent_back", Some((n, t))) => (Some(n), Some(t)),
            _ => (None, None),
        };
        Self {
            task: e.session_id.clone(),
            short: short(&e.session_id),
            execution_id: e.id.clone(),
            title,
            outcome,
            node,
            text,
            reason: (outcome != "complete")
                .then(|| e.ended_reason.clone())
                .flatten(),
            spent_micros: e.budget.spent_micros,
            limit_micros: e.budget.limit_micros,
            turns: e.turns,
            elapsed_ms: e.updated_at_ms.saturating_sub(e.created_at_ms),
            target: None,
            check: None,
            ran_on: None,
            joined: 0,
            unread: Vec::new(),
            more_usd: None,
        }
    }

    /// A task that finished with no message of its own says what its close
    /// said, else that it closed with no report (theseus-mgs4m): never the
    /// word its end is filed under.
    pub fn with_close(mut self, close: Option<String>) -> Self {
        if self.outcome == "complete" && self.text.is_none() {
            self.text = Some(close.unwrap_or_else(|| NO_REPORT.to_string()));
        }
        self
    }

    /// The outbox post: the text by its node, as a reply names its loops'
    /// (§3.16 references, not payloads), and the facts beside it.
    pub fn post_body(&self) -> Value {
        let mut body = json!({
            "kind": "report",
            "task": self.task,
            "short": self.short,
            "execution_id": self.execution_id,
            "title": self.title,
            "outcome": self.outcome,
            "node": self.node,
            "reason": self.reason,
            "spent_usd": micros_to_usd(self.spent_micros),
            "limit_usd": micros_to_usd(self.limit_micros),
            "turns": self.turns,
            "elapsed_ms": self.elapsed_ms,
        });
        if let Some(c) = &self.check {
            body["check"] = json!(c);
        }
        if let Some(m) = self.more_usd.filter(|_| self.outcome == "failed") {
            body["more_usd"] = json!(m);
        }
        if let Some(t) = &self.ran_on {
            body["ran_on"] =
                json!({"profile": t.profile, "provider": t.provider, "model": t.model});
        }
        // Words with no node of their own (`with_close`) ride in the post.
        if let (None, Some(t)) = (&self.node, &self.text) {
            body["text"] = json!(t);
        }
        body
    }

    /// The node the parent's next turn reads.
    pub fn node_text(&self, cuts: &crate::scrub::Cuts) -> String {
        let title = self
            .title
            .as_deref()
            .map(|t| format!(" (\"{t}\")"))
            .unwrap_or_default();
        let turns = narrative::count(self.turns, "turn", "turns");
        let money = format!(
            "{} of its {}",
            narrative::dollars(self.spent_micros),
            narrative::dollars(self.limit_micros)
        );
        let head = match self.outcome {
            "complete" => format!(
                "finished after {turns}, {money}, in {}",
                narrative::duration(self.elapsed_ms)
            ),
            "sent_back" => format!(
                "{}; the review took {turns}, {money}",
                self.reason.as_deref().unwrap_or_default()
            ),
            "cancelled" => format!(
                "{} after {turns}, {money}",
                self.reason.as_deref().unwrap_or("cancelled")
            ),
            _ => format!(
                "failed after {turns}, {money}: {}",
                self.reason.as_deref().unwrap_or("its turn failed")
            ),
        };
        let mut out = format!("[Report from task {}{title}: {head}]", self.short);
        if let Some(c) = &self.check {
            out.push('\n');
            out.push_str(c);
        }
        if let Some(t) = &self.text {
            let (t, _) = crate::toolrun::cap(
                t,
                REPORT_NODE_CHARS,
                |_| format!("the whole message stays in task {}'s session", self.short),
                cuts,
            );
            out.push_str("\n\n");
            out.push_str(&t);
        }
        if self.joined > 0 {
            let n = narrative::count(u64::from(self.joined), "message", "messages");
            out.push_str(&format!("\n\n(you joined: {n})"));
        }
        if self.unread.iter().any(|u| u == UNREADABLE) {
            out.push_str(
                "\n\n(its inbox could not be read: a message sent to it may not have been read)",
            );
        } else if !self.unread.is_empty() {
            let n = narrative::count(self.unread.len() as u64, "message", "messages");
            let mut from = self.unread.clone();
            from.sort();
            from.dedup();
            out.push_str(&format!(
                "\n\n(it ended before it read {n}, from {})",
                from.join(", ")
            ));
        }
        out
    }
}

/// A task's report, read from the store: its execution as it ended, its
/// title, and, when it finished, its last message. None when it is not a task
/// that ended.
pub fn load_report(
    store: &crate::store::Store,
    kernel: &theseus_kernel::Kernel,
    execution_id: &str,
) -> anyhow::Result<Option<Report>> {
    let Some(e) = kernel.execution(execution_id)? else {
        return Ok(None);
    };
    if e.parent.is_none() || !e.state.is_terminal() {
        return Ok(None);
    }
    let rec: Option<SessionRecord> = store.get_session(&e.session_id)?;
    let last = if e.state == ExecState::Complete {
        let nodes = store.session_nodes(&e.session_id)?;
        last_message(nodes.iter().map(|(_, n)| n))
    } else {
        None
    };
    let target = rec.as_ref().and_then(|r| r.task.as_ref()?.target.clone());
    let check = check_line(rec.as_ref());
    let joined = store
        .get_meta::<u32>(&joined_key(&e.session_id))?
        .unwrap_or(0);
    let ran_on = rec.as_ref().and_then(|r| r.last_target.clone());
    // An inbox that cannot be read is said, and never keeps a task that has ended from reporting (issue 152).
    let unread = match crate::task_message::pending(store, &e.session_id) {
        Ok(all) => all.iter().map(|m| m.from_short.clone()).collect(),
        Err(err) => {
            tracing::warn!(error = %format!("{err:#}"), task = %e.session_id, "an ended task's inbox could not be read");
            vec![UNREADABLE.to_string()]
        }
    };
    let title = rec.and_then(|r| r.title);
    let words = |said| crate::improve::in_words(title.as_deref().unwrap_or_default(), said);
    let last = last.map(|(node, said)| (node, words(said)));
    let mut report = Report::new(&e, title, last).with_close(close_of(store, &e.session_id));
    // What would earn a pass goes to whoever mends the work.
    if let Some(more) = crate::task_review::to_pass(store, &e.session_id) {
        report.text = Some(match report.text {
            Some(said) => format!("{said}\n\n{more}"),
            None => more,
        });
    }
    Ok(Some(Report {
        target,
        check,
        ran_on,
        joined,
        unread,
        ..report
    }))
}

/// Whether `n` is a task's brief: the message its parent's session relayed
/// into it, which opens the task's session (`create`).
pub fn is_brief(n: &Node) -> bool {
    matches!(n.body, Body::UserMessage { .. })
        && n.author
            .as_deref()
            .is_some_and(|a| a.starts_with("session:"))
}

/// A task's brief, read from the store: its session's first node, when that
/// is the brief.
pub fn brief(store: &crate::store::Store, task_session: &str) -> anyhow::Result<Option<Node>> {
    Ok(store
        .first_node(task_session)?
        .map(|(_, n)| n)
        .filter(is_brief))
}

/// A session's task, for the questions it asks: a card names it (DD7).
pub fn task_ref(session: &SessionRecord) -> Option<theseus_protocol::TaskRef> {
    session.task.as_ref().map(|_| theseus_protocol::TaskRef {
        task_id: session.session_id.clone(),
        short: short(&session.session_id),
        title: session.title.clone(),
    })
}

/// A task as the protocol shows it (`task.list`, `/tasks`, the web UI).
pub fn info(
    e: &Execution,
    rec: Option<&SessionRecord>,
    pending_confirms: u32,
) -> theseus_protocol::TaskInfo {
    let task_of = rec.and_then(|r| r.task.as_ref());
    theseus_protocol::TaskInfo {
        task_id: e.session_id.clone(),
        short: short(&e.session_id),
        execution_id: e.id.clone(),
        parent_session_id: task_of
            .map(|t| t.parent_session.clone())
            .unwrap_or_default(),
        parent_execution_id: e.parent.clone().unwrap_or_default(),
        title: rec.and_then(|r| r.title.clone()),
        state: e.state.as_str().into(),
        // A task parked on its own wake waits on that, not on input (37b).
        waiting_on: (e.state == ExecState::Waiting)
            .then(|| match &e.wake {
                Some(theseus_kernel::Wake::Input) if !e.wakes.is_empty() => Some("a wake".into()),
                w => w.as_ref().map(wake_word),
            })
            .flatten(),
        spent_usd: micros_to_usd(e.budget.spent_micros),
        limit_usd: micros_to_usd(e.budget.limit_micros),
        cost_usd: rec.map_or(0.0, |r| r.cost_usd),
        turns: e.turns,
        pending_confirms,
        target: task_of.and_then(|t| t.target.clone()),
        ended_reason: e.ended_reason.clone(),
        created_at_ms: e.created_at_ms,
        updated_at_ms: e.updated_at_ms,
        wake_parent: e.wake_parent,
        starts_at_ms: crate::task_start::starts_at(e),
        attention: None,
        arrangement: None,
        check: task_of.and_then(|t| t.check.clone()),
        panel: None,
        started: None,
        shelf: None,
        card: None,
        cleared_at_ms: None,
        depth: 0,
        fan_out: e.helper_of().map(str::to_string),
    }
}

/// A check's line (M5 28a), from its session's record.
fn check_line(rec: Option<&SessionRecord>) -> Option<String> {
    Some(rec?.task.as_ref()?.check.as_ref()?.line())
}

/// A task's arrangement, as its surfaces show it: read from its node, which
/// its session record names (M5 27). None for a task from before it.
pub fn arrangement_of(
    store: &crate::store::Store,
    rec: Option<&SessionRecord>,
) -> Option<theseus_protocol::TaskArrangement> {
    let id = rec?.task.as_ref()?.arrangement.as_deref()?;
    let (_, node) = store.get_node(id).ok()??;
    crate::arrangement::info(&node)
}

fn wake_word(w: &theseus_kernel::Wake) -> String {
    use theseus_kernel::Wake;
    match w {
        Wake::DueAt { .. } => "a due time",
        Wake::Actions { .. } => "a job",
        Wake::Execution { .. } => "another execution",
        Wake::Confirm { .. } => "an approval",
        Wake::Input => "input",
        Wake::Budget { .. } => "the budget",
    }
    .into()
}

/// No task, or more than one, answers to a name; the message says which.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct NoSuchTask(pub String);

/// The task a person means by `name`: its session's, execution's or task
/// record's id, or the end of one (`a1b2c3`, `…a1b2c3`), when exactly one task matches.
pub fn resolve<'a>(tasks: &'a [Execution], name: &str) -> Result<&'a Execution, String> {
    let n = crate::task_graph::bare(name);
    if n.len() < 4 {
        return Err(format!(
            "`{name}` is too short to name a task: give at least four characters of its id"
        ));
    }
    let exact: Vec<&Execution> = tasks
        .iter()
        .filter(|e| {
            e.session_id == n || e.id == n || crate::task_graph::of_session(&e.session_id) == n
        })
        .collect();
    if let [one] = exact.as_slice() {
        return Ok(one);
    }
    let ends: Vec<&Execution> = tasks
        .iter()
        .filter(|e| {
            e.session_id.ends_with(n)
                || e.id.ends_with(n)
                || crate::task_graph::of_session(&e.session_id).ends_with(n)
        })
        .collect();
    match ends.as_slice() {
        [one] => Ok(one),
        [] => Err(format!("no task is named `{name}`")),
        many => Err(format!(
            "`{name}` names {} tasks ({}): give more of its id",
            many.len(),
            many.iter()
                .map(|e| short(&e.session_id))
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

/// The report of a task a cancel ended, for the cancel's frame: its posts, staged where the task
/// reports, and the posts themselves for `posted` once the frame is written. Nothing for an execution
/// that is not a task, or a task that reports nowhere. For a task a turn handed to a profile
/// (`profile.run`) it is also the subagent's message that says in the conversation that the agent's
/// work was cancelled, marked so, once: the cancel's frame is the only one that speaks for it (a turn
/// that ends after a cancel writes no report frame). Where the task's own report would go to that same
/// place, the one message stands for both.
pub fn cancelled_reports(
    outbox: &crate::outbox::Outbox,
    store: &crate::store::Store,
    e: &Execution,
) -> anyhow::Result<(Vec<NewRecord>, Vec<theseus_kernel::Action>)> {
    if e.parent.is_none() {
        return Ok((vec![], vec![]));
    }
    // A routine's run that is stopped or blocked is told by its routine
    // (theseus-52tut), not by a report.
    if crate::routine::watch::is_run(store, &e.session_id) {
        return Ok((vec![], vec![]));
    }
    let rec: Option<SessionRecord> = store.get_session(&e.session_id)?;
    let target = rec.as_ref().and_then(|r| r.task.as_ref()?.target.clone());
    let check = check_line(rec.as_ref());
    // The model it was opened on gave it nothing when no turn of its own ran: name none.
    let ran_on = rec
        .as_ref()
        .and_then(|r| r.last_target.clone())
        .filter(|_| e.turns > 0);
    let report = Report {
        check,
        ran_on,
        ..Report::new(e, rec.and_then(|r| r.title), None)
    };
    let (mut records, mut posts) = (vec![], vec![]);
    let spoke = crate::profile_tool::run::speak(outbox, store, e, &report)?;
    let same_place = spoke
        .as_ref()
        .is_some_and(|s| target.as_deref() == Some(s.place.as_str()));
    if let Some(s) = spoke {
        records.extend(s.records);
        posts.push(s.post);
    }
    if let (Some(target), false) = (target, same_place) {
        let (post, more) = outbox.stage(&e.session_id, &e.id, &target, report.post_body())?;
        records.extend(more);
        posts.push(post);
    }
    Ok((records, posts))
}

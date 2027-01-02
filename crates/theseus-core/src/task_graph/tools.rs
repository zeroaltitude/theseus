//! The task tools (39a, §3.24's `task` family): `task.update`, `task.split`,
//! and `task.close` beside `task.create` (`task.rs`), which records a plan
//! item without `brief` (`create_item`). The harness runs each, under the
//! task's lock: it reads the record, compares the version the call names,
//! and writes the new record in the frame that settles the call, so the
//! record and the call's result land together or not at all.
//!
//! The three layers (§3.5: "so the agent cannot redefine success"):
//! - **Layer 2, the plan** (title, children, deps, owner): applies at once.
//! - **Layer 3, evidence**: each entry is a node and its identity, and
//!   `task.close` only appends.
//! - **Layer 1, the objective and acceptance, and abandoning**: the owner's
//!   on the owner's tasks (`TaskRecord::is_owners`: a task session opened
//!   with a brief, and every record from before theseus-ext.10). There the
//!   call's plan names the authority (`Plan::authority`), so the gate makes it
//!   wait at every posture, as the floor does (abandoning alone follows
//!   `task.close` when the operator set it to `notify`: a notice, not an ask). Asked, its proposal is written
//!   on the record (`proposed`, `task.change_proposed`); the operator's yes
//!   runs the call, which applies it in one frame (`task.change_accepted`),
//!   and a no clears it and leaves the task (`declined`,
//!   `task.change_declined`), as an expiry does (`task.change_expired`)
//!   and a cancel of the asking run (`withdrawn`, `task.updated`).
//!   Who may answer is who may answer any call: the owner, from a private
//!   place (`judge_act`), and the CLI refuses inside a job. On a task whose
//!   layer 1 the model wrote (a plan item, a split's child), the harness drops
//!   the authority before the gate decides (`authority_for`), so the call runs
//!   at its tool's own posture, and the change applies at once, versioned as
//!   any edit (`task.updated`, `task.closed`).

use serde::Deserialize;
use serde_json::{json, Value};
use theseus_store::{kinds, NewRecord};
use theseus_tools::{parse, Backend, Plan, Retry, Tool, ToolClass, ToolCtx};

use super::{
    check, get, written, NewTask, TaskEvidence, TaskOrigin, TaskProposal, TaskRecord, TaskState,
};
use crate::fact::task_graph::{self as facts, Change};
use crate::project::planned::{planned, whose_by_record, Whose};
use crate::project::{acts, asked};
use crate::store::SessionLock;
use crate::toolrun::TurnCtx;

pub const UPDATE: &str = "task.update";
pub const SPLIT: &str = "task.split";
pub const CLOSE: &str = "task.close";
/// The tools this module and `lease.rs` add, for the template's
/// `[policy.tools]` list.
pub const NAMES: [&str; 4] = [UPDATE, SPLIT, CLOSE, super::lease::CLAIM];

/// The most children one split makes, and the longest title.
pub const MAX_SPLIT: usize = 12;
pub const MAX_TITLE: usize = 200;
/// The most evidence one close appends.
pub const MAX_EVIDENCE: usize = 20;

/// The kinds of change `task.update` offers: any of them, with an empty patch, adds his newest message.
const ADDS_HIS: [&str; 3] = ["narrows", "widens", "replaces"];

/// Whether the harness runs `name` here.
pub fn is_edit(name: &str) -> bool {
    NAMES.contains(&name)
}

#[derive(Debug, Default, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Patch {
    #[serde(default)]
    pub(crate) title: Option<String>,
    #[serde(default)]
    pub(crate) deps: Option<Vec<String>>,
    #[serde(default)]
    pub(crate) owner: Option<String>,
    #[serde(default)]
    pub(crate) objective: Option<String>,
    #[serde(default)]
    pub(crate) acceptance: Option<Vec<String>>,
    /// A milestone's or project's date, in `wake.at`'s words; `none` clears
    /// it (theseus-n5ui2).
    #[serde(default)]
    pub(crate) due: Option<String>,
    /// A running task's budget in dollars, raised or lowered (issue 90;
    /// `budget.rs`). It changes alone.
    #[serde(default)]
    pub(crate) budget_usd: Option<f64>,
    /// Where it goes: a project, a milestone, a task, or `inbox` (issue 157).
    #[serde(default)]
    pub(crate) parent: Option<String>,
    /// Said by the run of a task that is Theseus's, of that task: what only the owner can give (issue 167).
    #[serde(default)]
    pub(crate) needs: Option<String>,
    /// A task that ended is open again (issue 157).
    #[serde(default)]
    pub(crate) reopen: Option<bool>,
    /// What it has beside its record (`project/more.rs`): `first`, `normal`, `later` or `none`; when it may begin; notes;
    /// links.
    #[serde(default)]
    pub(crate) priority: Option<String>,
    #[serde(default)]
    pub(crate) start: Option<String>,
    #[serde(default)]
    pub(crate) notes: Option<String>,
    #[serde(default)]
    pub(crate) links: Option<Vec<LinkIn>>,
    /// What Theseus does about it, in the owner's words: `keep`, `remind`, `look`; or `pause`, `resume`. And when it reminds.
    #[serde(default)]
    pub(crate) help: Option<String>,
    #[serde(default)]
    pub(crate) remind: Option<String>,
    /// Where it stands in the owner's order: right before or after another task.
    #[serde(default)]
    pub(crate) before: Option<String>,
    #[serde(default)]
    pub(crate) after: Option<String>,
}

/// A link as a call says it: an address, and after a space what it is called; or the two by name.
#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(untagged)]
pub(crate) enum LinkIn {
    Words(String),
    Link(theseus_protocol::plan::PlanLink),
}

impl From<LinkIn> for theseus_protocol::plan::PlanLink {
    fn from(l: LinkIn) -> Self {
        let words = match l {
            LinkIn::Words(w) => w,
            LinkIn::Link(l) => return l,
        };
        let (url, title) =
            (words.trim().split_once(char::is_whitespace)).unwrap_or((words.trim(), ""));
        Self {
            url: url.into(),
            title: Some(title.trim().to_string()).filter(|t| !t.is_empty()),
        }
    }
}

impl Patch {
    /// The layer-1 fields it changes, as a card names them.
    pub(crate) fn layer1(&self) -> Option<&'static str> {
        match (self.objective.is_some(), self.acceptance.is_some()) {
            (true, true) => Some("objective and acceptance"),
            (true, false) => Some("objective"),
            (false, true) => Some("acceptance"),
            (false, false) => None,
        }
    }

    /// Whether it says anything that is kept beside a planned task's record.
    pub(crate) fn beside(&self) -> bool {
        self.priority.is_some()
            || self.start.is_some()
            || self.notes.is_some()
            || self.links.is_some()
            || self.help.is_some()
            || self.remind.is_some()
            || self.before.is_some()
            || self.after.is_some()
    }

    fn is_empty(&self) -> bool {
        self.title.is_none()
            && self.deps.is_none()
            && self.owner.is_none()
            && self.due.is_none()
            && self.budget_usd.is_none()
            && self.parent.is_none()
            && self.reopen.is_none()
            && self.needs.is_none()
            && !self.beside()
            && self.layer1().is_none()
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct UpdateIn {
    pub(crate) id: String,
    pub(crate) version: u64,
    pub(crate) patch: Patch,
    /// Read and ignored: the harness knows which message is his newest, and a model is never shown its id.
    #[serde(default, rename = "said")]
    _said: Option<Value>,
    /// What the change does to his objective, as the model labels it. With an empty patch it says that his newest message
    /// is to be added; which kind that is, the judgment of the message says (`words.rs`).
    #[serde(default)]
    pub(crate) kind: Option<super::words::Kind>,
}

impl UpdateIn {
    /// The call as `words` reads it, asked in his message `said`.
    fn ask<'a>(&'a self, said: Option<&'a str>) -> super::words::Ask<'a> {
        super::words::Ask {
            named: &self.id,
            version: self.version,
            said,
            kind: self.kind,
            objective: self.patch.objective.as_deref(),
            acceptance: self.patch.acceptance.as_deref(),
            more: Patch {
                objective: None,
                acceptance: None,
                ..self.patch.clone()
            } != Patch::default(),
        }
    }
}

/// A `task.update` that says its kind and leaves its patch empty, as it runs: the harness writes the objective, as it
/// stands, with his newest message after it. A model is shown neither whole for certain, and can add no word of its own.
/// None for any other call, and where there is no such task or message (the empty patch is refused).
///
/// A kind is still asked for: a patch left empty by mistake is refused, as it was, and never adds what he said last.
pub fn in_his_words(
    tc: &TurnCtx<'_>,
    call: &crate::provider::ToolUse,
) -> Option<crate::provider::ToolUse> {
    use super::words::Evidence as _;
    let patch = call.input.get("patch").and_then(Value::as_object)?;
    if !ADDS_HIS.iter().any(|k| call.input["kind"] == *k) || !patch.is_empty() {
        return None;
    }
    let ev = super::words::Records::of(tc);
    let his = ev
        .text(&ev.said()?)
        .ok()?
        .filter(|t| !t.trim().is_empty())?;
    let all = nameable(tc).ok()?;
    let rec = super::resolve(&all, call.input["id"].as_str()?).ok()?;
    let mut call = call.clone();
    call.input["patch"]["objective"] = json!(super::words::with_his(&rec.objective, &his));
    Some(call)
}

/// Whether a `task.update` on the owner's task applies without a card, in
/// his own current words (`words.rs`); why not otherwise. Read again under
/// the task's lock when the call runs.
pub fn by_words(tc: &TurnCtx<'_>, input: &Value) -> Result<super::words::Kind, super::words::Why> {
    with_words(tc, input, |ev, rec, ask| {
        super::words::applies(ev, rec, ask)
    })
}

/// The task a `task.update` names and his message that asks it, when Jev's reading of the message could let it apply
/// without a card (`words::could`); nothing is asked of any other call.
pub(super) fn could_by_words(tc: &TurnCtx<'_>, input: &Value) -> Option<(String, String)> {
    let could = |ev: &super::words::Records<'_>, rec: &TaskRecord, ask: &super::words::Ask<'_>| {
        super::words::could(ev, rec, ask).map(|said| (rec.id.clone(), said.to_string()))
    };
    with_words(tc, input, could).ok()
}

fn with_words<T>(
    tc: &TurnCtx<'_>,
    input: &Value,
    f: impl FnOnce(
        &super::words::Records<'_>,
        &TaskRecord,
        &super::words::Ask<'_>,
    ) -> Result<T, super::words::Why>,
) -> Result<T, super::words::Why> {
    use super::words::Why;
    let i = update_in(input).map_err(|_| Why::NoWords)?;
    if i.kind.is_none() {
        return Err(Why::NoWords);
    }
    let all = super::all(tc.store).map_err(|_| Why::NotOneTask)?;
    let rec = super::resolve(&all, &i.id).map_err(|_| Why::NotOneTask)?;
    let ev = super::words::Records::of(tc);
    let said = ev.said();
    f(&ev, rec, &i.ask(said.as_deref()))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SplitIn {
    pub(crate) id: String,
    pub(crate) version: u64,
    pub(crate) into: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Outcome {
    Done,
    Abandoned,
    /// Said by the run of a task that is Theseus's, of that task: what done means does not hold (issue 167).
    Failed,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct EvidenceIn {
    pub(crate) identity: String,
    #[serde(default)]
    pub(crate) node: Option<String>,
    #[serde(default)]
    pub(crate) note: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CloseIn {
    pub(crate) id: String,
    pub(crate) version: u64,
    pub(crate) outcome: Outcome,
    #[serde(default)]
    pub(crate) evidence: Vec<EvidenceIn>,
    /// Of a project: where its open tasks go.
    #[serde(default)]
    pub(crate) open: Option<theseus_protocol::plan::OpenGoes>,
}

fn title_ok(t: &str) -> Result<(), String> {
    let n = t.trim().chars().count();
    if n == 0 {
        return Err("a title is empty: say what the task is".into());
    }
    if n > MAX_TITLE {
        return Err(format!(
            "a title is {n} characters, over the {MAX_TITLE} a task takes"
        ));
    }
    Ok(())
}

pub(crate) fn update_in(input: &Value) -> Result<UpdateIn, String> {
    let i: UpdateIn = parse(input)?;
    if i.patch.is_empty() && i.kind.is_some_and(|k| ADDS_HIS.contains(&k.as_str())) {
        return Err(
            "nothing was added: no task has that id here, or this turn read no words of the operator's, or one more \
             of theirs waits. Name the task by its whole id, or give the new `objective`, which waits for their yes"
                .into(),
        );
    }
    if i.patch.is_empty() {
        return Err(
            "the patch changes nothing: give title, deps, owner, objective, acceptance, or \
             budget_usd"
                .into(),
        );
    }
    if i.patch.budget_usd.is_some() {
        super::budget::read_in(input)?;
    }
    if let Some(t) = &i.patch.title {
        title_ok(t)?;
    }
    if i.patch
        .owner
        .as_deref()
        .is_some_and(|o| o.trim().is_empty() || o.len() > 64)
    {
        return Err("owner is `agent` or a principal's name, up to 64 characters".into());
    }
    Ok(i)
}

pub(crate) fn split_in(input: &Value) -> Result<SplitIn, String> {
    let i: SplitIn = parse(input)?;
    if i.into.is_empty() || i.into.len() > MAX_SPLIT {
        return Err(format!("`into` names 1 to {MAX_SPLIT} children's titles"));
    }
    for t in &i.into {
        title_ok(t)?;
    }
    Ok(i)
}

pub(crate) fn close_in(input: &Value) -> Result<CloseIn, String> {
    let i: CloseIn = parse(input)?;
    if (i.evidence.iter()).any(|e| crate::project::planned::is_reserved(&e.identity)) {
        return Err("evidence is named for what shows it, such as commit:<sha>".into());
    }
    if i.outcome == Outcome::Done && i.evidence.is_empty() {
        return Err(
            "closing a task `done` takes its evidence: at least one entry, each an \
                    identity (a commit, a job id, a snapshot id, or a file or page that shows it) \
                    and, if you have it, its node: `evidence`: [{\"identity\": \"commit:<sha>\"}]"
                .into(),
        );
    }
    if i.evidence.len() > MAX_EVIDENCE {
        return Err(format!("at most {MAX_EVIDENCE} pieces of evidence a close"));
    }
    if i.evidence
        .iter()
        .any(|e| e.identity.trim().is_empty() || e.identity.len() > 300)
    {
        return Err("each piece of evidence has an identity of 1 to 300 characters".into());
    }
    Ok(i)
}

/// What shows that a step ended: the call that ticked it, by its place in the plan.
pub(crate) fn shown_by_step(
    tc: &TurnCtx<'_>,
    state: theseus_protocol::modes::PlanState,
    index: usize,
) -> TaskEvidence {
    let note = match state {
        theseus_protocol::modes::PlanState::Done => "marked done with plan_step",
        _ => "skipped with plan_step",
    };
    TaskEvidence {
        node: None,
        identity: format!("plan_step:{index}"),
        note: Some(note.into()),
        by: tc.session_id.into(),
        at_ms: theseus_protocol::now_unix_ms(),
    }
}

/// What the gate's card says of a layer-1 call: the change, before and
/// after, as far as the input says it.
pub(crate) fn authority_of(name: &str, input: &Value) -> Option<String> {
    match name {
        UPDATE => {
            let i = update_in(input).ok()?;
            let what = i.patch.layer1()?;
            let mut s = format!(
                "changing task {}'s {what} is the operator's to accept",
                i.id
            );
            if let Some(o) = &i.patch.objective {
                s.push_str(&format!("; objective after: \"{o}\""));
            }
            if let Some(a) = &i.patch.acceptance {
                s.push_str(&format!("; acceptance after: \"{}\"", a.join("\"; \"")));
            }
            Some(s)
        }
        CLOSE => {
            let i = close_in(input).ok()?;
            (i.outcome == Outcome::Abandoned).then(|| {
                format!(
                    "abandoning task {} is the operator's to accept (abandoning is not completing)",
                    i.id
                )
            })
        }
        _ => None,
    }
}

/// What a layer-1 call changes, for its question (39b): the task it names,
/// its title, the field, and the field before (the record as it is) and
/// after (the call's input), or abandoning it. None for any other call, or a
/// task the call does not name.
pub fn change_of(
    store: &crate::store::Store,
    name: &str,
    input: &Value,
) -> Option<theseus_protocol::tasks::TaskChange> {
    if name == UPDATE && super::budget::is_budget(input) {
        return super::budget::change_of(store, input);
    }
    authority_of(name, input)?;
    let id = input.get("id")?.as_str()?;
    let all = super::all(store).ok()?;
    let t = super::resolve(&all, id).ok()?;
    if planned(&all, t) {
        return None;
    }
    let lines = |a: &[String]| a.join("; ");
    let (field, before, after) = match name {
        CLOSE => (
            "abandon".to_string(),
            t.state.as_str().to_string(),
            TaskState::Abandoned.as_str().to_string(),
        ),
        _ => {
            let i = update_in(input).ok()?;
            let field = i.patch.layer1()?.to_string();
            let mut before = Vec::new();
            let mut after = Vec::new();
            if let Some(o) = &i.patch.objective {
                before.push(t.objective.clone());
                after.push(o.clone());
            }
            if let Some(a) = &i.patch.acceptance {
                before.push(lines(&t.acceptance));
                after.push(lines(a));
            }
            (field, before.join(" / "), after.join(" / "))
        }
    };
    Some(theseus_protocol::tasks::TaskChange {
        task: t.id.clone(),
        title: t.title.clone(),
        field,
        before,
        after,
    })
}

/// The task a layer-1 call names, when it is the owner's: the one whose
/// change waits for the operator. None for any other call, a plan item or a
/// split's child, or a task the call does not name (its run refuses it).
fn owners_target(store: &crate::store::Store, name: &str, input: &Value) -> Option<TaskRecord> {
    authority_of(name, input)?;
    let id = input.get("id")?.as_str()?;
    let all = super::all(store).ok()?;
    let t = super::resolve(&all, id).ok()?;
    waits_for_him(&all, t).then(|| t.clone())
}

/// Whether what `t` is for is his to change first: a run of his, and one from before a record said who worded it. What hangs
/// in his plan is changed at once, and he is told.
pub(crate) fn waits_for_him(all: &[TaskRecord], t: &TaskRecord) -> bool {
    t.is_owners() && !planned(all, t)
}

/// Whether a layer-1 call waits for the operator: it names one of the
/// owner's tasks, or a task that cannot be read (the safe side).
fn waits(store: &crate::store::Store, name: &str, input: &Value) -> bool {
    if authority_of(name, input).is_none() {
        return false;
    }
    let Some(id) = input.get("id").and_then(Value::as_str) else {
        return true;
    };
    match super::all(store) {
        Ok(all) => super::resolve(&all, id).map_or(true, |t| waits_for_him(&all, t)),
        Err(_) => true,
    }
}

/// The harness's word on a task call's plan, before the gate decides
/// (theseus-ext.10): a layer-1 change to a task the model wrote applies at
/// once, so its plan names no authority and the call runs at its tool's own
/// posture. The owner's tasks keep it.
pub fn authority_for(
    tc: &TurnCtx<'_>,
    name: &str,
    input: &Value,
    plan: Plan,
    abandon_follows_posture: bool,
) -> Plan {
    let mut plan = plan;
    // A budget change (issue 90) is the owner's, on his yes at the card (`budget.rs`). It is no
    // layer-1 change, so none of the rules below read it.
    if name == UPDATE && super::budget::is_budget(input) {
        return plan;
    }
    // The operator set `task.close` below approve: abandoning then follows it,
    // a notice, not a hard-coded ask. Objective and acceptance still ask.
    if name == CLOSE && abandon_follows_posture {
        plan.authority = None;
        return plan;
    }
    // A routine's creation always waits (theseus-pvm5c), and a command watch
    // asks the owner once at its creation (theseus-f2r2b): neither is a task
    // call, so this is not the place that clears their question; layer 1 only
    // guards the owner's tasks. A question for the owner (`owner_ask`, theseus-j7cje)
    // always waits for the owner too.
    let own = name == crate::routine_tool::CREATE
        || name == crate::watch_tool::WATCH
        || name == crate::ask::OWNER_ASK;
    // Only a task edit's authority is conditional; another tool that names one
    // (`thread.split`, and task.create's plan naming a project's review
    // routine, theseus-n5ui2) always waits for the owner.
    if plan.authority.is_some() && !own && is_edit(name) && !waits(tc.store, name, input) {
        plan.authority = None;
    }
    // The owner's own newest message, added whole to the task it is about,
    // needs no card: an independent judgment says it is (issues 44 and 176).
    if plan.authority.is_some() && name == UPDATE && by_words(tc, input).is_ok() {
        plan.authority = None;
    }
    plan
}

fn id_schema() -> Value {
    json!({"type": "string", "description": "The task's id (tsk_…)."})
}

fn version_schema() -> Value {
    json!({"type": "integer", "minimum": 1, "description": "The version you read (v7)."})
}

/// `task.update`.
pub struct TaskUpdate;

impl Tool for TaskUpdate {
    fn name(&self) -> &'static str {
        UPDATE
    }

    fn description(&self) -> &'static str {
        "Edit a task. Name the `version` you read; a stale one is refused. A change applies at once, and \
         the operator is told, with Undo: do what they ask, or what helps; ask first only when it is unclear which task is meant. On a run marked \"the operator's objective\", \
         `objective` and `acceptance` wait for the operator's yes, with the change's `kind`. When their newest message is \
         itself the change, leave `patch` empty and say its `kind`: the message is added to the objective as they \
         wrote it, with no yes where it is surely about that task. `budget_usd` raises or lowers a running task's budget, alone in \
         the patch."
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "id": id_schema(),
                "version": version_schema(),
                "patch": {
                    "type": "object",
                    "properties": {
                        "title": {"type": "string"},
                        "deps": {"type": "array", "items": {"type": "string"}, "description": "The tasks it waits on, replacing the list."},
                        "owner": {"type": "string", "description": "`owner` (theirs to do), `theseus`, or, as they say, a running task or panel by its name."},
                        "needs": {"type": "string", "description": "From its own run: what only the operator can give."},
                        "due": {"type": "string", "description": "A date (`2026-11-03`, `fri 09:00`, `in 3d`), or `none`."},
                        "parent": {"type": "string", "description": "Move it under this id, or to `inbox`."},
                        "reopen": {"type": "boolean"},
                        "priority": {"enum": ["first", "normal", "later", "none"]},
                        "start": {"type": "string", "description": "Not before; as `due`."},
                        "help": {"enum": ["keep", "remind", "look", "pause", "resume"], "description": "About theirs, as they say."},
                        "remind": {"type": "string"},
                        "notes": {"type": "string"},
                        "links": {"type": "array", "items": {"type": "string"}, "description": "An address each, then its title. Replaces the list."},
                        "before": {"type": "string", "description": "In their order, right before this task; or `after` it."},
                        "after": {"type": "string"},
                        "budget_usd": {"type": "number", "exclusiveMinimum": 0, "description": "In dollars. It asks the owner at a card."},
                        "objective": {"type": "string"},
                        "acceptance": {"type": "array", "items": {"type": "string"}, "description": "One line each."}
                    },
                    "additionalProperties": false
                },
                "kind": {"type": "string", "enum": ADDS_HIS}
            },
            "required": ["id", "version", "patch"],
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
        // The record and the call's result are one frame.
        Retry::SafeToRepeat
    }

    fn plan(&self, input: &Value, _ctx: &ToolCtx) -> Result<Plan, String> {
        let i = update_in(input)?;
        let mut fields: Vec<&str> = Vec::new();
        for (f, on) in [
            ("title", i.patch.title.is_some()),
            ("deps", i.patch.deps.is_some()),
            ("owner", i.patch.owner.is_some()),
            ("due", i.patch.due.is_some()),
            ("parent", i.patch.parent.is_some()),
            ("reopen", i.patch.reopen.is_some()),
            ("priority", i.patch.priority.is_some()),
            ("start", i.patch.start.is_some()),
            ("help", i.patch.help.is_some()),
            ("remind", i.patch.remind.is_some()),
            ("notes", i.patch.notes.is_some()),
            ("links", i.patch.links.is_some()),
            ("order", i.patch.before.is_some() || i.patch.after.is_some()),
            ("budget_usd", i.patch.budget_usd.is_some()),
            ("objective", i.patch.objective.is_some()),
            ("acceptance", i.patch.acceptance.is_some()),
        ] {
            if on {
                fields.push(f);
            }
        }
        Ok(Plan {
            summary: format!(
                "update task {} (v{}): {}",
                i.id,
                i.version,
                fields.join(", ")
            ),
            authority: authority_of(UPDATE, input).or_else(|| super::budget::authority_of(input)),
            ..Default::default()
        })
    }
}

/// `task.split`.
pub struct TaskSplit;

impl Tool for TaskSplit {
    fn name(&self) -> &'static str {
        SPLIT
    }

    fn description(&self) -> &'static str {
        "Split a task into children, one per title in `into`, under it in the task graph. Name \
         the `version` you read; a stale one is refused with the task as it is now."
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "id": id_schema(),
                "version": version_schema(),
                "into": {"type": "array", "minItems": 1, "maxItems": MAX_SPLIT, "items": {"type": "string"}, "description": "The children's titles."}
            },
            "required": ["id", "version", "into"],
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
        Retry::SafeToRepeat
    }

    fn plan(&self, input: &Value, _ctx: &ToolCtx) -> Result<Plan, String> {
        let i = split_in(input)?;
        Ok(Plan {
            summary: format!("split task {} (v{}) into {}", i.id, i.version, i.into.len()),
            ..Default::default()
        })
    }
}

/// `task.close`.
pub struct TaskClose;

impl Tool for TaskClose {
    fn name(&self) -> &'static str {
        CLOSE
    }

    fn description(&self) -> &'static str {
        "Close a task: `done` with its evidence, or `abandoned`. The operator is told of one in a \
         project or the Inbox, with Undo; before you close a project, or drop many, ask in words \
         what ends and where a project's open tasks go. Abandoning a run marked \"the operator's \
         objective\" waits for their yes unless they set closing to notify. Name the `version` \
         you read; a stale one is refused with the task as it is now."
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "id": id_schema(),
                "version": version_schema(),
                "outcome": {"type": "string", "enum": ["done", "abandoned", "failed"]},
                "open": {"type": "string", "enum": ["inbox", "drop"], "description": "A project's open tasks go here."},
                "evidence": {
                    "type": "array",
                    "maxItems": MAX_EVIDENCE,
                    "description": "What shows it: `done` takes at least one entry, any other outcome may give [].",
                    "items": {
                        "type": "object",
                        "properties": {
                            "identity": {"type": "string", "description": "commit:<sha>, job:<id>, snapshot:<id>, or what identifies it, such as a file or a page."},
                            "node": {"type": "string", "description": "The node that shows it, if you have its id."},
                            "note": {"type": "string"}
                        },
                        "required": ["identity"],
                        "additionalProperties": false
                    }
                }
            },
            // Asked of every close, though only `done` is refused without it (`close_in`): a schema that calls it
            // optional invites a `done` that names none, and a tool listed in brief keeps this and not the words.
            "required": ["id", "version", "outcome", "evidence"],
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
        Retry::SafeToRepeat
    }

    fn plan(&self, input: &Value, _ctx: &ToolCtx) -> Result<Plan, String> {
        let i = close_in(input)?;
        let how = match i.outcome {
            Outcome::Done => "done",
            Outcome::Abandoned => "abandoned",
            Outcome::Failed => "failed",
        };
        Ok(Plan {
            summary: format!(
                "close task {} (v{}) {how}, with {} piece(s) of evidence",
                i.id,
                i.version,
                i.evidence.len()
            ),
            authority: authority_of(CLOSE, input),
            ..Default::default()
        })
    }
}

/// What an edit did: the call's result, the records its frame writes (the
/// task records and their rows), the changes to announce once that frame is
/// written, and the locks held until then.
pub struct Done<'a> {
    pub text: String,
    pub meta: Value,
    pub records: Vec<NewRecord>,
    pub changes: Vec<(&'static str, Change)>,
    pub locks: Vec<SessionLock<'a>>,
    /// Posts staged in its frame, sent once it is written.
    pub posts: Vec<theseus_kernel::Action>,
}

impl Default for Done<'_> {
    fn default() -> Self {
        Self {
            text: String::new(),
            meta: Value::Null,
            records: vec![],
            changes: vec![],
            locks: vec![],
            posts: vec![],
        }
    }
}

impl<'a> Done<'a> {
    /// Keep what `d` writes and announces, and hand back its result.
    pub fn take(&mut self, mut d: Done<'a>) -> (String, Value) {
        self.records.append(&mut d.records);
        self.changes.append(&mut d.changes);
        self.locks.append(&mut d.locks);
        self.posts.append(&mut d.posts);
        (d.text, d.meta)
    }

    /// A changed or a new record and its row. **Not one that is the owner's**: those are changed by the one rule
    /// (`project::acts::write`), and a tool that came here with one has gone round it.
    /// (`waits_for_him`: a change he said yes to himself needs no telling.)
    pub(crate) fn row(
        &mut self,
        tc: &TurnCtx<'_>,
        verb: &'static str,
        c: Change,
    ) -> Result<(), String> {
        let all = super::all(tc.store).map_err(|e| format!("{e:#}"))?;
        // As it stood before this change: what the change itself puts in it says nothing of whose it was.
        let was = (all.iter()).find(|t| c.from.is_some() && t.id == c.task.id);
        let his = |t: &TaskRecord| !waits_for_him(&all, t) && asked::is_act(tc, &all, t);
        if planned(&all, &c.task) || was.is_some_and(his) {
            return Err(format!(
                "task {} is the owner's, and is changed only by an act he is told of",
                c.task.id
            ));
        }
        self.work(tc, verb, c)
    }

    /// `row`, for who works on a task, whosever it is: a claim, and that it has begun. Nothing of what is planned is in it.
    pub(crate) fn work(
        &mut self,
        tc: &TurnCtx<'_>,
        verb: &'static str,
        c: Change,
    ) -> Result<(), String> {
        self.records
            .push(written(tc.store, &c.task).map_err(|e| format!("{e:#}"))?);
        self.records
            .push(facts::row_of(&tc.rec(), verb, &c).map_err(|e| format!("{e:#}"))?);
        self.changes.push((verb, c));
        Ok(())
    }
}

/// Announce what an edit did, once its frame is written.
pub fn announce(tc: &TurnCtx<'_>, changes: &[(&'static str, Change)]) {
    for (verb, c) in changes {
        facts::announce(&tc.rec(), verb, c);
    }
}

pub(crate) fn change(
    tc: &TurnCtx<'_>,
    task: &TaskRecord,
    from: Option<u64>,
    detail: Value,
) -> Change {
    Change {
        session_id: tc.session_id.into(),
        task: task.clone(),
        from,
        detail,
    }
}

/// The tasks a call may name: in a place that others read, not what the owner plans, so that a name, a part of an id
/// or a refusal tells nothing of it.
pub(crate) fn nameable(tc: &TurnCtx<'_>) -> Result<Vec<TaskRecord>, String> {
    let all = super::all(tc.store).map_err(|e| format!("{e:#}"))?;
    Ok(match tc.class {
        crate::places::PlaceClass::Private => all,
        crate::places::PlaceClass::Shared => crate::project::planned::unplanned(all),
    })
}

/// Lock a task and read it, or say why not.
pub(super) fn locked<'a>(
    tc: &TurnCtx<'a>,
    id: &str,
) -> Result<(SessionLock<'a>, TaskRecord), String> {
    let all = nameable(tc)?;
    let id = super::resolve(&all, id)?.id.clone();
    let lock = tc.store.lock_task(&id);
    let rec = get(tc.store, &id)
        .map_err(|e| format!("{e:#}"))?
        .ok_or_else(|| format!("no task is named `{id}`"))?;
    Ok((lock, rec))
}

/// The compare of compare-and-swap, with its refusal recorded.
pub(crate) fn cas(tc: &TurnCtx<'_>, rec: &TaskRecord, version: u64) -> Result<(), String> {
    check(rec, version).map_err(|stale| {
        facts::record(
            &tc.rec(),
            "stale_refused",
            &change(tc, &stale.now, None, json!({"named": stale.named})),
        );
        stale.message()
    })
}

/// Run one edit (the harness's side). `approved`: the operator approved the
/// call, which a layer-1 change needs; `said_yes`: it was really asked and
/// answered (an abandon that only follows a notify posture is approved, not
/// asked). `lease_ms`: a claim's lease, which
/// the holder's edit renews (39b).
pub fn run<'a>(
    tc: &TurnCtx<'a>,
    name: &str,
    input: &Value,
    correlation_id: &str,
    (approved, said_yes, lease_ms): (bool, bool, u64),
    may_close: &dyn Fn(&TaskRecord) -> Result<(), String>,
) -> Result<Done<'a>, String> {
    // Held until the frame is written, on both answers below: a task cannot become his while a tool writes it.
    let plan = tc.store.lock_task(acts::LOCK);
    // What goes on in a project is asked under the lock a run of it starts under, of what this place may name.
    if name == CLOSE {
        let all = nameable(tc)?;
        let named = input.get("id").and_then(Value::as_str);
        if let Some(p) = named.and_then(|n| super::resolve(&all, n).ok()) {
            may_close(p)?;
        }
    }
    let mut done = match asked::of_edit(tc, name, input, (correlation_id, lease_ms))? {
        Some((acts, seen)) => asked::act(tc, &acts, &seen, correlation_id, None, None)?,
        None => match name {
            UPDATE => update(tc, input, (correlation_id, approved), lease_ms)?,
            SPLIT => split(tc, input, correlation_id, lease_ms)?,
            CLOSE => close(tc, input, correlation_id, approved, said_yes)?,
            super::lease::CLAIM => super::lease::claim(tc, input, lease_ms)?,
            other => return Err(format!("{other} is not a task tool")),
        },
    };
    done.locks.push(plan);
    Ok(done)
}

/// `task.update`: layer 2 applies; layer 1 only with the operator's yes.
fn update<'a>(
    tc: &TurnCtx<'a>,
    input: &Value,
    (call, approved): (&str, bool),
    lease_ms: u64,
) -> Result<Done<'a>, String> {
    let mut done = Done::default();
    let now = theseus_protocol::now_unix_ms();
    let i = update_in(input)?;
    if i.patch.budget_usd.is_some() {
        return Err("a budget change runs through the budget path (`budget.rs`)".into());
    }
    if i.patch.parent.is_some() || i.patch.reopen.is_some() {
        return Err(format!(
            "Refused: task {} is a run: it stays where it is, and is not opened again",
            i.id
        ));
    }
    if i.patch.beside() {
        return Err(format!(
            "Refused: task {} is a run: a priority, a start, notes, links and an order are a task's (work_hold pauses or stops it). Nothing changed",
            i.id
        ));
    }
    let (lock, mut rec) = locked(tc, &i.id)?;
    done.locks.push(lock);
    cas(tc, &rec, i.version)?;
    if rec.state.is_closed() {
        return Err(format!(
            "Refused: task {} is {}; a closed task changes no more",
            rec.id,
            rec.state.as_str()
        ));
    }
    // A plan item's layer 1 is the model's: it applies at once
    // (theseus-ext.10); the owner's waits for the operator's yes.
    let touches_layer1 = i.patch.layer1().is_some();
    let layer1 = i.patch.layer1().filter(|_| rec.is_owners());
    if let Some(his) = his_words(tc, &rec, &i, layer1, approved, &mut done)? {
        return added(tc, &rec, i, his, (call, lease_ms), done);
    }
    if let Some(deps) = &i.patch.deps {
        let all = nameable(tc)?;
        for d in deps {
            if d == &rec.id {
                return Err(format!("task {} cannot wait on itself", rec.id));
            }
            if !all.iter().any(|t| &t.id == d) {
                return Err(format!("no task is named `{d}` (deps name tasks by id)"));
            }
        }
    }
    let from = rec.version;
    let (fields, retitled) = patched(tc, &mut rec, i.patch)?;
    if touches_layer1 {
        rec.proposal = None;
    }
    super::lease::renew(&mut rec, tc, lease_ms);
    rec.version += 1;
    rec.updated_at_ms = now;
    let verb = if layer1.is_some() {
        "change_accepted"
    } else {
        "updated"
    };
    let detail = json!({"fields": fields.join(",")});
    let c = change(tc, &rec, Some(from), detail);
    done.row(tc, verb, c)?;
    done.records.extend(retitled);
    done.text = format!(
        "Updated task {} ({}): v{from} → v{}.{}",
        rec.id,
        fields.join(", "),
        rec.version,
        if layer1.is_some() {
            " The operator accepted the change."
        } else {
            ""
        }
    );
    done.meta = json!({"task": rec.id, "version": rec.version, "from": from, "fields": fields});
    Ok(done)
}

/// His own message added to a run of his, made as every act on a task is (`project::acts`): he is told, and
/// it has Undo (issue 176). `done` holds his message's receipt and the locks. The plan's lock is the caller's.
fn added<'a>(
    tc: &TurnCtx<'a>,
    rec: &TaskRecord,
    i: UpdateIn,
    (said, kind): (String, super::words::Kind),
    (call, lease_ms): (&str, u64),
    held: Done<'a>,
) -> Result<Done<'a>, String> {
    let act = theseus_protocol::plan::PlanAct::Edit {
        id: rec.id.clone(),
        patch: theseus_protocol::plan::PlanPatch {
            objective: i.patch.objective.clone(),
            acceptance: i.patch.acceptance.clone(),
            ..Default::default()
        },
    };
    let accepted = i.patch.acceptance;
    let seen = acts::Asked {
        renews: Some((tc.execution_id.into(), lease_ms)),
        his_message: Some(acts::HisMessage {
            task: rec.id.clone(),
            said,
            kind,
        }),
        ..Default::default()
    };
    let mut done = asked::act(tc, &[act], &seen, call, None, None)?;
    done.records.extend(held.records);
    done.locks.extend(held.locks);
    let line = accepted.as_ref().and_then(|a| a.last());
    let (what, now) = match (&i.patch.objective, line) {
        (Some(o), _) => ("objective", o),
        (None, Some(l)) => ("acceptance, a line more,", l),
        (None, None) => ("objective", &rec.objective),
    };
    done.text = format!(
        "{} {} {UNDOES}",
        by_words_text((&rec.id, rec.version + 1), what, now),
        done.text
    );
    Ok(done)
}

/// His own current words, read again under the task's lock (issue 44): the
/// message behind a layer-1 change of the owner's task that ran without his yes,
/// and what kind of change it is, or the refusal; none for a change his yes ran, or no layer-1 change. A
/// change that applies spends his message's receipt, under the message's own
/// lock, in the change's frame.
fn his_words<'a>(
    tc: &TurnCtx<'a>,
    rec: &TaskRecord,
    i: &UpdateIn,
    layer1: Option<&str>,
    approved: bool,
    done: &mut Done<'a>,
) -> Result<Option<(String, super::words::Kind)>, String> {
    if layer1.is_none() || approved {
        return Ok(None);
    }
    let said = super::words::Records::of(tc).said();
    if let Some(node) = said.as_deref() {
        done.locks.push(super::judged::lock_said(tc, node));
    }
    let ask = i.ask(said.as_deref());
    let applied = super::words::applies(&super::words::Records::of(tc), rec, &ask);
    if let (Ok(kind), Some(node)) = (applied, said.as_deref()) {
        let r = super::judged::Receipt {
            node: node.into(),
            task: rec.id.clone(),
            base_version: rec.version,
            kind,
            turn: tc.turn_id.into(),
            acting: true,
            at_ms: theseus_protocol::now_unix_ms(),
        };
        done.records
            .push(super::judged::receipt_record(&r).map_err(|e| format!("{e:#}"))?);
    }
    applied.map(|kind| said.map(|s| (s, kind))).map_err(|_| {
        format!(
            "Not applied: a change to task {}'s {} is the operator's, and it ran \
                 without the operator's yes: something it rests on changed since it was let through. \
                 Make the call again with the newest version, and they are asked",
            rec.id,
            layer1.unwrap_or_default()
        )
    })
}

/// The patch applied to `rec`: the fields it changed, and a retitle's mark.
fn patched(
    tc: &TurnCtx<'_>,
    rec: &mut TaskRecord,
    patch: Patch,
) -> Result<(Vec<&'static str>, Option<NewRecord>), String> {
    let mut fields: Vec<&'static str> = vec![];
    let mut retitled = None;
    if let Some(t) = patch.title {
        rec.title = t.trim().to_string();
        fields.push("title");
        retitled = Some(retitle_mark(tc, &rec.id)?);
    }
    if let Some(d) = patch.deps {
        rec.deps = d;
        fields.push("deps");
    }
    if patch.owner.is_some() {
        return Err("whose it is, is said of a task and not of a run or its steps".into());
    }
    if patch.needs.is_some() {
        return Err(asked::ONLY_ITS_RUN.into());
    }
    if let Some(d) = &patch.due {
        if rec.kind == theseus_protocol::tasks::TaskKind::Item {
            return Err(format!(
                "task {} is a plain item: `due` belongs to a milestone or a project",
                rec.id
            ));
        }
        rec.due_at_ms = match d.trim() {
            "none" | "" => None,
            when => Some(crate::project::create::due_of(tc.kernel, when, "due")?),
        };
        fields.push("due");
    }
    if let Some(o) = patch.objective {
        rec.objective = o;
        fields.push("objective");
    }
    if let Some(a) = patch.acceptance {
        rec.acceptance = a;
        fields.push("acceptance");
    }
    Ok((fields, retitled))
}

/// What an Undo of his own words added to a task gives back, and what it does not (`project::kept::Side`).
const UNDOES: &str = "Undo puts back what the task is for and what done means, as they were; a change to them that \
                      waited for an answer is gone for good, and what the task did meanwhile stands.";

/// What the model is told of a change made in the owner's own words: what
/// was accepted, so the reply can say it back, and the task hears it at its
/// next step.
fn by_words_text((id, version): (&str, u64), what: &str, now: &str) -> String {
    format!(
        "Version {version} of task {id}'s {what} accepted, in the operator's own words: \"{now}\". \
         Accepted, not yet heard: the task hears it at its next step."
    )
}

/// The mark that says the new title is this session's model's words, whoever wrote the one before
/// (`task_graph::title_hand`), for the frame of the edit.
fn retitle_mark(tc: &TurnCtx<'_>, task: &str) -> Result<NewRecord, String> {
    NewRecord::json(
        kinds::META,
        Some(&super::title_by_key(task)),
        &tc.session_id,
    )
    .map_err(|e| format!("{e:#}"))
}

/// `task.split`: children under the task, which moves a version.
fn split<'a>(
    tc: &TurnCtx<'a>,
    input: &Value,
    correlation_id: &str,
    lease_ms: u64,
) -> Result<Done<'a>, String> {
    let mut done = Done::default();
    let now = theseus_protocol::now_unix_ms();
    let i = split_in(input)?;
    let (lock, mut rec) = locked(tc, &i.id)?;
    done.locks.push(lock);
    cas(tc, &rec, i.version)?;
    if rec.state.is_closed() {
        return Err(format!(
            "Refused: task {} is {}",
            rec.id,
            rec.state.as_str()
        ));
    }
    let base = super::id_from(correlation_id);
    let principal = super::principal_of(tc.kernel, tc.execution_id);
    let kids: Vec<TaskRecord> = i
        .into
        .iter()
        .enumerate()
        .map(|(n, title)| {
            NewTask {
                id: format!("{base}{:x}", n + 1),
                title: title.trim(),
                objective: String::new(),
                acceptance: vec![],
                parent: Some(rec.id.clone()),
                deps: vec![],
                session: None,
                origin: TaskOrigin {
                    session: tc.session_id.into(),
                    principal: principal.clone(),
                    by_model: true,
                    ..Default::default()
                },
                state: TaskState::Accepted,
            }
            .build(now)
        })
        .collect();
    let from = rec.version;
    super::lease::renew(&mut rec, tc, lease_ms);
    rec.version += 1;
    rec.updated_at_ms = now;
    let ids: Vec<&str> = kids.iter().map(|k| k.id.as_str()).collect();
    let c = change(
        tc,
        &rec,
        Some(from),
        json!({"children": kids.len(), "ids": ids}),
    );
    done.row(tc, "split", c)?;
    for k in &kids {
        let c = change(tc, k, None, json!({"parent": rec.id}));
        done.row(tc, "created", c)?;
    }
    done.text = format!(
        "Split task {} into {} (v{from} → v{}):\n{}",
        rec.id,
        kids.len(),
        rec.version,
        kids.iter().map(super::line).collect::<Vec<_>>().join("\n")
    );
    done.meta = json!({"task": rec.id, "version": rec.version, "from": from, "children": ids});
    Ok(done)
}

/// What a close of a step that is not the owner's says of him: a run's, an agent's, or this turn's own.
const QUIET: &str = " It is no change of the owner's plan: he gets no message with Undo for it.";

/// `task.close`: evidence appended, and the outcome; abandoning only with
/// the operator's yes.
fn close<'a>(
    tc: &TurnCtx<'a>,
    input: &Value,
    correlation_id: &str,
    approved: bool,
    said_yes: bool,
) -> Result<Done<'a>, String> {
    let mut done = Done::default();
    let now = theseus_protocol::now_unix_ms();
    let i = close_in(input)?;
    let (lock, mut rec) = locked(tc, &i.id)?;
    done.locks.push(lock);
    cas(tc, &rec, i.version)?;
    if rec.state.is_closed() {
        return Err(format!(
            "Refused: task {} is closed already ({})",
            rec.id,
            rec.state.as_str()
        ));
    }
    let owners = rec.is_owners();
    if i.outcome == Outcome::Abandoned && owners && !approved {
        return Err(format!(
            "Not applied: abandoning task {} is the operator's, and it ran without the \
             operator's yes",
            rec.id
        ));
    }
    let holder = tc
        .store
        .transcript(tc.session_id)
        .ok()
        .and_then(|n| crate::task::holder_of(&n, correlation_id));
    let from = rec.version;
    let added = i.evidence.len();
    for e in i.evidence {
        rec.evidence.push(TaskEvidence {
            node: e.node.or_else(|| holder.clone()),
            identity: e.identity.trim().to_string(),
            note: e.note,
            by: tc.session_id.into(),
            at_ms: now,
        });
    }
    // A pursuit is done only when its work is (branch 333).
    let pursued = (rec.session.as_deref())
        .filter(|_| i.outcome == Outcome::Done && !said_yes)
        .and_then(|s| crate::pursuit::read(tc.store, s).ok().flatten())
        .filter(crate::pursuit::Pursuit::is_open);
    if let Some(p) = pursued {
        let given = &rec.evidence[rec.evidence.len() - added..];
        crate::pursuit_end::owed((tc.store, tc.kernel), &p, tc.dir, given)?;
    }
    rec.state = match i.outcome {
        Outcome::Done => TaskState::Done,
        Outcome::Abandoned => TaskState::Abandoned,
        Outcome::Failed => return Err(asked::ONLY_ITS_RUN.into()),
    };
    rec.proposal = None;
    // A close ends a claim (39b).
    rec.claim = None;
    rec.version += 1;
    rec.updated_at_ms = now;
    if i.outcome == Outcome::Abandoned && owners && said_yes {
        let c = change(tc, &rec, Some(from), json!({"fields": "abandon"}));
        done.row(tc, "change_accepted", c)?;
    }
    let c = change(
        tc,
        &rec,
        Some(from),
        json!({"added": added, "evidence": rec.evidence}),
    );
    done.row(tc, "closed", c)?;
    done.text = format!(
        "Closed task {} {} (v{from} → v{}), with {}.",
        rec.id,
        rec.state.as_str(),
        rec.version,
        crate::narrative::count(added as u64, "piece of evidence", "pieces of evidence")
    );
    // Else a model promises the Undo that a close of a task of the owner's has.
    if rec.session.is_none() && !owners {
        done.text.push_str(QUIET);
    }
    done.meta =
        json!({"task": rec.id, "version": rec.version, "from": from, "state": rec.state.as_str()});
    Ok(done)
}

/// `task.create` without `brief` (M7 Q12): a plan item, recorded and nothing
/// more. It delegates nothing, so it needs no arrangement (the default 39a
/// takes); one given is resolved, and its `objective` and `acceptance`
/// pieces are the record's.
#[derive(Debug, Default)]
pub struct Item<'i> {
    /// Whose it is to do: `owner` or `theseus`.
    pub owner: Option<&'i str>,
    /// The budget of one that is Theseus's, in dollars.
    pub budget_usd: Option<f64>,
    /// `project` or `milestone` (theseus-n5ui2); an item by default.
    pub kind: theseus_protocol::tasks::TaskKind,
    /// A milestone's or project's date, in `wake.at`'s words.
    pub due: Option<&'i str>,
    /// A project's milestones, made in the same frame.
    pub milestones: &'i [theseus_protocol::projects::MilestoneSpec],
    /// A project's review: a schedule, or `none` for no review.
    pub review: Option<&'i str>,
    /// What a project's review routine is made with.
    pub ext: Option<crate::project::Ext<'i>>,
    pub title: Option<&'i str>,
    pub objective: Option<&'i str>,
    pub acceptance: &'i [String],
    pub parent: Option<&'i str>,
    pub deps: &'i [String],
    /// Its priority and when it may begin (`project/more.rs`).
    pub more: theseus_protocol::plan::MorePatch,
    pub arrangement: Option<&'i crate::arrangement::Input>,
    /// Who started it (theseus-o1h3f.1); none is the owner's.
    pub own: Option<&'i crate::task_self::Own>,
}

/// As much of a quoted message as a task's record keeps.
pub(super) fn objective_head(text: &str) -> &str {
    crate::scrub::safe::head(text, 1000).0
}

/// The record a task's objective and acceptance take from its pieces, else
/// from what the call says.
pub fn from_pieces(
    pieces: &[crate::arrangement::Piece],
    objective: Option<&str>,
    acceptance: &[String],
    title: &str,
) -> (String, Vec<String>) {
    use crate::arrangement::Role;
    let text = |p: &crate::arrangement::Piece| -> String {
        let t = p.text.as_deref().unwrap_or(&p.first_line);
        objective_head(t).to_string()
    };
    let standing = |r: Role| {
        pieces
            .iter()
            .filter(move |p| p.role == r && p.superseded_by.is_none())
    };
    let objective = standing(Role::Objective)
        .next()
        .map(text)
        .or_else(|| objective.map(String::from))
        .unwrap_or_else(|| title.to_string());
    let mut accept: Vec<String> = standing(Role::Acceptance).map(text).collect();
    accept.extend(acceptance.iter().cloned());
    (objective, accept)
}

/// The messages an item quotes, each found whole.
fn pieces_of(
    tc: &TurnCtx<'_>,
    item: &Item<'_>,
    correlation_id: &str,
) -> Result<Vec<crate::arrangement::Piece>, String> {
    let Some(a) = item.arrangement else {
        return Ok(vec![]);
    };
    a.check()?;
    let nodes = (tc.store.transcript(tc.session_id)).map_err(|e| format!("{e:#}"))?;
    let holder = crate::task::holder_of(&nodes, correlation_id);
    crate::arrangement::resolve(a, &nodes, holder.as_deref(), &tc.scrubber.cuts())
        .map_err(|r| r.message)
}

pub fn create_item<'a>(
    tc: &TurnCtx<'a>,
    item: &Item<'_>,
    correlation_id: &str,
) -> Result<Done<'a>, String> {
    let title = item
        .title
        .ok_or("a plan item needs a `title` (or give a `brief` to start a task session)")?
        .trim();
    title_ok(title)?;
    let plan = tc.store.lock_task(acts::LOCK);
    let pieces = pieces_of(tc, item, correlation_id)?;
    let (objective, acceptance) = from_pieces(&pieces, item.objective, item.acceptance, title);
    let mut origin = TaskOrigin {
        session: tc.session_id.into(),
        principal: super::principal_of(tc.kernel, tc.execution_id),
        by_model: true,
        ..Default::default()
    };
    item.own.inspect(|w| w.apply(&mut origin));
    if let Some(a) = asked::of_create(tc, item, title, (&objective, &acceptance))? {
        let seen = acts::Asked {
            origin: Some(origin),
            pieces: pieces.len(),
            ..Default::default()
        };
        let mut done = asked::act(tc, &[a], &seen, correlation_id, item.ext, item.review)?;
        done.locks.push(plan);
        return Ok(done);
    }
    let id = super::id_from(correlation_id);
    if let Some(had) = get(tc.store, &id).map_err(|e| format!("{e:#}"))? {
        return Ok(Done {
            text: format!(
                "Task {} (\"{}\") was already recorded by this call: {}",
                had.id,
                had.title,
                super::line(&had)
            ),
            meta: json!({"task": had.id, "version": had.version, "opened": false}),
            ..Done::default()
        });
    }
    let all = nameable(tc)?;
    let parent = match item.parent {
        Some(p) => {
            let p = super::resolve(&all, p)?;
            if p.state.is_closed() {
                return Err(format!(
                    "task {} is {}: a closed task takes no children",
                    p.id,
                    p.state.as_str()
                ));
            }
            Some(p.id.clone())
        }
        None => None,
    };
    for d in item.deps {
        if !all.iter().any(|t| &t.id == d) {
            return Err(format!("no task is named `{d}` (deps name tasks by id)"));
        }
    }
    let rec = NewTask {
        id,
        title,
        objective,
        acceptance,
        parent,
        deps: item.deps.to_vec(),
        session: None,
        origin,
        state: TaskState::Accepted,
    }
    .build(theseus_protocol::now_unix_ms());
    let mut done = Done::default();
    done.locks.push(plan);
    done.row(
        tc,
        "created",
        change(tc, &rec, None, json!({"pieces": pieces.len()})),
    )?;
    done.text = format!(
        "Recorded task {} as a plan item (no session works on it; split it, close it with its \
         evidence, or start a task session for it with `brief`): {}",
        rec.id,
        super::line(&rec)
    );
    if rec.parent.is_none() {
        done.text.push_str(
            "\nIt is a step of this conversation's own, for you to do here. One that is for later, or for them, is \
             nobody's yet: say whose with task_update, `owner`.",
        );
    }
    done.meta = json!({"task": rec.id, "version": rec.version, "opened": true});
    Ok(done)
}

/// The locks a layer-1 call's proposal is written under, as its question is
/// asked: the plan's, which an act on the same task takes alone, then the
/// task's, before the execution's.
pub fn lock_for_call<'a>(tc: &TurnCtx<'a>, name: &str, input: &Value) -> Vec<SessionLock<'a>> {
    let Some(rec) = owners_target(tc.store, name, input) else {
        return Vec::new();
    };
    let locks = vec![tc.store.lock_task(acts::LOCK), tc.store.lock_task(&rec.id)];
    locks
}

/// A layer-1 call's proposal, written on its task in the frame that asks
/// its question (`task.change_proposed`): the record (its version
/// unchanged, since nothing of it changed yet) and the row. None for any
/// other call, a task the model wrote (its change waits for nothing), or
/// one whose version is stale already: its run is refused.
pub fn proposed(
    tc: &TurnCtx<'_>,
    name: &str,
    input: &Value,
    card: &str,
) -> anyhow::Result<Option<(Vec<NewRecord>, Change)>> {
    let Some(rec) = owners_target(tc.store, name, input) else {
        return Ok(None);
    };
    let Some(mut rec) = get(tc.store, &rec.id)? else {
        return Ok(None);
    };
    let version = input.get("version").and_then(Value::as_u64).unwrap_or(0);
    if rec.version != version || rec.state.is_closed() {
        return Ok(None);
    }
    let patch = input.get("patch");
    let fields = match name {
        CLOSE => "abandon",
        _ => match (
            patch.and_then(|p| p.get("objective")).is_some(),
            patch.and_then(|p| p.get("acceptance")).is_some(),
        ) {
            (true, true) => "objective,acceptance",
            (true, false) => "objective",
            _ => "acceptance",
        },
    };
    rec.proposal = Some(TaskProposal {
        objective: patch
            .and_then(|p| p.get("objective"))
            .and_then(Value::as_str)
            .map(String::from),
        acceptance: patch
            .and_then(|p| p.get("acceptance"))
            .and_then(|a| serde_json::from_value(a.clone()).ok()),
        abandon: name == CLOSE,
        by: tc.session_id.into(),
        card: card.into(),
        base_version: rec.version,
        at_ms: theseus_protocol::now_unix_ms(),
    });
    let mut detail = json!({"fields": fields, "card": card, "before": {"objective": rec.objective, "acceptance": rec.acceptance}});
    // A proposal that said its kind and fell to the card says why, so the cards are counted (issue 44).
    if name == UPDATE && input.get("kind").is_some() {
        let card = match by_words(tc, input) {
            // Another rule of the gate held it, and his yes decides.
            Ok(_) => "held",
            Err(why) => why.as_str(),
        };
        detail["words"] = json!({
            "said": super::words::Records::of(tc).said(),
            "kind": input["kind"],
            "card": card,
        });
    }
    let c = change(tc, &rec, None, detail);
    let records = vec![
        written(tc.store, &rec)?,
        facts::row_of(&tc.rec(), "change_proposed", &c)?,
    ];
    Ok(Some((records, c)))
}

/// A declined layer-1 call (`task.change_declined`): its proposal cleared,
/// the task otherwise as it was, for the answer's frame. The caller holds
/// the task's lock (`lock_for_answer`). None when the call is no layer-1
/// call, or its task no longer holds its proposal.
pub fn declined(
    store: &crate::store::Store,
    rec: &crate::fact::Rec<'_>,
    a: &theseus_kernel::Action,
) -> anyhow::Result<Option<(Vec<NewRecord>, Change)>> {
    cleared(store, rec, a, "change_declined", json!({}))
}

/// An expired layer-1 question (`task.change_expired`, theseus-ext.10): its
/// proposal cleared in the expiry's frame, as a decline's is, so the view
/// never says a change waits when none does. The caller holds the task's
/// lock (`lock_for_answer`).
pub fn expired(
    store: &crate::store::Store,
    rec: &crate::fact::Rec<'_>,
    a: &theseus_kernel::Action,
) -> anyhow::Result<Option<(Vec<NewRecord>, Change)>> {
    cleared(store, rec, a, "change_expired", json!({}))
}

/// The proposal of a layer-1 question that a cancel settled unanswered, cleared under the task's lock in a frame of its own:
/// the task's record is otherwise as it was (`task.updated`, whose `fields` is `proposal`). Matched to its card, as a
/// decline's is, so a newer proposal on the task stays. The change to announce, if there was one.
pub fn withdrawn(
    store: &crate::store::Store,
    rec: &crate::fact::Rec<'_>,
    a: &theseus_kernel::Action,
) -> anyhow::Result<Option<Change>> {
    let Some(_lock) = lock_for_answer(store, a) else {
        return Ok(None);
    };
    let how = json!({"fields": "proposal", "withdrawn": true});
    let Some((records, c)) = cleared(store, rec, a, "updated", how)? else {
        return Ok(None);
    };
    store.append(&records)?;
    Ok(Some(c))
}

fn cleared(
    store: &crate::store::Store,
    rec: &crate::fact::Rec<'_>,
    a: &theseus_kernel::Action,
    verb: &str,
    mut detail: Value,
) -> anyhow::Result<Option<(Vec<NewRecord>, Change)>> {
    let Some(p) = &a.proposal else {
        return Ok(None);
    };
    if authority_of(&p.tool, &p.args).is_none() {
        return Ok(None);
    }
    let Some(id) = p.args.get("id").and_then(Value::as_str) else {
        return Ok(None);
    };
    let all = super::all(store)?;
    let Ok(t) = super::resolve(&all, id) else {
        return Ok(None);
    };
    let Some(mut t) = get(store, &t.id)? else {
        return Ok(None);
    };
    if t.proposal.as_ref().map(|p| p.card.as_str()) != Some(a.correlation_id.as_str()) {
        return Ok(None);
    }
    t.proposal = None;
    detail["card"] = json!(a.correlation_id);
    let c = Change {
        session_id: a.session_id.clone(),
        task: t.clone(),
        from: None,
        detail,
    };
    let records = vec![written(store, &t)?, facts::row_of(rec, verb, &c)?];
    Ok(Some((records, c)))
}

/// The lock an answer to a layer-1 call takes before its frame.
pub fn lock_for_answer<'a>(
    store: &'a crate::store::Store,
    a: &theseus_kernel::Action,
) -> Option<SessionLock<'a>> {
    let p = a.proposal.as_ref()?;
    authority_of(&p.tool, &p.args)?;
    let id = p.args.get("id")?.as_str()?;
    let all = super::all(store).ok()?;
    let t = super::resolve(&all, id).ok()?;
    // What is his is written under the plan's lock, by everybody.
    Some(store.lock_task(match whose_by_record(&all, t) {
        Whose::His => acts::LOCK,
        _ => &t.id,
    }))
}

/// A task session's close by its report (`turn.rs`): the change the frame
/// that ends the task made, to announce after. Its record's lock is taken
/// before that frame and dropped once it is written.
pub struct Closing<'a> {
    store: &'a crate::store::Store,
    closed: std::sync::Mutex<Option<Change>>,
    /// The steps of its own it leaves open.
    steps: StepsEnd<'a>,
}

/// The steps of its own that a run leaves open, for the frame that ends it (issue 164), and the changes to announce once it
/// is written.
pub struct StepsEnd<'a> {
    store: &'a crate::store::Store,
    session: Option<String>,
    /// The steps it holds the locks of: one made since is the next pass's.
    ids: Vec<String>,
    changes: std::sync::Mutex<Vec<Change>>,
}

impl<'a> StepsEnd<'a> {
    /// With their locks, taken in the order of their ids: the caller lets them go once the frame is written (they are apart
    /// from the rest because a lock may not be kept over an await). A read that fails holds none: the run ends all the same, and its steps stay open.
    pub fn hold(
        store: &'a crate::store::Store,
        session: Option<&str>,
    ) -> (Vec<SessionLock<'a>>, Self) {
        let all = session.map(|_| super::all(store).unwrap_or_default());
        let open = |s| super::steps::open_of(all.as_deref().unwrap_or_default(), s);
        let mut ids: Vec<&str> = (session.map(open).into_iter().flatten())
            .map(|t| t.id.as_str())
            .collect();
        ids.sort_unstable();
        let me = Self {
            store,
            session: session.map(str::to_string),
            ids: ids.iter().map(|id| id.to_string()).collect(),
            changes: std::sync::Mutex::default(),
        };
        (ids.iter().map(|id| store.lock_task(id)).collect(), me)
    }

    /// The records that close them, and their rows.
    pub fn records(&self, now_ms: u64) -> anyhow::Result<Vec<NewRecord>> {
        let (Some(session), false) = (&self.session, self.ids.is_empty()) else {
            return Ok(Vec::new());
        };
        let (mut records, mut changes) = (Vec::new(), Vec::new());
        // As it is now: it may have been closed, or taken over, while its lock was waited for.
        let open = |t: &TaskRecord| !t.state.is_closed() && super::steps::wrote_itself(t, session);
        for id in &self.ids {
            let Some(t) = get(self.store, id)?.filter(open) else {
                continue;
            };
            let task = super::steps::left_open(&t, now_ms);
            let c = Change {
                session_id: session.clone(),
                from: Some(t.version),
                detail: json!({"added": 1, "by": "run", "evidence": task.evidence}),
                task,
            };
            records.push(written(self.store, &c.task)?);
            records.push(crate::fact::row(
                &facts::TaskClosed(&c),
                Some(session),
                None,
            )?);
            changes.push(c);
        }
        records.extend(super::steps::left_record(session, &changes)?);
        *self
            .changes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = changes;
        Ok(records)
    }

    /// The changes, once their frame is written.
    pub fn into_changes(self) -> Vec<Change> {
        self.changes
            .into_inner()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The same, announced.
    pub fn end(self, core: &crate::Core) {
        let Some(session) = self.session.clone() else {
            return;
        };
        announce_closed(&core.session_rec(&session), self.into_changes());
    }
}

impl<'a> Closing<'a> {
    /// The locks, for a task session's turn, and the slot.
    pub fn new(
        store: &'a crate::store::Store,
        task: Option<&crate::session::TaskOf>,
        sink: &crate::bus::EventSink,
    ) -> (Vec<SessionLock<'a>>, Self) {
        let mut locks: Vec<SessionLock<'a>> = (task.iter())
            .map(|_| store.lock_task(&super::of_session(&sink.session_id)))
            .collect();
        let (held, steps) = StepsEnd::hold(store, task.map(|_| sink.session_id.as_str()));
        locks.extend(held);
        let me = Self {
            store,
            closed: std::sync::Mutex::new(None),
            steps,
        };
        (locks, me)
    }

    /// The record closed `done` or `failed`, and its `task.closed` row, for
    /// the frame that ends the task. Nothing for a session with no record,
    /// or a turn that did not end it.
    pub fn records(
        &self,
        e: &theseus_kernel::Execution,
        report_node: Option<&str>,
    ) -> anyhow::Result<Vec<NewRecord>> {
        let mut records = match e.state.is_terminal() {
            true => self.steps.records(theseus_protocol::now_unix_ms())?,
            false => Vec::new(),
        };
        let Some(rec) = super::closed_by_report(self.store, e, report_node)? else {
            return Ok(records);
        };
        let c = Change {
            session_id: e.session_id.clone(),
            task: rec.clone(),
            from: Some(rec.version - 1),
            detail: json!({"added": 1, "by": "report", "evidence": rec.evidence}),
        };
        let row = crate::fact::row(&facts::TaskClosed(&c), Some(&e.session_id), None)?;
        *self
            .closed
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(c);
        records.extend([written(self.store, &rec)?, row]);
        Ok(records)
    }

    /// The changes, once their frame is written.
    pub fn end(self) -> Vec<Change> {
        let mut all = self.steps.into_changes();
        all.extend(
            self.closed
                .into_inner()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        );
        all
    }
}

/// Announce a report's close, once its frame is written.
pub fn announce_closed(rec: &crate::fact::Rec<'_>, closed: Vec<Change>) {
    for c in closed {
        facts::announce(rec, "closed", &c);
    }
}

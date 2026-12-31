//! `task.panel` (issue 148): named roles that run as tasks in rounds, set up in one ask. Each role has its own
//! brief, its own arrangement (the context pieces it may see), its own model (`profile`), whom it may message
//! (`task_message.rs`), the roles it starts after, and, for a blinded reviewer, the role it checks (`check.rs`).
//! The design: `docs/design/panels.md`, section 4.
//!
//! - **One wave a call.** The first call sets the panel up and opens its first wave; each later call with
//!   `panel` opens the next wave and waits for it in the turn, as `task.fan_out` waits for its helpers
//!   (`task_wait::wait_on_tasks`). A wave is the roles whose `after` roles have reported, and a check comes
//!   after the role it checks. A wave whose tasks still run is waited on again, never opened twice.
//! - **Rounds.** After a round's last wave, each check's verdict is read from the form it filled in
//!   (`verdict_form`; issue 174). Every check passed, or the rounds ran out: the panel ends. Otherwise the next round opens again
//!   only the roles a check failed and their checks. Each is a new task (an ended task takes no message) on
//!   the same model, sent its previous report, the failed review, and its `after` roles' latest reports as
//!   messages: outside text, never the parent's words.
//! - **Built from 1 to 3.** A role's model is `task.create`'s `profile`; a review reaches the writer as a
//!   message; a reviewer is a check task, blind to the work's working by its report alone.
//! - **The state** is the META record `task.panel.<id>`, and each role's task carries `task.panel_of.<session>`,
//!   which `task.message` reads to keep a role to the roles it may message.

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use theseus_kernel::{micros_to_usd, usd_to_micros};
use theseus_store::{kinds, NewRecord, Store as _};
use theseus_tools::{
    parse, AsyncMediaRun, Backend, Plan, Retry, Tool, ToolClass, ToolCtx, ToolFailure, ToolOutput,
};

use crate::task_message::Sent;
use crate::task_wait::{self, TurnRef, WaitAsk};
use crate::toolrun::TurnCtx;
use crate::verdict_form::{given, Form, Owed};
use crate::Core;

/// The most roles a panel takes.
pub const ROLES_MAX: usize = 8;
/// The most rounds a panel runs.
pub const ROUNDS_MAX: u32 = 4;
/// The rounds when the call names none.
pub const ROUNDS_DEFAULT: u32 = 2;
/// The most of each role's last report the end's result carries, in characters.
pub const END_REPORT_CHARS: usize = 3_000;
/// The most panels one look over all of them reads.
const MOST: usize = 10_000;
/// How a stored verdict's line begins: `VERDICT: pass`, `VERDICT: fail, why`. The code writes it, from the form.
pub const VERDICT: &str = "VERDICT:";

/// One role of a panel.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Role {
    pub name: String,
    pub brief: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    /// Its arrangement, as `task.create` takes it: quotes of this conversation, so roles start from different
    /// contexts. None: this turn's message, as a fan-out's helper reads it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arrangement: Option<Value>,
    /// The roles it may message; empty, every other role that is not a check.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub may_message: Vec<String>,
    /// The roles it starts after, whose reports it is sent.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub after: Vec<String>,
    /// The role it checks, blinded: by that role's report alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check_of: Option<String>,
}

/// One task a panel opened.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Run {
    pub role: String,
    pub round: u32,
    pub session: String,
    pub execution: String,
}

/// One check's verdict.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Verdict {
    pub role: String,
    pub round: u32,
    pub pass: bool,
    /// Its verdict line, or why there is none.
    pub line: String,
}

/// A panel's state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Panel {
    pub id: String,
    pub title: String,
    /// The conversation that set it up.
    pub session: String,
    pub rounds: u32,
    pub round: u32,
    pub roles: Vec<Role>,
    /// Role names, wave by wave.
    pub waves: Vec<Vec<String>>,
    /// The next wave of this round to open.
    pub wave: usize,
    /// The roles this round runs: every role in round 1.
    pub rerun: Vec<String>,
    /// The executions of the wave in flight.
    pub open: Vec<String>,
    pub runs: Vec<Run>,
    pub verdicts: Vec<Verdict>,
    /// Each task's carve, in dollars.
    pub each_usd: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended: Option<String>,
    /// The message that asked for the panel: the objective of a role with no arrangement of its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub objective: Option<String>,
}

impl Panel {
    fn role(&self, name: &str) -> Option<&Role> {
        self.roles.iter().find(|r| r.name == name)
    }

    /// The newest task of role `name`.
    pub fn current_session(&self, name: &str) -> Option<String> {
        self.latest(name).map(|r| r.session.clone())
    }

    fn latest(&self, name: &str) -> Option<&Run> {
        self.runs.iter().rev().find(|r| r.role == name)
    }

    /// The roles `from` may message.
    pub fn allowed(&self, from: &str) -> Vec<String> {
        match self.role(from) {
            Some(r) if !r.may_message.is_empty() => r.may_message.clone(),
            Some(_) => (self.roles.iter())
                .filter(|r| r.name != from && r.check_of.is_none())
                .map(|r| r.name.clone())
                .collect(),
            None => vec![],
        }
    }

    /// Whether `from` may message `to`.
    pub fn may_message(&self, from: &str, to: &str) -> bool {
        self.allowed(from).iter().any(|n| n == to)
    }
}

fn key(id: &str) -> String {
    format!("task.panel.{id}")
}

fn member_key(session: &str) -> String {
    format!("task.panel_of.{session}")
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Member {
    panel: String,
    role: String,
}

/// The panel a task's session belongs to, and its role there.
pub fn membership(store: &crate::store::Store, session: &str) -> Option<(Panel, String)> {
    let m: Member = store.get_meta(&member_key(session)).ok().flatten()?;
    let p: Panel = store.get_meta(&key(&m.panel)).ok().flatten()?;
    Some((p, m.role))
}

impl Panel {
    /// The place `run` has in the panel, as its view carries it (issue 156).
    fn part(&self, run: &Run) -> theseus_protocol::work::panel::PanelPart {
        let order = self.waves.iter().flatten().position(|n| *n == run.role);
        let verdict = (self.verdicts.iter()).find(|v| v.role == run.role && v.round == run.round);
        theseus_protocol::work::panel::PanelPart {
            id: self.id.clone(),
            title: self.title.clone(),
            role: run.role.clone(),
            order: order.unwrap_or(self.roles.len()) as u32,
            round: run.round,
            at_round: self.round,
            rounds: self.rounds,
            check_of: self.role(&run.role).and_then(|r| r.check_of.clone()),
            verdict: verdict.map(|v| v.line.clone()),
            passed: verdict.map(|v| v.pass),
            finding: verdict.and_then(|v| finding_of(&v.line)),
            ended: self.ended.clone(),
        }
    }

    /// Every task of the panel, by its execution, with its place.
    pub(crate) fn parts(&self) -> Vec<(String, theseus_protocol::work::panel::PanelPart)> {
        (self.runs.iter())
            .map(|r| (r.execution.clone(), self.part(r)))
            .collect()
    }
}

/// The panel `id`, as it stands.
pub(crate) fn read(store: &crate::store::Store, id: &str) -> Option<Panel> {
    store.get_meta(&key(id)).ok().flatten()
}

/// `p`, and that each of its runs is of it, as its own steps write them.
#[cfg(test)]
pub(crate) fn put(store: &crate::store::Store, p: &Panel) {
    store.put_meta(&key(&p.id), p).unwrap();
    for r in &p.runs {
        let m = Member {
            panel: p.id.clone(),
            role: r.role.clone(),
        };
        store.put_meta(&member_key(&r.session), &m).unwrap();
    }
}

/// Every panel's id.
pub(crate) fn ids(store: &crate::store::Store) -> anyhow::Result<Vec<String>> {
    let prefix = key("");
    let all = (store.inner()).first_with_prefix(kinds::META, &prefix, MOST)?;
    let id = |r: &theseus_store::Record| Some(r.key.as_deref()?.strip_prefix(&prefix)?.to_string());
    Ok(all.iter().filter_map(id).collect())
}

/// How long a panel its conversation has not gone on with still holds its roles in every list: past it, the owner may clear
/// it, for nobody will end it.
const LEFT_MS: u64 = 24 * 3_600_000;

/// Why the task of `session` may not leave the lists as a role of its panel, in words: a panel goes as one (issue 156), so it
/// stays while any of its tasks, or a task under one, works or asks for the owner, and while its conversation may still go
/// on with it. None for a task of no panel.
pub(crate) fn holds(
    store: &crate::store::Store,
    kernel: &theseus_kernel::Kernel,
    session: &str,
) -> anyhow::Result<Option<&'static str>> {
    let Some((p, _)) = membership(store, session) else {
        return Ok(None);
    };
    let mut last = None;
    for r in &p.runs {
        let Some(e) = kernel.execution(&r.execution)? else {
            continue;
        };
        last = last.max(Some(e.updated_at_ms));
        for t in kernel.task_tree(&e.id)?.iter().chain([&e]) {
            if !t.state.is_terminal() {
                return Ok(Some(
                    "its panel is not done: a task of it still works or waits",
                ));
            }
            if t.state.is_failure() && t.dismissal().is_none() {
                return Ok(Some(
                    "a task of its panel failed and still asks for you: dismiss it first",
                ));
            }
        }
    }
    let left = last.is_none_or(|at| kernel.now_ms().saturating_sub(at) >= LEFT_MS);
    Ok((p.ended.is_none() && !left)
        .then_some("its panel has not ended: the conversation may still go on with it"))
}

/// Whether the conversation of `p` may still go on with it: it has not ended, and something of it is at work, or was a while
/// ago.
pub(crate) fn goes_on(kernel: &theseus_kernel::Kernel, p: &Panel) -> bool {
    let of = |r: &Run| kernel.execution(&r.execution).ok().flatten();
    let runs: Vec<_> = p.runs.iter().filter_map(of).collect();
    let last = runs.iter().map(|e| e.updated_at_ms).max();
    p.ended.is_none()
        && (runs.iter().any(|e| !e.state.is_terminal())
            || last.is_some_and(|at| kernel.now_ms().saturating_sub(at) < LEFT_MS))
}

/// The place a task's session has in its panel; none for any other task, and until the panel's step is written.
pub(crate) fn part_of(
    store: &crate::store::Store,
    session: &str,
) -> Option<theseus_protocol::work::panel::PanelPart> {
    let (p, _) = membership(store, session)?;
    let run = p.runs.iter().find(|r| r.session == session)?;
    Some(p.part(run))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Args {
    #[serde(default)]
    panel: Option<String>,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    roles: Vec<Role>,
    #[serde(default)]
    rounds: Option<u32>,
    #[serde(default)]
    budget_usd: Option<f64>,
    #[serde(default)]
    because: Option<String>,
    #[serde(default)]
    timeout_secs: Option<u64>,
}

/// The waves of `roles`, or why they do not make a panel: names unique and known, no cycle, a check of a role
/// that is no check.
pub(crate) fn waves(roles: &[Role]) -> Result<Vec<Vec<String>>, String> {
    if roles.is_empty() || roles.len() > ROLES_MAX {
        return Err(format!(
            "Not started: a panel takes 1 to {ROLES_MAX} roles ({} given).",
            roles.len()
        ));
    }
    let names: Vec<&str> = roles.iter().map(|r| r.name.trim()).collect();
    for (i, r) in roles.iter().enumerate() {
        let n = r.name.trim();
        if n.is_empty() || n.chars().count() > 40 || n.contains(char::is_whitespace) {
            return Err(format!(
                "Not started: role {} needs a one-word name of up to 40 characters.",
                i + 1
            ));
        }
        if names[..i].contains(&n) {
            return Err(format!("Not started: two roles are named {n}."));
        }
        if r.brief.trim().is_empty() || r.brief.chars().count() > crate::task::MAX_BRIEF_CHARS {
            return Err(format!(
                "Not started: the role {n}'s brief is empty or over {} characters.",
                crate::task::MAX_BRIEF_CHARS
            ));
        }
        let known = |x: &String| names.contains(&x.trim());
        if let Some(bad) = (r.after.iter().chain(&r.may_message)).find(|x| !known(x)) {
            return Err(format!(
                "Not started: the role {n} names {bad}, which is no role of this panel."
            ));
        }
        if let Some(c) = &r.check_of {
            match roles.iter().find(|x| x.name.trim() == c.trim()) {
                None => {
                    return Err(format!(
                        "Not started: the role {n} checks {c}, which is no role of this panel."
                    ))
                }
                Some(t) if t.check_of.is_some() || t.name.trim() == n => {
                    return Err(format!(
                        "Not started: the role {n} checks {c}, which is a check: a check reads a \
                         working role's report."
                    ))
                }
                Some(_) => {}
            }
        }
    }
    let deps = |r: &Role| -> Vec<String> {
        let mut d: Vec<String> = r.after.iter().map(|s| s.trim().to_string()).collect();
        d.extend(r.check_of.iter().map(|s| s.trim().to_string()));
        d
    };
    let mut placed: Vec<String> = Vec::new();
    let mut out = Vec::new();
    while placed.len() < roles.len() {
        let wave: Vec<String> = (roles.iter())
            .filter(|r| !placed.contains(&r.name.trim().to_string()))
            .filter(|r| deps(r).iter().all(|d| placed.contains(d)))
            .map(|r| r.name.trim().to_string())
            .collect();
        if wave.is_empty() {
            return Err(
                "Not started: the roles' `after` and `check_of` go round in a circle.".into(),
            );
        }
        placed.extend(wave.iter().cloned());
        out.push(wave);
    }
    Ok(out)
}

/// The verdict of a check, as its line is kept, from the form it filled in.
pub fn verdict_of(form: Option<&Form>) -> (bool, String) {
    match form {
        None => (false, "no verdict given: counted as not passed".into()),
        Some(f) => {
            let why = match f.reasons.is_empty() {
                true => String::new(),
                false => format!(", {}", f.reasons.join(" ")),
            };
            (f.verdict == "pass", format!("{VERDICT} {}{why}", f.verdict))
        }
    }
}

/// What a verdict line says beside its verdict, in words: `a crash loses the set`, of `VERDICT: fail, a crash loses the
/// set`. None for a bare verdict, and for a line that is none.
pub fn finding_of(line: &str) -> Option<String> {
    if !line.to_ascii_uppercase().starts_with(VERDICT) {
        return None;
    }
    let rest = line[VERDICT.len()..].trim_start_matches(['*', '`', ' ']);
    let (_, said) = rest.split_once([',', ':', '.', ';', ' '])?;
    let said = said.trim_start_matches(['-', '\u{2013}', '\u{2014}', ' ']);
    theseus_protocol::work::card::asked_of(said.trim())
}

/// `task.panel`'s toollet side. The core runs it ([`run`]).
pub struct TaskPanel;

impl Tool for TaskPanel {
    fn name(&self) -> &'static str {
        crate::task::PANEL
    }

    fn description(&self) -> &'static str {
        "Set up a panel: named roles that run as tasks at once, each with its own brief, context \
         (`arrangement`), model (`profile`) and the roles it may message, in rounds. A role with \
         `check_of` is a blinded reviewer: it reads the other role's report alone and ends with \
         pass or fail. A failed review goes back to that role, as a message, in \
         the next round. Each call runs one wave and waits for it; call again with `panel` until the \
         result says the panel ended, with each role's last report and every verdict."
    }

    fn input_schema(&self) -> Value {
        json!({"type": "object", "additionalProperties": false, "properties": {
            "panel": {"type": "string", "description": "the panel's id: run its next step"},
            "title": {"type": "string"},
            "roles": {"type": "array", "maxItems": ROLES_MAX, "items": {
                "type": "object", "required": ["name", "brief"], "additionalProperties": false,
                "properties": {
                    "name": {"type": "string", "description": "one word: architect, writer, reviewer"},
                    "brief": {"type": "string"},
                    "profile": {"type": "string", "description": "its model: a profile's name"},
                    "arrangement": {"type": "object", "description": "as task_create's: the quotes it starts from"},
                    "may_message": {"type": "array", "items": {"type": "string"}},
                    "after": {"type": "array", "items": {"type": "string"}},
                    "check_of": {"type": "string", "description": "the role it reviews, blinded"}
                }}},
            "rounds": {"type": "integer", "minimum": 1, "maximum": ROUNDS_MAX},
            "budget_usd": {"type": "number", "exclusiveMinimum": 0, "description": "the total (default: half of what this session has left)"},
            "because": {"type": "string", "maxLength": 160},
            "timeout_secs": {"type": "integer", "minimum": 1}
        }})
    }

    fn class(&self) -> ToolClass {
        ToolClass::Run
    }

    fn backend(&self) -> Backend {
        Backend::Async
    }

    /// Run again after a crash, it finds the tasks it opened (`Opening::opened`) and the messages it sent.
    fn retry(&self) -> Retry {
        Retry::SafeToRepeat
    }

    fn deadline(&self) -> Option<std::time::Duration> {
        Some(std::time::Duration::from_secs(
            theseus_tools::jobs::WAIT_SECS_MAX + 30,
        ))
    }

    fn plan(&self, input: &Value, _ctx: &ToolCtx) -> Result<Plan, String> {
        let a: Args = parse(input)?;
        let summary = match (&a.panel, a.roles.is_empty()) {
            (Some(p), _) => format!("run the next step of panel {p}"),
            (None, false) => format!(
                "set up a panel of {} roles: {}",
                a.roles.len(),
                a.roles
                    .iter()
                    .map(|r| r.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            (None, true) => "set up a panel".into(),
        };
        Ok(Plan {
            summary,
            ..Default::default()
        })
    }

    fn run_async(&self, _: &Value, _: &ToolCtx) -> theseus_tools::AsyncRun {
        Box::pin(std::future::ready(Err(ToolFailure::new(
            "task.panel runs through the core",
        ))))
    }
}

fn fail(why: impl Into<String>) -> AsyncMediaRun {
    Box::pin(std::future::ready(Err(ToolFailure::new(why.into()))))
}

fn ready(text: String, meta: Value) -> AsyncMediaRun {
    Box::pin(std::future::ready(Ok((
        ToolOutput { text, meta },
        None,
        None,
    ))))
}

/// `task.panel`'s run: the panel set up or read, its finished wave judged, its next wave opened, then the wait.
pub(crate) fn run(
    core: Arc<Core>,
    tc: &TurnCtx<'_>,
    call_id: &str,
    input: &Value,
) -> AsyncMediaRun {
    let a: Args = match parse(input) {
        Ok(a) => a,
        Err(e) => return fail(e),
    };
    if let Err(refusal) = crate::task_lineage::check_depth(tc.kernel, tc.execution_id) {
        return fail(refusal);
    }
    let mut p = match load_or_new(tc, call_id, &a, &core.tools.profiles) {
        Ok(p) => p,
        Err(e) => return fail(e),
    };
    let step = match advance(&core, tc, call_id, &mut p, a.because.as_deref()) {
        Ok(s) => s,
        Err(e) => return fail(e),
    };
    if let Err(e) = save(&tc.rec(), &p, &step) {
        return fail(format!("The panel's state could not be written: {e:#}"));
    }
    let mut meta = meta_of(&p);
    if step.wait.is_empty() {
        return ready(step.text, meta);
    }
    let left = crate::turn::clock_step::left_in_force(tc.session_id);
    let ask = WaitAsk {
        tasks: step.wait.clone(),
        timeout: task_wait::clamp_timeout(&core.cfg, a.timeout_secs, left),
        report_chars: task_wait::REPORT_CHARS,
        fan_out: None,
        turn: TurnRef::of(tc),
    };
    let head = step.text;
    let (session, turn) = (tc.session_id.to_string(), tc.turn_id.to_string());
    let store = tc.store.clone();
    let wait = task_wait::wait_on_tasks(core.clone(), session.clone(), ask);
    Box::pin(async move {
        let (mut out, ext, media) = wait.await?;
        let rec = crate::fact::Rec {
            narrator: &core.narrator,
            session: Some(&session),
            turn: Some(&turn),
            to: crate::fact::To::Session(&core.bus, &session),
            store: &store,
        };
        // A panel that could not be ended here is ended by the next call, as any was before.
        let ended = theseus_store::blocking(|| end_if_over(&core, &rec, &p.id));
        let ended = ended.unwrap_or_else(|e| {
            tracing::warn!(error = %format!("{e:#}"), panel = %p.id, "a panel's end could not be written");
            None
        });
        let next = match ended {
            Some((over, text)) => {
                meta = meta_of(&over);
                text
            }
            None => format!(
                "Call task_panel with {{\"panel\": \"{}\"}} for its next step.",
                p.id
            ),
        };
        out.meta["panel"] = meta;
        out.text = format!("{head}\n\n{}\n\n{next}", out.text);
        Ok((out, ext, media))
    })
}

/// A panel as a call's meta tells it.
fn meta_of(p: &Panel) -> Value {
    json!({"panel": p.id, "round": p.round, "rounds": p.rounds, "ended": p.ended, "runs": p.runs, "verdicts": p.verdicts})
}

impl Core {
    /// The panels a stop cut off between their last report and their end: each ended now, once, off the start path. No call
    /// comes back for one: a stopped wait is answered as unknown, and is not run again.
    pub fn end_panels_after_serving(self: &Arc<Self>) {
        let core = Arc::downgrade(self);
        tokio::task::spawn_blocking(move || {
            let Some(core) = core.upgrade() else { return };
            if let Err(e) = end_left(&core) {
                tracing::warn!(error = %format!("{e:#}"), "the panels a stop left open could not be read");
            }
        });
    }
}

/// Every panel with nothing left to open that no call ended, ended.
fn end_left(core: &Core) -> anyhow::Result<()> {
    for id in &ids(&core.store)? {
        let Some(p) = read(&core.store, id).filter(|p| p.ended.is_none()) else {
            continue;
        };
        let rec = crate::fact::Rec {
            narrator: &core.narrator,
            session: Some(&p.session),
            turn: None,
            to: crate::fact::To::Session(&core.bus, &p.session),
            store: &core.store,
        };
        if let Err(e) = end_if_over(core, &rec, id) {
            tracing::warn!(error = %format!("{e:#}"), panel = id, "a panel a stop left open could not be ended");
        }
    }
    Ok(())
}

/// The panel `id` ended, when the wave it has open was its last and every task of it is over: as it stands then, and its
/// end's text. None while a task of the wave runs, or a wave or a round is left for the conversation to open. Without this only one more call ended a panel, and a
/// conversation that had every report made none: the panel stood as waiting on it for a day (issue 156).
fn end_if_over(
    core: &Core,
    rec: &crate::fact::Rec<'_>,
    id: &str,
) -> anyhow::Result<Option<(Panel, String)>> {
    let Some(mut p) = read(rec.store, id).filter(|p| p.ended.is_none() && !p.open.is_empty())
    else {
        return Ok(None);
    };
    for id in &p.open {
        if (core.kernel.execution(id)?).is_some_and(|e| !e.state.is_terminal()) {
            return Ok(None);
        }
    }
    judge_wave(rec.store, &core.kernel, &mut p);
    let told = std::mem::take(&mut p.open);
    p.wave += 1;
    if (p.waves.iter().skip(p.wave).flatten()).any(|r| p.rerun.contains(r)) {
        return Ok(None);
    }
    let Some(why) = round_end(&mut p) else {
        return Ok(None);
    };
    p.ended = Some(why.clone());
    let text = ended_text(rec.store, &core.kernel, &core.tools.scrubber, &p, &told);
    let step = Step {
        text: String::new(),
        what: "ended",
        detail: json!({"why": why}),
        wait: vec![],
    };
    save(rec, &p, &step)?;
    Ok(Some((p, text)))
}

/// The panel `a.panel` names in this conversation, or a new one from `a`'s roles.
fn load_or_new(
    tc: &TurnCtx<'_>,
    call_id: &str,
    a: &Args,
    profiles: &std::collections::BTreeMap<String, crate::session::TargetRef>,
) -> Result<Panel, String> {
    if let Some(id) = a.panel.as_deref().map(str::trim) {
        if !a.roles.is_empty() {
            return Err(
                "Give either `panel` (its next step) or `roles` (a new panel), not both.".into(),
            );
        }
        let p: Panel = tc
            .store
            .get_meta(&key(id))
            .map_err(|e| format!("{e:#}"))?
            .ok_or_else(|| format!("No panel is named {id}."))?;
        if p.session != tc.session_id {
            return Err(format!(
                "The panel {id} belongs to another conversation: only the one that set it up runs it."
            ));
        }
        return Ok(p);
    }
    let roles: Vec<Role> = a
        .roles
        .iter()
        .map(|r| Role {
            name: r.name.trim().into(),
            ..r.clone()
        })
        .collect();
    let waves = waves(&roles)?;
    // Every role's model is known before anything opens, not when its wave comes.
    for r in &roles {
        if let Some(name) = &r.profile {
            crate::check::named_profile(profiles, name)
                .map_err(|m| format!("The role {}: {m}", r.name))?;
        }
    }
    let rounds = a.rounds.unwrap_or(ROUNDS_DEFAULT).clamp(1, ROUNDS_MAX);
    let each_usd = carve(tc, &roles, rounds, a.budget_usd)?;
    let id = format!("pnl_{}", call_id.trim_start_matches("act_"));
    // A call run again after a crash finds the panel it set up.
    if let Ok(Some(p)) = tc.store.get_meta::<Panel>(&key(&id)) {
        return Ok(p);
    }
    Ok(Panel {
        id,
        title: a
            .title
            .clone()
            .filter(|t| !t.trim().is_empty())
            .unwrap_or_else(|| "panel".into()),
        session: tc.session_id.into(),
        rounds,
        round: 1,
        rerun: roles.iter().map(|r| r.name.clone()).collect(),
        roles,
        waves,
        wave: 0,
        open: vec![],
        runs: vec![],
        verdicts: vec![],
        each_usd,
        ended: None,
        objective: crate::task_fan_out::input_node(tc).ok(),
    })
}

/// Each task's carve: the total (asked, or half of what the session has left) over the most tasks the panel can
/// open.
fn carve(tc: &TurnCtx<'_>, roles: &[Role], rounds: u32, asked: Option<f64>) -> Result<f64, String> {
    let parent = tc
        .kernel
        .execution(tc.execution_id)
        .map_err(|e| format!("{e:#}"))?
        .ok_or("this session has no execution")?;
    let left = tc.kernel.room(&parent);
    let share_of = match tc.kernel.overdraws(&parent) {
        true => left.max(parent.budget.limit_micros),
        false => left,
    };
    let total = match asked {
        Some(b) => usd_to_micros(b).min(share_of),
        None => share_of / 2,
    };
    let checks = roles.iter().filter(|r| r.check_of.is_some()).count() as u64;
    let most = roles.len() as u64 + u64::from(rounds - 1) * checks * 2;
    let each = total / most.max(1);
    if each < usd_to_micros(0.01) {
        return Err(format!(
            "Not started: {} over the {most} tasks the panel may open is under a cent each. Give a larger \
             `budget_usd`, or fewer roles or rounds.",
            theseus_kernel::usd(total)
        ));
    }
    Ok(micros_to_usd(each))
}

/// What a step did, in words, and its row.
struct Step {
    text: String,
    what: &'static str,
    detail: Value,
    /// The tasks this step waits on: the wave it opened, or those of it still running.
    wait: Vec<String>,
}

/// One step: a wave still running is waited on again; a finished one is judged; then the next wave opens, or
/// the next round, or the panel ends.
fn advance(
    core: &Core,
    tc: &TurnCtx<'_>,
    call_id: &str,
    p: &mut Panel,
    because: Option<&str>,
) -> Result<Step, String> {
    if p.ended.is_some() {
        return Ok(Step {
            text: ended_text(tc.store, tc.kernel, tc.scrubber, p, &[]),
            what: "ended",
            detail: json!({}),
            wait: vec![],
        });
    }
    if !p.open.is_empty() {
        let running: Vec<String> = (p.open.iter())
            .filter(|id| {
                tc.kernel
                    .execution(id)
                    .ok()
                    .flatten()
                    .is_some_and(|e| !e.state.is_terminal())
            })
            .cloned()
            .collect();
        if !running.is_empty() {
            // The whole wave stays open, so a check that finished early is still judged with it.
            return Ok(Step {
                wait: running.clone(),
                text: format!(
                    "The panel \"{}\", round {} of {}: {} still running; waiting on them again.",
                    p.title,
                    p.round,
                    p.rounds,
                    crate::narrative::count(running.len() as u64, "task", "tasks")
                ),
                what: "waiting",
                detail: json!({"running": running}),
            });
        }
        judge_wave(tc.store, tc.kernel, p);
        p.open.clear();
        p.wave += 1;
    }
    loop {
        if p.wave >= p.waves.len() {
            if let Some(why) = round_end(p) {
                p.ended = Some(why.clone());
                return Ok(Step {
                    text: ended_text(tc.store, tc.kernel, tc.scrubber, p, &[]),
                    what: "ended",
                    detail: json!({"why": why}),
                    wait: vec![],
                });
            }
            continue;
        }
        let wave: Vec<String> = (p.waves[p.wave].iter())
            .filter(|r| p.rerun.contains(r))
            .cloned()
            .collect();
        if wave.is_empty() {
            p.wave += 1;
            continue;
        }
        return open_wave(core, tc, call_id, p, &wave, because);
    }
}

/// A round's end: none when another round runs (its roles set), else why the panel ends.
fn round_end(p: &mut Panel) -> Option<String> {
    let this: Vec<&Verdict> = p.verdicts.iter().filter(|v| v.round == p.round).collect();
    let failed: Vec<String> = (this.iter())
        .filter(|v| !v.pass)
        .map(|v| v.role.clone())
        .collect();
    if this.is_empty() {
        return Some(match p.roles.iter().any(|r| r.check_of.is_some()) {
            true => format!("no check reported in round {}", p.round),
            false => "it has no check, so one round is all it runs".into(),
        });
    }
    if failed.is_empty() {
        return Some(format!("every check passed in round {}", p.round));
    }
    if p.round >= p.rounds {
        return Some(format!(
            "its {} rounds ran out with {} not passed",
            p.rounds,
            failed.join(", ")
        ));
    }
    // The roles a check failed, every role that starts after one of them, and every check of any of those: a
    // rewrite is checked again by each of its checks, and no report downstream of it stays on the old work.
    let mut rerun: Vec<String> = (failed.iter())
        .filter_map(|c| p.role(c).and_then(|r| r.check_of.clone()))
        .collect();
    loop {
        let more: Vec<String> = (p.roles.iter())
            .filter(|r| r.check_of.is_none() && !rerun.contains(&r.name))
            .filter(|r| r.after.iter().any(|a| rerun.contains(a)))
            .map(|r| r.name.clone())
            .collect();
        if more.is_empty() {
            break;
        }
        rerun.extend(more);
    }
    let checks: Vec<String> = (p.roles.iter())
        .filter(|r| r.check_of.as_ref().is_some_and(|c| rerun.contains(c)))
        .map(|r| r.name.clone())
        .collect();
    rerun.extend(checks);
    p.round += 1;
    p.wave = 0;
    p.rerun = rerun;
    None
}

/// The checks of the finished wave, judged by the forms they filled in.
fn judge_wave(store: &crate::store::Store, kernel: &theseus_kernel::Kernel, p: &mut Panel) {
    let runs: Vec<Run> = (p.runs.iter())
        .filter(|r| r.round == p.round && p.open.contains(&r.execution))
        .cloned()
        .collect();
    for r in runs {
        let Some(role) = p.role(&r.role) else {
            continue;
        };
        if role.check_of.is_none() {
            continue;
        }
        // One that was stopped, or failed, has not voted, whatever its form says.
        let done = (kernel.execution(&r.execution).ok().flatten())
            .is_some_and(|e| e.state == theseus_kernel::ExecState::Complete);
        let form = given(store, &r.session, Owed::PanelCheck).filter(|_| done);
        let (pass, line) = verdict_of(form.as_ref());
        p.verdicts.push(Verdict {
            role: r.role.clone(),
            round: r.round,
            pass,
            line,
        });
    }
}

/// The text of `run`'s report, if it finished with one.
fn report_of(
    store: &crate::store::Store,
    kernel: &theseus_kernel::Kernel,
    run: &Run,
) -> Option<String> {
    crate::task::load_report(store, kernel, &run.execution)
        .ok()
        .flatten()
        .and_then(|r| r.text)
}

/// The messages role `name` is sent as it opens in this round: its `after` roles' latest reports, and in a later
/// round its own previous report and the reviews that failed it.
fn messages_for(tc: &TurnCtx<'_>, p: &Panel, name: &str) -> Vec<(Run, &'static str, String)> {
    let mut out = Vec::new();
    let Some(role) = p.role(name) else {
        return out;
    };
    if role.check_of.is_some() {
        // A check is blind: it reads the claim alone, and no message.
        return out;
    }
    if p.round > 1 {
        if let Some(prev) = p.latest(name) {
            if let Some(t) = report_of(tc.store, tc.kernel, prev) {
                out.push((prev.clone(), "report", t));
            }
        }
        let reviewers: Vec<&Role> = (p.roles.iter())
            .filter(|r| r.check_of.as_deref() == Some(name))
            .collect();
        for r in reviewers {
            let failed =
                (p.verdicts.iter()).find(|v| v.role == r.name && v.round == p.round - 1 && !v.pass);
            if let (Some(v), Some(run)) = (failed, p.latest(&r.name)) {
                // Its findings are on its form, and may be nowhere in its report.
                let report = report_of(tc.store, tc.kernel, run).into_iter();
                let said: Vec<String> = report.chain([v.line.clone()]).collect();
                out.push((run.clone(), "review", said.join("\n\n")));
            }
        }
    }
    for a in &role.after {
        if let Some(run) = p.latest(a) {
            if let Some(t) = report_of(tc.store, tc.kernel, run) {
                out.push((run.clone(), "report", t));
            }
        }
    }
    out
}

/// The brief a role's task reads: the panel's line, then the role's brief, then a check's verdict rule.
fn brief_for(p: &Panel, role: &Role) -> String {
    let others: Vec<String> = (p.roles.iter())
        .filter(|r| r.name != role.name)
        .map(|r| match &r.check_of {
            Some(c) => format!("{} (reviews {c})", r.name),
            None => r.name.clone(),
        })
        .collect();
    let may = p.allowed(&role.name);
    let head = format!(
        "[Panel \"{}\", round {} of {}. You are its {}. The other roles: {}. {}]",
        p.title,
        p.round,
        p.rounds,
        role.name,
        if others.is_empty() { "none".into() } else { others.join(", ") },
        match (role.check_of.is_some(), may.is_empty()) {
            (true, _) => "You review blind: you see the work's report as a claim, and nothing of how it was done."
                .to_string(),
            (false, true) => "You message no other role; their reports reach you as messages.".into(),
            (false, false) => format!(
                "You may message {} with task_message (to: the role's name); messages from other roles reach \
                 you as outside text.",
                may.join(", ")
            ),
        }
    );
    let tail = match &role.check_of {
        Some(c) => format!(
            "\n\nWrite your report, and give your verdict with `verdict_give`: `pass` if {c}'s claim holds as it stands, \
             or `fail` with the findings {c} must address, one reason each. Without it the review counts as not passed."
        ),
        // It runs again because of a review: its report says what that changed, and the panel's card shows the line.
        None if p.round > 1 => "\n\nYou reported before, and a review sent the work back. In your report, give one line \
             that starts with `Changed:` and says what you changed because of the review."
            .into(),
        None => String::new(),
    };
    format!("{head}\n\n{}{tail}", role.brief.trim())
}

/// The `task.create` input of role `role`'s task in this round.
fn input_for(
    tc: &TurnCtx<'_>,
    p: &Panel,
    role: &Role,
    because: Option<&str>,
) -> Result<Value, String> {
    let mut input = json!({
        "brief": brief_for(p, role),
        "title": theseus_protocol::work::panel::title(&p.title, &role.name, p.round),
        // Every role is visible from the start: Discord gives a long task its own channel at once.
        "expect": "long",
        "budget_usd": p.each_usd,
        "fidelity_ack": true,
    });
    if let Some(b) = because {
        input["because"] = json!(b);
    }
    if let Some(prof) = &role.profile {
        input["profile"] = json!(prof);
    }
    match &role.check_of {
        Some(c) => {
            let target = p
                .latest(c)
                .ok_or_else(|| format!("{c} has no task to check"))?;
            input["check_of"] = json!(target.session);
            if let Some(arr) = &role.arrangement {
                input["arrangement"] = arr.clone();
            }
        }
        None => {
            let arr = match &role.arrangement {
                Some(arr) => arr.clone(),
                None => {
                    let node = match &p.objective {
                        Some(n) => n.clone(),
                        None => crate::task_fan_out::input_node(tc)?,
                    };
                    json!({"pieces": [{"node": node, "role": "objective"}]})
                }
            };
            input["arrangement"] = arr;
        }
    }
    Ok(input)
}

/// The records that put role `name`'s messages in the inbox of `session` (its task to be), and mark it the
/// panel's: none twice, so a call run again sends nothing again.
fn inbox_for(
    tc: &TurnCtx<'_>,
    p: &Panel,
    name: &str,
    open_id: &str,
    session: &str,
) -> Result<Vec<NewRecord>, String> {
    let mut records = Vec::new();
    let had = crate::task_message::all(tc.store, session);
    for (n, (from, kind, text)) in messages_for(tc, p, name).into_iter().enumerate() {
        let m = Sent {
            id: format!("tmsg_{}_{n}", open_id.trim_start_matches("act_")),
            from: from.session.clone(),
            from_short: crate::task::short(&from.session),
            role: Some(from.role.clone()),
            kind: kind.into(),
            text,
            at_ms: tc.kernel.now_ms(),
            source: crate::task::load_report(tc.store, tc.kernel, &from.execution)
                .ok()
                .flatten()
                .and_then(|r| r.node),
            marks: None,
            say: None,
        };
        if had.iter().any(|x| x.id == m.id) {
            continue;
        }
        records
            .extend(crate::task_message::sent_records(session, &m).map_err(|e| format!("{e:#}"))?);
    }
    records.push(
        NewRecord::json(
            kinds::META,
            Some(&member_key(session)),
            &Member {
                panel: p.id.clone(),
                role: name.into(),
            },
        )
        .map_err(|e| format!("{e:#}"))?,
    );
    Ok(records)
}

/// Open the wave `wave` of the panel's round: each role's task through `task::create`, the one path, with its
/// messages put in its inbox first.
fn open_wave(
    core: &Core,
    tc: &TurnCtx<'_>,
    call_id: &str,
    p: &mut Panel,
    wave: &[String],
    because: Option<&str>,
) -> Result<Step, String> {
    let mut lines = Vec::new();
    let mut failed = Vec::new();
    for (k, name) in wave.iter().enumerate() {
        let Some(role) = p.role(name).cloned() else {
            continue;
        };
        // Unique by round and wave: a step run again after a crash opens the next wave under new ids.
        let open_id = format!("{call_id}r{}w{}p{k}", p.round, p.wave);
        let (_, session) = theseus_kernel::task_ids(&open_id);
        let input = match input_for(tc, p, &role, because) {
            Ok(i) => i,
            Err(e) => {
                failed.push(format!("{name}: {e}"));
                continue;
            }
        };
        // Its messages, in its inbox before its first turn: outside text from the roles that wrote them.
        let records = inbox_for(tc, p, name, &open_id, &session)?;
        tc.store.append(&records).map_err(|e| format!("{e:#}"))?;
        let done = crate::task::create(
            tc,
            &input,
            (call_id, &open_id, None),
            (
                &core.tools.profiles,
                (&core.tools.routines, &core.tools.projects),
            ),
            &core.tools.forecasts,
            None,
        );
        match done {
            Ok(d) => {
                let get = |k: &str| d.meta[k].as_str().unwrap_or_default().to_string();
                let run = Run {
                    role: name.clone(),
                    round: p.round,
                    session: get("task_id"),
                    execution: get("execution_id"),
                };
                lines.push(format!(
                    "{name}: task {}{}",
                    crate::task::short(&run.session),
                    role.profile
                        .as_deref()
                        .map(|m| format!(" on {m}"))
                        .unwrap_or_default()
                ));
                if !p.runs.contains(&run) {
                    p.runs.push(run.clone());
                }
                p.open.push(run.execution);
            }
            Err(e) => failed.push(format!("{name}: {e}")),
        }
    }
    if p.open.is_empty() {
        // Nothing of the wave opened: the panel cannot go on.
        let why = format!(
            "its round {} could not start: {}",
            p.round,
            failed.join("; ")
        );
        p.ended = Some(why.clone());
        return Ok(Step {
            text: ended_text(tc.store, tc.kernel, tc.scrubber, p, &[]),
            what: "ended",
            detail: json!({"why": why}),
            wait: vec![],
        });
    }
    let mut text = format!(
        "The panel \"{}\" ({}), round {} of {}: started {}. Each task's budget is {}.",
        p.title,
        p.id,
        p.round,
        p.rounds,
        lines.join("; "),
        theseus_kernel::usd(usd_to_micros(p.each_usd))
    );
    for f in &failed {
        text.push_str(&format!("\nNot started: {f}"));
    }
    Ok(Step {
        text,
        what: if p.runs.len() == p.open.len() {
            "opened"
        } else {
            "wave"
        },
        detail: json!({"wave": wave, "failed": failed}),
        wait: p.open.clone(),
    })
}

/// The panel's end, as its last result says it: why, every verdict, and each role's last report but those of the tasks
/// `told`, which the same result has just brought in whole.
fn ended_text(
    store: &crate::store::Store,
    kernel: &theseus_kernel::Kernel,
    scrubber: &crate::scrub::Scrubber,
    p: &Panel,
    told: &[String],
) -> String {
    let why = p.ended.as_deref().unwrap_or("it is over");
    let mut out = format!(
        "The panel \"{}\" ({}) ended: {why}. It ran {} over {}.",
        p.title,
        p.id,
        crate::narrative::count(p.runs.len() as u64, "task", "tasks"),
        crate::narrative::count(u64::from(p.round), "round", "rounds"),
    );
    if !p.verdicts.is_empty() {
        out.push_str("\n\nVerdicts:");
        for v in &p.verdicts {
            out.push_str(&format!(
                "\n- round {}, {}: {} ({})",
                v.round,
                v.role,
                if v.pass { "pass" } else { "not passed" },
                v.line
            ));
        }
    }
    out.push_str("\n\nEach role's last report:");
    for r in &p.roles {
        let Some(run) = p.latest(&r.name) else {
            out.push_str(&format!("\n\n## {}\n(never ran)", r.name));
            continue;
        };
        if told.contains(&run.execution) {
            let short = crate::task::short(&run.session);
            out.push_str(&format!(
                "\n\n## {} (task {short}, round {})\n(its report is above)",
                r.name, run.round
            ));
            continue;
        }
        let text = report_of(store, kernel, run).unwrap_or_else(|| "(no report)".into());
        let (cut, _) = crate::toolrun::cap(
            &text,
            END_REPORT_CHARS,
            |_| {
                format!(
                    "the whole report is task {}'s",
                    crate::task::short(&run.session)
                )
            },
            &scrubber.cuts(),
        );
        out.push_str(&format!(
            "\n\n## {} (task {}, round {})\n{}",
            r.name,
            crate::task::short(&run.session),
            run.round,
            crate::view::text::labels::wrap_outside(
                Some(&format!("task {}", crate::task::short(&run.session))),
                &cut
            )
        ));
    }
    out
}

/// The panel's state and its step's row, in one frame.
fn save(rec: &crate::fact::Rec<'_>, p: &Panel, step: &Step) -> anyhow::Result<()> {
    let fact = crate::fact::task_message::TaskPanelStep {
        panel: &p.id,
        title: &p.title,
        step: step.what,
        round: p.round,
        detail: step.detail.clone(),
    };
    let records = vec![
        NewRecord::json(kinds::META, Some(&key(&p.id)), p)?,
        rec.row(&fact)?,
    ];
    rec.store.append(&records)?;
    rec.announce(&fact);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn role(name: &str) -> Role {
        Role {
            name: name.into(),
            brief: "do it".into(),
            profile: None,
            arrangement: None,
            may_message: vec![],
            after: vec![],
            check_of: None,
        }
    }

    #[test]
    fn roles_fall_into_waves_by_after_and_check_of() {
        let mut writer = role("writer");
        writer.after = vec!["architect".into()];
        let mut reviewer = role("reviewer");
        reviewer.check_of = Some("writer".into());
        let w = waves(&[role("architect"), writer, reviewer]).unwrap();
        assert_eq!(w, vec![vec!["architect"], vec!["writer"], vec!["reviewer"]]);
    }

    #[test]
    fn a_circle_an_unknown_role_and_a_check_of_a_check_are_refused() {
        let mut a = role("a");
        a.after = vec!["b".into()];
        let mut b = role("b");
        b.after = vec!["a".into()];
        assert!(waves(&[a, b]).unwrap_err().contains("circle"));
        let mut c = role("c");
        c.may_message = vec!["nobody".into()];
        assert!(waves(&[c]).unwrap_err().contains("no role"));
        let mut r1 = role("r1");
        r1.check_of = Some("w".into());
        let mut r2 = role("r2");
        r2.check_of = Some("r1".into());
        assert!(waves(&[role("w"), r1, r2])
            .unwrap_err()
            .contains("is a check"));
    }

    #[test]
    fn the_menu_only_names_are_the_two_tools_wire_names() {
        assert_eq!(
            crate::task_wait::MENU_ONLY,
            [
                theseus_tools::wire_name(crate::task::MESSAGE).as_str(),
                theseus_tools::wire_name(crate::task::PANEL).as_str()
            ]
        );
    }

    #[test]
    fn a_verdict_is_what_the_form_says_and_none_is_no_pass() {
        let form = |v: &str, why: &[&str]| Form {
            lines: None,
            verdict: v.into(),
            reasons: why.iter().map(|w| (*w).to_string()).collect(),
            checked: None,
            tests: vec![],
        };
        assert_eq!(
            verdict_of(Some(&form("pass", &[]))),
            (true, "VERDICT: pass".into())
        );
        let (pass, line) = verdict_of(Some(&form("fail", &["a crash loses the set"])));
        assert_eq!(
            (pass, line.as_str()),
            (false, "VERDICT: fail, a crash loses the set")
        );
        assert_eq!(finding_of(&line).as_deref(), Some("a crash loses the set"));
        assert_eq!(finding_of(&verdict_of(None).1), None);
        assert!(!verdict_of(None).0);
    }

    #[test]
    fn a_verdicts_finding_is_what_stands_beside_it() {
        let is = |line: &str, want: Option<&str>| assert_eq!(finding_of(line).as_deref(), want);
        is(
            "VERDICT: fail, a crash loses the set",
            Some("a crash loses the set"),
        );
        is("VERDICT: fail", None);
        is(
            "VERDICT: pass. The figures hold.",
            Some("The figures hold."),
        );
        is("no VERDICT line: counted as not passed", None);
    }

    #[test]
    fn a_role_messages_the_working_roles_or_its_own_list() {
        let mut writer = role("writer");
        writer.may_message = vec!["architect".into()];
        let mut reviewer = role("reviewer");
        reviewer.check_of = Some("writer".into());
        let p = Panel {
            id: "pnl_x".into(),
            title: "t".into(),
            session: "ses_p".into(),
            rounds: 2,
            round: 1,
            roles: vec![role("architect"), writer, reviewer],
            waves: vec![],
            wave: 0,
            rerun: vec![],
            open: vec![],
            runs: vec![],
            verdicts: vec![],
            each_usd: 1.0,
            ended: None,
            objective: None,
        };
        assert_eq!(p.allowed("architect"), vec!["writer".to_string()]);
        assert!(p.may_message("writer", "architect"));
        assert!(
            !p.may_message("architect", "reviewer"),
            "a check takes no role's message"
        );
        assert!(!p.may_message("writer", "reviewer"));
    }
}

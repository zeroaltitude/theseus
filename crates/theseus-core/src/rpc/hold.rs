//! The owner steers the work from chat (issue 325): "pause everything", "pause <task>", "resume", "stop <task>", in his DM
//! and any place he is alone in. The daemon does it and answers itself: no model is asked, and none has to answer first.
//!
//! - **Everything** is one record, META [`KEY`], told to the kernel (`Kernel::hold_all`) at a start and at each change. It
//!   lies over the holds of single tasks (`task_pause.rs`) and changes none: what he paused by itself stays so at the resume.
//! - **Held**: each task and all below it park at their next loop, and a wait of theirs ends; the driver takes none on,
//!   whatever wakes it (a job's result, an answered card, a restart); no wake, routine or question's time falls due; no self
//!   build, review or join begins, and one under way stands still (`TurnRunner::stand_still`). A call already made ends. His own message is answered, and his own reminders come.
//! - **Quiet**: what would tell him something waits in the outbox (`Outbox::waits`), and is one summary at the resume.
//! - **The words are commands**, exact ones ([`words`]). Anything else is the model's to read, with [`TOOL`] for the same acts.

use std::sync::Arc;

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use theseus_kernel::{Action, ExecState, Execution, SessionKind, BUDGET_TOOL, PROVIDER_TOOL};
use theseus_protocol::method;
use theseus_store::{kinds, NewRecord};
use theseus_tools::{
    AsyncMediaRun, Backend, Plan, Retry, Tool, ToolClass, ToolCtx, ToolFailure, ToolOutput,
};

use super::confirms::Act as Judged;
use super::Core;
use crate::approval::Answerer;
use crate::config_change::wall;
use crate::fact::{self, task_pause::TaskPaused, task_pause::TaskResumed};
use crate::session::SessionRecord;
use crate::toolrun::TurnCtx;

pub(super) const KEY: &str = "work.held";
/// All work, as the one thing named.
pub const ALL: &str = "everything";
/// New builds of self-improvement alone (`rsi/pause.rs`).
const SELF: &str = "self";
pub const TOOL: &str = "work.hold";
const DO: &str = "pause, resume and stop work";

/// The hold of everything, as it was last set.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct Held {
    pub on: bool,
    pub at_ms: u64,
    /// When it was let go.
    pub until_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Act {
    Pause,
    Resume,
    Stop,
}

/// One act, and what it names: [`ALL`], or a task. It is the tool's input too.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ask {
    pub act: Act,
    #[serde(default = "all")]
    pub what: String,
}

fn all() -> String {
    ALL.into()
}

/// The command `text` is, if it is one.
pub fn words(text: &str) -> Option<Ask> {
    let t = text.trim().trim_start_matches('/');
    let t = t.trim_end_matches(['.', '!']);
    let (verb, rest) = t.split_once(char::is_whitespace).unwrap_or((t, ""));
    let what = match rest.trim().to_lowercase().as_str() {
        "" | ALL | "all" | "all tasks" | "all running tasks" => all(),
        _ => rest.trim().to_string(),
    };
    let act = match verb.to_lowercase().as_str() {
        "pause" => Act::Pause,
        "resume" => Act::Resume,
        "stop" if what != ALL => Act::Stop,
        _ => return None,
    };
    (!what.contains('\n')).then_some(Ask { act, what })
}

impl Core {
    /// The hold of everything as the store has it.
    pub fn work_held(&self) -> Held {
        self.store.get_meta(KEY).ok().flatten().unwrap_or_default()
    }

    /// `text` as a command of his: the answer, or none where it is no command, he is not alone here, or no task is meant.
    pub async fn steer_words(&self, text: &str, who: &Answerer) -> Option<String> {
        let ask = words(text)?;
        let his = crate::places::owner_in_private(who, &self.runner.place_rule, &self.cfg).is_ok();
        if !his || who.agent.is_some() {
            return None;
        }
        let said = self.steer(&ask, who, None).await;
        said.unwrap_or_else(|e| Some(format!("⚠️ Nothing changed: {e:#}")))
    }

    /// Do `ask` for `who`; `asking` is the execution whose turn asks, if one does. None: nothing it names is there.
    async fn steer(
        &self,
        ask: &Ask,
        who: &Answerer,
        asking: Option<&str>,
    ) -> Result<Option<String>> {
        if ask.what == ALL {
            return self.steer_all(ask.act == Act::Pause, who, asking);
        }
        self.may_steer(who)?;
        let Some(e) = self.task_meant(&ask.what)? else {
            return Ok(None);
        };
        let (name, short) = (
            self.names_of(std::slice::from_ref(&e)),
            crate::task::short(&e.session_id),
        );
        let mut all = self.live_tasks(Some(&e.id))?;
        let with = match all.is_empty() {
            true => String::new(),
            false => format!(", with what it started: {}", self.names_of(&all)),
        };
        let paused = self.runner.task_paused(&e.session_id);
        Ok(Some(match ask.act {
            Act::Pause => {
                self.pause_task(&e.id, true, who)?;
                all.push(e);
                let ends = self.finishing(&all, asking);
                format!("⏸️ Paused: {name}{with}.{ends}\n`resume {short}` lets it go on.")
            }
            Act::Stop => {
                let by = &who.label;
                self.cancel_tasks_under(&e.id, by, &mut Vec::new()).await?;
                self.cancel_execution(&e.id, by).await?;
                format!("⏹️ Stopped: {name}{with}. It does not go on; what it wrote stays.")
            }
            Act::Resume if !paused => format!("{name} is not paused."),
            Act::Resume if self.waits_on_answer(&e) => {
                self.let_below_go(&e)?;
                format!("{name} waits on your answer to its question: answer that, and it goes on.")
            }
            Act::Resume => {
                self.pause_task(&e.id, false, who)?;
                match self.runner.task_paused(&e.session_id) {
                    true => format!("{name} goes on with what holds it: a task above it, or everything (`resume`)."),
                    false => format!("▶️ Going on: {name}."),
                }
            }
        }))
    }

    fn may_steer(&self, who: &Answerer) -> Result<()> {
        let (method, what) = (method::TASK_PAUSE, "Steering the work");
        self.judge_act(who, Judged::Session { method, what })
    }

    /// Hold everything, or let go what is held: the hold of everything where there is one, else the tasks he paused one by
    /// one. None: nothing was held.
    pub(super) fn steer_all(
        &self,
        on: bool,
        who: &Answerer,
        asking: Option<&str>,
    ) -> Result<Option<String>> {
        self.may_steer(who)?;
        let _one = self.store.lock_task(KEY);
        let was = self.work_held();
        let (alone, rest): (Vec<Execution>, Vec<Execution>) = (self.live_tasks(None)?.into_iter())
            .partition(|e| self.runner.held_itself(&e.session_id));
        let now = self.kernel.now_ms();
        if on {
            if !was.on {
                let held = Held {
                    on,
                    at_ms: now,
                    until_ms: 0,
                };
                self.write_held(&held, &rest, &who.label)?;
            }
            let held = match rest.is_empty() {
                true => "No task was running.".to_string(),
                false => format!("Held: {}.", self.names_of(&rest)),
            };
            let ends = self.finishing(&self.kernel.open_executions()?, asking);
            return Ok(Some(format!(
                "⏸️ Everything is paused. {held} Self-improvement stands still, no wake, routine or join begins, and \
                 nothing is posted until you resume but your own reminders and a serious alert.{ends}\n`resume` lets it all go on."
            )));
        }
        let (mut still, mut go) = (alone, rest);
        if was.on {
            let gone = Held {
                on,
                until_ms: now,
                ..was
            };
            self.write_held(&gone, &go, &who.label)?;
            self.rsi.pipeline.kick();
            let held = |e: &Execution| self.runner.task_paused(&e.session_id);
            let (more, goes) = go.into_iter().partition(held);
            go = goes;
            still.extend::<Vec<Execution>>(more);
        } else {
            (still, go) = still.into_iter().partition(|e| self.waits_on_answer(e));
            for e in &go {
                self.pause_task(&e.id, on, who)?;
            }
            for e in &still {
                self.let_below_go(e)?;
            }
            if go.is_empty() && still.is_empty() {
                return Ok(None);
            }
        }
        let goes = match go.is_empty() {
            true => "nothing was running".into(),
            false => self.names_of(&go),
        };
        let mut out = format!("▶️ Going on: {goes}.");
        if !still.is_empty() {
            let still = self.names_of(&still);
            out += &format!(
                "\nStill paused: {still}. `resume <task>` lets one go on, or your answer where it asks."
            );
        }
        Ok(Some(out))
    }

    /// Whether `e` is held for a question of its own: a pursuit's, or one about its budget.
    fn waits_on_answer(&self, e: &Execution) -> bool {
        let p = crate::pursuit::read(&self.store, &e.session_id);
        let waits = crate::pursuit::State::WaitingHuman;
        (p.ok().flatten()).is_some_and(|p| p.is_open() && p.state == waits)
            || self.runner.asks_twice(&e.id)
    }

    /// What the pursuit `e` started goes on, where he had paused that too; it waits on his answer itself.
    fn let_below_go(&self, e: &Execution) -> Result<()> {
        let _lock = self.pursuit_lock(&e.id)?;
        if self.pause_over_question(&e.session_id, false)? {
            self.holds_changed();
        }
        Ok(())
    }

    /// The hold's record with a row for each task it changes, and the resume's summary of what waited, in one frame; then
    /// what the summary stands for is settled, and the kernel and the waits hear of it.
    fn write_held(&self, held: &Held, changed: &[Execution], by: &str) -> Result<()> {
        let mut frame = vec![NewRecord::json(kinds::META, Some(KEY), held)?];
        for e in changed {
            let (task, session_id) = (e.id.as_str(), e.session_id.as_str());
            frame.push(match held.on {
                true => fact::row(
                    &TaskPaused {
                        task,
                        session_id,
                        by,
                    },
                    Some(session_id),
                    None,
                )?,
                false => fact::row(
                    &TaskResumed {
                        task,
                        session_id,
                        by,
                    },
                    Some(session_id),
                    None,
                )?,
            });
        }
        let (posts, lines) = match held.on {
            true => Default::default(),
            false => self.outbox.waited()?,
        };
        let mut summary = None;
        if !lines.is_empty() {
            let text = format!("While everything was paused:\n- {}", lines.join("\n- "));
            let (post, more) = self.outbox.stage_to_operator(
                None,
                json!({"kind": "notice", "text": text, crate::outbox::ANNOUNCE_KEY: false}),
            )?;
            frame.extend(more);
            summary = Some(post);
        }
        self.store.append(&frame)?;
        if let Some(post) = &summary {
            self.outbox.posted(post);
        }
        self.outbox.summed_up(&posts)?;
        self.kernel.hold_all(held.on.then_some(held.at_ms));
        self.holds_changed();
        Ok(())
    }

    /// The waits of the tasks held now end, and whoever delivers or drives looks again.
    pub(super) fn holds_changed(&self) {
        let steers = &self.runner.tools.job_waits.steers;
        steers.hold(|s| self.runner.task_paused(s));
        self.outbox.look_again();
        self.admission.notify_waiters();
    }

    /// Whether self-improvement's own turns stand still: he holds everything, or its kill switch is halted.
    pub(crate) fn self_still(&self) -> bool {
        self.kernel.held_since().is_some() || self.self_halted()
    }

    /// Whether somebody halted self-improvement. A switch nobody moved yet starts nothing, and has nothing to hold.
    pub(crate) fn self_halted(&self) -> bool {
        matches!(self.rsi.current(&self.store), Ok(Some(r)) if r.halted)
    }

    /// Whether the driver leaves `e` where it is: a held task, whatever woke it; while everything is held a conversation
    /// too, but for what he asked or answered there since.
    pub(crate) fn held_back(&self, e: &Execution) -> bool {
        if e.kind == SessionKind::Task {
            return self.runner.task_paused(&e.session_id);
        }
        // Self-improvement's own: nothing in it is his word.
        if e.authority.principal == crate::rsi::SELF_PRINCIPAL {
            return self.self_still();
        }
        let Some(at) = self.kernel.held_since() else {
            return false;
        };
        let since = |a: &Action| {
            let after = |t: Option<u64>| t.is_some_and(|t| t >= at);
            let answered = a.dispatched_at_ms.is_none() || a.tool == BUDGET_TOOL;
            a.planned_at_ms >= at
                || after(a.authorized_at_ms)
                || (answered && after(a.settled_at_ms))
        };
        let queued = (e.queued_results.iter()).filter_map(|c| self.kernel.action(c).ok().flatten());
        let open = self.kernel.unsettled_actions(&e.id).unwrap_or_default();
        !queued.chain(open).any(|a| since(&a))
    }

    /// The tasks that have not ended, below `under` where it is given, the oldest first.
    fn live_tasks(&self, under: Option<&str>) -> Result<Vec<Execution>> {
        let mut all = match under {
            Some(id) => self.kernel.task_tree(id)?,
            None => self.kernel.open_executions()?,
        };
        all.retain(|e| e.kind == SessionKind::Task && !e.state.is_terminal());
        all.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(all)
    }

    /// The running task he means by `name`: its id or the end of it, or its whole title.
    fn task_meant(&self, name: &str) -> Result<Option<Execution>> {
        let mut live = self.live_tasks(None)?;
        if let Ok(e) = crate::task::resolve(&live, name) {
            return Ok(Some(e.clone()));
        }
        let name = name.trim_matches('"').to_lowercase();
        live.retain(|e| self.title(e).to_lowercase() == name);
        Ok(live.pop().filter(|_| live.is_empty()))
    }

    fn title(&self, e: &Execution) -> String {
        let rec = self.store.get_session::<SessionRecord>(&e.session_id);
        let title = rec.ok().flatten().and_then(|s| s.title.or(s.label));
        title.unwrap_or_else(|| "no title".into())
    }

    fn names_of(&self, all: &[Execution]) -> String {
        let short = |e: &Execution| crate::task::short(&e.session_id);
        let one = |e: &Execution| format!("\"{}\" (`{}`)", self.title(e), short(e));
        let first: Vec<String> = all.iter().take(10).map(one).collect();
        match all.len() - first.len() {
            0 => first.join(", "),
            more => format!("{} and {more} more", first.join(", ")),
        }
    }

    /// What of `open` was begun already and ends by itself, in words.
    fn finishing(&self, open: &[Execution], asking: Option<&str>) -> String {
        let (mut calls, mut jobs, mut says) = (0, Vec::new(), Vec::new());
        for e in open.iter().filter(|e| Some(&*e.id) != asking) {
            let out = e.outstanding.iter();
            for a in out.filter_map(|c| self.kernel.action(c).ok().flatten()) {
                match a.tool.as_str() {
                    PROVIDER_TOOL => calls += 1,
                    t if t.starts_with("proc.") => jobs.push(e.clone()),
                    _ => {}
                }
            }
            let own = e.authority.principal == crate::rsi::SELF_PRINCIPAL;
            if e.kind != SessionKind::Task && e.state == ExecState::Running && !own {
                says.push(format!(
                    "the answer in \"{}\" (`/stop` there ends it)",
                    self.title(e)
                ));
            }
        }
        if calls > 0 {
            says.push(format!("{calls} call(s) to a model"));
        }
        if !jobs.is_empty() {
            let n = jobs.len();
            jobs.dedup_by(|a, b| a.id == b.id);
            says.push(format!("{n} job(s) of {}", self.names_of(&jobs)));
        }
        if self.rsi.pipeline.joins.try_lock().is_err() {
            says.push("a self-improvement review or join that had begun".into());
        }
        match says.is_empty() {
            true => String::new(),
            false => format!(
                "\nStill finishing: {}. Nobody goes on because of it.",
                says.join("; ")
            ),
        }
    }
}

/// The same acts for a model he asked in other words.
pub struct HoldTool;

impl HoldTool {
    fn ask(input: &Value) -> Result<Ask, String> {
        let ask: Ask =
            serde_json::from_value(input.clone()).map_err(|e| format!("invalid input: {e}"))?;
        match ask.act == Act::Stop && [ALL, SELF].contains(&&*ask.what) {
            true => Err("stop takes one task, in `what`".into()),
            false => Ok(ask),
        }
    }
}

impl Tool for HoldTool {
    fn name(&self) -> &str {
        TOOL
    }

    fn description(&self) -> &str {
        "Pause, resume or stop work at once, when the owner asks for it in his own private conversation. `what` is \
         \"everything\" (the default: all tasks, wakes, routines and self-improvement), a task's id or whole title, or \
         \"self\" (only new self-improvement builds). Theseus answers him itself."
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "act": {"type": "string", "enum": ["pause", "resume", "stop"]},
                "what": {"type": "string"}
            },
            "required": ["act"],
            "additionalProperties": false
        })
    }

    fn class(&self) -> ToolClass {
        ToolClass::Write
    }

    fn backend(&self) -> Backend {
        Backend::Async
    }

    fn retry(&self) -> Retry {
        Retry::NonRepeatable
    }

    fn plan(&self, input: &Value, _: &ToolCtx) -> Result<Plan, String> {
        let ask = Self::ask(input)?;
        Ok(Plan {
            summary: format!("{:?} {}", ask.act, ask.what).to_lowercase(),
            ..Default::default()
        })
    }
}

/// The tool's call: in his own place, in a turn that his own message led to.
pub fn run(core: Option<Arc<Core>>, tc: &TurnCtx<'_>, input: &Value) -> AsyncMediaRun {
    let ask = match wall::refusal(tc) {
        Some(why) => Err(wall::words(why, TOOL, DO)),
        None if tc.task.is_some() || tc.sink.agent.is_some() || !tc.owners_doing() => Err(format!(
            "{TOOL} can {DO} only where the owner himself asked for it"
        )),
        None => HoldTool::ask(input),
    };
    let (session, exec) = (tc.session_id.to_string(), tc.execution_id.to_string());
    Box::pin(async move {
        let (ask, core) = (ask.map_err(ToolFailure::new)?, core);
        let core = core.ok_or_else(|| ToolFailure::new("the core is not there"))?;
        let said = match (ask.what.as_str(), ask.act) {
            (SELF, act) => {
                let r = core.self_pause_apply(act == Act::Resume, None, crate::turn::OPERATOR);
                let held = r
                    .words
                    .map(|w| format!("New self-improvement builds are {w}."));
                Ok(held.or_else(|| Some("New self-improvement builds may start.".into())))
            }
            _ => {
                let who = Answerer {
                    label: crate::turn::OPERATOR.into(),
                    surface: crate::approval::Surface::Cli,
                    discord: None,
                    agent: None,
                };
                core.steer(&ask, &who, Some(&exec)).await
            }
        };
        let said = said
            .map_err(|e| ToolFailure::new(format!("nothing changed: {e:#}")))?
            .ok_or_else(|| {
                ToolFailure::new("nothing changed: nothing like that is running or paused")
            })?;
        let body = json!({"kind": "notice", "text": said, crate::outbox::NOW_KEY: true});
        let text = match core.outbox.post_for(&session, &exec, body) {
            Ok(Some(_)) => {
                format!("Done, and he has been told in these words; add nothing to them:\n{said}")
            }
            _ => format!("Done. Tell him this as it stands:\n{said}"),
        };
        Ok((
            ToolOutput {
                text,
                meta: json!({}),
            },
            None,
            None,
        ))
    })
}

#[cfg(test)]
#[path = "tests_hold.rs"]
mod tests;

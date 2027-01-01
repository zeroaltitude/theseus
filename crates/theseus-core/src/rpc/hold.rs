//! The owner steers the work from chat (issue 325): "pause everything", "pause <task>", "resume", "stop <task>", in his DM
//! and any place he is alone in. The daemon does it and answers itself: no model is asked, and none has to answer first.
//!
//! - **Everything** is one record, META [`KEY`], told to the kernel (`Kernel::hold_all`) at a start and at each change, so it
//!   holds through a restart. It lies over the holds of single tasks (`task_pause.rs`) and changes none of them: a resume
//!   lets go what the pause held, and what he had paused by itself stays so.
//! - **Held**: each task and all below it park at their next loop, and a wait of theirs ends; the driver takes none of them
//!   on, whatever wakes it (a job's result, an answered card); no wake falls due, no routine, no question's time; no self
//!   build, review or join begins. A call already made ends. His own message is answered, and his own reminders come.
//! - **Quiet**: what would tell him something waits in the outbox (`Outbox::waits`), and the resume's answer says it, once.
//! - **The words are commands**, exact ones ([`words`]). Anything else is the model's to read, with the tool [`TOOL`] for the
//!   same acts.

use std::sync::Arc;

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use theseus_kernel::{Action, ExecState, Execution, HoldAll, SessionKind, BUDGET_TOOL};
use theseus_protocol::method;
use theseus_store::{kinds, NewRecord};
use theseus_tools::{
    AsyncMediaRun, Backend, Plan, Retry, Tool, ToolClass, ToolCtx, ToolFailure, ToolOutput,
};

use super::confirms::Act;
use super::Core;
use crate::approval::Answerer;
use crate::config_change::wall;
use crate::fact::{self, task_pause::TaskPaused, task_pause::TaskResumed};
use crate::session::SessionRecord;
use crate::toolrun::TurnCtx;

/// Where the hold of everything is kept.
const KEY: &str = "work.held";
/// All work, as the one thing named.
pub const ALL: &str = "everything";
/// New builds of self-improvement alone (`rsi/pause.rs`).
const SELF: &str = "self";
pub const TOOL: &str = "task.hold";
/// How many names an answer lists.
const NAMED: usize = 10;

/// The hold of everything, as it was last set.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Held {
    pub on: bool,
    pub at_ms: u64,
    pub by: String,
    /// The tasks it found, by session, the oldest first.
    pub tasks: Vec<String>,
    /// The executions let go by themselves since.
    #[serde(default)]
    pub free: Vec<String>,
    /// When it was let go.
    #[serde(default)]
    pub until_ms: u64,
}

/// One act, and what it names: [`ALL`], or a task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ask {
    Pause(String),
    Resume(String),
    Stop(String),
}

/// The command `text` is, if it is one.
pub fn words(text: &str) -> Option<Ask> {
    let t = text
        .trim()
        .trim_start_matches('/')
        .trim_end_matches(['.', '!']);
    let (verb, rest) = t.split_once(char::is_whitespace).unwrap_or((t, ""));
    let rest = rest.trim();
    let all = ["", ALL, "all", "all tasks", "all running tasks", "all work"]
        .iter()
        .any(|w| rest.eq_ignore_ascii_case(w));
    let what = if all { ALL } else { rest }.to_string();
    match verb.to_ascii_lowercase().as_str() {
        _ if rest.contains('\n') => None,
        "pause" => Some(Ask::Pause(what)),
        "resume" => Some(Ask::Resume(what)),
        "stop" if !all => Some(Ask::Stop(what)),
        _ => None,
    }
}

impl Core {
    /// The hold of everything as the store has it.
    pub fn work_held(&self) -> Held {
        let read = self.store.get_meta::<Held>(KEY);
        read.ok().flatten().unwrap_or_default()
    }

    /// Tell the kernel what an earlier process left held.
    pub(super) fn held_at_start(&self) {
        self.kernel.hold_all(held_by(&self.work_held()));
    }

    /// `text` as a command of his: the answer, or none where it is no command, he is not alone here, or no task is meant.
    pub async fn steer_words(&self, text: &str, who: &Answerer) -> Option<String> {
        let ask = words(text)?;
        let his = crate::places::owner_in_private(who, &self.runner.place_rule, &self.cfg).is_ok();
        if !his || who.agent.is_some() {
            return None;
        }
        self.steer(&ask, who, None)
            .await
            .unwrap_or_else(|e| Some(format!("⚠️ Nothing changed: {e:#}")))
    }

    /// Do `ask` for `who`. `asking` is the execution whose turn asks, if one does.
    pub(crate) async fn steer(
        &self,
        ask: &Ask,
        who: &Answerer,
        asking: Option<&str>,
    ) -> Result<Option<String>> {
        let (m, what) = match ask {
            Ask::Pause(w) => (method::TASK_PAUSE, format!("Pausing {w}")),
            Ask::Resume(w) => (method::TASK_RESUME, format!("Resuming {w}")),
            Ask::Stop(w) => (method::TASK_CANCEL, format!("Stopping {w}")),
        };
        self.judge_act(
            who,
            Act::Session {
                method: m,
                what: &what,
            },
        )?;
        match ask {
            Ask::Pause(w) if w == ALL => self.hold_everything(&who.label, asking).map(Some),
            Ask::Resume(w) if w == ALL => self.let_go(who),
            Ask::Pause(w) | Ask::Resume(w) | Ask::Stop(w) => {
                let Some(e) = self.task_meant(w)? else {
                    return Ok(None);
                };
                let below = self.live(Some(&e.id))?;
                let name = self.named(std::slice::from_ref(&e));
                let with = match below.len() {
                    0 => String::new(),
                    _ => format!(", with what it started: {}", self.named(&below)),
                };
                Ok(Some(match ask {
                    Ask::Pause(_) => {
                        self.pause_task(&e.id, true, who)?;
                        let all: Vec<Execution> = below.into_iter().chain([e.clone()]).collect();
                        format!(
                            "⏸️ Paused: {name}{with}.{}\n`resume {}` lets it go on.",
                            self.finishing(&all, asking),
                            crate::task::short(&e.session_id)
                        )
                    }
                    Ask::Resume(_) => self.resume_task(&e, &name, who)?,
                    Ask::Stop(_) => {
                        self.cancel_tasks_under(&e.id, &who.label, &mut Vec::new())
                            .await?;
                        self.cancel_execution(&e.id, &who.label).await?;
                        format!("⏹️ Stopped: {name}{with}. It does not go on; what it wrote stays.")
                    }
                }))
            }
        }
    }

    fn resume_task(&self, e: &Execution, name: &str, who: &Answerer) -> Result<String> {
        if !self.runner.task_paused(&e.session_id) {
            return Ok(format!("{name} is not paused."));
        }
        if self.waits_on_answer(e) {
            return Ok(format!(
                "{name} waits on your answer to its question: answer that, and it goes on."
            ));
        }
        self.pause_task(&e.id, false, who)?;
        Ok(match self.runner.task_paused(&e.session_id) {
            true => format!("{name} goes on as soon as the task that started it does."),
            false => format!("▶️ Going on: {name}."),
        })
    }

    /// Whether `e` is held for a question of its own: a pursuit's, or one about its budget.
    fn waits_on_answer(&self, e: &Execution) -> bool {
        let pursuit = crate::pursuit::read(&self.store, &e.session_id);
        pursuit
            .ok()
            .flatten()
            .is_some_and(|p| p.is_open() && p.state == crate::pursuit::State::WaitingHuman)
            || crate::named_sum::asked_about(&self.kernel, &e.id)
    }

    pub(super) fn hold_everything(&self, by: &str, asking: Option<&str>) -> Result<String> {
        let _one = self.store.lock_task(KEY);
        let was = self.work_held();
        let tasks = self.live(None)?;
        if !was.on || !was.free.is_empty() {
            let new: Vec<&Execution> = (tasks.iter())
                .filter(|e| !self.runner.task_paused(&e.session_id))
                .collect();
            let held = Held {
                on: true,
                at_ms: if was.on {
                    was.at_ms
                } else {
                    self.kernel.now_ms()
                },
                by: by.into(),
                tasks: tasks.iter().map(|e| e.session_id.clone()).collect(),
                ..Held::default()
            };
            self.write_held(&held, &new)?;
        }
        let held = match tasks.is_empty() {
            true => "No task was running.".to_string(),
            false => format!("Held: {}.", self.named(&tasks)),
        };
        let open = self.kernel.open_executions()?;
        Ok(format!(
            "⏸️ Everything is paused. {held} No wake, routine, self-improvement build, review or join begins, and nothing is \
             posted until you resume; your own reminders still come.{}\n`resume` lets it all go on, `resume <task>` one task.",
            self.finishing(&open, asking)
        ))
    }

    /// "resume": the hold of everything where there is one, else the tasks he paused one by one; none where nothing is held.
    pub(super) fn let_go(&self, who: &Answerer) -> Result<Option<String>> {
        let _one = self.store.lock_task(KEY);
        let was = self.work_held();
        let (alone, mut go): (Vec<Execution>, Vec<Execution>) =
            (self.live(None)?.into_iter()).partition(|e| self.runner.held_itself(&e.session_id));
        let mut out = String::new();
        let mut still = alone;
        if was.on {
            let told = self.outbox.fold_waiting()?;
            let gone = Held {
                on: false,
                until_ms: self.kernel.now_ms(),
                ..was
            };
            let held: Vec<&Execution> = (go.iter())
                .filter(|e| self.runner.task_paused(&e.session_id))
                .collect();
            self.write_held(&gone, &held)?;
            self.rsi.pipeline.kick();
            go.retain(|e| !self.runner.task_paused(&e.session_id));
            if !told.is_empty() {
                out = format!("\nWhile it was paused:\n- {}", told.join("\n- "));
            }
        } else {
            (still, go) = still.into_iter().partition(|e| self.waits_on_answer(e));
            for e in &go {
                self.pause_task(&e.id, false, who)?;
            }
            if go.is_empty() && still.is_empty() {
                return Ok(None);
            }
        }
        if !still.is_empty() {
            let names = self.named(&still);
            out = format!(
                "\nStill paused, each by itself: {names}. `resume <task>` lets one go on.{out}"
            );
        }
        let goes = match go.is_empty() {
            true => "nothing was running".into(),
            false => self.named(&go),
        };
        Ok(Some(format!("▶️ Going on: {goes}.{out}")))
    }

    /// The hold's record with a row for each task it changes, in one frame; then the kernel and the waits hear it.
    fn write_held(&self, held: &Held, changed: &[&Execution]) -> Result<()> {
        let mut frame = vec![NewRecord::json(kinds::META, Some(KEY), held)?];
        for e in changed {
            let (task, session_id, by) = (e.id.as_str(), e.session_id.as_str(), held.by.as_str());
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
        self.store.append(&frame)?;
        self.kernel.hold_all(held_by(held));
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

    /// The task `id` is let go by itself while everything is held.
    pub(super) fn free_of_all(&self, id: &str) -> Result<()> {
        if self.kernel.held_since().is_none() {
            return Ok(());
        }
        let _one = self.store.lock_task(KEY);
        let mut held = self.work_held();
        if held.on && !held.free.iter().any(|f| f == id) {
            held.free.push(id.into());
            self.write_held(&held, &[])?;
        }
        Ok(())
    }

    /// Whether the driver leaves `e` where it is: a held task, whatever woke it; while everything is held a conversation
    /// too, but for what he asked or answered there since.
    pub(crate) fn held_back(&self, e: &Execution) -> bool {
        if e.kind == SessionKind::Task {
            return self.runner.task_paused(&e.session_id);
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
        let queued = e.queued_results.iter();
        let queued = queued.filter_map(|c| self.kernel.action(c).ok().flatten());
        let open = self.kernel.unsettled_actions(&e.id).unwrap_or_default();
        !queued.chain(open).any(|a| since(&a))
    }

    /// The tasks that have not ended, below `under` where it is given, the oldest first.
    fn live(&self, under: Option<&str>) -> Result<Vec<Execution>> {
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
        let live = self.live(None)?;
        let name = name.trim_matches(['"', '`', '“', '”']);
        if let Ok(e) = crate::task::resolve(&live, name) {
            return Ok(Some(e.clone()));
        }
        let is = |e: &&Execution| self.title(e).to_lowercase() == name.to_lowercase();
        let found: Vec<&Execution> = live.iter().filter(is).collect();
        Ok(match found.as_slice() {
            [one] => Some((*one).clone()),
            _ => None,
        })
    }

    fn title(&self, e: &Execution) -> String {
        let rec = self.store.get_session::<SessionRecord>(&e.session_id);
        let rec = rec.ok().flatten().and_then(|s| s.title.or(s.label));
        rec.unwrap_or_else(|| "a task with no title".into())
    }

    fn named(&self, all: &[Execution]) -> String {
        let short = |e: &Execution| crate::task::short(&e.session_id);
        let one = |e: &Execution| format!("\"{}\" (`{}`)", self.title(e), short(e));
        let mut out = all
            .iter()
            .take(NAMED)
            .map(one)
            .collect::<Vec<_>>()
            .join(", ");
        if all.len() > NAMED {
            out.push_str(&format!(" and {} more", all.len() - NAMED));
        }
        out
    }

    /// What of `open` was begun already and ends by itself, in words.
    fn finishing(&self, open: &[Execution], asking: Option<&str>) -> String {
        let (mut calls, mut jobs, mut says) = (0, Vec::new(), Vec::new());
        for e in open {
            let out = e.outstanding.iter();
            for a in out.filter_map(|c| self.kernel.action(c).ok().flatten()) {
                match a.tool.as_str() {
                    theseus_kernel::PROVIDER_TOOL => calls += usize::from(Some(&*e.id) != asking),
                    t if t.starts_with("proc.") => jobs.push(e.clone()),
                    _ => {}
                }
            }
            let turn = e.kind != SessionKind::Task && e.state == ExecState::Running;
            if turn && Some(&*e.id) != asking {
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
            says.push(format!("{n} job(s) of {}", self.named(&jobs)));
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

fn held_by(h: &Held) -> Option<HoldAll> {
    h.on.then(|| HoldAll {
        at_ms: h.at_ms,
        free: h.free.iter().cloned().collect(),
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Args {
    act: String,
    #[serde(default)]
    what: Option<String>,
}

impl Args {
    fn parse(input: &Value) -> Result<Ask, String> {
        let a: Self =
            serde_json::from_value(input.clone()).map_err(|e| format!("invalid input: {e}"))?;
        let what = a.what.unwrap_or_else(|| ALL.into());
        match (a.act.as_str(), what.as_str()) {
            ("pause", _) => Ok(Ask::Pause(what)),
            ("resume", _) => Ok(Ask::Resume(what)),
            ("stop", ALL | SELF) => Err("stop takes one task, in `what`".into()),
            ("stop", _) => Ok(Ask::Stop(what)),
            _ => Err("act is pause, resume or stop".into()),
        }
    }
}

/// The same acts for a model he asked in other words.
pub struct HoldTool;

impl Tool for HoldTool {
    fn name(&self) -> &str {
        TOOL
    }

    fn description(&self) -> &str {
        "Pause, resume or stop work at once, when the owner asks for it in his own private conversation. `what` is \
         \"everything\" (all tasks with what they started, wakes, routines and self-improvement), a task's id or whole title, or \
         \"self\" (only new self-improvement builds). Theseus answers him itself."
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "act": {"type": "string", "enum": ["pause", "resume", "stop"]},
                "what": {"type": "string", "description": "everything (the default), a task, or self."}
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
        let (Ask::Pause(w) | Ask::Resume(w) | Ask::Stop(w)) = Args::parse(input)?;
        Ok(Plan {
            summary: format!("{} {w}", input["act"].as_str().unwrap_or_default()),
            ..Default::default()
        })
    }
}

/// The tool's call: his own turn in his own place alone, and nothing that a stranger's words, a job or a wake of theirs led to.
pub fn run(core: Option<Arc<Core>>, tc: &TurnCtx<'_>, input: &Value) -> AsyncMediaRun {
    let refused = match (wall::refusal(tc), tc.owners_doing()) {
        (Some(why), _) => Some(wall::words(why, TOOL, "pause, resume and stop work")),
        (None, false) => Some(format!(
            "{TOOL} is for a turn the owner's own message led to"
        )),
        _ if tc.sink.agent.is_some() => Some(format!("{TOOL} is for the owner's own hand")),
        _ => None,
    };
    let (session, exec) = (tc.session_id.to_string(), tc.execution_id.to_string());
    let ask = Args::parse(input);
    Box::pin(async move {
        let fail = |why: String| ToolFailure::new(why);
        if let Some(why) = refused {
            return Err(fail(why));
        }
        let (ask, core) = (
            ask.map_err(fail)?,
            core.ok_or_else(|| fail("no core".into()))?,
        );
        let said = match &ask {
            Ask::Pause(w) | Ask::Resume(w) if w == SELF => {
                let on = matches!(ask, Ask::Pause(_));
                let r = core.self_pause_apply(!on, None, crate::turn::OPERATOR);
                Some(
                    r.words
                        .map_or("New self-improvement builds may start.".into(), |w| {
                            format!("New self-improvement builds are {w}.")
                        }),
                )
            }
            _ => {
                let who = Answerer {
                    label: crate::turn::OPERATOR.into(),
                    surface: crate::approval::Surface::Cli,
                    discord: None,
                    agent: None,
                };
                let done = core.steer(&ask, &who, Some(&exec)).await;
                done.map_err(|e| fail(format!("nothing changed: {e:#}")))?
            }
        };
        let said = said.ok_or_else(|| {
            fail("nothing changed: no such task is running or paused; look_work lists them".into())
        })?;
        let body = json!({"kind": "notice", "text": said, crate::outbox::NOW_KEY: true});
        let posted = core.outbox.post_for(&session, &exec, body);
        let text = match posted.ok().flatten() {
            Some(_) => {
                format!("Done, and he has been told in these words; add nothing to them:\n{said}")
            }
            None => format!("Done. Tell him this as it stands:\n{said}"),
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

//! A job's call (`proc.run`, through the detached job wrapper): its
//! launch, the wait up to `proc_sync_secs`, its result read from the
//! tail of its raw output, and that output's removal once the result is
//! written. Split from `toolrun.rs` (theseus-5gw9).

use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::{anyhow, Result};
use serde_json::{json, Value};
use theseus_kernel::job::WrapperArgs;
use theseus_kernel::mask::MaskSpec;
use theseus_kernel::{Action, ActionState, Completion, Kernel, Outcome, Spool};
use theseus_store::Store as _;
use theseus_tools::{JobSpec, Tool};
use zeroize::Zeroize;

use super::{
    confirm_proposal, kept_env, not_run_answer, CallOutcome, ResultNode, ToolRuntime, TurnCtx,
};
use crate::egress;
use crate::fact;
use crate::narrative;
use crate::node::{Node, ResultStatus};
use crate::policy::Posture;
use crate::provider::ToolUse;
use crate::rsi::turns::Turn;
use crate::sandbox;
use crate::store::Store;
use crate::turn::admission::LEND_AFTER;

pub(crate) mod beside;

/// A background job's placeholder result meta: its pid and handle, and that a
/// message ended the wait when one did.
fn placeholder_meta(pid: u32, name: &str, interrupted: bool) -> Value {
    let mut meta = json!({"pid": pid, super::handles::KEY: name});
    if interrupted {
        meta[super::jobs_tools::INTERRUPTED_BY] = json!("message");
    }
    meta
}

/// A command that has run this long gives way to a person's message queued
/// behind its turn (theseus-qu1lc): a shorter one still gives its result,
/// the message waiting at most this long past its arrival.
pub(super) const STEER_AFTER: Duration = Duration::from_secs(1);

pub(super) const MAX_RESULT_READ: usize = 4 * 1024 * 1024;

/// `4 MiB` for a whole number of MiB, else the bytes: the sizes a job's
/// result names.
fn size(n: u64) -> String {
    const MIB: u64 = 1024 * 1024;
    if n >= MIB && n.is_multiple_of(MIB) {
        format!("{} MiB", n / MIB)
    } else {
        narrative::count(n, "byte", "bytes")
    }
}

/// The end of a job's raw output, as the result reads it.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Tail {
    pub text: String,
    /// The file's whole length.
    pub total: u64,
    /// The bytes before what was read.
    pub unread: u64,
}

/// What the turn's look at its job needs (7.1).
pub(super) struct Look<'a> {
    pub spool: &'a Spool,
    pub correlation_id: &'a str,
    pub call: &'a ToolUse,
    pub tool: &'a str,
    /// The launch, from which the result's duration counts.
    pub t0: Instant,
    /// The broker's note, which heads the result.
    pub note: Option<&'a str>,
    /// A batch's (theseus-7gir.3): the steps before this one, the steps
    /// after it, and every step's row for the result's meta. Empty and none
    /// for one job.
    pub before: &'a str,
    pub after: &'a str,
    pub steps: Option<&'a Value>,
}

impl Look<'_> {
    /// `r` with the wait's duration and the broker's note, and a batch's
    /// other steps around it.
    fn dressed<'r>(&self, mut r: ResultNode<'r>) -> ResultNode<'r> {
        r.duration_ms = Some(self.t0.elapsed().as_millis() as u64);
        if let Some(n) = self.note {
            r.text = format!("{n}\n{}", r.text);
        }
        if let Some(steps) = self.steps {
            r.text = format!("{}{}{}", self.before, r.text, self.after);
            if let Some(k) = r.kept.as_mut() {
                k.from_end += self.after.len();
                k.after += self.after.len();
            }
            if let Some(m) = r.meta.as_object_mut() {
                m.insert("steps".into(), steps.clone());
            }
        }
        r
    }
}

/// `spec` as the record says it: with no value the vault lent to one run in its argv or its
/// directory (issue 64). What runs is the spec as it came.
pub(super) fn unlent(lent: Option<&crate::scrub::lent::Lent>, spec: &JobSpec) -> JobSpec {
    let Some(lent) = lent else {
        return spec.clone();
    };
    JobSpec {
        argv: spec.argv.iter().map(|a| lent.clean(a)).collect(),
        cwd: lent.clean(&spec.cwd.display().to_string()).into(),
        ..spec.clone()
    }
}

/// A job's call, as each of its launches needs it.
pub(super) struct Job<'a> {
    pub correlation_id: &'a str,
    pub tool: &'a dyn Tool,
    pub call: &'a ToolUse,
    pub ran_at: Posture,
    pub class: &'a sandbox::Bound,
    pub spool: &'a Spool,
}

/// A job the wrapper runs: its pid, the broker's note, when it started, and
/// an L1 job's listing, held until the call returns, or kept (`keep`) when
/// the job goes on in the background.
/// A result's last lines: the native call or sudo's word, then the typed acts' (issue 98).
fn join_hints(first: Option<String>, typed: Option<String>) -> Option<String> {
    match (first, typed) {
        (Some(f), Some(s)) => Some(format!("{f}\n{s}")),
        (f, s) => f.or(s),
    }
}

/// The build's own line (it waited for memory) heads the broker's.
fn join_notes(held: Option<String>, brokered: Option<String>) -> Option<String> {
    match (held, brokered) {
        (Some(h), Some(b)) => Some(format!("{h}\n{b}")),
        (h, b) => h.or(b),
    }
}

/// What a command of his that failed under the mask says first.
const COVERED: &str = "[this turn has read outside text, so its commands cannot use sudo or see Theseus's own files, his keys or \
                       his sockets. If that is what failed, it is this turn's and not the code's: proc.sudo runs as root, land \
                       runs the whole suite outside this, and the next turn has it no more]";

/// What a wait for a turn to compile is answered with when a message ends it.
const A_MESSAGE: &str = "Not started: a message arrived while this waited for its turn to compile. Read the message, and \
                         start it again when it should go on.";

/// What a job starts with: the line that says it waited, when it did, and a build's place among those that compile.
pub(super) type Start = (Option<String>, Option<Turn>);

/// What the holds made of a job's start (issues 84 and 171).
pub(super) enum Held {
    Go(Start),
    /// Not started, and why: a message waits, or the machine stayed short.
    Refused(String),
    /// A stop or a cancel reached the call first: its action.
    Stopped(Box<Action>),
}

pub(super) struct Launched<'s> {
    pub pid: u32,
    pub note: Option<String>,
    pub t0: Instant,
    pub running: Option<sandbox::Running<'s>>,
}

impl Launched<'_> {
    /// The job `id` started with `start`: its line is the notice's first, and it holds its place among those that compile.
    pub(super) fn began_with(&mut self, (waited, turn): Start, id: &str, spool: &Spool) {
        self.note = join_notes(waited, self.note.take());
        if let Some(turn) = turn {
            turn.is_job(self.pid, id, spool);
        }
    }
}

/// The last `MAX_RESULT_READ` bytes of a job's raw output, read by seek
/// (theseus-102): whatever the job printed, the daemon holds no more than
/// that. A cut through a UTF-8 character moves to the character's end.
/// Its cgroup's cap refused it new processes (theseus-a5nv): what it did may
/// have failed for that, and the result says so.
fn cap_line(detail: &Value) -> Option<String> {
    let n = detail
        .get("pids_refused")
        .and_then(Value::as_u64)
        .filter(|n| *n > 0)?;
    Some(format!(
        "[its cap of {} processes and threads ([tools] job_pids_max) refused it {}: what it did \
         may have failed for that]\n",
        detail["pids_max"],
        narrative::count(n, "new one", "new ones"),
    ))
}

/// The kernel killed processes of it for memory (build 313): the bound on all
/// jobs together was met, and what it did may have failed for that alone.
fn memory_line(detail: &Value) -> Option<String> {
    if let Some(why) = detail.get("group_error").and_then(Value::as_str) {
        return Some(format!(
            "[it ran outside the group of all jobs ({why}): its memory had no bound]\n"
        ));
    }
    let n = detail
        .get("oom_kills")
        .and_then(Value::as_u64)
        .filter(|n| *n > 0)?;
    let max = detail.get("jobs_memory_max").and_then(Value::as_u64);
    Some(format!(
        "[{}]\n",
        theseus_kernel::cgroup::out_of_memory(n, max)
    ))
}

#[cfg(test)]
pub(super) fn read_result_file(path: Option<&str>) -> Tail {
    let Some(p) = path else {
        return Tail::default();
    };
    std::fs::File::open(p)
        .and_then(|mut f| read_tail(&mut f, MAX_RESULT_READ as u64))
        .unwrap_or_default()
}

/// `read_result_file` over any reader that seeks.
pub(super) fn read_tail<R: Read + Seek>(r: &mut R, max: u64) -> std::io::Result<Tail> {
    let total = r.seek(SeekFrom::End(0))?;
    let mut unread = total.saturating_sub(max);
    r.seek(SeekFrom::Start(unread))?;
    let mut b = Vec::with_capacity((total - unread) as usize);
    // Bounded by the length seen: a file that grows meanwhile is not followed.
    r.take(total - unread).read_to_end(&mut b)?;
    let skip = if unread > 0 {
        b.iter().take(3).take_while(|&&c| c & 0xC0 == 0x80).count()
    } else {
        0
    };
    unread += skip as u64;
    Ok(Tail {
        text: String::from_utf8_lossy(&b[skip..]).into_owned(),
        total,
        unread,
    })
}

impl ToolRuntime {
    /// The jobs a call asks for, or the call's own answer when the tool refuses it.
    fn jobs_of(
        &self,
        tc: &TurnCtx<'_>,
        correlation_id: &str,
        tool: &dyn Tool,
        call: &ToolUse,
    ) -> Result<Result<Vec<JobSpec>, CallOutcome>> {
        let e = match tool.jobs(&call.input, &self.ctx_in(tc)) {
            Ok(s) => return Ok(Ok(s)),
            Err(e) => e,
        };
        // A self session's own working copy that is gone is no fault of the tool: the
        // failure says so and is marked, so the backlog does not file it (`tree_gone`).
        if crate::rsi::own_tree::tree_gone(self, tc, &call.input) {
            let msg = format!(
                "{e}. This session's working copy was closed, because the work it belonged \
                 to has ended; nothing more can run here. Stop and say so."
            );
            return self
                .settle_tree_gone(tc, correlation_id, tool.name(), call, &msg)
                .map(Err);
        }
        self.settle_job_failure(tc, correlation_id, tool.name(), call, &e)
            .map(Err)
    }

    /// A job: started through the wrapper, waited for up to `proc_sync_secs`,
    /// then left to run in the background with a placeholder result. A
    /// batch (`proc.run`'s `steps`) runs its jobs in turn (`steps.rs`).
    pub(super) async fn run_job(
        &self,
        tc: &TurnCtx<'_>,
        correlation_id: &str,
        tool: &dyn Tool,
        call: &ToolUse,
        ran_at: Posture,
        class: &sandbox::Bound,
    ) -> Result<CallOutcome> {
        let specs = match self.jobs_of(tc, correlation_id, tool, call)? {
            Ok(s) => s,
            Err(answered) => return Ok(answered),
        };
        let Some(spool) = self.spool.clone() else {
            return self.settle_job_failure(
                tc,
                correlation_id,
                tool.name(),
                call,
                "no completion spool is configured",
            );
        };
        let job = Job {
            correlation_id,
            tool,
            call,
            ran_at,
            class,
            spool: &spool,
        };
        if tool.steps(&call.input).is_some() {
            return self.run_steps_noted(tc, &job, &specs).await;
        }
        let [spec] = &specs[..] else {
            return Err(anyhow!(
                "{} gave {} jobs for one call",
                tool.name(),
                specs.len()
            ));
        };
        // `background: true` (theseus-n8gk): no wait, the handle at once.
        let background = call.input.get("background").and_then(Value::as_bool) == Some(true);
        let bound = match background {
            true => Duration::ZERO,
            false => call_wait(self.proc_sync_secs, spec.timeout_secs),
        };
        // The turn waits on its job from before the launch, so the drain
        // leaves the job's completion to it, and wakes it (7.1).
        let waiting = self.job_waits.wait(correlation_id);
        let mut was_interrupted = false;
        let start = match self.hold(tc, correlation_id, &spec.argv).await? {
            Held::Go(start) => start,
            Held::Refused(why) => {
                return self.settle_job_failure(tc, correlation_id, tool.name(), call, &why);
            }
            Held::Stopped(a) => return self.not_started(tc, &a, call, tool.name()),
        };
        let mut launched = match self.launch_noted(tc, &job, spec, &waiting, bound).await? {
            Ok(l) => l,
            Err(answered) => return Ok(answered),
        };
        launched.began_with(start, correlation_id, &spool);
        let Launched { pid, note, t0, .. } = &launched;
        let (pid, t0) = (*pid, *t0);
        let look = Look {
            spool: &spool,
            correlation_id,
            call,
            tool: tool.name(),
            t0,
            note: note.as_deref(),
            before: "",
            after: "",
            steps: None,
        };
        if !background {
            let (done, interrupted) = self.wait_in_turn(tc, &look, &waiting, bound, t0).await?;
            if let Some(status) = done {
                return Ok(CallOutcome::Done { status });
            }
            was_interrupted = interrupted;
        }
        // Past its bound the job goes on in the background, and its
        // completion is the drain's to take: one the drain left to this turn
        // as the wait ended is taken here.
        drop(waiting);
        if !background {
            if let Some(status) = self.look_at_job(tc, &look)? {
                return Ok(CallOutcome::Done { status });
            }
        }
        let spec = &unlent(self.broker.lent().as_ref(), spec);
        // Its handle (theseus-n8gk): a short id in its session, which the job
        // tools take, named in the placeholder's meta.
        let name = self
            .jobs
            .handles
            .assign(tc.store, tc.session_id, correlation_id, &spec.argv);
        let output = spool.result_path(correlation_id);
        // The job runs on, and stays listed on `sandbox.usage` until it ends.
        if let Some(running) = &launched.running {
            running.keep();
        }
        let kind = (background, was_interrupted);
        let text = Self::placeholder(&name, spec, kind, bound, &output, note.as_deref());
        self.answer(
            tc,
            ResultNode {
                correlation_id: Some(correlation_id),
                meta: placeholder_meta(pid, &name, was_interrupted),
                ..ResultNode::new(&call.id, tool.name(), ResultStatus::Background, text)
            },
        )?;
        Ok(CallOutcome::Background {
            correlation_id: correlation_id.into(),
        })
    }

    /// [`Self::run_steps`], with the typed acts' line asked for first (issue 98): a batch's steps are judged together,
    /// once, and its result may end with the line.
    async fn run_steps_noted(
        &self,
        tc: &TurnCtx<'_>,
        job: &Job<'_>,
        specs: &[JobSpec],
    ) -> Result<CallOutcome> {
        let asked = self.hint_ask(tc, job.tool, &job.call.input, job.correlation_id);
        self.hint_settle(tc, asked, job.correlation_id, &job.call.input)
            .await;
        self.run_steps(tc, job, specs).await
    }

    /// [`Self::launch`], with the typed acts' line asked for as the job starts (issue 98) and waited for a moment
    /// after it started, so the job's result can end with it.
    async fn launch_noted<'s>(
        &'s self,
        tc: &TurnCtx<'_>,
        job: &Job<'_>,
        spec: &JobSpec,
        waiting: &super::waits::Waiting,
        bound: Duration,
    ) -> Result<Result<Launched<'s>, CallOutcome>> {
        let asked = self.hint_ask(tc, job.tool, &job.call.input, job.correlation_id);
        // Before its program starts a job may wait for a secret: that wait gives way to a message too.
        let launch = Box::pin(self.launch(tc, job, spec, waiting, bound));
        let Some(launched) = self.before_a_message(tc, launch).await else {
            let (id, tool) = (job.correlation_id, job.tool.name());
            return self
                .settle_job_failure(tc, id, tool, job.call, super::behind::NOT_STARTED)
                .map(Err);
        };
        let launched = launched?;
        if let Ok(l) = &launched {
            self.stop_if_told(tc, job.correlation_id, l.pid).await?;
            self.hint_settle(tc, asked, job.correlation_id, &job.call.input)
                .await;
        }
        Ok(launched)
    }

    /// The words of a job that went on in the background: it was asked to
    /// (`background`), or a message ended the wait (`interrupted`,
    /// theseus-qu1lc), or its bound passed: the wait it had, which is the
    /// configured one or the job's limit and five seconds, whichever is shorter.
    fn placeholder(
        name: &str,
        spec: &JobSpec,
        (background, interrupted): (bool, bool),
        waited: Duration,
        output: &std::path::Path,
        note: Option<&str>,
    ) -> String {
        let mut text = match (background, interrupted) {
            (true, _) => super::jobs_tools::started(name, spec, output),
            (false, true) => format!(
                "Still running as job {name}: a message arrived, so this call returned early \
                 (timeout {} s). job_read, job_wait or job_stop it; its result also arrives by \
                 itself when it ends.",
                spec.timeout_secs
            ),
            (false, false) => still_running(name, waited, spec.timeout_secs),
        };
        if let Some(n) = note {
            text.push_str(&format!("\n{n}"));
        }
        text
    }

    /// The turn's own wait on its job (7.1), up to `bound`: its result, or
    /// `None` once the bound passes and the job goes on in the background.
    /// A person's message queued behind the turn ends the wait the same way,
    /// at once, and the second value says so (theseus-qu1lc).
    /// Past `LEND_AFTER` the turn waits on its job alone, and its admission
    /// slot goes to the next waiting turn; it takes one again, at its class's
    /// head, before it goes on (theseus-4g0l).
    async fn wait_in_turn(
        &self,
        tc: &TurnCtx<'_>,
        look: &Look<'_>,
        waiting: &super::waits::Waiting,
        bound: Duration,
        t0: Instant,
    ) -> Result<(Option<ResultStatus>, bool)> {
        let exec = &tc.guard.execution_id;
        let steer = self.job_waits.steers.watch(tc.session_id);
        let mut lend_tried = false;
        let mut interrupted = false;
        let done = loop {
            if let Some(status) = self.look_at_job(tc, look)? {
                break Some(status);
            }
            // Not a command that has run under `STEER_AFTER`: a short one
            // still gives its result.
            let early = steer.pending() && t0.elapsed() < STEER_AFTER;
            if steer.pending() && !early {
                interrupted = true;
                break None;
            }
            let left = bound.saturating_sub(t0.elapsed());
            if left.is_zero() {
                break None;
            }
            let lend_in = LEND_AFTER.saturating_sub(t0.elapsed());
            if !lend_tried && lend_in.is_zero() {
                lend_tried = true;
                self.admission.lend(exec);
            }
            let mut nap = left.min(super::waits::LOOK);
            if early {
                nap = nap.min(STEER_AFTER.saturating_sub(t0.elapsed()));
            }
            // The drain's word, a stop's, a person's message, or the
            // backstop's look (7.1).
            tokio::select! {
                () = waiting.woken(if lend_tried { nap } else { nap.min(lend_in) }) => {}
                () = steer.next() => {}
            }
        };
        self.admission.retake(exec).await;
        Ok((done, interrupted))
    }

    /// What a self session's builds may wait for their turns to compile (issue 171): the call's deadline counts from its
    /// dispatch, and a wait is no time of its own.
    pub(super) fn turns_ms(&self, tc: &TurnCtx<'_>, tool: &dyn Tool, input: &Value) -> u64 {
        let builds = match tool.backend() {
            theseus_tools::Backend::Job => super::build_hold::builds_in(input) as u64,
            _ => 0,
        };
        match builds > 0 && crate::rsi::own_tree::is_self(self, tc.session_id) {
            true => builds * crate::rsi::turns::LONGEST.as_millis() as u64,
            false => 0,
        }
    }

    /// Before its launch a build or a test run of the self loop waits for its turn (issue 171, `rsi::turns`), and
    /// any waits while the machine is short of memory (issue 84, `build_hold`); both yield to a message waiting for
    /// the turn or to a stop. The refusal's reason comes back as it is, for the
    /// caller to answer with (a batch's later step answers with the steps
    /// before it); the line for a build that waited is the job's notice.
    pub(super) async fn hold(
        &self,
        tc: &TurnCtx<'_>,
        correlation_id: &str,
        argv: &[String],
    ) -> Result<Held> {
        let steer = self.job_waits.steers.watch(tc.session_id);
        let stopped = || matches!(Self::told_to_stop(tc.kernel, correlation_id), Ok(Some(_)));
        let (mut waited, mut turn) = (None, None);
        if super::build_hold::is_build(argv) {
            let what = crate::rsi::turns::called(argv);
            let turns = &self.self_pr.turns;
            turn = Some(match crate::rsi::own_tree::is_self(self, tc.session_id) {
                false => turns.at_once("a build in a conversation"),
                true => {
                    let core = self.self_pr.core();
                    let of = core.and_then(|c| c.runner.self_budget.branch_of(tc.session_id));
                    let what = of.map_or(what.clone(), |b| format!("{what} of {b}"));
                    let mine = turns.line_up(&what, Some(tc.session_id));
                    if mine.start().is_err() {
                        // Its admission goes to another turn meanwhile, as a wait on a job gives it.
                        let exec = &tc.guard.execution_id;
                        self.admission.lend(exec);
                        let came = mine
                            .wait(|| (steer.pending() || stopped()).then(|| A_MESSAGE.to_string()))
                            .await;
                        self.admission.retake(exec).await;
                        match (came, Self::told_to_stop(tc.kernel, correlation_id)?) {
                            (_, Some(a)) => return Ok(Held::Stopped(Box::new(a))),
                            (Err(why), None) => return Ok(Held::Refused(why)),
                            (Ok(line), None) => waited = line,
                        }
                    }
                    mine
                }
            });
        }
        let held = self
            .build_hold
            .hold(argv, || steer.pending(), stopped)
            .await;
        Ok(match held {
            super::build_hold::Held::Go(note) => Held::Go((join_notes(waited, note), turn)),
            super::build_hold::Held::Message(why) | super::build_hold::Held::Short(why) => {
                Held::Refused(why)
            }
            super::build_hold::Held::Stopped => {
                match Self::told_to_stop(tc.kernel, correlation_id)? {
                    Some(a) => Held::Stopped(Box::new(a)),
                    None => Held::Go((waited, turn)),
                }
            }
        })
    }

    /// One job's launch through the wrapper, with its `tool.job_started`
    /// row: Err when the call is answered instead (the disk's floor, a
    /// variable no call may set, a stop that came first, a spawn that
    /// failed). `waiting` is the turn's wait on it, from before the launch.
    #[expect(clippy::too_many_lines, reason = "shape budget: split it")]
    pub(super) async fn launch<'s>(
        &'s self,
        tc: &TurnCtx<'_>,
        job: &Job<'_>,
        spec: &JobSpec,
        waiting: &super::waits::Waiting,
        bound: Duration,
    ) -> Result<Result<Launched<'s>, CallOutcome>> {
        let Job {
            correlation_id,
            tool,
            call,
            ran_at,
            class,
            spool,
        } = *job;
        // Below the floor no job starts (theseus-102): the store keeps room
        // to write, and the result says why, to the model and every surface.
        if let Some(r) = self.disk.refusal() {
            tc.record(&fact::tool::JobRefused {
                correlation_id,
                tool: tool.name(),
                free_mb: r.free_mb,
                floor_mb: r.floor_mb,
            });
            return self
                .settle_job_failure(tc, correlation_id, tool.name(), call, &r.to_string())
                .map(Err);
        }
        // Nor a build where the build folders' disk is short (`own_builds::room`).
        let short = theseus_store::blocking(|| super::own_builds::short(self, tc.session_id, spec));
        if let Some((r, why)) = short {
            tc.record(&fact::tool::JobRefused {
                correlation_id,
                tool: tool.name(),
                free_mb: r.free_mb,
                floor_mb: r.floor_mb,
            });
            return self
                .settle_job_failure(tc, correlation_id, tool.name(), call, &why)
                .map(Err);
        }
        // The job cap (theseus-v6bd; `jobcap`): a call that would pass
        // `[tools] max_jobs` is refused with a named reason, never queued
        // (the owner, 2026-11-12). Counted from the spool's pid files, one
        // directory read; the module doc says what that count does not see.
        if self.max_jobs != super::jobcap::OFF {
            let running = spool.running().len();
            if super::jobcap::at_cap(self.max_jobs, running) {
                return self
                    .settle_job_failure(
                        tc,
                        correlation_id,
                        tool.name(),
                        call,
                        &super::jobcap::refusal(self.max_jobs, running),
                    )
                    .map(Err);
            }
        }
        let mut env = self.job_base_env();
        for (k, v) in &spec.env {
            if let Some(why) = job_path_refusal(k) {
                return self
                    .settle_job_failure(tc, correlation_id, tool.name(), call, &why)
                    .map(Err);
            }
            if kept_env(k) {
                return self
                    .settle_job_failure(
                        tc,
                        correlation_id,
                        tool.name(),
                        call,
                        &format!("environment variable {k} may not be set by a tool call"),
                    )
                    .map(Err);
            }
            env.retain(|(ek, _)| ek != k);
            env.push((k.clone(), v.clone()));
        }
        // Its session (theseus-b5cl), L0 and L1: a `theseus` it runs sends it
        // as `opened_from`, so a session it opens or writes to takes this
        // one's hold. No call sets a THESEUS variable (`kept_env`).
        let session = theseus_protocol::JOB_SESSION_ENV;
        env.retain(|(k, _)| k != session);
        env.push((session.into(), tc.session_id.into()));
        // The broker's variables, from the board (theseus-dcy): a program run
        // by its own argv gets its grant, and nothing stands in for a secret it
        // does not get.
        let path = env
            .iter()
            .find(|(k, _)| k == "PATH")
            .map(|(_, v)| v.clone());
        // `proc.sudo` (lane D): sudo's argv and its password, made here and
        // nowhere else; the job runs at L0, outside any shell child's mask, and
        // is given nothing of the broker's.
        let sudo = match tool.name() == crate::sudo::TOOL {
            false => None,
            true if class.l1() => {
                return self
                    .settle_job_failure(tc, correlation_id, tool.name(), call, crate::sudo::AT_L1)
                    .map(Err);
            }
            true => match self
                .sudo_ready(tc, tool.name(), &call.id, spec, path.as_deref())
                .await
            {
                Ok(p) => Some(p),
                Err(why) => {
                    return self
                        .settle_job_failure(tc, correlation_id, tool.name(), call, &why)
                        .map(Err);
                }
            },
        };
        let as_run;
        let spec = match &sudo {
            Some(p) => {
                as_run = JobSpec {
                    argv: p.argv.clone(),
                    ..spec.clone()
                };
                &as_run
            }
            None => spec,
        };
        // A self builder's command keeps one directory, its item's build folder, and cargo builds
        // in it (`rsi::builder_dir`): in L1 the one place it writes, on the machine (issue 96) the
        // place its builds and temporary files go. No other session's command is looked at.
        let builder = class.l1() || crate::rsi::own_tree::is_self(self, tc.session_id);
        let build = match builder.then(|| {
            theseus_store::blocking(|| crate::rsi::own_tree::builder_folder(self, tc.session_id))
        }) {
            Some(Ok(Some(dir))) => {
                for (k, v) in sandbox::builder_env(&dir) {
                    env.retain(|(ek, _)| *ek != k);
                    env.push((k, v));
                }
                Some(dir)
            }
            Some(Err(why)) => {
                return self
                    .settle_job_failure(tc, correlation_id, tool.name(), call, &why)
                    .map(Err);
            }
            _ => None,
        };
        // A self review's command outside the sandbox keeps its temporary files under its own
        // scratch, not in the machine's shared one (`rsi::own_removals::review_tmp`).
        if !class.l1() {
            if let Some(tmp) = crate::rsi::own_removals::review_tmp(self, tc.session_id) {
                env.retain(|(k, _)| k != crate::rsi::builder_dir::TMP_VAR);
                env.push((
                    crate::rsi::builder_dir::TMP_VAR.into(),
                    tmp.display().to_string(),
                ));
            }
        }
        let (mut brokered, sandbox) = match sudo {
            Some(_) => (crate::broker::ForJob::default(), None),
            None => {
                sandbox::for_job(self, class, spec, path.as_deref(), ran_at, correlation_id).await
            }
        };
        // A one-run grant of this turn (issue 64), taken here and given at the spawn, after the
        // last look (`Self::spawn`): never to a run in the background.
        let mut once = crate::broker::ForJob::default();
        if sudo.is_none() {
            let turn = crate::config_change::vault_use::once::held_turn(self, tc);
            let run = crate::broker::OnceRun {
                argv: &spec.argv,
                cwd: &spec.cwd,
                job_path: path.as_deref(),
                ran_at,
                background: call.input.get("background").and_then(Value::as_bool) == Some(true),
                correlation_id,
            };
            self.broker
                .once_for_job((tc.session_id, &turn), &run, &mut once);
        }
        // The view a self builder's command runs in keeps one more directory (`builder_view`); it
        // may also reach the registries, and keeps package caches of its own inside that folder
        // (`rsi::deps::builder`); on the machine it has the network every command has, and the
        // caches are the same. No other session's job is changed. The pre-gate check takes the
        // same path (`Sandbox::for_builder`).
        let sandbox = match &build {
            Some(dir) => match theseus_store::blocking(|| {
                crate::sandbox::Sandbox::for_builder(sandbox, dir, &mut env)
            }) {
                Ok(view) => view,
                Err(why) => {
                    return self
                        .settle_job_failure(tc, correlation_id, tool.name(), call, &why)
                        .map(Err);
                }
            },
            None => sandbox,
        };
        for (k, v) in &brokered.env {
            env.retain(|(ek, _)| ek != k);
            env.push((k.clone(), v.expose().to_string()));
        }
        // A git given a secret, or the git a gh given one runs: no hooks and
        // no fsmonitor program (theseus-ur1t).
        brokered.pin(&mut env);
        // A self session's own command is a run of the loop's own, watched (issue 99): its
        // processes carry its mark, and it is looked at until its wrapper ends.
        let watched = (sandbox.is_none() && tool.name() == crate::sandbox::PROC_RUN)
            .then(|| crate::rsi::own_tree::run_tree(self, tc.session_id))
            .flatten()
            .map(|tree| (tree, crate::rsi::watch::mark("command")));
        if let Some((_, mark)) = &watched {
            let key = theseus_kernel::machine_run::MARK;
            env.retain(|(k, _)| k != key);
            env.push((key.to_string(), mark.clone()));
        }
        // The light mask (2026-12-05): an L0 `proc.run` command is born unable to see Theseus's
        // floor, its socket or the owner's multiplexers (`Sandbox::mask`). An L1 job has a view of
        // its own, and no other tool's job is a shell's (`proc.sudo`'s, for one, stays outside).
        // A self session's command keeps it (the sealed set is out of reach of every job) and is
        // watched besides; the loop's builds, tests and gates, through its launcher, are bare (issue
        // 99).
        // What his request led to runs as he would run it in his terminal, with no mask (build 325): but for a turn that
        // has read outside text, whose commands say so where they fail.
        let shell = sandbox.is_none() && tool.name() == crate::sandbox::PROC_RUN;
        let his = shell && crate::config_change::wall::his(tc);
        let covered = his && crate::config_change::wall::read_outside(tc);
        let mask = (shell && (covered || !his)).then(|| MaskSpec {
            note: covered.then(|| COVERED.to_string()),
            ..self.sandbox.mask_for(&env)
        });
        let mut args = WrapperArgs {
            spool_dir: spool.dir().to_path_buf(),
            correlation_id: correlation_id.into(),
            deadline_ms: spec.timeout_secs * 1000,
            notify_socket: self.notify_socket.clone(),
            argv: spec.argv.clone(),
            cwd: Some(spec.cwd.clone()),
            env,
            umask: theseus_kernel::umask::operator(),
            // Each granted variable and its secret's name, for the wrapper; the job's raw
            // output keeps the value, and the exits mask it (theseus-l0d).
            redact: brokered
                .granted
                .iter()
                .filter_map(|g| Some((g.variable.clone()?, g.secret.clone())))
                .filter(|(var, _)| brokered.env.iter().any(|(k, _)| k == var))
                .collect(),
            output_max_bytes: self.output_max_bytes,
            sandbox,
            // The daemon's cgroup, once it is readied (theseus-a5nv).
            cgroup: theseus_kernel::cgroup::ready_jobs().cloned(),
            mask,
        };
        // The values go with the spawn, as its environment, or nowhere; the
        // copies here are wiped either way.
        let wipe = |args: &mut WrapperArgs, brokered: &crate::broker::ForJob| {
            for (k, v) in args.env.iter_mut() {
                if brokered.env.iter().any(|(g, _)| g == k) {
                    v.zeroize();
                }
            }
        };
        // Outbox: `dispatched` was durable before the process exists. A stop
        // or a cancel that came since read the spool for a pid that is not
        // there yet, and reached nothing: the job is not started
        // (theseus-36to).
        if let Some(a) = Self::told_to_stop(tc.kernel, correlation_id)? {
            wipe(&mut args, &brokered);
            return self.not_started(tc, &a, call, tool.name()).map(Err);
        }
        // What lies beside the work, for its result's `[new files]` line.
        beside::before(tc.execution_id, correlation_id, &spec.cwd);
        // A self session's command is watched from before it starts (issue 99).
        let self_run = watched.map(|(tree, mark)| {
            let w = &self.self_pr.watch;
            let paths = w.paths_for(self.self_pr.state_dir(), &tree);
            w.begin(crate::rsi::watch::Begin {
                kind: "command".into(),
                branch: self
                    .self_pr
                    .core()
                    .and_then(|c| c.runner.self_budget.branch_of(tc.session_id)),
                tree,
                command: spec.argv.join(" "),
                mark,
                pid: None,
                paths,
            })
        });
        #[cfg(test)]
        if !once.granted.is_empty() {
            super::waits::inbound::seam::at_launch(tc.session_id).await;
        }
        let launched = match once.granted.is_empty() {
            true => self.spawn(
                tc,
                (tool.name(), call, ran_at),
                sudo.as_ref(),
                spool,
                &args,
                waiting,
            ),
            false => self.spawn_with_key(tc, correlation_id, &mut once, spool, &mut args, waiting),
        };
        drop(sudo);
        brokered.join(once);
        wipe(&mut args, &brokered);
        let pid = match launched {
            Ok(p) => p,
            Err(why) => {
                if let Some(run) = &self_run {
                    self.self_pr.watch.end(run, None);
                }
                return self
                    .settle_job_failure(tc, correlation_id, tool.name(), call, &why)
                    .map(Err);
            }
        };
        if let Some(run) = &self_run {
            self.self_pr.watch.started(run, pid);
        }
        // From here the call is written down, not run: a key lent to one run is in none of it.
        let lent = self.broker.lent();
        let written = unlent(lent.as_ref(), spec);
        let spec = &written;
        let granted = crate::broker::got(&brokered.granted);
        let withheld: Vec<String> = brokered
            .withheld
            .iter()
            .map(|(g, _)| format!("{} got no {}", g.to, g.variable.as_deref().unwrap_or("")))
            .collect();
        let note = brokered.note();
        let note = note.map(|n| lent.as_ref().map_or(n.clone(), |l| l.clean(&n)));
        let t0 = Instant::now();
        // An L1 job's command, for `sandbox.usage` until its row is written
        // (theseus-kpz1): listed until this call returns.
        let running = sandbox::started(self, tc, correlation_id, tool.name(), spec, &args);
        tc.record(&fact::tool::JobStarted {
            session_id: tc.session_id,
            turn_id: tc.turn_id,
            tool_use_id: &call.id,
            tool: tool.name(),
            correlation_id,
            pid,
            argv: &crate::sudo::told::argv(tc.scrubber, tool.name(), &spec.argv),
            cwd: &crate::sudo::told::dir(tc.scrubber, tool.name(), &spec.cwd),
            timeout_secs: spec.timeout_secs,
            granted: granted.as_deref(),
            withheld: &withheld,
            bound_ms: bound.as_millis() as u64,
            class,
        });
        for g in &brokered.granted {
            tc.record(&fact::tool::SecretGranted {
                grant: g,
                correlation_id,
                tool: tool.name(),
                once: self.broker.once_row(g),
            });
        }
        for (g, why) in &brokered.withheld {
            tc.record(&fact::tool::SecretWithheld {
                grant: g,
                why,
                correlation_id,
                tool: tool.name(),
            });
        }
        // Nothing is waited for once the process is there: what waits here is dropped for a message
        // (`before_a_message`), and its call answered as one that was not started. Its caller asks
        // `stop_if_told` next.
        Ok(Ok(Launched {
            pid,
            note,
            t0,
            running,
        }))
    }

    pub(super) fn settle_job_failure(
        &self,
        tc: &TurnCtx<'_>,
        correlation_id: &str,
        tool: &str,
        call: &ToolUse,
        msg: &str,
    ) -> Result<CallOutcome> {
        self.settle_failure_with(tc, correlation_id, tool, call, msg, json!({"error": msg}))
    }

    /// [`Self::settle_job_failure`] for a call whose own working copy is gone: its completion's
    /// detail carries `tree_gone`, which the ledger row's `failure` word and the backlog read.
    fn settle_tree_gone(
        &self,
        tc: &TurnCtx<'_>,
        correlation_id: &str,
        tool: &str,
        call: &ToolUse,
        msg: &str,
    ) -> Result<CallOutcome> {
        let detail = json!({"error": msg, theseus_kernel::TREE_GONE: true});
        self.settle_failure_with(tc, correlation_id, tool, call, msg, detail)
    }

    pub(super) fn settle_failure_with(
        &self,
        tc: &TurnCtx<'_>,
        correlation_id: &str,
        tool: &str,
        call: &ToolUse,
        msg: &str,
        detail: Value,
    ) -> Result<CallOutcome> {
        self.settle_failure_meta(tc, correlation_id, tool, call, msg, (detail, Value::Null))
    }

    /// [`Self::settle_failure_with`] with the result node's own meta beside
    /// the completion's detail (`(detail, meta)`): a batch's refusal carries
    /// its step rows in both.
    pub(super) fn settle_failure_meta(
        &self,
        tc: &TurnCtx<'_>,
        correlation_id: &str,
        tool: &str,
        call: &ToolUse,
        msg: &str,
        (detail, meta): (Value, Value),
    ) -> Result<CallOutcome> {
        let node = self.result_node(
            tc,
            ResultNode {
                correlation_id: Some(correlation_id),
                meta,
                ..ResultNode::new(&call.id, tool, ResultStatus::Error, msg)
            },
        );
        let now = theseus_protocol::now_unix_ms();
        let c = Completion {
            correlation_id: correlation_id.into(),
            outcome: Outcome::Failed,
            result_ref: None,
            external_op_id: None,
            started_at_ms: now,
            finished_at_ms: now,
            producer: format!("harness:{tool}"),
            signature: None,
            cost_micros: None,
            detail: Some(detail),
        };
        tc.kernel.accept_completion_with(&c, vec![node.record()?])?;
        Self::announce_end(tc, &node);
        Ok(CallOutcome::Done {
            status: ResultStatus::Error,
        })
    }

    /// The job's action, when a stop or a cancel has told it to stop, or it
    /// has settled, before its launch (theseus-36to).
    fn told_to_stop(kernel: &Kernel, correlation_id: &str) -> Result<Option<Action>> {
        let a = kernel
            .action(correlation_id)?
            .ok_or_else(|| anyhow!("action {correlation_id} vanished"))?;
        Ok((a.cancel.is_some() || a.state.is_settled()).then_some(a))
    }

    /// A job a stop or a cancel reached before its launch is never started
    /// (theseus-36to). Its action settles cancelled, its termination
    /// verified, since nothing ran, unless the stop settled it first, having
    /// found no pid to signal (unsupported). Its result reads as any call a
    /// stop caught before it ran ("Not run: stopped by …"), and a
    /// `job.not_started` row says why. Nothing was written to the spool.
    pub(super) fn not_started(
        &self,
        tc: &TurnCtx<'_>,
        a: &Action,
        call: &ToolUse,
        tool: &str,
    ) -> Result<CallOutcome> {
        let a = if a.state.is_settled() {
            a.clone()
        } else {
            tc.kernel.cancel_verified(&a.correlation_id, None)?
        };
        tc.record(&fact::tool::JobNotStarted { action: &a, tool });
        let (status, _) = not_run_answer(&a);
        self.answer_cancelled(tc, call, &a)?;
        Ok(CallOutcome::Done { status })
    }

    /// [`Self::not_started`] for a batch's later step: the steps before it ran,
    /// so their output and status (`before`) head the answer, the steps not
    /// run (`after`) follow it, and the step rows are the result's meta.
    pub(super) fn not_started_in_batch(
        &self,
        tc: &TurnCtx<'_>,
        a: &Action,
        call: &ToolUse,
        tool: &str,
        (before, after, steps): (&str, &str, Value),
    ) -> Result<CallOutcome> {
        let a = if a.state.is_settled() {
            a.clone()
        } else {
            tc.kernel.cancel_verified(&a.correlation_id, None)?
        };
        tc.record(&fact::tool::JobNotStarted { action: &a, tool });
        let (status, text) = not_run_answer(&a);
        let mut meta = Value::Null;
        crate::cancel::stopped_meta(&mut meta, status, &a);
        meta["steps"] = steps;
        self.answer(
            tc,
            ResultNode {
                correlation_id: Some(&a.correlation_id),
                meta,
                ..ResultNode::new(&call.id, tool, status, format!("{before}{text}{after}"))
            },
        )?;
        Ok(CallOutcome::Done { status })
    }

    /// An approved `proc.sudo`'s argv and password, once the wall is asked again (issue 91): a call
    /// the owner approved runs from `run_confirmed` and from a recovered authorization without the
    /// gate, and another participant's message may have joined the conversation between his press
    /// and now, or be on its way in (issue 93; asked once more at the spawn, under the door).
    async fn sudo_ready(
        &self,
        tc: &TurnCtx<'_>,
        tool: &str,
        call_id: &str,
        spec: &JobSpec,
        path: Option<&str>,
    ) -> std::result::Result<crate::sudo::Prepared, String> {
        let others = self.job_waits.steers.inbound.others(tc.session_id);
        if let Some(why) = crate::sudo::refusal_at_launch(tc, tool, call_id, others) {
            return Err(why);
        }
        let p = self.sudo.prepare(&spec.argv, path).await?;
        #[cfg(test)]
        super::waits::inbound::seam::at_launch(tc.session_id).await;
        Ok(p)
    }

    /// Start the job: its pid, or why it was not started. A sudo job's password goes with the
    /// spawn, as its input, or nowhere. An approved `proc.sudo` is asked once more at the spawn
    /// itself, under its session's door (issue 93): another participant's input that has reached
    /// the daemon and is not in the record yet (in its lane, an untaken steer, waiting for its
    /// admission) refuses it, and one arriving now enters after it. One he did not press for is told
    /// to him there first, or does not start (`sudo::told`).
    fn spawn(
        &self,
        tc: &TurnCtx<'_>,
        (tool, call, ran_at): (&str, &ToolUse, Posture),
        sudo: Option<&crate::sudo::Prepared>,
        spool: &Spool,
        args: &WrapperArgs,
        waiting: &super::waits::Waiting,
    ) -> std::result::Result<u32, String> {
        let started = |r: Result<u32>| r.map_err(|e| format!("could not start the job: {e}"));
        let Some(p) = sudo else {
            return started(self.launcher.launch(spool, args, waiting.done()));
        };
        self.job_waits.steers.inbound.held(tc.session_id, |others| {
            if let Some(why) = crate::sudo::refusal_at_launch(tc, tool, &call.id, others) {
                return Err(why);
            }
            crate::sudo::told::tell(tc, call, args, ran_at)?;
            started(match &p.stdin {
                Some(bytes) => self.launcher.launch_fed(spool, args, waiting.done(), bytes),
                None => self.launcher.launch(spool, args, waiting.done()),
            })
        })
    }

    /// Start a job that took a one-run grant (issue 64): the last look at the spawn itself, under its
    /// session's door as an approved `proc.sudo`'s is, and the key laid in only when that says yes;
    /// the job goes on without it when not. The rows that tell of it are on disk before the key is
    /// laid in; when they cannot be, the job does not start.
    fn spawn_with_key(
        &self,
        tc: &TurnCtx<'_>,
        correlation_id: &str,
        once: &mut crate::broker::ForJob,
        spool: &Spool,
        args: &mut WrapperArgs,
        waiting: &super::waits::Waiting,
    ) -> std::result::Result<u32, String> {
        use crate::config_change::vault_use::once::hand_over;
        self.job_waits.steers.inbound.held(tc.session_id, |others| {
            hand_over(self, tc, (correlation_id, &args.argv), others, once)?;
            once.lay(args);
            (self.launcher.launch(spool, args, waiting.done()))
                .map_err(|e| format!("could not start the job: {e}"))
        })
    }

    /// A stop or a cancel that came during the launch read the spool before the
    /// pid was in it, and reached nothing: the job is stopped here, now that its
    /// pid is written (theseus-36to). The stop writes `cancel = requested`, then
    /// reads the pid; the launch writes the pid, then this reads the cancel: one
    /// of them sees the other. When both do, the job gets a second SIGTERM, which
    /// is harmless. Never inside `before_a_message`, which would drop it.
    pub(super) async fn stop_if_told(
        &self,
        tc: &TurnCtx<'_>,
        correlation_id: &str,
        pid: u32,
    ) -> Result<()> {
        let a = tc.kernel.action(correlation_id)?;
        if a.is_some_and(|a| a.cancel.is_some()) {
            self.stop_launched(tc, correlation_id, pid).await;
        }
        Ok(())
    }

    /// Stop a job a stop or a cancel reached during its launch
    /// (theseus-36to), through the one stop (`terminate_all`): its wrapper
    /// is asked to stop its tree, and its cancel walks to a verdict. A
    /// cancel step on an action the stop already settled writes nothing, so
    /// the `job.stopped_at_launch` row is what says the job was stopped.
    async fn stop_launched(&self, tc: &TurnCtx<'_>, correlation_id: &str, pid: u32) {
        let ended = self
            .terminate_all(tc.kernel, tc.store, &[correlation_id.to_string()], false)
            .await;
        for e in ended.iter().filter(|e| e.written) {
            e.record(&tc.rec());
        }
        let gone = ended.iter().all(|e| e.verdict.verified());
        tc.record(&fact::tool::JobStoppedAtLaunch {
            correlation_id,
            pid,
            gone,
        });
    }

    /// The turn's look at its job (7.1). A completion the wrapper has spooled
    /// is taken with the result's node in one frame: the drain leaves it to
    /// the waiting turn. A job something else settled (a stop or a cancel,
    /// W1; the drain, once the wait has ended; the reconciler) is answered
    /// from its action in a frame of its own, as before. None while it runs.
    pub(super) fn look_at_job(
        &self,
        tc: &TurnCtx<'_>,
        look: &Look<'_>,
    ) -> Result<Option<ResultStatus>> {
        self.job_waits.looked();
        let id = look.correlation_id;
        let action = || {
            tc.kernel
                .action(id)?
                .ok_or_else(|| anyhow!("action {id} vanished"))
        };
        let mut egress = false;
        if let Some(c) = look.spool.read_completion(id)? {
            let a = action()?;
            let took = match a.state {
                ActionState::Dispatched | ActionState::OutcomeUnknown => {
                    let status = match c.outcome {
                        Outcome::Succeeded => ResultStatus::Ok,
                        Outcome::Failed => ResultStatus::Error,
                        Outcome::Unknown => ResultStatus::Unknown,
                    };
                    let input = Some(&look.call.input);
                    let ended = (Some(&c), status);
                    let r =
                        self.job_result_of(tc.store, &a, ended, &look.call.id, look.tool, input);
                    let r = look.dressed(r);
                    // Its egress rows ride in the frame that writes it (18c).
                    crate::egress::record(tc, &self.sandbox, &a, &r.meta["detail"]);
                    egress = true;
                    let node = self.result_node(tc, r);
                    self.take_with_result(tc, &c, &node)?
                        .then_some((node, status))
                }
                // Settled already: taken, which writes nothing, or late after
                // a cancel, which the action records.
                _ => {
                    tc.kernel.take_completion_with(&c, vec![])?;
                    None
                }
            };
            look.spool.remove(&look.spool.completion_path(id))?;
            look.spool.remove_pid(&id.to_string());
            if let Some((node, status)) = took {
                Self::announce_end(tc, &node);
                self.remove_job_output(&a);
                return Ok(Some(status));
            }
        }
        let a = action()?;
        if !matches!(
            a.state,
            ActionState::Succeeded
                | ActionState::Failed
                | ActionState::OutcomeUnknown
                | ActionState::Cancelled
        ) {
            return Ok(None);
        }
        let r = look.dressed(self.job_result(
            tc.store,
            &a,
            &look.call.id,
            look.tool,
            Some(&look.call.input),
        ));
        // Unless a take that lost recorded them already.
        if !egress {
            crate::egress::record(tc, &self.sandbox, &a, &r.meta["detail"]);
        }
        let status = self.answer(tc, r)?;
        self.remove_job_output(&a);
        Ok(Some(status))
    }

    /// A job's completion and its result's node, taken in one frame (7.1), as
    /// `complete` writes an in-process call's. Whether this took it: not when the drain
    /// or the reconciler had, or a cancel had settled the call.
    fn take_with_result(&self, tc: &TurnCtx<'_>, c: &Completion, node: &Node) -> Result<bool> {
        let sid = tc.session_id;
        let accepted = tc.kernel.take_completion_with(c, vec![node.record()?])?;
        let took = accepted.wrote();
        if took {
            self.queue_content(sid, std::slice::from_ref(node));
        }
        Ok(took)
    }

    /// Has the job settled? Takes a spooled completion if it is there (with
    /// the harness's own drain, whichever is first) and returns the settled
    /// action.
    pub(super) fn job_settled(
        kernel: &Kernel,
        spool: &Spool,
        correlation_id: &str,
    ) -> Result<Option<Action>> {
        if let Some(c) = spool.read_completion(correlation_id)? {
            kernel.take_completion_with(&c, vec![])?;
            spool.remove(&spool.completion_path(correlation_id))?;
            spool.remove_pid(&correlation_id.to_string());
        }
        let a = kernel
            .action(correlation_id)?
            .ok_or_else(|| anyhow!("action {correlation_id} vanished"))?;
        // A job a stop or a cancel killed is settled too: the turn waiting on
        // it hears so at once, not at its bound (W1).
        Ok(match a.state {
            ActionState::Succeeded
            | ActionState::Failed
            | ActionState::OutcomeUnknown
            | ActionState::Cancelled => Some(a),
            _ => None,
        })
    }

    /// A settled job's result: how it ended (its exit code, a timeout, or an
    /// unknown outcome), then its output, the tail of it when it is long.
    /// Answer it with `answer_job`, which then deletes the raw output.
    /// `input` is the call's, by which a job of a listed program is marked
    /// (theseus-b5cl).
    pub(super) fn job_result<'a>(
        &self,
        store: &Store,
        a: &'a Action,
        tool_use_id: &'a str,
        tool: &'a str,
        input: Option<&Value>,
    ) -> ResultNode<'a> {
        // A hands group's aggregate (AWS design §3.3): no raw output.
        if a.tool == crate::aws::hands::RUN {
            return Self::hands_result(store, a, tool_use_id, tool);
        }
        let completion: Option<Completion> = store
            .inner()
            .as_ref()
            .latest_by_key(theseus_store::kinds::COMPLETION, &a.correlation_id)
            .ok()
            .flatten()
            .and_then(|r| r.decode().ok());
        let status = match a.state {
            ActionState::Succeeded => ResultStatus::Ok,
            ActionState::Failed => ResultStatus::Error,
            ActionState::Cancelled => ResultStatus::Cancelled,
            _ => ResultStatus::Unknown,
        };
        let ended = (completion.as_ref(), status);
        self.job_result_of(store, a, ended, tool_use_id, tool, input)
    }

    /// The line a job's result ends with when its call ran the daemon's own
    /// CLI for what the history tool answers, and this runtime offers it
    /// (theseus-8c8s; issue 46).
    fn native_hint(&self, input: Option<&Value>) -> Option<String> {
        self.registry.get(crate::view::history::HISTORY_TOOL)?;
        crate::native::hint(input?, theseus_protocol::now_unix_ms())
    }

    /// `job_result` from how the job `ended`: its completion and the status
    /// it settles the call as. The turn's take has them before the action
    /// does, and writes the two in one frame (7.1).
    #[expect(clippy::too_many_lines, reason = "shape budget: split it")]
    fn job_result_of<'a>(
        &self,
        store: &Store,
        a: &'a Action,
        (completion, status): (Option<&Completion>, ResultStatus),
        tool_use_id: &'a str,
        tool: &'a str,
        input: Option<&Value>,
    ) -> ResultNode<'a> {
        // A job a cancel stopped has no completion: its wrapper left its report beside the verdict
        // (theseus-zupk), so what it reached on the network is read as a finished job's is.
        let detail = completion
            .map(|c| c.detail.clone().unwrap_or(Value::Null))
            .or_else(|| self.spool.as_ref()?.read_detail(&a.correlation_id))
            .unwrap_or(Value::Null);
        // An L1 job's launch, as health's last one (theseus-gyin).
        if let Some(c) = completion {
            self.sandbox.launched(&detail, c.started_at_ms);
        }
        // A value a one-run grant gave this job is in nothing kept of it (issue 64).
        let lent = self.loaned(store, &a.correlation_id);
        let Tail {
            text: out,
            total,
            unread,
        } = lent.ended(self.raw_output(a).as_deref(), MAX_RESULT_READ as u64);
        // Nor a sudo job's password (lane D), by the action's own tool: the job
        // tools deliver a job's result under `proc.run`'s name.
        let out = self.sudo.scrubbed(&a.tool, out);
        let exit = detail.get("exit_code").and_then(Value::as_i64);
        let header = match (
            status,
            exit,
            detail.get("timed_out").and_then(Value::as_bool),
        ) {
            // Cut at its limit: the limit, how long it ran, and where (issue 37).
            (_, _, Some(true)) => format!(
                "[timed out and killed]\n{}",
                super::cut::line(&detail, &self.ran_in(tool, input, (store, &a.session_id)))
            ),
            // A `/stop` killed it (W1), or a cancel did.
            (ResultStatus::Cancelled, _, _) => format!(
                "[cancelled: {}{}]\n",
                a.resolution
                    .as_deref()
                    .unwrap_or("its execution was cancelled"),
                crate::cancel::words(a).map_or(String::new(), |w| format!("; {w}"))
            ),
            (ResultStatus::Unknown, _, _) => {
                crate::wrapper_lost::words(completion.map(|c| c.producer.as_str()))
            }
            (_, Some(c), _) => format!(
                "[exit code {c}{}]\n",
                self.ran_in(tool, input, (store, &a.session_id))
            ),
            // Its command never started: why, never an empty result
            // (theseus-f7tz).
            _ => super::not_started::line(&detail, self.registry.get(crate::term::SEND).is_some())
                .unwrap_or_default(),
        };
        let header = match detail.get("covered").and_then(Value::as_str) {
            Some(why) => format!("{header}{why}\n"),
            None => header,
        };
        // A job that printed past the cap kept only the cap's worth: the
        // result says how much it printed, how much was dropped, and how to
        // get the rest (theseus-102), as the cap's line does (theseus-46v).
        // Since theseus-gsn9 the cap keeps the output's two ends, and the
        // bytes dropped are those between them; a wrapper from before keeps
        // the head alone.
        let dropped = detail.get("dropped").and_then(Value::as_u64).unwrap_or(0);
        let ends = match (
            detail.get("head").and_then(Value::as_u64),
            detail.get("tail").and_then(Value::as_u64),
        ) {
            (Some(h), Some(t)) => Some((h, t)),
            _ => None,
        };
        let bytes = |n: u64| narrative::count(n, "byte", "bytes");
        let header = match dropped {
            0 => header,
            d => {
                let cap = detail
                    .get("output_max_bytes")
                    .and_then(Value::as_u64)
                    .unwrap_or(total);
                let rest = self
                    .registry
                    .get(tool)
                    .map(|t| t.rest(""))
                    .filter(|r| !r.is_empty())
                    .map(|r| format!("; {r}"))
                    .unwrap_or_default();
                match ends {
                    Some((h, t)) => format!(
                        "{header}[truncated: it printed {}, more than its output cap of {}: its \
                         first {} and its last {} are kept, and the {} between them were \
                         dropped{rest}]\n",
                        bytes(h + d + t),
                        size(cap),
                        bytes(h),
                        bytes(t),
                        bytes(d),
                    ),
                    None => format!(
                        "{header}[truncated: it printed {}, and the {} past its output cap of {} \
                         were dropped{rest}]\n",
                        bytes(total + d),
                        bytes(d),
                        size(cap),
                    ),
                }
            }
        };
        // The end the copy held when the wrapper reported, which the file
        // takes only at the pipe's end (theseus-gsn9).
        let header = match detail.get("held").and_then(Value::as_u64) {
            Some(n) if n > 0 => format!(
                "{header}[when it reported, a process it started still held its output open, and \
                 its last {} were not yet written]\n",
                bytes(n)
            ),
            _ => header,
        };
        let header = format!(
            "{header}{}{}{}{}",
            cap_line(&detail).unwrap_or_default(),
            memory_line(&detail).unwrap_or_default(),
            super::not_started::uncapped(&detail).unwrap_or_default(),
            beside::line(
                &a.execution_id,
                &a.correlation_id,
                completion.map(|c| c.finished_at_ms)
            ),
        );
        // No report, and the file stopped where the head does: the output
        // went past the head, and its end waited in the job's wrapper, which
        // was killed before the pipe's end (theseus-gsn9).
        let (head, tail) = theseus_kernel::redact::split(self.output_max_bytes);
        let header = if completion.is_none() && tail > 0 && total == head {
            format!(
                "{header}[its output reached the first {}, all the file takes before the end, and \
                 its end was lost: the job's wrapper was killed before it could write it]\n",
                bytes(head)
            )
        } else {
            header
        };
        // Only the end of a very long output is read: the cut says so, as the
        // cap's does for what it leaves out (theseus-46v).
        let header = match (unread, dropped, ends) {
            (0, _, _) => header,
            (n, 0, _) | (n, _, Some(_)) => format!(
                "{header}[the first {} of {} not read; its last {} follow]\n",
                bytes(n),
                if dropped == 0 {
                    "its output"
                } else {
                    "what was kept"
                },
                size(total - n)
            ),
            (n, _, None) => format!(
                "{header}[the first {} of what was kept not read; the {} before the cap follow]\n",
                bytes(n),
                size(total - n)
            ),
        };
        // A job that reached a host beyond `[sandbox] egress` brought back
        // outside text (18c; theseus-gyin). Its command is not read for one (issue 174).
        let operator = crate::rsi::deps::builder::operator_list_of(self, &a.session_id);
        let egress = crate::egress::marker(&detail, !out.is_empty(), &operator, || {
            confirm_proposal(store, a, None).map_or_else(|_| vec![], |p| egress::bound(&p))
        });
        // An ask past `proc_timeout_max_secs` was cut; this call is told so (theseus-spntl).
        let clamp = input
            .and_then(|i| super::proc_cap::asked_beyond(i, self.ctx.proc_timeout_max_secs))
            .map(|asked| super::proc_cap::note(asked, self.ctx.proc_timeout_max_secs));
        let header = format!(
            "{}{}{header}",
            clamp.as_ref().map_or("", |(_, line)| line),
            sandbox::result_lines(&detail)
        );
        // Where its output is, kept whole should the cap cut it (theseus-v73m);
        // never a sudo job's, whose raw output is not scrubbed (lane D).
        // A job's that was lent a key is kept as it was read, clean of it, never as the file is.
        let kept = (!out.is_empty() && a.tool != crate::sudo::TOOL).then(|| super::kept::Source {
            raw: self.raw_output(a).filter(|_| !lent.any()),
            unread,
            from_end: out.len(),
            after: 0,
        });
        let header = match lent {
            super::loaned::Loaned::Known(_) => lent.clean(header),
            _ => header,
        };
        let raw = if out.is_empty() && detail.get("spawn_error").is_some() {
            header
        } else if out.is_empty() {
            format!("{header}(no output)")
        } else {
            format!("{header}{out}")
        };
        let duration_ms = detail.get("duration_ms").and_then(Value::as_u64);
        let mut meta = json!({"exit_code": exit, "detail": detail});
        lent.clean_value(&mut meta["detail"]);
        // Theseus's own line naming the typed acts (issue 98), named beside the text so no reader takes it for output.
        let typed_line = self.call_groups.take_hint(&a.correlation_id);
        if let Some(line) = &typed_line {
            meta[crate::call_groups::hint::META] = Value::String(line.clone());
        }
        if let Some((note, _)) = clamp {
            meta[super::proc_cap::KEY] = note;
        }
        crate::cancel::stopped_meta(&mut meta, status, a);
        ResultNode {
            correlation_id: Some(&a.correlation_id),
            duration_ms,
            bytes_total: Some(total),
            external: egress,
            meta,
            hint: join_hints(
                self.sudo
                    .hint(&a.tool, &out)
                    .or_else(|| self.native_hint(input)),
                typed_line,
            ),
            kept,
            ..ResultNode::new(tool_use_id, tool, status, raw)
        }
    }

    /// A job's result on its own frame, announced; then the job's raw output
    /// goes (theseus-wz2). The file held what the job printed, a printed
    /// secret too; the node holds the same text, capped, and nothing reads the
    /// file again. A restart between the
    /// two leaves the file, 0600 in the private spool.
    pub(super) fn answer_job(
        &self,
        tc: &TurnCtx<'_>,
        r: ResultNode<'_>,
        a: &Action,
    ) -> Result<ResultStatus> {
        // Its egress rows ride in the frame that writes it (18c).
        crate::egress::record(tc, &self.sandbox, a, &r.meta["detail"]);
        let status = self.answer(tc, r)?;
        self.remove_job_output(a);
        Ok(status)
    }

    /// Where a job's raw output is: the file its completion names, or, for a
    /// job killed before its completion (a stop, a cancel), the spool's file
    /// for its id, when there is one (theseus-ewev). A stopped job's result
    /// reads it too, so it shows what the job printed before the stop.
    pub(super) fn raw_output(&self, a: &Action) -> Option<String> {
        a.result_ref.clone().or_else(|| {
            let path = self.spool.as_ref()?.result_path(&a.correlation_id);
            path.exists().then(|| path.to_string_lossy().into_owned())
        })
    }

    /// Delete a job's raw output once its result's node is written
    /// (theseus-wz2). A job killed before its completion has no `result_ref`,
    /// so its file waited for the spool's sweep after its cancelled result was
    /// written; now it goes then too (theseus-ewev). Neither goes while the
    /// job's wrapper still lives, as the sweep checks: a job can report while a
    /// process it started holds its output open, and its wrapper then still
    /// writes the file (its end waits in the ring), so the file stays, and
    /// the sweep takes it once the wrapper has exited (theseus-5wgd).
    pub(crate) fn remove_job_output(&self, a: &Action) {
        let Some(spool) = &self.spool else {
            return;
        };
        let corr = &a.correlation_id;
        if spool.wrapper_lives(corr) {
            return;
        }
        beside::forget(corr);
        spool.remove_detail(corr);
        match a.result_ref.as_deref() {
            Some(path) => self.remove_raw_output(path),
            None => self.remove_raw_output(&spool.result_path(corr).to_string_lossy()),
        }
    }

    /// Delete a job's raw output, once its result's node is written
    /// (theseus-wz2). A failure is a warning: the file stays 0600 in the
    /// private spool.
    pub(super) fn remove_raw_output(&self, path: &str) {
        if let Some(spool) = &self.spool {
            if let Err(e) = spool.remove_result(std::path::Path::new(path)) {
                tracing::warn!(path, error = %format!("{e:#}"), "a job's raw output was not removed");
            }
        }
    }
}

/// Why a tool call may not set this variable, when the variable is `PATH`
/// (theseus-v4cj, part 3 of the ask). A per-call `PATH` is **refused by
/// name**: never silently dropped, so a model is told its call did not run,
/// and never honoured, because a model that could re-point `PATH` could put a
/// directory it writes in front of every program the gate judged by argv.
/// `path_prepend` is the operator's way to put a directory first, and
/// `job_path::merge` is the only thing that builds a job's `PATH`.
fn job_path_refusal(name: &str) -> Option<String> {
    name.eq_ignore_ascii_case("PATH").then(|| {
        format!(
            "environment variable {name} may not be set by a tool call: a job's PATH is the \
             daemon's own merged with the login shell's, and `[tools] path_prepend` is the \
             operator's way to put a directory first"
        )
    })
}

/// How long a blocking call waits for its job's result: the configured wait, or when the job's limit is shorter, the
/// limit, five seconds for the start and the result, and the worst case of the job's own kill (`CUT_WORST`), so the
/// call never answers "still running" of a job its limit has already cut and that is being stopped. The product's
/// constants are added, never scaled.
pub(super) fn call_wait(proc_sync_secs: u64, limit_secs: u64) -> Duration {
    Duration::from_secs(limit_secs.saturating_add(5))
        .saturating_add(theseus_kernel::job::CUT_WORST)
        .min(Duration::from_secs(proc_sync_secs))
}

/// What a blocking call answers when its job is still running at the end of its wait: the wait the call
/// had, not the configured one (a job with a short limit is waited for its limit, five seconds and `CUT_WORST` only).
fn still_running(name: &str, waited: Duration, timeout_secs: u64) -> String {
    format!(
        "Still running as job {name} after {} s (timeout {timeout_secs} s). job_read, job_wait or \
         job_stop it; its result also arrives by itself when it ends.",
        waited.as_secs()
    )
}

impl ToolRuntime {
    /// Where the job `plan` describes would run, and on what PATH, as the gate reads both.
    pub(crate) fn runs_at<'a>(
        &'a self,
        plan: &'a theseus_tools::Plan,
        input: &'a Value,
    ) -> (&'a Path, Option<&'a str>) {
        let cwd = plan
            .resources
            .iter()
            .find(|r| r.access == theseus_tools::Access::Exec)
            .map_or(self.ctx.cwd.as_path(), |r| r.path.as_path());
        let path = input
            .pointer("/env/PATH")
            .and_then(Value::as_str)
            .or_else(|| self.proc_path());
        (cwd, path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A call waits for its job's result past the job's limit by the worst case of the kill that limit makes, so it
    /// is not answering "still running" of a job being stopped; the configured wait is still its ceiling.
    #[test]
    fn a_call_waits_past_its_limit_for_the_worst_case_of_its_own_kill() {
        use theseus_kernel::job::CUT_WORST;
        let wait = call_wait(60, 2);
        assert_eq!(wait, Duration::from_secs(2 + 5) + CUT_WORST);
        assert!(
            wait > Duration::from_secs(7),
            "the kill's worst case is added, not left out"
        );
        assert_eq!(
            call_wait(10, 2),
            Duration::from_secs(10),
            "the configured wait caps it"
        );
        assert_eq!(
            call_wait(60, 3600),
            Duration::from_secs(60),
            "a long limit is the configured wait"
        );
    }

    /// The words say how long the call waited: a 2 s limit's job is waited for 7 s, whatever `proc_sync_secs`
    /// is, and the words said the configured 30 s (the sandbox test's "after 30 s (timeout 2 s)", where the
    /// job had ended at its limit and its result was a few seconds behind).
    #[test]
    fn a_job_still_running_says_how_long_the_call_waited() {
        assert_eq!(
            still_running("j1", Duration::from_secs(7), 2),
            "Still running as job j1 after 7 s (timeout 2 s). job_read, job_wait or job_stop it; its result \
             also arrives by itself when it ends."
        );
    }

    /// Part 3 of theseus-v4cj: a per-call `PATH` is refused with a named
    /// reason, and no other variable is caught by that refusal.
    #[test]
    fn a_per_call_path_is_refused_by_name_and_nothing_else_is() {
        let why = job_path_refusal("PATH").expect("PATH is refused");
        assert!(why.contains("PATH may not be set by a tool call"), "{why}");
        assert!(why.contains("path_prepend"), "{why}");
        // Case does not buy a way past it: `execvp` reads `PATH`, and an
        // environment that holds both is the shell's to disambiguate.
        assert!(job_path_refusal("Path").is_some());
        for name in ["PATHS", "MANPATH", "JAVA_HOME", "PYTHONPATH", "LD_PATH"] {
            assert!(job_path_refusal(name).is_none(), "{name}");
        }
    }

    /// A reader that counts the bytes read from it.
    struct Counted<R> {
        inner: R,
        read: u64,
    }

    impl<R: Read> Read for Counted<R> {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let n = self.inner.read(buf)?;
            self.read += n as u64;
            Ok(n)
        }
    }

    impl<R: Seek> Seek for Counted<R> {
        fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
            self.inner.seek(pos)
        }
    }

    /// Review 2's R3 (theseus-102): a job's output is read by seek, so the
    /// daemon reads its last 4 MiB and no more, whatever the job printed.
    /// Here 40 MiB, of which 4 MiB are read; and a sparse 8 GiB file, which a
    /// whole read could not hold, gives its tail (no disk is filled: the file
    /// is a hole and one line).
    /// A job its cap refused processes says how many and why it may have
    /// failed (theseus-a5nv); one it refused none says nothing.
    #[test]
    fn a_job_its_cap_refused_says_so() {
        assert_eq!(cap_line(&json!({"cpu_us": 5})), None);
        assert_eq!(cap_line(&json!({"pids_refused": 0, "pids_max": 10})), None);
        assert_eq!(
            cap_line(&json!({"pids_refused": 3, "pids_max": 10})).as_deref(),
            Some(
                "[its cap of 10 processes and threads ([tools] job_pids_max) refused it 3 new ones: \
                 what it did may have failed for that]\n"
            )
        );
    }

    /// A job the kernel took processes from for memory says so, what the bound
    /// is and which setting it is, and that the fault may not be its own.
    #[test]
    fn a_job_killed_for_memory_says_so() {
        assert_eq!(memory_line(&json!({"cpu_us": 5})), None);
        assert_eq!(
            memory_line(&json!({"oom_kills": 1, "jobs_memory_max": 107_374_182_400_u64}))
                .as_deref(),
            Some(
                "[memory ran out (all jobs together get at most 100.0 GB, [tools] \
                 jobs_memory_percent), and the kernel killed one of its processes: what it did may \
                 have failed for that and for nothing of its own. Run it again with less at once]\n"
            )
        );
        let two = memory_line(&json!({"oom_kills": 2})).unwrap();
        assert!(two.contains("killed 2 of its processes"), "{two}");
        let out = memory_line(&json!({"group_error": "No space left"})).unwrap();
        assert!(out.contains("its memory had no bound"), "{out}");
    }

    #[test]
    fn a_jobs_output_is_read_by_seek_and_only_its_tail() {
        let big = 40 * 1024 * 1024;
        let mut body = vec![b'.'; big];
        body[..5].copy_from_slice(b"first");
        body[big - 5..].copy_from_slice(b"final");
        let mut r = Counted {
            inner: std::io::Cursor::new(body),
            read: 0,
        };
        let t = read_tail(&mut r, MAX_RESULT_READ as u64).unwrap();
        assert_eq!(r.read, MAX_RESULT_READ as u64, "only the tail is read");
        assert_eq!(t.total, big as u64);
        assert_eq!(t.unread, (big - MAX_RESULT_READ) as u64);
        assert!(t.text.ends_with("final") && !t.text.contains("first"));

        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("act_huge.out");
        let f = std::fs::File::create(&path).unwrap();
        let huge = 8u64 << 30;
        f.set_len(huge - 12).unwrap();
        drop(f);
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap();
        std::io::Write::write_all(&mut f, b"the last one").unwrap();
        drop(f);
        let t = read_result_file(path.to_str());
        assert_eq!(t.total, huge);
        assert_eq!(t.unread, huge - MAX_RESULT_READ as u64);
        assert_eq!(t.text.len(), MAX_RESULT_READ);
        assert!(t.text.ends_with("the last one"));
        assert_eq!(read_result_file(None), Tail::default());
        assert_eq!(
            read_result_file(Some("/no/such/invented.out")),
            Tail::default()
        );
    }

    /// A job whose completion the daemon's drain took, accepted and then
    /// removed, before the turn's look reads as settled from the kernel
    /// (theseus-46ya): the read finds no file, and the action the drain
    /// settled answers the call. Before the drain, it is still running.
    #[test]
    fn a_job_the_drain_settled_reads_as_settled() {
        use std::collections::BTreeMap;
        use theseus_kernel::types::{new_id, Authority, RetryClass, SessionKind};
        use theseus_kernel::{NoEvidence, Proposal};
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("store")).unwrap();
        let kernel = Kernel::new(
            store.shared(),
            std::sync::Arc::new(theseus_kernel::RealClock),
            Default::default(),
        );
        kernel.startup(None, &NoEvidence).unwrap();
        let spool = Spool::open(&dir.path().join("spool")).unwrap();
        let exec = kernel
            .open_execution(
                &new_id("ses"),
                SessionKind::Conversation,
                Authority {
                    principal: "rig".into(),
                    delegated_by: None,
                    ceilings: BTreeMap::from([("tools".into(), "proc".into())]),
                },
                Some(1_000_000_000),
                None,
            )
            .unwrap()
            .id;
        kernel.wake_input(&exec).unwrap();
        let g = kernel.admit(&exec).unwrap();
        let p = Proposal {
            tool: "proc.run".into(),
            args: json!({"argv": ["true"]}),
            resource: None,
            policy_context: json!({}),
        };
        let a = kernel
            .plan_and_dispatch(&g, &p, RetryClass::SafeToRepeat, Some(60_000), 0, |_| {
                Ok(vec![])
            })
            .unwrap();
        let corr = a.correlation_id;
        assert!(ToolRuntime::job_settled(&kernel, &spool, &corr)
            .unwrap()
            .is_none());
        let path = spool
            .write(&Completion {
                correlation_id: corr.clone(),
                outcome: Outcome::Succeeded,
                result_ref: None,
                external_op_id: None,
                started_at_ms: 1,
                finished_at_ms: 2,
                producer: "rig".into(),
                signature: None,
                cost_micros: None,
                detail: None,
            })
            .unwrap();
        // The drain, as `Driver::drain_spool` does it: accept, then remove.
        kernel
            .accept_completion(&spool.drain().unwrap().completions[0].1)
            .unwrap();
        spool.remove(&path).unwrap();
        let done = ToolRuntime::job_settled(&kernel, &spool, &corr)
            .unwrap()
            .expect("the drain settled it");
        assert_eq!(done.state, ActionState::Succeeded);
    }

    /// A cut through a UTF-8 character moves to the character's end, and the
    /// bytes it skips count as not read.
    #[test]
    fn a_tail_cut_through_a_character_starts_at_the_next_one() {
        // "é" is two bytes: a cut 3 bytes from the end lands inside it.
        let mut r = std::io::Cursor::new("aé\nbc".as_bytes().to_vec());
        let t = read_tail(&mut r, 4).unwrap();
        assert_eq!(t.text, "\nbc");
        assert_eq!((t.total, t.unread), (6, 3));
    }
}

//! The one stop of the calls a cancel reaches (M4 18a; design §2.3). Every
//! path that tells running calls to stop (a cancel, a task's cancel, `/stop`,
//! the disk's floor, and a stop that met a job's launch) ends their backends
//! through `ToolRuntime::terminate_all`, which says how each one stopped:
//!
//! - **A job:** its wrapper is asked to stop its whole tree, or, for a
//!   wrapper from before 18a, its process group is stopped as before
//!   (`theseus_kernel::job::Stopping`). The verdict says how it is known: the
//!   job's pid namespace (L1; its cgroup in records from before
//!   theseus-gyin), its cgroup on a delegated daemon (L0, theseus-a5nv), its
//!   process tree (L0), or its group.
//! - **An async tool's task** (`http.fetch`, `web.search`): aborted, and
//!   verified once its handle has finished (`task`).
//! - **A hand, or a group of hands** (AWS design §3.3; step 40 part 2):
//!   Fargate's `StopTask`, verified once ECS shows the task STOPPED (`ecs`);
//!   Lambda's none (`unsupported`, its timeout the bound). A group's call
//!   stops its whole group (`aws::hands::cancel`).
//! - **Anything else** runs in process to its end, within its deadline:
//!   unsupported, and its real outcome is recorded when it ends.
//!
//! Each verdict is written on its action (ACTION schema 3), counted for
//! health, and recorded as a fact: `action.cancel_verified`,
//! `action.cancel_uncertain`, or `action.cancel_unsupported`.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use theseus_kernel::{Action, ActionState, CancelState, Kernel, Verdict, VerifiedBy};
use theseus_protocol::{CancelCount, CancelVerdict};

use crate::fact;
use crate::node::ResultStatus;
use crate::toolrun::ToolRuntime;

/// The hands a stop reached, by group: whether the group's call is among
/// them (so all its hands stop), and its hands named one by one.
type HandGroups = BTreeMap<String, (bool, Vec<String>)>;

/// Why a call with neither a job nor a task cannot be reached.
const IN_PROCESS: &str = "it runs in process to its end, within its deadline";

/// Why a job not yet launched cannot be: its launch stops it (theseus-36to).
const NOT_LAUNCHED: &str = "its job had not started; its launch stops it";

/// What a cancel can reach besides jobs, and what health counts of each
/// backend's cancels (M4 18a).
#[derive(Default)]
pub struct Stops {
    /// Each running async tool's task, by its call's correlation id.
    tasks: Mutex<HashMap<String, tokio::task::AbortHandle>>,
    /// Cancels since the daemon started, by backend and how they ended.
    counts: Mutex<BTreeMap<(&'static str, &'static str), u64>>,
    /// Where each count is also a metric, `theseus.cancel` (theseus-qdk5):
    /// set once the core has built its telemetry.
    telemetry: std::sync::OnceLock<crate::telemetry::Telemetry>,
}

/// An async tool's task, reachable by a cancel while this lives.
pub struct Tracked {
    stops: std::sync::Arc<Stops>,
    correlation_id: String,
}

impl Drop for Tracked {
    fn drop(&mut self) {
        self.stops
            .tasks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&self.correlation_id);
    }
}

impl Stops {
    /// Make call `correlation_id`'s task reachable by a cancel, until the
    /// guard drops.
    pub fn track(
        self: &std::sync::Arc<Self>,
        correlation_id: &str,
        task: tokio::task::AbortHandle,
    ) -> Tracked {
        self.tasks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(correlation_id.to_string(), task);
        Tracked {
            stops: self.clone(),
            correlation_id: correlation_id.to_string(),
        }
    }

    /// Whether call `correlation_id`'s task is reachable by a cancel yet: a
    /// test's cancel waits for it, since one that lands between the call's
    /// dispatch and its `track` finds no task (`unsupported`).
    #[cfg(test)]
    pub(crate) fn tracks(&self, correlation_id: &str) -> bool {
        self.tasks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains_key(correlation_id)
    }

    fn take(&self, correlation_id: &str) -> Option<tokio::task::AbortHandle> {
        self.tasks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(correlation_id)
    }

    /// The telemetry each cancel is counted in, once the core has built it.
    pub fn export_to(&self, telemetry: crate::telemetry::Telemetry) {
        let _ = self.telemetry.set(telemetry);
    }

    fn count(&self, backend: &'static str, state: &'static str) {
        *self
            .counts
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry((backend, state))
            .or_default() += 1;
        if let Some(t) = self.telemetry.get() {
            t.record_cancel(backend, state);
        }
    }

    /// Health's counts: each backend's cancels since the start, by how they
    /// ended.
    pub fn counts(&self) -> Vec<CancelCount> {
        self.counts
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .map(|(&(backend, state), &n)| CancelCount {
                backend: backend.into(),
                state: state.into(),
                n,
            })
            .collect()
    }
}

/// How one call a stop reached ended: its action after the cancel's last
/// step, its backend, and the verdict. `written`: this stop's last step wrote
/// it. A job a stop at its launch ended, whose action an earlier stop had
/// settled `unsupported`, is stopped all the same, and its action takes the
/// launch stop's verdict (theseus-36to, theseus-vn4d).
pub struct Ended {
    pub action: Action,
    pub backend: &'static str,
    pub verdict: Verdict,
    pub written: bool,
    /// Its fact's row rode in the frame that wrote its last step
    /// (theseus-dwoj): recording it announces the rest.
    pub row: bool,
}

impl Ended {
    /// A call the stop reached, with its verdict: the one its action holds,
    /// or `seen`, a job's whose action an earlier step had settled. `row`:
    /// its fact's row rode in its step's frame.
    fn of(a: Action, seen: Option<Verdict>, backend: &'static str, row: bool) -> Option<Self> {
        let written = seen.is_none();
        let verdict = seen.or_else(|| a.verdict.clone())?;
        Some(Self {
            action: a,
            backend,
            verdict,
            written,
            row,
        })
    }

    /// The cancel's state, as health and the facts name it.
    fn state(&self) -> &'static str {
        match self.action.cancel {
            Some(CancelState::TerminationVerified) => "verified",
            Some(CancelState::Unsupported) => "unsupported",
            _ => "uncertain",
        }
    }

    /// The verdict as the wire carries it.
    pub fn wire(&self) -> CancelVerdict {
        wire(&self.action, &self.verdict)
    }

    /// Its fact, on `rec`'s channels: every one but the row when the row
    /// rode in its step's frame.
    pub fn record(&self, rec: &fact::Rec<'_>) {
        fn on<F: fact::Fact>(rec: &fact::Rec<'_>, f: &F, row: bool) {
            if row {
                rec.announce(f);
            } else {
                rec.record(f);
            }
        }
        let (action, verdict) = (&self.action, &self.verdict);
        match self.state() {
            "verified" => on(
                rec,
                &fact::cancel::CancelVerified { action, verdict },
                self.row,
            ),
            "unsupported" => on(
                rec,
                &fact::cancel::CancelUnsupported { action, verdict },
                self.row,
            ),
            _ => on(
                rec,
                &fact::cancel::CancelUncertain { action, verdict },
                self.row,
            ),
        }
    }
}

/// A stop whose backends have ended (`ToolRuntime::stop_backends`): the calls
/// whose steps it wrote, each job's verdict still to write, and every call
/// it was asked to stop.
pub(crate) struct Stopped {
    ended: Vec<Ended>,
    jobs: Vec<(String, Verdict)>,
    to_kill: Vec<String>,
}

impl Stopped {
    /// The executions whose jobs' verdicts are still to write: what a frame
    /// that writes them names.
    pub(crate) fn executions(&self, kernel: &Kernel) -> Vec<String> {
        let mut ids: Vec<String> = self
            .jobs
            .iter()
            .filter_map(|(corr, _)| kernel.action(corr).ok().flatten())
            .map(|a| a.execution_id)
            .collect();
        ids.sort();
        ids.dedup();
        ids
    }

    /// Each stopped job's last steps, on `k`, a transaction's view: its
    /// acknowledgement and its verdict (verified or uncertain), and, when
    /// `rows`, its fact's row, so a cancel's steps on one job are one frame
    /// with the rest of the transaction (theseus-dwoj). A job whose action
    /// settled meanwhile keeps that; its verdict is still said. Each job's
    /// steps are a transaction of their own inside, so one that fails takes
    /// back only itself. Nothing is counted here: `stopped` counts what the
    /// frame wrote.
    pub(crate) fn write_verdicts(&self, k: &Kernel, rows: bool) -> Vec<Ended> {
        let mut ended = Vec::new();
        for (corr, v) in &self.jobs {
            let backend = job_backend(v);
            let Ok(Some(a)) = k.action(corr) else {
                continue;
            };
            if a.state.is_settled() {
                // A job a stop reached before its pid was written settled `unsupported`; its
                // launch's stop has a verdict, which the action takes (theseus-vn4d). Any other
                // settled action is left as it is.
                let a = k.cancel_corrected(corr, v).unwrap_or(a);
                ended.extend(Ended::of(a, Some(v.clone()), backend, false));
                continue;
            }
            let steps = k.frame(&[a.execution_id.as_str()], |k| {
                k.cancel_acknowledged(corr)?;
                let a = if v.verified() {
                    k.cancel_verified(corr, Some(v))?
                } else {
                    k.cancel_uncertain(corr, v)?
                };
                if rows {
                    k.stage(&verdict_row(&a).into_iter().collect::<Vec<_>>())?;
                }
                Ok(a)
            });
            match steps {
                Ok(a) => ended.extend(Ended::of(a, None, backend, rows)),
                Err(e) => {
                    tracing::warn!(error = %format!("{e:#}"), correlation_id = %corr, "a stopped job's verdict was not written");
                }
            }
        }
        ended
    }
}

/// The row of a stop's fact, for a frame a caller builds: the stops a
/// hands group makes itself, when its `until` is met (step 40 part 2).
pub(crate) fn verdict_row(a: &Action) -> Option<theseus_store::NewRecord> {
    let verdict = a.verdict.as_ref()?;
    let session = Some(a.session_id.as_str());
    let r = match a.cancel? {
        CancelState::TerminationVerified => fact::row(
            &fact::cancel::CancelVerified { action: a, verdict },
            session,
            None,
        ),
        CancelState::Unsupported => fact::row(
            &fact::cancel::CancelUnsupported { action: a, verdict },
            session,
            None,
        ),
        _ => fact::row(
            &fact::cancel::CancelUncertain { action: a, verdict },
            session,
            None,
        ),
    };
    r.ok()
}

/// An action's verdict as the wire carries it.
pub fn wire(a: &Action, v: &Verdict) -> CancelVerdict {
    CancelVerdict {
        correlation_id: a.correlation_id.clone(),
        tool: a.tool.clone(),
        state: match a.cancel {
            Some(CancelState::TerminationVerified) => "termination_verified",
            Some(CancelState::Unsupported) => "unsupported",
            _ => "outcome_uncertain",
        }
        .into(),
        verified_by: v.verified_by.as_str().into(),
        killed: v.killed,
        survivors: v.survivors,
        scope: v.scope.clone(),
        ms: v.ms,
        why: v.why.clone(),
    }
}

/// A cancelled call's verdict in words, from its action: "verified: pid
/// namespace, 4 processes", or "not verified: …". None for a call no cancel
/// stopped, or one cancelled before 18a.
pub fn words(a: &Action) -> Option<String> {
    let v = a.verdict.as_ref()?;
    a.cancel?;
    // A job a stop reached before its pid was written: its launch stopped it
    // (`job.stopped_at_launch` says how), and its action keeps the earlier
    // step's `unsupported`, which is no word on the job itself.
    if v.why.as_deref() == Some(NOT_LAUNCHED) {
        return None;
    }
    Some(wire(a, v).words())
}

/// The backend a job's verdict names: L1's pid namespace; L0's cgroup, tree
/// or group; or a job whose verdict cannot tell. A cgroup is L0's
/// (theseus-7ydh): no L1 wrapper writes `Cgroup` since theseus-gyin, so a
/// stop by its cgroup is an L0 job's, on a delegated daemon (theseus-a5nv).
/// Only records from before gyin hold an L1 job's, and this reads only the
/// verdicts of the stop just run (`Stopping::verdicts`).
fn job_backend(v: &Verdict) -> &'static str {
    match v.verified_by {
        VerifiedBy::Pidns => "l1",
        VerifiedBy::Cgroup | VerifiedBy::Tree | VerifiedBy::Group => "l0",
        _ => "job",
    }
}

impl ToolRuntime {
    /// Terminate the backends of the actions a cancel or a stop told to
    /// stop, and walk each one's cancel to its last step, with its verdict.
    /// The jobs are stopped together (theseus-bzq): each is asked at once,
    /// and they share one grace. The waits are the runtime's timer, so no
    /// worker is held meanwhile. A job whose wrapper still runs is stopped
    /// even when its action has settled; a call its own completion settled
    /// keeps that, and its stop writes nothing.
    ///
    /// Each job's last steps, its acknowledgement and its verdict, are
    /// written once its stop has ended, with its fact's row when `rows`,
    /// and every job's in one frame (theseus-dwoj).
    pub(crate) async fn terminate_all(
        &self,
        kernel: &Kernel,
        store: &crate::store::Store,
        to_kill: &[String],
        rows: bool,
    ) -> Vec<Ended> {
        let stopped = self.stop_backends(kernel, store, to_kill).await;
        let ids = stopped.executions(kernel);
        let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
        let written = kernel.frame(&ids, |k| Ok(stopped.write_verdicts(k, rows)));
        let more = written.unwrap_or_else(|e| {
            tracing::warn!(error = %format!("{e:#}"), "a stop's verdicts were not written");
            Vec::new()
        });
        self.stopped(stopped, more)
    }

    /// Stop the backends of the actions a cancel or a stop told to stop:
    /// what each call's stop wrote, and each job's verdict, which its
    /// action does not hold yet (`write_verdicts`).
    pub(crate) async fn stop_backends(
        &self,
        kernel: &Kernel,
        store: &crate::store::Store,
        to_kill: &[String],
    ) -> Stopped {
        let mut ended = Vec::new();
        let (mut jobs, mut tasks) = (Vec::new(), Vec::new());
        let open = |corr: &str| matches!(kernel.action(corr), Ok(Some(a)) if !a.state.is_settled());
        let to_kill = self
            .stop_hands_first(kernel, store, to_kill, &mut ended)
            .await;
        for corr in &to_kill {
            if let Some(pid) = self.spool.as_ref().and_then(|s| s.read_pid(corr)) {
                // Its acknowledgement waits for its verdict's frame: a crash
                // before it leaves the cancel `requested`, which every reader
                // takes as the cancel it is (theseus-dwoj).
                jobs.push((pid, corr.clone()));
            } else if !open(corr) {
            } else if let Some(task) = self.stops.take(corr) {
                let _ = kernel.cancel_acknowledged(corr);
                task.abort();
                tasks.push((corr.clone(), task));
            } else if let Ok(a) = kernel.cancel_unsupported(corr, self.out_of_reach(kernel, corr)) {
                self.settled(&mut ended, a, None, "inproc");
            }
        }
        let t0 = Instant::now();
        let grace = theseus_kernel::job::STOP_GRACE;
        let mut stopping = match (&self.spool, jobs.is_empty()) {
            (Some(spool), false) => Some(theseus_kernel::job::Stopping::start(spool, jobs, grace)),
            _ => None,
        };
        loop {
            let next = stopping
                .as_mut()
                .and_then(theseus_kernel::job::Stopping::poll);
            // A task is gone once its handle has finished, which an abort
            // reaches at the task's next poll.
            let mut i = 0;
            while i < tasks.len() {
                let (corr, task) = &tasks[i];
                let ms = t0.elapsed().as_millis() as u64;
                let v = if task.is_finished() {
                    Verdict {
                        ms,
                        ..Verdict::verified_as(VerifiedBy::Task, None)
                    }
                } else if t0.elapsed() >= grace {
                    let why = format!(
                        "its task had not ended {} ms after its abort",
                        grace.as_millis()
                    );
                    Verdict {
                        ms,
                        ..Verdict::uncertain(VerifiedBy::Task, why)
                    }
                } else {
                    i += 1;
                    continue;
                };
                if open(corr) {
                    let a = if v.verified() {
                        kernel.cancel_verified(corr, Some(&v))
                    } else {
                        kernel.cancel_uncertain(corr, &v)
                    };
                    if let Ok(a) = a {
                        self.settled(&mut ended, a, None, "async");
                    }
                }
                tasks.swap_remove(i);
            }
            if next.is_none() && tasks.is_empty() {
                break;
            }
            let wait = match (next, tasks.is_empty()) {
                (Some(w), true) => w,
                (Some(w), false) => w.min(Duration::from_millis(5)),
                (None, _) => Duration::from_millis(5),
            };
            wait_for_jobs(stopping.as_ref(), wait, tasks.is_empty()).await;
        }
        let jobs = stopping
            .iter()
            .flat_map(theseus_kernel::job::Stopping::verdicts)
            .map(|(corr, v)| (corr.to_string(), v))
            .collect();
        Stopped {
            ended,
            jobs,
            to_kill,
        }
    }

    /// The stop's end, once its verdicts are written (`more`): every call it
    /// ended, `more` counted now, since its frame may have been built twice
    /// (`answer_after_cancel_with`). A turn waiting on a job it stopped hears
    /// at once (W1, 7.1).
    pub(crate) fn stopped(&self, stopped: Stopped, more: Vec<Ended>) -> Vec<Ended> {
        for e in &more {
            self.count_cancel(e);
        }
        for corr in &stopped.to_kill {
            self.job_waits.wake(corr);
        }
        let mut ended = stopped.ended;
        ended.extend(more);
        ended
    }

    /// Stop the hands among `to_kill` by their backends (step 40 part 2),
    /// keeping each that settled in `ended`; the rest, for the other means.
    async fn stop_hands_first(
        &self,
        kernel: &Kernel,
        store: &crate::store::Store,
        to_kill: &[String],
        ended: &mut Vec<Ended>,
    ) -> Vec<String> {
        let (hands, rest) = self.hands_of(kernel, to_kill);
        for (a, backend) in self.stop_hands(kernel, store, hands).await {
            self.settled(ended, a, None, backend);
        }
        rest
    }

    /// The hands among `to_kill`, by group: each group whose call is there
    /// (all its hands stop, `true`), and each other hand by its group; and
    /// the rest.
    fn hands_of(&self, kernel: &Kernel, to_kill: &[String]) -> (HandGroups, Vec<String>) {
        use crate::aws::hands::{group::PREFIX, HAND, RUN};
        let mut groups = HandGroups::new();
        let mut rest = Vec::new();
        for corr in to_kill {
            let a = kernel.action(corr).ok().flatten();
            match a.as_ref().map(|a| (a.tool.as_str(), a.resource.as_deref())) {
                Some((RUN, _)) if self.aws.is_some() => {
                    groups.entry(corr.clone()).or_default().0 = true
                }
                Some((HAND, Some(r))) if self.aws.is_some() && r.starts_with(PREFIX) => groups
                    .entry(r[PREFIX.len()..].to_string())
                    .or_default()
                    .1
                    .push(corr.clone()),
                _ => rest.push(corr.clone()),
            }
        }
        (groups, rest)
    }

    /// Stop these groups' hands by their backends' means
    /// (`aws::hands::cancel`): what each step that settled one wrote, with its
    /// backend.
    async fn stop_hands(
        &self,
        kernel: &Kernel,
        store: &crate::store::Store,
        groups: HandGroups,
    ) -> Vec<(Action, &'static str)> {
        use crate::aws::hands::{cancel, group};
        let Some(aws) = self.aws.as_ref() else {
            return Vec::new();
        };
        let ctx = group::Ctx { kernel, store, aws };
        let mut out = Vec::new();
        for (g, (whole, hands)) in groups {
            let r = if whole {
                cancel::stop_group(&ctx, &g).await
            } else {
                match group::GroupRecord::load(store, &g) {
                    Ok(Some(rec)) => Ok(cancel::stop_hands(&ctx, &rec, &hands).await),
                    Ok(None) => Err(anyhow::anyhow!("no hands group {g}")),
                    Err(e) => Err(e),
                }
            };
            match r {
                Ok(v) => out.extend(v),
                Err(e) => {
                    tracing::warn!(group = %g, error = %format!("{e:#}"), "hands: a stop");
                }
            }
        }
        out
    }

    /// Why a call with no wrapper and no task is out of a cancel's reach: a
    /// job not yet launched (its launch stops it, theseus-36to), or a call
    /// that runs in process to its end.
    fn out_of_reach(&self, kernel: &Kernel, corr: &str) -> &'static str {
        let tool = kernel.action(corr).ok().flatten().map(|a| a.tool);
        match tool
            .and_then(|t| self.registry.get(&t))
            .map(|t| t.backend())
        {
            Some(theseus_tools::Backend::Job) => NOT_LAUNCHED,
            _ => IN_PROCESS,
        }
    }

    /// Keep a call the stop reached, with its verdict, and count it when
    /// this stop's step wrote it. `seen`: the verdict of a job whose action
    /// an earlier step had settled.
    fn settled(
        &self,
        ended: &mut Vec<Ended>,
        a: Action,
        seen: Option<Verdict>,
        backend: &'static str,
    ) {
        if let Some(e) = Ended::of(a, seen, backend, false) {
            self.count_cancel(&e);
            ended.push(e);
        }
    }

    /// Count a call the stop reached when this stop's step wrote it.
    fn count_cancel(&self, e: &Ended) {
        if e.written {
            self.stops.count(e.backend, e.state());
        }
    }
}

/// The wait between two looks at a stop's jobs: until the first asked
/// wrapper exits, its verdict written (theseus-dwoj), or the next deadline;
/// `step` (`poll`'s answer, or the tasks' look) while a job's end no exit
/// tells, or while a task is still to look at.
async fn wait_for_jobs(
    stopping: Option<&theseus_kernel::job::Stopping>,
    step: Duration,
    no_tasks: bool,
) {
    match stopping.and_then(theseus_kernel::job::Stopping::exits) {
        Some((fds, until)) => {
            wait_exits(&fds, if no_tasks { until } else { until.min(step) }).await
        }
        None => tokio::time::sleep(step).await,
    }
}

/// Up to `limit` for the first of these pidfds' processes to exit, on the
/// runtime's reactor; a sleep of `limit` where a pidfd cannot be watched.
async fn wait_exits(pidfds: &[&std::os::fd::OwnedFd], limit: Duration) {
    use std::os::fd::{AsRawFd, RawFd};
    use tokio::io::{unix::AsyncFd, Interest};
    /// A pidfd the stop owns, watched here and never closed here.
    struct Pidfd(RawFd);
    impl AsRawFd for Pidfd {
        fn as_raw_fd(&self) -> RawFd {
            self.0
        }
    }
    let watched: Option<Vec<AsyncFd<Pidfd>>> = pidfds
        .iter()
        .map(|fd| {
            // SAFETY: the pidfd is borrowed for this whole function and the
            // stop never closes it here, so it stays valid, open and
            // unchanged for the `AsyncFd`'s life, which ends at the return
            // (tokio deprecated its safe constructors for RUSTSEC-2026-0386).
            unsafe { AsyncFd::register_with_interest(Pidfd(fd.as_raw_fd()), Interest::READABLE) }
                .ok()
        })
        .collect();
    let Some(watched) = watched.filter(|w| !w.is_empty()) else {
        tokio::time::sleep(limit).await;
        return;
    };
    let exited = futures_util::future::select_all(watched.iter().map(|w| Box::pin(w.readable())));
    let _ = tokio::time::timeout(limit, exited).await;
}

/// A call a `/stop` ended (W1) says who stopped it, in its result's `meta`
/// (`stopped_by`), which `tool.ended` carries: every surface then shows it as
/// a stop the operator asked for, `⏹️ stopped by …`, never as a failure, and
/// apart from a cancel's `not run` (theseus-4uw). A call a cancel or a stop
/// ended also says how it is known to have stopped (`verified`, M4 18a):
/// Discord's line adds "(verified)" or "(not verified: …)". Only a call that
/// did not finish: one that finished before the stop reached it keeps its
/// result.
pub(crate) fn stopped_meta(meta: &mut Value, status: ResultStatus, a: &Action) {
    let by = a.stopped_by().filter(|_| status == ResultStatus::Cancelled);
    let verified = words(a).filter(|_| a.state == ActionState::Cancelled);
    if by.is_none() && verified.is_none() {
        return;
    }
    if !meta.is_object() {
        *meta = json!({});
    }
    if let Some(by) = by {
        meta["stopped_by"] = json!(by);
    }
    if let Some(w) = verified {
        meta["verified"] = json!(w);
    }
}

/// How long a turn whose async call a cancel aborted waits for that cancel
/// to settle it: the stop looks at the task every few milliseconds.
const SETTLE_WAIT: Duration = Duration::from_secs(3);

/// The action of a call whose task a cancel aborted, once the cancel has
/// settled it (18a); `None` if it did not within `SETTLE_WAIT`, and the turn
/// settles it itself.
pub(crate) async fn after_abort(kernel: &Kernel, correlation_id: &str) -> Option<Action> {
    let t0 = Instant::now();
    loop {
        match kernel.action(correlation_id) {
            Ok(Some(a)) if a.state.is_settled() => {
                return (a.state == ActionState::Cancelled).then_some(a);
            }
            Ok(Some(_)) if t0.elapsed() < SETTLE_WAIT => {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            _ => return None,
        }
    }
}

/// An aborted call's result, from its settled action: cancelled, with who
/// stopped it and how it is known.
pub(crate) fn aborted_result(a: &Action) -> (ResultStatus, String, Value) {
    let text = format!(
        "[{}; {}]",
        a.resolution.as_deref().unwrap_or("cancelled"),
        words(a).unwrap_or_else(|| "its task was aborted".into())
    );
    let mut meta = Value::Null;
    stopped_meta(&mut meta, ResultStatus::Cancelled, a);
    (ResultStatus::Cancelled, text, meta)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A job's cancel is counted by its level (theseus-7ydh): a verdict by its
    /// cgroup is an L0 job's, stopped by the cgroup a delegated daemon gives
    /// it (theseus-a5nv), as one by its tree or its group is; one by its pid
    /// namespace is an L1 job's. Verified or not, the level is the same.
    #[test]
    fn a_cgroup_verdict_counts_as_l0_and_a_pid_namespace_one_as_l1() {
        let verified = |by| job_backend(&Verdict::verified_as(by, Some(1)));
        let uncertain = |by| job_backend(&Verdict::uncertain(by, "1 process outlived the kill"));
        assert_eq!(verified(VerifiedBy::Cgroup), "l0");
        assert_eq!(uncertain(VerifiedBy::Cgroup), "l0");
        assert_eq!(verified(VerifiedBy::Pidns), "l1");
        assert_eq!(uncertain(VerifiedBy::Pidns), "l1");
        assert_eq!(verified(VerifiedBy::Tree), "l0");
        assert_eq!(verified(VerifiedBy::Group), "l0");
        assert_eq!(uncertain(VerifiedBy::None), "job");
    }
}

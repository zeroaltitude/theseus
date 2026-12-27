//! What the harness loop drives: the heartbeat (drain the spool, reconcile),
//! continuation turns, and the cancel control path.

use std::sync::Arc;
use std::time::Instant;

use anyhow::Result;

use super::Core;
use crate::bus::EventSink;
use crate::fact;
use crate::session::SessionRecord;
use crate::turn::TurnRequest;
use theseus_kernel::job::WrapperEvidence;
use theseus_kernel::Execution;

impl Core {
    /// Heartbeat: drain the spool, reconcile against the wrapper evidence.
    /// Called by the harness loop on its timer and when a wrapper pokes the
    /// notify socket.
    #[expect(clippy::cognitive_complexity, reason = "shape budget: split it")]
    pub fn heartbeat(&self, why: &str) {
        let t0 = Instant::now();
        let drained = self.drain_spool();
        let ev = WrapperEvidence {
            spool: self.spool.clone(),
        };
        // A hand is its own reconciler's, which asks AWS first (step 40).
        let ev = crate::aws::hands::overdue::Evidence(&ev);
        match self.kernel.reconcile(&ev) {
            Ok(rep) => {
                let changed = !rep.woke_due.is_empty()
                    || !rep.settled_from_evidence.is_empty()
                    || !rep.marked_unknown.is_empty()
                    || !rep.resolved_unknown.is_empty()
                    || drained > 0;
                if changed {
                    tracing::info!(
                        why,
                        drained,
                        woke_due = rep.woke_due.len(),
                        settled_from_evidence = rep.settled_from_evidence.len(),
                        marked_unknown = rep.marked_unknown.len(),
                        resolved_unknown = rep.resolved_unknown.len(),
                        open_actions = rep.open_actions,
                        open_executions = rep.open_executions,
                        us = t0.elapsed().as_micros() as u64,
                        "heartbeat"
                    );
                    let (due, evidence, unknown) = (
                        rep.woke_due.len() as u64,
                        rep.settled_from_evidence.len() as u64,
                        rep.marked_unknown.len() as u64,
                    );
                    if due + evidence + unknown > 0 {
                        self.rec(None).record(&fact::driver::HeartbeatActed {
                            why,
                            due,
                            evidence,
                            unknown,
                        });
                        // A job the reconciler settled: its turn, if one
                        // waits, looks again (7.1).
                        self.tools.job_waits.wake_all();
                    }
                    self.admission.notify_waiters();
                } else {
                    tracing::debug!(
                        why,
                        open_actions = rep.open_actions,
                        open_executions = rep.open_executions,
                        us = t0.elapsed().as_micros() as u64,
                        "heartbeat: nothing to do"
                    );
                }
            }
            Err(e) => tracing::warn!(error = %e, "reconcile failed"),
        }
        // A card whose question closed without an event that said so (its
        // execution ended, say) gets its settle (theseus-q4v).
        match self.outbox.reconcile_cards() {
            Ok(0) => {}
            Ok(n) => tracing::info!(why, settles = n, "heartbeat: cards whose question closed"),
            Err(e) => tracing::warn!(error = %format!("{e:#}"), "reconciling cards failed"),
        }
        // Free space that crossed a line is said once (theseus-f337): on the
        // timer's beat alone, not a wrapper's notice, which come in bursts.
        if why == "timer" {
            self.watch_disk();
        }
    }

    /// The provider calls an earlier process left in flight can never
    /// answer: unknown at the driver's first tick after serving, as due wakes
    /// wait for it (DD8; theseus-m9iy), so their sessions need not wait out
    /// their deadline. Startup noted them and wrote nothing.
    pub fn mark_earlier_calls(&self) {
        match self.kernel.mark_earlier_calls_unknown() {
            Ok(marked) if !marked.is_empty() => {
                tracing::info!(calls = ?marked, "an earlier process's in-process calls are unknown");
                self.admission.notify_waiters();
            }
            Ok(_) => {}
            Err(e) => tracing::warn!(error = %format!("{e:#}"), "an earlier process's calls"),
        }
    }

    /// The narrative's line for a job's completion that came from the spool:
    /// its action is read only when the narrative is on.
    fn narrate_spooled(&self, c: &theseus_kernel::Completion) {
        let Ok(Some(a)) = self.kernel.action(&c.correlation_id) else {
            return;
        };
        self.session_rec(&a.session_id)
            .record(&fact::driver::SpooledCompletion {
                completion: c,
                action: &a,
            });
    }

    /// Accept every spooled completion, removing each file after its frame.
    /// A job a turn waits on is that turn's: woken, it takes the completion
    /// with its result's node in one frame (7.1). Each other is taken here,
    /// so one a turn took first writes nothing.
    #[expect(clippy::cognitive_complexity, reason = "shape budget: split it")]
    pub fn drain_spool(&self) -> u32 {
        let mut n = 0;
        match self.spool.drain() {
            Ok(d) => {
                if d.malformed > 0 {
                    tracing::warn!(
                        malformed = d.malformed,
                        "spool: unparseable completions moved to malformed/"
                    );
                }
                for (path, c) in d.completions {
                    if self.tools.job_waits.wake(&c.correlation_id) {
                        continue;
                    }
                    match self.kernel.take_completion_with(&c, vec![]) {
                        Ok(theseus_kernel::Accepted::Taken { .. }) => {
                            if let Err(e) = self.spool.remove(&path) {
                                tracing::warn!(error = %e, "spool remove failed");
                            }
                        }
                        Ok(acc) => {
                            tracing::info!(correlation_id = %c.correlation_id, producer = %c.producer, result = ?acc, "completion accepted from spool");
                            if self.narrator.on() {
                                self.narrate_spooled(&c);
                            }
                            if let Err(e) = self.spool.remove(&path) {
                                tracing::warn!(error = %e, "spool remove failed");
                            }
                            // A `job.wait` on it hears (theseus-n8gk).
                            self.tools.job_waits.settled();
                            n += 1;
                        }
                        Err(e) => {
                            tracing::warn!(error = %e, correlation_id = %c.correlation_id, "completion refused")
                        }
                    }
                }
            }
            Err(e) => tracing::warn!(error = %e, "spool drain failed"),
        }
        n
    }

    /// `/cancel <execution>`: deterministic control path. Terminates wrapper
    /// processes the spool knows about and walks each action's cancel lifecycle.
    /// A task says it was cancelled where it reports, once, in the cancel's
    /// frame (DD7).
    ///
    /// What the execution planned and never sent is cancelled in that frame
    /// too (theseus-w98): each tool call gets its result there, "Not run: the
    /// execution was cancelled by …", as the session's next turn would have
    /// written it, unless a turn holds the execution, whose transcript is its
    /// own. Then each question's card settles where it was posted, and the
    /// session's watchers hear that it closed.
    pub async fn cancel_execution(&self, id: &str, by: &str) -> Result<(Execution, Vec<String>)> {
        self.cancel_execution_judged(id, by)
            .await
            .map(|(e, to_kill, _)| (e, to_kill))
    }

    /// The steps of its own that the run `id` has open, held for the frame that ends it (issue 164).
    fn steps_ending(
        &self,
        id: &str,
    ) -> Result<(
        Vec<crate::store::SessionLock<'_>>,
        crate::task_graph::tools::StepsEnd<'_>,
    )> {
        let session = self.kernel.execution(id)?.map(|e| e.session_id);
        let store = &self.store;
        Ok(crate::task_graph::tools::StepsEnd::hold(
            store,
            session.as_deref(),
        ))
    }

    /// `cancel_execution`, with how each call it stopped is known to have
    /// stopped (M4 18a), as `execution.cancel` and `task.cancel` answer.
    pub async fn cancel_execution_judged(
        &self,
        id: &str,
        by: &str,
    ) -> Result<(Execution, Vec<String>, Vec<theseus_protocol::CancelVerdict>)> {
        let cancel = self.cancel_frame(id, by)?;
        self.cancel_backends(id, by, cancel.to_kill).await
    }

    /// `cancel_execution`, of a run that is ended only if it still goes on (a closed task's,
    /// `pursuit::closed_elsewhere`); whether this ended it. The kernel decides under the execution's lock, so a run that
    /// finishes as this comes is left as it finished, with what its terminals and its jobs left running. A person's
    /// cancel ends those of a finished run too.
    pub(crate) async fn cancel_if_open(&self, id: &str, by: &str) -> Result<bool> {
        let cancel = self.cancel_frame(id, by)?;
        if cancel.ended {
            self.cancel_backends(id, by, cancel.to_kill).await?;
        }
        Ok(cancel.ended)
    }

    /// The cancel's own frame, and what follows from it at once: its reports sent, its questions' cards settled.
    fn cancel_frame(&self, id: &str, by: &str) -> Result<theseus_kernel::Cancel> {
        let mut reports = Vec::new();
        let mut stopped_pursuit = None;
        // A pursuit's record closes in the cancel's frame, so its task's lock is taken first, as a turn's end
        // and `task_close` take it: never inside the frame (issue 73, Phase 2).
        let task_lock = self.pursuit_lock(id)?;
        // So are those of the steps a stopped run leaves open, which end with it (issue 164).
        let (step_locks, steps) = self.steps_ending(id)?;
        let cancel = self.kernel.cancel_execution_with(id, by, |end| {
            let (mut records, posts) =
                crate::task::cancelled_reports(&self.outbox, &self.store, end.execution)?;
            reports = posts;
            // A pursuit the owner stopped reads `abandoned`, not `suspended` (issue 73, Phase 2).
            let (ended, p) = crate::pursuit::abandoned(&self.store, end.execution, by)?;
            records.extend(ended);
            stopped_pursuit = p;
            records.extend(steps.records(self.kernel.now_ms())?);
            if !end.turn_running {
                records.extend(crate::toolrun::not_run_results(
                    &self.store,
                    &end.execution.session_id,
                    end.not_run,
                )?);
            }
            Ok(records)
        })?;
        drop((step_locks, task_lock));
        steps.end(self);
        // Marked: the next request on its client's lane may run (theseus-klo2).
        super::ordered::applied();
        // What it had to do is somebody else's now: a task of Theseus's, or one that he gave it.
        self.tools.drive.poke();
        for post in reports {
            self.outbox.posted(&post);
        }
        crate::pursuit_lines::stopped(&self.outbox, &self.store, stopped_pursuit.as_ref());
        for a in &cancel.not_run {
            if let Some(how) = crate::outbox::Closed::of(a) {
                if let Err(e) = self.outbox.closed(&a.correlation_id, how) {
                    tracing::warn!(error = %format!("{e:#}"), "a cancelled question's settle was not written");
                }
            }
            // A question the operator was asked: a tool call waiting for an
            // answer, or the budget question. Each keeps its proposal.
            if a.proposal.is_some() && a.confirm.is_none() {
                self.session_rec(&a.session_id)
                    .record(&fact::driver::QuestionCancelled { question: a, by });
                self.proposal_withdrawn(a);
            }
        }
        Ok(cancel)
    }

    /// The change of a task that the cancelled question `a` asked about waits for nobody now: its proposal goes, in a frame
    /// after the cancel's, whose questions are known only once it is written (`task_graph::tools::withdrawn`).
    fn proposal_withdrawn(&self, a: &theseus_kernel::Action) {
        let rec = self.session_rec(&a.session_id);
        match crate::task_graph::tools::withdrawn(&self.store, &rec, a) {
            Ok(None) => {}
            Ok(Some(c)) => fact::task_graph::announce(&rec, "updated", &c),
            Err(e) => {
                tracing::warn!(error = %format!("{e:#}"), "a cancelled question's proposal was not cleared");
            }
        }
    }

    /// The rest of a cancel, once its frame is written: the backends of `to_kill` stopped, what the session's terminals
    /// and jobs left running ended, and each call left unanswered answered.
    async fn cancel_backends(
        &self,
        id: &str,
        by: &str,
        to_kill: Vec<String>,
    ) -> Result<(Execution, Vec<String>, Vec<theseus_protocol::CancelVerdict>)> {
        let stopped = self
            .tools
            .stop_backends(&self.kernel, &self.store, &to_kill)
            .await;
        let session_id = self
            .kernel
            .execution(id)?
            .ok_or_else(|| anyhow::anyhow!("execution {id} vanished"))?
            .session_id;
        // Its session's terminals end with it (theseus-n88g.4).
        self.tools
            .terms
            .close_session_recorded(
                &session_id,
                crate::term::BY_CANCEL,
                &self.session_rec(&session_id),
            )
            .await;
        self.end_terminals_left(id, crate::term::BY_CANCEL).await;
        // And what its jobs left running (theseus-7kha). A cancel has no
        // `keep_jobs`: it ends the conversation's work outright, so the only
        // leftover it spares is an approved detached task.
        let left_found = self.jobs_left(id);
        self.end_jobs_left(left_found, by).await;
        // The jobs' last steps and their facts' rows, and what the cancel
        // left unanswered in the transcript (theseus-0o8), in one frame
        // (theseus-dwoj): the calls it stopped are answered where they
        // settle. A turn that holds the execution answers its own at its
        // end, and this finds it held.
        let also = stopped.executions(&self.kernel);
        let (nodes, more) = match self.tools.answer_after_cancel_with(
            &self.kernel,
            &self.store,
            &session_id,
            id,
            &also,
            |k| Ok(stopped.write_verdicts(k, true)),
        ) {
            Ok(done) => done,
            Err(err) => {
                tracing::warn!(error = %format!("{err:#}"), execution_id = %id, "a cancelled execution's unanswered calls were not answered");
                let ids: Vec<&str> = also.iter().map(String::as_str).collect();
                let more = self
                    .kernel
                    .frame(&ids, |k| Ok(stopped.write_verdicts(k, true)))
                    .unwrap_or_default();
                (Vec::new(), more)
            }
        };
        let verdicts = self.record_ended(self.tools.stopped(stopped, more));
        self.admission.notify_waiters();
        let e = self
            .kernel
            .execution(id)?
            .ok_or_else(|| anyhow::anyhow!("execution {id} vanished"))?;
        crate::toolrun::announce_cancelled(&self.session_rec(&e.session_id), &e.session_id, &nodes);
        self.session_rec(&e.session_id)
            .record(&fact::driver::ExecutionCancelled {
                execution: &e,
                by,
                stopped: to_kill.len(),
            });
        Ok((e, to_kill, verdicts))
    }

    /// Terminate the backends of actions a cancel or a stop told to stop,
    /// through the one stop (`ToolRuntime::terminate_all`, M4 18a), and
    /// record how each one ended: its fact, in its session. Each verdict, as
    /// the wire carries it.
    async fn terminate_all(&self, to_kill: &[String]) -> Vec<theseus_protocol::CancelVerdict> {
        let ended = self
            .tools
            .terminate_all(&self.kernel, &self.store, to_kill, true)
            .await;
        self.record_ended(ended)
    }

    /// Each call a stop ended, recorded: its fact, in its session (its row
    /// when its step's frame did not carry it). Each verdict, as the wire
    /// carries it.
    fn record_ended(
        &self,
        ended: Vec<crate::cancel::Ended>,
    ) -> Vec<theseus_protocol::CancelVerdict> {
        let written: Vec<_> = ended.iter().filter(|e| e.written).collect();
        for e in &written {
            e.record(&self.session_rec(&e.action.session_id));
        }
        written.iter().map(|e| e.wire()).collect()
    }

    /// Watch the disk's floor while jobs run (theseus-ht82). The floor refuses
    /// the next job, and a job already running can still fill the disk through
    /// files it writes itself (a build's target dir, a log it opens, a
    /// download); on WSL that is the file on C:, which pauses the whole VM
    /// when it fills. So below the floor every running job is stopped, with
    /// its reason: its result reads "stopped by the disk floor (812 MB free,
    /// below the floor of 1,024 MB)", it has a `job.stopped_below_floor` row,
    /// and its execution is woken, so the model reads that and can tell the
    /// operator. The heartbeat's timer calls it. It reads the spool's pid
    /// files first, so with no job running it costs one directory read, and
    /// the disk is looked at only while one is.
    ///
    /// The writer cannot be told from the others: nothing meters a job's own
    /// writes (WSL has no per-process io counters, and no quota or cgroup
    /// holds a job), so all are stopped. Returns how many it stopped.
    pub async fn stop_jobs_below_floor(&self) -> usize {
        let running = self.spool.running();
        if running.is_empty() {
            return 0;
        }
        let Some(refusal) = self.tools.disk.refusal() else {
            return 0;
        };
        let by = format!(
            "the disk floor ({} MB free, below the floor of {} MB)",
            crate::narrative::thousands(refusal.free_mb),
            crate::narrative::thousands(refusal.floor_mb)
        );
        let mut stopped = Vec::new();
        for (id, _) in &running {
            match self.kernel.stop_call(id, &by) {
                Ok(Some(a)) => stopped.push(a),
                Ok(None) => {}
                Err(e) => {
                    tracing::warn!(job = %id, error = %format!("{e:#}"), "a job below the disk floor was not stopped");
                }
            }
        }
        if stopped.is_empty() {
            return 0;
        }
        for a in &stopped {
            self.session_rec(&a.session_id)
                .record(&fact::tool::JobStoppedBelowFloor {
                    correlation_id: &a.correlation_id,
                    tool: &a.tool,
                    free_mb: refusal.free_mb,
                    floor_mb: refusal.floor_mb,
                });
        }
        tracing::warn!(
            jobs = stopped.len(),
            free_mb = refusal.free_mb,
            floor_mb = refusal.floor_mb,
            "the disk is below its floor: the running jobs are stopped"
        );
        let to_kill: Vec<String> = stopped.iter().map(|a| a.correlation_id.clone()).collect();
        self.terminate_all(&to_kill).await;
        // Each job's result reaches its conversation: a turn waiting on it
        // hears so at once, and one that left it running is woken to read it.
        for a in &stopped {
            let _ = self.kernel.wake(&a.execution_id, "disk");
        }
        self.admission.notify_waiters();
        stopped.len()
    }

    /// Watch a self builder's build folder while its commands run
    /// (`rsi::builder_dir`). A command is refused at its start when the folder
    /// has reached its bound, and one already running can still write past it,
    /// so a running command whose folder has reached the bound is stopped, with
    /// its reason: its result reads "stopped by the build folder's limit (...)",
    /// and its execution is woken so the builder reads it and empties the
    /// folder. The heartbeat's timer calls it. It reads the spool's pid files
    /// first, so with no job running it costs one directory read, and only a
    /// self builder's jobs have a folder to measure. Returns how many it stopped.
    pub async fn stop_jobs_over_builder_bound(&self) -> usize {
        let running = self.spool.running();
        if running.is_empty() {
            return 0;
        }
        let over = theseus_store::blocking(|| {
            let mut over = Vec::new();
            let mut seen: Vec<(std::path::PathBuf, Option<crate::rsi::builder_dir::Full>)> =
                Vec::new();
            for (id, _) in &running {
                let Ok(Some(a)) = self.kernel.action(id) else {
                    continue;
                };
                if a.state != theseus_kernel::ActionState::Dispatched {
                    continue;
                }
                let Some(dir) = crate::rsi::own_tree::builder_path(&self.tools, &a.session_id)
                else {
                    continue;
                };
                // One walk for every job of one item.
                let full = match seen.iter().find(|(d, _)| *d == dir) {
                    Some((_, f)) => f.clone(),
                    None => {
                        let f = crate::rsi::builder_dir::Full::of(&dir);
                        seen.push((dir, f.clone()));
                        f
                    }
                };
                if let Some(f) = full {
                    over.push((id.clone(), f));
                }
            }
            over
        });
        let mut stopped = Vec::new();
        for (id, full) in &over {
            match self.kernel.stop_call(id, &full.stopped_by()) {
                Ok(Some(a)) => stopped.push(a),
                Ok(None) => {}
                Err(e) => {
                    tracing::warn!(job = %id, error = %format!("{e:#}"), "a job in a full build folder was not stopped");
                }
            }
        }
        if stopped.is_empty() {
            return 0;
        }
        tracing::warn!(
            jobs = stopped.len(),
            "a self builder's build folder reached its limit: its running commands are stopped"
        );
        let to_kill: Vec<String> = stopped.iter().map(|a| a.correlation_id.clone()).collect();
        self.terminate_all(&to_kill).await;
        for a in &stopped {
            let _ = self.kernel.wake(&a.execution_id, "disk");
        }
        self.admission.notify_waiters();
        stopped.len()
    }

    /// `/stop` (W1, theseus-lji): halt a conversation's work and keep the
    /// conversation. The kernel tells its running jobs and calls to stop and
    /// declines what waits on the operator (`Kernel::stop_execution`); here
    /// each job's backend is terminated, and each declined question's card
    /// settles where it was posted. A running turn stops at its next step,
    /// and so does the turn of an input sent before the stop and admitted
    /// after it (theseus-hmwv), which may have ended on the notice by the time
    /// the kernel's step comes; the answer says a turn was reached either way.
    /// The session's tasks and pending wakes go on.
    pub async fn stop_execution(
        &self,
        id: &str,
        by: &str,
    ) -> Result<theseus_protocol::ExecutionStopResult> {
        self.stop_execution_with(id, by, false).await
    }

    /// What a stop leaves running, read before the kernel's stop: the
    /// dispatched calls to keep, and what the turn's jobs left running.
    ///
    /// With `keep_jobs` it is every job of the session that went on in the
    /// background (the ones with a short id), and the leftovers are not read
    /// at all: Esc keeps them along with the terminals (theseus-wy6v.1).
    /// Otherwise it is the **approved detached tasks** among the leftovers
    /// (theseus-7kha) -- each such job's action is kept with its process, or
    /// the kernel would cancel the action of a job the stop leaves running,
    /// which a background job whose completion the drain has not yet taken
    /// would hit, its action still `Dispatched`.
    fn keep_through_stop(
        &self,
        id: &str,
        keep_jobs: bool,
    ) -> Result<(Vec<String>, Vec<crate::jobs_left::Leftover>)> {
        let mut keep: Vec<String> = match self.kernel.execution(id)?.filter(|_| keep_jobs) {
            Some(e) => self
                .tools
                .jobs
                .handles
                .of_session(&self.store, &e.session_id)
                .into_iter()
                .map(|(_, entry)| entry.corr)
                .collect(),
            None => Vec::new(),
        };
        if keep_jobs {
            return Ok((keep, Vec::new()));
        }
        let left = self.jobs_left(id);
        keep.extend(left.iter().filter(|l| l.kept()).map(|l| l.job.clone()));
        Ok((keep, left))
    }

    /// `stop_execution`, and with `keep_jobs` only the turn and what it waits
    /// on: the jobs that went on in the background (the ones with a short id)
    /// and the session's terminals run on (theseus-wy6v.1).
    pub async fn stop_execution_with(
        &self,
        id: &str,
        by: &str,
        keep_jobs: bool,
    ) -> Result<theseus_protocol::ExecutionStopResult> {
        self.stop_execution_cancelling(id, by, keep_jobs, false)
            .await
    }

    /// [`stop_execution_with`](Self::stop_execution_with), for a stop that goes on to cancel the
    /// session's tasks (`cancelling`, `stop_execution_all`): the session's note then does not say
    /// they go on, or that an agent is still working.
    pub(crate) async fn stop_execution_cancelling(
        &self,
        id: &str,
        by: &str,
        keep_jobs: bool,
        cancelling: bool,
    ) -> Result<theseus_protocol::ExecutionStopResult> {
        let landed = self.runner.stop_landed(id, by);
        self.stop_after_landing(id, by, keep_jobs, landed, cancelling)
            .await
    }

    /// The answer of a stop that found nothing to stop: the execution had ended.
    fn nothing_to_stop(&self, id: &str) -> Result<theseus_protocol::ExecutionStopResult> {
        let e = self
            .kernel
            .execution(id)?
            .ok_or_else(|| anyhow::anyhow!("execution {id} vanished"))?;
        Ok(theseus_protocol::ExecutionStopResult {
            execution: self.execution_info(&e),
            stopped: false,
            stopped_actions: vec![],
            verdicts: vec![],
            declined: vec![],
            turn_running: false,
            tasks_running: 0,
            wakes_pending: 0,
            agents_running: vec![],
            cancelled: vec![],
            left_ended: vec![],
            left_kept: vec![],
        })
    }

    /// The rest of `stop_execution_with`, once its notice has landed (`landed`
    /// is the notice's stamp). A turn admitted between the notice and the
    /// kernel's stop stops itself on the notice and ends first, so the
    /// kernel finds no turn: the answer still says a turn was running, as it
    /// does when the kernel's stop comes first (`stop_taken_by_a_turn`). So
    /// does an input's turn that has not yet taken its hold (waiting for its
    /// secrets, or in `admit()`) and arrived before the notice: it stops itself on the notice when admitted. The kernel is
    /// told of both, so that its row, the answer and the session's note say
    /// the same.
    /// `cancelling` is that the caller cancels the session's tasks next.
    pub(crate) async fn stop_after_landing(
        &self,
        id: &str,
        by: &str,
        keep_jobs: bool,
        landed: std::time::Instant,
        cancelling: bool,
    ) -> Result<theseus_protocol::ExecutionStopResult> {
        let (keep, left_found) = self.keep_through_stop(id, keep_jobs)?;
        // Asked before the kernel's step, so that its row says what the
        // answer does: a turn that took this stop's notice and ended, or an
        // input's turn still waiting for admission (it stops on the notice).
        let session = self.kernel.execution(id)?.map(|e| e.session_id);
        let reached = self.runner.stop_taken_by_a_turn(id, landed)
            || session
                .as_deref()
                .is_some_and(|s| self.runner.admit_waiting.reaches(s, landed));
        let stop = self
            .kernel
            .stop_execution_reaching(id, by, &keep, reached)?;
        super::ordered::applied();
        let Some(stop) = stop else {
            return self.nothing_to_stop(id);
        };
        // The model call the running turn waits on is cut now, and not left to
        // finish (theseus-yey): the kernel's record of the stop is written, so
        // the turn finds it when this wakes it.
        if stop.turn_running {
            self.runner.stops.signal(id);
        }
        for a in &stop.declined {
            if let Err(e) = self.outbox.closed(
                &a.correlation_id,
                crate::outbox::Closed::new("stopped", Some(by)),
            ) {
                tracing::warn!(error = %format!("{e:#}"), "a stopped question's settle was not written");
            }
            self.session_rec(&stop.execution.session_id)
                .record(&fact::driver::QuestionStopped { question: a, by });
        }
        let verdicts = self.terminate_all(&stop.to_kill).await;
        self.admission.notify_waiters();
        let e = self
            .kernel
            .execution(id)?
            .ok_or_else(|| anyhow::anyhow!("execution {id} vanished"))?;
        // A stop halts its terminals' programs too (theseus-n88g.4), and
        // ends what its jobs left running (theseus-7kha), which `keep_jobs`
        // spares along with the terminals: Esc stops the turn, not the jobs.
        let mut left = crate::jobs_left::JobsLeft::default();
        if !keep_jobs {
            self.tools
                .terms
                .close_session_recorded(
                    &e.session_id,
                    crate::term::BY_STOP,
                    &self.session_rec(&e.session_id),
                )
                .await;
            self.end_terminals_left(id, crate::term::BY_STOP).await;
            left = self.end_jobs_left(left_found, by).await;
        }
        let tasks_running = self
            .kernel
            .tasks(Some(id))?
            .iter()
            .filter(|t| !t.state.is_terminal())
            .count() as u32;
        let turn_running = stop.turn_running || self.runner.stop_taken_by_a_turn(id, landed);
        // An agent the turn handed work to goes on as any task does: the stop says so, and how to stop it.
        let agents = match cancelling {
            true => vec![],
            false => crate::profile_tool::run::agents_working(&self.kernel, &self.store, id),
        };
        self.session_rec(&e.session_id)
            .record(&fact::driver::ExecutionStopped {
                execution: &e,
                by,
                to_kill: stop.to_kill.len(),
                declined: stop.declined.len(),
                turn_running,
                tasks_running,
                agents: &agents,
                cancelling,
            });
        Ok(theseus_protocol::ExecutionStopResult {
            execution: self.execution_info(&e),
            stopped: true,
            stopped_actions: stop.to_kill,
            declined: stop
                .declined
                .iter()
                .map(|a| a.correlation_id.clone())
                .collect(),
            turn_running,
            tasks_running,
            wakes_pending: e.wakes.len() as u32,
            agents_running: agents,
            verdicts,
            cancelled: vec![],
            left_ended: left.ended,
            left_kept: left.kept,
        })
    }

    /// A job wrapper the reaper took, which a signal ended (theseus-6uo). One
    /// that had not reported, and that no cancel stopped, was killed by its
    /// own job or by something beside it, which is a security event. Its
    /// action is marked unknown at once, instead of at its deadline, and the
    /// ledger (`job.wrapper_lost`) and the narrative say so. Returns whether
    /// it was lost.
    pub fn wrapper_signalled(&self, pid: u32, job: &str, signal: i32) -> bool {
        let Ok(Some(a)) = self.kernel.action(job) else {
            return false;
        };
        let reported = matches!(self.spool.read_completion(job), Ok(Some(_)));
        if a.state != theseus_kernel::ActionState::Dispatched || a.cancel.is_some() || reported {
            return false;
        }
        // It rechecks under the execution's lock: a completion that landed
        // meanwhile wins, and this was no loss.
        if self
            .kernel
            .mark_unknown(job, &crate::wrapper_lost::reason(signal))
            .is_err()
        {
            return false;
        }
        // A turn waiting on the job hears at once (7.1).
        self.tools.job_waits.wake(job);
        tracing::warn!(pid, job, signal, tool = %a.tool, "a job's wrapper was killed before it reported; its outcome is unknown");
        self.session_rec(&a.session_id)
            .record(&fact::driver::WrapperLost {
                action: &a,
                pid,
                signal,
            });
        self.admission.notify_waiters();
        true
    }

    /// The jobs an earlier process left dispatched, each wrapper probed once
    /// after serving (theseus-vej5): a job whose wrapper went while no daemon
    /// ran is unknown now, instead of at its deadline, and one that reported
    /// first is settled from its completion. A live wrapper is left as it is.
    /// The harness's first beat runs it, after its drain; the probe's cost is
    /// a startup phase of its own (`jobs_at_start`), which health shows.
    pub fn settle_gone_jobs(&self) {
        let t0 = Instant::now();
        // Each gone job's row rides in the probe's one frame, and its
        // other channels follow once that frame is written.
        let row = |a: &theseus_kernel::Action, pid: u32| {
            self.session_rec(&a.session_id)
                .row(&fact::driver::WrapperGone { action: a, pid })
                .map(|r| vec![r])
        };
        let out = match self.kernel.settle_gone_jobs_with(&self.spool, row) {
            Ok(out) => out,
            Err(e) => {
                tracing::warn!(error = %format!("{e:#}"), "probing the jobs an earlier process left");
                return;
            }
        };
        for (a, pid) in &out.gone {
            tracing::warn!(pid, job = %a.correlation_id, tool = %a.tool, "a job's wrapper went while no daemon ran; its outcome is unknown");
            self.session_rec(&a.session_id)
                .announce(&fact::driver::WrapperGone {
                    action: a,
                    pid: *pid,
                });
        }
        if !(out.gone.is_empty() && out.finished.is_empty()) {
            // A turn waiting on one hears at once (7.1).
            self.tools.job_waits.wake_all();
            self.admission.notify_waiters();
        }
        self.said_jobs_at_start(&out, t0);
    }

    /// What a cancel left when the daemon died during it (theseus-fvxh, theseus-1og8), once serving:
    /// the transcripts of the executions it had told calls to stop, answered as the cancel's own
    /// sweep would have, and the verdicts nothing will read now, removed. A cancel that finished
    /// leaves nothing here.
    pub fn answer_earlier_cancels(&self) {
        for id in self.kernel.take_cancelled_earlier() {
            let Ok(Some(e)) = self.kernel.execution(&id) else {
                continue;
            };
            if e.state != theseus_kernel::ExecState::Cancelled {
                continue;
            }
            match self
                .tools
                .answer_after_cancel(&self.kernel, &self.store, &e.session_id, &id)
            {
                Ok(nodes) => crate::toolrun::announce_cancelled(
                    &self.session_rec(&e.session_id),
                    &e.session_id,
                    &nodes,
                ),
                Err(err) => {
                    tracing::warn!(error = %format!("{err:#}"), execution_id = %id, "a cancel an earlier process left was not answered")
                }
            }
        }
        if let Err(err) = self.kernel.sweep_old_stops(&self.spool) {
            tracing::warn!(error = %format!("{err:#}"), "the verdicts an earlier process left were not swept");
        }
    }

    /// What the start's probe found, in the log and as its startup phase:
    /// last, so health shows the phase once its facts are recorded.
    fn said_jobs_at_start(&self, out: &theseus_kernel::gone::GoneJobs, t0: Instant) {
        if out.probed > 0 {
            tracing::info!(
                probed = out.probed,
                finished = out.finished.len(),
                alive = out.alive.len(),
                gone = out.gone.len(),
                unwitnessed = out.unwitnessed,
                us = out.elapsed_us,
                "the jobs an earlier process left"
            );
        }
        self.startup_log.record(
            "jobs_at_start",
            true,
            t0,
            serde_json::json!({"probed": out.probed, "finished": out.finished.len(),
                "alive": out.alive.len(), "gone": out.gone.len(),
                "unwitnessed": out.unwitnessed, "us": out.elapsed_us}),
        );
    }

    /// The harness driver: take a continuation turn for an execution that is
    /// runnable without human input. Returns quickly if it is not ready.
    pub async fn continue_execution(
        self: &Arc<Self>,
        execution_id: &str,
    ) -> Result<Option<theseus_protocol::TurnSubmitResult>> {
        // A stopping daemon begins none (theseus-jtrc): the execution stays
        // queued, and the next start's driver takes it.
        if self.outbox.stopping() {
            return Ok(None);
        }
        let Some(e) = self.kernel.execution(execution_id)? else {
            return Ok(None);
        };
        let Some(session) = self.store.get_session::<SessionRecord>(&e.session_id)? else {
            return Ok(None);
        };
        self.session_rec(&session.session_id)
            .record(&fact::driver::DriverResumes { execution: &e });
        let (live, live_from) = self.live_profile();
        let mut target = self.runner.target_for_session(&session, &live)?;
        // A wake's turn is routed as a message is (issue 79, `turn/wake_step.rs`), so the owner's `profile use`
        // pins it as it pins his message (`turn_submit`) when nothing holds or names its model, its place has no
        // profile of its own, it is no task's, and what is due is the conversation's own wake (a promise wake,
        // issue 73's, goes back to its work on the model that was doing it). It runs on the live profile, as his
        // next message would, whatever profile the conversation last ran on: a `profile use` taken after the wake
        // was set holds for it too (review r1 of line 3).
        let now = self.kernel.now_ms();
        let due: Vec<_> = e.wakes.iter().filter(|w| w.turn_due(now)).collect();
        let own_wake = !due.is_empty()
            && due
                .iter()
                .all(|w| crate::wake::promise_run(&w.by).is_none());
        if target.chosen.is_none()
            && live_from == "runtime"
            && own_wake
            && session.task.is_none()
            && self.place_own_profile(&session.session_id).is_none()
        {
            // The live profile's own provider and model, never a name it shares with a target that kept
            // another's: a retired profile's fallback is the live name with its old model (review r2 of line 3).
            target = self.runner.resolve_target(&live, None, None, None)?;
            target.chosen = self.live_pin(true);
        }
        let ran_on = (
            target.profile.clone(),
            target.provider.clone(),
            target.model.clone(),
        );
        let sink = EventSink::new(self.bus.clone(), &session.session_id, None);
        let res = self
            .runner
            .run(TurnRequest {
                prompt: None,
                surface: None,
                session,
                input: None,
                target,
                sink,
                author: "harness".into(),
                attachments: vec![],
                arrived: None,
                reply_to: None,
                answer_at: None,
            })
            .await
            .inspect_err(|e| {
                if let Some(te) = e.downcast_ref::<crate::turn::TurnError>() {
                    self.count_failed_turn(&ran_on.0, &ran_on.1, &ran_on.2, te);
                }
            })?;
        self.telemetry().record_turn(&res);
        self.telemetry()
            .record_node_cache(&self.store.node_cache().health());
        Ok(Some(res))
    }
}

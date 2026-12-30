//! The continuation (`ToolRuntime::resume`): every `tool_use` of the
//! last assistant message that has no result yet is placed
//! (`Pending`), then answered: run once confirmed, declined, superseded,
//! or reported unknown after a restart. Split from `toolrun.rs`
//! (theseus-5gw9).

use std::collections::HashMap;
use std::time::Instant;

use anyhow::{anyhow, Result};
use serde_json::Value;
use theseus_kernel::{Action, ActionState};
use theseus_tools::Backend;

use super::{
    confirm_proposal, not_run_answer, unanswered, Call, CallOutcome, ResultNode, ResumeOutcome,
    ToolRuntime, TurnCtx,
};
use crate::fact;
use crate::node::{Body, Node, ResultStatus};
use crate::policy::Posture;
use crate::provider::ToolUse;
use crate::sandbox;

impl ToolRuntime {
    /// Continuation: answer every `tool_use` of the last assistant message that
    /// has no result yet — run what was confirmed, close what was declined or
    /// superseded by new input, report what the restart left unknown, and wait
    /// on what is still pending. Each call is first placed (`Pending`), then
    /// acted on.
    pub async fn resume(&self, tc: &TurnCtx<'_>, has_input: bool) -> Result<ResumeOutcome> {
        let mut out = ResumeOutcome::default();
        let nodes = tc.store.transcript(tc.session_id)?;
        let Some((assistant, pending)) = unanswered(&nodes) else {
            return Ok(out);
        };
        // The calls as the model meant them (theseus-9dt2), as a turn ran them.
        let pending = self.fit_uses(&pending, &Default::default()).0;
        let pending = self.refuse_repeated_pending(tc, &nodes, assistant, pending, &mut out)?;
        let calls = calls_of(&nodes, &assistant.id);
        // Calls no turn has gated run as a response's calls do (theseus-a60),
        // but once one of the batch is declined, none of them asks
        // (theseus-6i0): the model hears the decline before the next card.
        let (mut fresh, mut declined) = (Vec::new(), false);
        // An approved call its turn let go of: what was to start after it does not (build 314).
        let mut behind = false;
        for mut u in pending {
            let node = calls.get(u.id.as_str()).copied();
            // A gated call goes on as it was gated and shown to him: the harness may have written its text (issue 176).
            if let Some(Body::ToolCall { input, .. }) = node.map(|n| &n.body) {
                u.input = input.clone();
            }
            let place = Self::where_is(tc, node)?;
            // A call no turn gated, to a tool outside the kept narrowed set (issue 132): answered, not run.
            if matches!(place, Pending::NeverPlanned) {
                if let Some(why) = self.outside_kept_set(tc, &u) {
                    let started = Instant::now();
                    self.not_run(tc, &u, &why)?;
                    out.answered(&u, done(ResultStatus::Cancelled), started);
                    out.wrote += 1;
                    continue;
                }
            }
            if matches!(place, Pending::NeverPlanned) && behind && !has_input {
                let started = Instant::now();
                self.not_run(tc, &u, super::behind::AFTER_ONE_BEHIND)?;
                out.answered(&u, done(ResultStatus::Cancelled), started);
                out.wrote += 1;
                continue;
            }
            if matches!(place, Pending::NeverPlanned) && !has_input {
                fresh.push(u);
                continue;
            }
            if self
                .run_fresh(tc, &assistant.id, &mut fresh, declined, &mut out)
                .await?
            {
                return Ok(out);
            }
            let started = Instant::now();
            let cancelled = done(ResultStatus::Cancelled);
            let outcome = match place {
                Pending::NeverPlanned => {
                    self.not_run(tc, &u, "the operator sent a new message before this ran")?;
                    cancelled
                }
                Pending::StoppedAtGate => {
                    // Stopped at the gate (invalid input), but the result write was lost: answer again.
                    self.not_run(
                        tc,
                        &u,
                        "the harness restarted before its result was recorded",
                    )?;
                    cancelled
                }
                Pending::NeverAsked(a) => {
                    self.answer_never_asked(tc, &u, &a)?;
                    cancelled
                }
                Pending::Waiting(corr) if has_input => {
                    self.supersede(tc, &u, &corr)?;
                    done(ResultStatus::Declined)
                }
                Pending::Waiting(corr) => {
                    out.awaiting = Some(corr);
                    return Ok(out);
                }
                Pending::Confirmed(a) => {
                    self.run_confirmed(tc, &u, &a, node, &assistant.id).await?
                }
                Pending::Authorized(a) => self.run_authorized(tc, &u, &a, &assistant.id).await?,
                Pending::Dispatched(a) => self.check_dispatched(tc, &u, &a)?,
                Pending::Settled(a) => self.answer_settled(tc, &u, &a)?,
                Pending::Cancelled(a) => done(self.answer_cancelled(tc, &u, &a)?),
            };
            behind |= self.went_behind(&u, &outcome);
            if let CallOutcome::Background { correlation_id } = &outcome {
                out.background.push(correlation_id.clone());
            }
            declined |= outcome
                == CallOutcome::Done {
                    status: ResultStatus::Declined,
                };
            // Its span is the turn's, under the continuation's (theseus-8pei).
            out.answered(&u, outcome, started);
            out.wrote += 1;
        }
        self.run_fresh(tc, &assistant.id, &mut fresh, declined, &mut out)
            .await?;
        Ok(out)
    }

    /// The refusal for `u` where the session's kept narrowed set (issue 132, `tool_allow::persisted`: the profile's
    /// `tools` and a task's own list) leaves its tool out; None where it is in the set, there is no set, or the name
    /// is no tool (the gate answers that).
    fn outside_kept_set(&self, tc: &TurnCtx<'_>, u: &ToolUse) -> Option<String> {
        let name = self.tool_by_wire(&u.name)?.name().to_string();
        let core = self.jobs.core()?;
        let profile = tc.target.map(|t| t.profile.as_str());
        let a = crate::tool_allow::persisted(
            &core.cfg,
            tc.store,
            tc.session_id,
            profile,
            tc.task.is_some(),
        )?;
        (!a.has(&name)).then(|| a.refusal(&name))
    }

    /// `pending`, less each use of an id its response (`assistant`) gives to more than one call: a stored
    /// response from before such a response was refused at once (issue 44). No such use goes back through
    /// dispatch. Its own actions (its records', [`Self::actions_of`]) that were never dispatched are declined
    /// and their cards closed; then a use any of whose actions was ever dispatched (`dispatched_at_ms`, kept
    /// whatever became of it after: a cancel that settled it after its dispatch included) reads that the
    /// restart left its outcome unknown ([`INTERRUPTED`]), never "Not run"; any other reads the refusal
    /// ([`Self::repeated_id`]).
    fn refuse_repeated_pending(
        &self,
        tc: &TurnCtx<'_>,
        nodes: &[(u64, crate::stub::Stub)],
        assistant: &Node,
        pending: Vec<ToolUse>,
        out: &mut ResumeOutcome,
    ) -> Result<Vec<ToolUse>> {
        let Body::AssistantMessage { blocks, .. } = &assistant.body else {
            return Ok(pending);
        };
        let uses = crate::provider::tool_uses_in(blocks);
        let repeated = super::calls::repeated_ids(uses.iter().map(|u| u.id.as_str()));
        let mut rest = Vec::with_capacity(pending.len());
        for u in pending {
            if !repeated.contains(u.id.as_str()) {
                rest.push(u);
                continue;
            }
            let started = Instant::now();
            let actions = Self::actions_of(tc, nodes, &assistant.id, &u)?;
            for a in actions.iter().filter(|a| !dispatched(a)) {
                Self::decline_repeated(tc, a)?;
            }
            let outcome = if actions.iter().any(dispatched) {
                self.interrupted(tc, &u)?
            } else {
                self.repeated_id(tc, &assistant.id, &u)?
            };
            out.answered(&u, outcome, started);
            out.wrote += 1;
        }
        Ok(rest)
    }

    /// A use of a repeated id one of whose actions was dispatched: settled without dispatching anything, in
    /// the words the resume has for a call a restart interrupted. No correlation: which of the id's uses ran
    /// cannot be told from the records.
    fn interrupted(&self, tc: &TurnCtx<'_>, u: &ToolUse) -> Result<CallOutcome> {
        let (_, name) = self.tool_of(u);
        let r = ResultNode::new(&u.id, &name, ResultStatus::Unknown, INTERRUPTED);
        Ok(done(self.answer(tc, r)?))
    }

    /// The actions of `u`'s gate records in `assistant`'s response: the records of its id whose input is its
    /// input; when none is (or its uses share their input), every record of its id, so that no action that
    /// could be its own is missed.
    fn actions_of(
        tc: &TurnCtx<'_>,
        nodes: &[(u64, crate::stub::Stub)],
        assistant: &str,
        u: &ToolUse,
    ) -> Result<Vec<Action>> {
        let records: Vec<(&Value, &str)> = (nodes.iter())
            .filter(|(_, n)| n.kind == crate::stub::Kind::ToolCall)
            .filter_map(|(_, n)| match &n.body {
                Body::ToolCall {
                    tool_use_id,
                    assistant_node,
                    input,
                    correlation_id: Some(corr),
                    ..
                } if assistant_node == assistant && *tool_use_id == u.id => {
                    Some((input, corr.as_str()))
                }
                _ => None,
            })
            .collect();
        let own: Vec<&str> = (records.iter())
            .filter(|(input, _)| **input == u.input)
            .map(|(_, corr)| *corr)
            .collect();
        let corrs = if own.is_empty() {
            records.iter().map(|(_, corr)| *corr).collect()
        } else {
            own
        };
        let mut out = Vec::new();
        for corr in corrs {
            out.extend(tc.kernel.action(corr)?);
        }
        Ok(out)
    }

    /// A repeated id's action that has not run (planned, asked, or authorized): declined by the harness, and its
    /// card, if one was posted, closed.
    fn decline_repeated(tc: &TurnCtx<'_>, a: &Action) -> Result<()> {
        if !matches!(a.state, ActionState::Planned | ActionState::Authorized) {
            return Ok(());
        }
        let corr = &a.correlation_id;
        tc.kernel.decline_action(
            corr,
            "harness",
            "the response gave one call id to more than one call",
        )?;
        if let Err(e) = tc
            .outbox
            .closed(corr, crate::outbox::Closed::new("declined", None))
        {
            tracing::warn!(error = %format!("{e:#}"), "the card's settle was not written");
        }
        Ok(())
    }

    /// Calls no turn has gated, through `run_calls`: after a `declined` one,
    /// none of them asks (`run_batch`). True when one of them now waits for
    /// the operator, where the continuation stops.
    async fn run_fresh(
        &self,
        tc: &TurnCtx<'_>,
        assistant_node: &str,
        fresh: &mut Vec<ToolUse>,
        declined: bool,
        out: &mut ResumeOutcome,
    ) -> Result<bool> {
        if fresh.is_empty() {
            return Ok(false);
        }
        let calls: Vec<Call<'_>> = fresh
            .iter()
            .map(|call| Call {
                call,
                invalid: None,
            })
            .collect();
        let batch = self.run_batch(tc, assistant_node, &calls, declined).await?;
        drop(calls);
        for r in &batch.ran {
            match &r.outcome {
                CallOutcome::AwaitingConfirm { .. } => continue,
                CallOutcome::Background { correlation_id } => {
                    out.background.push(correlation_id.clone());
                }
                CallOutcome::Done { .. } => {}
            }
            out.wrote += 1;
        }
        // Never gated in their turn, so their spans are the continuation's.
        out.ran_batch(fresh, batch.ran);
        fresh.clear();
        out.awaiting = batch.awaiting;
        Ok(out.awaiting.is_some())
    }

    /// Where a call stands, from its tool-call node and its action.
    fn where_is(tc: &TurnCtx<'_>, node: Option<&Node>) -> Result<Pending> {
        let Some(node) = node else {
            return Ok(Pending::NeverPlanned);
        };
        let Body::ToolCall {
            correlation_id: Some(corr),
            ..
        } = &node.body
        else {
            return Ok(Pending::StoppedAtGate);
        };
        let a = tc
            .kernel
            .action(corr)?
            .ok_or_else(|| anyhow!("action {corr} vanished"))?;
        Ok(match a.state {
            _ if a.awaits_confirm() && Self::never_asked(&a, node) => Pending::NeverAsked(a),
            _ if a.awaits_confirm() => Pending::Waiting(a.correlation_id),
            ActionState::Planned => Pending::Confirmed(a),
            ActionState::Authorized => Pending::Authorized(a),
            ActionState::Dispatched => Pending::Dispatched(a),
            ActionState::Succeeded | ActionState::Failed | ActionState::OutcomeUnknown => {
                Pending::Settled(a)
            }
            ActionState::Cancelled => Pending::Cancelled(a),
        })
    }

    /// Whether a planned call that `awaits_confirm` was never asked
    /// (theseus-ni5). `awaits_confirm` reads "planned, no confirm bound" as a
    /// question, which is also what a call looks like when a restart came
    /// between its plan and its authorization, in a build that wrote the two
    /// in separate frames. The kernel cannot tell the two apart; the call's
    /// node can: a question asked since theseus-0g4 keeps its proposal on
    /// the action, and one from before it kept it on the node, whose gate
    /// said `needs_confirm`. A call with no proposal whose gate said `allow`
    /// was never asked.
    fn never_asked(a: &Action, node: &Node) -> bool {
        a.proposal.is_none()
            && matches!(&node.body, Body::ToolCall { gate: Some(g), .. } if g.result.gate == "allow")
    }

    /// A call planned and never asked, found by a continuation: nothing asked
    /// the operator and nothing ran it, so it is declined by the harness and
    /// answered not run, and the model may ask again (theseus-ni5). Before,
    /// the turn parked on a question no card ever posted.
    fn answer_never_asked(&self, tc: &TurnCtx<'_>, u: &ToolUse, a: &Action) -> Result<()> {
        let (_, name) = self.tool_of(u);
        let corr = &a.correlation_id;
        tc.kernel
            .decline_action(corr, "harness", "planned before a restart and never asked")?;
        tc.record(&fact::tool::CallNeverAsked { tool: &name });
        self.answer(
            tc,
            ResultNode {
                correlation_id: Some(corr),
                ..ResultNode::new(
                    &u.id,
                    &name,
                    ResultStatus::Cancelled,
                    "Not run: this call was planned before a restart and the operator was never \
                     asked about it. Ask again if it is still wanted.",
                )
            },
        )?;
        Ok(())
    }

    /// New input came instead of an answer: the waiting call is declined.
    fn supersede(&self, tc: &TurnCtx<'_>, u: &ToolUse, corr: &str) -> Result<()> {
        let (_, name) = self.tool_of(u);
        tc.kernel.decline_action(
            corr,
            &self.policy.confirmer,
            "superseded: the operator sent a new message instead of confirming",
        )?;
        tc.record(&fact::tool::CallSuperseded {
            session_id: tc.session_id,
            correlation_id: corr,
            tool: &name,
        });
        if let Err(e) = tc
            .outbox
            .closed(corr, crate::outbox::Closed::new("superseded", None))
        {
            tracing::warn!(error = %format!("{e:#}"), "the card's settle was not written");
        }
        self.answer(
            tc,
            ResultNode {
                correlation_id: Some(corr),
                ..ResultNode::new(
                    &u.id,
                    &name,
                    ResultStatus::Declined,
                    "Not run: the operator sent a new message instead of confirming this call.",
                )
            },
        )?;
        Ok(())
    }

    /// A confirmed call: authorized against the proposal its confirm bound,
    /// then run. A confirm that no longer holds declines it instead. Returns
    /// what became of it: a job left running is `Background`.
    async fn run_confirmed(
        &self,
        tc: &TurnCtx<'_>,
        u: &ToolUse,
        a: &Action,
        node: Option<&Node>,
        assistant: &str,
    ) -> Result<CallOutcome> {
        let (tool, name) = self.tool_of(u);
        let Some(tool) = tool else {
            self.not_run(tc, u, "the tool is no longer registered")?;
            return Ok(done(ResultStatus::Cancelled));
        };
        let corr = &a.correlation_id;
        // Authorized and dispatched in one frame (theseus-l6y). A confirm
        // that no longer holds writes nothing, and is declined below; a
        // cancel or a stop that landed first is the error.
        // It runs in the class, and with the egress list, its proposal
        // names, as the confirm bound them.
        let mut class = sandbox::Bound::default();
        let authorized = match confirm_proposal(tc.store, a, node) {
            Ok(p) => {
                class = sandbox::Bound::of(&p);
                tc.kernel
                    .authorize_and_dispatch(corr, &p, Some(&self.policy.confirmer), None)?
            }
            Err(e) => Err(e),
        };
        match authorized {
            Ok(_) => {
                // `action.confirm` announced the answer; this only acts on it.
                tc.record(&fact::tool::ApprovedRunning { tool: &name });
                let ran = self.execute(tc, (corr, assistant), tool, u, Posture::Approve, class);
                match ran.await? {
                    CallOutcome::AwaitingConfirm { .. } => {
                        unreachable!("an authorized action does not ask again")
                    }
                    outcome => Ok(outcome),
                }
            }
            Err(e) => {
                // The confirm expired or no longer matches: say so, never run it.
                tc.record(&fact::tool::ApprovalVoid {
                    tool: &name,
                    error: &e,
                });
                tc.kernel
                    .decline_action(corr, "harness", &format!("confirmation invalid: {e}"))?;
                self.answer(
                    tc,
                    ResultNode {
                        correlation_id: Some(corr),
                        ..ResultNode::new(
                            &u.id,
                            &name,
                            ResultStatus::Declined,
                            format!("Not run: the confirmation is no longer valid ({e})."),
                        )
                    },
                )?;
                Ok(done(ResultStatus::Declined))
            }
        }
    }

    /// Authorized before a restart and never dispatched: run it now.
    async fn run_authorized(
        &self,
        tc: &TurnCtx<'_>,
        u: &ToolUse,
        a: &Action,
        assistant: &str,
    ) -> Result<CallOutcome> {
        let (tool, name) = self.tool_of(u);
        let Some(tool) = tool else {
            self.not_run(tc, u, "the tool is no longer registered")?;
            return Ok(done(ResultStatus::Cancelled));
        };
        tc.record(&fact::tool::AuthorizedResumed { tool: &name });
        // One with no proposal to read predates L1 (theseus-0g4): L0.
        let class = confirm_proposal(tc.store, a, None)
            .map_or_else(|_| Default::default(), |p| sandbox::Bound::of(&p));
        tc.kernel.dispatch(&a.correlation_id, None)?;
        self.execute(
            tc,
            (&a.correlation_id, assistant),
            tool,
            u,
            Posture::Approve,
            class,
        )
        .await
    }

    /// Dispatched before a restart: the job's settled result, a placeholder if
    /// it still runs (returned as a background job), or `unknown`.
    fn check_dispatched(&self, tc: &TurnCtx<'_>, u: &ToolUse, a: &Action) -> Result<CallOutcome> {
        let (tool, name) = self.tool_of(u);
        let corr = &a.correlation_id;
        // A harness tool run again finds what it did (DD7's task ids).
        if let Some(t) = tool.as_ref().filter(|t| t.backend() == Backend::Harness) {
            return self.run_harness(tc, corr, t.as_ref(), u, approved_at(a));
        }
        let is_job = tool.as_ref().is_some_and(|t| t.backend() == Backend::Job);
        let settled = match &self.spool {
            Some(sp) if is_job => Self::job_settled(tc.kernel, sp, corr)?,
            _ => None,
        };
        if let Some(a) = settled {
            let status = self.answer_job(
                tc,
                self.job_result(tc.store, &a, &u.id, &name, Some(&u.input)),
                &a,
            )?;
            return Ok(done(status));
        }
        // Read once: the wrapper's end removes the file between two reads.
        let pid = is_job
            .then(|| self.spool.as_ref().and_then(|sp| sp.read_pid(corr)))
            .flatten();
        let alive = pid.is_some_and(|pid| theseus_kernel::job::wrapper_alive(pid, corr));
        if alive {
            // Its handle, as any job that goes on in the background has one.
            let argv = super::jobs_tools::argv_of(tc.store, a);
            let job = self
                .jobs
                .handles
                .assign(tc.store, tc.session_id, corr, &argv);
            let text = adopted_text(&job, &argv, a.resource.as_deref());
            // The sandbox's running map lives only in memory, so a restart
            // read it empty while the job it describes was still running
            // (theseus-7yis): the adoption lists the job again, from this
            // action and the proposal that bound it, and the boundaries
            // board shows the work instead of nothing.
            let bound = confirm_proposal(tc.store, a, None)
                .map_or_else(|_| Default::default(), |p| sandbox::Bound::of(&p));
            sandbox::adopt(self, tc, a, &bound, &name, argv);
            let meta = serde_json::json!({"pid": pid, super::handles::KEY: job});
            self.answer(
                tc,
                ResultNode {
                    correlation_id: Some(corr),
                    meta,
                    ..ResultNode::new(&u.id, &name, ResultStatus::Background, text)
                },
            )?;
            return Ok(CallOutcome::Background {
                correlation_id: corr.clone(),
            });
        }
        let _ = tc.kernel.mark_unknown(corr, "interrupted_by_restart");
        let status = self.answer(
            tc,
            ResultNode {
                correlation_id: Some(corr),
                ..ResultNode::new(&u.id, &name, ResultStatus::Unknown, INTERRUPTED)
            },
        )?;
        Ok(done(status))
    }

    /// Settled, but its result node was lost in a restart: a job's output is
    /// in the spool; an in-process call's is gone.
    fn answer_settled(&self, tc: &TurnCtx<'_>, u: &ToolUse, a: &Action) -> Result<CallOutcome> {
        let (tool, name) = self.tool_of(u);
        // A harness call the reconciler marked unknown (the daemon was down
        // past its deadline) runs again, and finds what it did (DD7).
        if let Some(t) = tool
            .as_ref()
            .filter(|t| t.backend() == Backend::Harness)
            .filter(|_| a.state == ActionState::OutcomeUnknown)
        {
            return self.run_harness(tc, &a.correlation_id, t.as_ref(), u, approved_at(a));
        }
        if tool.as_ref().is_some_and(|t| t.backend() == Backend::Job) {
            let status = self.answer_job(
                tc,
                self.job_result(tc.store, a, &u.id, &name, Some(&u.input)),
                a,
            )?;
            return Ok(done(status));
        }
        let status = if a.state == ActionState::Succeeded {
            ResultStatus::Ok
        } else {
            ResultStatus::Unknown
        };
        let status = self.answer(tc, ResultNode { correlation_id: Some(&a.correlation_id), ..ResultNode::new(&u.id, &name, status, "The call settled but its output was lost in a restart. Check the current state before relying on it.") })?;
        Ok(done(status))
    }

    /// Declined or cancelled before it ran.
    pub(super) fn answer_cancelled(
        &self,
        tc: &TurnCtx<'_>,
        u: &ToolUse,
        a: &Action,
    ) -> Result<ResultStatus> {
        let (_, name) = self.tool_of(u);
        let (status, text) = not_run_answer(a);
        let mut meta = Value::Null;
        crate::cancel::stopped_meta(&mut meta, status, a);
        self.answer(
            tc,
            ResultNode {
                correlation_id: Some(&a.correlation_id),
                meta,
                ..ResultNode::new(&u.id, &name, status, text)
            },
        )
    }
}

/// The `ToolCall` nodes of the response `assistant` (its node's id), by
/// `tool_use_id` (theseus-w6uh). Keyed by the response that holds them, never
/// by the bare id across the session: a provider that numbers its calls per
/// response (theseus-sim's stand-in, some proxies) repeats an earlier
/// response's ids, and a call never planned would be handed that earlier
/// call's node, its settled action, and its result. Its calls are written
/// after it, so only what follows it is read.
pub(super) fn calls_of<'a>(
    nodes: &'a [(u64, crate::stub::Stub)],
    assistant: &str,
) -> HashMap<&'a str, &'a Node> {
    let from = nodes
        .iter()
        .rposition(|(_, n)| n.id == assistant)
        .map_or(0, |at| at + 1);
    nodes[from..]
        .iter()
        .filter(|(_, n)| n.kind == crate::stub::Kind::ToolCall)
        .filter_map(|(_, n)| match &n.body {
            Body::ToolCall {
                tool_use_id,
                assistant_node,
                ..
            } if assistant_node == assistant => Some((tool_use_id.as_str(), &**n)),
            _ => None,
        })
        .collect()
}

/// Whether an action was ever dispatched: the kernel keeps the time of its dispatch whatever became of it after
/// (a cancel can settle a dispatched action as `Cancelled`), and an action settled by running was dispatched.
fn dispatched(a: &Action) -> bool {
    a.dispatched_at_ms.is_some()
        || matches!(
            a.state,
            ActionState::Dispatched
                | ActionState::Succeeded
                | ActionState::Failed
                | ActionState::OutcomeUnknown
        )
}

/// What a call reads when a restart interrupted it while it ran (`check_dispatched`), and a use of a repeated
/// id one of whose actions was dispatched.
pub(super) const INTERRUPTED: &str =
    "The harness restarted while this call was running, and whether it completed \
                           cannot be established. Check the current state before retrying.";

/// A call answered with a result node of `status`.
fn done(status: ResultStatus) -> CallOutcome {
    CallOutcome::Done { status }
}

/// Where one `tool_use` of the last assistant message stands when a turn
/// resumes it.
enum Pending {
    /// No tool-call node: the gate never saw it.
    NeverPlanned,
    /// A tool-call node and no action: it stopped at the gate, and its result
    /// was lost.
    StoppedAtGate,
    /// Planned and never asked: a restart came between its plan and its
    /// authorization, and its gate said `allow` (theseus-ni5).
    NeverAsked(Action),
    /// Waiting for the operator (`Action::awaits_confirm`).
    Waiting(String),
    /// Confirmed, and not yet authorized.
    Confirmed(Action),
    /// Authorized before a restart, and never dispatched.
    Authorized(Action),
    /// Dispatched: still running, settled in the spool, or lost.
    Dispatched(Action),
    /// Settled, and its result node lost in a restart.
    Settled(Action),
    /// Declined or cancelled before it ran.
    Cancelled(Action),
}

/// The posture a harness call run again runs at: `approve` when the
/// operator approved it (its confirm is bound), which a layer-1 task change
/// needs (39a).
fn approved_at(a: &Action) -> crate::policy::Posture {
    match a.confirm {
        Some(_) => crate::policy::Posture::Approve,
        None => crate::policy::Posture::Open,
    }
}

/// The words for a job a restart found running: its handle, its command and
/// directory, and the tools that act on it.
fn adopted_text(job: &str, argv: &[String], dir: Option<&str>) -> String {
    let cmd = match super::jobs_tools::label(argv) {
        c if c.is_empty() => String::new(),
        c => format!(" ({c})"),
    };
    let dir = dir.map_or(String::new(), |d| format!(" in {d}"));
    format!(
        "Still running as job {job}{cmd}{dir}: the harness restarted meanwhile and found it \
         running. job_read, job_wait or job_stop it; its result also arrives by itself when it \
         ends."
    )
}

#[cfg(test)]
mod tests {
    use super::adopted_text;

    #[test]
    fn a_job_found_running_is_named_with_its_handle_and_tools() {
        let argv = ["sh".to_string(), "-c".into(), "make".into()];
        let t = adopted_text("j3", &argv, Some("/srv/app"));
        assert!(
            t.starts_with("Still running as job j3 (sh -c make) in /srv/app: "),
            "{t}"
        );
        assert!(t.contains("the harness restarted meanwhile"), "{t}");
        assert!(t.contains("job_read, job_wait or job_stop"), "{t}");
        // No command or directory to name: the words still hold.
        let t = adopted_text("j1", &[], None);
        assert!(t.starts_with("Still running as job j1: "), "{t}");
    }
}

//! Results no call's own run writes: a background job's late result,
//! taken by a later turn (`absorb`), and the answers a cancelled
//! execution's calls get (`answer_after_cancel`, `not_run_results`).
//! Split from `toolrun.rs` (theseus-5gw9).

use anyhow::Result;
use serde_json::{json, Value};
use theseus_kernel::{
    Action, ActionState, CancelState, ExecState, Execution, Kernel, BUDGET_TOOL, PROVIDER_TOOL,
};
use theseus_tools::Backend;

use super::{not_run_answer, unanswered, ResultNode, ToolRuntime, TurnCtx};
use crate::egress;
use crate::fact;
use crate::node::{Body, Node, ResultStatus};
use crate::store::Store;

/// Action ids are durable; provider tool ids are only unique within one reply.
/// Old results without an action id match only a known turn and loop.
fn answers(result: &Node, correlation: &str, origin: &Node, wire: &str) -> bool {
    let Body::ToolResult {
        tool_use_id,
        correlation_id,
        ..
    } = &result.body
    else {
        return false;
    };
    result_identity(
        correlation,
        correlation_id.as_deref(),
        wire == tool_use_id,
        (origin.turn_id.as_deref(), origin.loop_index),
        (result.turn_id.as_deref(), result.loop_index),
    )
}

fn result_identity(
    wanted: &str,
    actual: Option<&str>,
    same_wire: bool,
    origin: (Option<&str>, Option<u32>),
    result: (Option<&str>, Option<u32>),
) -> bool {
    match actual {
        Some(actual) => actual == wanted,
        None => same_wire && origin.0.is_some() && origin.1.is_some() && origin == result,
    }
}

#[cfg(test)]
mod identity_tests {
    use super::result_identity;
    #[test]
    fn reused_wire_ids_do_not_answer_another_action_or_reply() {
        let reply = (Some("turn_a"), Some(1));
        assert!(
            !result_identity("act_b", Some("act_a"), true, reply, reply),
            "another action reused the wire id"
        );
        assert!(result_identity(
            "act_b",
            Some("act_b"),
            true,
            reply,
            (Some("later"), Some(9))
        ));
        assert!(result_identity("act_b", None, true, reply, reply));
        assert!(!result_identity(
            "act_b",
            None,
            true,
            reply,
            (Some("turn_a"), Some(2))
        ));
        assert!(!result_identity(
            "act_b",
            None,
            true,
            reply,
            (Some("turn_b"), Some(1))
        ));
        assert!(!result_identity(
            "act_b",
            None,
            true,
            (None, None),
            (None, None)
        ));
    }
}

/// A background job's late result, as `absorb` wrote it: the turn traces it
/// as its call's answer (theseus-8pei).
#[derive(Debug, Clone)]
pub struct LateCall {
    pub tool_use_id: String,
    /// The call's wire name, as its span is named (`proc_run`).
    pub wire: String,
    pub status: ResultStatus,
    /// The job's run, its dispatch to its settle, in ms.
    pub run_ms: Option<u64>,
    /// A job tool's call gave its end already (theseus-n8gk): the model has
    /// read it, so it asks for no turn of its own.
    pub delivered: bool,
}

impl ToolRuntime {
    /// Take the settled actions queued for this execution since its last
    /// turn: a background job's real result becomes a late result node, in
    /// the frame that takes it from the queue (theseus-kol), so a crash
    /// between the two cannot lose it. Returns what was taken, and each late
    /// result written, for its span (theseus-8pei).
    pub fn absorb(&self, tc: &TurnCtx<'_>) -> Result<(Vec<Action>, Vec<LateCall>)> {
        self.absorb_but(tc, None)
    }

    /// `absorb`, the action `keep` left in the queue: the budget question the
    /// turn parks on, whose answer is the next turn's to read
    /// (`Kernel::take_results_but`).
    pub fn absorb_but(
        &self,
        tc: &TurnCtx<'_>,
        keep: Option<&str>,
    ) -> Result<(Vec<Action>, Vec<LateCall>)> {
        let (mut late, mut outputs) = (Vec::new(), Vec::new());
        let settled = tc.kernel.take_results_but(tc.guard, keep, |settled| {
            let (nodes, records, raw) = self.late_results(tc, settled)?;
            (late, outputs) = (nodes, raw);
            Ok(records)
        })?;
        for node in &late {
            egress::announce(&tc.rec(), &self.sandbox, node);
            Self::announce_end(tc, node);
        }
        // Before a model reads them, as a result within its turn is labelled.
        for node in &late {
            self.label_google(tc.session_id, node);
        }
        self.queue_content(tc.session_id, &late);
        // Their nodes are written, so the jobs' raw output goes, as for a
        // result read within a turn (`answer_job`, theseus-wz2), a stopped
        // job's included (theseus-ewev), and what a call behind its turn left.
        for a in &outputs {
            self.remove_job_output(a);
            self.behind_read(a);
        }
        let calls = late
            .iter()
            .zip(&outputs)
            .filter_map(|(n, a)| self.late_call(n, a));
        Ok((settled, calls.collect()))
    }

    /// A late result's call, from its node and its job's action: the job
    /// ran from its dispatch to its settle, before this turn's trace began.
    fn late_call(&self, node: &Node, a: &Action) -> Option<LateCall> {
        let Body::ToolResult {
            tool_use_id,
            tool,
            status,
            duration_ms,
            meta,
            ..
        } = &node.body
        else {
            return None;
        };
        let run = a.settled_at_ms.zip(a.dispatched_at_ms);
        let delivered = meta.get(super::jobs_tools::DELIVERS).is_some();
        Some(LateCall {
            delivered,
            tool_use_id: tool_use_id.clone(),
            wire: self
                .registry
                .get(tool)
                .map_or_else(|| theseus_tools::wire_name(tool), |t| t.wire_name()),
            status: *status,
            run_ms: run
                .map(|(end, start)| end.saturating_sub(start))
                .or(*duration_ms),
        })
    }

    /// The late results among `settled`: for each job whose call was
    /// answered `background` and has no late result yet, its result's node
    /// and its `tool.late_result` row, for the frame that takes it from the
    /// queue, and its action, whose raw output goes once that frame is
    /// written.
    fn late_results(
        &self,
        tc: &TurnCtx<'_>,
        settled: &[Action],
    ) -> Result<(Vec<Node>, Vec<theseus_store::NewRecord>, Vec<Action>)> {
        let (mut late, mut records, mut outputs) = (Vec::new(), Vec::new(), Vec::new());
        let jobs: Vec<&Action> = settled
            .iter()
            .filter(|a| a.tool != PROVIDER_TOOL && a.tool != BUDGET_TOOL)
            .collect();
        if jobs.is_empty() {
            return Ok((late, records, outputs));
        }
        let nodes = tc.store.transcript(tc.session_id)?;
        // From the end, by kind: a stub decodes only the results it is
        // asked about (M6 step 33), and a late result follows its placeholder.
        let results = |from: usize| {
            nodes[from..]
                .iter()
                .enumerate()
                .rev()
                .filter(|(_, (_, n))| n.kind == crate::stub::Kind::ToolResult)
                .map(move |(i, (_, n))| (from + i, n))
        };
        for a in jobs {
            let placeholder = results(0).find_map(|(i, node)| match &node.body {
                Body::ToolResult {
                    tool_use_id,
                    tool,
                    status: ResultStatus::Background,
                    correlation_id: Some(c),
                    late: false,
                    ..
                } if c == &a.correlation_id => Some((i, tool_use_id.clone(), tool.clone(), node)),
                _ => None,
            });
            let Some((at, tool_use_id, tool, origin)) = placeholder else {
                continue;
            };
            let already = results(at + 1).any(|(_, node)| {
                matches!(&node.body, Body::ToolResult { late: true, .. })
                    && answers(node, &a.correlation_id, origin, &tool_use_id)
            });
            if already {
                continue;
            }
            // A call of this process that went on behind its turn: what it said waits in the spool (`behind.rs`).
            let behind = matches!(&origin.body, Body::ToolResult { meta, .. } if meta.get(super::behind::KEY).is_some());
            if behind {
                let (node, copied) = self.behind_node(tc, a, (&tool_use_id, &tool));
                records.extend(Self::late_records(&node, &copied)?);
                records.extend(egress::rows(&tc.rec(), &node)?);
                records.push(tc.rec().row(&fact::tool::LateResult {
                    correlation_id: &a.correlation_id,
                    tool: &tool,
                    state: a.state,
                })?);
                late.push(node);
                outputs.push(a.clone());
                continue;
            }
            let input = call_input(&nodes, &a.correlation_id);
            let mut r = self.job_result(tc.store, a, &tool_use_id, &tool, input);
            // A job tool's call gave its end already (theseus-n8gk): this
            // says only that, and names the call.
            let given = results(at + 1).find_map(|(_, node)| match &node.body {
                Body::ToolResult { tool, meta, .. }
                    if meta
                        .get(super::jobs_tools::DELIVERS)
                        .and_then(Value::as_str)
                        == Some(a.correlation_id.as_str()) =>
                {
                    Some(tool.clone())
                }
                _ => None,
            });
            if let Some(by) = &given {
                r.text = format!(
                    "Its result was given by your {} call already.",
                    theseus_tools::wire_name(by)
                );
                r.meta[super::jobs_tools::DELIVERS] = json!(a.correlation_id);
            }
            // A batch's step that ran on in the background (theseus-7gir.3).
            if input.is_some_and(|i| i.get("steps").is_some()) {
                r.text = format!("[the batch's step that went on in the background; the steps after it were not run]\n{}", r.text);
            }
            let node = self.result_node(tc, ResultNode { late: true, ..r });
            records.push(node.record()?);
            records.extend(egress::rows(&tc.rec(), &node)?);
            records.push(tc.rec().row(&fact::tool::LateResult {
                correlation_id: &a.correlation_id,
                tool: &tool,
                state: a.state,
            })?);
            late.push(node);
            outputs.push(a.clone());
        }
        Ok((late, records, outputs))
    }

    /// Answer what a cancelled execution left unanswered in its transcript
    /// (theseus-0o8): the calls of its last assistant message that no result
    /// answers, and the jobs it ended whose placeholder never got their end.
    /// A cancelled execution takes no more turns, so no turn writes them. It
    /// runs where a cancel's last work is done, once no turn holds the
    /// execution: after the cancel has stopped what it could
    /// (`Core::cancel_execution`), and at the end of the turn that held the
    /// execution when it came, which owns its transcript until then. It
    /// runs under the execution's lock and answers each call once, so those
    /// two cannot both write one. Returns the nodes written, for the caller
    /// to announce.
    pub fn answer_after_cancel(
        &self,
        kernel: &Kernel,
        store: &Store,
        session_id: &str,
        execution_id: &str,
    ) -> Result<Vec<Node>> {
        self.answer_after_cancel_with(kernel, store, session_id, execution_id, &[], |_| Ok(()))
            .map(|(nodes, ())| nodes)
    }

    /// `answer_after_cancel`, with `first` staged in the same frame before
    /// the answers are read: the cancel's last verdicts (theseus-dwoj), so
    /// the calls they settle are answered in the frame that settles them.
    /// `also`: the other executions `first` writes, which the frame locks
    /// too.
    pub(crate) fn answer_after_cancel_with<T>(
        &self,
        kernel: &Kernel,
        store: &Store,
        session_id: &str,
        execution_id: &str,
        also: &[String],
        mut first: impl FnMut(&Kernel) -> Result<T>,
    ) -> Result<(Vec<Node>, T)> {
        let (mut written, mut outputs) = (Vec::new(), Vec::new());
        let mut ids: Vec<&str> = also.iter().map(String::as_str).collect();
        ids.push(execution_id);
        ids.sort_unstable();
        ids.dedup();
        let t = kernel.frame(&ids, |k| {
            let t = first(k)?;
            let Some(e) = k.execution(execution_id)? else {
                return Ok(t);
            };
            if e.state != ExecState::Cancelled || k.holds_turn(execution_id) {
                return Ok(t);
            }
            let (nodes, raw, edges) = self.cancelled_results(k, store, session_id, &e)?;
            // A stopped job's egress rows ride with its result, as a completed job's do
            // (theseus-zupk).
            let mut records = edges;
            for n in &nodes {
                records.push(super::parts::record(n)?);
                records.extend(egress::rows_in(Some(session_id), n.turn_id.as_deref(), n)?);
            }
            k.stage(&records)?;
            (written, outputs) = (nodes, raw);
            Ok(t)
        })?;
        // The nodes are written, so the jobs' raw output goes, as for a
        // result read within a turn (`answer_job`, theseus-wz2).
        for a in &outputs {
            self.remove_job_output(a);
            self.behind_read(a);
        }
        for n in &written {
            self.label_google(session_id, n);
            egress::seen(&self.sandbox, n);
        }
        Ok((written, t))
    }

    /// The result nodes for `answer_after_cancel`, and the jobs whose raw output
    /// they read.
    fn cancelled_results(
        &self,
        kernel: &Kernel,
        store: &Store,
        session_id: &str,
        e: &Execution,
    ) -> Result<(Vec<Node>, Vec<Action>, Vec<theseus_store::NewRecord>)> {
        let nodes: crate::store::Transcript = store
            .session_nodes(session_id)?
            .into_iter()
            .map(|(pos, n)| (pos, n.into()))
            .collect();
        let (mut out, mut raw) = (Vec::new(), Vec::new());
        let mut write = |at: &Node, r: ResultNode<'_>, job: Option<&Action>| {
            out.push(self.result_node_in(session_id, at.turn_id.as_deref(), at.loop_index, r));
            raw.extend(job.cloned());
        };
        // The last assistant message's calls that nothing answers: planned and
        // ended by the cancel, dispatched and stopped by it, or never planned.
        // Each found by its own response, whatever an earlier one's ids
        // (theseus-w6uh).
        if let Some((assistant, pending)) = unanswered(&nodes) {
            let calls = super::resume::calls_of(&nodes, &assistant.id);
            for u in pending {
                let call = calls.get(u.id.as_str()).copied();
                let corr = call.and_then(|n| match &n.body {
                    Body::ToolCall {
                        correlation_id: Some(c),
                        ..
                    } => Some(c.as_str()),
                    _ => None,
                });
                let action = corr.map(|c| kernel.action(c)).transpose()?.flatten();
                let (_, tool) = self.tool_of(&u);
                let answer = match &action {
                    Some(a) => self.cancelled_call(store, e, a, &u.id, &tool, Some(&u.input)),
                    None => Some((
                        ResultNode::new(
                            &u.id,
                            &tool,
                            ResultStatus::Cancelled,
                            format!("Not run: {}.", cancel_why(e)),
                        ),
                        false,
                    )),
                };
                if let Some((r, job)) = answer {
                    write(
                        call.unwrap_or(assistant),
                        r,
                        job.then_some(action.as_ref()).flatten(),
                    );
                }
            }
        }
        let (mut kept, mut edges) = (Vec::new(), Vec::new());
        // A job answered `background` and ended by the cancel, or settled
        // before it and never taken: the end a later turn writes as a late
        // result (theseus-kol), which a cancelled execution never takes.
        for (_, n) in &nodes {
            let Body::ToolResult {
                tool_use_id,
                tool,
                status: ResultStatus::Background,
                correlation_id: Some(c),
                late: false,
                ..
            } = &n.body
            else {
                continue;
            };
            if nodes.iter().any(|(_, result)| {
                matches!(&result.body, Body::ToolResult { late: true, .. })
                    && answers(result, c, n, tool_use_id)
            }) {
                continue;
            }
            let Some(a) = kernel.action(c)? else {
                continue;
            };
            // A call behind its turn that had ended, or has since: what it said (`behind.rs`).
            if a.state.is_settled() {
                if let Some((node, copied)) = self.kept_behind(&a, tool) {
                    edges.extend(crate::copies::edges(&node.id, &copied)?);
                    kept.push((node, a));
                    continue;
                }
            }
            let input = call_input(&nodes, c);
            if let Some((r, job)) = self.cancelled_call(store, e, &a, tool_use_id, tool, input) {
                write(n, ResultNode { late: true, ..r }, job.then_some(&a));
            }
        }
        for (node, a) in kept {
            out.push(node);
            raw.push(a);
        }
        Ok((out, raw, edges))
    }

    /// How one call of a cancelled execution ended, as its result: the
    /// result, and whether it is a job's, whose raw output goes once its node
    /// is written. None while the cancel is still stopping it: the sweep
    /// after the call settles answers it. `input` is the call's, for a job's
    /// result (`job_result`).
    fn cancelled_call<'a>(
        &self,
        store: &Store,
        e: &Execution,
        a: &'a Action,
        tool_use_id: &'a str,
        tool: &'a str,
        input: Option<&Value>,
    ) -> Option<(ResultNode<'a>, bool)> {
        let job = self
            .registry
            .get(tool)
            .is_some_and(|t| t.backend() == Backend::Job);
        let why = cancel_why(e);
        let says = |status, text: String, cancel: &str| {
            let mut meta = json!({"cancel": cancel});
            crate::cancel::stopped_meta(&mut meta, status, a);
            ResultNode {
                correlation_id: Some(&a.correlation_id),
                meta,
                ..ResultNode::new(tool_use_id, tool, status, text)
            }
        };
        Some(match (a.state, a.cancel) {
            // Still being stopped.
            (ActionState::Dispatched, _) => return None,
            // Never sent: ended in the cancel's frame, or declined before it.
            (ActionState::Planned | ActionState::Authorized, _)
            | (ActionState::Cancelled, None) => {
                let (status, text) = if a.state == ActionState::Cancelled {
                    not_run_answer(a)
                } else {
                    (ResultStatus::Cancelled, format!("Not run: {why}."))
                };
                let mut meta = Value::Null;
                crate::cancel::stopped_meta(&mut meta, status, a);
                let r = ResultNode {
                    correlation_id: Some(&a.correlation_id),
                    meta,
                    ..ResultNode::new(tool_use_id, tool, status, text)
                };
                (r, false)
            }
            // Told to stop while it ran. What a job printed before it stopped
            // is in its result; a call that cannot be stopped, or that was
            // not verified gone, may have run: unknown, never "not sent".
            (ActionState::Cancelled, Some(c)) => {
                let (status, how, tag) = match c {
                    CancelState::TerminationVerified => (
                        ResultStatus::Cancelled,
                        // A job's head line says how; another call's line does.
                        crate::cancel::words(a)
                            .filter(|_| !job)
                            .map_or("it was stopped".into(), |w| format!("it was stopped ({w})")),
                        "stopped",
                    ),
                    CancelState::Unsupported => (
                        ResultStatus::Unknown,
                        "it cannot be stopped once started, so it may have finished: check the \
                         current state before relying on it"
                            .to_string(),
                        "unsupported",
                    ),
                    _ => (
                        ResultStatus::Unknown,
                        format!(
                            "it was told to stop, but its end was not verified{}, so it may still be \
                             running: check the current state before relying on it",
                            a.verdict.as_ref().and_then(|v| v.why.as_deref()).map_or(String::new(), |w| format!(" ({w})"))
                        ),
                        "uncertain",
                    ),
                };
                let line = format!("{} while this call was running; {how}.", sentence(&why));
                if job {
                    let mut r = self.job_result(store, a, tool_use_id, tool, input);
                    r.status = status;
                    r.text = format!("[{line}]\n{}", r.text);
                    r.meta["cancel"] = json!(tag);
                    (r, true)
                } else {
                    (says(status, line, tag), false)
                }
            }
            // Settled before the cancel, its result never read: a job's is
            // in the spool; an in-process call's was written with its
            // settle, so only a lost one reaches here.
            (ActionState::Succeeded | ActionState::Failed | ActionState::OutcomeUnknown, _) => {
                if job {
                    (self.job_result(store, a, tool_use_id, tool, input), true)
                } else {
                    let line = format!(
                        "{}. This call settled as {} and its result was never recorded: check \
                         the current state before relying on it.",
                        sentence(&why),
                        a.state.as_str()
                    );
                    (says(ResultStatus::Unknown, line, "settled"), false)
                }
            }
        })
    }
}

/// The input of the call `correlation_id` names, from its tool-call node in
/// `nodes`: what a job's result reads to mark a listed program's
/// (theseus-b5cl).
fn call_input<'n>(nodes: &'n crate::store::Transcript, correlation_id: &str) -> Option<&'n Value> {
    let mut calls = nodes
        .iter()
        .rev()
        .filter(|(_, n)| n.kind == crate::stub::Kind::ToolCall);
    calls.find_map(|(_, n)| match &n.body {
        Body::ToolCall {
            correlation_id: Some(c),
            input,
            ..
        } if c == correlation_id => Some(input),
        _ => None,
    })
}

/// Tell a session's clients about the results `ToolRuntime::answer_after_cancel`
/// wrote, as a turn tells them of its own (`announce_end`).
pub(crate) fn announce_cancelled(rec: &crate::fact::Rec<'_>, session_id: &str, nodes: &[Node]) {
    for node in nodes {
        egress::said(rec, node);
        rec.record(&fact::tool::ToolEnded {
            session_id,
            turn_id: node.turn_id.as_deref().unwrap_or_default(),
            node,
        });
        rec.record(&fact::turn::NodeWritten { session_id, node });
    }
}

/// Why a cancelled execution ended, as its calls' results say it: "the
/// execution was cancelled by operator".
fn cancel_why(e: &Execution) -> String {
    format!(
        "the execution was {}",
        e.ended_reason.as_deref().unwrap_or("cancelled")
    )
}

/// `text` with a capital first letter, for the start of a sentence.
fn sentence(text: &str) -> String {
    let mut chars = text.chars();
    chars
        .next()
        .map(|c| c.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

/// The results of the tool calls a cancel ended before they ran
/// (theseus-w98), as the session's next turn would have written them: a
/// node for each call in `not_run` whose tool-call node the session holds and
/// no result answers yet. A cancelled execution takes no more turns, so the
/// cancel writes them, in its own frame. A provider call and the budget
/// question have no tool-call node, and get none.
pub(crate) fn not_run_results(
    store: &Store,
    session_id: &str,
    not_run: &[Action],
) -> Result<Vec<theseus_store::NewRecord>> {
    let calls: Vec<&Action> = not_run
        .iter()
        .filter(|a| a.tool != PROVIDER_TOOL && a.tool != BUDGET_TOOL)
        .collect();
    if calls.is_empty() {
        return Ok(vec![]);
    }
    let nodes = store.session_nodes(session_id)?;
    let mut out = Vec::new();
    for a in calls {
        let call = nodes.iter().find_map(|(_, n)| match &n.body {
            Body::ToolCall {
                tool_use_id,
                tool,
                correlation_id: Some(c),
                ..
            } if *c == a.correlation_id => Some((n, tool_use_id, tool)),
            _ => None,
        });
        let Some((call, tool_use_id, tool)) = call else {
            continue;
        };
        if nodes
            .iter()
            .any(|(_, result)| answers(result, &a.correlation_id, call, tool_use_id))
        {
            continue;
        }
        let (status, text) = not_run_answer(a);
        let mut meta = Value::Null;
        crate::cancel::stopped_meta(&mut meta, status, a);
        let node = Node::tool_result(
            session_id,
            call.turn_id.as_deref(),
            call.loop_index,
            Body::ToolResult {
                tool_use_id: tool_use_id.clone(),
                tool: tool.clone(),
                status,
                is_error: true,
                bytes_total: text.len() as u64,
                content: text,
                correlation_id: Some(a.correlation_id.clone()),
                truncated: false,
                full_ref: None,
                duration_ms: None,
                late: false,
                meta,
                image: None,
                external: None,
                payload: None,
                parts: Vec::new(),
            },
        );
        out.push(node.record()?);
    }
    Ok(out)
}

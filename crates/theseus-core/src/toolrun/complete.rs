//! A call's completion frame. Split from
//! `toolrun.rs` at rewind's join (theseus-23rk), which gave the frame the
//! records that ride in it.

use std::time::Instant;

use anyhow::Result;
use serde_json::{json, Value};
use theseus_kernel::{Accepted, Completion};
use theseus_tools::Tool;

use super::{result_node, CallOutcome, ResultNode, ToolRuntime, TurnCtx};
use crate::fact;
use crate::node::{Node, ResultStatus};
use crate::policy::Posture;
use crate::provider::ToolUse;

impl ToolRuntime {
    /// `task.update`, `split`, `close` and `claim`; a project's close asks the core, which knows what goes on in it.
    pub(super) fn task_edit<'a>(
        &self,
        tc: &TurnCtx<'a>,
        name: &str,
        call: &ToolUse,
        (correlation_id, ran_at): (&str, Posture),
    ) -> Result<crate::task_graph::tools::Done<'a>, String> {
        use crate::task_graph::tools::{run, CLOSE};
        let said_yes = ran_at == Posture::Approve;
        let approved = said_yes || (name == CLOSE && self.abandon_follows_posture());
        let how = (approved, said_yes, self.leases.lease_ms());
        let core = self.config_change.core();
        let may_close = |p: &theseus_protocol::tasks::TaskRecord| match &core {
            Some(core) => core.may_close_by(p),
            None => Ok(()),
        };
        run(tc, name, &call.input, correlation_id, how, &may_close)
    }

    /// A result node is written: its `tool.ended` row, and the turn told that
    /// the node is in its transcript. Six modules end a call this way; it
    /// lives here, beside the completion frame it follows, rather than in
    /// `toolrun.rs`, which is at its shape ceiling.
    /// `task.create` for call `correlation_id`; with `[tasks] pursue` off, a
    /// call that asks to pursue is refused (issue 73, Phase 2).
    pub(super) fn task_create<'a>(
        &self,
        tc: &TurnCtx<'a>,
        input: &serde_json::Value,
        correlation_id: &str,
    ) -> std::result::Result<crate::task_graph::tools::Done<'a>, String> {
        if !self.pursue && input["pursue"] == true {
            return Err(crate::pursuit::OFF.into());
        }
        self.one_call_fits(tc, input)?;
        crate::task::create_call(
            tc,
            input,
            correlation_id,
            (&self.profiles, (&self.routines, &self.projects)),
            &self.forecasts,
        )
    }

    /// A task whose budget could not pay for one call of its model is not opened (issue 163, `one_call`).
    fn one_call_fits(
        &self,
        tc: &TurnCtx<'_>,
        input: &serde_json::Value,
    ) -> std::result::Result<(), String> {
        // A plan item has no session, and spends nothing.
        let (Some(core), Some(brief)) = (self.jobs.core(), input["brief"].as_str()) else {
            return Ok(());
        };
        let Ok(Some(parent)) = tc.kernel.execution(tc.execution_id) else {
            return Ok(());
        };
        let limit = match input["budget_usd"].as_f64() {
            Some(b) => theseus_kernel::usd_to_micros(b),
            None => crate::task::default_carve(tc.kernel, &parent),
        };
        let costs = crate::one_call::costs(&core.cfg, &core.catalog, brief.len());
        let profile = input["profile"].as_str();
        match crate::one_call::refused(tc.kernel, &parent, &costs, profile, limit) {
            Some(why) => Err(format!("Not started: {why}. Nothing was opened.")),
            None => Ok(()),
        }
    }

    /// What follows a harness tool's changes to the task graph, once its frame is written and its locks let
    /// go: its posts sent, the claims noted, the changes announced, a project's reminders and a plan's moves; and `task_close`
    /// on a task from another session stops its run too, with the cards it had open (`pursuit::closed_elsewhere`).
    pub(super) fn changes_made(
        &self,
        tc: &TurnCtx<'_>,
        changes: &[(&'static str, crate::fact::task_graph::Change)],
        posts: &[theseus_kernel::Action],
    ) {
        for p in posts {
            tc.outbox.posted(p);
        }
        crate::pursuit::closed_elsewhere(self.jobs.core(), tc, changes);
        for (_, c) in changes {
            self.leases.note(&c.task);
        }
        crate::task_graph::tools::announce(tc, changes);
        if let Some(core) = self.config_change.core() {
            core.plan_followed(changes);
        }
        self.plan_moved(tc, changes);
    }

    /// The result of a harness call whose completion was not written, a cancel having settled the call while it ran: the
    /// call's own cannot be stopped. What rode in the frame did not happen, and the result says so. A call with nothing
    /// riding was refused or did its work itself, so its result is what it said, as a late in-process one's is.
    pub(super) fn harness_late(
        &self,
        tc: &TurnCtx<'_>,
        correlation_id: &str,
        call: &ToolUse,
        (node, status): (Node, ResultStatus),
        rode: bool,
    ) -> Result<(Node, ResultStatus)> {
        // An edit that was accepted, or refused for what the task has become meanwhile: either way it is not made any more.
        if let Some(a) = tc.kernel.action(correlation_id)? {
            Self::proposal_withdrawn(tc.store, &tc.rec(), &a);
        }
        if rode {
            let why =
                "Not applied: the call was cancelled while it ran, so nothing of it was written.";
            let node = self.not_written(tc, correlation_id, call, why)?;
            return Ok((node, ResultStatus::Cancelled));
        }
        tc.store.append(&[node.record()?])?;
        Ok((node, status))
    }

    /// The change of a task that the call `a` asked about will not be made: a cancel settled the call, asked, approved or
    /// already running. Its proposal goes, in a frame after the cancel's, whose calls are known only once it is written
    /// (`task_graph::tools::withdrawn`).
    pub(crate) fn proposal_withdrawn(
        store: &crate::store::Store,
        rec: &fact::Rec<'_>,
        a: &theseus_kernel::Action,
    ) {
        match crate::task_graph::tools::withdrawn(store, rec, a) {
            Ok(None) => {}
            Ok(Some(c)) => fact::task_graph::announce(rec, "updated", &c),
            Err(e) => {
                tracing::warn!(error = %format!("{e:#}"), "a cancelled call's proposal was not cleared");
            }
        }
    }

    /// The result of a call a cancel settled while it ran, whose frame was not written: `why`, on a frame of its own.
    pub(super) fn not_written(
        &self,
        tc: &TurnCtx<'_>,
        correlation_id: &str,
        call: &ToolUse,
        why: &str,
    ) -> Result<Node> {
        let (_, tool) = self.tool_of(call);
        let node = self.result_node(
            tc,
            ResultNode {
                correlation_id: Some(correlation_id),
                ..ResultNode::new(&call.id, &tool, ResultStatus::Cancelled, why)
            },
        );
        tc.store.append(&[node.record()?])?;
        Ok(node)
    }

    pub(super) fn announce_end(tc: &TurnCtx<'_>, node: &Node) {
        super::flow_result::written(node);
        tc.record(&fact::tool::ToolEnded {
            session_id: tc.session_id,
            turn_id: tc.turn_id,
            node,
        });
        tc.node_written(node);
    }
}

impl ToolRuntime {
    /// An in-process result's completion frame, with the records that ride
    /// in it (an edit's pre-images, theseus-23rk), and what the kernel did
    /// with it. A result marked external (DD5) is written as any other: the
    /// marker rides on the node, and holds nothing.
    pub(super) fn complete(
        &self,
        tc: &TurnCtx<'_>,
        c: &Completion,
        node: &Node,
        extra: Vec<theseus_store::NewRecord>,
    ) -> Result<Accepted> {
        let sid = tc.session_id;
        let mut frame = vec![super::parts::record(node)?];
        frame.extend(extra);
        let accepted = tc.kernel.accept_completion_with(c, frame)?;
        // A Google result raises its label where it is written
        // (theseus-gyjyo.5), after the frame, since landing takes the
        // session's lock.
        self.label_google(sid, node);
        self.queue_content(sid, std::slice::from_ref(node));
        Ok(accepted)
    }

    /// A Google result raises its label where it is written (theseus-gyjyo.5):
    /// after the frame that wrote it, since landing takes the session's lock.
    /// Nothing is raised with `session_flags` off (`land_deterministic`).
    pub(super) fn label_google(&self, session_id: &str, node: &Node) {
        let Some(judge) = self.judge.get() else {
            return;
        };
        let at = theseus_protocol::now_unix_ms();
        if let Some(label) = crate::google::private::label(node, at) {
            judge.land_deterministic(session_id, vec![label]);
        }
    }

    /// Queue result nodes just written for content judgment (theseus-9ymz0):
    /// every file read, fetch, search and program output reaches a session
    /// through a site that calls this, so each is judged once, by itself.
    /// Nothing waits on it: the judge asks off the turn's path and the verdict
    /// lands between turns. Results written together are queued together, so
    /// one loop's make one decision point.
    pub(super) fn queue_content(&self, session_id: &str, nodes: &[Node]) {
        let Some(judge) = self.judge.get() else {
            return;
        };
        let items: Vec<_> = nodes
            .iter()
            .filter_map(crate::judge::content::ContentItem::of_result)
            .collect();
        if !items.is_empty() {
            judge.ask_content(session_id, items);
        }
    }
}

impl ToolRuntime {
    pub(super) fn harness_started(
        tc: &TurnCtx<'_>,
        correlation_id: &str,
        tool: &dyn Tool,
        call: &ToolUse,
    ) {
        tc.record(&fact::tool::ToolStarted {
            session_id: tc.session_id,
            turn_id: tc.turn_id,
            tool_use_id: &call.id,
            tool: tool.name(),
            correlation_id,
            backend: tool.backend().as_str(),
        });
    }

    /// A harness call's result node, in its completion's frame; a task
    /// edit's records ride in the same frame, and its task locks are held
    /// until it is written (39a). A cancel that settled the call while it ran
    /// writes none of it, and nothing follows from it (`harness_late`).
    pub(super) fn harness_done(
        &self,
        tc: &TurnCtx<'_>,
        correlation_id: &str,
        tool: &dyn Tool,
        call: &ToolUse,
        (started, t0): (u64, Instant),
        (done, mut edit): (
            Result<(String, Value), String>,
            crate::task_graph::tools::Done<'_>,
        ),
    ) -> Result<CallOutcome> {
        let (node, status, c) = self.harness_end(
            tc,
            correlation_id,
            (tool.name(), call),
            (started, t0),
            done,
            false,
        );
        let rode = !edit.records.is_empty();
        let mut records = vec![node.record()?];
        records.append(&mut edit.records);
        let wrote = tc.kernel.accept_completion_with(&c, records)?.wrote();
        drop(edit.locks);
        let (node, status) = match wrote {
            true => (node, status),
            false => self.harness_late(tc, correlation_id, call, (node, status), rode)?,
        };
        // Changes that no record rode with, their tool wrote itself.
        if wrote || !rode {
            self.changes_made(tc, &edit.changes, &edit.posts);
        }
        // A change he said yes to, refused for what its task has become since: it is not made any more, so nothing of it waits.
        if wrote && status == ResultStatus::Error {
            if let Some(a) = tc.kernel.action(correlation_id)? {
                Self::proposal_withdrawn(tc.store, &tc.rec(), &a);
            }
        }
        Self::announce_end(tc, &node);
        // A harness tool's result is an item like any other tool's
        // (theseus-sh1n3): this site wrote one and queued nothing, so a
        // `task.create` result — or a wake's, a plan's, an `rsi.evidence`'s —
        // was counted unjudged for ever and took its session off every model
        // of restricted origin.
        self.queue_content(tc.session_id, std::slice::from_ref(&node));
        Ok(CallOutcome::Done { status })
    }
    /// What a harness call came to: its result's node, its status and its completion. `late`: it went on behind its turn,
    /// and the node is for the turn that takes it.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn harness_end(
        &self,
        tc: &TurnCtx<'_>,
        correlation_id: &str,
        (tool, call): (&str, &ToolUse),
        (started, t0): (u64, Instant),
        done: Result<(String, Value), String>,
        late: bool,
    ) -> (Node, ResultStatus, Completion) {
        let dur = t0.elapsed().as_millis() as u64;
        // A task tool's `Err` is the tool's own answer to the model (a held claim, a stale
        // version, a closed task), as an in-process tool's refusal is: the completion's detail
        // says so, and the nightly read files no cause for it.
        let task_tool = crate::task_graph::tools::NAMES.contains(&tool);
        let refusal = match &done {
            Err(why) if task_tool => Some(why.clone()),
            _ => None,
        };
        let (status, text, meta) = match done {
            Ok((text, meta)) => (ResultStatus::Ok, text, meta),
            Err(why) => (ResultStatus::Error, why, Value::Null),
        };
        // A request's answer is outside text, a 4xx or 5xx is an error, and one that may have
        // reached its server unanswered is unknown (issue 65); so is a restart a stop cut short
        // (issue 70), which says no more than that.
        let (status, external) = match tool == crate::web::request::REQUEST
            || tool == crate::mcp::restart::RESTART
            || crate::rex::outside(tool)
        {
            true => result_node::sent(status, &meta),
            false => (status, None),
        };
        let node = self.result_of(
            tc,
            late,
            ResultNode {
                correlation_id: Some(correlation_id),
                duration_ms: Some(dur),
                meta: meta.clone(),
                external,
                ..ResultNode::new(&call.id, tool, status, text)
            },
        );
        let c = Completion {
            correlation_id: correlation_id.into(),
            outcome: super::behind::outcome_of(status),
            result_ref: Some(node.id.clone()),
            external_op_id: None,
            started_at_ms: started,
            finished_at_ms: theseus_protocol::now_unix_ms(),
            producer: format!("harness:{}", tool),
            signature: None,
            cost_micros: None,
            detail: Some(match refusal {
                Some(why) => {
                    json!({"duration_ms": dur, "error": why, "meta": {"refusal": true}})
                }
                None => json!({"duration_ms": dur, "meta": meta}),
            }),
        };
        (node, status, c)
    }

    /// A result's node: this turn's, or a call's that ended behind its turn, which takes nothing that waits for the
    /// turn's own results.
    pub(super) fn result_of(&self, tc: &TurnCtx<'_>, late: bool, r: ResultNode<'_>) -> Node {
        match late {
            false => self.result_node(tc, r),
            true => {
                let r = ResultNode { late, ..r };
                self.result_node_in(tc.session_id, Some(tc.turn_id), tc.loop_index, r)
            }
        }
    }
}

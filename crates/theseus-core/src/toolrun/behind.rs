//! No tool call holds the conversation (build 314; `docs/design/no-call-holds-the-conversation.md`).
//!
//! Every call that runs in the daemon's own process runs in a task of its own, and its turn waits for it in one place,
//! [`ToolRuntime::outlast`]. The turn lets go of it
//! - when a message waits for the turn and the call has had [`GIVE_WAY`];
//! - in a conversation, once it has run `[tools] proc_sync_secs`, message or none. The waits by design ([`WAITS`]) and a
//!   task's or the self loop's own turn, which nobody waits on, stay until a message comes.
//!
//! What the turn lets go of is not cancelled: it goes on behind. Its place in the reply is taken at once by a result
//! that says so (`background`, as a job's), so each call has its one result; and its true result arrives by the road a
//! background job's does: its completion queues it for the execution and wakes it, and the turn that takes it writes
//! the late result ([`ToolRuntime::behind_node`]). Until then its words wait in the spool, as a job's output does.
//!
//! - **A stop** reaches it by its action, as it reaches any call.
//! - **A restart** ends it with the process. Its mark in the store ([`marked`]) tells the next process at its start that
//!   nobody runs it any more, and its late result says that nobody knows how far it came.
//! - **Twice** it does not run: the same call made again while it goes on is answered with where the first one is.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use anyhow::Result;
use serde_json::{json, Value};
use theseus_kernel::{Accepted, Action, ActionState, Kernel, Outcome, TurnGuard};
use theseus_store::{kinds, NewRecord};
use theseus_tools::Tool;
use tokio::task::{JoinError, JoinHandle};
use tokio::time::Instant;

use super::inproc::Ran;
use super::{CallOutcome, ResultNode, ToolRuntime, TurnCtx};
use crate::node::{Body, Node, ResultStatus};
use crate::policy::Posture;
use crate::provider::ToolUse;
use crate::rpc::Core;
use crate::store::Store;

/// How long a call keeps a message waiting at most: one that ends sooner gives its result as it always did.
pub const GIVE_WAY: Duration = Duration::from_secs(3);

/// The calls that are there to wait. Each returns by itself the moment a message comes (`waits::steer::Watch::raised`),
/// and those that wait for tasks book their reports to the turn that asked (`task_wait::wait_on_tasks`).
pub const WAITS: [&str; 6] = [
    theseus_tools::time_wait::WAIT,
    theseus_tools::jobs::WAIT,
    crate::task::WAIT,
    crate::task::FAN_OUT,
    crate::task::PANEL,
    crate::profile_tool::RUN,
];

/// In a placeholder's meta: the call goes on behind, and why its turn let go of it.
pub const KEY: &str = "behind";
const MARK: &str = "behind.";

/// Why a call of a response was not run: the one before it goes on behind, and it was to start once that had ended.
pub(super) const AFTER_ONE_BEHIND: &str =
    "an earlier call of this response still runs, and this one was to start after it. Call it again once that result \
     is there, if it is still wanted";
/// Why the rest of a response was not run: somebody waits.
pub(super) const A_MESSAGE_FIRST: &str =
    "a message arrived before this call was started. Read the message first, and call this again if it is still wanted";

/// Why a call was not started: what it waits for first (a secret, AWS) had not come when a message did.
pub(super) const NOT_STARTED: &str =
    "Not started: a message arrived while this call waited for what it needs first. Read the message, and call this \
     again if it is still wanted.";

/// What a call came to, by the road it ran.
pub(super) enum Out {
    /// A toollet's or an async tool's (`inproc.rs`).
    Inproc(Box<Ran>),
    /// A harness call's that waits ([`waited`]).
    Harness(Result<(String, Value), String>),
}

/// Why the turn let go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Why {
    Message,
    Long(Duration),
}

/// How the turn's wait for its call ended.
pub(super) enum Way {
    Here(Out),
    Behind(Why, Loose),
}

/// A call's task, ended with the turn that waits for it unless that turn lets it go.
pub(super) struct Loose(Option<JoinHandle<Out>>);

impl Loose {
    fn start(work: impl std::future::Future<Output = Out> + Send + 'static) -> Self {
        Self(Some(tokio::spawn(work)))
    }

    /// Its end. Dropped before, the task is ended.
    async fn end(&mut self) -> Result<Out, JoinError> {
        let r = match &mut self.0 {
            Some(task) => task.await,
            None => std::future::pending().await,
        };
        self.0 = None;
        r
    }
}

impl Drop for Loose {
    fn drop(&mut self) {
        if let Some(task) = &self.0 {
            task.abort();
        }
    }
}

/// One call, as its settling needs it.
#[derive(Clone)]
pub(super) struct Called {
    pub correlation_id: String,
    pub tool: Arc<dyn Tool>,
    pub call: ToolUse,
    pub ran_at: Posture,
    pub started_ms: u64,
    pub t0: std::time::Instant,
}

/// A turn's context with everything in it its own: what a call that may outlive its turn runs with. It writes to the
/// store at once, never into the turn's next frame, and what settles through it is queued for the execution.
pub(crate) struct Owned {
    core: Arc<Core>,
    guard: TurnGuard,
    session_id: String,
    execution_id: String,
    turn_id: String,
    loop_index: Option<u32>,
    sink: crate::bus::EventSink,
    confirm_ttl_ms: u64,
    posts: Mutex<Vec<Action>>,
    target: Option<crate::turn::Target>,
    task: Option<crate::session::TaskOf>,
    class: crate::places::PlaceClass,
    ceiling: Option<&'static crate::ceiling::Ceiling>,
    coding: bool,
    dir: Option<String>,
    commitments: crate::commitments::Pending,
}

impl Owned {
    pub(crate) fn of(core: &Arc<Core>, tc: &TurnCtx<'_>) -> Self {
        Self {
            core: core.clone(),
            guard: core.kernel.behind(tc.guard),
            session_id: tc.session_id.into(),
            execution_id: tc.execution_id.into(),
            turn_id: tc.turn_id.into(),
            loop_index: tc.loop_index,
            sink: tc.sink.clone(),
            confirm_ttl_ms: tc.confirm_ttl_ms,
            posts: Mutex::default(),
            target: tc.target.cloned(),
            task: tc.task.cloned(),
            class: tc.class,
            ceiling: tc.ceiling,
            coding: tc.coding,
            dir: tc.dir.map(str::to_string),
            commitments: Default::default(),
        }
    }

    pub(crate) fn ctx(&self) -> TurnCtx<'_> {
        let runner = &self.core.runner;
        TurnCtx {
            kernel: &self.core.kernel,
            store: &self.core.store,
            guard: &self.guard,
            session_id: &self.session_id,
            execution_id: &self.execution_id,
            turn_id: &self.turn_id,
            loop_index: self.loop_index,
            sink: &self.sink,
            confirm_ttl_ms: self.confirm_ttl_ms,
            narrator: &runner.narrator,
            outbox: &self.core.outbox,
            posts: &self.posts,
            target: self.target.as_ref(),
            task: self.task.as_ref(),
            class: self.class,
            ceiling: self.ceiling,
            coding: self.coding,
            places: crate::places::Places {
                rule: &runner.place_rule,
                cfg: &self.core.cfg,
            },
            dir: self.dir.as_deref(),
            commitments: &self.commitments,
            steers: &self.core.tools.job_waits.steers,
            scrubber: &self.core.tools.scrubber,
        }
    }
}

impl Drop for Owned {
    /// The posts its call staged are written already: what a turn does after its frame is done here.
    fn drop(&mut self) {
        for p in self.posts.get_mut().unwrap_or_else(PoisonError::into_inner) {
            self.core.outbox.posted(p);
        }
    }
}

/// A call that goes on behind.
#[derive(Debug, Clone)]
struct Behind {
    session: String,
    tool: String,
    input: Value,
    since: Instant,
}

/// The calls that go on behind their turn, by correlation id. In memory, as they are: a restart ends them all.
#[derive(Default)]
pub struct Board {
    calls: Mutex<BTreeMap<String, Behind>>,
}

/// A call's place on the board, until it has settled.
struct Entry(Arc<Board>, String);

impl Drop for Entry {
    fn drop(&mut self) {
        self.0.calls().remove(&self.1);
    }
}

impl Board {
    fn calls(&self) -> std::sync::MutexGuard<'_, BTreeMap<String, Behind>> {
        self.calls.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn count(&self) -> u64 {
        self.calls().len() as u64
    }

    /// Whether the call `correlation_id` runs on in this process.
    pub fn runs(&self, correlation_id: &str) -> bool {
        self.calls().contains_key(correlation_id)
    }

    fn enter(self: &Arc<Self>, tc: &TurnCtx<'_>, c: &Called) -> Entry {
        self.calls().insert(
            c.correlation_id.clone(),
            Behind {
                session: tc.session_id.into(),
                tool: c.tool.name().into(),
                input: c.call.input.clone(),
                since: Instant::now(),
            },
        );
        Entry(self.clone(), c.correlation_id.clone())
    }

    /// Why this call is not run: the same one goes on behind already. A self change is the same by its item, whoever
    /// asks and whatever else the call says; any other by its whole input, in its conversation.
    fn again(&self, session: &str, tool: &str, input: &Value) -> Option<String> {
        let change = tool == crate::rsi::pr::PROPOSE;
        let item = |v: &Value| v["item"].as_str().map(|s| s.trim().to_string());
        let calls = self.calls();
        let first = calls.values().find(|b| {
            b.tool == tool
                && match change {
                    true => item(&b.input) == item(input),
                    false => b.session == session && b.input == *input,
                }
        })?;
        Some(format!(
            "the same call still runs, since {} s, and goes on by itself. Its result arrives in a later message{}",
            first.since.elapsed().as_secs(),
            match first.session == session {
                true => "",
                false => " of the conversation that made it",
            }
        ))
    }
}

fn mark_key(correlation_id: &str) -> String {
    format!("{MARK}{correlation_id}")
}

/// Whether the call `correlation_id` was let go by its turn, whichever process ran it.
pub(crate) fn marked(store: &Store, correlation_id: &str) -> bool {
    matches!(
        store.get_meta::<Value>(&mark_key(correlation_id)),
        Ok(Some(_))
    )
}

/// The reconciler's evidence about the calls that go on behind: one on `board` runs, however long past its deadline; one
/// marked in the store and dispatched before this process began ended with the process that ran it.
pub(crate) struct Evidence<'a> {
    pub of: &'a dyn theseus_kernel::Evidence,
    pub store: &'a Store,
    pub board: Option<&'a Board>,
}

impl theseus_kernel::Evidence for Evidence<'_> {
    fn probe(&self, a: &Action) -> theseus_kernel::Probe {
        match self.board.is_some_and(|b| b.runs(&a.correlation_id)) {
            true => theseus_kernel::Probe::StillRunning,
            false => self.of.probe(a),
        }
    }

    fn stopped(&self, a: &Action) -> Option<theseus_kernel::Verdict> {
        self.of.stopped(a)
    }

    fn stop_taken(&self, a: &Action) {
        self.of.stop_taken(a);
    }

    fn in_process(&self, a: &Action) -> bool {
        self.of.in_process(a) || marked(self.store, &a.correlation_id)
    }
}

/// What a harness call that waits does: the one list of them. Whatever else the harness runs is plain code that waits for
/// nothing (`run_harness`).
async fn waited(rt: &ToolRuntime, tc: &TurnCtx<'_>, c: &Called) -> Result<(String, Value), String> {
    use crate::config_change::{mcp_attach, vault_keep, vault_use};
    let (input, id) = (&c.call.input, c.correlation_id.as_str());
    match c.tool.name() {
        crate::rsi::pr::PROPOSE => {
            let board = rt.self_pr.clone();
            Box::pin(crate::rsi::pr::propose(&board, tc, input, id)).await
        }
        mcp_attach::ATTACH => Box::pin(mcp_attach::attach(rt, tc, input, id)).await,
        mcp_attach::DETACH => mcp_attach::detach(rt, tc, input, id),
        // A vault item put to use, and a secret the owner will give by a form: the daemon reads the vault before the
        // card (issue 26).
        vault_use::USE => Box::pin(vault_use::run(rt, tc, input, id)).await,
        vault_keep::KEEP => Box::pin(vault_keep::run(rt, tc, input, id)).await,
        // A request with a key from the vault: the daemon reads it and sends it (issue 65).
        crate::web::request::REQUEST => {
            Box::pin(vault_use::request::run(rt, tc, c.tool.as_ref(), input, id)).await
        }
        // An MCP server started again, and what the start came to (issue 70).
        crate::mcp::restart::RESTART => Box::pin(crate::mcp::restart::run(rt, tc, input, id)).await,
        crate::extend::PROPOSE => Box::pin(crate::extend::propose(rt, tc, input, id)).await,
        // The allow tool's second reading is one Jev call (chat-acts-are-tools, S43-1).
        crate::chat_acts::ALLOW => Box::pin(rt.chat_acts.allow(tc, input)).await,
        name if crate::rex::is_tool(name) => Box::pin(rt.rex_call(tc, c)).await,
        other => Err(format!("{other} is not a call the harness waits on")),
    }
}

/// Whether `tool` is one of [`waited`]'s.
pub(crate) fn is_waited(tool: &str) -> bool {
    tool == crate::rsi::pr::PROPOSE
        || tool == crate::extend::PROPOSE
        || tool == crate::mcp::restart::RESTART
        || tool == crate::chat_acts::ALLOW
        || crate::config_change::mcp_attach::is_async(tool)
        || crate::rex::is_tool(tool)
}

impl ToolRuntime {
    /// The turn's wait for a call that runs in this process: until it ends, or until the turn lets go of it (the
    /// module's rule). **Every such call is waited for here and nowhere else.** Without a core (a runtime on its own, in
    /// a test) nobody could settle it later, and the turn stays.
    pub(super) async fn outlast(
        &self,
        tc: &TurnCtx<'_>,
        tool: &str,
        work: impl std::future::Future<Output = Out> + Send + 'static,
    ) -> Result<Way> {
        let t0 = Instant::now();
        let mut task = Loose::start(work);
        let alone = self.jobs.core().is_none();
        let steer = self.job_waits.steers.watch(tc.session_id);
        let message = async {
            match alone {
                true => std::future::pending().await,
                false => steer.past(t0, GIVE_WAY).await,
            }
        };
        let long = async {
            tokio::time::sleep(GIVE_WAY).await;
            match self.stays(tc, tool).filter(|_| !alone) {
                Some(bound) => {
                    tokio::time::sleep(bound.saturating_sub(t0.elapsed())).await;
                    bound
                }
                None => std::future::pending().await,
            }
        };
        let why = tokio::select! {
            biased;
            r = task.end() => {
                return r
                    .map(Way::Here)
                    .map_err(|e| anyhow::anyhow!("{tool}'s own task ended: {e}"));
            }
            () = message => Why::Message,
            bound = long => Why::Long(bound),
        };
        Ok(Way::Behind(why, task))
    }

    /// How long a call stays in its turn when no message comes; none, until it ends.
    fn stays(&self, tc: &TurnCtx<'_>, tool: &str) -> Option<Duration> {
        let nobody_waits = tc.task.is_some() || crate::rsi::own_tree::is_self(self, tc.session_id);
        (!nobody_waits && !WAITS.contains(&tool))
            .then(|| Duration::from_secs(self.proc_sync_secs).max(GIVE_WAY))
    }

    /// `before`, which must come before a call is started, or none when a message waits and it has had [`GIVE_WAY`]:
    /// dropped then, so it may only read.
    pub(super) async fn before_a_message<T>(
        &self,
        tc: &TurnCtx<'_>,
        before: impl std::future::Future<Output = T>,
    ) -> Option<T> {
        let steer = self.job_waits.steers.watch(tc.session_id);
        tokio::select! {
            biased;
            r = before => Some(r),
            () = steer.past(Instant::now(), GIVE_WAY) => None,
        }
    }

    /// Whether what has gone on since `began` has kept a message waiting long enough.
    pub(crate) fn message_first(&self, tc: &TurnCtx<'_>, began: Instant) -> bool {
        began.elapsed() >= GIVE_WAY && self.job_waits.steers.watch(tc.session_id).pending()
    }

    /// Why the call is not run: the same one goes on behind.
    pub(super) fn runs_already(
        &self,
        tc: &TurnCtx<'_>,
        tool: &str,
        input: &Value,
    ) -> Option<String> {
        self.behind.again(tc.session_id, tool, input)
    }

    /// Whether `outcome` is a call of this process let go by its turn, not a job in the background.
    pub(super) fn went_behind(&self, call: &ToolUse, outcome: &CallOutcome) -> bool {
        matches!(outcome, CallOutcome::Background { .. })
            && self.tool_by_wire(&call.name).is_some_and(|t| {
                t.backend() != theseus_tools::Backend::Job && t.name() != crate::aws::hands::RUN
            })
    }

    /// A harness call that waits (`waited`): on its server, a gate, the vault, a judge.
    pub(super) async fn run_waited(&self, tc: &TurnCtx<'_>, c: Called) -> Result<CallOutcome> {
        let tool = c.tool.clone();
        Self::harness_started(tc, &c.correlation_id, tool.as_ref(), &c.call);
        let done = match self.jobs.core() {
            None => waited(self, tc, &c).await,
            Some(core) => {
                // Its start stands in the record before what its work writes there.
                tc.store.flush()?;
                let (own, on, its) = (Owned::of(&core, tc), core.clone(), c.clone());
                let work = async move { Out::Harness(waited(&on.tools, &own.ctx(), &its).await) };
                match self.outlast(tc, tool.name(), work).await? {
                    Way::Here(Out::Harness(done)) => done,
                    Way::Here(Out::Inproc(_)) => anyhow::bail!("a harness call ran as a toollet"),
                    Way::Behind(why, task) => return self.let_go(&core, tc, c, why, task),
                }
            }
        };
        // A trial a cancel or a stop aborted (18a): the cancel settles the call, with its verdict, and its result says
        // so, riding as a late one does.
        if matches!(&done, Err(e) if e == crate::extend::STOPPED) {
            if let Some(a) = crate::cancel::after_abort(tc.kernel, &c.correlation_id).await {
                let (status, text, meta) = crate::cancel::aborted_result(&a);
                let node = self.result_node(
                    tc,
                    ResultNode {
                        correlation_id: Some(&c.correlation_id),
                        duration_ms: Some(c.t0.elapsed().as_millis() as u64),
                        meta,
                        ..ResultNode::new(&c.call.id, tool.name(), status, text)
                    },
                );
                tc.store.append(&[node.record()?])?;
                Self::announce_end(tc, &node);
                return Ok(CallOutcome::Done { status });
            }
        }
        let none = crate::task_graph::tools::Done::default();
        let at = (c.started_ms, c.t0);
        self.harness_done(
            tc,
            &c.correlation_id,
            tool.as_ref(),
            &c.call,
            at,
            (done, none),
        )
    }

    /// The turn lets go of a call: its place in the reply is filled, it is marked, and a task of the daemon's settles it
    /// when it ends.
    pub(super) fn let_go(
        &self,
        core: &Arc<Core>,
        tc: &TurnCtx<'_>,
        c: Called,
        why: Why,
        mut task: Loose,
    ) -> Result<CallOutcome> {
        let entry = self.behind.enter(tc, &c);
        let (said, how) = match why {
            Why::Message => (
                "a message arrived, so this call gave way".to_string(),
                "message",
            ),
            Why::Long(d) => (format!("it has run {} s", d.as_secs()), "long"),
        };
        let mut meta = json!({KEY: how});
        if why == Why::Message {
            meta[super::jobs_tools::INTERRUPTED_BY] = json!("message");
        }
        let node = self.result_node(
            tc,
            ResultNode {
                correlation_id: Some(&c.correlation_id),
                meta,
                ..ResultNode::new(
                    &c.call.id,
                    c.tool.name(),
                    ResultStatus::Background,
                    format!(
                        "Still running: {said}. It goes on by itself, and its result arrives in a later message: do \
                         not make this call again, and do not wait for it."
                    ),
                )
            },
        );
        let mark = NewRecord::json(
            kinds::META,
            Some(&mark_key(&c.correlation_id)),
            &json!({"at_ms": theseus_protocol::now_unix_ms()}),
        )?;
        // One frame: a call whose place is filled is marked. Written before anything can settle it.
        tc.store.append(&[node.record()?, mark])?;
        Self::announce_end(tc, &node);
        self.queue_content(tc.session_id, std::slice::from_ref(&node));
        let correlation_id = c.correlation_id.clone();
        let (core, own) = (core.clone(), Owned::of(core, tc));
        tokio::spawn(async move {
            let ended = task.end().await;
            let settled = core.tools.settle_behind(&own.ctx(), &c, ended).await;
            let after = settled.unwrap_or_else(|e| {
                tracing::warn!(error = %format!("{e:#}"), tool = c.tool.name(), correlation_id = %c.correlation_id,
                    "the end of a call behind its turn was not written: the reconciler marks it unknown");
                None
            });
            drop(entry);
            core.admission.notify_waiters();
            if let Some(said) = after {
                let id = &c.correlation_id;
                // A turn may hold the conversation for a while.
                while matches!(
                    core.tools.told_after_cancel(&own.ctx(), id, &said),
                    Ok(false)
                ) {
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
            }
        });
        Ok(CallOutcome::Background { correlation_id })
    }

    /// A call that went on behind has ended: its result waits in the spool, and its completion queues it for the
    /// execution, which the driver then gives a turn.
    async fn settle_behind(
        &self,
        tc: &TurnCtx<'_>,
        c: &Called,
        ended: Result<Out, JoinError>,
    ) -> Result<Option<(Node, crate::copies::Copied)>> {
        let at = (c.started_ms, c.t0);
        let (mut node, mut completion, extra, copied) = match ended {
            Ok(Out::Inproc(ran)) => {
                let e = self.inproc_end(tc, c, *ran, true).await?;
                // A stop ended it, and settled it: the action says who and how.
                if e.by_cancel {
                    return Ok(None);
                }
                (e.node, e.completion, e.extra, e.copied)
            }
            Ok(Out::Harness(done)) => {
                let (node, _, completion) = self.harness_end(
                    tc,
                    &c.correlation_id,
                    (c.tool.name(), &c.call),
                    at,
                    done,
                    true,
                );
                (node, completion, vec![], Default::default())
            }
            Err(e) => {
                let done = Err(format!("the call's own task ended before it did: {e}"));
                let (node, _, completion) = self.harness_end(
                    tc,
                    &c.correlation_id,
                    (c.tool.name(), &c.call),
                    at,
                    done,
                    true,
                );
                (node, completion, vec![], Default::default())
            }
        };
        // Told to stop, and it could only end by itself: its result says both. The completion below overwrites who.
        let a = tc.kernel.action(&c.correlation_id)?;
        if let (Some(a), Body::ToolResult { content, .. }) = (a, &mut node.body) {
            if let (ActionState::Cancelled, Some(why)) = (a.state, &a.resolution) {
                *content = format!("[{why}; it ended so:]\n{content}");
            }
        }
        // Its label first: whatever happens from here on, no turn reads it without.
        self.label_google(tc.session_id, &node);
        let kept = self.keep_behind(&c.correlation_id, &node, copied.sources());
        completion.result_ref = kept
            .inspect_err(|e| {
                tracing::warn!(error = %format!("{e:#}"), correlation_id = %c.correlation_id,
                    "the result of a call behind its turn could not be kept");
            })
            .ok();
        let accepted = tc.kernel.accept_completion_with(&completion, extra)?;
        Ok(matches!(accepted, Accepted::LateAfterCancel { .. }).then_some((node, copied)))
    }

    /// A call that was told to stop, and could only end by itself, has ended after its conversation was told that nobody
    /// knew: what it said is written there too, once no turn holds the execution. Whether that is done.
    fn told_after_cancel(
        &self,
        tc: &TurnCtx<'_>,
        correlation_id: &str,
        (node, copied): &(Node, crate::copies::Copied),
    ) -> Result<bool> {
        let mut wrote = false;
        let done = tc.kernel.frame(&[tc.execution_id], |k| {
            if k.holds_turn(tc.execution_id) {
                return Ok(false);
            }
            let nodes = tc.store.session_nodes(tc.session_id)?;
            let told = (nodes.iter().rev()).find(|(_, n)| {
                matches!(&n.body, Body::ToolResult { late: true, correlation_id: Some(c), .. } if c == correlation_id)
            });
            match told {
                // The turn that takes the stopped call from the queue finds what it said (`behind_node`).
                None => {
                    let e = k.execution(tc.execution_id)?;
                    Ok(e.is_some_and(|e| e.queued_results.iter().any(|c| c == correlation_id)))
                }
                Some((_, n)) if n.id == node.id => Ok(true),
                Some(_) => {
                    k.stage(&Self::late_records(node, copied)?)?;
                    wrote = true;
                    Ok(true)
                }
            }
        })?;
        if wrote {
            Self::announce_end(tc, node);
            self.queue_content(tc.session_id, std::slice::from_ref(node));
            if let Some(a) = tc.kernel.action(correlation_id)? {
                self.behind_read(&a);
            }
        }
        Ok(done)
    }

    /// Keep a result until a turn takes it, where a job's output is kept: 0600 and synced before the completion that
    /// names it, and removed by the turn that writes its node (or by the spool's sweep).
    fn keep_behind(&self, correlation_id: &str, node: &Node, copies: &[String]) -> Result<String> {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let spool = self
            .spool
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("there is no spool"))?;
        let path = spool.result_path(correlation_id);
        let bytes = serde_json::to_vec(&json!({"node": node, "copies": copies}))?;
        theseus_store::blocking(|| -> Result<()> {
            let mut f = std::fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .mode(0o600)
                .open(&path)?;
            f.write_all(&bytes)?;
            f.sync_all()?;
            Ok(())
        })?;
        Ok(path.to_string_lossy().into_owned())
    }

    /// The late result of a call that went on behind, once its action `a` has settled: what it said, or what is known of
    /// it when it was stopped or a restart cut it.
    pub(super) fn behind_node(
        &self,
        tc: &TurnCtx<'_>,
        a: &Action,
        (tool_use_id, tool): (&str, &str),
    ) -> (Node, crate::copies::Copied) {
        let verified = a.state == ActionState::Cancelled
            && a.cancel == Some(theseus_kernel::CancelState::TerminationVerified);
        // One that a stop ended has said nothing of its own.
        let spool = self.spool.as_ref().filter(|_| !verified);
        if let Some(kept) = spool.and_then(|_| self.kept_behind(a, tool)) {
            let node = Node {
                turn_id: Some(tc.turn_id.into()),
                loop_index: tc.loop_index,
                ..kept.0
            };
            return (node, kept.1);
        }
        let (status, text, meta) = match a.state {
            ActionState::Cancelled if verified => crate::cancel::aborted_result(a),
            ActionState::Cancelled => {
                let mut meta = Value::Null;
                crate::cancel::stopped_meta(&mut meta, ResultStatus::Cancelled, a);
                let why = a.resolution.as_deref().unwrap_or("told to stop");
                let text = format!(
                    "[{why}] It was told to stop while it ran, and had not ended yet: it ends before its next step, or \
                     has done its work by now. Check the current state before relying on either."
                );
                (ResultStatus::Unknown, text, meta)
            }
            ActionState::OutcomeUnknown => cut_by_a_restart(tc, tool, &a.correlation_id),
            state => (
                ResultStatus::Unknown,
                format!(
                    "The call ended ({}), but what it said could not be kept. Check the current state before relying on \
                     it.",
                    state.as_str()
                ),
                Value::Null,
            ),
        };
        let r = ResultNode {
            correlation_id: Some(&a.correlation_id),
            late: true,
            meta,
            ..ResultNode::new(tool_use_id, tool, status, text)
        };
        (self.result_node(tc, r), Default::default())
    }

    /// What a call behind its turn said, as it was kept: its own node, and what it copies.
    pub(super) fn kept_behind(
        &self,
        a: &Action,
        tool: &str,
    ) -> Option<(Node, crate::copies::Copied)> {
        #[derive(serde::Deserialize)]
        struct Kept {
            node: Node,
            copies: Vec<String>,
        }
        let path = self.spool.as_ref()?.result_path(&a.correlation_id);
        let kept: Kept = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
        Some((kept.node, crate::copies::again(tool, kept.copies)))
    }

    /// The records of a late result: its node, by reference where it is one, and its edges.
    pub(super) fn late_records(
        node: &Node,
        copied: &crate::copies::Copied,
    ) -> Result<Vec<NewRecord>> {
        let mut records = vec![super::parts::record(node)?];
        records.extend(crate::copies::edges(&node.id, copied)?);
        Ok(records)
    }

    /// The turn has written the late result of `a`: what waited for it goes.
    ///
    /// A job's output is not this one's to remove: it stays while its wrapper lives (`remove_job_output`).
    pub(super) fn behind_read(&self, a: &Action) {
        let job = (self.registry.get(&a.tool))
            .is_some_and(|t| t.backend() == theseus_tools::Backend::Job);
        if let Some(s) = self.spool.as_ref().filter(|_| !job) {
            let _ = s.remove_result(&s.result_path(&a.correlation_id));
        }
    }
}

/// What is known of a call behind its turn that a restart cut: the question it had put to the owner by then, or that
/// nobody can say how far it came. It is not run again.
fn cut_by_a_restart(
    tc: &TurnCtx<'_>,
    tool: &str,
    correlation_id: &str,
) -> (ResultStatus, String, Value) {
    use crate::config_change::{mcp_attach, vault_keep, vault_use};
    let known = match tool {
        mcp_attach::ATTACH | vault_use::USE | vault_keep::KEEP => {
            crate::config_change::proposed_by_call(tc, correlation_id)
        }
        crate::extend::PROPOSE => crate::extend::proposed_by_call(tc, correlation_id),
        crate::web::request::REQUEST => crate::web::request::again(),
        crate::mcp::restart::RESTART => crate::mcp::restart::again(),
        crate::rsi::pr::PROPOSE => Err(crate::rsi::pr::INTERRUPTED.into()),
        _ => Err(super::resume::INTERRUPTED.into()),
    };
    match known {
        Ok((text, meta)) => (result_status(&meta), text, meta),
        Err(why) => (ResultStatus::Unknown, why, Value::Null),
    }
}

fn result_status(meta: &Value) -> ResultStatus {
    super::result_node::sent(ResultStatus::Ok, meta).0
}

/// A completion's outcome for a result's status.
pub(super) fn outcome_of(status: ResultStatus) -> Outcome {
    match status {
        ResultStatus::Ok => Outcome::Succeeded,
        ResultStatus::Unknown => Outcome::Unknown,
        _ => Outcome::Failed,
    }
}

/// Launch the first wave of a hands group in a task of its own, and wait for it as long as any call is waited for.
pub(super) struct Wave {
    pub core: Arc<Core>,
    pub aws: Arc<crate::aws::Aws>,
    pub planned: crate::aws::hands::start::Planned,
}

impl Wave {
    pub(super) async fn launch(self) {
        let (kernel, store): (&Kernel, &Store) = (&self.core.kernel, &self.core.store);
        let ctx = crate::aws::hands::group::Ctx {
            kernel,
            store,
            aws: &self.aws,
        };
        crate::aws::hands::start::launch_first(&ctx, self.planned).await;
    }
}

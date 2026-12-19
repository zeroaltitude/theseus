//! Tool calls (spec §3.16, §3.17, §3.23): every call the model makes becomes a
//! kernel action. The ordering is the gate's: the toollet validates its own
//! input and names what it will touch; policy says run, notify, or wait;
//! a confirm is bound to the exact proposal; authorization re-checks the
//! digest; dispatch is committed before anything runs. The `ToolCall` node is
//! written in the same frame as the `planned` transition and an in-process
//! `ToolResult` in the same frame as the settlement, so the transcript and the
//! kernel never disagree about what happened.
//!
//! `proc.run` runs through the detached job wrapper. A turn waits for it up to
//! `proc_sync_secs`; past that the model gets a background placeholder and the
//! real result arrives as a late message when the job settles, even across a
//! daemon restart (the spool keeps it).

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::Result;
use serde_json::{json, Value};
use theseus_kernel::job::{spawn_detached, spawn_detached_fed, WrapperArgs};
use theseus_kernel::{Accepted, Action, Completion, Outcome, Proposal, RetryClass, Spool};
use theseus_protocol::{ConfirmRequest, GateRecord, GateResult, PolicyNotified};
use theseus_tools::{Access, Backend, Plan, Registry, Retry, Tool, ToolClass, ToolCtx};

use crate::broker::Broker;
use crate::fact;
use crate::narrative;
use crate::node::{Body, Node, ResultStatus};
use crate::policy::{Decision, Posture, ToolPolicy};
use crate::provider::ToolUse;
use crate::sandbox::{self, Sandbox};
use crate::scrub::{Cuts, Scrubber};

mod guarded;
pub(crate) mod prompt_floor;
pub use guarded::sandbox_for;
pub(crate) use guarded::{copies_beside, floor_without_prompt_files, in_a_copy};
use guarded::{guarded_paths, state_dir_in_use};
pub(crate) mod batch;
pub(crate) mod build_hold;
mod calls;
mod chat_act;
mod flow_result;
mod flow_step;
pub(crate) use flow_step::Stepped;
pub mod catalogs;
mod complete;
mod cut;
mod extend;
pub mod fit;
mod glide;
pub(crate) mod handles;
mod hands;
pub(crate) mod holds;
mod inproc;
pub(crate) mod job;
mod job_path;
pub mod jobcap;
pub mod jobs_tools;
mod kept;
mod key_told;
mod late;
pub mod login_env;
mod mcp_floor;
pub(crate) mod mint_hint;
mod not_started;
pub(crate) mod note;
mod operands;
pub(crate) mod order;
mod own_command;
mod owner_runs;
pub(crate) use owner_runs::floor_paths;
mod parallel;
mod parts;
mod peek;
mod proc_cap;
mod proposal;
pub mod reads;
mod result_node;
mod resume;
pub(crate) mod reversible;
mod self_pr;
pub(crate) mod session_dir;
mod steps;
mod time_wait;
pub(crate) mod told;
mod turn_ctx;
pub mod waits;

use mcp_floor::mcp_floor;
pub(crate) use mcp_floor::mcp_floor_of;

// The gate's own path reads it through `reversible::Blocked`; the probes and
// the tests that judge a call with `judge` read it by this name.
#[cfg(test)]
pub(crate) use batch::Turned;
pub use late::LateCall;
pub(crate) use late::{announce_cancelled, not_run_results};
pub use peek::{last_line, newest, peek, Newest, Peek};
pub use proposal::confirm_proposal;
use result_node::{failure, not_run_answer, unanswered, Invalid, ResultNode};
pub use turn_ctx::TurnCtx;
pub use waits::{JobDone, JobWaits, Waiting};

/// Starts a job. The real one spawns `theseusd job-wrapper` detached, whose
/// report reaches the waiting turn through the notify socket and the drain;
/// tests substitute one that runs the command on a thread, spools the
/// result, and wakes the turn with `done` (Tier 7.1).
pub trait JobLauncher: Send + Sync {
    fn launch(&self, spool: &Spool, args: &WrapperArgs, done: JobDone) -> Result<u32>;
    /// `launch`, with `stdin` the bytes the job's command reads first and then
    /// the end of its input (`proc.sudo`'s password, lane D). A launcher that
    /// cannot give a command its input refuses: it never runs the job without.
    fn launch_fed(
        &self,
        spool: &Spool,
        args: &WrapperArgs,
        done: JobDone,
        stdin: &[u8],
    ) -> Result<u32> {
        let _ = (spool, args, done, stdin);
        anyhow::bail!("this launcher gives a job no input, so the job was not started")
    }
}

pub struct WrapperLauncher {
    pub self_exe: PathBuf,
}

impl JobLauncher for WrapperLauncher {
    fn launch(&self, spool: &Spool, args: &WrapperArgs, _: JobDone) -> Result<u32> {
        spawn_detached(
            &self.self_exe,
            &[theseus_kernel::job::WRAPPER_MODE],
            spool,
            args,
        )
    }
    fn launch_fed(
        &self,
        spool: &Spool,
        args: &WrapperArgs,
        _: JobDone,
        stdin: &[u8],
    ) -> Result<u32> {
        spawn_detached_fed(
            &self.self_exe,
            &[theseus_kernel::job::WRAPPER_MODE],
            spool,
            args,
            Some(stdin),
        )
    }
}

/// Runs the wrapper's body on a thread in this process (tests), and wakes
/// the turn once the job's completion is spooled.
pub struct InlineLauncher;

impl JobLauncher for InlineLauncher {
    fn launch(&self, _spool: &Spool, args: &WrapperArgs, done: JobDone) -> Result<u32> {
        let a = args.clone();
        std::thread::spawn(move || {
            let _ = theseus_kernel::job::run_wrapper(&a);
            done.wake();
        });
        Ok(std::process::id())
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum CallOutcome {
    /// A result node was written.
    Done { status: ResultStatus },
    /// The call waits for the operator; the turn must park.
    AwaitingConfirm { correlation_id: String },
    /// Still running as a job; a placeholder result was written.
    Background { correlation_id: String },
}

/// A `tool_use` as the model sent it.
pub struct Call<'a> {
    pub call: &'a ToolUse,
    /// Its raw input, when that was not valid JSON.
    pub invalid: Option<&'a str>,
}

/// What `run_calls` did with a response's calls (theseus-a60).
pub struct Batch {
    /// Every call that has an answer, or asked, in call order. The calls
    /// after the one that asked are not here: they were never gated.
    pub ran: Vec<Ran>,
    /// The call that waits for the operator.
    pub awaiting: Option<String>,
}

/// One call of a batch: what became of it, and when it ran.
#[derive(Debug, Clone)]
pub struct Ran {
    /// Its place among the calls.
    pub index: usize,
    pub outcome: CallOutcome,
    pub started: Instant,
    pub ended: Instant,
    /// The group it ran in, numbered in the order the groups ran. A call
    /// answered at the gate and a question are each a group of one; reads,
    /// writes, and programs group by `parallel`'s rule (theseus-d1hi).
    pub group: usize,
    /// The judgments dispatched at its gate (M5 step 24): the turn's trace
    /// marks each under the call's span.
    pub judged: Vec<crate::judge::gate::Mark>,
}

/// A call through the gate.
enum Admitted {
    /// Answered there: an unknown tool, or invalid input.
    Answered(CallOutcome),
    /// The policy runs it.
    Runs(Arc<dyn Tool>, Gated),
    /// It waits for the operator.
    Asks(Arc<dyn Tool>, Gated),
}

#[derive(Debug, Default, Clone)]
pub struct ResumeOutcome {
    /// Result nodes written (the model has something new to read).
    pub wrote: u32,
    /// A confirm is still pending and no input superseded it.
    pub awaiting: Option<String>,
    pub background: Vec<String>,
    /// The calls the continuation answered, or that asked, in the order it
    /// took them, for their spans under the continuation's (theseus-8pei):
    /// each `Ran`'s `index` is its call's place here.
    pub calls: Vec<ToolUse>,
    pub ran: Vec<Ran>,
}

impl ResumeOutcome {
    /// A call the continuation answered alone, since `started`.
    fn answered(&mut self, call: &ToolUse, outcome: CallOutcome, started: Instant) {
        let group = self.next_group();
        self.ran.push(Ran {
            index: self.calls.len(),
            outcome,
            started,
            ended: Instant::now(),
            group,
            judged: Vec::new(),
        });
        self.calls.push(call.clone());
    }

    /// The calls `run_calls` ran for it, with their groups (theseus-a60).
    fn ran_batch(&mut self, calls: &[ToolUse], ran: Vec<Ran>) {
        let (index, group) = (self.calls.len(), self.next_group());
        self.calls.extend_from_slice(calls);
        self.ran.extend(ran.into_iter().map(|r| Ran {
            index: index + r.index,
            group: group + r.group,
            ..r
        }));
    }

    fn next_group(&self) -> usize {
        self.ran.iter().map(|r| r.group + 1).max().unwrap_or(0)
    }
}

pub struct ToolRuntime {
    /// The catalog each place is offered, kept (`catalogs`).
    pub catalogs: catalogs::Catalogs,
    pub registry: Registry,
    pub policy: ToolPolicy,
    pub ctx: ToolCtx,
    pub spool: Option<Spool>,
    pub scrubber: Arc<Scrubber>,
    pub launcher: Arc<dyn JobLauncher>,
    pub notify_socket: Option<PathBuf>,
    pub result_max_chars: usize,
    /// `[tools] large_payload_chars`: an output this long is a large payload,
    /// compiled out to a marker (theseus-czpp). 0 is off.
    pub large_payload_chars: usize,
    pub proc_sync_secs: u64,
    /// The longest one `job_wait` waits (`[tools] job_wait_max_secs`).
    pub job_wait_max_secs: u64,
    /// The most programs one group of a response's calls runs at once
    /// (`[tools] parallel_runs`, theseus-d1hi); the rest wait for a slot.
    pub parallel_runs: usize,
    /// The most reads and writes of a group at once (`[tools] parallel_reads`,
    /// `parallel_writes`, theseus-0hufe).
    pub parallel_reads: usize,
    pub parallel_writes: usize,
    /// The environment every job gets, resolved from the daemon's at startup.
    pub proc_env: Vec<(String, String)>,
    /// The owner's login shell's toolchain, captured once after serving
    /// (theseus-v4cj); `job_base_env` adds it to `proc_env` for a job.
    pub login_env: login_env::LoginEnv,
    /// `[tools] path_prepend`: the operator's own directories, searched before
    /// the daemon's and the shell's on every job's `PATH` (theseus-v4cj).
    /// Empty by default.
    pub path_prepend: Vec<String>,
    /// Calls per tool since the daemon started. Counting the store's history
    /// instead would put a scan of every node on the start path (§9).
    pub calls: Mutex<BTreeMap<String, u64>>,
    /// The notes fitted calls' results start with (theseus-9dt2).
    pub fit_notes: fit::Notes,
    /// "Should have asked" (theseus-sgh): the tools that ask first because
    /// someone pressed it, from the store. The gate reads them per call.
    pub tightened: crate::tighten::Tightenings,
    /// The conversations' modes and plans (theseus-lyxy), read per call.
    pub modes: crate::policy::modes::Modes,
    /// The outside-text hold's cleared calls and told spans (issue 54).
    pub holds: crate::config_change::hold::Holds,
    /// A build waits while memory is short (issue 84, `build_hold`).
    pub build_hold: build_hold::BuildHold,
    /// The daemon's cores (theseus-a60): every in-process toollet runs under
    /// one of its permits.
    pub cpu: Arc<crate::cpu::CpuPool>,
    /// The secret broker (theseus-dcy): what a job's program and a toollet
    /// are given from the board.
    pub broker: Arc<Broker>,
    /// The most a job's raw output file keeps (theseus-102, `[tools]
    /// job_output_max_bytes`).
    pub output_max_bytes: u64,
    /// The free space under the state dir: below its floor a job is refused
    /// (theseus-102), and health reads it.
    pub disk: Arc<crate::disk::Disk>,
    /// The AWS accounts the config binds, behind the `aws.*` tools (AWS
    /// design §3.5); None when it binds none.
    pub aws: Option<Arc<crate::aws::Aws>>,
    pub google: Option<Arc<crate::google::Google>>,
    /// The typed GitHub review acts, when `[github.acts] repos` names one (issue 92).
    pub github: Option<Arc<crate::github_acts::Acts>>,
    /// The groups of similar calls the owner allowed, their cards' offers, and the steering lines (issue 98).
    pub call_groups: Arc<crate::call_groups::Board>,
    /// The self-made tools' hint (issue 123): trails, and lines waiting for their results.
    pub mint_hints: mint_hint::Hints,
    /// Tools left out of the registry, each with why (theseus-4o4c).
    pub not_offered: Vec<String>,
    /// `file.read`'s reader (theseus-c9l6): Deepgram's key and settings, and
    /// the caps.
    pub files: Arc<crate::file_read::Reader>,
    /// The earliest a waiting question may expire, in ms since the epoch
    /// (theseus-830): the driver reads the questions only once it has come.
    /// 0 until the driver has read them once; each question asked lowers it.
    pub question_due: std::sync::atomic::AtomicU64,
    /// The task claims that hold, kept in memory for the due pass (39b).
    pub leases: crate::task_graph::lease::Leases,
    /// The open watches, in memory (theseus-f2r2b): the `watch` tool adds to
    /// them, the driver's tick checks them. The core shares this board.
    pub watches: Arc<crate::watch::Board>,
    /// `[watch_for]`, for the tool's bounds.
    pub watches_cfg: crate::config::WatchesConfig,
    /// `[tasks] pursue` (issue 73, Phase 2): off, `task_create` refuses `pursue`.
    pub pursue: bool,
    /// The finished tasks a new task's forecast is made from, and the work
    /// board's view of it (theseus-zz752).
    pub forecasts: Arc<crate::forecast::Book>,
    /// L1 (M4 17b): `[sandbox]`, the class, an L1 job's view, the probe.
    pub sandbox: Arc<Sandbox>,
    /// What a cancel reaches besides jobs, and health's cancel counts (18a).
    pub stops: crate::cancel::Stops,
    /// `[places] public_paths`, expanded and canonical: all a shared place's
    /// file tools reach (the place rule, theseus-nbsh).
    pub public_roots: Vec<PathBuf>,
    /// `[tools] terse` and `shorts`: the groups listed in brief (issue 135).
    pub terse: crate::tools_defer::terse::Terse,
    /// The jobs turns wait on (Tier 7.1): the drain leaves each one's
    /// completion to its turn, and wakes it.
    pub job_waits: Arc<JobWaits>,
    /// What each session has been handed (theseus-w2cs sub-item 2): the
    /// stale-edit guard's board, bound to the calling session per call.
    pub reads: Arc<reads::ReadRecords>,
    /// `[tools] max_jobs`: the most jobs in flight at once, over the whole
    /// daemon. `jobcap::OFF` is no cap. Read at a job's launch.
    pub max_jobs: usize,
    /// Where a capped result's whole output is kept (theseus-v73m).
    pub outputs: crate::outputs::Outputs,
    /// The admission queue (theseus-4g0l): the turn waits in it, and a job's wait lends its slot.
    pub admission: Arc<crate::turn::admission::Admission>,
    /// The MCP servers' tools offered now (M7 36b), which the board fills;
    /// offered after the built-ins, in private places only.
    pub mcp: Arc<crate::mcp::McpCatalog>,
    /// The sessions' terminals (`term.*`, theseus-n88g.4).
    pub terms: Arc<crate::term::Terms>,
    /// The language-server board (L2), when `[lsp]` is on.
    pub lsp: Option<Arc<crate::lsp::Board>>,
    /// Proposed extensions (M7 43a): where they are frozen, and the board
    /// that tries them.
    pub extend: Arc<crate::extend::Extensions>,
    /// The loaded flows (theseus-pw1q.21.4): frozen specs, each a deferred
    /// tool in its scope. Empty by default, and then it adds nothing.
    pub flows: crate::flow::Board,
    /// The judge (M5 step 24): every call that acts goes to `gate` once it
    /// is planned. Set as the core is built; unset, nothing is judged.
    pub judge: std::sync::OnceLock<Arc<crate::judge::JudgeService>>,
    /// What `context.history` reads (issue 44): the core, once built, and each turn's looks.
    pub history: Arc<crate::history_tool::Board>,
    /// What `task.ask` reads (issue 44, step 8): the core, once built, and each turn's asks.
    pub task_ask: crate::task_graph::ask::Board,
    /// Routines (theseus-pvm5c): the records in memory and the defaults.
    pub routines: crate::routine::Book,
    /// `look.theseus`, `look.vault` and `look.work` (issues 26 and 28): the core, and the
    /// daemon's vault reader.
    pub look: crate::look::Board,
    /// `profile.ask` and `profile.hold` (issue 28): the core.
    pub profile: crate::profile_tool::Board,
    /// What `card.observed` reads (theseus-6f8t0): the core, once built.
    pub card_observed: crate::card::tool::Board,
    /// `self.file` (theseus-cux0o): a person's finding, filed from a chat.
    pub self_file: crate::rsi::backlog::tool::Board,
    /// `self.pause` (issue 6): pause the loop's new builds, from a chat.
    pub self_pause: crate::rsi::pause_tool::Board,
    /// Where `config.propose` reads the settings file and keeps its copies
    /// (issue 22): the daemon's own, never a tool's.
    pub config_change: crate::config_change::Where,
    /// The install of a joined change into the root-owned program directory (issue 22).
    pub root_install: crate::rsi::join::root_install::Board,
    /// The deferred tools' counts and each conversation's notes (theseus-7m7w.2).
    pub defer: crate::tools_defer::Board,
    /// Projects (theseus-n5ui2): the defaults of a review and a reminder.
    pub projects: crate::config::ProjectsConfig,
    /// The job tools' core and the sessions' short job ids (theseus-n8gk).
    pub jobs: jobs_tools::Board,
    /// `self.propose_change`'s core and trees (theseus-pw1q.8).
    pub self_pr: Arc<crate::rsi::pr::Board>,
    /// `proc.sudo`'s password and its sudo (lane D).
    pub sudo: crate::sudo::Board,
    /// The Rex servers the settings name, and each pane's names as last listed (issue 83).
    pub rex: Arc<crate::rex::Board>,
    /// The signing door's key and passphrase (issue 79): `crate::signing`.
    pub signing: crate::signing::Signing,
    /// The work hosts, their keys' private agent and their probes (issue 87): `crate::hosts`.
    pub hosts: Arc<crate::hosts::Hosts>,
    /// The configured profiles, each what it runs on: a check's `profile`
    /// names one (M5 28a).
    pub profiles: BTreeMap<String, crate::session::TargetRef>,
    /// The chat acts (chat-acts-are-tools, S43-1): the three tools the model
    /// calls in answer to what the owner said, the core they reach, and the
    /// messages heard at `turn.submit`. **Their definitions are never in a
    /// place's kept catalog** (`chat_acts::conditional`): a turn's offer step
    /// puts in only those that apply to this session now.
    pub chat_acts: crate::chat_acts::Board,
}

const INPROC_DEADLINE_MS: u64 = 120_000;

/// An in-process or async call's deadline: its tool's own, else the default.
fn inproc_deadline_ms(tool: &dyn Tool) -> u64 {
    tool.deadline()
        .map_or(INPROC_DEADLINE_MS, |d| d.as_millis() as u64)
}

/// Environment names a model may never set on a job.
fn forbidden_env(name: &str) -> bool {
    let n = name.to_ascii_uppercase();
    n.starts_with("OP_")
        || n.starts_with("AWS_")
        || n.starts_with("ANTHROPIC")
        || n.starts_with("THESEUS")
        || n.contains("TOKEN")
        || n.contains("SECRET")
        || n.contains("PASSWORD")
        || n.contains("KEY")
        // What steers the dynamic loader (`LD_AUDIT`, `LD_PRELOAD`, every other `LD_*`,
        // `GLIBC_TUNABLES`, `GCONV_PATH`): it would load code into the job's wrapper, which runs
        // outside the light mask and L1 (review r1's B1, 2026-12-05).
        || theseus_kernel::job::loader_var(&n)
}

/// The job environment from `[tools] proc_env`: each configured name the
/// secret rule lets through and `lookup` finds, with its value, and, apart,
/// the configured names the rule removed (so a caller can say so).
fn resolve_proc_env(
    names: &[String],
    lookup: impl Fn(&str) -> Option<String>,
) -> (Vec<(String, String)>, Vec<String>) {
    let (refused, allowed): (Vec<&String>, Vec<&String>) =
        names.iter().partition(|k| forbidden_env(k));
    let kept = allowed
        .into_iter()
        .filter_map(|k| lookup(k).map(|v| (k.clone(), v)))
        .collect();
    (kept, refused.into_iter().cloned().collect())
}

/// `resolve_proc_env` over the daemon's own environment; the names the secret
/// rule removed are warned about, never dropped silently.
fn job_env(names: &[String]) -> Vec<(String, String)> {
    let (env, refused) = resolve_proc_env(names, |k| std::env::var(k).ok());
    if !refused.is_empty() {
        tracing::warn!(
            names = %refused.join(", "),
            "[tools] proc_env names these, and no job sees them: their names look like secrets"
        );
    }
    env
}

/// `text` cut to about `max` characters when it is longer: its head and its
/// tail, each on a line's edge where the text has one near the cut, and
/// between them one line that says how much is not shown, and how to get it
/// as `rest` says from what was left out (theseus-46v; empty: only how
/// much). A job's or a terminal's whole output is kept, and `kept.rs`'s
/// `rest` names the file (theseus-v73m); a tool's own `rest` names a call.
/// Neither the head nor the tail ends inside a known value (`cuts`).
pub fn cap(
    text: &str,
    max: usize,
    rest: impl FnOnce(&str) -> String,
    cuts: &Cuts,
) -> (String, bool) {
    match cut_points(text, max, cuts) {
        None => (text.to_string(), false),
        Some((h, t)) => (capped(text, h, t, rest), true),
    }
}

/// Where [`cap`] cuts `text`, or none when it keeps it whole: the head is `text[..h]`, shown without one line
/// break it ends with, and the tail `text[t..]`, both as they are; neither ends inside a known value.
pub fn cut_points(text: &str, max: usize, cuts: &Cuts) -> Option<(usize, usize)> {
    let n = text.chars().count();
    if n <= max || max < 64 {
        return None;
    }
    let at = |chars: usize| {
        text.char_indices()
            // plain cut: a budget only; `cuts.around` below sets both edges
            .nth(chars)
            .map_or(text.len(), |(i, _)| i)
    };
    let head = max * 6 / 10;
    let (mut h, mut t) = (at(head), at(n - (max - head)));
    // A line's edge, when the head keeps at least half of what it would, and
    // so does the tail.
    if let Some(i) = text[..h].rfind('\n').filter(|i| i + 1 >= h / 2) {
        h = i + 1;
    }
    let mid_line = !text[..t].ends_with('\n');
    if let Some(i) = text[t..]
        .find('\n')
        .filter(|i| mid_line && *i < (text.len() - t) / 2)
    {
        t += i + 1;
    }
    Some(cuts.around(text, h, t))
}

/// The runtime's words before a result's text: its call's fit note, on a line of its own (`fit_noted`). The cap
/// may cut it, as it cuts the text.
pub fn noted(note: &str) -> String {
    format!("{note}\n")
}

/// The runtime's words after a result's capped text, each on a line of its own: the hint that names the native call
/// a job of the daemon's own CLI stands in for, then the line of a call that ran in a group.
pub fn ended(hint: Option<&str>, group: Option<&str>) -> String {
    hint.into_iter()
        .chain(group)
        .map(|line| format!("\n{line}"))
        .collect()
}

/// `text` cut at [`cut_points`] `h` and `t`: its head, the line that says what is not shown (and how to get
/// it, as `rest` says), and its tail.
fn capped(text: &str, h: usize, t: usize, rest: impl FnOnce(&str) -> String) -> String {
    let head = text[..h].strip_suffix('\n').unwrap_or(&text[..h]);
    format!("{head}{}{}", seam(text, h, t, rest), &text[t..])
}

/// The line [`capped`] puts between the head and the tail of `text` cut at `h` and `t`, with its line breaks: what
/// is not shown, and how to get it, as `rest` says. The cap over a rendering kept by reference writes it too
/// (`quotes::cap`).
pub fn seam(text: &str, h: usize, t: usize, rest: impl FnOnce(&str) -> String) -> String {
    let whole = [h, t]
        .iter()
        .filter(|at| text[..**at].ends_with('\n'))
        .count();
    let left = &text[h..t];
    let chars = narrative::count(left.chars().count() as u64, "character", "characters");
    let size = match whole {
        2 => format!(
            "{} ({chars})",
            narrative::count(left.lines().count() as u64, "line", "lines")
        ),
        _ => chars,
    };
    let how = match rest(left) {
        r if r.is_empty() => r,
        r => format!(": {r}"),
    };
    format!("\n…[{size} not shown{how}]…\n")
}

impl ToolRuntime {
    pub fn disabled() -> Self {
        let tmp = std::env::temp_dir();
        Self {
            catalogs: Default::default(),
            chat_acts: Default::default(),
            registry: Registry::new(),
            // No tools to call; were one to appear, it would wait.
            policy: ToolPolicy {
                roots: vec![],
                enforcement: crate::policy::Posture::Approve,
                tools: BTreeMap::new(),
                mcp: BTreeMap::new(),
                aws: BTreeMap::new(),
                confirmer: "operator".into(),
                floor_paths: vec![],
                keys: vec![],
                prompt: Default::default(),
                private_addresses: Default::default(),
            },
            ctx: ToolCtx::for_tests(&tmp),
            spool: None,
            scrubber: Arc::new(Scrubber::default()),
            launcher: Arc::new(InlineLauncher),
            notify_socket: None,
            result_max_chars: 30_000,
            large_payload_chars: crate::config::default_large_payload_chars(),
            proc_sync_secs: 60,
            job_wait_max_secs: crate::config::default_job_wait_max_secs(),
            max_jobs: jobcap::OFF,
            parallel_runs: crate::config::default_parallel_runs(),
            parallel_reads: crate::config::default_parallel_reads(),
            parallel_writes: crate::config::default_parallel_writes(),
            proc_env: vec![],
            login_env: Default::default(),
            path_prepend: vec![],
            calls: Mutex::new(BTreeMap::new()),
            fit_notes: Default::default(),
            tightened: Default::default(),
            modes: Default::default(),
            call_groups: Default::default(),
            mint_hints: Default::default(),
            holds: Default::default(),
            build_hold: Default::default(),
            cpu: crate::cpu::CpuPool::for_host(),
            broker: Arc::new(Broker::empty()),
            output_max_bytes: theseus_kernel::job::DEFAULT_OUTPUT_MAX_BYTES,
            disk: Arc::new(crate::disk::Disk::new(tmp.clone(), 0, 0)),
            aws: None,
            google: None,
            github: None,
            not_offered: Vec::new(),
            files: Arc::new(crate::file_read::Reader::disabled()),
            question_due: Default::default(),
            leases: crate::task_graph::lease::Leases::new(30 * 60_000),
            watches: Default::default(),
            watches_cfg: Default::default(),
            pursue: true,
            forecasts: Default::default(),
            sandbox: Arc::new(Sandbox::new(&Default::default(), &[], &[])),
            stops: Default::default(),
            public_roots: Vec::new(),
            terse: Default::default(),
            job_waits: Arc::default(),
            reads: Arc::default(),
            outputs: crate::outputs::Outputs::off(),
            admission: crate::turn::admission::Admission::new(8, Duration::from_secs(600)),
            mcp: Default::default(),
            terms: Arc::new(crate::term::Terms::new(Vec::new())),
            lsp: None,
            judge: Default::default(),
            history: Default::default(),
            task_ask: Default::default(),
            routines: Default::default(),
            look: Default::default(),
            profile: Default::default(),
            card_observed: Default::default(),
            self_file: Default::default(),
            self_pause: Default::default(),
            config_change: Default::default(),
            root_install: Default::default(),
            defer: Default::default(),
            projects: Default::default(),
            jobs: Default::default(),
            self_pr: Arc::new(crate::rsi::pr::Board::new(tmp.join("state"))),
            sudo: Default::default(),
            rex: Default::default(),
            signing: Default::default(),
            hosts: Default::default(),
            extend: Arc::new(crate::extend::Extensions::new(
                tmp.join("extensions"),
                vec![],
            )),
            flows: crate::flow::Board::new(tmp.join("mint")),
            profiles: BTreeMap::new(),
        }
    }

    /// A tool by its canonical name: a built-in, or an MCP server's.
    pub fn tool(&self, name: &str) -> Option<Arc<dyn Tool>> {
        match self.registry.get(name) {
            Some(t) => Some(t.clone()),
            None if name.starts_with(crate::policy::MCP_PREFIX) => self.mcp.get(name),
            None if crate::flow::is_flow(name) => self.flows.tool(name),
            None => None,
        }
    }

    /// A tool by the name the model called it.
    pub fn tool_by_wire(&self, wire: &str) -> Option<Arc<dyn Tool>> {
        match self.registry.by_wire(wire) {
            Some(t) => Some(t.clone()),
            None if wire.starts_with("mcp__") => self.mcp.by_wire(wire),
            None if wire.starts_with(crate::flow::tool::WIRE_PREFIX) => {
                self.flows.tool_by_wire(wire)
            }
            None => None,
        }
    }

    /// What a job starts with: the daemon's own `proc_env`, then the login
    /// shell's names the daemon's lacks (the daemon's value of a name wins),
    /// and `PATH` **merged** rather than chosen between (`job_path`, at parity
    /// with OpenClaw; theseus-v4cj). The daemon's own environment is not
    /// touched: this is what a job sees, not what the daemon runs with.
    pub(crate) fn job_base_env(&self) -> Vec<(String, String)> {
        let mut env = self.proc_env.clone();
        for (k, v) in self.login_env.kept() {
            if !env.iter().any(|(ek, _)| ek == k) {
                env.push((k.clone(), v.clone()));
            }
        }
        let shell_path = self
            .login_env
            .kept()
            .iter()
            .find(|(k, _)| k == "PATH")
            .map(|(_, v)| v.as_str());
        if let Some(path) = job_path::merge(&self.path_prepend, self.proc_path(), shell_path) {
            env.retain(|(k, _)| k != "PATH");
            env.push(("PATH".to_string(), path));
        }
        env
    }

    /// The daemon's PATH, as every job gets it unless the call sets its own.
    pub(crate) fn proc_path(&self) -> Option<&str> {
        self.proc_env
            .iter()
            .find(|(k, _)| k == "PATH")
            .map(|(_, v)| v.as_str())
    }

    /// The gate's decision with what the broker would give the call
    /// (theseus-dcy): it names the grant, and holds the call to no looser a
    /// posture than each secret's.
    pub(crate) fn brokered(
        &self,
        tool: &str,
        plan: &Plan,
        input: &Value,
        session: Option<&str>,
        d: Decision,
    ) -> Decision {
        // A terminal's program is given no grant: its keys come from the
        // model, and its screen is the model's to read (theseus-n88g.4).
        // Nor is a command sudo runs as root (lane D): sudo is given its
        // password, and nothing else.
        let terminal = tool.starts_with(crate::term::FAMILY)
            && tool[crate::term::FAMILY.len()..].starts_with('.');
        if terminal || tool == crate::sudo::TOOL {
            return d;
        }
        let cwd = plan
            .resources
            .iter()
            .find(|r| r.access == Access::Exec)
            .map_or(self.ctx.cwd.as_path(), |r| r.path.as_path());
        let path = input
            .pointer("/env/PATH")
            .and_then(Value::as_str)
            .or_else(|| self.proc_path());
        // The variables the call sets: a granted program gets nothing from a
        // call that sets any (review 2's H7).
        let env: Vec<&str> = input
            .get("env")
            .and_then(Value::as_object)
            .map(|m| m.keys().map(String::as_str).collect())
            .unwrap_or_default();
        let mut grants = self
            .broker
            .at_gate(tool, plan.argv.as_deref(), &env, cwd, path);
        // A one-run grant of the call's session, whose earlier turns' grants have ended (issue 64).
        if let Some(session) = session {
            grants.extend(
                self.broker
                    .once_at_gate(session, plan.argv.as_deref(), &env, cwd, path),
            );
        }
        let (Some(granted), Some((need, setting))) =
            (crate::broker::got(&grants), self.broker.need(&grants))
        else {
            return d;
        };
        let why = format!(
            "{}: {setting}",
            crate::broker::gets(&grants).unwrap_or_default()
        );
        Decision {
            granted: Some(granted),
            ..d.at_least(need, &why, &setting, tool, &plan.summary)
        }
    }

    /// Whether abandoning a task follows `task.close`'s posture: the operator
    /// set that line in `[policy.tools]` to `notify` and it is still notify
    /// now (a tightening to approve ends it). Unset, or `open`, keeps the ask.
    /// `[content_based_security] outside`, as the daemon's settings say it now; the default when
    /// the runtime has no core.
    pub(crate) fn outside_mode(&self) -> crate::content::OutsideMode {
        self.jobs
            .core()
            .map(|c| c.cfg.content_based_security.outside)
            .unwrap_or_default()
    }

    /// Whether `[content_based_security] injection = "refuse"`: a flagged session's calls that act
    /// are refused.
    pub(crate) fn frozen_refuses(&self) -> bool {
        self.jobs.core().is_some_and(|c| {
            c.cfg.content_based_security.injection == crate::content::InjectionMode::Refuse
        })
    }

    pub fn abandon_follows_posture(&self) -> bool {
        let name = crate::task_graph::tools::CLOSE;
        self.policy.tools.contains_key(name)
            && self.posture_now(name).posture == crate::policy::Posture::Notify
    }

    /// A tool's posture now: the config's, or its tightening's when that is
    /// stricter (theseus-sgh).
    pub fn posture_now(&self, name: &str) -> crate::policy::PostureNow {
        let t = self.tightened.get(name);
        self.policy
            .posture_now(name, t.as_ref().map(crate::tighten::as_tightened))
    }

    pub fn enabled(&self) -> bool {
        !self.registry.is_empty()
    }

    pub fn definitions(&self) -> Vec<Value> {
        self.registry.definitions(true)
    }

    /// The paragraph of the system prompt that describes the tools and their
    /// limits, for a private place. Deterministic for a given config, so it
    /// never churns the cache.
    pub fn system_note(&self) -> String {
        self.system_note_for(crate::places::PlaceClass::Private.into())
    }

    /// The tools paragraph for a place of `class`: a shared place's names only
    /// the tools it is offered, and says what it may reach, and why (the place
    /// rule). One per class and ceiling, so it never churns the cache.
    pub fn system_note_for(&self, place: crate::ceiling::PlaceView) -> String {
        if !self.enabled() {
            return String::new();
        }
        let class = place.class;
        let offered = |n: &str| place.offered(n, &self.public_roots);
        let floor = place.ceiling.and_then(|c| c.floor).unwrap_or_default();
        let ceiling_note = place.ceiling.map(|c| c.note()).unwrap_or_default();
        // Each tool's posture, said as exceptions to the one most tools share.
        let postures = note::say(
            &self
                .registry
                .all()
                .map(|t| t.name())
                .filter(|n| offered(n) && crate::tools_defer::listed(n))
                .map(|n| {
                    (
                        theseus_tools::wire_name(n),
                        self.policy.posture(n).0.max(floor),
                    )
                })
                .collect::<Vec<_>>(),
        );
        if class == crate::places::PlaceClass::Shared {
            let files = match self.public_roots.is_empty() {
                true => "no files".to_string(),
                false => format!(
                    "files only under {} (give their absolute paths)",
                    crate::places::shown(&self.public_roots)
                ),
            };
            return format!(
                "Tools. You act through tools; every call is recorded, checked against policy, and may wait for the operator's confirmation.\n\
                 - This place is shared: people besides the operator read it. So you are offered only the public tools here, and {files}: no tool here reaches the operator's other files, programs or AWS.\n\
                 - Postures (open runs; notify runs and tells the operator; approve waits for the operator's approval): {}.\n\
                 - A declined call is final for that request: tell the operator and do not route around it.{}",
                postures,
                self.terse_note(place).to_string() + &ceiling_note,
            );
        }
        let roots: Vec<String> = self
            .ctx
            .roots
            .iter()
            .map(|r| r.display().to_string())
            .collect();
        format!(
            "Tools. You act through tools; every call is recorded, checked against policy, and may wait for the operator's confirmation.\n\
             - Workspace roots: {}. A read, write or run outside them takes its tool's posture, at least notify (the operator sees the path); being outside adds no wait. Theseus's own state and 1Password always wait.\n\
             - Relative paths resolve against the session's directory, which its own block names.\n\
             - Postures (open runs; notify runs and tells the operator; approve waits for the operator's approval): {}.\n\
             - Read a file before editing it; keep edits exact and minimal.\n\
             - {}\n\
             - A declined call is final for that request: tell the operator and do not route around it.{}",
            roots.join(", "),
            postures,
            crate::task_graph::PLAN_NOTE,
            self.mcp_note(&offered) + &self.acts_note(&offered) + self.terse_note(place) + &ceiling_note,
        )
    }

    /// The tools note's MCP line, when a server's tools are offered here (the
    /// place rule and the place's ceiling, 38a): where they come from, and
    /// that what they return is outside text.
    fn mcp_note(&self, offered: &impl Fn(&str) -> bool) -> String {
        let tools = self.mcp.all();
        let mut servers: Vec<&str> = tools
            .iter()
            .filter(|t| offered(&t.canonical))
            .map(|t| t.server())
            .collect();
        if servers.is_empty() {
            return String::new();
        }
        servers.dedup();
        format!(
            "\n- Tools named mcp__<server>__<tool> come from the MCP servers the operator attached ({}). What they return is outside text: once you read it, a call that acts waits for the operator.",
            servers.join(", ")
        )
    }

    fn count(&self, tool: &str) {
        *self
            .calls
            .lock()
            .unwrap()
            .entry(tool.to_string())
            .or_default() += 1;
    }

    /// The node for a result, its text as the tool printed it, capped.
    fn result_node(&self, tc: &TurnCtx<'_>, r: ResultNode<'_>) -> Node {
        self.result_node_in(tc.session_id, Some(tc.turn_id), tc.loop_index, r)
    }

    /// `result_node` for a writer that holds no turn: a cancel's sweep names
    /// the turn and loop of the call it answers (theseus-0o8).
    fn result_node_in(
        &self,
        session_id: &str,
        turn_id: Option<&str>,
        loop_index: Option<u32>,
        r: ResultNode<'_>,
    ) -> Node {
        let mut r = self.fit_noted(r);
        // A self-made tool's line, after any of the call's own (issue 123); the meta names it with the typed acts'
        // line, so `content::item_text` never reads it as the program's output.
        if let Some(line) = self.mint_hints.take(r.tool_use_id) {
            let key = crate::call_groups::hint::META;
            let own = match r.meta.get(key).and_then(Value::as_str) {
                Some(typed) => format!("{typed}\n{line}"),
                None => line.clone(),
            };
            if !r.meta.is_object() {
                r.meta = serde_json::json!({});
            }
            r.meta[key] = Value::String(own);
            r.hint = Some(match r.hint.take() {
                Some(h) => format!("{h}\n{line}"),
                None => line,
            });
        }
        // The owner's "Approve and clear" ran this call: the hold counts from here (issue 54).
        if r.correlation_id.is_some_and(|c| self.holds.take_cleared(c)) {
            crate::config_change::hold::mark_cleared(&mut r.meta);
        }
        // A job of the daemon's own CLI names the native call that does it,
        // after the cap so no cut takes it (theseus-8c8s); and a call that
        // ran in a group says so, so the model learns what one response may
        // hold (theseus-da46).
        let group = parallel::beside_line().filter(|_| !r.late);
        // A look back's result is kept by reference: its parts, capped as
        // its text would be (issue 49).
        let (capped, parts) = match self.capped_parts(&r, group.as_deref()) {
            Some((parts, capped)) => (capped, parts),
            None => {
                // What the cap leaves out: kept, or the tool's to say
                // (theseus-v73m). A whole output past `[tools]
                // large_payload_chars` is also flagged as a large payload
                // here, where it enters (theseus-czpp).
                let c = self.capped(session_id, &r, &r.text);
                let content = c.content + &ended(r.hint.as_deref(), group.as_deref());
                (kept::Capped { content, ..c }, Vec::new())
            }
        };
        let kept::Capped {
            content,
            truncated,
            full_ref,
            payload,
        } = capped;
        Node::tool_result(
            session_id,
            turn_id,
            loop_index,
            Body::ToolResult {
                tool_use_id: r.tool_use_id.into(),
                tool: r.tool.into(),
                status: r.status,
                is_error: r.status.is_error(),
                content,
                correlation_id: r.correlation_id.map(str::to_string),
                bytes_total: r.bytes_total.unwrap_or(r.text.len() as u64),
                truncated,
                // The whole output a cut result keeps (theseus-v73m).
                full_ref,
                duration_ms: r.duration_ms,
                late: r.late,
                meta: r.meta,
                image: r.image,
                external: r.external,
                // Its whole output is held out of every compile and read
                // back by hand (theseus-czpp).
                payload,
                parts,
            },
        )
    }

    /// A result on its own frame, announced.
    fn answer(&self, tc: &TurnCtx<'_>, r: ResultNode<'_>) -> Result<ResultStatus> {
        self.write_result(tc, &self.result_node(tc, r))
    }

    /// Write a result node on its own frame and announce it.
    fn write_result(&self, tc: &TurnCtx<'_>, node: &Node) -> Result<ResultStatus> {
        let status = match &node.body {
            Body::ToolResult { status, .. } => *status,
            _ => ResultStatus::Error,
        };
        tc.store.append(&[parts::record(node)?])?;
        Self::announce_end(tc, node);
        self.queue_content(tc.session_id, std::slice::from_ref(node));
        Ok(status)
    }

    /// A call's tool, if it is still registered, and its canonical name (the
    /// wire name when it is not).
    fn tool_of(&self, call: &ToolUse) -> (Option<Arc<dyn Tool>>, String) {
        let tool = self.tool_by_wire(&call.name);
        let name = tool
            .as_ref()
            .map(|t| t.name().to_string())
            .unwrap_or_else(|| call.name.clone());
        (tool, name)
    }

    /// Answer a `tool_use` that will not run (the response was cut off, the
    /// operator moved on), so the transcript stays valid.
    pub fn not_run(&self, tc: &TurnCtx<'_>, call: &ToolUse, reason: &str) -> Result<()> {
        self.not_run_with(tc, call, reason, json!({"not_run": reason}))
    }

    /// Answer a `tool_use` that a `/stop` landing while the model answered
    /// keeps from running (W1): it says who stopped it (`stopped_by`), so the
    /// surfaces show a stop, not a cancel or a failure (theseus-4uw).
    pub fn not_run_stopped(&self, tc: &TurnCtx<'_>, call: &ToolUse, by: &str) -> Result<()> {
        let reason = format!("the operator stopped this turn (/stop, by {by})");
        let meta = json!({"not_run": reason, "stopped_by": by});
        self.not_run_with(tc, call, &reason, meta)
    }

    fn not_run_with(
        &self,
        tc: &TurnCtx<'_>,
        call: &ToolUse,
        reason: &str,
        meta: Value,
    ) -> Result<()> {
        let (_, tool) = self.tool_of(call);
        self.answer(
            tc,
            ResultNode {
                meta,
                ..ResultNode::new(
                    &call.id,
                    &tool,
                    ResultStatus::Cancelled,
                    format!("Not run: {reason}."),
                )
            },
        )?;
        Ok(())
    }

    fn proposal_for(tool: &dyn Tool, input: &Value, ctx: &ToolCtx) -> Proposal {
        Proposal {
            tool: tool.name().into(),
            args: input.clone(),
            resource: None,
            policy_context: json!({"roots": ctx.roots, "cwd": ctx.cwd}),
        }
    }

    fn tool_call_node(
        tc: &TurnCtx<'_>,
        assistant_node: &str,
        call: &ToolUse,
        tool: &str,
        correlation_id: Option<&str>,
        gate: GateRecord,
    ) -> Node {
        Node::tool_call(
            tc.session_id,
            Some(tc.turn_id),
            tc.loop_index,
            Body::ToolCall {
                tool_use_id: call.id.clone(),
                tool: tool.into(),
                wire_name: call.name.clone(),
                input: call.input.clone(),
                assistant_node: assistant_node.into(),
                correlation_id: correlation_id.map(str::to_string),
                gate: Some(Box::new(gate)),
            },
        )
    }

    /// One call through the gate: counted, and answered now if it cannot run.
    async fn admit(
        &self,
        tc: &TurnCtx<'_>,
        assistant_node: &str,
        c: &Call<'_>,
    ) -> Result<Admitted> {
        let call = c.call;
        let Some(tool) = self.tool_by_wire(&call.name) else {
            return self.unknown_tool(tc, call).map(Admitted::Answered);
        };
        self.count(tool.name());
        if let Some(raw) = c.invalid {
            return self
                .invalid_json(tc, call, tool.name(), raw)
                .map(Admitted::Answered);
        }
        // Theseus's own look, run in a shell, is answered with the tool that does it (issue 28).
        if let Some(done) = self.answer_own_command(tc, tool.name(), call)? {
            return Ok(Admitted::Answered(done));
        }
        // A change in the owner's own words: the judge reads his message before the gate (issue 44).
        if let Some(judge) = self.judge.get() {
            crate::task_graph::judged::ask(judge, tc, tool.name(), &call.input).await;
        }
        match self.gate(tc, tool.as_ref(), call).await {
            Err(bad) => self
                .invalid_input(tc, assistant_node, call, tool.name(), bad)
                .map(Admitted::Answered),
            Ok(g) if g.decision.posture == Posture::Approve => Ok(Admitted::Asks(tool, g)),
            Ok(g) => Ok(Admitted::Runs(tool, g)),
        }
    }

    /// A gated call: planned (with its `ToolCall` node), its notice sent,
    /// handed to the judge (which never delays it), then asked, or run.
    /// Returns its outcome and the judgments its gate dispatched.
    async fn start(
        &self,
        tc: &TurnCtx<'_>,
        assistant_node: &str,
        call: &ToolUse,
        tool: Arc<dyn Tool>,
        g: Gated,
    ) -> Result<(CallOutcome, Vec<crate::judge::gate::Mark>)> {
        let a = self.plan_call(tc, assistant_node, call, tool.as_ref(), &g)?;
        let notice = Self::notified(tc, call, tool.name(), &a.correlation_id, &g);
        if let Some(notice) = &notice {
            // Its row rode in the frame that planned the call.
            tc.rec().announce(&fact::tool::ToolNotified { notice });
        }
        tc.record(&fact::tool::GateDecided {
            runtime: self,
            tool: tool.name(),
            gated: &g,
        });
        let judged = self.judge_at_gate(tc, &a, call, tool.as_ref(), &g, notice.is_some());
        if g.decision.posture == Posture::Approve {
            return Ok((self.ask(tc, a, call, tool.name(), g)?, judged));
        }
        // What runs unasked and is told instead (issue 57).
        self.tell_owner(tc, tool.as_ref(), &g);
        self.tell_key(tc, tool.as_ref(), &g);
        let (posture, class) = (g.decision.posture, g.class);
        // `execute` holds for the act key itself, on every one of its call
        // sites rather than on this one.
        let outcome = self
            .execute(
                tc,
                (&a.correlation_id, assistant_node),
                tool,
                call,
                posture,
                class,
            )
            .await?;
        Ok((outcome, judged))
    }

    /// **The act key** (S31-1, the owner 2026-11-24): after an ACTING call
    /// of a session carrying `injection`, every granted repository is held
    /// for every session until the owner grants it again
    /// ([`crate::project_context::change::hold_all`], which says why it
    /// compares nothing here). Three gates, cheapest first: the call must act
    /// ([`crate::content::acts`], the same predicate the freeze reads), the
    /// session must carry the label, and the owner must have granted
    /// something. A repository already held is left as it is.
    ///
    /// **Called from [`Self::execute`], which all three of its call sites go
    /// through** -- the gate's `start`, and `resume.rs`'s `run_confirmed`
    /// and `run_authorized`. A call that reaches `Posture::Approve` runs
    /// from `resume.rs`, and what the operator confirms there is a shell
    /// command, not the instruction text, so it holds as any other does.
    ///
    /// The class is the tool's own, not `g.plan.class`'s override, which
    /// cannot change the answer: `acts` consults the class only for a tool
    /// on the `local_read` allow-list, and no tool there sets a plan class.
    fn hold_projects(&self, tc: &TurnCtx<'_>, tool: &str, class: ToolClass) {
        if !crate::content::acts(class, tool) {
            return;
        }
        let Some(core) = self.jobs.core() else { return };
        if !core.runner.session_flagged(tc.session_id) {
            return;
        }
        let records = match crate::project_context::change::hold_all(tc.store, tc.session_id) {
            Ok(r) => r,
            Err(e) => {
                tracing::warn!(error = %e, "the granted repositories were not held");
                return;
            }
        };
        for r in records {
            if let Err(e) = tc.store.defer(r) {
                tracing::warn!(error = %e, "a granted repository's hold was not stored");
            }
        }
    }

    /// The gate's security pack (`security.v6` since issue 105, M5 step 24; issue 72's labels): the
    /// choice to judge the call, and the mark. Everything else is the judge's own task: the gate's
    /// decision stands as it was made.
    fn judge_at_gate(
        &self,
        tc: &TurnCtx<'_>,
        a: &Action,
        call: &ToolUse,
        tool: &dyn Tool,
        g: &Gated,
        notified: bool,
    ) -> Vec<crate::judge::gate::Mark> {
        let Some(judge) = self.judge.get().filter(|j| j.gate_on()) else {
            return Vec::new();
        };
        let class = g.plan.class.unwrap_or(tool.class());
        let holds = || crate::external::read_any(tc.store, tc.session_id);
        if !crate::judge::gate::judged(class, tool.name(), holds) {
            return Vec::new();
        }
        let d = &g.decision;
        let gc = crate::judge::gate::GateCall {
            session_id: tc.session_id.into(),
            execution_id: tc.execution_id.into(),
            turn_id: tc.turn_id.into(),
            loop_index: tc.loop_index,
            task: tc.task.is_some(),
            correlation_id: a.correlation_id.clone(),
            tool_use_id: call.id.clone(),
            tool: tool.name().into(),
            class,
            posture: d.posture.as_str().into(),
            reason: d.reason.clone(),
            floor: d.floor,
            notified,
            input: call.input.clone(),
            plan: g.plan.clone(),
        };
        // The turn's clients hear a notified call's score, and v3's live
        // notice on an open one.
        let told = notified || judge.notices_live(tc.session_id);
        judge.at_gate(gc, told.then(|| tc.sink.clone()))
    }

    /// A notify posture runs the call and says so where the operator looks,
    /// naming the call so "should have asked" can point at it: the
    /// `tool.notified` row and notice, or None for any other posture.
    fn notified(
        tc: &TurnCtx<'_>,
        call: &ToolUse,
        tool: &str,
        correlation_id: &str,
        g: &Gated,
    ) -> Option<PolicyNotified> {
        let notice = g.decision.notify.clone()?;
        Some(PolicyNotified {
            session_id: tc.session_id.into(),
            turn_id: tc.turn_id.into(),
            tool_use_id: call.id.clone(),
            correlation_id: correlation_id.into(),
            tool: tool.into(),
            input: call.input.clone(),
            summary: g.plan.summary.clone(),
            notice,
            granted: g.decision.granted.clone(),
            // A task's notice names the task (DD7).
            task: tc.task.is_some().then(|| crate::task::short(tc.session_id)),
            by: None,
            judgment: None,
        })
    }

    /// The gate for one call (§3.17). The toollet's own typed parse names the
    /// resources, and an `Err` is invalid input. The policy then runs the
    /// call, notifies, or waits (§3.9); nothing it decides refuses one
    /// (theseus-8az). The record keeps the keys stored tool-call nodes carry,
    /// and `tool.proposed` shows it to the session's clients.
    async fn gate(
        &self,
        tc: &TurnCtx<'_>,
        tool: &dyn Tool,
        call: &ToolUse,
    ) -> Result<Gated, Invalid> {
        // The floor holds every file that goes into a prompt, a soul too, and
        // the book that names the souls changes while Theseus runs.
        self.refresh_prompt_floor();
        let ctx = self.ctx_in(tc);
        let mut proposal = Self::proposal_for(tool, &call.input, &ctx);
        let planned = tool.plan(&call.input, &ctx);
        // Layer 1 guards only the owner's tasks (theseus-ext.10).
        let planned = planned.map(|p| {
            crate::task_graph::tools::authority_for(
                tc,
                tool.name(),
                &call.input,
                p,
                self.abandon_follows_posture(),
            )
        });
        // The settings read, the looks, the profile tools and the vault's two, after outside text
        // or with the flag: asked or told, as `[content_based_security] outside` says (issue 54).
        let planned = planned.map(|p| {
            crate::config_change::hold::ask_or_tell(self, tc, tool.name(), &call.input, p)
        });
        // Handing work to a profile starts a task, so it asks where starting one asks.
        let task_asks =
            self.posture_now(crate::task::CREATE).posture == crate::policy::Posture::Approve;
        let planned =
            planned.map(|p| crate::profile_tool::ask_if_task_asks(tool.name(), task_asks, p));
        // A job tool's job is its session's; a stop runs its program (theseus-n8gk).
        let planned = planned.and_then(|p| self.job_planned(tc, tool.name(), &call.input, p));
        // A glide's places (38b): the one it names must be bound here.
        let glide = (planned.is_ok() && crate::glide::is_glide(tool.name()))
            .then(|| crate::glide::resolve(tc, tool.name(), &call.input));
        // The order is `order.rs`, which `policy.explain` runs too (42a).
        let mcp = || mcp_floor(tc);
        // A routine's run: its grant, from the book in memory; any other
        // session pays one `Option` test (theseus-52tut).
        let routine_grant = tc
            .task
            .and_then(|t| self.routines.grant_for(tc.kernel, tc.store, t));
        // A one-run grant ends with its turn: a later turn's call finds none (issue 64).
        crate::config_change::vault_use::once::end_other_turns(self, tc);
        // A GitHub act's pull request's author, which its grant and its offer name (issue 92).
        self.github_author(tc, tool, &call.input).await;
        let at = order::At {
            place: tc.place(),
            labels: &|| crate::content_wait::flags_of(tc.store, tc.session_id),
            mcp: &mcp,
            glide: glide.as_ref().and_then(|g| g.as_ref().ok()),
            session: Some(tc.session_id),
            ctx: &ctx,
            routine: routine_grant.as_ref(),
        };
        // A shared place's call reaches only what the place may (the place
        // rule): the catalog offers nothing else, and this refuses it, in case.
        // A batch's every step is judged (`batch.rs`, theseus-7gir.3).
        let mut refused = None;
        let mut held = None;
        // 0d sits inside `decided`: the refusals, then `undo.v1`, then the
        // order, with the verdict read on both sides of it
        // (`toolrun/reversible.rs`). `proc.sudo` is the owner's own act
        // (lane D): refused outside his own turn, before any card, and it
        // asks whatever the order and 0d made of it (`decided_or_walled`).
        let planned = match planned {
            Err(e) => Err(e),
            Ok(plan) => {
                let glided = glide.as_ref().and_then(|g| g.as_ref().err().cloned());
                match self
                    .decided_or_walled(tc, &at, tool, &plan, &call.input, glided)
                    .await
                {
                    reversible::Decided::Runs(d, class) => Ok((plan, d, class)),
                    reversible::Decided::Stopped {
                        why,
                        refused: r,
                        held: h,
                    } => {
                        if r {
                            refused = Some(why.clone());
                        }
                        held = h;
                        Err(why)
                    }
                }
            }
        };
        let result = self.gate_result(&planned, &held, &refused);
        if let Ok((plan, _, bound)) = &planned {
            proposal.resource = plan.resources.first().map(|r| r.path.display().to_string());
            bound.bind(&mut proposal);
        }
        let record = GateRecord {
            result,
            validated: planned.is_ok(),
            decision: planned.as_ref().ok().map(sandbox::record),
            plan: planned.as_ref().ok().map(|(p, _, _)| p.clone()),
            proposal: proposal.clone(),
        };
        tc.record(&fact::tool::ToolProposed {
            session_id: tc.session_id,
            turn_id: tc.turn_id,
            call,
            tool: tool.name(),
            record: &record,
        });
        match planned {
            Ok((plan, decision, class)) => Ok(Gated {
                plan,
                decision,
                proposal,
                record,
                class,
            }),
            Err(error) => Err(Invalid {
                record: Box::new(record),
                error,
                refused: refused.is_some(),
                held,
            }),
        }
    }

    /// The gate's own `GateResult` for a planned call: why it will not run
    /// (a hold, a refusal, or invalid input), that it waits, or that it
    /// runs. Lifted out of `gate` unchanged, for the shape budget.
    fn gate_result(
        &self,
        planned: &Result<(Plan, Decision, sandbox::Bound), String>,
        held: &Option<Box<reversible::Hold>>,
        refused: &Option<String>,
    ) -> GateResult {
        match planned {
            Err(e) => GateResult {
                gate: "deny".into(),
                reason: Some(match (held, refused) {
                    (Some(h), _) => reversible::reason(h),
                    (None, Some(_)) => crate::policy::modes::refusal_reason(e),
                    (None, None) => format!("validation: {e}"),
                }),
                by: None,
            },
            Ok((_, d, _)) if d.posture == Posture::Approve => GateResult {
                gate: "needs_confirm".into(),
                reason: None,
                by: Some(self.policy.confirmer.clone()),
            },
            Ok(_) => GateResult {
                gate: "allow".into(),
                ..Default::default()
            },
        }
    }

    /// The held call's own record, for the frame the hold writes: the call
    /// as the model first proposed it, under a short id the owner can name
    /// (`toolrun::holds`). A read-then-write inside the hold's own frame, so
    /// two holds of one turn cannot lose each other's offer.
    fn held_offer(
        tc: &TurnCtx<'_>,
        call: &ToolUse,
        tool: &str,
        h: &reversible::Hold,
    ) -> theseus_protocol::work::undo::HeldCall {
        theseus_protocol::work::undo::HeldCall {
            id: holds::id_of(tc.session_id, tc.turn_id, &call.id),
            session_id: tc.session_id.to_string(),
            turn_id: Some(tc.turn_id.to_string()),
            tool: tool.to_string(),
            input: call.input.clone(),
            summary: h.summary.clone(),
            judgment: h.judgment.clone(),
            shape: h.shape.clone(),
            held_ms: theseus_protocol::now_unix_ms(),
            allowed: None,
            ran_ms: None,
        }
    }

    /// Invalid input: the call node and its error in one frame; it never runs.
    fn invalid_input(
        &self,
        tc: &TurnCtx<'_>,
        assistant_node: &str,
        call: &ToolUse,
        tool: &str,
        bad: Invalid,
    ) -> Result<CallOutcome> {
        let (status, reason, text) = match (&bad.held, bad.refused) {
            // A hold is its own kind of "this call did not run", beside the
            // place's and the mode's (theseus-p5kln). Its status is
            // `Declined` -- "the call never ran" -- and not `Error`, which
            // means "the tool ran and failed, or its input was invalid"
            // (`node::ResultStatus`) and is true of neither half of a hold.
            // The status is what the repeat cap reads to tell a loop that ran
            // nothing from one that ran and failed, so an `Error` here left a
            // model re-planning the same held call unbounded to the kernel's
            // spend stop (`turn::repeat_step`, `p0b-held-loop-repeat-cap`).
            // Nothing the model reads moves with it: `is_error` is
            // `status.is_error()`, which holds for both.
            (Some(h), _) => (
                ResultStatus::Declined,
                reversible::reason(h),
                format!("Not run: {}", bad.error),
            ),
            // A refusal (a place's, a mode's, a glide's) is the same: "Not
            // run", so `Declined`, and the repeat cap sees a model that asks
            // for the identical refused call again. Measured first: written as
            // `Error` the loop ran to the end of its script
            // (`tests_m3::modes`), because `Error` counts as a call that ran.
            (None, true) => (
                ResultStatus::Declined,
                crate::policy::modes::refusal_reason(&bad.error),
                format!("Not run: {}", bad.error),
            ),
            (None, false) => (
                ResultStatus::Error,
                format!("validation: {}", bad.error),
                format!("Invalid input: {}", self.field_hinted(tool, &bad.error)),
            ),
        };
        let call_node = Self::tool_call_node(tc, assistant_node, call, tool, None, *bad.record);
        let node = self.result_node(
            tc,
            ResultNode {
                meta: json!({"reason": reason}),
                ..ResultNode::new(&call.id, tool, status, text)
            },
        );
        // A hold's own record rides the hold's frame (theseus-p5kln): the
        // call as the model first proposed it, so the owner can still say the
        // original was right. It is an offer of an override and nothing else:
        // no card is made, no action is parked, and a hold nobody overrides
        // costs him no attention, which is the reshapeable arm's whole point.
        let offer = bad
            .held
            .as_ref()
            .map(|h| Self::held_offer(tc, call, tool, h));
        let mut frame = vec![call_node.record()?, node.record()?];
        if let Some(offer) = offer {
            holds::Holds::update(tc.store, |held| {
                held.keep(offer);
                frame.push(held.record()?);
                tc.store.append(&frame)?;
                Ok(())
            })?;
        } else {
            tc.store.append(&frame)?;
        }
        tc.record(&fact::tool::InvalidInput {
            tool,
            call,
            reason: &reason,
        });
        Self::announce_end(tc, &node);
        Ok(CallOutcome::Done { status })
    }

    /// Plan the call as a kernel action, with its `ToolCall` node in the same
    /// frame. A call that waits for the operator keeps its proposal on the
    /// action (theseus-0g4). One the policy runs is authorized and dispatched
    /// in that frame too, with its `tool.notified` row (theseus-qa0).
    fn plan_call(
        &self,
        tc: &TurnCtx<'_>,
        assistant_node: &str,
        call: &ToolUse,
        tool: &dyn Tool,
        g: &Gated,
    ) -> Result<Action> {
        let retry = map_retry(tool.retry());
        let deadline = Some(self.deadline_ms(tool, &call.input));
        let node = |a: &Action| {
            Self::tool_call_node(
                tc,
                assistant_node,
                call,
                tool.name(),
                Some(&a.correlation_id),
                g.record.clone(),
            )
            .record()
        };
        if g.decision.posture == Posture::Approve {
            // Its card is written with the question, in the same frame, when
            // the session posts somewhere (theseus-q4v).
            let target = tc.outbox.target(tc.session_id);
            let mut card = None;
            // A layer-1 task change's proposal is written on its task in this
            // frame, under the task's lock (39a).
            let task_lock = crate::task_graph::tools::lock_for_call(tc, tool.name(), &call.input);
            let mut proposed = None;
            let a = tc
                .kernel
                .plan_confirm_with(tc.guard, &g.proposal, retry, deadline, |a| {
                    let n = Self::tool_call_node(
                        tc,
                        assistant_node,
                        call,
                        tool.name(),
                        Some(&a.correlation_id),
                        g.record.clone(),
                    );
                    let mut records = vec![n.record()?];
                    if let Some(target) = &target {
                        let (post, more) = tc.outbox.stage(
                            tc.session_id,
                            tc.execution_id,
                            target,
                            json!({"kind": "card", "question": a.correlation_id, "node": n.id}),
                        )?;
                        records.extend(more);
                        card = Some(post);
                    }
                    if let Some((more, c)) = crate::task_graph::tools::proposed(
                        tc,
                        tool.name(),
                        &call.input,
                        &a.correlation_id,
                    )? {
                        records.extend(more);
                        proposed = Some(c);
                    }
                    Ok(records)
                })?;
            drop(task_lock);
            if let Some(c) = proposed {
                crate::task_graph::tools::announce(tc, &[("change_proposed", c)]);
            }
            if let Some(post) = card {
                tc.outbox.posted(&post);
            }
            return Ok(a);
        }
        tc.kernel
            .plan_and_dispatch(tc.guard, &g.proposal, retry, deadline, 0, |a| {
                let mut records = vec![node(a)?];
                if let Some(p) = Self::notified(tc, call, tool.name(), &a.correlation_id, g) {
                    records.push(tc.rec().row(&fact::tool::ToolNotified { notice: &p })?);
                }
                Ok(records)
            })
    }

    /// The call waits for the operator: the question goes to the ledger and
    /// to the session's clients, and the turn parks on it.
    fn ask(
        &self,
        tc: &TurnCtx<'_>,
        a: Action,
        call: &ToolUse,
        tool: &str,
        g: Gated,
    ) -> Result<CallOutcome> {
        // Asked at its plan's time, and expiring then plus the TTL, as
        // `confirm.list`, the watch's snapshot, and the board say.
        let approve = g.decision.posture == crate::policy::Posture::Approve;
        let mut req = crate::rpc::offer(ConfirmRequest {
            grant_offer: crate::policy::grants::plan_offer(tool, tc.class, approve, g.class.l1())
                .or_else(|| {
                    crate::policy::grants::hold_offer(
                        tool,
                        tc.class,
                        approve,
                        g.decision.floor,
                        &g.decision.reason,
                    )
                }),
            correlation_id: a.correlation_id.clone(),
            session_id: tc.session_id.into(),
            execution_id: tc.execution_id.into(),
            turn_id: Some(tc.turn_id.into()),
            tool: tool.into(),
            input: call.input.clone(),
            resource: g.proposal.resource,
            reason: g.decision.reason,
            by: self.policy.confirmer.clone(),
            requested_at_ms: a.planned_at_ms,
            expires_at_ms: crate::ask::expiry_of(&a, tc.confirm_ttl_ms),
            floor: g.decision.floor,
            budget: None,
            task: tc.task.map(|_| theseus_protocol::TaskRef {
                task_id: tc.session_id.into(),
                short: crate::task::short(tc.session_id),
                title: None,
            }),
            change: crate::task_graph::tools::change_of(tc.store, tool, &call.input),
            preview: self.preview(
                tc.dir,
                tool,
                &call.input,
                (&a.correlation_id, a.planned_at_ms),
            ),
            ..Default::default()
        });
        // The question in plain words, for the screens that hear it pushed
        // (theseus-cudar); `confirm.list` words it again from the record.
        if let (Some(core), Ok(nodes)) =
            (self.self_pr.core(), tc.store.session_nodes(tc.session_id))
        {
            req.plain = core.plain_of(&core.display_question(&req), &nodes);
        }
        tc.record(&fact::tool::CallAsked { request: &req });
        // It expires at its plan's time and the TTL, as `confirm.list` says
        // (theseus-830): the driver reads the questions by then.
        self.question_due.fetch_min(
            crate::ask::expiry_of(&a, tc.confirm_ttl_ms),
            std::sync::atomic::Ordering::SeqCst,
        );
        Ok(CallOutcome::AwaitingConfirm {
            correlation_id: a.correlation_id,
        })
    }

    pub(crate) fn deadline_ms(&self, tool: &dyn Tool, input: &Value) -> u64 {
        match tool.backend() {
            Backend::Inproc | Backend::Async | Backend::Harness => inproc_deadline_ms(tool),
            Backend::Job => {
                let t = |input: &Value| {
                    input
                        .get("timeout_secs")
                        .and_then(Value::as_u64)
                        .unwrap_or(self.ctx.proc_timeout_secs)
                        .min(self.ctx.proc_timeout_max_secs)
                };
                // A batch's deadline covers every step's timeout (theseus-7gir.3).
                let t = match tool.steps(input) {
                    Some(steps) => steps.iter().map(t).sum(),
                    None => t(input),
                };
                // A build may wait for memory after dispatch (issue 84): its deadline counts from there.
                (t + 30 + self.build_hold.grace_secs(input)) * 1000
            }
        }
    }

    /// Run a dispatched action to a result (or a background placeholder),
    /// and hold for the act key after it.
    ///
    /// Dispatch is already durable: `plan_and_dispatch`, or `dispatch` for a
    /// call that was confirmed or authorized before a restart.
    /// `ran_at` is the posture it runs at: the gate's, or `approve` for a call
    /// the operator approved. The broker gives it no secret whose posture is
    /// stricter (theseus-dcy).
    ///
    /// **The act key's hold is here, and not at a call site, by
    /// construction** ([`Self::hold_projects`], which carries the argument).
    async fn execute(
        &self,
        tc: &TurnCtx<'_>,
        (correlation_id, assistant_node): (&str, &str),
        tool: Arc<dyn Tool>,
        call: &ToolUse,
        ran_at: Posture,
        class: sandbox::Bound,
    ) -> Result<CallOutcome> {
        // Taken before the dispatch below moves the tool, not after: the
        // act key asks what the call WAS, and the call is over by then.
        let acted = (tool.name().to_string(), tool.class());
        // The self-made tool's hint reads the call before it runs (issue 123).
        self.mint_hint_call(tc, &call.id, tool.name(), &call.input);
        let outcome = self
            .dispatch_to_backend(
                tc,
                (correlation_id, assistant_node),
                tool,
                call,
                ran_at,
                class,
            )
            .await;
        // After the call whatever became of it: one that failed may still
        // have moved the file before it failed.
        self.hold_projects(tc, &acted.0, acted.1);
        outcome
    }

    /// [`Self::execute`]'s body: the call to the backend that runs it.
    async fn dispatch_to_backend(
        &self,
        tc: &TurnCtx<'_>,
        (correlation_id, assistant_node): (&str, &str),
        tool: Arc<dyn Tool>,
        call: &ToolUse,
        ran_at: Posture,
        class: sandbox::Bound,
    ) -> Result<CallOutcome> {
        if tool.name() == crate::aws::hands::RUN {
            return self
                .run_hands(tc, correlation_id, tool.as_ref(), call)
                .await;
        }
        match tool.backend() {
            Backend::Inproc | Backend::Async => {
                self.run_inproc(tc, correlation_id, tool, call, ran_at)
                    .await
            }
            Backend::Job => {
                self.run_job(tc, correlation_id, tool.as_ref(), call, ran_at, &class)
                    .await
            }
            // A proposed extension's trial waits for its server (M7 43a).
            Backend::Harness if tool.name() == crate::rsi::pr::PROPOSE => {
                self.run_self_pr(tc, correlation_id, tool.as_ref(), call)
                    .await
            }
            Backend::Harness if crate::flow::is_flow(tool.name()) => {
                // A step is a call too, so the future is boxed; the allow-list
                // keeps a flow from naming another.
                Box::pin(self.run_flow(tc, correlation_id, assistant_node, tool.as_ref(), call))
                    .await
            }
            Backend::Harness
                if tool.name() == crate::extend::PROPOSE
                    || tool.name() == crate::mcp::restart::RESTART
                    || crate::config_change::mcp_attach::is_async(tool.name()) =>
            {
                self.run_extend(tc, correlation_id, tool.as_ref(), call)
                    .await
            }
            // A chat act (chat-acts-are-tools, S43-1): the allow tool awaits
            // its second reading, so all three take the async harness road.
            Backend::Harness if crate::chat_acts::conditional(tool.name()) => {
                self.run_chat_act(tc, correlation_id, tool.as_ref(), call)
                    .await
            }
            Backend::Harness if crate::rex::is_tool(tool.name()) => {
                Box::pin(self.run_rex(tc, correlation_id, tool.as_ref(), call, ran_at)).await
            }
            Backend::Harness => self.run_harness(tc, correlation_id, tool.as_ref(), call, ran_at),
        }
    }

    /// A tool the harness runs itself, in the turn's own task (`task.create`,
    /// DD7): its result node rides in its completion's frame, as an
    /// in-process tool's does. Run again after a restart, it finds what it did
    /// the first time instead of doing it twice.
    fn run_harness(
        &self,
        tc: &TurnCtx<'_>,
        correlation_id: &str,
        tool: &dyn Tool,
        call: &ToolUse,
        ran_at: Posture,
    ) -> Result<CallOutcome> {
        use crate::config_change::{history, show};
        // A glide's post rides in its completion's frame, and a read from a
        // shared place is marked outside text there (38b).
        if crate::glide::is_glide(tool.name()) {
            return self.run_glide(tc, correlation_id, tool, call, ran_at);
        }
        Self::harness_started(tc, correlation_id, tool, call);
        let started = theseus_protocol::now_unix_ms();
        let t0 = Instant::now();
        // A task edit's records ride in the frame that settles it, under its
        // task's lock (39a).
        let mut edit = crate::task_graph::tools::Done::default();
        let done = match tool.name() {
            crate::task::CREATE => self
                .task_create(tc, &call.input, correlation_id)
                .map(|c| edit.take(c)),
            crate::project_tool::ATTACH => crate::project_tool::attach(tc, &call.input),
            crate::wake::AT => crate::wake::set(tc, &call.input, correlation_id),
            crate::wake_tools::CANCEL => crate::wake_tools::cancel(tc, &call.input),
            crate::wake_tools::MOVE => crate::wake_tools::move_to(tc, &call.input),
            crate::routine_tool::CREATE => {
                crate::routine_tool::run(tc, &self.routines, &call.input, &|t| {
                    self.registry.get(t).is_some()
                })
            }
            crate::watch_tool::WATCH => crate::watch_tool::set(
                tc,
                &self.watches,
                &self.watches_cfg,
                self.google.as_ref().map(|g| &g.cfg),
                &call.input,
                correlation_id,
            ),
            crate::ask::OWNER_ASK => crate::ask::result(tc, &call.input, correlation_id),
            name if crate::policy::modes::is_plan(name) => self
                .run_plan(tc, name, &call.input, correlation_id)
                .map(|d| edit.take(d)),
            // Run again after a restart: what the first run proposed.
            crate::extend::PROPOSE => crate::extend::proposed_by_call(tc, correlation_id),
            // The owner's own turn proposes a change to the settings (issue 22).
            crate::config_change::PROPOSE => {
                crate::config_change::propose(self, tc, &call.input, correlation_id)
            }
            // Run again after a restart: what the first run asked the owner.
            crate::config_change::mcp_attach::ATTACH
            | crate::config_change::mcp_attach::DETACH
            | crate::config_change::vault_use::USE
            | crate::config_change::vault_keep::KEEP => {
                crate::config_change::proposed_by_call(tc, correlation_id)
            }
            crate::config_change::RESTART => {
                crate::config_change::restart(self, tc, &call.input, correlation_id)
            }
            // Run again after a restart: a request that was out is never sent again (issue 65).
            crate::web::request::REQUEST => crate::web::request::again(),
            // Run again after a restart: whether the server was started again is not known, and it is
            // never asked again (issue 70).
            crate::mcp::restart::RESTART => crate::mcp::restart::again(),
            // The history of those changes, and the undo of one (issue 22).
            history::HISTORY => history::run(self, tc, &call.input),
            // Its own settings, by name (issue 22): the gate asked first when the turn read outside text.
            show::SHOW => show::run(self, tc, &call.input),
            // A Sign in button, or Jev's people as cards, offered to the owner; none acts (59, p4k9).
            crate::mcp::offer::OFFER | crate::proposals_offer::OFFER => {
                crate::proposals_offer::offer(self, tc, tool.name(), &call.input)
            }
            // A Connect Google button offered to the owner; it begins nothing (issue 59).
            crate::google::offer::OFFER => match &self.google {
                Some(g) => crate::google::offer::run(g.account(), tc),
                None => Err("no Google account is bound".into()),
            },
            // A Confirm alerts button offered to the owner; it confirms nothing (issue 59).
            crate::aws::offer::OFFER => crate::aws::offer::run(tc),
            crate::config_change::undo::UNDO => {
                crate::config_change::undo::run(self, tc, &call.input, correlation_id)
            }
            // A prompt file the settings name: read, or a change to it proposed (issue 23).
            crate::config_change::prompt_file::PROPOSE => {
                crate::config_change::prompt_file::tools::propose(
                    self,
                    tc,
                    &call.input,
                    correlation_id,
                )
            }
            crate::config_change::prompt_file::READ => {
                crate::config_change::prompt_file::tools::read(self, tc, &call.input)
            }
            crate::rsi::pr::PROPOSE => Err(crate::rsi::pr::INTERRUPTED.into()),
            // Read-only, and for a self session alone (theseus-cudar).
            crate::rsi::evidence::EVIDENCE => self.run_evidence(tc, &call.input),
            // DEFCON's acknowledgement, on the owner's own press (issue 102).
            crate::defcon::ack_tool::TOOL => self.defcon_ack(tc, correlation_id, call, ran_at),
            // Judging recorded history, on the owner's own press each run (issue 125).
            crate::learning::backfill_tool::TOOL => {
                self.judge_backfill_tool(tc, correlation_id, call, ran_at)
            }
            // Importing agent notes, on the owner's own press each time (issue 127).
            crate::import::notes_tool::TOOL => {
                self.import_notes_tool(tc, correlation_id, call, ran_at)
            }
            // A running task's budget, on the owner's words or his yes (issue 90).
            crate::task_graph::tools::UPDATE
                if crate::task_graph::budget::is_budget(&call.input) =>
            {
                let approved = ran_at == Posture::Approve;
                let core = self.config_change.core();
                crate::task_graph::budget::run(core, tc, &call.input, correlation_id, approved)
                    .map(|d| edit.take(d))
            }
            name if crate::task_graph::tools::is_edit(name) => {
                let said_yes = ran_at == Posture::Approve;
                let approved = said_yes
                    || (name == crate::task_graph::tools::CLOSE && self.abandon_follows_posture());
                let how = (approved, said_yes, self.leases.lease_ms());
                crate::task_graph::tools::run(tc, name, &call.input, correlation_id, how)
                    .map(|d| edit.take(d))
            }
            other => Err(format!("{other} is not a tool the harness runs")),
        };
        self.harness_done(tc, correlation_id, tool, call, (started, t0), (done, edit))
    }

    /// `defcon.ack`'s run (issue 102): on the owner's kept press, the card's ids acknowledged.
    fn defcon_ack(
        &self,
        tc: &TurnCtx<'_>,
        correlation_id: &str,
        call: &ToolUse,
        ran_at: Posture,
    ) -> Result<(String, Value), String> {
        crate::defcon::ack_tool::run(
            self.config_change.core(),
            tc,
            self.profile.take_yes(correlation_id),
            &call.input,
            (correlation_id, &call.id),
            ran_at == Posture::Approve,
        )
    }

    fn harness_started(tc: &TurnCtx<'_>, correlation_id: &str, tool: &dyn Tool, call: &ToolUse) {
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
    /// until it is written (39a).
    fn harness_done(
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
        let dur = t0.elapsed().as_millis() as u64;
        // A task tool's `Err` is the tool's own answer to the model (a held claim, a stale
        // version, a closed task), as an in-process tool's refusal is: the completion's detail
        // says so, and the nightly read files no cause for it.
        let task_tool = crate::task_graph::tools::NAMES.contains(&tool.name());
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
        let (status, external) = match tool.name() == crate::web::request::REQUEST
            || tool.name() == crate::mcp::restart::RESTART
            || crate::rex::outside(tool.name())
        {
            true => result_node::sent(status, &meta),
            false => (status, None),
        };
        let node = self.result_node(
            tc,
            ResultNode {
                correlation_id: Some(correlation_id),
                duration_ms: Some(dur),
                meta: meta.clone(),
                external,
                ..ResultNode::new(&call.id, tool.name(), status, text)
            },
        );
        let c = Completion {
            correlation_id: correlation_id.into(),
            outcome: match status {
                ResultStatus::Ok => Outcome::Succeeded,
                ResultStatus::Unknown => Outcome::Unknown,
                _ => Outcome::Failed,
            },
            result_ref: Some(node.id.clone()),
            external_op_id: None,
            started_at_ms: started,
            finished_at_ms: theseus_protocol::now_unix_ms(),
            producer: format!("harness:{}", tool.name()),
            signature: None,
            cost_micros: None,
            detail: Some(match refusal {
                Some(why) => {
                    json!({"duration_ms": dur, "error": why, "meta": {"refusal": true}})
                }
                None => json!({"duration_ms": dur, "meta": meta}),
            }),
        };
        let mut records = vec![node.record()?];
        records.append(&mut edit.records);
        tc.kernel.accept_completion_with(&c, records)?;
        drop(edit.locks);
        self.changes_made(tc, &edit.changes);
        Self::announce_end(tc, &node);
        // A harness tool's result is an item like any other tool's
        // (theseus-sh1n3): this site wrote one and queued nothing, so a
        // `task.create` result — or a wake's, a plan's, an `rsi.evidence`'s —
        // was counted unjudged for ever and took its session off every model
        // of restricted origin.
        self.queue_content(tc.session_id, std::slice::from_ref(&node));
        Ok(CallOutcome::Done { status })
    }
}

/// A call through the gate: the toollet's plan, the policy's decision, the
/// proposal a confirm would bind, and the record its node keeps.
pub(crate) struct Gated {
    pub(crate) plan: Plan,
    pub(crate) decision: Decision,
    pub(crate) proposal: Proposal,
    pub(crate) record: GateRecord,
    pub(crate) class: sandbox::Bound,
}

/// The gate record's reason, and the result's word, for a call its place
/// may not make (the place rule, theseus-nbsh).
pub const PLACE_REFUSAL: &str = "place";

/// The tool runtime from config: registry, canonical roots, policy, limits,
/// the job environment resolved once from the daemon's own, and the secret
/// broker over the daemon's board.
#[expect(clippy::too_many_lines, reason = "shape budget: split it")]
pub fn build_runtime(
    cfg: &crate::Config,
    spool: Option<Spool>,
    scrubber: Arc<Scrubber>,
    launcher: Arc<dyn JobLauncher>,
    secrets: Arc<crate::secrets::SecretBoard>,
) -> Result<ToolRuntime> {
    let t = &cfg.tools;
    let canon = |p: &str| theseus_tools::paths::canonical_best_effort(&crate::config::expand(p));
    // The state dir in use, from the one place it is resolved: the floor's
    // own `guarded::state_dir_in_use`, which reads the config.
    // `theseusd` folds `--state-dir`/`THESEUS_STATE_DIR` into
    // `[server].state_dir` before it opens the store (its own
    // `state_dir_in_use`), so `Config::state_dir()` is the directory the
    // store, the spool and the bindings file are in -- and it is the same
    // expression `project_context::block` reads the owner's own `AGENTS.md`
    // from. This was derived from the spool's parent instead, which agreed
    // with `cfg.state_dir()` only when nothing had passed the flag: under it
    // the floor held one `AGENTS.md` and every prompt carried another, so the
    // hold the owner accepted a cost for held a file nobody read
    // (theseus-3i6d1, the floor review's F2). One value with one reader, or
    // the next flag diverges them again. This line was that expression
    // written out here; it is now the floor's own, and the floor takes no
    // directory from anyone (theseus-0h9f3, the owner's word of
    // 2026-11-11 11:34).
    let state = state_dir_in_use(cfg);
    let (roots, floor_paths) = guarded_paths(cfg);
    // Proposed extensions are frozen beside the store (M7 43a).
    let extend = Arc::new(crate::extend::Extensions::new(
        state.join("extensions"),
        roots.clone(),
    ));
    if roots.is_empty() && t.enabled {
        tracing::warn!(
            "no [tools].projects_dir (or roots): every path a tool names is outside the workspace"
        );
    }
    let cwd = t
        .cwd
        .as_deref()
        .map(canon)
        .or_else(|| roots.first().cloned())
        .unwrap_or_else(std::env::temp_dir);
    // No L1 view shows the floor's paths (M4 17b).
    let sandbox = Arc::new(Sandbox::new(&cfg.sandbox, &roots, &floor_paths));
    crate::rex::hide_sockets(&cfg.rex, &sandbox);
    let cpu = crate::cpu::CpuPool::for_host();
    // AWS (row 29, C1): its tools when the config binds an account. Nothing
    // runs until a call, or the daemon's check after serving.
    let aws = crate::aws::Aws::from_config(&cfg.aws, secrets.clone()).filter(|_| t.enabled);
    let google = crate::google::build(cfg, &secrets, t.enabled);
    let github = crate::github_acts::build(cfg, &secrets, &scrubber, t.enabled);
    let proc_env = job_env(&t.proc_env);
    // With a signing key, what the door's setup will cover, covered from the first job on (issue 79,
    // review r1's B1): the door's directory, made now, and the agent's key files and home sockets.
    crate::signing::cover_from_the_start(cfg, &proc_env, &sandbox);
    // The language servers (L2): their tools when [lsp] is on. Nothing
    // starts until a call for a file of a server's language.
    let lsp = (t.enabled && cfg.lsp.enabled)
        .then(|| crate::lsp::Board::new(&cfg.lsp, roots.clone(), proc_env.clone(), &state));
    // web.search needs its key's [secrets] entry (theseus-4o4c).
    let not_offered: Vec<String> = t
        .enabled
        .then(|| crate::web::search_missing(cfg))
        .flatten()
        .into_iter()
        .collect();
    if not_offered
        .iter()
        .any(|_| cfg.policy.tools.contains_key("web.search"))
    {
        tracing::warn!(
            "[policy.tools] names web.search, which is not offered ({})",
            not_offered[0]
        );
    }
    let mut registry = if t.enabled {
        let mut r = theseus_tools::default_registry();
        crate::sandbox::offer(&mut r, theseus_sandbox::refused_here());
        // The web tools wait on the network, as async tools (DD5).
        let private = cfg.policy.private_addresses;
        let web = crate::web::Web::new(
            &t.web,
            t.result_max_chars,
            cpu.clone(),
            private,
            scrubber.clone(),
        );
        // A request with a key from the vault (issue 65), offered wherever `vault.use` is.
        let request = web.request_for(cfg);
        for tool in web
            .tools_with(not_offered.is_empty())
            .into_iter()
            .chain(request)
        {
            r.register(tool);
        }
        let (aws_tools, google_tools) = (
            aws.iter().flat_map(|a| a.tools()),
            google.iter().flat_map(|g| g.tools()),
        );
        aws_tools
            .chain(google_tools)
            .chain(github.iter().flat_map(|g| g.tools()))
            .for_each(|tool| r.register(tool));
        for tool in lsp.iter().flat_map(|b| b.tools()) {
            r.register(tool);
        }
        // Task sessions (DD7), wakes (DD8), proposed extensions (M7 43a),
        // and glides (38b): the harness runs them.
        crate::task_wait::register(&mut r);
        r.register(Arc::new(crate::task_graph::tools::TaskUpdate));
        r.register(Arc::new(crate::task_graph::tools::TaskSplit));
        r.register(Arc::new(crate::task_graph::tools::TaskClose));
        r.register(Arc::new(crate::task_graph::lease::TaskClaimTool));
        // A question put to a task, answered from its own view (issue 44, step 8).
        r.register(Arc::new(crate::task_graph::ask::TaskAsk));
        r.register(Arc::new(crate::wake::WakeAt));
        r.register(Arc::new(crate::wake_tools::WakeCancel));
        r.register(Arc::new(crate::wake_tools::WakeMove));
        r.register(Arc::new(crate::routine_tool::RoutineCreate {
            zone: cfg.kernel.to_kernel_config().zone,
            cfg: cfg.routines.clone(),
            floor_ms: cfg.kernel.min_repeat_minutes.max(1) * 60_000,
            max_ahead_ms: cfg.kernel.to_kernel_config().wakes.max_ahead_ms,
        }));
        r.register(Arc::new(crate::watch_tool::WatchTool));
        r.register(Arc::new(crate::ask::OwnerAsk));
        r.register(Arc::new(crate::project_tool::ProjectAttach));
        crate::chat_acts::register(cfg, &mut r);
        crate::policy::modes::register(&mut r);
        r.register(Arc::new(crate::extend::Propose));
        crate::config_change::register(cfg, &mut r);
        // The owner's Sign in button for an MCP server, offered (issue 59).
        r.register(Arc::new(crate::mcp::offer::Offer));
        // An MCP server started again from the owner's own conversation (issue 70), where one can exist.
        crate::mcp::restart::register(cfg, &mut r);
        // Jev's waiting people, offered as cards the owner answers with a press (theseus-p4k9).
        crate::proposals_offer::register(cfg, &mut r);
        // The owner's Confirm alerts button, offered where an AWS account is bound (issue 59).
        aws.iter()
            .map(|_| crate::aws::offer::tool())
            .for_each(|tool| r.register(tool));
        // Theseus and its vault, looked at by name, with no shell (issue 26).
        crate::look::register(cfg, &mut r);
        // Asking a profile and holding a conversation to one, with no shell (issue 28).
        crate::profile_tool::register(cfg, &mut r);
        // A command as root, every call the owner's own press (lane D).
        crate::sudo::register(cfg, &mut r);
        // The owner's DEFCON acknowledgement, as a tool with his press (issue 102).
        crate::defcon::ack_tool::register(cfg, &mut r);
        // Judging recorded history, a tool with his press each run (issue 125).
        crate::learning::backfill_tool::register(cfg, &mut r);
        // Importing agent notes, a tool with his press each time (issue 127).
        crate::import::notes_tool::register(cfg, &mut r);
        crate::rex::tools::register(cfg, &mut r);
        r.register(Arc::new(crate::glide::ChannelPost));
        // The files people gave the session (theseus-c9l6).
        r.register(Arc::new(crate::file_read::FileRead));
        // The conversation's history, read further back, offered everywhere (issue 44).
        r.register(Arc::new(crate::history_tool::HistoryTool::new(
            cfg.context.sizes().page,
        )));
        // What the live observer has kept about the owner, read when he asks
        // what it has learned about him (theseus-6f8t0). With the observer
        // off nothing is kept, so the tool is not offered at all.
        if cfg.card.observe {
            r.register(Arc::new(crate::card::tool::CardObserved));
        }
        crate::rsi::pr::register(cfg, &mut r);
        crate::rsi::evidence::register(cfg, &mut r);
        crate::rsi::backlog::tool::register(cfg, &mut r);
        crate::rsi::pause_tool::register(cfg, &mut r);
        r.register(Arc::new(crate::tools_defer::find::FindTool));
        r.register(Arc::new(crate::tools_defer::describe::DescribeTool));
        r
    } else {
        Registry::new()
    };
    // Terminals (theseus-n88g.4): each program gets the job environment.
    let terms = Arc::new(
        crate::term::Terms::new(proc_env.clone())
            .configured(t.term.keep_background, t.proc_sync_secs)
            .masked_by(sandbox.clone()),
    );
    if t.enabled {
        for tool in crate::term::tools::all(&terms) {
            registry.register(tool);
        }
    }
    let notify_socket = spool.as_ref().map(|s| s.dir().join("notify.sock"));
    // file.read's transcripts go to Deepgram as voice's speech does
    // (theseus-c9l6).
    let files = Arc::new(crate::file_read::Reader {
        secrets: secrets.clone(),
        hearing: crate::file_read::Hearing {
            key_secret: cfg.voice.key_secret.clone(),
            model: cfg.voice.prerecorded_model().to_string(),
            language: cfg.voice.language.clone(),
            api_base: cfg.voice.api_base.clone(),
            max_minutes: t.transcribe_max_minutes,
        },
        max_file: t.max_attachment_bytes,
        http: reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(100))
            .build()
            .unwrap_or_default(),
    });
    let sudo = crate::sudo::Board::new(cfg, secrets.clone());
    let signing = crate::signing::Signing::new(cfg, secrets.clone());
    let hosts = Arc::new(crate::hosts::Hosts::new(cfg, secrets.clone(), &state));
    // A program's name is resolved on the daemon's own PATH (theseus-dcy).
    let broker = Broker::new(&cfg.broker, secrets, std::env::var("PATH").ok());
    // web.search's key: its calls run at no looser a posture than the
    // key's, and health lists the grant with its uses (DD5).
    if t.enabled && not_offered.is_empty() {
        broker.grant_tool("web.search", &t.web.search_key_secret);
    }
    // A program's AWS job session comes from these accounts (C2).
    if let Some(a) = &aws {
        broker.set_aws(a.clone());
    }
    let self_pr = Arc::new(crate::rsi::pr::Board::new(state.clone()));
    let config_change = crate::config_change::Where::new(cfg.config_file.clone(), state.clone());
    let root_install = crate::rsi::join::root_install::Board::new(state.clone());
    Ok(ToolRuntime {
        catalogs: Default::default(),
        registry,
        policy: ToolPolicy {
            roots: roots.clone(),
            enforcement: cfg.policy.enforcement,
            tools: cfg.policy.tools.clone(),
            mcp: cfg.policy.mcp.clone(),
            aws: cfg.policy.aws.clone(),
            confirmer: crate::turn::OPERATOR.into(),
            floor_paths: floor_paths.clone(),
            keys: crate::policy::keys::given(cfg),
            prompt: prompt_floor::PromptFloor::of(cfg, &state),
            private_addresses: cfg.policy.private_addresses,
        },
        ctx: ToolCtx {
            roots,
            floor: floor_paths,
            cwd,
            max_read_bytes: t.max_read_bytes,
            max_entries: t.max_entries,
            proc_timeout_secs: t.proc_timeout_secs,
            proc_timeout_max_secs: t.proc_timeout_max_secs,
            cores: Some(cpu.clone()),
            umask: theseus_kernel::umask::operator(),
            ..Default::default()
        },
        spool,
        scrubber,
        launcher,
        notify_socket,
        result_max_chars: t.result_max_chars,
        large_payload_chars: t.large_payload_chars,
        proc_sync_secs: t.proc_sync_secs,
        job_wait_max_secs: t.job_wait_max_secs,
        chat_acts: Default::default(),
        reads: Default::default(),
        max_jobs: t.max_jobs,
        parallel_runs: t.parallel_runs.max(1),
        parallel_reads: t.parallel_reads.max(1),
        parallel_writes: t.parallel_writes.max(1),
        proc_env,
        login_env: login_env::LoginEnv::new(t.proc_env.clone()),
        path_prepend: t.path_prepend.clone(),
        calls: Mutex::new(BTreeMap::new()),
        fit_notes: Default::default(),
        // Read from the store when the core starts (`Core::build`).
        tightened: Default::default(),
        modes: Default::default(),
        call_groups: Default::default(),
        mint_hints: Default::default(),
        holds: Default::default(),
        build_hold: Default::default(),
        cpu,
        broker: Arc::new(broker),
        output_max_bytes: t.job_output_max_bytes,
        outputs: crate::outputs::Outputs::new(
            state.join("outputs"),
            t.outputs_keep_days,
            t.outputs_max_bytes,
        ),
        flows: crate::flow::Board::new(state.join("self").join("mint")),
        disk: Arc::new(crate::disk::Disk::new(
            state,
            cfg.server.disk_warn_mb,
            cfg.server.disk_floor_mb,
        )),
        aws,
        google,
        github,
        not_offered,
        files,
        question_due: Default::default(),
        leases: crate::task_graph::lease::Leases::new(cfg.kernel.task_lease_ms()),
        watches: Default::default(),
        watches_cfg: cfg.watch_for.clone(),
        pursue: cfg.tasks.pursue,
        forecasts: Default::default(),
        sandbox,
        stops: Default::default(),
        public_roots: crate::places::public_roots(cfg),
        terse: crate::tools_defer::terse::Terse::of(&cfg.tools),
        job_waits: Arc::new(waits::JobWaits::steered(terms.steers.clone())),
        admission: crate::turn::admission::Admission::new(
            cfg.kernel.admission_ceiling,
            cfg.kernel.admission_stuck(),
        ),
        mcp: Default::default(),
        terms,
        lsp,
        extend,
        judge: Default::default(),
        history: Default::default(),
        task_ask: Default::default(),
        routines: crate::routine::Book::new(&cfg.routines),
        look: Default::default(),
        profile: Default::default(),
        card_observed: Default::default(),
        self_file: Default::default(),
        self_pause: Default::default(),
        config_change,
        root_install,
        defer: Default::default(),
        projects: cfg.projects.clone(),
        jobs: Default::default(),
        self_pr,
        sudo,
        rex: Arc::new(crate::rex::Board::new(&cfg.rex)),
        signing,
        hosts,
        profiles: cfg
            .all_profiles()
            .iter()
            .map(|(name, p)| {
                let target = crate::session::TargetRef {
                    profile: name.clone(),
                    provider: p.provider.clone(),
                    model: p.model.clone(),
                };
                (name.clone(), target)
            })
            .collect(),
    })
}

fn map_retry(r: Retry) -> RetryClass {
    match r {
        Retry::SafeToRepeat => RetryClass::SafeToRepeat,
        Retry::NonRepeatable => RetryClass::NonRepeatable,
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod tests_login;
#[cfg(test)]
mod tests_undo;

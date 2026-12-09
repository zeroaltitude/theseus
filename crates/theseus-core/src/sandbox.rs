//! L1 for `proc.run` (M4 17b; design §2.2): `[sandbox]`, which class a job
//! runs in, L1's posture, the view an L1 job gets, and what health says of
//! it. The sandbox itself is `theseus_sandbox`, which the job wrapper runs
//! (`theseus_kernel::job`'s L1 path).
//!
//! - **The class** is chosen at plan time, at most one way, toward L1:
//!   `[sandbox] default`, then `l1_argv`, then the model's `sandbox: true`.
//!   `sandbox: false` overrides neither (the owner's decision 2, 2026-10-02).
//! - **L1's posture is notify** (decision 1): an L1 job can reach nothing
//!   (no capabilities, no network, scratch writes, and Theseus's floor and
//!   the credentials of `CREDENTIALS` covered in its view), so the floor does
//!   not wait for it. A secret the broker grants its program
//!   it takes at its launch, as at L0: the call runs at no looser a posture
//!   than the secret's, so any approval comes before the launch (decision
//!   15; theseus-w5op). Hosts its call names beyond `[sandbox] egress` are a
//!   notice that names them (`egress::gate`).
//! - **The class is bound**: an L1 call's proposal names it, so the digest a
//!   confirm binds covers it, and a confirmed call runs in the class its
//!   proposal names, never in one worked out again. So is an L1 job's egress
//!   list (18c, `crate::egress`): `[sandbox] egress`, and the hosts its call
//!   named, which make it wait when they go beyond that list.
//! - **Nothing at the start** (theseus-gyin): health reports the last real
//!   L1 launch, from its job's completion, and `theseusd check` runs the
//!   self-test on demand (`self_test`). An L1 job has no cgroup: its
//!   processes are capped by `RLIMIT_NPROC`, so a daemon that runs as root,
//!   whom Linux exempts from it, gets no L1 job at all (theseus-pv6i).

mod builder_view;
mod doors;
pub mod new_install;
mod self_build;
pub use builder_view::{
    env as builder_env, BUILDER_OUTPUT_MB, BUILDER_PIDS, BUILDER_SCRATCH_MB, BUILDER_TMP_MB,
};
pub use doors::{
    agent_credentials, credential_copy, credential_name, doors, home_covers, private_dirs,
    AgentCovers,
};
pub use self_build::{
    env as self_build_env, keep_links, node_home, supply_chain, veils_down, SelfBuild, NODE_PIN,
    VIEW as SELF_BUILD_VIEW,
};

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use theseus_kernel::job::L1;
use theseus_protocol::sandbox::{RunningJob, SandboxHealth, SandboxLaunch};
use theseus_protocol::{Notice, Proposal};

use crate::policy::{Decision, Posture};
use crate::toolrun::ToolRuntime;
use theseus_tools::{Backend, Plan, Tool};

/// The tool whose jobs run in a class: the only one with a job (`Backend::Job`).
pub const PROC_RUN: &str = "proc.run";

/// A job's class: L0 runs it as the operator's process; L1 in the sandbox.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Class {
    #[default]
    L0,
    L1,
}

impl Class {
    pub fn as_str(self) -> &'static str {
        match self {
            Class::L0 => "l0",
            Class::L1 => "l1",
        }
    }
}

/// `[sandbox]` (design §2.12; the owner's decisions 2 and 3).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SandboxConfig {
    /// The class of every `proc.run`: `l0` built in, so an upgrade changes
    /// nothing; `l1` runs every job in the sandbox.
    #[serde(default)]
    pub default: Class,
    /// Programs that always run in L1, as argv prefixes: an entry matches an
    /// argv that begins with it, the program by its base name
    /// (`["npm", "install"]`).
    #[serde(default)]
    pub l1_argv: Vec<Vec<String>>,
    /// More read-only paths in an L1 job's view (`~/.cargo`, `~/.rustup`),
    /// at the same paths. The system's directories are always there. One
    /// that does not exist is skipped, and the result says so.
    #[serde(default)]
    pub ro_paths: Vec<String>,
    /// An L1 job's processes.
    #[serde(default = "default_pids")]
    pub pids: u64,
    /// What an L1 job may write to scratch (its writes to the workspace), and
    /// to each of its `/tmp` and HOME.
    #[serde(default = "default_scratch_mb")]
    pub scratch_mb: u64,
    /// The largest file an L1 job may write (`RLIMIT_FSIZE`). What it prints
    /// is capped by `[tools] job_output_max_bytes`, as at L0.
    #[serde(default = "default_output_mb")]
    pub output_mb: u64,
    /// The hosts every L1 job may reach through its egress proxy (M4 18c),
    /// each `host:port` with a glob on the host (`*.crates.io:443`). Empty
    /// by default: no network. A call may name more, and then it waits.
    #[serde(default)]
    pub egress: Vec<String>,
}

fn default_pids() -> u64 {
    512
}
fn default_scratch_mb() -> u64 {
    1024
}
fn default_output_mb() -> u64 {
    64
}

impl Default for SandboxConfig {
    fn default() -> Self {
        Self {
            default: Class::L0,
            l1_argv: Vec::new(),
            ro_paths: Vec::new(),
            pids: default_pids(),
            scratch_mb: default_scratch_mb(),
            output_mb: default_output_mb(),
            egress: Vec::new(),
        }
    }
}

impl SandboxConfig {
    pub fn validate(&self) -> Result<()> {
        for (name, v, min) in [
            ("pids", self.pids, 1),
            ("scratch_mb", self.scratch_mb, 1),
            ("output_mb", self.output_mb, 1),
        ] {
            if v < min {
                bail!("sandbox.{name} = {v} is under {min}");
            }
        }
        if self.l1_argv.iter().any(|p| p.is_empty()) {
            bail!("sandbox.l1_argv has an empty entry: name a program");
        }
        if let Err(e) = crate::egress::check(&self.egress) {
            bail!("sandbox.egress has {e}, or *.crates.io:443 for every name under crates.io");
        }
        for p in &self.ro_paths {
            let e = crate::config::expand(p);
            let owned = ["/proc", "/sys", "/dev"].iter().any(|o| e.starts_with(o));
            if !e.is_absolute() || e == Path::new("/") || owned {
                bail!(
                    "sandbox.ro_paths has {p:?}: name an absolute path, not the root, /proc, /sys, \
                     or /dev"
                );
            }
        }
        Ok(())
    }
}

/// What a call's proposal binds about its job, so a confirmed call runs as
/// it was approved: its class (17b) and, in L1, its egress list (18c):
/// `[sandbox] egress`, and the hosts the call named.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Bound {
    pub class: Class,
    /// Empty at L0, and for an L1 job with no network.
    pub egress: Vec<String>,
}

impl Bound {
    /// What `p` binds.
    pub fn of(p: &Proposal) -> Self {
        Self {
            class: class_in(p),
            egress: crate::egress::bound(p),
        }
    }

    /// Names it in `p`'s policy context: the class for L1, and a list that
    /// is not empty.
    pub fn bind(&self, p: &mut Proposal) {
        bind_class(p, self.class);
        crate::egress::bind(p, &self.egress);
    }

    pub fn l1(&self) -> bool {
        self.class == Class::L1
    }
}

/// The proposal's key that names an L1 call's class. An L0 call's proposal
/// has none, so its digest is what it was before 17b.
const CLASS_KEY: &str = "class";

/// The class a proposal names: what a confirmed call runs in.
pub fn class_in(p: &Proposal) -> Class {
    match p.policy_context.get(CLASS_KEY).and_then(Value::as_str) {
        Some("l1") => Class::L1,
        _ => Class::L0,
    }
}

/// Names `class` in a proposal's policy context, for L1 alone.
pub fn bind_class(p: &mut Proposal, class: Class) {
    if class == Class::L1 {
        if let Some(m) = p.policy_context.as_object_mut() {
            m.insert(CLASS_KEY.into(), Value::String(class.as_str().into()));
        }
    }
}

/// The gate's decision for a call, and what its proposal binds (the gate in
/// `toolrun`): its class, and an L1 job's egress list, whose hosts beyond
/// `[sandbox] egress` are a notice that names them (18c). L1
/// runs at notify: the floor guards what an L1 job cannot reach, so it is
/// not asked. The operator's own word about the
/// tool still is (the owner, 2026-10-02, theseus-jfs6): a `[policy.tools]` line
/// for it, or a tightening, that asks makes an L1 call wait too, so the model
/// cannot step around it with `sandbox: true`. The inherited
/// `[policy].enforcement` is not that word, and never makes L1 wait. The
/// broker's grant comes next in the gate's order (`toolrun::order`), in both
/// classes: a call given a secret runs at no looser a posture than the
/// secret's (decision 15, theseus-w5op).
pub(crate) fn unbrokered(
    rt: &ToolRuntime,
    session: Option<&str>,
    tool: &dyn Tool,
    plan: &Plan,
    input: &Value,
    tightened: Option<crate::policy::Tightened<'_>>,
) -> (Decision, Bound) {
    let l1 = (tool.backend() == Backend::Job)
        .then(|| crate::rsi::own_tree::l1_of(rt, tool, plan, input))
        .flatten();
    match l1 {
        Some(why) => {
            let asked = crate::egress::asked(input);
            // A self session's sandboxed command does not carry the operator's list, only the
            // self builder's own, the registries (`rsi::deps::hosts`): the removal rule reads the same one.
            let ours = rt.sandbox.egress_for(rt, session);
            let (egress, beyond) = crate::egress::list(&ours, &asked);
            let d = l1_decision(rt, tool.name(), plan, &why, &egress, tightened);
            let d = crate::egress::gate(d, &beyond, tool.name(), &plan.summary);
            let bound = Bound {
                class: Class::L1,
                egress,
            };
            (d, bound)
        }
        None => (
            rt.policy.decide_with(tool, plan, tightened),
            Bound::default(),
        ),
    }
}

/// A planned call's decision as the gate's record keeps it, with an L1
/// call's class.
pub(crate) fn record((_, d, bound): &(Plan, Decision, Bound)) -> theseus_protocol::GateDecision {
    theseus_protocol::GateDecision {
        class: bound.l1().then(|| Class::L1.as_str().into()),
        ..d.record()
    }
}

/// What a job is given at its spawn (`toolrun`'s `run_job`): what the broker
/// grants its program, in both classes (theseus-w5op), the values in its
/// environment; and in L1 its view and limits.
pub(crate) async fn for_job(
    rt: &ToolRuntime,
    bound: &Bound,
    spec: &theseus_tools::JobSpec,
    set: &[&str],
    path: Option<&str>,
    ran_at: Posture,
    correlation_id: &str,
) -> (crate::broker::ForJob, Option<L1>) {
    // An AWS job session lasts the job's deadline (AWS design §3.5).
    let job = crate::broker::JobAws {
        correlation_id,
        lasts: std::time::Duration::from_secs(spec.timeout_secs + 60),
    };
    let granted = rt
        .broker
        .for_job_of(&spec.argv, set, &spec.cwd, path, ran_at, Some(job))
        .await;
    if !bound.l1() {
        return (granted, None);
    }
    let mut view = rt.sandbox.job_view();
    // The list its proposal binds, and no other (18c).
    view.egress.clone_from(&bound.egress);
    (granted, Some(view))
}

/// A job was launched: counted by class, and an L1 job's `sandbox.started`
/// recorded (its limits and read-only paths).
/// An L1 job is also listed as running, with its command, until the
/// returned guard drops (theseus-kpz1): its call holds it until the call
/// returns, by when the frame that carries its `tool.job_started` row is
/// written.
pub(crate) fn started<'a>(
    rt: &'a ToolRuntime,
    tc: &crate::toolrun::TurnCtx<'_>,
    correlation_id: &str,
    tool: &str,
    spec: &theseus_tools::JobSpec,
    args: &theseus_kernel::job::WrapperArgs,
) -> Option<Running<'a>> {
    let class = if args.sandbox.is_some() {
        Class::L1
    } else {
        Class::L0
    };
    rt.sandbox.count(class);
    let view = args.sandbox.as_ref()?;
    // The listing of a job that ended in the background is only ever pruned
    // here and by `sandbox.usage`: a daemon nobody asks still drops them.
    rt.sandbox
        .prune(|id| still_dispatched(tc.kernel.action(id)));
    let given: Vec<&str> = args.redact.iter().map(|(var, _)| var.as_str()).collect();
    tc.record(&crate::fact::sandbox::SandboxStarted {
        correlation_id,
        tool,
        argv: &spec.argv,
        cwd: &spec.cwd,
        view,
        sandbox: &rt.sandbox,
        given: &given,
    });
    Some(rt.sandbox.running(RunningJob {
        correlation_id: correlation_id.into(),
        session_id: tc.session_id.into(),
        tool: tool.into(),
        argv: spec.argv.clone(),
        started_at_ms: theseus_protocol::now_unix_ms(),
    }))
}

/// What a restart's adoption lists again (theseus-7yis; the owner's word of
/// 2026-11-12, "rebuild only on 1.0.6"): the L1 job the surviving action
/// describes, so a daemon that comes back to a job still running shows it
/// instead of reading an empty map.
///
/// A rebuild and not a say-so: the map keeps no field the record lacks. The
/// class comes from the proposal that bound the job (`Bound`, as the
/// dispatch read it), the command from the action's own call, and the
/// started time from its dispatch — the moment the wrapper was launched,
/// which is what `started` records for a job of this process. An L0 job is
/// `None`: the map never listed one, at launch or here.
pub(crate) fn adopted_job(
    a: &theseus_kernel::Action,
    bound: &Bound,
    tool: &str,
    argv: Vec<String>,
) -> Option<RunningJob> {
    if bound.class != Class::L1 {
        return None;
    }
    Some(RunningJob {
        correlation_id: a.correlation_id.to_string(),
        session_id: a.session_id.to_string(),
        tool: tool.into(),
        argv,
        started_at_ms: a.dispatched_at_ms.unwrap_or(a.planned_at_ms),
    })
}

/// Lists [`adopted_job`]'s job for as long as it runs. The listing is kept
/// at once — the job runs past the call that adopted it, as a background
/// job's does — so `prune` ends it with its action and nothing else does.
pub(crate) fn adopt(
    rt: &ToolRuntime,
    tc: &crate::toolrun::TurnCtx<'_>,
    a: &theseus_kernel::Action,
    bound: &Bound,
    tool: &str,
    argv: Vec<String>,
) -> bool {
    let Some(job) = adopted_job(a, bound, tool, argv) else {
        return false;
    };
    // As at a launch: a daemon nobody asks still drops what has ended.
    rt.sandbox
        .prune(|id| still_dispatched(tc.kernel.action(id)));
    rt.sandbox.running(job).keep();
    true
}

/// Whether a listed job's action still runs: dispatched. Any other state
/// has ended it, `outcome_unknown` (a lost wrapper) included, which
/// `is_settled` leaves out; no action at all too. An action the store cannot
/// be read for stays listed.
pub(crate) fn still_dispatched(action: anyhow::Result<Option<theseus_kernel::Action>>) -> bool {
    match action {
        Ok(a) => a.is_some_and(|a| a.state == theseus_kernel::ActionState::Dispatched),
        Err(_) => true,
    }
}

/// An L1 job listed as running (`Sandbox::running`), until this drops, or
/// for as long as it runs once `keep` was called.
pub(crate) struct Running<'a> {
    sandbox: &'a Sandbox,
    correlation_id: String,
    kept: AtomicBool,
}

impl Running<'_> {
    /// The job goes on past its call (a background exit): its entry stays
    /// listed when this drops, and `Sandbox::prune` ends it with the job's
    /// action. An atomic, for the `&Launched` the batch's background exit has.
    pub(crate) fn keep(&self) {
        self.kept.store(true, Ordering::Relaxed);
    }
}

impl Drop for Running<'_> {
    fn drop(&mut self) {
        if !self.kept.load(Ordering::Relaxed) {
            self.sandbox
                .running
                .lock()
                .unwrap()
                .remove(&self.correlation_id);
        }
    }
}

/// An L1 call's decision: notify (decision 1), unless the operator's own
/// word about the tool asks: its `[policy.tools]` line, or a tightening
/// (theseus-jfs6). Neither makes it looser than notify.
fn l1_decision(
    rt: &ToolRuntime,
    tool: &str,
    plan: &Plan,
    why: &str,
    egress: &[String],
    tightened: Option<crate::policy::Tightened<'_>>,
) -> Decision {
    let own = rt
        .policy
        .tools
        .get(tool)
        .map(|p| (*p, format!("[policy.tools] \"{tool}\" = {}", p.as_str())));
    let base = own.unwrap_or((Posture::Notify, format!("L1: {why}")));
    let now = crate::policy::ToolPolicy::now_from(base, tightened);
    if now.posture < Posture::Approve {
        return decision(tool, why, egress);
    }
    Decision {
        posture: Posture::Approve,
        reason: format!(
            "{}: {tool} — approve (L1: {why}; {})",
            plan.summary,
            now.why()
        ),
        notify: None,
        floor: false,
        granted: None,
        outside: vec![],
    }
}

/// L1's posture (decision 1): notify, whatever the floor and the lists say,
/// since an L1 job can reach none of what they guard. `why` is what chose
/// L1; `egress` is the job's list, which the rule names (18c). A secret the
/// broker grants it comes after (`decide`), as L0's does.
pub fn decision(tool: &str, why: &str, egress: &[String]) -> Decision {
    let reach = theseus_protocol::sandbox::reach(egress);
    let rule = format!("{tool} — notify (L1: {why}; {reach}, writes to scratch)");
    Decision {
        posture: Posture::Notify,
        reason: rule.clone(),
        notify: Some(Notice {
            kind: "notify".into(),
            setting: format!("L1: {why}"),
            rule,
        }),
        floor: false,
        granted: None,
        outside: vec![],
    }
}

/// What an L1 job started with, as its result's head and its narrative say
/// it: `no secret`, or `given GH_TOKEN`, the variables its program's grants
/// gave it at its launch. Names only, never a value.
pub fn given(vars: &[&str]) -> String {
    match vars {
        [] => "no secret".into(),
        _ => format!("given {}", crate::broker::and(vars)),
    }
}

/// An L1 job's lines at the head of its result (design §2.11): where it
/// ran, what it was given at its launch (the wrapper's `granted`, names
/// only), and what it wrote to scratch, the size limit it met, or why it
/// could not start. Empty for an L0 job.
pub fn result_lines(detail: &Value) -> String {
    let Some(sb) = detail.get("sandbox").filter(|s| s["class"] == "l1") else {
        return String::new();
    };
    let granted: Vec<&str> = sb["granted"]
        .as_array()
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let mut lines = Vec::new();
    match sb.get("error") {
        Some(e) => lines.push(format!(
            "[it could not start in L1, the sandbox: {}: {}. It did not run, in L1 or at L0]",
            e["stage"].as_str().unwrap_or("?"),
            e["error"].as_str().unwrap_or("?")
        )),
        None => lines.push(format!(
            "[ran in L1, the sandbox: {}, {}; {}]",
            crate::egress::reach_words(detail),
            given(&granted),
            detail
                .pointer("/scratch/summary")
                .and_then(Value::as_str)
                .unwrap_or("what it wrote to scratch was not reported, and is discarded")
        )),
    }
    lines.extend(crate::egress::lines(detail));
    if crate::egress::limit_hits(detail)
        .iter()
        .any(|(l, _)| l == "scratch_mb")
    {
        lines.push(
            "[L1: what it wrote to scratch reached its limit ([sandbox] scratch_mb): no more can \
             be written there]"
                .into(),
        );
    }
    if sb["output_capped"] == true {
        lines.push(
            "[L1: it wrote a file past its size limit ([sandbox] output_mb), and was stopped \
             there (SIGXFSZ)]"
                .into(),
        );
    }
    for l in sb["lowered"].as_array().into_iter().flatten() {
        lines.push(format!(
            "[L1: {} was set to {} and not the {} it is configured with, the most the process it \
             runs under may give it]",
            match l["limit"].as_str() {
                Some("pids") => "its process limit ([sandbox] pids)".to_string(),
                Some("output_mb") => "its file size limit ([sandbox] output_mb, in MB)".to_string(),
                other => other.unwrap_or("a limit").to_string(),
            },
            l["got"],
            l["asked"]
        ));
    }
    // What the hidden list's inode walk covered, and what it did not
    // (quft-hidden-bind). The words are the sandbox's own
    // (`theseus_sandbox::Residue::say`), carried through the wrapper's
    // `detail.sandbox.residue`, so a bounded walk says here that it was
    // bounded and that a clean walk proves no absence.
    if let Some(said) = sb["residue"].as_str().filter(|s| !s.is_empty()) {
        lines.push(said.to_string());
    }
    if let Some(a) = sb["skipped"].as_array().filter(|a| !a.is_empty()) {
        let names: Vec<&str> = a.iter().filter_map(Value::as_str).collect();
        lines.push(format!(
            "[L1: [sandbox] ro_paths it was not given, since they do not exist: {}]",
            names.join(", ")
        ));
    }
    lines.join("\n") + "\n"
}

/// What an L1 job's completion `detail` says of its launch at `at_ms`, as
/// health keeps the last one and `theseusd check` reports its self-test's
/// (theseus-gyin): whether it started in L1, or why not; how long the start
/// took; and what it found. None for an L0 job.
pub fn launch_of(detail: &Value, at_ms: u64) -> Option<SandboxLaunch> {
    let sb = detail.get("sandbox").filter(|s| s["class"] == "l1")?;
    let why = sb.get("error").map(|e| {
        format!(
            "{}: {}",
            e["stage"].as_str().unwrap_or("?"),
            e["error"].as_str().unwrap_or("?")
        )
    });
    Some(SandboxLaunch {
        ok: why.is_none(),
        at_ms,
        why,
        start_ms: sb["start_us"].as_u64().map(|us| us as f64 / 1000.0),
        sys: sb["sys"].as_bool(),
        lo: sb["lo"].as_bool(),
        skipped: sb["skipped"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|s| s.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default(),
    })
}

/// Credentials an `ro_paths` entry or a workspace root could bind: hidden in
/// every view, as the floor is, since an L1 job reads at notify what L0 would
/// ask for. Since 1.0.4 retired the approve list this is the only cover they
/// have in a view. `~/.cargo` holds crates.io's
/// token after `cargo login`; `~/.aws` the operator's AWS keys, profiles, and
/// cached sessions, so the job session an `aws` grant gives an L1 job is the
/// only AWS credential it holds (18e). Each at its real path, as the view
/// binds what holds it.
///
/// **Hidden is not the same as covered, and these three are where the
/// difference shows** (theseus-3i6d1). The view covers an entry that resolves
/// to something and skips one that resolves to nothing, and a bind of the
/// host's tree is a live window: a credential file that did not exist when the
/// view was built is readable by a running job once it is written, at a path
/// inside a bind. The template's own `[sandbox] ro_paths = ["~/.cargo",
/// "~/.rustup"]` is that case exactly, so on a machine where `cargo login`
/// has not run there is no cover to make and nothing to make it on: a
/// read-only bind forbids a mount target. `theseus_sandbox::view::mask`'s doc
/// holds the window, what bounds it, and what is not built.
const CREDENTIALS: [&str; 3] = [
    "~/.cargo/credentials",
    "~/.cargo/credentials.toml",
    "~/.aws",
];

/// The owner's terminal multiplexers' control sockets, which can type into his
/// own panes (Tabitha's mask design, 2026-12-05): Rex's runtime directory and
/// herdr's, covered whole so that a server that starts after a job does is out
/// of its reach too, and a socket `HERDR_SOCKET_PATH` names. One that is not
/// there is passed over when the mask is made.
pub fn multiplexers() -> Vec<PathBuf> {
    let config =
        env_path("XDG_CONFIG_HOME").or_else(|| env_path("HOME").map(|h| h.join(".config")));
    let mut out = vec![runtime_dir().join("rex")];
    out.extend(config.map(|c| c.join("herdr")));
    out.extend(env_path("HERDR_SOCKET_PATH"));
    // A tmux server's socket where `$TMUX` names one outside tmux's own directory (which is the
    // child's own: `private_dirs`), and screen's directory, whoever's servers are in it.
    out.extend(
        std::env::var("TMUX")
            .ok()
            .and_then(|t| t.split(',').next().map(PathBuf::from)),
    );
    out.push(PathBuf::from("/run/screen"));
    out.retain(|p| p.is_absolute());
    out
}

/// The 1Password CLI's daemon socket, `op-daemon.sock` in the runtime
/// directory, beside its credentials in `~/.config/op` (which are on the
/// floor): a shell child that reached it could ask the vault's program for
/// what it holds. The mask covers it; the floor does not name it, since no
/// file tool is given a socket (Tabitha's ruling of 2026-12-05 13:35).
pub fn vault_daemon_socket() -> PathBuf {
    runtime_dir().join("op-daemon.sock")
}

/// This user's runtime directory: `XDG_RUNTIME_DIR`, or `/run/user/<uid>`.
fn runtime_dir() -> PathBuf {
    // SAFETY: geteuid cannot fail.
    let uid = unsafe { libc::geteuid() };
    env_path("XDG_RUNTIME_DIR").unwrap_or_else(|| PathBuf::from(format!("/run/user/{uid}")))
}

/// The variable `k` as a path, when it is set and not empty.
fn env_path(k: &str) -> Option<PathBuf> {
    std::env::var_os(k)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// L1's state in a daemon: its settings, the view a job gets, the last L1
/// launch heard of, why L1 refuses every job here (a root daemon), and the
/// jobs by class.
pub struct Sandbox {
    pub cfg: SandboxConfig,
    view: Mutex<L1>,
    /// The newest L1 launch whose job's completion this daemon has read
    /// (theseus-gyin), by its launch time.
    last: Mutex<Option<SandboxLaunch>>,
    /// `theseus_sandbox::refused_here`, asked once: L1 refuses every job of
    /// a daemon that runs as root (theseus-pv6i).
    refuses: Option<&'static str>,
    started: [AtomicU64; 2],
    /// Since the start (18c): connections out, bytes up and down, and
    /// refusals; and the latest refusal's words.
    egress: [AtomicU64; 4],
    refused_last: Mutex<Option<String>>,
    /// Where an L1 job's start time and the limits it reached are counted
    /// (theseus-zupk), once the core has built its telemetry.
    telemetry: std::sync::OnceLock<crate::telemetry::Telemetry>,
    /// The L1 jobs that run, by correlation id, for `sandbox.usage`
    /// (theseus-kpz1): listed from the launch until the call returns, or, for
    /// a job that went on in the background, until its action ends
    /// (`prune`). In memory only: the row is the record.
    running: Mutex<std::collections::BTreeMap<String, RunningJob>>,
    /// What the light mask hides from a shell child at L0 (2026-12-05,
    /// `theseus_kernel::mask`): the floor, and what `hide` adds (the daemon's
    /// socket, a soul the book names). Not `CREDENTIALS`: L0 keeps the
    /// operator's own credentials, as it always has.
    mask: Mutex<Vec<PathBuf>>,
    /// The directories the light mask shows but for some of their entries that `veil` adds, beside
    /// those of this process's home (`doors::home_covers`).
    veiled: Mutex<Vec<theseus_kernel::mask::Veil>>,
    /// The signing door every masked shell child gets, once the daemon serves it (issue 79,
    /// `crate::signing`): shown where its gpg looks for the agent.
    door: Mutex<Option<theseus_kernel::mask::MaskDoor>>,
    /// With `[signing]` naming a key: each masked child's GnuPG home, as its own environment names
    /// it, has its agent's key files and sockets covered (`mask_for`; review r2's B1).
    gnupg: AtomicBool,
    /// Paths every masked shell child sees held in place (`MaskSpec::pin`): with `[signing]`
    /// naming a key, gpg-agent's home and the files it reads its configuration from
    /// (`signing::agent_pins`; the final read's B1).
    pinned: Mutex<Vec<PathBuf>>,
}

impl Sandbox {
    /// `roots` are the workspace's; every `floor` path goes on the hidden
    /// list, whichever bind would otherwise show it. What the view then does
    /// with the list, and what it cannot promise about a path that is not
    /// there yet, is `theseus_sandbox::view::mask`'s doc.
    pub fn new(cfg: &SandboxConfig, roots: &[PathBuf], floor: &[PathBuf]) -> Self {
        let canon =
            |p: &str| theseus_tools::paths::canonical_best_effort(&crate::config::expand(p));
        // The sandbox takes absolute paths alone, each once.
        let mut hidden: Vec<PathBuf> = Vec::new();
        for p in floor
            .iter()
            .filter_map(|p| std::path::absolute(p).ok())
            .chain(CREDENTIALS.iter().map(|p| canon(p)))
            .filter(|p| p.is_absolute())
        {
            if !hidden.contains(&p) {
                hidden.push(p);
            }
        }
        // The light mask's list: the floor alone, each once (`mask`).
        let mut mask: Vec<PathBuf> = Vec::new();
        for p in floor.iter().filter_map(|p| std::path::absolute(p).ok()) {
            if !mask.contains(&p) {
                mask.push(p);
            }
        }
        let view = L1 {
            workspace: roots.to_vec(),
            ro_paths: cfg.ro_paths.iter().map(|p| canon(p)).collect(),
            hidden,
            limits: theseus_sandbox_limits(cfg),
            // Each job's own, from its proposal (`for_job`).
            egress: Vec::new(),
            egress_dns: crate::egress::test_dns(),
            // Only a self builder's view sets `rw` (`with_builder_folder`); no view grants a facility.
            rw: Vec::new(),
            facilities: theseus_sandbox::Facilities::NONE,
        };
        Self {
            cfg: cfg.clone(),
            view: Mutex::new(view),
            last: Mutex::default(),
            refuses: theseus_sandbox::refused_here(),
            started: [AtomicU64::new(0), AtomicU64::new(0)],
            egress: Default::default(),
            refused_last: Mutex::default(),
            telemetry: std::sync::OnceLock::new(),
            mask: Mutex::new(mask),
            veiled: Mutex::default(),
            running: Mutex::default(),
            door: Mutex::default(),
            gnupg: AtomicBool::new(false),
            pinned: Mutex::default(),
        }
    }

    /// From now on, every masked child's GnuPG home has its agent's key files and sockets covered
    /// (`mask_for`): `[signing]` names a key (issue 79).
    pub fn cover_gnupg_homes(&self) {
        self.gnupg.store(true, Ordering::Relaxed);
    }

    /// [`Self::mask`] for a child whose environment is `env`: with `[signing]` naming a key, the
    /// GnuPG home `env` names covered too, its agent's key files and sockets, or the whole home
    /// where the agent keeps its sockets there (`signing::home_covers`). So whatever home a job runs
    /// with, from its login shell or its own call, is covered from its first moment (review r2's
    /// B1), and not only the one the setup found. What of it is a directory not there yet is made
    /// first (`signing::settled_env_covers`: a link's directory too), so a cover holds from the
    /// child's start and no path appears in it later (reviews r3's and r4's B2).
    pub fn mask_for(&self, env: &[(String, String)]) -> theseus_kernel::mask::MaskSpec {
        let mut spec = self.mask();
        if self.gnupg.load(Ordering::Relaxed) {
            let covered = spec.hide.clone();
            for p in crate::signing::settled_env_covers(env, &covered) {
                let Ok(p) = std::path::absolute(&p) else {
                    continue;
                };
                if !spec.hide.contains(&p) {
                    spec.hide.push(p);
                }
            }
        }
        spec
    }

    /// The signing door, from now on in every mask (`crate::signing`); `dir`, where its socket
    /// is, is hidden from every masked child and view, so no job can put a socket of its own there.
    pub fn open_door(&self, door: theseus_kernel::mask::MaskDoor, dir: PathBuf) {
        self.hide(dir);
        *self.door.lock().unwrap() = Some(door);
    }

    /// List `job` as running until the returned guard drops.
    pub(crate) fn running(&self, job: RunningJob) -> Running<'_> {
        let correlation_id = job.correlation_id.clone();
        self.running
            .lock()
            .unwrap()
            .insert(correlation_id.clone(), job);
        Running {
            sandbox: self,
            correlation_id,
            kept: AtomicBool::new(false),
        }
    }

    /// Drops the listed jobs `running` says have ended. A job that went on
    /// in the background outlives the call whose guard listed it, and
    /// nothing in a sandbox knows when it ends: the kernel's action does
    /// (cancel, wrapper lost and a deadline each settle it), so the caller
    /// brings that, `still_dispatched`. The kernel is read with the list
    /// unlocked.
    pub(crate) fn prune(&self, running: impl Fn(&str) -> bool) {
        let ids: Vec<String> = self.running.lock().unwrap().keys().cloned().collect();
        let ended: Vec<String> = ids.into_iter().filter(|id| !running(id)).collect();
        if !ended.is_empty() {
            let mut list = self.running.lock().unwrap();
            for id in &ended {
                list.remove(id);
            }
        }
    }

    /// A job's egress, counted for health (18c), once its result is written.
    pub fn egress_seen(&self, s: &theseus_sandbox::egress::Summary) {
        let sum = |f: fn(&theseus_sandbox::egress::Reached) -> u64| -> u64 {
            s.hosts.iter().map(f).sum()
        };
        let refused: u64 = s.refused.iter().map(|r| r.count).sum();
        for (i, n) in [
            sum(|h| h.connections),
            sum(|h| h.up),
            sum(|h| h.down),
            refused,
        ]
        .into_iter()
        .enumerate()
        {
            self.egress[i].fetch_add(n, Ordering::Relaxed);
        }
        if let Some(r) = s.refused.last() {
            *self.refused_last.lock().unwrap() = Some(r.why.clone());
        }
    }

    /// The telemetry that counts L1's starts and limit hits, once the core
    /// has built it.
    pub fn export_to(&self, telemetry: crate::telemetry::Telemetry) {
        let _ = self.telemetry.set(telemetry);
    }

    /// An L1 job's result, counted once where its rows are written
    /// (`egress::record` in a turn, `egress::announce` for a late result,
    /// `egress::seen` for a cancel's answer), and
    /// not where health reads a launch, which any result may do again and in
    /// any order: its start (`theseus.job.start_ms`) and each limit it
    /// reached (`theseus.sandbox.limit_hits`). An L0 job's detail has neither.
    pub fn counted(&self, detail: &Value) {
        let Some(t) = self.telemetry.get() else {
            return;
        };
        if let Some(us) = detail["sandbox"]["start_us"]
            .as_u64()
            .filter(|_| detail["sandbox"]["class"] == "l1")
        {
            t.record_job_start("l1", us as f64 / 1000.0);
        }
        for (limit, _) in crate::egress::limit_hits(detail) {
            t.record_sandbox_limit(&limit);
        }
    }

    /// One more path no view may show, and no masked shell child either: the
    /// daemon's socket, once known, and a soul the book names.
    pub fn hide(&self, p: PathBuf) {
        let Ok(p) = std::path::absolute(&p) else {
            return;
        };
        let mut v = self.view.lock().unwrap();
        if !v.hidden.contains(&p) {
            v.hidden.push(p.clone());
        }
        let mut m = self.mask.lock().unwrap();
        if !m.contains(&p) {
            m.push(p);
        }
    }

    /// What a shell child at L0 is masked from (2026-12-05): Theseus's floor,
    /// the copies kept beside its paths that are there now (a cold copy of a
    /// store, a backup of the bindings or the config file:
    /// `toolrun::copies_beside`, read again at every call), its socket, the
    /// 1Password CLI's daemon socket ([`vault_daemon_socket`]), the owner's
    /// terminal multiplexers' control sockets ([`multiplexers`]) and every
    /// other door to something outside the mask that would run or read for it
    /// ([`doors`]); the runtime and tmux directories, which it gets empty
    /// and of its own ([`private_dirs`]), with the signing door shown in the
    /// runtime directory once the daemon serves one (`open_door`, issue 79); and OpenClaw's
    /// home, which it sees but for its credentials ([`home_covers`], issue 77 line 1). Paths
    /// only; the wrapper makes the covers of those that are there when the child starts
    /// (`theseus_kernel::mask`).
    pub fn mask(&self) -> theseus_kernel::mask::MaskSpec {
        let mut hide = self.mask.lock().unwrap().clone();
        let copies = crate::toolrun::copies_beside(&hide);
        let home = home_covers();
        let more = multiplexers()
            .into_iter()
            .chain([vault_daemon_socket()])
            .chain(doors())
            .chain(home.hide);
        for p in copies.into_iter().chain(more) {
            if p.is_absolute() && !hide.contains(&p) {
                hide.push(p);
            }
        }
        let mut veil = self.veiled.lock().unwrap().clone();
        veil.extend(home.veils);
        theseus_kernel::mask::MaskSpec {
            hide,
            private: private_dirs(),
            veil,
            doors: self.door.lock().unwrap().iter().cloned().collect(),
            pin: self.pinned.lock().unwrap().clone(),
            read_only: Vec::new(),
            overlay: Vec::new(),
        }
    }

    /// One more path every masked shell child sees held in place from now on (`MaskSpec::pin`): a
    /// file as it is but read-only, a directory that cannot be moved or replaced.
    pub fn pin(&self, p: PathBuf) {
        let Ok(p) = std::path::absolute(&p) else {
            return;
        };
        let mut v = self.pinned.lock().unwrap();
        if !v.contains(&p) {
            v.push(p);
        }
    }

    /// One more directory a masked shell child sees but for some of its entries (issue 77, line 1),
    /// as `hide` adds a path: what [`home_covers`] veils of the daemon's own home is added at each spawn.
    pub fn veil(&self, v: theseus_kernel::mask::Veil) {
        let mut list = self.veiled.lock().unwrap();
        if !list.contains(&v) {
            list.push(v);
        }
    }

    /// Why a `proc.run` of `argv` with `input` runs in L1, or `None`: L0.
    pub fn l1_for(&self, argv: &[String], input: &Value) -> Option<String> {
        if self.cfg.default == Class::L1 {
            return Some("[sandbox] default = \"l1\"".into());
        }
        let n = crate::policy::normalized_argv(argv);
        if let Some(p) = self
            .cfg
            .l1_argv
            .iter()
            .find(|p| crate::policy::prefix_match(&n, p))
        {
            return Some(format!("[sandbox] l1_argv names `{}`", p.join(" ")));
        }
        match input.get("sandbox") {
            Some(Value::Bool(true)) => Some("the call asked for it with sandbox: true".into()),
            // `sandbox: { egress: [...] }` (18c) asks for L1 too.
            Some(Value::Object(_)) => Some("the call asked for it with sandbox: { … }".into()),
            _ => None,
        }
    }

    /// The list an L1 call of `session` starts from: `[sandbox] egress`, the operator's, or for a
    /// self session never that. A self builder (`own_tree::builder_path`: its item's tree is open,
    /// and its build folder is no link) gets the package registries (`rsi::deps::hosts::egress`), a
    /// closed list in code; any other self session, a review for one, gets no network. Reading a list is as good as the question it is asked:
    /// the removal rule reads this same one (`rsi::own_removals`).
    pub(crate) fn egress_for(&self, rt: &ToolRuntime, session: Option<&str>) -> Vec<String> {
        match session {
            Some(s) if crate::rsi::own_tree::is_self(rt, s) => {
                match crate::rsi::own_tree::builder_path(rt, s) {
                    Some(_) => crate::rsi::deps::hosts::egress(),
                    None => Vec::new(),
                }
            }
            _ => self.cfg.egress.clone(),
        }
    }

    /// A job started, by class (health's `jobs_l0`, `jobs_l1`).
    pub fn count(&self, class: Class) {
        self.started[class as usize].fetch_add(1, Ordering::Relaxed);
    }

    /// Why L1 refuses every job here (a root daemon), or `None`: what a self
    /// build asks before it starts (`rsi::pr`), health's own line.
    pub fn refusal(&self) -> Option<&'static str> {
        self.refuses
    }

    /// The view and limits for an L1 job.
    pub fn job_view(&self) -> L1 {
        self.view.lock().unwrap().clone()
    }

    /// What a job's limits are, in words: `512 processes, 1024 MB of
    /// scratch`.
    pub fn limits_line(&self) -> String {
        format!(
            "{} processes, {} MB of scratch",
            self.cfg.pids, self.cfg.scratch_mb
        )
    }

    /// An L1 job's completion, read (`launch_of`, launched at `at_ms`):
    /// health's last launch when it is the newest heard of (theseus-gyin).
    /// An L0 job's says nothing.
    pub fn launched(&self, detail: &Value, at_ms: u64) {
        let Some(l) = launch_of(detail, at_ms) else {
            return;
        };
        let mut last = self.last.lock().unwrap();
        if last.as_ref().is_none_or(|p| p.at_ms <= l.at_ms) {
            *last = Some(l);
        }
    }

    /// `theseusd check`'s self-test, on demand (theseus-gyin): `/bin/true`
    /// in L1 over the view a job gets, started as a job starts, on a thread
    /// that lives until it ends. A serving daemon never runs it.
    pub async fn self_test(&self) -> SandboxLaunch {
        let view = self.job_view();
        let at_ms = theseus_protocol::now_unix_ms();
        let detail = tokio::task::spawn_blocking(move || theseus_kernel::job::self_test(&view))
            .await
            .unwrap_or_else(|e| {
                serde_json::json!({"sandbox": {"class": "l1",
                    "error": {"stage": "running the self-test", "error": e.to_string()}}})
            });
        launch_of(&detail, at_ms).unwrap_or_default()
    }

    pub fn health(&self) -> SandboxHealth {
        SandboxHealth {
            default: self.cfg.default.as_str().into(),
            l1_argv: self.cfg.l1_argv.iter().map(|a| a.join(" ")).collect(),
            pids: self.cfg.pids,
            scratch_mb: self.cfg.scratch_mb,
            output_mb: self.cfg.output_mb,
            last_launch: self.last.lock().unwrap().clone(),
            refuses: self.refuses.map(str::to_string),
            jobs_l0: self.started[0].load(Ordering::Relaxed),
            jobs_l1: self.started[1].load(Ordering::Relaxed),
            egress: crate::egress::health_list(&self.cfg.egress),
            egress_connections: self.egress[0].load(Ordering::Relaxed),
            egress_up: self.egress[1].load(Ordering::Relaxed),
            egress_down: self.egress[2].load(Ordering::Relaxed),
            egress_refused: self.egress[3].load(Ordering::Relaxed),
            egress_last_refused: self.refused_last.lock().unwrap().clone(),
        }
    }

    /// `sandbox.usage`: the L1 jobs running now, with their commands
    /// (theseus-kpz1), read now.
    pub fn usage(&self) -> theseus_protocol::sandbox::SandboxUsage {
        theseus_protocol::sandbox::SandboxUsage {
            at_ms: theseus_protocol::now_unix_ms(),
            running: self.running.lock().unwrap().values().cloned().collect(),
        }
    }
}

/// The template's `[sandbox]`, un-commented (`config.rs`'s
/// `example_template_uncommented_still_parses`): L0 by default (17b), the
/// commented `l1_argv` real, and the commented egress list (18c) that reaches
/// Rust's registry and GitHub, every entry one the proxy matches.
#[cfg(test)]
pub(crate) fn the_templates_sandbox_section(s: &SandboxConfig) {
    assert_eq!(s.default, Class::L0);
    assert_eq!(s.l1_argv[0], ["npm", "install"]);
    assert_eq!(s.ro_paths, ["~/.cargo", "~/.rustup"]);
    assert_eq!(s.pids, 512);
    let egress = crate::egress::check(&s.egress).unwrap();
    for (host, port) in [
        ("index.crates.io", 443),
        ("static.crates.io", 443),
        ("api.github.com", 443),
    ] {
        assert!(egress.iter().any(|a| a.permits(host, port)), "{host}");
    }
    assert!(!egress.iter().any(|a| a.permits("pypi.org", 443)));
    // As written, with the line commented, an L1 job has no network.
    assert!(crate::Config::example().sandbox.egress.is_empty());
}

/// `proc.run` as this host offers it (theseus-n88g.13): where L1 refuses every
/// job (`refused`, a root daemon's), the schema carries no `sandbox` input, so
/// a model is not asked for a tier that would only fail. Nothing else about
/// the tool changes, and a call that names it anyway still fails and says why.
pub fn offer(r: &mut theseus_tools::Registry, refused: Option<&str>) {
    if refused.is_some() {
        r.register(std::sync::Arc::new(
            theseus_tools::proc::Run::without_sandbox(),
        ));
    }
}

/// `[sandbox]`'s limits as the sandbox takes them. `/tmp`, `/dev/shm`, and
/// HOME are each capped as scratch is (17a's `tmp_mb`, no key of its own).
fn theseus_sandbox_limits(cfg: &SandboxConfig) -> theseus_sandbox::Limits {
    theseus_sandbox::Limits {
        scratch_mb: cfg.scratch_mb,
        tmp_mb: cfg.scratch_mb,
        output_mb: cfg.output_mb,
        pids: cfg.pids,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The light mask's list (2026-12-05): the floor it was made with, what
    /// `hide` adds (the daemon's socket), the copies kept beside a floor path
    /// that are there at the call (one made after the sandbox was, too), the
    /// 1Password CLI's daemon socket, the owner's multiplexers', the other
    /// doors out (`doors`), and the directories made the child's own.
    #[test]
    fn the_mask_names_the_floor_its_copies_and_the_owners_sockets() {
        let d = tempfile::tempdir().unwrap();
        let state = d.path().canonicalize().unwrap();
        std::fs::create_dir(state.join("store")).unwrap();
        let sandbox = Sandbox::new(&Default::default(), &[], &[state.join("store")]);
        let cold = state.join("store-cold-20261201-0101-format60");
        std::fs::create_dir(&cold).unwrap();
        std::fs::create_dir(state.join("storefront")).unwrap();
        sandbox.hide(state.join("theseus.sock"));
        let spec = sandbox.mask();
        let hide = &spec.hide;
        let named = [state.join("store"), cold, state.join("theseus.sock")];
        for p in named
            .into_iter()
            .chain([vault_daemon_socket()])
            .chain(multiplexers())
            .chain(["/run/docker.sock", "/run/WSL"].map(PathBuf::from))
        {
            assert!(hide.contains(&p), "{p:?}: {hide:?}");
        }
        assert!(!hide.contains(&state.join("storefront")), "{hide:?}");
        // The runtime and tmux directories are the child's own, empty and writable.
        assert_eq!(spec.private, private_dirs());
        // The other agents' credentials and control files of this process's home, by their names
        // (`doors::agent_credentials`; Tabitha's ruling of 16:45).
        if let Some(home) = env_path("HOME") {
            let covers = agent_credentials(&home);
            for p in covers.hide {
                assert!(hide.contains(&p), "{p:?}: {hide:?}");
            }
            // OpenClaw's home is veiled, not covered whole (issue 77, line 1).
            for v in covers.veils {
                assert!(!hide.contains(&v.dir), "{:?}: {hide:?}", v.dir);
                assert!(spec.veil.contains(&v), "{v:?}: {:?}", spec.veil);
            }
        }
        assert_eq!(
            vault_daemon_socket().file_name(),
            Some(std::ffi::OsStr::new("op-daemon.sock"))
        );
    }

    /// Where L1 refuses every job, `proc.run` is not offered a `sandbox` input;
    /// where it can run, the schema is the default one (theseus-n88g.13).
    #[test]
    fn proc_run_offers_the_sandbox_only_where_l1_can_run() {
        let schema = |refused: Option<&str>| {
            let mut r = theseus_tools::default_registry();
            offer(&mut r, refused);
            r.get(PROC_RUN).unwrap().input_schema()
        };
        assert!(schema(None)["properties"]["sandbox"].is_object());
        let root = schema(Some("a root daemon"));
        assert!(root["properties"]["sandbox"].is_null(), "{root}");
        assert!(root["properties"]["argv"].is_object());
    }

    /// An action as a restart finds one: dispatched, its job still running.
    fn dispatched(corr: &str, class: Class) -> theseus_kernel::Action {
        // The gate binds the class in the proposal's policy context, so the
        // fixture starts with the object the dispatch's own proposal has.
        let mut p = theseus_kernel::Proposal {
            tool: "proc.run".into(),
            policy_context: json!({}),
            ..Default::default()
        };
        bind_class(&mut p, class);
        assert_eq!(class_in(&p), class, "the fixture binds what it says");
        theseus_kernel::Action {
            correlation_id: corr.into(),
            schema: 2,
            execution_id: "exe_0000a1b2c3".into(),
            session_id: "ses_0000d4e5f6".into(),
            tool: "proc.run".into(),
            args_digest: String::new(),
            proposal: Some(p),
            resource: None,
            retry_class: theseus_kernel::RetryClass::NonRepeatable,
            state: theseus_kernel::ActionState::Dispatched,
            deadline_at_ms: 0,
            planned_at_ms: 1_000,
            authorized_at_ms: None,
            dispatched_at_ms: Some(2_000),
            settled_at_ms: None,
            external_op_id: None,
            result_ref: None,
            confirm: None,
            cancel: None,
            verdict: None,
            reservation_id: None,
            reserved_micros: 0,
            resolution: None,
            completions_seen: 0,
            detail: None,
            parent: None,
        }
    }

    /// A restart reads the running map empty while the job it describes is
    /// still running (theseus-7yis): what the adoption lists again is the
    /// job the action and its proposal already hold, started when its
    /// wrapper was dispatched, and an L0 job is listed by neither path.
    #[test]
    fn an_adopted_l1_job_is_listed_again_from_its_own_action() {
        let argv = ["bash", "-lc", "cargo build"].map(String::from).to_vec();
        let l1 = dispatched("cor_a1b2c3", Class::L1);
        let job = adopted_job(
            &l1,
            &Bound::of(l1.proposal.as_ref().unwrap()),
            "proc.run",
            argv.clone(),
        )
        .expect("an L1 job the restart adopted is listed");
        assert_eq!(
            (
                job.correlation_id.as_str(),
                job.session_id.as_str(),
                job.tool.as_str(),
                job.started_at_ms
            ),
            ("cor_a1b2c3", "ses_0000d4e5f6", "proc.run", 2_000),
            "every field is the action's own, the started time its dispatch"
        );
        assert_eq!(job.argv, argv, "its command, as the row has it");

        let l0 = dispatched("cor_d4e5f6", Class::L0);
        assert_eq!(
            adopted_job(
                &l0,
                &Bound::of(l0.proposal.as_ref().unwrap()),
                "proc.run",
                argv.clone()
            ),
            None,
            "an L0 job is in no running map, at a launch or at an adoption"
        );
        // A dispatched action with nothing bound at all reads as L0.
        assert_eq!(adopted_job(&l1, &Bound::default(), "proc.run", argv), None);
    }

    /// The listing an adoption makes outlives the call that made it (the job
    /// runs on in the background) and leaves when its action does, which is
    /// what `prune` reads: so a job adopted once is not listed for ever.
    #[test]
    fn an_adopted_jobs_listing_outlives_its_call_and_ends_with_its_action() {
        let sandbox = Sandbox::new(&SandboxConfig::default(), &[], &[]);
        assert!(
            sandbox.usage().running.is_empty(),
            "nothing after a restart"
        );
        let a = dispatched("cor_a1b2c3", Class::L1);
        let job = adopted_job(
            &a,
            &Bound::of(a.proposal.as_ref().unwrap()),
            "proc.run",
            vec!["sleep".into()],
        )
        .unwrap();
        sandbox.running(job).keep();
        let usage = sandbox.usage();
        assert_eq!(usage.running.len(), 1, "listed past the adopting call");
        assert_eq!(usage.running[0].correlation_id, "cor_a1b2c3");
        // Still dispatched: the next launch's prune keeps it.
        sandbox.prune(|id| still_dispatched(Ok(Some(dispatched(id, Class::L1)))));
        assert_eq!(sandbox.usage().running.len(), 1, "it still runs");
        // Settled: it goes, as any background job's listing does.
        let mut ended = dispatched("cor_a1b2c3", Class::L1);
        ended.state = theseus_kernel::ActionState::Succeeded;
        sandbox.prune(|_| still_dispatched(Ok(Some(ended.clone()))));
        assert!(
            sandbox.usage().running.is_empty(),
            "and leaves with its action"
        );
    }

    /// The class goes toward L1 only: the default, `l1_argv`, or the call's
    /// own ask, and `sandbox: false` undoes neither of the first two
    /// (decision 2).
    #[test]
    fn the_class_is_chosen_toward_l1_alone() {
        let argv = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let sb = |cfg: SandboxConfig| Sandbox::new(&cfg, &[], &[]);
        let plain = sb(SandboxConfig::default());
        assert_eq!(plain.l1_for(&argv(&["ls"]), &json!({})), None);
        assert_eq!(
            plain.l1_for(&argv(&["ls"]), &json!({"sandbox": false})),
            None
        );
        assert!(plain
            .l1_for(&argv(&["ls"]), &json!({"sandbox": true}))
            .unwrap()
            .contains("sandbox: true"));
        let listed = sb(SandboxConfig {
            l1_argv: vec![argv(&["npm", "install"])],
            ..Default::default()
        });
        let why = listed
            .l1_for(
                &argv(&["/usr/bin/npm", "install", "x"]),
                &json!({"sandbox": false}),
            )
            .unwrap();
        assert!(why.contains("l1_argv names `npm install`"), "{why}");
        assert_eq!(listed.l1_for(&argv(&["npm", "test"]), &json!({})), None);
        let all = sb(SandboxConfig {
            default: Class::L1,
            ..Default::default()
        });
        assert!(all
            .l1_for(&argv(&["ls"]), &json!({"sandbox": false}))
            .unwrap()
            .contains("default"));
    }

    /// An L1 call's proposal names its class; an L0 call's is as before, so
    /// a confirm parked before 17b still binds.
    #[test]
    fn only_an_l1_proposal_names_its_class() {
        let mut p = Proposal {
            tool: "proc.run".into(),
            args: json!({"argv": ["true"]}),
            resource: None,
            policy_context: json!({"roots": [], "cwd": "/"}),
        };
        let before = theseus_kernel::gate::digest_proposal(&p);
        bind_class(&mut p, Class::L0);
        assert_eq!(theseus_kernel::gate::digest_proposal(&p), before);
        assert_eq!(class_in(&p), Class::L0);
        bind_class(&mut p, Class::L1);
        assert_ne!(theseus_kernel::gate::digest_proposal(&p), before);
        assert_eq!(class_in(&p), Class::L1);
    }

    /// Health keeps the newest L1 launch heard of, from its job's
    /// completion: how long it took, or why it failed (theseus-gyin). An L0
    /// job's, and an older launch read later, change nothing.
    #[test]
    fn health_keeps_the_newest_l1_launch() {
        let sb = Sandbox::new(&SandboxConfig::default(), &[], &[]);
        assert_eq!(sb.health().last_launch, None, "no L1 job yet");
        sb.launched(&json!({"exit_code": 0}), 10);
        assert_eq!(sb.health().last_launch, None, "an L0 job's");
        let ran = json!({"sandbox": {"class": "l1", "start_us": 8100, "sys": true,
            "lo": true, "skipped": ["/nope"]}});
        sb.launched(&ran, 20);
        let l = sb.health().last_launch.unwrap();
        assert_eq!(
            (l.ok, l.at_ms, l.start_ms, l.why, l.skipped),
            (true, 20, Some(8.1), None, vec!["/nope".to_string()])
        );
        let failed = json!({"sandbox": {"class": "l1", "start_us": 300,
            "error": {"stage": "checking the job's process limit", "error": "root"}}});
        sb.launched(&failed, 15);
        assert!(
            sb.health().last_launch.unwrap().ok,
            "an older launch read later"
        );
        sb.launched(&failed, 30);
        let l = sb.health().last_launch.unwrap();
        assert_eq!(
            (l.ok, l.why.as_deref()),
            (false, Some("checking the job's process limit: root"))
        );
    }

    /// cargo's token never shows in a view, whatever `ro_paths` binds.
    #[test]
    fn cargos_credentials_are_hidden_in_every_view() {
        let cfg = SandboxConfig {
            ro_paths: vec!["~/.cargo".into()],
            ..Default::default()
        };
        let hidden = Sandbox::new(&cfg, &[], &[])
            .view
            .lock()
            .unwrap()
            .hidden
            .clone();
        for f in CREDENTIALS {
            let real = theseus_tools::paths::canonical_best_effort(&crate::config::expand(f));
            assert!(hidden.contains(&real), "{f}: {hidden:?}");
        }
    }

    /// `~/.aws` is on every view's hidden list (18e), whatever `ro_paths`
    /// binds: an L1 job's AWS session is the only AWS credential it holds.
    /// Since 1.0.4 retired the approve list, `CREDENTIALS` is the only thing
    /// that puts it there, so this is the whole of what *this* layer promises:
    /// it reads the list, not a built view, and what the view then does with
    /// an entry — cover it, or skip it when it resolves to nothing, which
    /// leaves a live bind's window open — is `theseus_sandbox::view::mask`'s
    /// doc and the sandbox crate's own tests (theseus-3i6d1). Each path is
    /// hidden once, though the floor may name it too.
    #[test]
    fn the_operators_aws_files_are_hidden_in_every_view_whatever_ro_paths_binds() {
        let cfg = SandboxConfig {
            ro_paths: vec!["~/.aws".into()],
            ..Default::default()
        };
        let aws = theseus_tools::paths::canonical_best_effort(&crate::config::expand("~/.aws"));
        let hidden = |floor: &[PathBuf]| {
            Sandbox::new(&cfg, &[], floor)
                .view
                .lock()
                .unwrap()
                .hidden
                .clone()
        };
        assert!(hidden(&[]).contains(&aws), "{:?}", hidden(&[]));
        let both = hidden(std::slice::from_ref(&aws));
        assert_eq!(both.iter().filter(|p| **p == aws).count(), 1, "{both:?}");
    }

    /// A self build's mask (issue 96: on the machine, no L1) covers what a shell child's does, and
    /// beside it the credentials L1 hid, with no signing door; it shows the loop's git directory
    /// and main's gate read-only, and of the loop's own directory only the build's tree, its build
    /// tree and the gate: never another tree, the gates' logs or the reports. A floor path that
    /// holds none of those is covered as for any job.
    #[test]
    fn a_self_builds_mask_covers_the_floor_and_shows_only_its_own() {
        let d = tempfile::tempdir().unwrap();
        let state = d.path().canonicalize().unwrap();
        let loop_dir = state.join("self");
        for p in [
            "trees/t",
            "trees/other",
            "target/t",
            "gates",
            "reports",
            "repo/.git/hooks",
        ] {
            std::fs::create_dir_all(loop_dir.join(p)).unwrap();
        }
        let gate = loop_dir.join("gates/gate-abc.sh");
        std::fs::write(&gate, "gate").unwrap();
        let floor = [state.join("store"), state.join("spool")];
        let sb = Sandbox::new(&SandboxConfig::default(), &[], &floor);
        sb.hide(state.join("theseus.sock"));
        let (tree, target, repo) = (
            loop_dir.join("trees/t"),
            loop_dir.join("target/t"),
            loop_dir.join("repo"),
        );
        let ro = [gate.clone()];
        let spec = sb.self_build_mask(
            &SelfBuild {
                tree: &tree,
                target: &target,
                repo: &repo,
                state: &state,
                read_only: &ro,
                packages: None,
                scratch: &target.join(".theseus-run/1"),
            },
            &[],
        );
        for keep in floor.iter().chain([&state.join("theseus.sock")]) {
            assert!(
                spec.hide.contains(keep),
                "{}: {:?}",
                keep.display(),
                spec.hide
            );
        }
        for f in CREDENTIALS {
            let real = theseus_tools::paths::canonical_best_effort(&crate::config::expand(f));
            assert!(spec.hide.contains(&real), "{f}: {:?}", spec.hide);
        }
        assert!(spec.doors.is_empty(), "a build gets no signing door");
        assert!(
            spec.read_only.contains(&repo.join(".git")),
            "{:?}",
            spec.read_only
        );
        assert!(spec.read_only.contains(&gate), "{:?}", spec.read_only);
        let shown = |dir: &Path| {
            spec.veil
                .iter()
                .find(|v| v.dir == dir)
                .map(|v| v.show.clone())
                .unwrap_or_default()
        };
        let mut top = shown(&loop_dir);
        top.sort();
        let want: Vec<PathBuf> = ["gates", "repo", "target", "trees"]
            .map(PathBuf::from)
            .to_vec();
        assert_eq!(top, want);
        assert_eq!(shown(&loop_dir.join("trees")), [PathBuf::from("t")]);
        assert_eq!(
            shown(&loop_dir.join("gates")),
            [PathBuf::from("gate-abc.sh")]
        );
        // Outermost first, so each veil is made before the ones inside it.
        let first = spec.veil.iter().position(|v| v.dir == loop_dir).unwrap();
        let inner = spec
            .veil
            .iter()
            .position(|v| v.dir == loop_dir.join("trees"))
            .unwrap();
        assert!(first < inner);
    }

    /// Review r1's B1 and B2: a self build's mask makes the shared caches overlays of the run's own scratch,
    /// and shows the toolchains, git's user configuration and the daemon's own program's directory read-only.
    #[test]
    fn a_self_builds_mask_overlays_the_caches_and_reads_what_later_runs_trust() {
        let d = tempfile::tempdir().unwrap();
        let state = d.path().canonicalize().unwrap();
        let target = state.join("self/target/t");
        std::fs::create_dir_all(&target).unwrap();
        let sb = Sandbox::new(&SandboxConfig::default(), &[], &[]);
        let spec = sb.self_build_mask(
            &SelfBuild {
                tree: &state.join("self/trees/t"),
                target: &target,
                repo: &state.join("repo"),
                state: &state,
                read_only: &[],
                packages: None,
                scratch: &target.join(".theseus-run/1"),
            },
            &[],
        );
        let canon =
            |p: &str| theseus_tools::paths::canonical_best_effort(&crate::config::expand(p));
        for cache in ["~/.cargo", "~/.npm", "~/.cache/theseus"] {
            let o = spec.overlay.iter().find(|o| o.dir == canon(cache));
            let o = o.unwrap_or_else(|| panic!("{cache}: {:?}", spec.overlay));
            assert!(
                o.scratch.starts_with(target.join(".theseus-run/1")),
                "{o:?}"
            );
        }
        for trusted in [canon("~/.rustup"), canon("~/.gitconfig")] {
            assert!(
                spec.read_only.contains(&trusted),
                "{}: {:?}",
                trusted.display(),
                spec.read_only
            );
        }
        let exe = std::env::current_exe().unwrap();
        let exe_dir = theseus_tools::paths::canonical_best_effort(&exe);
        assert!(
            spec.read_only
                .contains(&exe_dir.parent().unwrap().to_path_buf()),
            "{:?}",
            spec.read_only
        );
    }

    #[test]
    fn the_settings_are_checked() {
        let bad = |cfg: SandboxConfig| cfg.validate().unwrap_err().to_string();
        assert!(bad(SandboxConfig {
            pids: 0,
            ..Default::default()
        })
        .contains("sandbox.pids"));
        assert!(bad(SandboxConfig {
            ro_paths: vec!["/proc/self".into()],
            ..Default::default()
        })
        .contains("ro_paths"));
        assert!(bad(SandboxConfig {
            l1_argv: vec![vec![]],
            ..Default::default()
        })
        .contains("l1_argv"));
        SandboxConfig {
            ro_paths: vec!["~/.cargo".into()],
            ..Default::default()
        }
        .validate()
        .unwrap();
    }
}

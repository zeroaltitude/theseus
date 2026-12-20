//! A self task's own tree gets its language server inside the builder's own confinement (issue
//! 142, line 1). Until build 266 no server started there (`edits::in_tree`, theseus-kq4z4): a
//! server runs the tree's build scripts, proc macros and `cargo check`, code the model wrote, and
//! the board's confinement (`confine`: the light mask, the umask, RLIMIT_DATA, a cgroup) is L0,
//! less than what the builder's own `proc.run` there may get. So 25 of 26 self-build edits came
//! back with no errors (the ledger, after build 263).
//!
//! - **Where it runs**: exactly where the builder's own `proc.run` of the server's command would
//!   run, by the one path the pre-gate check takes (`rsi::precheck::place`): the class `[sandbox]`
//!   gives that command in the builder's session, then the build folder, registries and package
//!   caches (`Sandbox::for_builder`). In **L1**, the server runs in the builder's view (the tree
//!   read-only under overlays, the build folder its one read-write directory, the registries its
//!   only network, the floor and the daemon's socket hidden) through the daemon's own
//!   `mcp-sandbox` role ([`spawn_l1`]: a stdio child whose init holds the server, as an MCP
//!   server in L1 runs). **On the machine**, under the light mask for the job's environment, the
//!   operator's umask and a cgroup of its own, which it never starts without (a test's
//!   `precheck::allow_without_cgroup` aside), as the pre-gate check is. Either way with the job's
//!   environment (`precheck::job_env`) and `[lsp] memory_mb` (RLIMIT_DATA) on top: never looser
//!   than the builder's own command, and tighter by the cap.
//! - **When**: when the task starts work (its first turn, `Core::lsp_self_warm`, in the
//!   background, so its first edit is not cold), at the session's first edit of a file the server
//!   serves, and at a `code.*` call. The start is judged as the builder's own `proc.run` of the
//!   server's command would be (the policy, the self session's fail-open, its L1 in its own
//!   tree); one that would ask is not made, since no one is there to answer.
//! - **Light** (`[lsp] self_light`, on): there rust-analyzer runs with proc macros, build
//!   scripts and its check after a save off ([`light`]): on this repository it is ready in about
//!   9 s against 70, holds about 7 GB against 9, and its own `cargo check` (16-19 GB with the
//!   server) never runs; an edit's errors come from its own analysis in under a second (build
//!   266's measurement). What it cannot see (items a derive or an attribute makes, a build
//!   script's output) the builder's own build and the pre-gate check still catch. Other servers
//!   are unchanged.
//! - **Not beside its own compile** (`[lsp] self_during_compile`, off): before the same task's
//!   build or test `proc.run` (`build_hold::is_build`, `coding::build_command`), its pre-gate
//!   check and its gate, the servers up in its tree are stopped (`lsp.stopped`, why `compile`,
//!   with the plain line), and its next edit starts one again (about 9 s, light). The measured
//!   server (7-9 GB) beside a self build's compile (~9 GB) does not fit the owner's 23 GB.
//! - **Watched and told, on the machine** (review r2, finding 2): as the builder's own `proc.run`
//!   there, the server is a run of the loop's own (issue 99, `rsi::watch`): its processes carry
//!   the run's mark, the watch looks at it from before its start until it has ended, and the
//!   judgment's notice (a self session's fail-open, a `notify` posture) is posted at the start, a
//!   `tool.notified` row, once per tree and server.
//! - **Nothing left behind** (review r2, finding 1): every stop of a server with a cgroup of its
//!   own (the board's, its leader's death, the daemon's) kills what the cgroup holds, whatever
//!   group or session it moved to, and removes it (`confine`, `Spawned::end`).
//! - **Only its own server** (review r2, finding 3): a self session's edit, `code.*` and `lsp.*` in
//!   its tree reuse only a server started in its builder's confinement, and stop any other first;
//!   no session's start under the board's own confinement is made inside the self loop's
//!   directory (`Board::self_dir_refuses`, as `[lsp] warm` refuses one there).
//! - **When not**: `[lsp] self_builds = false`, no confinement to be had (no cgroup on the
//!   machine; a daemon that cannot start L1), a start that would ask. Nothing starts, and the
//!   edit's `meta.lsp` says `not_started = "self tree"` and `why`; a `code.*` call is refused with
//!   the same reason.

use std::path::Path;
use std::sync::Arc;

use serde_json::{json, Value};
use theseus_kernel::job::L1;
use theseus_tools::{Access, Plan, Resource};

use super::confine::{self, Confine};
use super::{Board, Key, Live, Spawned, Spec};
use crate::policy::{Decision, Posture};
use crate::rsi::precheck::{self, Where};
use crate::toolrun::ToolRuntime;

/// Where a self tree's server starts: the builder's own confinement for its command, the job's
/// environment, and the server's memory cap.
#[derive(Debug, Clone)]
pub struct Placed {
    pub at: Where,
    pub env: Vec<(String, String)>,
    /// `[lsp] memory_mb`, in bytes.
    pub memory_bytes: u64,
    /// The self session whose start it is, and its task's own tree (canonical): the server
    /// serves that tree alone ([`Live::confined_for`]).
    pub session: String,
    pub tree: std::path::PathBuf,
    /// What the start's judgment tells the owner (a self session's fail-open, a `notify`
    /// posture), posted at the start once per tree and server, as the builder's own `proc.run`
    /// of the command is (review r2, finding 2).
    pub notify: Option<theseus_protocol::Notice>,
    /// On the machine, the watch over the loop's runs it is a run of (issue 99), as the
    /// builder's own `proc.run` is: its processes marked, looked at until it ends.
    pub watched: Option<Watched>,
    /// The tree's compile stops when it was placed: a start placed before a later one is not
    /// made (`Board::stop_for_compile`).
    pub compiles: u64,
}

/// A self tree's server on the machine as a run of the loop's own (`rsi::watch`): the watch, and
/// its run's start, whose mark and command are its spawn's.
#[derive(Clone)]
pub struct Watched {
    pub watch: Arc<crate::rsi::watch::Watch>,
    pub begin: crate::rsi::watch::Begin,
}

impl std::fmt::Debug for Watched {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Watched")
            .field("begin", &self.begin)
            .finish_non_exhaustive()
    }
}

/// What a run of a self tree's server is called in the watch's rows and the owner's notes.
pub const WATCH_KIND: &str = "language server";

/// A self tree's groups of files placed for a start: its key, spec, files and place.
type PlacedGroups = Vec<(Key, Spec, Vec<std::path::PathBuf>, Placed)>;

/// What `meta.lsp.not_started` says of an edit in a self tree whose server did not start.
pub const SELF_TREE: &str = "self tree";

impl Board {
    /// Where `spec`'s server on `root`, in `session`'s own tree, would start, or why none does.
    pub(super) fn self_placed(
        &self,
        session: &str,
        spec: &Spec,
        root: &Path,
    ) -> Result<Placed, String> {
        if !self.self_builds {
            return Err("[lsp] self_builds is off".into());
        }
        let rt = self
            .runtime()
            .ok_or_else(|| "the board has no runtime yet".to_string())?;
        let memory = self.memory_bytes;
        let compiles = |tree: &Path| self.compiles_of(tree);
        // Off the runtime's workers: the build folder is made, and its size walked.
        theseus_store::blocking(|| placed(&rt, session, spec, root, (memory, &compiles)))
    }

    /// How many compile stops `tree` has had.
    fn compiles_of(&self, tree: &Path) -> u64 {
        super::lock(&self.compiles).get(tree).copied().unwrap_or(0)
    }

    /// A self tree's start placed before that tree's last compile stop is not made: the stop
    /// came while it was in flight (review r2's note 4).
    pub(super) fn compiled_since(
        &self,
        spec: &Spec,
        root: &Path,
        p: &Placed,
    ) -> Result<(), String> {
        if self.compiles_of(&p.tree) == p.compiles {
            return Ok(());
        }
        Err(format!(
            "{} was not started on {}: this task's build began while it was starting ([lsp] \
             self_during_compile = false); its next edit starts it again",
            spec.name,
            root.display()
        ))
    }

    /// No start of the board's own (any session's but a self task's in its own tree) for a root
    /// inside the self loop's directory, as `[lsp] warm` refuses one (review r2, finding 3): a
    /// self tree's server starts only in its builder's confinement.
    pub(super) fn self_dir_refuses(&self, spec: &Spec, root: &Path) -> Result<(), String> {
        let Some(rt) = self.runtime() else {
            return Ok(());
        };
        if !super::warm::in_self_dir(&rt, root) {
            return Ok(());
        }
        Err(format!(
            "{} does not start on {}: it is inside the self loop's directory, whose trees' \
             servers start only in their own task's builder's confinement, at that task's own call",
            spec.name,
            root.display()
        ))
    }

    /// A server up for a self tree's root that was not started in that tree's builder's
    /// confinement: stopped, with its plain line, before the confined one starts (review r2,
    /// finding 3).
    pub(super) async fn stop_unconfined(&self, l: &Arc<Live>) {
        let line = format!(
            "{} on {} was stopped: it was not started in this self task's builder's confinement, \
             the only one its tree's server runs in",
            l.server(),
            l.root().display()
        );
        self.stop_said(l, SELF_TREE, Some(&line)).await;
    }

    /// A self tree's start told to the owner as the builder's own `proc.run` of its command is
    /// (a `tool.notified` row and notice), once per tree and server: a restart after a compile
    /// stop is not told again.
    pub(super) fn post_notice(&self, p: &Placed, spec: &Spec, root: &Path, argv: &[String]) {
        let Some(notice) = p.notify.clone() else {
            return;
        };
        if !super::lock(&self.notified).insert((spec.name.clone(), p.tree.clone())) {
            return;
        }
        let Some(core) = self.runtime().and_then(|rt| rt.self_pr.core()) else {
            return;
        };
        let n = theseus_protocol::PolicyNotified {
            session_id: p.session.clone(),
            turn_id: String::new(),
            tool_use_id: String::new(),
            correlation_id: String::new(),
            tool: crate::sandbox::PROC_RUN.into(),
            input: json!({"argv": argv, "cwd": root}),
            summary: format!(
                "start {} on {}: this self task's language server, judged as its proc.run of \
                 the command",
                spec.name,
                root.display()
            ),
            notice,
            granted: None,
            task: Some(crate::task::short(&p.session)),
            by: None,
            judgment: None,
        };
        let session = p.session.clone();
        tokio::task::spawn_blocking(move || {
            core.session_rec(&session)
                .record(&crate::fact::tool::ToolNotified { notice: &n });
        });
    }

    /// The server for `spec` on `root`, started where `placed` says when it is not up, and ready
    /// or past the request timeout waiting to be.
    pub(super) async fn live_placed(
        self: &Arc<Self>,
        spec: &Spec,
        root: &Path,
        placed: Placed,
    ) -> Result<Arc<Live>, String> {
        let live = self.get_or_start_in(spec, root, Some(placed)).await?;
        live.touch();
        let _ = live.client.wait_ready(self.timeout).await;
        Ok(live)
    }

    /// The server for a self session's file in its own tree: one up for its root, or one started
    /// in the builder's confinement; or why there is none.
    pub(super) async fn live_self(
        self: &Arc<Self>,
        session: &str,
        spec: &Spec,
        root: &Path,
    ) -> Result<Arc<Live>, String> {
        let key: Key = (spec.name.clone(), root.to_path_buf());
        let own = self
            .runtime()
            .and_then(|rt| crate::rsi::own_tree::of(&rt, session));
        if let Some(live) = self.up_for(&key) {
            if live.confined_for(own.as_deref()) {
                live.touch();
                let _ = live.client.wait_ready(self.timeout).await;
                return Ok(live);
            }
            self.stop_unconfined(&live).await;
        }
        let placed = self.self_placed(session, spec, root)?;
        self.live_placed(spec, root, placed).await
    }

    /// The spawn of a start: the board's confinement, or a self tree's ([`Placed`]), whose
    /// start's notice is posted once it is made.
    pub(super) fn spawn_for(
        &self,
        spec: &Spec,
        argv: &[String],
        (root, log): (&Path, &Path),
        placed: Option<&Placed>,
    ) -> std::io::Result<(Spawned, Value)> {
        let spawner = super::lock(&self.spawner).clone();
        match placed {
            None => spawner.spawn_confined(argv, root, &self.env, log, &self.confine()),
            Some(p) => spawner
                .spawn_placed(p, argv, root, log)
                .inspect(|_| self.post_notice(p, spec, root, argv)),
        }
    }

    /// For an edit: each of `own`'s groups (a self tree's files whose server is not up) placed
    /// for a start, or the reasons none starts.
    pub(super) fn place_own(
        &self,
        session: &str,
        own: Vec<(Key, Spec, Vec<std::path::PathBuf>)>,
    ) -> (PlacedGroups, Vec<String>) {
        let (mut placed, mut why) = (Vec::new(), Vec::new());
        for (key, spec, files) in own {
            match self.self_placed(session, &spec, &key.1) {
                Ok(p) => placed.push((key, spec, files, p)),
                Err(w) => why.push(format!("{} on {}: {w}", spec.name, key.1.display())),
            }
        }
        (placed, why)
    }
}

impl Board {
    /// The client's options for a start on `root`: the spec's, and for a self tree's
    /// rust-analyzer under `[lsp] self_light`, [`light`].
    pub(super) fn options_for(
        &self,
        spec: &Spec,
        root: &Path,
        self_tree: bool,
    ) -> theseus_lsp::Options {
        let mut o = spec.options(root, self.timeout, self.cold);
        if self_tree && self.self_light && spec.name == "rust-analyzer" {
            light(&mut o);
        }
        o
    }
}

impl Board {
    /// The servers up for roots inside `tree` (a self task's own) stopped, each with its plain
    /// line, before that task's `what` runs; none when `[lsp] self_during_compile` is on. How
    /// many were.
    pub async fn stop_for_compile(&self, tree: &Path, what: &str) -> usize {
        if self.self_during_compile {
            return 0;
        }
        // A start placed before now is not made (`compiled_since`).
        *super::lock(&self.compiles)
            .entry(tree.to_path_buf())
            .or_default() += 1;
        let canonical = theseus_tools::paths::canonical_best_effort;
        let tree = canonical(tree);
        let within = |root: &Path| canonical(root).starts_with(&tree);
        let line = |l: &Live| {
            format!(
                "{} on {} was stopped while this task's {what} runs ([lsp] self_during_compile = \
                 false); its next edit starts it again",
                l.server(),
                l.root().display()
            )
        };
        let inside: Vec<Arc<Live>> = self.up().into_iter().filter(|l| within(l.root())).collect();
        for l in &inside {
            self.stop_said(l, "compile", Some(&line(l))).await;
        }
        // A start in flight there (the task's first turn's, an edit's) is waited for, within the
        // cold bound, and stopped once up (review r2's note 4).
        let cells: Vec<(Key, Arc<tokio::sync::Mutex<()>>)> = super::lock(&self.cells)
            .iter()
            .filter(|(k, _)| within(&k.1))
            .map(|(k, c)| (k.clone(), c.clone()))
            .collect();
        let mut stopped = inside.len();
        for (key, cell) in cells {
            let Ok(_one) = tokio::time::timeout(self.cold, cell.lock()).await else {
                continue;
            };
            if let Some(l) = self.up_for(&key) {
                self.stop_said(&l, "compile", Some(&line(&l))).await;
                stopped += 1;
            }
        }
        stopped
    }
}

impl ToolRuntime {
    /// `session`'s own `what` (a build or test, its pre-gate check, its gate) is about to run:
    /// its tree's servers stop first, unless `[lsp] self_during_compile` (`Board::stop_for_compile`).
    /// Nothing for a session that is no self task's, or with no server up.
    pub(crate) async fn lsp_stop_for_compile(&self, session: &str, what: &str) {
        let Some(board) = &self.lsp else { return };
        if board.self_during_compile || !board.self_builds {
            return;
        }
        if let Some(tree) = crate::rsi::own_tree::of(self, session) {
            board.stop_for_compile(&tree, what).await;
        }
    }
}

impl crate::Core {
    /// A self task's builder starts work in `session` (its first turn): its tree's server starts
    /// in the background, placed and judged as an edit's start would be, so its first edit is not
    /// cold. Nothing with `[lsp] self_builds` off or no server for the tree's root; a start that
    /// cannot be made is `lsp.failed`, its why beginning `self tree:`.
    pub(crate) fn lsp_self_warm(self: &Arc<Self>, session: &str) {
        let Some(board) = self.tools.lsp.clone().filter(|b| b.self_builds) else {
            return;
        };
        let (core, session) = (self.clone(), session.to_string());
        tokio::spawn(async move {
            let Some(tree) = crate::rsi::own_tree::of(&core.tools, &session) else {
                return;
            };
            let Some((spec, root)) = board.tree_server(&tree) else {
                return;
            };
            match board.self_placed(&session, &spec, &root) {
                // A failed start records itself (`lsp.failed`).
                Ok(p) => drop(board.live_placed(&spec, &root, p).await),
                Err(why) => board.record(&crate::fact::lsp::LspFailed {
                    server: &spec.name,
                    root: &root,
                    pid: None,
                    why: &format!("self tree: {why}"),
                }),
            }
        });
    }
}

impl Board {
    /// The server an edit in `tree` starts (`start_on_edit`), whose marker is at the tree's root
    /// and whose program is installed, with its root.
    pub(super) fn tree_server(&self, tree: &Path) -> Option<(Spec, std::path::PathBuf)> {
        let spawner = super::lock(&self.spawner).clone();
        let path = self.job_path();
        let spec = self.specs.iter().find(|s| {
            s.start_on_edit
                && s.markers.iter().any(|m| tree.join(m).is_file())
                && spawner.installed(&s.argv[0], path.as_deref())
        })?;
        Some((spec.clone(), self.root_for(spec, tree)))
    }
}

/// rust-analyzer's light settings, in `initialize`'s options and in its `workspace/configuration`
/// answers (which replace them): no proc macros (and no diagnostic for a macro left unexpanded
/// for that), no build scripts, no check after a save; and the client waits for no check.
pub fn light(o: &mut theseus_lsp::Options) {
    let off = json!({
        "procMacro": { "enable": false },
        "cargo": { "buildScripts": { "enable": false } },
        "checkOnSave": false,
        "diagnostics": { "disabled": ["unresolved-proc-macro"] },
    });
    merge(&mut o.initialization_options, &off);
    merge(&mut o.settings, &json!({ "rust-analyzer": off }));
    o.check_token = None;
}

/// `over` merged into `into`, object by object; anything else in `over` replaces.
fn merge(into: &mut Value, over: &Value) {
    match (into, over) {
        (Value::Object(a), Value::Object(b)) => {
            for (k, v) in b {
                merge(a.entry(k.clone()).or_insert(Value::Null), v);
            }
        }
        (into, over) => *into = over.clone(),
    }
}

/// [`Board::self_placed`], blocking: the start judged as the builder's own `proc.run` of the
/// server's command, then where that command would run, with the job's environment. On the
/// machine a cgroup of its own is required, as the pre-gate check requires one.
fn placed(
    rt: &ToolRuntime,
    session: &str,
    spec: &Spec,
    root: &Path,
    (memory_bytes, compiles): (u64, &dyn Fn(&Path) -> u64),
) -> Result<Placed, String> {
    // Its root is the task's own tree or inside it: a marker above the tree (the trees' root, the
    // self loop's directory) would serve other trees from this one's start. Both as they resolve,
    // so a `..` in the root does not leave the tree (review r2's note 6).
    let tree = crate::rsi::own_tree::of(rt, session)
        .ok_or_else(|| "this session is no self task's with a tree".to_string())?;
    let canonical = theseus_tools::paths::canonical_best_effort;
    if !theseus_tools::paths::within(&canonical(root), &canonical(&tree)) {
        return Err(format!(
            "its root {} is outside this task's tree {}",
            root.display(),
            tree.display()
        ));
    }
    let compiles = compiles(&tree);
    let notify = judged(rt, session, spec, root)?;
    let (base, dir) = precheck::job_env(rt, session)?;
    let (at, env) = precheck::place(rt, session, dir.as_deref(), &spec.argv, &base)?;
    let at = match at {
        Where::Machine(c) => {
            let loose = precheck::without_cgroup();
            if c.cgroup.is_none() && !loose {
                return Err(
                    "no cgroup of its own: the daemon's cgroup is not delegated (health's \
                            `cgroup` phase says why), and the builder's commands on the machine \
                            are held to one"
                        .into(),
                );
            }
            Where::Machine(Confine {
                memory_bytes: Some(memory_bytes),
                cgroup_required: !loose,
                ..c
            })
        }
        Where::L1(view) => {
            if let Some(why) = theseus_sandbox::refused_here() {
                return Err(format!("it cannot start in L1: {why}"));
            }
            Where::L1(view)
        }
    };
    let watched = matches!(at, Where::Machine(_)).then(|| watched(rt, session, &tree));
    Ok(Placed {
        at,
        env,
        memory_bytes,
        session: session.to_string(),
        tree,
        notify,
        watched,
        compiles,
    })
}

/// A self tree's server on the machine as a run of the loop's own, watched as the builder's own
/// `proc.run` there is (`toolrun/job.rs`): the tree's paths, its keel files among them for an
/// item's tree, and the branch's budget. Blocking (the keel list is read from the clone).
fn watched(rt: &ToolRuntime, session: &str, tree: &Path) -> Watched {
    let watch = rt.self_pr.watch.clone();
    let paths = watch.paths_for(rt.self_pr.state_dir(), tree);
    let branch = rt
        .self_pr
        .core()
        .and_then(|c| c.runner.self_budget.branch_of(session));
    Watched {
        watch,
        begin: crate::rsi::watch::Begin {
            kind: WATCH_KIND.into(),
            branch,
            tree: tree.to_path_buf(),
            command: String::new(),
            mark: String::new(),
            pid: None,
            paths,
        },
    }
}

/// The start of `spec` on `root` judged as `session`'s own `proc.run` of its command would be:
/// the policy at `proc.run`'s posture for its argv (`super::judge_start`), then the self
/// session's fail-open and its L1 in its own tree (`rsi::own_tree`), as the gate's order takes
/// them. A start that would still ask, or meets the floor, is not made: no one is there to
/// answer it. What it tells the owner, when it does (review r2, finding 2: it was dropped).
fn judged(
    rt: &ToolRuntime,
    session: &str,
    spec: &Spec,
    root: &Path,
) -> Result<Option<theseus_protocol::Notice>, String> {
    let Some(proc) = rt.registry.get("proc.run") else {
        return Ok(None);
    };
    let plan = Plan {
        resources: vec![Resource {
            path: root.to_path_buf(),
            access: Access::Exec,
        }],
        argv: Some(spec.argv.clone()),
        summary: format!("start {} on {}", spec.name, root.display()),
        ..Default::default()
    };
    let open = Decision {
        posture: Posture::Open,
        reason: String::new(),
        notify: None,
        floor: false,
        granted: None,
        outside: Vec::new(),
    };
    let l1 = crate::sandbox::bound_of_command(rt, Some(session), &spec.argv).l1();
    let d = super::judge_start(rt, spec, root, &plan, open);
    let own = crate::rsi::own_tree::failing_open(rt, Some(session), proc.as_ref(), &plan, l1, d);
    let d = crate::rsi::own_tree::l1_in_own_tree(rt, Some(session), proc.as_ref(), &plan, l1, own);
    if d.floor || d.posture == Posture::Approve {
        return Err(format!(
            "its start would ask first, as the builder's own proc.run of `{}` would ({}), and no \
             one is there to answer",
            spec.argv.join(" "),
            d.reason
        ));
    }
    Ok(d.notify)
}

/// Start `argv` in L1, in `view`, through the daemon's own binary `exe` in its `mcp-sandbox` role
/// (`theseus_kernel::mcp_l1`: the init holds the server; a stop's SIGTERM to the group stops it,
/// and the daemon's death ends it), with exactly `env`, in `cwd`, the operator's umask, and
/// `memory_bytes` as RLIMIT_DATA, which the role, its init and the server inherit. The role is
/// in a cgroup of its own where the daemon's is delegated. What it was started under, for the
/// record.
pub fn spawn_l1(
    exe: &Path,
    view: L1,
    argv: &[String],
    env: Vec<(String, String)>,
    cwd: &Path,
    log: &Path,
    memory_bytes: Option<u64>,
) -> std::io::Result<(Spawned, Value)> {
    use theseus_kernel::mcp_l1::{Server, ROLE, SPEC_ENV};
    if let Some(why) = theseus_sandbox::refused_here() {
        return Err(std::io::Error::other(format!(
            "it cannot start in L1: {why}"
        )));
    }
    let (rw, egress) = (view.rw.clone(), view.egress.clone());
    let server = Server {
        argv: argv.to_vec(),
        env,
        cwd: cwd.to_path_buf(),
        binds: Vec::new(),
        l1: view,
        umask: theseus_kernel::umask::operator(),
    };
    let spec = serde_json::to_string(&server).map_err(std::io::Error::other)?;
    let role = vec![exe.display().to_string(), ROLE.to_string()];
    let c = Confine {
        mask: None,
        umask: None,
        memory_bytes,
        cgroup: theseus_kernel::cgroup::ready_jobs().cloned(),
        cgroup_required: false,
    };
    let (s, mut said) = confine::spawn(&role, cwd, &[(SPEC_ENV.to_string(), spec)], log, &c)?;
    said["class"] = json!("l1");
    said["umask"] = json!(server.umask.map(theseus_kernel::umask::format));
    said["rw"] = json!(rw);
    said["egress"] = json!(egress);
    said["self_tree"] = json!(true);
    Ok((s, said))
}

/// The daemon's spawn of a self tree's server: on the machine under [`Placed::at`]'s
/// confinement, or in L1 by [`spawn_l1`] with the daemon's own binary.
pub(crate) fn spawn_placed(
    p: &Placed,
    argv: &[String],
    cwd: &Path,
    log: &Path,
) -> std::io::Result<(Spawned, Value)> {
    let (s, mut said) = match &p.at {
        Where::Machine(c) => on_machine(p, c, argv, cwd, log)?,
        Where::L1(view) => {
            let exe = Path::new("/proc/self/exe");
            return spawn_l1(
                exe,
                view.clone(),
                argv,
                p.env.clone(),
                cwd,
                log,
                Some(p.memory_bytes),
            );
        }
    };
    said["class"] = json!("l0");
    said["self_tree"] = json!(true);
    Ok((s, said))
}

/// [`spawn_placed`] on the machine, under `c`: a run of the loop's own, as the builder's own
/// `proc.run` there is (`toolrun/job.rs`, issue 99; review r2, finding 2). Its processes carry
/// the run's mark (`machine_run::MARK`), and the watch looks at it from before its start until
/// it has ended and its cgroup with it.
fn on_machine(
    p: &Placed,
    c: &Confine,
    argv: &[String],
    cwd: &Path,
    log: &Path,
) -> std::io::Result<(Spawned, Value)> {
    let Some(w) = &p.watched else {
        return confine::spawn(argv, cwd, &p.env, log, c);
    };
    let mark = crate::rsi::watch::mark(WATCH_KIND);
    let key = theseus_kernel::machine_run::MARK;
    let mut env = p.env.clone();
    env.retain(|(k, _)| k != key);
    env.push((key.to_string(), mark.clone()));
    let run = w.watch.begin(crate::rsi::watch::Begin {
        command: argv.join(" "),
        mark,
        ..w.begin.clone()
    });
    let (watch, ran) = (w.watch.clone(), run.clone());
    let on_exit: confine::OnExit = Box::new(move || drop(watch.end(&ran, None)));
    match confine::spawn_then(argv, cwd, &env, log, c, Some(on_exit)) {
        Ok((s, said)) => {
            if let Some(pid) = s.pid {
                w.watch.started(&run, pid);
            }
            Ok((s, said))
        }
        Err(e) => {
            w.watch.end(&run, None);
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A self tree's rust-analyzer starts light under `self_light`, keeping its preset's (and the
    /// operator's) other settings; a start outside a self tree, another server, or
    /// `self_light = false` is unchanged.
    #[test]
    fn a_self_trees_rust_analyzer_starts_light_and_nothing_else_does() {
        let d = tempfile::tempdir().unwrap();
        let mut cfg = crate::Config::example();
        cfg.lsp = toml::from_str("enabled = true\n").unwrap();
        let board = Board::new(&cfg.lsp, vec![], vec![], d.path());
        let spec = |name: &str| board.specs.iter().find(|s| s.name == name).unwrap().clone();
        let ra = spec("rust-analyzer");
        let root = Path::new("/t");
        let o = board.options_for(&ra, root, true);
        for v in [&o.initialization_options, &o.settings["rust-analyzer"]] {
            assert_eq!(v["procMacro"]["enable"], false, "{v}");
            assert_eq!(v["cargo"]["buildScripts"]["enable"], false, "{v}");
            assert_eq!(v["checkOnSave"], false, "{v}");
            assert_eq!(
                v["cargo"]["targetDir"], true,
                "the preset's own is kept: {v}"
            );
        }
        assert_eq!(o.check_token, None, "no check to wait for");
        let full = board.options_for(&ra, root, false);
        assert!(full.initialization_options["procMacro"].is_null());
        assert!(full.check_token.is_some());
        let ty = board.options_for(&spec("ty"), root, true);
        assert_eq!(
            ty.settings,
            spec("ty").options(root, board.timeout, board.cold).settings
        );
        cfg.lsp = toml::from_str("enabled = true\nself_light = false\n").unwrap();
        let all_on = Board::new(&cfg.lsp, vec![], vec![], d.path());
        assert!(all_on.options_for(&ra, root, true).check_token.is_some());
    }
}

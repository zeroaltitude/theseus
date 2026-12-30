//! The pre-gate check (build 263, item 3): before a self branch goes to its
//! gate, the gate's own cheap reds are looked for in the builder's tree, and
//! what they say goes back to the builder's turn, so it fixes them before the
//! gate rather than after a whole gate. In the ledger, 35 of 170 red branches
//! were the test build (22), `cargo fmt` (9) and clippy (4).
//!
//! - **What runs**, in the gate's order and words: `cargo fmt --all -- --check`,
//!   then `cargo clippy --workspace --all-targets -q -- -D warnings`, whose
//!   check of every target compiles the tests as the gate's test build does
//!   (a compile error is told as one, a lint as one). The first that fails
//!   ends the check. A tree with no `Cargo.toml` at its root is not checked.
//! - **Where**: in the tree, in exactly the confinement the builder's own
//!   `proc.run` of the same command gets there (`toolrun/job.rs`), by the same
//!   path ([`place`]): the class `[sandbox]` gives that command in the
//!   builder's session (`sandbox::bound_of_command`), then the build folder,
//!   registries and package caches (`Sandbox::for_builder`). A builder whose
//!   command is L1 has its check run in L1, in the builder's view (the folder
//!   its one read-write directory, the registries its only network), from the
//!   calling thread as a watch's command runs (`probe_run`); one whose command
//!   runs on the machine has its check run there under the light mask
//!   (`Sandbox::mask_for`), the operator's umask, and a cgroup of its own
//!   under the daemon's, as an L0 job is. The environment is the job's (the
//!   job base, the build folder's cargo target and `TMPDIR`, the caches'
//!   homes, the session's variable). Never looser than the builder's own
//!   command: the same command in the same tree gets the same.
//! - **Bounded**: [`WITHIN`] for the whole check; past it, the branch goes to
//!   its gate as before. What goes back is capped ([`MAX_TEXT`] characters,
//!   its head, where rustc and rustfmt put the first error).
//! - **Not an attempt**: the branch is committed, the tree stays open, no
//!   try is used and no `self.branch.built` row is written; the check's own
//!   row is `self.prechecked`. After [`MAX_BACK`] checks in a row that sent
//!   one tree back, the next goes to the gate, so a check that cannot be
//!   satisfied never holds a branch from its gate.
//! - **The gate is unchanged**: it runs every phase as before when the check
//!   is clean, and judges alone.

use std::collections::HashMap;
use std::path::Path;
use std::process::Stdio;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use super::confine::{self, Confine};

/// The longest the whole check may take.
pub const WITHIN: Duration = Duration::from_secs(20 * 60);

/// The most of a failure's text that goes back to the builder.
pub const MAX_TEXT: usize = 4000;

/// The checks in a row that may send one tree back before it goes to its
/// gate regardless.
pub const MAX_BACK: u32 = 3;

/// A check that failed: its phase (`fmt`, `compile`, `clippy`) and what it
/// said, capped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub phase: &'static str,
    pub text: String,
}

/// What the check came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Checked {
    Clean,
    Back(Found),
    /// It did not run to an answer (no `Cargo.toml`, cargo missing, past
    /// [`WITHIN`]): why. The gate judges as before.
    Skipped(String),
}

/// The phases: a name, then the argv after `cargo`.
const PHASES: [(&str, &[&str]); 2] = [
    ("fmt", &["fmt", "--all", "--", "--check"]),
    (
        "clippy",
        &[
            "clippy",
            "--workspace",
            "--all-targets",
            "-q",
            "--",
            "-D",
            "warnings",
        ],
    ),
];

/// Where one command of the check runs, as the builder's own `proc.run` of it would ([`place`]).
#[derive(Debug, Clone)]
pub enum Where {
    /// On the machine, under the mask, the umask and a cgroup (`Confine`).
    Machine(Confine),
    /// In L1, in this view.
    L1(theseus_kernel::job::L1),
}

impl Where {
    /// Its class, as the ledger names classes.
    pub fn class(&self) -> &'static str {
        match self {
            Where::Machine(_) => "l0",
            Where::L1(_) => "l1",
        }
    }
}

/// One phase of the check: its name, argv, where it runs and its environment.
pub type Step = (&'static str, Vec<String>, Where, Vec<(String, String)>);

/// Each phase's argv (`cargo ...`).
pub fn argvs() -> Vec<(&'static str, Vec<String>)> {
    PHASES
        .iter()
        .map(|(phase, args)| {
            let mut argv = vec!["cargo".to_string()];
            argv.extend(args.iter().map(|a| (*a).to_string()));
            (*phase, argv)
        })
        .collect()
}

/// Run the check in `tree` with `env`, on the machine under `c`.
pub async fn run(tree: &Path, env: &[(String, String)], c: &Confine) -> Checked {
    let steps = argvs()
        .into_iter()
        .map(|(phase, argv)| (phase, argv, Where::Machine(c.clone()), env.to_vec()))
        .collect();
    run_steps(tree, steps).await
}

/// Run the check's `steps` in `tree`, in order, the first failure ending it.
pub async fn run_steps(tree: &Path, steps: Vec<Step>) -> Checked {
    if !tree.join("Cargo.toml").is_file() {
        return Checked::Skipped("the tree has no Cargo.toml at its root".into());
    }
    let until = Instant::now() + WITHIN;
    for (phase, argv, at, env) in steps {
        let left = until.saturating_duration_since(Instant::now());
        match one(&argv, tree, &env, &at, left).await {
            Ok((true, _)) => {}
            Ok((false, text)) => {
                let phase = match phase {
                    "clippy" if compile_error(&text) => "compile",
                    p => p,
                };
                return Checked::Back(Found {
                    phase,
                    text: capped(&text),
                });
            }
            Err(why) => return Checked::Skipped(format!("{phase}: {why}")),
        }
    }
    Checked::Clean
}

/// Where the builder's own `proc.run` of `argv` in `session` would run, and with what
/// environment, by the path its command takes (`toolrun/job.rs`): its class from `[sandbox]`
/// (`sandbox::bound_of_command`), then, with a build folder `dir`, the builder's view and caches
/// (`Sandbox::for_builder`); on the machine, the light mask for that environment, the operator's
/// umask and the daemon's job cgroup, as an L0 `proc.run` gets. `base` is the job's environment
/// before them. Blocking (it makes directories).
fn place(
    rt: &crate::toolrun::ToolRuntime,
    session: &str,
    dir: Option<&Path>,
    argv: &[String],
    base: &[(String, String)],
) -> Result<(Where, Vec<(String, String)>), String> {
    let bound = crate::sandbox::bound_of_command(rt, Some(session), argv);
    let view = crate::sandbox::view_of(rt, &bound);
    let mut env = base.to_vec();
    let view = match dir {
        Some(d) => crate::sandbox::Sandbox::for_builder(view, d, &mut env)?,
        None => view,
    };
    let at = match view {
        Some(l1) => Where::L1(l1),
        None => Where::Machine(Confine {
            mask: Some(rt.sandbox.mask_for(&env)),
            umask: theseus_kernel::umask::operator(),
            cgroup: theseus_kernel::cgroup::ready_jobs().cloned(),
        }),
    };
    Ok((at, env))
}

/// Whether clippy's failure is the compiler's (an error with a code, or a
/// crate that did not compile with no lint named), not a lint's.
fn compile_error(text: &str) -> bool {
    text.contains("error[E") || (text.contains("could not compile") && !text.contains("clippy::"))
}

/// The head of `text`, at most [`MAX_TEXT`] characters on a line's edge,
/// with how much was left out.
fn capped(text: &str) -> String {
    let text = text.trim();
    if text.chars().count() <= MAX_TEXT {
        return text.to_string();
    }
    // Through `scrub::safe`: a compiler's words quote the source, which can hold a known value.
    let (cut, _) = crate::scrub::safe::head(text, MAX_TEXT);
    let cut = cut.rfind('\n').map_or(cut, |n| &cut[..n]);
    format!(
        "{cut}\n…[{} more characters not shown: run the same command in the tree for the rest]",
        text.chars().count() - cut.chars().count()
    )
}

/// The most of each stream a command's output keeps (its head), in L1 and on the machine.
const L1_OUTPUT: usize = 1 << 20;

/// How long a command's streams are read for once it has ended and its group is killed: a
/// process that left the group and kept a copy of a pipe holds the check no longer.
const DRAIN: Duration = Duration::from_secs(5);

/// One command: whether it exited 0, and what it printed (both streams).
async fn one(
    argv: &[String],
    tree: &Path,
    env: &[(String, String)],
    at: &Where,
    within: Duration,
) -> Result<(bool, String), String> {
    match at {
        Where::Machine(c) => on_machine(argv, tree, env, c, within).await,
        Where::L1(view) => {
            let (view, argv, tree, env) = (
                view.clone(),
                argv.to_vec(),
                tree.to_path_buf(),
                env.to_vec(),
            );
            let ms = within.as_millis() as u64;
            let run = tokio::task::spawn_blocking(move || {
                theseus_kernel::probe_run::run_with(
                    &view,
                    &argv,
                    (tree.as_path(), env),
                    "precheck",
                    ms,
                    L1_OUTPUT,
                )
                .0
            })
            .await
            .map_err(|e| e.to_string())?;
            if let Some(why) = run.failed {
                return Err(why);
            }
            let mut text = run.stderr;
            text.push_str(&run.stdout);
            Ok((run.code == Some(0), text))
        }
    }
}

/// A check's command on the machine: its process group (`process_group(0)`, its id the
/// command's pid) and its cgroup when it has one. Ended ([`Group::end`]) at the command's end or
/// its limit, and when dropped (the check cancelled), so nothing the command started outlives
/// the check (review r1, finding 5: the kill reached the command alone, and its compiler and
/// build-script descendants could run on, writing, while the branch went to its gate).
struct Group {
    pgid: Option<libc::pid_t>,
    job: Option<theseus_kernel::cgroup::Job>,
}

impl Group {
    /// SIGKILL to the whole group, then every process left in the cgroup, whatever group it
    /// moved to, then the cgroup removed. Blocking (the cgroup's kill waits for it to empty).
    fn end(&mut self) {
        self.kill_group();
        if let Some(j) = self.job.take() {
            let _ = j.kill();
            j.remove();
        }
    }

    fn kill_group(&mut self) {
        if let Some(g) = self.pgid.take() {
            // SAFETY: kill(2) only sends a signal, to the group the check's command made; ESRCH
            // when no member of it is left.
            unsafe {
                libc::kill(-g, libc::SIGKILL);
            }
        }
    }
}

impl Drop for Group {
    fn drop(&mut self) {
        self.kill_group();
        if let Some(j) = self.job.take() {
            // Off the runtime's workers: the cgroup's kill waits for it to empty.
            std::thread::spawn(move || {
                let _ = j.kill();
                j.remove();
            });
        }
    }
}

/// A stream read to its end as it comes, keeping its head: at most [`L1_OUTPUT`] bytes (review
/// r1, finding 4: the whole output was gathered before it was cut).
async fn head(stream: Option<impl tokio::io::AsyncRead + Unpin>) -> Vec<u8> {
    use tokio::io::AsyncReadExt;
    let Some(mut s) = stream else {
        return Vec::new();
    };
    let (mut kept, mut buf) = (Vec::new(), vec![0u8; 64 * 1024]);
    loop {
        match s.read(&mut buf).await {
            Ok(0) | Err(_) => return kept,
            Ok(n) => {
                let room = L1_OUTPUT.saturating_sub(kept.len());
                kept.extend_from_slice(&buf[..n.min(room)]);
            }
        }
    }
}

/// Whether a check on the machine may run with no cgroup of its own. Never in a daemon: a
/// process that leaves the check's process group (its own session, a double fork) could outlive
/// the check and write on while the branch is gated, and only a cgroup reaches it; so with none
/// the check is skipped, and the gate judges as before (review r2, finding 5). A test on a host
/// whose cgroup is not delegated turns it on ([`allow_without_cgroup`]).
static WITHOUT_CGROUP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// A test's switch: checks on the machine run with no cgroup of their own (each test is a
/// process of its own under nextest, so it reaches no other test).
#[cfg(test)]
pub(crate) fn allow_without_cgroup() {
    WITHOUT_CGROUP.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// [`one`] on the machine, under `c`, in a cgroup of its own under the daemon's (an L0 job's);
/// with none, it is not run ([`WITHOUT_CGROUP`]). Both streams are
/// drained as they come, each to a bounded head; at the command's end, at its limit, or at a
/// cancellation, its whole group and cgroup are killed and the command reaped before it returns.
async fn on_machine(
    argv: &[String],
    tree: &Path,
    env: &[(String, String)],
    c: &Confine,
    within: Duration,
) -> Result<(bool, String), String> {
    use std::os::fd::AsRawFd;
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let made = c.cgroup.as_ref().and_then(|jobs| {
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let id = format!("precheck-{}-{n}", std::process::id());
        let j = theseus_kernel::cgroup::Job::make(jobs, &id).ok()?;
        let fd = j.procs().ok()?;
        Some((j, fd))
    });
    let (job, fd) = match made {
        Some((j, fd)) => (Some(j), Some(fd)),
        None if !WITHOUT_CGROUP.load(std::sync::atomic::Ordering::Relaxed) => {
            return Err(match &c.cgroup {
                None => "no cgroup of its own: the daemon's cgroup is not delegated (health's \
                         `cgroup` phase says why), and without one a process that left the check's \
                         group could outlive it"
                    .into(),
                Some(jobs) => format!(
                    "no cgroup of its own: one could not be made under {}, and without one a \
                     process that left the check's group could outlive it",
                    jobs.dir.display()
                ),
            });
        }
        None => (None, None),
    };
    let started = confine::command(argv, tree, env, c, fd.as_ref().map(|f| f.as_raw_fd()))
        .and_then(|mut cmd| {
            cmd.stdin(Stdio::null()).kill_on_drop(true);
            theseus_kernel::children::spawn(
                theseus_kernel::children::Kind::Owned,
                || cmd.spawn(),
                tokio::process::Child::id,
            )
        });
    drop(fd);
    let mut child = match started {
        Ok(c) => c,
        Err(e) => {
            if let Some(j) = &job {
                j.remove();
            }
            return Err(format!("could not start `{}`: {e}", argv.join(" ")));
        }
    };
    // After the child, so a drop kills the group before the child's own kill reaps its leader.
    let mut group = Group {
        pgid: child.id().and_then(|p| libc::pid_t::try_from(p).ok()),
        job,
    };
    let out = tokio::spawn(head(child.stdout.take()));
    let err = tokio::spawn(head(child.stderr.take()));
    let status = tokio::time::timeout(within, child.wait()).await;
    let oom = group
        .job
        .as_ref()
        .map(theseus_kernel::cgroup::Job::oom_kills);
    let ended = tokio::task::spawn_blocking(move || group.end()).await;
    if status.is_err() {
        // Reaped: the kill above reached it, unreaped, with its group.
        let _ = child.kill().await;
    }
    ended.map_err(|e| e.to_string())?;
    let mut text = String::new();
    for h in [err, out] {
        let stop = h.abort_handle();
        match tokio::time::timeout(DRAIN, h).await {
            Ok(Ok(bytes)) => text.push_str(&String::from_utf8_lossy(&bytes)),
            _ => stop.abort(),
        }
    }
    let status = status
        .map_err(|_| format!("no answer within {} s", within.as_secs()))?
        .map_err(|e| e.to_string())?;
    // Red for the machine's memory is no red of the change's.
    if let Some(n) = oom.filter(|n| *n > 0 && !status.success()) {
        let max = c
            .cgroup
            .as_ref()
            .and_then(theseus_kernel::cgroup::memory_max);
        return Err(theseus_kernel::cgroup::out_of_memory(n, max));
    }
    Ok((status.success(), text))
}

/// The checks in a row that sent each tree back, by its branch.
static BACK: Mutex<Option<HashMap<String, u32>>> = Mutex::new(None);

/// Count one more check that sent `branch` back, or clear its count (a clean
/// check, a gate); whether it may still be sent back.
pub fn may_send_back(branch: &str) -> bool {
    let g = BACK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    g.as_ref().and_then(|m| m.get(branch)).copied().unwrap_or(0) < MAX_BACK
}

pub fn sent_back(branch: &str) {
    let mut g = BACK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    *g.get_or_insert_with(HashMap::new)
        .entry(branch.to_string())
        .or_default() += 1;
}

pub fn cleared(branch: &str) {
    let mut g = BACK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(m) = g.as_mut() {
        m.remove(branch);
    }
}

/// The check before `branch`'s gate, in the builder's tree `tree`, as its
/// `proc.run` of each command would run there ([`steps_for`]), recorded
/// (`self.prechecked`, with the class it ran in): what goes back to the
/// builder's turn, or none when the branch goes to its gate.
pub(crate) async fn before_gate(
    rt: &crate::toolrun::ToolRuntime,
    tc: &crate::toolrun::TurnCtx<'_>,
    (item, branch): (&str, &str),
    tree: &Path,
    place: &super::tree::Place,
) -> Option<String> {
    let t0 = Instant::now();
    let record = |phase: Option<&str>, outcome: &str, class: Option<&str>, why: &str| {
        tc.record(&crate::fact::rsi_pr::SelfPrechecked {
            item,
            branch,
            phase,
            outcome,
            class,
            ms: t0.elapsed().as_millis() as u64,
            why,
        });
    };
    if !may_send_back(branch) {
        cleared(branch);
        let why = "it sent this tree back as often as it may in a row";
        record(None, "skipped", None, why);
        return None;
    }
    let steps = match theseus_store::blocking(|| steps_for(rt, tc.session_id)) {
        Ok(s) => s,
        Err(why) => {
            cleared(branch);
            record(None, "skipped", None, &why);
            return None;
        }
    };
    let class = class_of(&steps);
    let class = Some(class.as_str());
    // It compiles the workspace, so it waits for its turn (issue 171), which is none of `WITHIN`.
    let what = format!("the check before the gate of {branch}");
    let turn = rt.self_pr.turns.line_up(&what, Some(tc.session_id));
    let stopping = || match theseus_kernel::own_runs::stopping() {
        true => Some("the daemon stops".to_string()),
        false => place.stop.as_ref().and_then(super::tree::Stop::check),
    };
    let checked = match turn.wait(stopping).await {
        Ok(_) => run_steps(tree, steps).await,
        Err(why) => Checked::Skipped(why),
    };
    drop(turn);
    match checked {
        Checked::Back(f) => {
            sent_back(branch);
            record(Some(f.phase), "back", class, &f.text);
            Some(told(&f, tree))
        }
        Checked::Clean => {
            cleared(branch);
            record(None, "clean", class, "");
            None
        }
        Checked::Skipped(why) => {
            cleared(branch);
            record(None, "skipped", class, &why);
            None
        }
    }
}

/// The check's phases for the builder `session`, each where the builder's own `proc.run` of it
/// would run ([`place`]), with the job's environment: the job base, the session's variable, and
/// the build folder's (`sandbox::builder_env`), as `toolrun/job.rs` sets them. Blocking.
pub(crate) fn steps_for(
    rt: &crate::toolrun::ToolRuntime,
    session: &str,
) -> Result<Vec<Step>, String> {
    let (base, dir) = job_env(rt, session)?;
    argvs()
        .into_iter()
        .map(|(phase, argv)| {
            let (at, env) = place(rt, session, dir.as_deref(), &argv, &base)?;
            Ok((phase, argv, at, env))
        })
        .collect()
}

/// A builder's job environment and its build folder ([`job_env`]).
type JobEnv = (Vec<(String, String)>, Option<std::path::PathBuf>);

/// The job's environment for the builder `session` before [`place`] (the job base, the session's
/// variable, the build folder's), and its build folder, made if it was not there: what
/// `toolrun/job.rs` gives the builder's own `proc.run`, for the check's phases. Blocking.
fn job_env(rt: &crate::toolrun::ToolRuntime, session: &str) -> Result<JobEnv, String> {
    let mut base = rt.job_base_env();
    let var = theseus_protocol::JOB_SESSION_ENV;
    base.retain(|(k, _)| k != var);
    base.push((var.into(), session.into()));
    let dir = super::own_tree::builder_folder(rt, session)?;
    if let Some(d) = &dir {
        for (k, v) in crate::sandbox::builder_env(d) {
            base.retain(|(ek, _)| *ek != k);
            base.push((k, v));
        }
    }
    Ok((base, dir))
}

/// The class the steps run in: `l0`, `l1`, or both named (`l0+l1`) where `[sandbox]` puts one
/// phase's command in L1 and not the other's.
pub fn class_of(steps: &[Step]) -> String {
    let mut c: Vec<&str> = steps.iter().map(|(_, _, at, _)| at.class()).collect();
    c.sort_unstable();
    c.dedup();
    c.join("+")
}

/// What the builder's turn is told of a check that sent the branch back.
pub fn told(f: &Found, tree: &Path) -> String {
    let what = match f.phase {
        "fmt" => "`cargo fmt --all -- --check` found unformatted code",
        "compile" => "the tests do not compile (`cargo clippy --workspace --all-targets`)",
        _ => "clippy found warnings, which the gate's `-D warnings` makes errors",
    };
    format!(
        "Not gated yet: the pre-gate check in {} says {what}. Fix it in the tree, then call \
         self.propose_change again; this did not use a try. What it said:\n{}",
        tree.display(),
        f.text
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn krate(dir: &Path, lib: &str) {
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(
            dir.join("Cargo.toml"),
            "[package]\nname = \"mast\"\nversion = \"0.0.0\"\nedition = \"2021\"\n\n[workspace]\n",
        )
        .unwrap();
        std::fs::write(dir.join("src/lib.rs"), lib).unwrap();
    }

    async fn check(lib: &str) -> Checked {
        allow_without_cgroup();
        let d = tempfile::tempdir().unwrap();
        krate(d.path(), lib);
        let path = std::env::var("PATH").unwrap_or_default();
        let mut env = vec![
            ("PATH".to_string(), path),
            (
                "CARGO_TARGET_DIR".to_string(),
                d.path().join("target").display().to_string(),
            ),
        ];
        for k in ["HOME", "CARGO_HOME", "RUSTUP_HOME", "RUSTUP_TOOLCHAIN"] {
            if let Ok(v) = std::env::var(k) {
                env.push((k.to_string(), v));
            }
        }
        run(d.path(), &env, &Confine::default()).await
    }

    /// With no cgroup of its own, a check on the machine is not run: it is skipped, and the
    /// branch goes to its gate as before (review r2, finding 5).
    #[tokio::test]
    async fn a_check_with_no_cgroup_of_its_own_is_skipped() {
        let d = tempfile::tempdir().unwrap();
        krate(d.path(), "pub fn sail( a:u32 )->u32{a}\n");
        let env = vec![(
            "PATH".to_string(),
            std::env::var("PATH").unwrap_or_default(),
        )];
        let Checked::Skipped(why) = run(d.path(), &env, &Confine::default()).await else {
            panic!("a check with no cgroup is skipped");
        };
        assert!(why.starts_with("fmt: no cgroup of its own"), "{why}");
    }

    /// A fmt error, a compile error and a clippy warning each go back with
    /// their text and phase; a clean crate is clean; a tree with no
    /// Cargo.toml is not checked.
    #[tokio::test]
    async fn each_cheap_red_goes_back_with_its_text() {
        let Checked::Back(f) = check("pub fn sail( a:u32 )->u32{a}\n").await else {
            panic!("unformatted code goes back");
        };
        assert_eq!(f.phase, "fmt");
        assert!(f.text.contains("pub fn sail"), "{}", f.text);
        let Checked::Back(f) =
            check("pub fn sail(a: u32) -> u32 {\n    a + undefined_thing\n}\n").await
        else {
            panic!("a compile error goes back");
        };
        assert_eq!(f.phase, "compile");
        assert!(f.text.contains("E0425"), "{}", f.text);
        let Checked::Back(f) =
            check("pub fn sail(a: u32) -> u32 {\n    let b = a;\n    return b;\n}\n").await
        else {
            panic!("a clippy warning goes back");
        };
        assert_eq!(f.phase, "clippy");
        assert!(
            f.text.contains("needless_return") || f.text.contains("let_and_return"),
            "{}",
            f.text
        );
        assert_eq!(
            check("pub fn sail(a: u32) -> u32 {\n    a\n}\n").await,
            Checked::Clean
        );
        let d = tempfile::tempdir().unwrap();
        assert!(matches!(
            run(d.path(), &[], &Confine::default()).await,
            Checked::Skipped(_)
        ));
    }

    /// A shell command on the machine, as an L0 check's runs, with only `PATH`.
    async fn sh(script: &str, within: Duration) -> Result<(bool, String), String> {
        allow_without_cgroup();
        let d = tempfile::tempdir().unwrap();
        let argv = vec!["sh".to_string(), "-c".to_string(), script.to_string()];
        let env = vec![(
            "PATH".to_string(),
            std::env::var("PATH").unwrap_or_default(),
        )];
        one(
            &argv,
            d.path(),
            &env,
            &Where::Machine(Confine::default()),
            within,
        )
        .await
    }

    /// A command that writes far more than the bound on both streams: what is kept is each
    /// stream's head, at most [`L1_OUTPUT`] bytes, read as it came (review r1, finding 4).
    #[tokio::test]
    async fn an_l0_commands_output_is_kept_to_a_bounded_head() {
        let (ok, text) = sh(
            "head -c 30000000 /dev/zero | tr '\\0' o; head -c 30000000 /dev/zero | tr '\\0' e >&2; exit 1",
            Duration::from_secs(60),
        )
        .await
        .unwrap();
        assert!(!ok);
        assert_eq!(text.len(), 2 * L1_OUTPUT, "each stream's head, no more");
        assert!(
            text.starts_with('e') && text.ends_with('o'),
            "stderr, then stdout"
        );
    }

    /// A command past its bound whose shell forked a sleeper: the check returns with the whole
    /// process group killed, the sleeper too (review r1, finding 5: only the shell was).
    #[tokio::test]
    async fn a_timed_out_l0_command_leaves_no_process_behind() {
        let d = tempfile::tempdir().unwrap();
        let pid_file = d.path().join("sleeper");
        let script = format!("sleep 300 & echo $! > {}; wait", pid_file.display());
        let e = sh(&script, Duration::from_secs(1)).await.unwrap_err();
        assert!(e.contains("no answer within 1 s"), "{e}");
        let pid: u32 = std::fs::read_to_string(&pid_file)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        // Gone, or a zombie waiting on its new parent's reap: never running.
        let running =
            || theseus_kernel::tree::stat(pid).is_some_and(|s| !matches!(s.state, 'Z' | 'X'));
        for _ in 0..100 {
            if !running() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(!running(), "the sleeper {pid} outlived the check");
        // And a command that ends on its own leaves nothing either.
        let file = d.path().join("second");
        let script = format!("sleep 300 & echo $! > {}; exit 0", file.display());
        assert!(sh(&script, Duration::from_secs(30)).await.unwrap().0);
        let pid: u32 = std::fs::read_to_string(&file)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        let running =
            || theseus_kernel::tree::stat(pid).is_some_and(|s| !matches!(s.state, 'Z' | 'X'));
        for _ in 0..100 {
            if !running() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(
            !running(),
            "the sleeper {pid} outlived a command that ended"
        );
    }

    #[test]
    fn what_goes_back_is_capped_on_a_line() {
        let long: String = (0..2000).map(|i| format!("line {i}\n")).collect();
        let c = capped(&long);
        assert!(c.chars().count() < MAX_TEXT + 200);
        assert!(c.contains("more characters not shown"), "{c}");
        assert!(c.starts_with("line 0\n"));
        let f = Found {
            phase: "fmt",
            text: "Diff in src/lib.rs".into(),
        };
        let t = told(&f, Path::new("/t"));
        assert!(
            t.starts_with("Not gated yet") && t.contains("Diff in src/lib.rs"),
            "{t}"
        );
    }

    #[test]
    fn a_tree_is_sent_back_at_most_max_back_times_in_a_row() {
        let b = "self/test-precheck-cap";
        for _ in 0..MAX_BACK {
            assert!(may_send_back(b));
            sent_back(b);
        }
        assert!(!may_send_back(b), "then it goes to its gate");
        cleared(b);
        assert!(may_send_back(b));
    }
}

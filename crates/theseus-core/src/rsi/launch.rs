//! Where a self branch's code runs (issue 96; the owner, 2026-12-09: "no more sandbox for self
//! improvement builds"): **on the machine, as the daemon's user**, like any build of the
//! repository. [`Launcher`] is the one launcher: the branch's gate, the planted revert's test runs,
//! the second look, the base-red run, the merge gate with its benches, auto-revert's gate, the
//! join's count and the install's build all come through it, and each runs in the loop's own tree
//! with its own build tree, under the mask `sandbox::Sandbox::self_build_mask` gives it (the light
//! mask every shell child of the daemon has, with the loop's git directory and main's gate shown
//! read-only and of the loop's own directory only what the build needs:
//! `sandbox/self_build.rs` says what and why).
//!
//! This module was `rsi/jail.rs` until issue 96: an L1 launcher, whose view was a different machine
//! from the one the code runs on (root's files as the overflow uid, a private process table, no
//! network, its own `/tmp` and devices), and which required L1 or refused to build at all
//! (`rsi::pr` asked first). Both are gone: nothing asks whether L1 can run, and a host that can
//! make the light mask, as every host that runs a shell command of the daemon's can, builds. What
//! is left of the jail is what is still used: one launcher, its job, its two bounds (silence and
//! the clock), its log.
//!
//! A [`Place`] carries a launcher in a daemon (`Board::place`); a test's place has none and runs
//! its stand-in gate as a plain child, as before.
//!
//! Main's `may-build.sh` runs beside the daemon, outside this launcher: it is main's own reviewed
//! script, and it only reads the machine's load.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{bail, Context, Result};
use theseus_kernel::machine_run;
use theseus_kernel::mask::MaskSpec;
use theseus_kernel::probe_run::Logged;

use super::deps::Packages;
use super::tree::{phase_note, Place, Tree};
use super::watch::{self, Watch};
use crate::sandbox::Sandbox;
use crate::sandbox::{self_build_env, SelfBuild};

/// The most of each stream `Launcher::run_clocked` keeps.
pub const CLOCKED_OUTPUT: usize = 64 * 1024;

/// What a clocked job did (`Launcher::run_clocked`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Clocked {
    /// Its exit status; none when a signal ended it.
    pub code: Option<i32>,
    /// A stream of it was longer than [`CLOCKED_OUTPUT`], so its log is not the whole of what it printed.
    pub cut: bool,
}

/// The launcher of a daemon's self builds: on the machine, under the self build's mask.
#[derive(Clone)]
pub struct Launcher {
    sandbox: Arc<Sandbox>,
    /// The daemon's watch over the loop's runs (issue 99); none for a test's launcher.
    watch: Option<Arc<Watch>>,
}

impl std::fmt::Debug for Launcher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Launcher")
    }
}

/// One command of a self build.
pub struct Job<'a> {
    /// What the run is, as its `self.run` row names it: `gate`, `tests`, `planted revert`, ...
    pub kind: &'static str,
    pub tree: &'a Tree,
    /// More files the command reads and must not write (main's copy of the gate).
    pub ro: Vec<PathBuf>,
    pub argv: Vec<OsString>,
    /// Variables beside `sandbox::self_build_env`'s.
    pub env: Vec<(String, String)>,
    pub log: &'a Path,
    pub limit: Duration,
}

impl Launcher {
    pub fn new(sandbox: Arc<Sandbox>) -> Self {
        Self {
            sandbox,
            watch: None,
        }
    }

    /// This launcher, its runs watched by `watch` (issue 99): each is looked at while it runs, its
    /// row written when it ends, and the owner told at once of a reach he approves.
    #[must_use]
    pub fn watched(mut self, watch: Arc<Watch>) -> Self {
        self.watch = Some(watch);
        self
    }

    /// The run `j` begins under the watch, with the mark its processes will carry; none without a
    /// watch.
    fn begin(&self, p: &Place, j: &Job<'_>) -> Option<(Arc<Watch>, Arc<watch::Run>)> {
        let w = self.watch.clone()?;
        // What main's keel guard holds, looked at in the run's tree.
        let keel = w.keel(&p.repo);
        let paths = w.paths(&p.state, Some(j.tree.dir.clone()), keel);
        let run = w.begin(watch::Begin {
            kind: j.kind.to_string(),
            branch: Some(j.tree.branch.clone()),
            tree: j.tree.dir.clone(),
            command: Self::argv(j).join(" "),
            mark: watch::mark(j.kind),
            pid: None,
            paths,
        });
        Some((w, run))
    }

    /// The mask and the environment `j` runs under: the self build's mask over this daemon's floor,
    /// and the whole of the command's environment. Its overlays' scratch is a fresh directory in the
    /// build tree, which `run_blocking` and `run_clocked` remove when the run ends.
    pub fn prepare(&self, p: &Place, j: &Job<'_>) -> (MaskSpec, Vec<(String, String)>) {
        let (mask, env, _pin) = self.prepare_held(p, j, &scratch_in(j.tree));
        (mask, env)
    }

    fn prepare_held(
        &self,
        p: &Place,
        j: &Job<'_>,
        scratch: &Path,
    ) -> (MaskSpec, Vec<(String, String)>, Option<Packages>) {
        let repo = theseus_tools::paths::canonical_best_effort(&p.repo);
        let home = crate::config::expand("~");
        // The packages the pipeline fetched for this tree's lock files, whichever tree they were
        // fetched for (`deps::provide`, keyed by the lock files' content): cargo and npm read them
        // as their home and cache, and still fetch nothing themselves.
        let packages = Packages::of(p, j.tree);
        let mut env = self_build_env(&home, &j.tree.target);
        env.extend(j.env.iter().cloned());
        env.extend(p.env.iter().map(|(k, v)| {
            (
                k.to_string_lossy().into_owned(),
                v.to_string_lossy().into_owned(),
            )
        }));
        // Last, so nothing before it names another cache for cargo or npm.
        env.extend(packages.iter().flat_map(Packages::env));
        let mask = self.sandbox.self_build_mask(
            &SelfBuild {
                tree: &j.tree.dir,
                target: &j.tree.target,
                repo: &repo,
                state: &p.state,
                read_only: &j.ro,
                packages: packages.as_ref().map(|k| k.dir.as_path()),
                scratch,
            },
            &env,
        );
        (mask, env, packages)
    }

    fn argv(j: &Job<'_>) -> Vec<String> {
        j.argv
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect()
    }

    /// Run the command on the machine and wait, on the calling thread. Its exit code; a stop at its
    /// limit or a start that failed is an error.
    pub fn run_blocking(&self, p: &Place, j: &Job<'_>) -> Result<Option<i32>> {
        let watched = self.begin(p, j);
        let r = self.run_blocking_as(p, j, watched.as_ref().map(|(_, r)| r.mark()));
        if let Some((w, run)) = watched {
            w.end(&run, r.as_ref().ok().copied().flatten());
        }
        r
    }

    fn run_blocking_as(&self, p: &Place, j: &Job<'_>, mark: Option<&str>) -> Result<Option<i32>> {
        crate::sandbox::keep_links().map_err(|why| anyhow::anyhow!("{why}"))?;
        let scratch = scratch_in(j.tree);
        let (mask, mut env, _packages) = self.prepare_held(p, j, &scratch);
        if let Some(m) = mark {
            env.push((machine_run::MARK.to_string(), m.to_string()));
        }
        let log = std::fs::File::create(j.log).context("opening the build's log")?;
        let ms = u64::try_from(j.limit.as_millis()).unwrap_or(u64::MAX);
        let Logged {
            code,
            timed_out,
            failed,
            silent_ms,
            ..
        } = machine_run::run_logged(&mask, &Self::argv(j), &j.tree.dir, env, log, ms);
        let _ = super::tree::remove_all(&scratch);
        let _ = scratch.parent().map(std::fs::remove_dir);
        crate::sandbox::keep_links().map_err(|why| anyhow::anyhow!("{why}"))?;
        if timed_out {
            // Both sides of this join carry something the stop needs: x1zz8's
            // distinction between a silent build and one still printing at its
            // ceiling, and vv4km's phase note. Keep both.
            let phase = phase_note(j.log);
            match silent_ms {
                Some(_) => bail!(
                    "the build printed nothing for {} minutes and was stopped; its log's last phase line: {phase}",
                    j.limit.as_secs() / 60
                ),
                None => bail!(
                    "the build was still printing at its ceiling, {} minutes, and was stopped; its log's last phase line: {phase}",
                    j.limit.as_secs() * u64::from(theseus_kernel::patience::CEILING_FACTOR) / 60
                ),
            }
        }
        match (code, failed) {
            (Some(c), _) => Ok(Some(c)),
            (None, Some(why)) => bail!("{why}"),
            (None, None) => Ok(None),
        }
    }

    /// `run_blocking` bounded by the clock instead of by silence: the whole job is stopped `j.limit` after it
    /// starts, printing or not (the self-join's count, issue 45: a report, whose two runs share one limit). At
    /// most [`CLOCKED_OUTPUT`] bytes of each stream are kept, written to `j.log`, the standard output first; a
    /// stream cut there is followed in the log by a line of this code's saying so, and the result says it too
    /// (`Clocked::cut`), which nothing the job prints can set.
    pub fn run_clocked(&self, p: &Place, j: &Job<'_>) -> Result<Clocked> {
        let watched = self.begin(p, j);
        let r = self.run_clocked_as(p, j, watched.as_ref().map(|(_, r)| r.mark()));
        if let Some((w, run)) = watched {
            w.end(&run, r.as_ref().ok().and_then(|c| c.code));
        }
        r
    }

    fn run_clocked_as(&self, p: &Place, j: &Job<'_>, mark: Option<&str>) -> Result<Clocked> {
        crate::sandbox::keep_links().map_err(|why| anyhow::anyhow!("{why}"))?;
        let scratch = scratch_in(j.tree);
        let (mask, mut env, _packages) = self.prepare_held(p, j, &scratch);
        if let Some(m) = mark {
            env.push((machine_run::MARK.to_string(), m.to_string()));
        }
        let ms = u64::try_from(j.limit.as_millis()).unwrap_or(u64::MAX);
        let (r, cut) = machine_run::run_with(
            &mask,
            &Self::argv(j),
            (j.tree.dir.as_path(), env),
            ms,
            CLOCKED_OUTPUT,
        );
        let _ = super::tree::remove_all(&scratch);
        let _ = scratch.parent().map(std::fs::remove_dir);
        crate::sandbox::keep_links().map_err(|why| anyhow::anyhow!("{why}"))?;
        let kept = |text: String, was_cut: bool, name: &str| {
            if !was_cut {
                return text;
            }
            let end = if text.is_empty() || text.ends_with('\n') {
                ""
            } else {
                "\n"
            };
            format!("{text}{end}[the job's {name} was cut at {CLOCKED_OUTPUT} bytes]\n")
        };
        let log = [
            kept(r.stdout, cut.stdout, "standard output"),
            kept(r.stderr, cut.stderr, "standard error"),
        ];
        std::fs::write(j.log, log.concat()).context("writing the job's log")?;
        match r.failed {
            Some(why) => bail!("{why}"),
            None => Ok(Clocked {
                code: r.code,
                cut: cut.stdout || cut.stderr,
            }),
        }
    }

    /// `run_blocking` on the blocking pool.
    pub async fn run(&self, p: &Place, j: Job<'_>) -> Result<Option<i32>> {
        let (launcher, place) = (self.clone(), p.clone());
        let (tree, log) = (j.tree.clone(), j.log.to_path_buf());
        let owned = (j.ro, j.argv, j.env, j.limit);
        let kind = j.kind;
        tokio::task::spawn_blocking(move || {
            let job = Job {
                kind,
                tree: &tree,
                ro: owned.0,
                argv: owned.1,
                env: owned.2,
                log: &log,
                limit: owned.3,
            };
            launcher.run_blocking(&place, &job)
        })
        .await
        .context("the build's thread failed")?
    }
}

/// A fresh directory in `tree`'s build tree for one run's overlays (`SelfBuild::scratch`): on disk,
/// beside what the build writes, and never one another run has.
fn scratch_in(tree: &Tree) -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    tree.target.join(".theseus-run").join(format!(
        "{}-{}-{}",
        std::process::id(),
        theseus_protocol::now_unix_ms(),
        N.fetch_add(1, Ordering::Relaxed)
    ))
}

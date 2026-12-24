//! Where a self branch's code runs (issue 96: "no more sandbox for self improvement builds"; issue
//! 99: no mask either): **on the machine, as the daemon's user, bare**, like any build of the
//! repository. [`Launcher`] is the one launcher: the branch's gate, the planted revert's test runs,
//! the second look, the base-red run, the merge gate with its benches, auto-revert's gate, the
//! join's count and the install's build all come through it, and each runs in the loop's own tree
//! with its own build tree and the environment `sandbox::self_build_env` gives it, under nothing:
//! root's files are root's, the daemon's socket, its config and the owner's keys are there as they
//! are for the daemon. What a run does is watched (`rsi::watch`): each run leaves a `self.run` row,
//! and the owner is told at once of a reach he approves.
//!
//! This module was `rsi/jail.rs` until issue 96: an L1 launcher, whose view was a different machine
//! from the one the code runs on (root's files as the overflow uid, a private process table, no
//! network, its own `/tmp` and devices). Issue 96 replaced L1 with the light mask; issue 99 took the
//! mask off as well, because in its user namespace root's files were still the overflow uid's and
//! main's sudo tests still failed in the loop's own gate. What is left is one launcher, its job, its
//! two bounds (silence and the clock), its log and its watch.
//!
//! A [`Place`] carries a launcher in a daemon (`Board::place`); a test's place has none and runs
//! its stand-in gate as a plain child, as before.
//!
//! Main's `may-build.sh` runs beside the daemon, outside this launcher: it is main's own reviewed
//! script, and it only reads the machine's load.

use std::ffi::OsString;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{bail, Context, Result};
use theseus_kernel::machine_run;
use theseus_kernel::probe_run::Logged;

use super::deps::Packages;
use super::tree::{phase_note, waits_note, Place, Stop, Tree, MAY_BUILD_WAIT};
use super::turns::Turns;
use super::watch::{self, Watch};
use crate::sandbox::self_build_env;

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

/// The launcher of a daemon's self builds: on the machine, bare.
#[derive(Clone, Default)]
pub struct Launcher {
    /// The daemon's watch over the loop's runs (issue 99); none for a test's launcher.
    watch: Option<Arc<Watch>>,
    /// Who compiles on this machine (issue 171): a run waits for its turn.
    turns: Arc<Turns>,
    /// Its runs stand first in line ([`Self::first`]).
    first: bool,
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
    pub argv: Vec<OsString>,
    /// Variables beside `sandbox::self_build_env`'s.
    pub env: Vec<(String, String)>,
    pub log: &'a Path,
    pub limit: Duration,
}

impl Launcher {
    pub fn new() -> Self {
        Self::default()
    }

    /// This launcher, its runs watched by `watch` (issue 99): each is looked at while it runs, its
    /// row written when it ends, and the owner told at once of a reach he approves.
    #[must_use]
    pub fn watched(mut self, watch: Arc<Watch>) -> Self {
        self.watch = Some(watch);
        self
    }

    /// This launcher, its runs taking their turns in `turns`, with whatever else of Theseus's compiles.
    #[must_use]
    pub fn in_turn(mut self, turns: Arc<Turns>) -> Self {
        self.turns = turns;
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

    /// The environment `j` runs under, the whole of it, and the packages it reads, held for the run.
    pub fn prepare(&self, p: &Place, j: &Job<'_>) -> (Vec<(String, String)>, Option<Packages>) {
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
        (env, packages)
    }

    fn argv(j: &Job<'_>) -> Vec<String> {
        j.argv
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect()
    }

    /// This launcher for a run that the owner waits for: it is the next to have its turn.
    #[must_use]
    pub fn first(mut self) -> Self {
        self.first = true;
        self
    }

    /// Run the command on the machine and wait, on the calling thread. Its exit code; a stop at its
    /// limit or a start that failed is an error. Every run here compiles, so it waits for its turn first
    /// ([`super::turns`]): its limit counts from its start, and only a stop ends the wait.
    pub fn run_blocking(&self, p: &Place, j: &Job<'_>) -> Result<Option<i32>> {
        let turn = self
            .turns
            .line_up(&format!("the {} of {}", j.kind, j.tree.branch), None);
        if self.first {
            turn.goes_first();
        }
        let stopped = || match theseus_kernel::own_runs::stopping() {
            true => Some("stopped by the daemon's stop".to_string()),
            false => p.stop.as_ref().and_then(Stop::check),
        };
        // Asked before the start too: his stop may have come between two of the loop's steps.
        if let Some(why) = stopped() {
            bail!("{why}");
        }
        let (t0, mut told) = (std::time::Instant::now(), 0);
        let waits = |on: &str| {
            // He is told as he is of a wait for may-build: every half hour.
            if t0.elapsed() >= MAY_BUILD_WAIT * (told + 1) {
                told += 1;
                if let Some(n) = &p.notify {
                    let on = format!("it waits for its turn to compile, behind {on}");
                    n.send(waits_note(&j.tree.slug, t0.elapsed(), &on));
                }
            }
            stopped()
        };
        if let Some(waited) = turn.wait_blocking(waits).map_err(anyhow::Error::msg)? {
            tracing::info!(kind = j.kind, branch = %j.tree.branch, %waited, "self: a run had its turn");
        }
        let watched = self.begin(p, j);
        let r = self.run_blocking_as(p, j, watched.as_ref().map(|(_, r)| r.mark()));
        if let Some((w, run)) = watched {
            w.end(&run, r.as_ref().ok().copied().flatten());
        }
        r
    }

    fn run_blocking_as(&self, p: &Place, j: &Job<'_>, mark: Option<&str>) -> Result<Option<i32>> {
        let (mut env, _packages) = self.prepare(p, j);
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
        } = machine_run::run_logged(&Self::argv(j), &j.tree.dir, env, log, ms);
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
        let (mut env, _packages) = self.prepare(p, j);
        if let Some(m) = mark {
            env.push((machine_run::MARK.to_string(), m.to_string()));
        }
        let ms = u64::try_from(j.limit.as_millis()).unwrap_or(u64::MAX);
        let (r, cut) = machine_run::run_with(
            &Self::argv(j),
            (j.tree.dir.as_path(), env),
            ms,
            CLOCKED_OUTPUT,
        );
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
        let owned = (j.argv, j.env, j.limit);
        let kind = j.kind;
        tokio::task::spawn_blocking(move || {
            let job = Job {
                kind,
                tree: &tree,
                argv: owned.0,
                env: owned.1,
                log: &log,
                limit: owned.2,
            };
            launcher.run_blocking(&place, &job)
        })
        .await
        .context("the build's thread failed")?
    }
}

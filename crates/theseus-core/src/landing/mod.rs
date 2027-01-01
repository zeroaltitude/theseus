//! **Landing**: finished work on Theseus himself, from a commit to the running program (`docs/design/landing.md`).
//!
//! One act does it, `work.land` ([`tool`]), called in a turn that is the owner's request (`config_change::wall::his`). Who thought of
//! the work changes nothing here, and nobody is asked. One pass at a time ([`pass`]) takes each landing through its steps:
//!
//! 1. **The lock** ([`lock`]), which whoever lands by hand takes too.
//! 2. **The merge** with the remote's main of now, in the one tree a landing has ([`git`]), and the line count that main's gate asks for.
//! 3. **What becomes public** ([`public`]): no value of the vault, and one question to Jev. A finding goes to the owner.
//! 4. **The signature**, and **main's own gate** on that merge, whole ([`gate`]). Tests that failed are run once more, alone. Its
//!    release build goes on beside the gate ([`ahead`]), and is thrown away when the gate is not green.
//! 5. **The door** (`owner_proof::door`): main's guard over the merge, the push, never forced. Main moved: from 2 again.
//! 6. **The install** ([`install`]): the root helper, the restart, the health check, and back by itself.
//!
//! The book ([`book`]) is written before each step that cannot be done twice, so a restart goes on where it was. Whoever called hears how
//! it ended, by the wake the call set; the owner hears one line, once the new program serves, and one in the morning ([`day`]).

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use anyhow::{bail, Context, Result};
use theseus_kernel::children::{self, Kind};

mod ahead;
pub mod book;
mod day;
pub mod gate;
pub mod git;
pub mod install;
pub mod lock;
mod pass;
mod public;
pub mod signers;
pub mod tool;
pub mod tree_git;

#[cfg(test)]
pub(crate) mod tests;

pub use pass::Board;
pub use tool::LAND;

/// The clone that lands, and the state directory its tree, its build and its logs are under.
#[derive(Debug, Clone)]
pub struct Place {
    pub repo: PathBuf,
    pub state: PathBuf,
    /// The name of its tree.
    tree: &'static str,
}

impl Place {
    /// The landing clone of `cfg`, or the repository at `repo` for somebody who only reads it.
    pub fn of(cfg: &crate::Config, repo: &Path) -> Self {
        Self {
            repo: repo.to_path_buf(),
            state: cfg.state_dir(),
            tree: "landing",
        }
    }

    /// The same, with the tree of the release build: a second one, so that it can go on beside the gate.
    fn releases(&self) -> Self {
        Self {
            tree: "landing-release",
            ..self.clone()
        }
    }

    /// Where the tree, the build and the logs are: what the self loop used before, so what the owner mounted there serves on.
    pub fn root(&self) -> PathBuf {
        self.state.join("self")
    }

    pub fn tree(&self) -> PathBuf {
        self.root().join("trees").join(self.tree)
    }

    pub fn target(&self) -> PathBuf {
        self.root().join("target").join("landing")
    }

    /// Main's scripts as they ran, and every log.
    pub fn gates(&self) -> PathBuf {
        self.root().join("gates")
    }

    /// `git <args>` in `dir`, which is the clone or a worktree of it, never prompting and running nothing its settings name
    /// ([`tree_git`]).
    pub(crate) fn git_command(&self, dir: &Path, args: &[&str]) -> Result<Command> {
        let mut c = tree_git::command(&self.repo, dir, args)?;
        c.env("GIT_TERMINAL_PROMPT", "0")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        Ok(c)
    }

    pub fn git(&self, dir: &Path, args: &[&str]) -> Result<Output> {
        let mut c = self.git_command(dir, args)?;
        let child = children::spawn(Kind::Owned, || c.spawn(), |c| Some(c.id()));
        Ok(child.context("git could not start")?.wait_with_output()?)
    }

    /// `git` that must succeed: its stdout, trimmed.
    pub fn git_ok(&self, dir: &Path, args: &[&str]) -> Result<String> {
        said(args, &self.git(dir, args)?)
    }

    /// The key the clone signs with.
    pub fn signing_key(&self) -> Option<String> {
        let key = self.git_ok(&self.repo, &["config", "--get", "user.signingkey"]);
        key.ok().filter(|k| !k.is_empty())
    }
}

/// What a git that succeeded printed, trimmed; else what it said, as an error.
fn said(args: &[&str], o: &Output) -> Result<String> {
    if !o.status.success() {
        let why = String::from_utf8_lossy(&o.stderr);
        bail!("git {} failed: {}", args.join(" "), why.trim());
    }
    Ok(String::from_utf8_lossy(&o.stdout).trim().to_string())
}

/// A commit's first twelve characters.
pub fn short(c: &str) -> &str {
    // plain cut: a commit id is git's own hex, never a secret
    c.get(..12).unwrap_or(c)
}

/// Blocking work on the blocking pool.
pub(crate) async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    tokio::task::spawn_blocking(f).await?
}

/// The remote a landing reads main from and pushes it to.
pub fn remote_of(cfg: &crate::Config) -> &str {
    cfg.landing.remote.as_deref().unwrap_or("origin")
}

/// Remove `path` with all under it, also where a build took the right to write away.
pub(crate) fn remove_all(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    fn open(dir: &Path) {
        let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            // The listing's own word: a link is a link, and is not followed.
            if e.file_type().is_ok_and(|t| t.is_dir()) {
                open(&e.path());
            }
        }
    }
    match std::fs::remove_dir_all(path) {
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
            open(path);
            std::fs::remove_dir_all(path)
        }
        done => done,
    }
}

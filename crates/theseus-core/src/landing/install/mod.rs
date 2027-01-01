//! The install of what main holds, and back by itself (issue 22; `docs/root-install.md` says what the root-owned directory
//! protects).
//!
//! The service is a user unit whose `ExecStart` names `/usr/local/lib/theseus/<commit8>/theseusd`, in a directory that only the
//! administrator writes. He installed once a helper (`theseus-root-install`, behind one sudoers rule: `scripts/root-install.sh`) that
//! copies the four programs of a commit from one staging directory into such a directory. This is the daemon's side:
//!
//! 1. **[`run`]**: the merge is built, its programs are staged, the helper runs through `sudo -n`, the start command in force
//!    ([`start`]) is pointed at the new directory, systemd is asked that it will run that, and a unit of its own restarts the service
//!    and **waits for the new daemon's word**. Without it the unit points the service back and restarts it onto the build before. At
//!    most two restarts, never a loop.
//! 2. **[`verify`]**, at the next start: the daemon that is the build the install named says so once it is healthy, and points the
//!    person's commands at itself ([`commands`]). The one that is not was put back, and the landing says it.
//!
//! Every step is a `self.root_install` row.

mod commands;
mod machine;
mod run;
mod start;
mod unit;
mod verify;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_ahead;
#[cfg(test)]
mod tests_dropin;
#[cfg(test)]
mod tests_his_day;
#[cfg(test)]
mod tests_stage;
#[cfg(test)]
mod tests_start;

use std::path::{Path, PathBuf};
use std::sync::{Arc, PoisonError};

use anyhow::Result;
use serde::{Deserialize, Serialize};

pub use commands::Commands;
pub(crate) use machine::helper_word;
pub use machine::{Sudo, UserUnit};
pub use unit::{exec_program, repoint, rooted, Rooted};

/// The programs an install puts in: what the helper takes, no more and no less.
pub const BINARIES: &[&str] = &["theseusd", "theseus", "theseus-tui", "theseus-index"];
/// The service that is restarted (`scripts/user-service.sh`'s unit).
pub const SERVICE: &str = "theseusd.service";
/// The helper, as the administrator's step installs it.
pub const HELPER: &str = "/usr/local/sbin/theseus-root-install";
/// The one directory the helper reads from, owned by the service's user.
pub const STAGE_DIR: &str = "/var/lib/theseus-root-install/stage";
/// Where the builds are, one directory per commit.
pub const LIB_DIR: &str = "/usr/local/lib/theseus";
/// How long the restart waits for the new daemon's word before it goes back.
pub const CONFIRM_WITHIN_SECS: u64 = 240;
/// How long the new daemon waits to be healthy before it gives that word.
pub const HEALTHY_WITHIN_SECS: u64 = 120;
/// The directory in the store's that holds that word, and its name there: on the floor, where no tool writes.
const DIR: &str = "self-install";
const SIGNAL: &str = "confirmed";

/// Whether the administrator's helper is there and this account may run it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Presence {
    Installed,
    NotInstalled(String),
}

/// The helper and what feeds it: a seam, so that a test's stand-in answers for a machine it is not.
pub trait Helper: Send + Sync {
    fn presence(&self) -> Presence;
    /// Put the four programs of a build (`release`'s files) in the staging directory, replacing what it held.
    fn stage(&self, release: &Path) -> Result<()>;
    /// Empty it again: a few hundred megabytes are not left there.
    fn unstage(&self) -> Result<()>;
    /// Run the helper for `commit`: its one-line answer, or why it refused.
    fn install(&self, commit: &str) -> Result<String>;
    /// `program` is what the helper installs: a plain file, root's, that no one else can write.
    fn check_installed(&self, program: &Path) -> Result<()>;
}

/// The user's units, and the restart: a seam as [`Helper`] is.
pub trait Units: Send + Sync {
    /// The file that holds the start command in force, as it is.
    fn read(&self) -> Result<Unit>;
    /// Write that file's text in one step, keeping its permissions.
    fn write(&self, at: &Path, text: &str) -> Result<()>;
    /// What systemd will run to start the service, after reloading its units: one program per start command.
    fn will_run(&self) -> Result<Vec<String>>;
    /// Start the unit that runs `script`, named for `short`: the restart that waits and goes back.
    fn restart(&self, script: &str, short: &str) -> Result<String>;
    /// The commands in the person's terminal lead to the build in the directory `build` from here on.
    fn commands(&self, build: &str) -> Commands;
}

/// The file that holds the start command in force: the unit itself, or a drop-in that sets `ExecStart=`.
#[derive(Debug, Clone)]
pub struct Unit {
    pub path: PathBuf,
    pub text: String,
    /// Why Theseus will not write that file, in words for the owner.
    pub refusal: Option<String>,
}

/// Where an install is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Restarting,
    Started,
    Confirmed,
    RolledBack,
}

/// The install under way, or the last one, kept in the store: the daemon that wrote it is not the one that reads it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Pending {
    /// The commit installed.
    pub merge: String,
    pub what: String,
    /// The program the service ran before, and the one it is to run.
    pub old_program: String,
    pub new_program: String,
    /// The file that held the start command, and its text as it was: the way back.
    pub unit: PathBuf,
    pub unit_before: String,
    pub requested_ms: u64,
    pub stage: Stage,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

/// The machine: its helper and its units, or a test's.
#[derive(Clone)]
pub struct Machine {
    pub helper: Arc<dyn Helper>,
    pub units: Arc<dyn Units>,
}

impl Default for Machine {
    fn default() -> Self {
        Self {
            helper: Arc::new(Sudo::default()),
            units: Arc::new(UserUnit::default()),
        }
    }
}

/// What a landing's board has of the machine.
#[derive(Default)]
pub struct Seam(std::sync::Mutex<Machine>);

impl std::fmt::Debug for Seam {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Seam")
    }
}

impl Seam {
    pub(super) fn get(&self) -> Machine {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    #[cfg(test)]
    pub(super) fn stand_in(&self, m: Machine) {
        *self.0.lock().unwrap() = m;
    }
}

/// Where the new daemon's word is written and looked for.
fn signal(cfg: &crate::Config) -> PathBuf {
    crate::rpc::store_dir(&cfg.state_dir(), false)
        .join(DIR)
        .join(SIGNAL)
}

/// The first eight digits of a commit: what its directory is named.
pub fn short(commit: &str) -> &str {
    // plain cut: a commit id is git's own hex, never a secret
    commit.get(..8).unwrap_or(commit)
}

/// Where the program of `commit`'s build is.
pub fn program_of(commit: &str) -> PathBuf {
    Path::new(LIB_DIR).join(short(commit)).join("theseusd")
}

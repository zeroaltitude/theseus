//! An unused build folder of Theseus's own is not held (the owner, 2026-12-30: "1. yes", to teaching the delete
//! check to recognise "my own build folders there when no running program is using them").
//!
//! The reversibility layer (`toolrun/reversible.rs`) holds a removal that would lose what nothing holds a copy of. A
//! cargo build folder loses nothing, but `undo_regen`'s table knows one only as `target` beside a `Cargo.toml`, and
//! Theseus's are `<root>/<name>`. So where `[judge] build_root` names that root, this module LOWERS A HOLD, and only
//! a hold: never `irreversible_final`, never a refusal, and never before the judge has answered. Off unless the
//! setting is made.
//!
//! What it reads is an `rm` given as an argv ([`own_removals::rm_paths`]), every operand a direct child of the root.
//! A shell line, a batch and any other program are held as before, for code cannot say what they remove. Then each
//! folder must be cargo's output by what is in it (`shape`), and no running program may be using it (`procs`). What
//! cannot be read is a no. A call of the self loop is not read here: its places are `rsi::own_removals`'s.
//!
//! The same look lets the daemon remove finished folders by itself where their disk is short (`room`).
//!
//! The look is made after the judge's answer, so as near the removal as the gate can be. What remains between the
//! two, and the rest of the design, is in `docs/design/undo-own-builds.md`.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::Value;
use theseus_tools::{Plan, Tool};

use super::ToolRuntime;
use crate::judge::undo::{Says, UndoVerdict};
use crate::policy::{Decision, Posture};
use crate::rsi::{own_removals, own_tree};

mod procs;
mod room;
mod shape;

pub(crate) use room::{clear, kept, short, Cleared};

/// The longest one look may take: past it the folder is not recognised.
const LOOK: Duration = Duration::from_secs(30);
/// What it is given beyond that, for one read that does not come back: then nobody waits for it, and the hold stands.
const STUCK: Duration = Duration::from_secs(5);

/// What the look came to for a call that was held.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Look {
    /// Nothing here is a build folder's removal: held as before, with nothing to add.
    Other,
    /// It names the build root, and stays held: why, for the hold's words.
    Kept(String),
    /// Every folder it removes is unused cargo output: what the decision says.
    Unused(String),
}

/// Where the look reads the machine from; a test gives its own.
#[derive(Debug, Clone)]
struct Host {
    proc: PathBuf,
    /// The user the daemon runs as.
    me: u32,
}

impl Host {
    fn here() -> Self {
        Self {
            proc: "/proc".into(),
            // SAFETY: geteuid has no preconditions and cannot fail.
            me: unsafe { libc::geteuid() },
        }
    }
}

/// `paths` looked at: each must be an unused build folder directly under `root`.
fn look(root: &Path, paths: &[PathBuf], host: &Host) -> Look {
    let Ok(real) = root.canonicalize() else {
        return Look::Other;
    };
    // The operand's own directory resolved, and its last part as written: `rm` removes a link, not its target.
    let placed: Vec<Option<PathBuf>> = (paths.iter())
        .map(|p| Some(p.parent()?.canonicalize().ok()?.join(p.file_name()?)))
        .collect();
    if !placed.iter().flatten().any(|p| p.starts_with(&real)) {
        return Look::Other;
    }
    let until = Instant::now() + LOOK;
    let read = || {
        if real != root {
            return Err(format!("{} is reached through a link", root.display()));
        }
        let mut folders = Vec::new();
        for (p, named) in placed.iter().zip(paths) {
            match p {
                Some(p) if p.parent() == Some(&real) => {
                    folders.push(shape::Folder::read(&real, p, host.me, until)?)
                }
                _ => return Err(format!("{} is not directly under it", named.display())),
            }
        }
        procs::unused(host, &folders, until)
    };
    match read() {
        Ok(passed) => Look::Unused(format!(
            "an unused build folder of its own; no running program was seen using it, {passed}"
        )),
        Err(why) => Look::Kept(format!(
            "Not taken for an unused build folder under {}: {why}.",
            root.display()
        )),
    }
}

/// The verdict the gate acts on, and what the look came to: a hold on the removal of unused build folders becomes
/// `reversible`; every other verdict is returned as it was.
pub(crate) async fn lowered(
    rt: &ToolRuntime,
    session: &str,
    tool: &dyn Tool,
    plan: &Plan,
    input: &Value,
    v: Option<UndoVerdict>,
) -> (Option<UndoVerdict>, Look) {
    let root = (rt.judge.get()).and_then(|j| j.config().build_root.as_deref().map(PathBuf::from));
    let (Some(held), Some(root)) = (v.as_ref().filter(|v| v.holds()), root) else {
        return (v, Look::Other);
    };
    if own_tree::is_self(rt, session) {
        return (v, Look::Other);
    }
    let found = match own_removals::rm_paths(rt, tool, plan, input) {
        Some(paths) => {
            let host = host(&root);
            let looked = tokio::task::spawn_blocking(move || look(&root, &paths, &host));
            match tokio::time::timeout(LOOK + STUCK, looked).await {
                Ok(Ok(found)) => found,
                Ok(Err(_)) | Err(_) => Look::Kept("The look for an unused build folder did not end.".into()),
            }
        }
        None if names(plan, &root) => Look::Kept(format!(
            "An unused build folder under {} may be removed by a call of its own: `rm` as an argv \
             (`{{\"argv\": [\"rm\", \"-rf\", \"<folder>\"]}}`, no shell line, no `env`), with nothing else in it.",
            root.display()
        )),
        None => Look::Other,
    };
    if let Look::Unused(why) = &found {
        tracing::info!(
            session,
            tool = tool.name(),
            why,
            "a build folder's removal is not held"
        );
        let v = UndoVerdict {
            says: Says::Reversible,
            ..held.clone()
        };
        return (Some(v), found);
    }
    (v, found)
}

/// Whether a program call this module does not read writes the root's name.
fn names(plan: &Plan, root: &Path) -> bool {
    let root = root.to_string_lossy();
    let steps = plan.steps.iter().flatten().flatten();
    (plan.argv.iter().flatten().chain(steps)).any(|a| a.contains(root.as_ref()))
}

/// The decision with what the look found, where the call runs without asking: in the gate's record and its notice.
pub(crate) fn told(mut d: Decision, look: &Look) -> Decision {
    if let (Look::Unused(why), true) = (look, d.posture != Posture::Approve) {
        d.reason = format!("{}; {why}", d.reason);
        if let Some(n) = &mut d.notify {
            n.rule = format!("{}; {why}", n.rule);
        }
    }
    d
}

#[cfg(not(test))]
fn host(_: &Path) -> Host {
    Host::here()
}

/// A test's machine, by the build root it made.
#[cfg(test)]
static HOSTS: std::sync::Mutex<Vec<(PathBuf, Host)>> = std::sync::Mutex::new(Vec::new());

#[cfg(test)]
fn host(root: &Path) -> Host {
    let hosts = HOSTS.lock().unwrap();
    (hosts.iter().find(|(r, _)| r == root)).map_or_else(Host::here, |(_, h)| h.clone())
}

#[cfg(test)]
pub(crate) mod tests;

//! `[lsp] warm` (build 263, item 1): roots a server is started for after
//! the daemon serves, so a rust-analyzer that takes minutes to load its index
//! is ready before the first call. Off unless the config names a root.
//!
//! - **Never on the start path.** The starts wait as long after serving as
//!   the index tender does, and a few seconds more (the cgroup phase first),
//!   on a task of their own (AGENTS.md's FAST: the lifecycle bench's 50 ms).
//! - **The same gate and confinement as any start.** Each root's start is
//!   judged at `proc.run`'s posture for the server's argv
//!   ([`super::judge_start`]); a start that would ask first (approve, or the
//!   floor) is not made, since no one is there to answer: the first call
//!   starts it once approved. The spawn is the board's own.
//! - **Refused where a call's start would be.** A root inside the self
//!   loop's directory (its trees: theseus-kq4z4, no server outside L1 there),
//!   or outside the workspace roots, starts nothing.
//! - **Seen in** `lsp.started` and `lsp.ready` as any start, and in
//!   `lsp.failed` (`why` beginning `warm:`) for a root refused or a start
//!   that failed.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use theseus_tools::{Access, Plan, Resource};

use super::{Board, Spec};
use crate::fact::lsp::LspFailed;
use crate::policy::{Decision, Posture};
use crate::toolrun::ToolRuntime;

/// How long after the index tender's start the warm starts wait.
const AFTER_TENDER: Duration = Duration::from_secs(5);

impl crate::Core {
    /// After serving: a server started for each `[lsp] warm` root, in the
    /// background, when any is named.
    pub fn lsp_warm_after_serving(self: &Arc<Self>) {
        let Some(board) = self.tools.lsp.clone() else {
            return;
        };
        if board.warm.is_empty() {
            return;
        }
        let core = self.clone();
        tokio::spawn(async move {
            tokio::time::sleep(crate::tender::START_AFTER + AFTER_TENDER).await;
            core.lsp_warm_now().await;
        });
    }

    /// Each `[lsp] warm` root's server, started now, one after another.
    pub(crate) async fn lsp_warm_now(&self) {
        let Some(board) = self.tools.lsp.clone() else {
            return;
        };
        for named in board.warm.clone() {
            match decide(&self.tools, &board, &named) {
                Ok((spec, root)) => {
                    // A failed start records itself (`lsp.failed`).
                    let _ = board.live(&spec, &root).await;
                }
                Err((root, why)) => board.record(&LspFailed {
                    server: "",
                    root: &root,
                    pid: None,
                    why: &format!("warm: {why}"),
                }),
            }
        }
    }
}

/// Whether `root`, as it resolves, is inside the self loop's directory (its trees, build folders
/// and review scratch), where no server of the board's own starts: a warm one, or any session's
/// but a self task's in its own tree (`Board::self_dir_refuses`, review r2, finding 3).
pub(crate) fn in_self_dir(rt: &ToolRuntime, root: &std::path::Path) -> bool {
    theseus_tools::paths::canonical_best_effort(root)
        .starts_with(crate::rsi::own_tree::self_dir(rt))
}

/// The server and root a warm root `named` starts, or the root and why
/// none starts: the self loop's directory, a root outside the workspace, no
/// server's marker there, or a start that would ask first.
pub(crate) fn decide(
    rt: &ToolRuntime,
    board: &Board,
    named: &str,
) -> Result<(Spec, PathBuf), (PathBuf, String)> {
    let root = theseus_tools::paths::canonical_best_effort(&crate::config::expand(named));
    let no = |why: String| Err((root.clone(), why));
    if !root.is_dir() {
        return no("it is not a directory".into());
    }
    if in_self_dir(rt, &root) {
        return no(
            "it is inside the self loop's directory, whose trees start no language server \
             outside L1 (theseus-kq4z4)"
                .into(),
        );
    }
    if !board.roots.iter().any(|r| root.starts_with(r)) {
        return no("it is outside the workspace roots".into());
    }
    let spawner = super::lock(&board.spawner).clone();
    let path = board.job_path();
    let Some(spec) = board.specs.iter().find(|s| {
        s.markers.iter().any(|m| root.join(m).is_file())
            && spawner.installed(&s.argv[0], path.as_deref())
    }) else {
        return no(
            "no installed server's root marker (Cargo.toml, pyproject.toml, …) is in it".into(),
        );
    };
    let root = board.root_for(spec, &root);
    let plan = Plan {
        resources: vec![Resource {
            path: root.clone(),
            access: Access::Read,
        }],
        summary: format!("warm {} on {}", spec.name, root.display()),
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
    let d = super::judge_start(rt, spec, &root, &plan, open);
    if d.floor || d.posture == Posture::Approve {
        return Err((
            root,
            format!(
                "its start asks first ({}): a warm start is made only where it runs unasked; the \
                 first call starts it once approved",
                d.reason
            ),
        ));
    }
    Ok((spec.clone(), root))
}

/// Whether `named` is a root the warm starts would refuse before any
/// server is chosen (for tests and health).
#[cfg(test)]
pub(crate) fn refused(rt: &ToolRuntime, board: &Board, named: &std::path::Path) -> Option<String> {
    decide(rt, board, &named.display().to_string())
        .err()
        .map(|(_, w)| w)
}

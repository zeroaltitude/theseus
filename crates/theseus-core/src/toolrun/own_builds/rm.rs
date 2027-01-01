//! What an `rm` removes, read from its argv: by the system's `rm` alone, with flags and operands this module knows.

use std::os::unix::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf};

use serde_json::Value;
use theseus_tools::{Access, Plan, Tool};

use crate::toolrun::ToolRuntime;

/// The flags `rm` may carry for [`rm_operands`] to read its operands: recurse, force, verbose, and
/// empty directories, each in one letter or its long form. Anything else (`-i`, `--one-file-system`,
/// `--no-preserve-root`, an unknown flag) is a call this module does not read.
const RM_LONG: [&str; 4] = ["--recursive", "--force", "--verbose", "--dir"];

const RM_SHORT: &str = "rRfvd";

/// Where the system's `rm` is: the two names a program may be given by, and what a bare `rm` must
/// resolve to. A name is the file it leads to, links followed ([`is_system_rm`]): on Ubuntu 26.04
/// `/usr/bin/rm` is a link, to `gnurm` where GNU's is the chosen one, or into
/// `/usr/lib/cargo/bin/coreutils` on a stock install.
const SYSTEM_RM: [&str; 2] = ["/bin/rm", "/usr/bin/rm"];

/// The paths a call removes when it is the system's `rm` as an argv, with no `env`, flags this module knows and
/// operands it can read; none for any other call.
pub(super) fn paths(
    rt: &ToolRuntime,
    tool: &dyn Tool,
    plan: &Plan,
    input: &Value,
) -> Option<Vec<PathBuf>> {
    let cwd = plan.resources.iter().find(|r| r.access == Access::Exec)?;
    let operands = rm_operands(|| plain_rm_is_the_systems(rt), tool, plan, input)?;
    let paths: Vec<_> = operands.iter().map(|o| cwd.path.join(o)).collect();
    paths.iter().all(|p| literal(p)).then_some(paths)
}

/// Whether an operand of `rm` can be read as the path it writes: no `..`, and no `/` at its end.
fn literal(operand: &Path) -> bool {
    !operand.as_os_str().as_bytes().ends_with(b"/")
        && !(operand.components()).any(|c| matches!(c, Component::ParentDir))
}

/// The operands of a `proc.run` of `rm` that this module reads, or none: the program is `rm` by its
/// plain or its usual absolute name, the call sets no `env` (a `PATH` of its own would make `rm`
/// something else), the flags are all in [`RM_SHORT`] and [`RM_LONG`], and there is an operand. A
/// shell line is `bash -c`, so it is never read here.
fn rm_operands<'a>(
    bare_is_the_systems: impl FnOnce() -> bool,
    tool: &dyn Tool,
    plan: &'a Plan,
    input: &Value,
) -> Option<Vec<&'a str>> {
    if tool.name() != "proc.run"
        || input
            .get("env")
            .is_some_and(|e| e.as_object().is_none_or(|m| !m.is_empty()))
    {
        return None;
    }
    let (program, args) = plan.argv.as_deref()?.split_first()?;
    let system = SYSTEM_RM.iter().any(|p| Path::new(p) == Path::new(program));
    if !system && !(program == "rm" && bare_is_the_systems()) {
        return None;
    }
    let (mut flags, mut operands) = (true, Vec::new());
    for a in args {
        if flags && a == "--" {
            flags = false;
        } else if flags && a.starts_with("--") {
            RM_LONG.contains(&a.as_str()).then_some(())?;
        } else if flags && a.starts_with('-') && a.len() > 1 {
            a[1..].chars().all(|c| RM_SHORT.contains(c)).then_some(())?;
        } else {
            operands.push(a.as_str());
        }
    }
    (!operands.is_empty() && operands.iter().all(|o| !o.is_empty())).then_some(operands)
}

/// Whether a bare `rm` is the system's: the first `rm` on the `PATH` a job is given
/// (`ToolRuntime::job_base_env`) resolves to the file one of [`SYSTEM_RM`] leads to. The `PATH` starts in the owner's
/// own directories on some hosts, so a program put there would otherwise be run unheld by every
/// later call. An empty or relative entry is read against the job's directory and not this one, so
/// it fails closed.
fn plain_rm_is_the_systems(rt: &ToolRuntime) -> bool {
    let env = rt.job_base_env();
    let Some((_, path)) = env.iter().find(|(k, _)| k == "PATH") else {
        return false;
    };
    let dirs: Vec<PathBuf> = std::env::split_paths(path).collect();
    if dirs.iter().any(|d| !d.is_absolute()) {
        return false;
    }
    dirs.iter()
        .map(|d| d.join("rm"))
        .find(|c| c.is_file())
        .and_then(|c| c.canonicalize().ok())
        .is_some_and(|c| is_system_rm(&c, &SYSTEM_RM))
}

/// Whether `file`, an `rm` found on a `PATH` with every link followed, is the file the system's `names`
/// lead to, each with its own links followed. Where a name is the file itself (Debian, Ubuntu to 24.04,
/// Fedora, Arch) that is the name, as it always was. Where a name is a link (Ubuntu 26.04) the first `rm` on a
/// `PATH` resolves to the file at the link's end and never to the name, so a comparison with the names alone
/// refused the system's own `rm` there. The names are in root's directories: the file they lead to is the system's `rm` by the
/// machine's own account of it. A name that leads nowhere is none, and a program of the owner's own, or a link
/// to one, resolves to its own file and is not the system's.
fn is_system_rm(file: &Path, names: &[&str]) -> bool {
    names
        .iter()
        .any(|n| Path::new(n).canonicalize().is_ok_and(|s| s == file))
}

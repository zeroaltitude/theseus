//! Room on the disk of Theseus's own build folders (`[judge] build_root`; `docs/design/undo-own-builds.md`, "Room").
//!
//! A conversation's build that would write there is not started under `[landing] min_free_gb`; and under that line finished folders are removed, the one used longest ago first, until twice the line is free
//! (room for the build that waits and the next). Finished is what the removal by hand asks ([`super::look`]: cargo's
//! output by what is in it, and no running program uses it), and nothing written there for an hour ([`IDLE`]), since a
//! branch between two builds has no program running.

use std::os::unix::fs::MetadataExt;
use std::time::SystemTime;

use serde_json::{json, Value};
use theseus_tools::JobSpec;

use super::*;
use crate::disk::{Disk, Refusal};
use crate::landing::remove_all;

const MB: u64 = 1024 * 1024;
const GB: u64 = 1024 * MB;
/// How long nothing was written in a folder before it goes.
const IDLE: Duration = Duration::from_secs(60 * 60);
/// What a folder is called while it is removed: a build that starts meanwhile makes a new one, and a removal that a
/// stop cut off is finished by the next pass.
const GOING: &str = ".removing-";

/// `[judge] build_root`, and the bytes its disk keeps free.
pub(crate) fn kept(rt: &ToolRuntime) -> Option<(PathBuf, u64)> {
    let root = PathBuf::from(rt.judge.get()?.config().build_root.as_deref()?);
    let keep = rt.config_change.core()?.cfg.landing.min_free_gb;
    Some((root, keep.saturating_mul(GB)))
}

/// Why `spec` may not start now: it is a build of a conversation's, it writes to the build folders' disk (it works
/// there or names them), and that disk is under the line.
pub(crate) fn short(rt: &ToolRuntime, spec: &JobSpec) -> Option<(Refusal, String)> {
    if !crate::toolrun::build_hold::is_build(&spec.argv) {
        return None;
    }
    let (root, keep) = kept(rt)?;
    let dev = |p: &Path| p.metadata().ok().map(|m| m.dev());
    let named = root.to_string_lossy();
    let mut said = (spec.argv.iter()).chain(spec.env.iter().map(|(_, v)| v));
    if dev(&spec.cwd) != dev(&root) && !said.any(|a| a.contains(named.as_ref())) {
        return None;
    }
    let free = rt.disk.free_at(&root).ok().filter(|f| *f < keep)?;
    let r = Refusal {
        free_mb: free / MB,
        floor_mb: keep / MB,
    };
    let why = format!(
        "the disk of the build folders ({}) has {} GB free, and a build starts with {} GB or more, so it was not \
         started. Build folders nothing has used for an hour are removed without anybody's doing, the oldest first: \
         try again in a few minutes. If it says the same then, tell the owner which folders are there and who uses them.",
        root.display(),
        free / GB,
        keep / GB
    );
    Some((r, why))
}

/// What one pass did.
#[derive(Debug, Default, PartialEq)]
pub struct Cleared {
    pub root: PathBuf,
    pub before: u64,
    pub after: u64,
    /// Each folder that went: its name, its bytes, and the hours since it was used.
    pub gone: Vec<(String, u64, u64)>,
    /// Why each one looked at stayed.
    pub stayed: Vec<String>,
}

impl Cleared {
    pub fn row(&self) -> Value {
        let gb = |b: u64| (b as f64 / GB as f64 * 10.0).round() / 10.0;
        let gone =
            (self.gone.iter()).map(|(n, b, h)| json!({"folder": n, "gb": gb(*b), "idle_hours": h}));
        json!({"root": self.root, "free_gb_before": gb(self.before), "free_gb": gb(self.after),
            "removed": gone.collect::<Vec<_>>(), "stayed": self.stayed})
    }
}

/// One pass over `root` ([`kept`]), where its disk is under the line: none where it is not. It blocks for as long as the
/// removals take, so it holds nothing of the daemon's: no store that a shutdown waits for.
pub(crate) fn clear(root: PathBuf, keep: u64, disk: &Disk) -> Option<Cleared> {
    let free = || disk.free_at(&root).ok();
    let before = free().filter(|f| *f < keep)?;
    let (host, mut out) = (host(&root), Cleared::default());
    let mut folders = folders(&root, host.me)?;
    folders.sort();
    for (used, path, going) in folders {
        if !going && free().is_none_or(|f| f >= keep.saturating_mul(2)) {
            break;
        }
        let idle = SystemTime::now().duration_since(used).unwrap_or_default();
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if !going {
            if idle < IDLE {
                break; // The rest were used later still.
            }
            match look(&root, std::slice::from_ref(&path), &host) {
                Look::Unused(_) => {}
                Look::Kept(why) => {
                    out.stayed.push(why);
                    continue;
                }
                Look::Other => continue,
            }
        }
        let to = match going {
            true => path.clone(),
            false => root.join(format!("{GOING}{name}")),
        };
        let bytes = size(&path);
        match std::fs::rename(&path, &to).and_then(|()| remove_all(&to)) {
            Ok(()) => out.gone.push((name.into(), bytes, idle.as_secs() / 3600)),
            Err(e) => out.stayed.push(format!("{}: {e}", path.display())),
        }
    }
    (out.before, out.after) = (before, free().unwrap_or(before));
    out.root = root;
    Some(out)
}

/// The daemon user's folders directly under `root`: when each was last written, and whether its removal had begun.
/// Those come first, whatever their time.
fn folders(root: &Path, me: u32) -> Option<Vec<(SystemTime, PathBuf, bool)>> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(root).ok()?.flatten() {
        let Ok(m) = e.metadata() else { continue };
        if !m.is_dir() || m.uid() != me {
            continue;
        }
        let going = e.file_name().to_string_lossy().starts_with(GOING);
        let used = match going {
            true => SystemTime::UNIX_EPOCH,
            false => written(&e.path(), 3).unwrap_or_else(SystemTime::now),
        };
        out.push((used, e.path(), going));
    }
    Some(out)
}

/// The newest time something was written in `dir`'s first levels, `<triple>/<profile>/deps` the deepest: cargo makes and
/// removes files there as it builds.
fn written(dir: &Path, deep: u32) -> Option<SystemTime> {
    let mut last = dir.symlink_metadata().ok()?.modified().ok()?;
    for e in std::fs::read_dir(dir).ok()?.flatten() {
        let m = e.metadata().ok()?;
        let at = match m.is_dir() && deep > 1 {
            true => written(&e.path(), deep - 1)?,
            false => m.modified().ok()?,
        };
        last = last.max(at);
    }
    Some(last)
}

/// The disk `dir` holds, in bytes, as `du` counts it (blocks, not lengths: a debug build's sparse files fill what they are allotted).
/// Links are counted and never followed; what cannot be read counts for nothing.
fn size(dir: &Path) -> u64 {
    let (mut total, mut todo) = (0u64, vec![dir.to_path_buf()]);
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let Ok(m) = e.path().symlink_metadata() else {
                continue;
            };
            total = total.saturating_add(m.blocks().saturating_mul(512));
            if m.is_dir() {
                todo.push(e.path());
            }
        }
    }
    total
}

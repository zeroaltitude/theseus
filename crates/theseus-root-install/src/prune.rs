//! Room for one more build (issue 114): before a new build goes in, the helper removes its own oldest builds so the
//! program directory stays under [`MAX_BUILDS`], instead of refusing and leaving the clearing to the administrator.
//!
//! - **What it keeps, always**: the build being installed; every build a running process executes (read from
//!   `/proc/<pid>/exe`, so the service's build and a job wrapper's are both seen); and each running build's rollback,
//!   the newest build installed before it. With no running build found, the two newest builds stand in for them.
//! - **What it may remove**: only a directory it could have made. An eight-hex name, opened with `O_NOFOLLOW` (a link
//!   is never followed), a directory owned by the trusted uid with mode 0755, holding exactly the four programs, each
//!   a regular file owned by the trusted uid. Anything else is left exactly as it is.
//! - **Oldest first**, by the directory's change time, which only its owner (root) can move: the helper's rename sets
//!   it, and nothing changes a build's directory after that.
//! - **The refusal stays** for the case where nothing is safe to remove; its words say why, and name no way around the
//!   helper.
//!
//! The process list is read, never written, and only makes the helper keep more: a program the owner runs from an old
//! build keeps that build, which is the safe direction.

use std::os::fd::{AsRawFd, RawFd};
use std::path::Path;

use crate::stage::{ctx, is_dir, is_file, require_programs};
use crate::{refuse, sys, Config, Refusal, MAX_BUILDS, PROGRAMS};

/// Whether `name` is a build directory's name: eight lowercase hex digits.
pub(crate) fn is_build(name: &str) -> bool {
    name.len() == 8
        && name
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// The builds a running process executes: the eight-hex directory under `lib_dir` of each `<proc>/<pid>/exe`. A
/// process whose link cannot be read (it ended, or is not ours to read) is skipped; a process list that cannot be read
/// at all is a refusal, since the running build would then be unknown.
pub(crate) fn running(cfg: &Config) -> Result<Vec<String>, Refusal> {
    let pids = ctx(
        std::fs::read_dir(&cfg.proc_dir),
        &format!("reading {}", cfg.proc_dir.display()),
    )?;
    let mut out: Vec<String> = Vec::new();
    for entry in pids.flatten() {
        let name = entry.file_name();
        let Some(pid) = name
            .to_str()
            .filter(|n| n.bytes().all(|b| b.is_ascii_digit()))
        else {
            continue;
        };
        let Ok(exe) = std::fs::read_link(cfg.proc_dir.join(pid).join("exe")) else {
            continue;
        };
        if let Some(b) = build_of(&cfg.lib_dir, &exe) {
            if !out.contains(&b) {
                out.push(b);
            }
        }
    }
    out.sort();
    Ok(out)
}

/// The build directory `exe` is in, when it is `<lib_dir>/<eight hex>/<a program>` (a deleted program's link ends
/// in " (deleted)", which still names its directory).
fn build_of(lib_dir: &Path, exe: &Path) -> Option<String> {
    let rest = exe.strip_prefix(lib_dir).ok()?;
    let mut parts = rest.components();
    let dir = parts.next()?.as_os_str().to_str()?;
    parts.next()?;
    is_build(dir).then(|| dir.to_string())
}

/// A build directory's change time, in nanoseconds: the order the builds went in.
fn changed_at(st: &libc::stat) -> i128 {
    i128::from(st.st_ctime) * 1_000_000_000 + i128::from(st.st_ctime_nsec)
}

/// What [`make_room`] did: the builds it removed, oldest first.
pub(crate) type Removed = Vec<String>;

/// Remove the oldest builds until there is room for `c8` under [`MAX_BUILDS`], keeping what must be kept, or refuse
/// with nothing removed past what was safe. Does nothing while there is room.
pub(crate) fn make_room(cfg: &Config, lib: RawFd, c8: &str) -> Result<Removed, Refusal> {
    let names = ctx(sys::list(lib), "listing the program directory")?;
    let mut builds: Vec<(String, i128)> = Vec::new();
    for n in names.into_iter().filter(|n| is_build(n)) {
        let Some(st) = ctx(sys::lstat_at(lib, &n), &n)? else {
            continue;
        };
        builds.push((n, changed_at(&st)));
    }
    if builds.len() < MAX_BUILDS {
        return Ok(Vec::new());
    }
    builds.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
    let keep = kept(&builds, &running(cfg)?, c8);
    let mut count = builds.len();
    let mut removed = Vec::new();
    for (name, _) in &builds {
        if count < MAX_BUILDS {
            break;
        }
        if keep.contains(name) || !removable(cfg, lib, name) {
            continue;
        }
        if remove_build(lib, name).is_ok() {
            removed.push(name.clone());
            count -= 1;
        }
    }
    if count >= MAX_BUILDS {
        return refuse(format!(
            "{} holds {count} builds (at most {MAX_BUILDS}) and none of the rest is safe to remove: each runs, is the \
             rollback ({}), or is not a directory this helper makes; the administrator removes an old build there",
            cfg.lib_dir.display(),
            keep.join(", ")
        ));
    }
    Ok(removed)
}

/// The builds never removed: `c8`, every running one, and each running build's rollback (the newest installed before
/// it); with none running, the two newest. Every running build keeps its own rollback, so a program started from
/// another build can only add to what is kept, never move the service's rollback out of it. `builds` is oldest first.
fn kept(builds: &[(String, i128)], running: &[String], c8: &str) -> Vec<String> {
    let mut keep: Vec<String> = vec![c8.to_string()];
    for (at, (name, _)) in builds.iter().enumerate() {
        if running.contains(name) {
            keep.push(name.clone());
            if at > 0 {
                keep.push(builds[at - 1].0.clone());
            }
        }
    }
    if !builds.iter().any(|(n, _)| running.contains(n)) {
        keep.extend(builds.iter().rev().take(2).map(|(n, _)| n.clone()));
    }
    keep.sort();
    keep.dedup();
    keep
}

/// Whether `name` is a directory this helper could have made: no link, the trusted uid's, mode 0755, the four programs
/// and nothing else, each a regular file of the trusted uid.
fn removable(cfg: &Config, lib: RawFd, name: &str) -> bool {
    let Ok(fd) = sys::openat(
        lib,
        name,
        libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW,
        0,
    ) else {
        return false;
    };
    let Ok(st) = sys::fstat(fd.as_raw_fd()) else {
        return false;
    };
    if !is_dir(&st) || st.st_uid != cfg.trusted_uid || st.st_mode & 0o7777 != 0o755 {
        return false;
    }
    if require_programs(fd.as_raw_fd(), name).is_err() {
        return false;
    }
    PROGRAMS.iter().all(|p| {
        matches!(sys::lstat_at(fd.as_raw_fd(), p), Ok(Some(st)) if is_file(&st) && st.st_uid == cfg.trusted_uid)
    })
}

/// Remove one build: its four programs, through the directory's own descriptor, then the directory.
fn remove_build(lib: RawFd, name: &str) -> std::io::Result<()> {
    let fd = sys::openat(
        lib,
        name,
        libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW,
        0,
    )?;
    for p in PROGRAMS {
        sys::unlinkat(fd.as_raw_fd(), p, false)?;
    }
    sys::unlinkat(lib, name, true)
}

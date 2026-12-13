//! The install itself: copy into a directory made beside the target, check the copy, and rename it into place.

use std::fs::File;
use std::io::Read;
use std::os::fd::{AsRawFd, OwnedFd, RawFd};

use crate::stage::{
    copy_program, ctx, is_dir, is_file, open_stage, open_trusted, require_programs,
};
use crate::{prune, refuse, stamp, sys, Config, Outcome, Refusal, PROGRAMS};

/// Install `commit`: one directory, `<lib dir>/<first eight digits>`, or a refusal that changed nothing but the old
/// builds it removed to make room ([`prune::make_room`]).
#[cfg(test)]
pub(crate) fn install(cfg: &Config, commit: &str) -> Result<Outcome, Refusal> {
    install_pruning(cfg, commit).map(|(o, _)| o)
}

/// [`install`], and the old builds removed to make room for it, oldest first.
pub(crate) fn install_pruning(
    cfg: &Config,
    commit: &str,
) -> Result<(Outcome, prune::Removed), Refusal> {
    if cfg.real && sys::euid() != 0 {
        return refuse("it must run as root, through its sudoers rule");
    }
    sys::set_umask(0o022);
    let (stage, stage_uid) = open_stage(cfg)?;
    require_programs(stage.as_raw_fd(), "the staging directory")?;
    let lib = open_trusted(cfg, &cfg.lib_dir)?;
    let c8 = &commit[..8];
    let target = cfg.lib_dir.join(c8);
    let exists = ctx(
        sys::lstat_at(lib.as_raw_fd(), c8),
        "looking for the build's directory",
    )?
    .is_some();
    sweep_stale(lib.as_raw_fd());
    let temp = format!(".install-{c8}-{}", std::process::id());
    ctx(
        sys::mkdirat(lib.as_raw_fd(), &temp, 0o700),
        "making the temporary directory",
    )?;
    let outcome = publish(
        cfg,
        commit,
        (&stage, stage_uid),
        &lib,
        (&temp, &target, !exists),
    );
    // Whatever happened, the temporary directory is this run's own, and is gone (a rename took it, or it is removed).
    remove_temp(lib.as_raw_fd(), &temp);
    outcome
}

fn publish(
    cfg: &Config,
    commit: &str,
    (stage, stage_uid): (&OwnedFd, u32),
    lib: &OwnedFd,
    (temp, target, room): (&str, &std::path::Path, bool),
) -> Result<(Outcome, prune::Removed), Refusal> {
    let c8 = &commit[..8];
    let tmp = ctx(
        sys::openat(
            lib.as_raw_fd(),
            temp,
            libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW,
            0,
        ),
        "opening the temporary directory",
    )?;
    for name in PROGRAMS {
        copy_program(stage.as_raw_fd(), stage_uid, name, tmp.as_raw_fd(), cfg)?;
    }
    // The stamp is read from the copy: the owner can no longer change it.
    let bytes = read_all(&tmp, "theseusd")?;
    if let Err(why) = stamp::names(&bytes, commit) {
        return refuse(format!("the theseusd it was given is not {commit}: {why}"));
    }
    if cfg.real {
        ctx(
            sys::fchown(tmp.as_raw_fd(), 0, 0),
            "giving the directory to root",
        )?;
    }
    ctx(
        sys::fchmod(tmp.as_raw_fd(), 0o755),
        "setting the directory's mode",
    )?;
    ctx(sys::fsync(tmp.as_raw_fd()), "syncing the directory")?;
    // Room for one more, made only now that the copy is checked, by removing the helper's own oldest builds (issue
    // 114): a refusal when none is safe to remove. A build already there needs no room.
    let removed = match room {
        true => prune::make_room(cfg, lib.as_raw_fd(), c8)?,
        false => Vec::new(),
    };
    match sys::rename_noreplace(lib.as_raw_fd(), temp, c8) {
        Ok(()) => {
            ctx(sys::fsync(lib.as_raw_fd()), "syncing the program directory")?;
            Ok((Outcome::Installed(target.to_path_buf()), removed))
        }
        Err(e)
            if e.raw_os_error() == Some(libc::EEXIST)
                || e.raw_os_error() == Some(libc::ENOTEMPTY) =>
        {
            same_as_copy(cfg, lib.as_raw_fd(), c8, tmp.as_raw_fd())?;
            Ok((Outcome::Already(target.to_path_buf()), removed))
        }
        Err(e) => refuse(format!("renaming it into place: {e}")),
    }
}

fn read_all(dir: &OwnedFd, name: &str) -> Result<Vec<u8>, Refusal> {
    let fd = ctx(
        sys::openat(dir.as_raw_fd(), name, libc::O_RDONLY | libc::O_NOFOLLOW, 0),
        name,
    )?;
    let mut bytes = Vec::new();
    ctx(sys::file(fd).read_to_end(&mut bytes), name)?;
    Ok(bytes)
}

/// The directory already there holds exactly what was copied: a directory, root's, 0755, the four programs and
/// nothing else, each a regular file with the same bytes. Anything else is a refusal: it is never overwritten.
fn same_as_copy(cfg: &Config, lib: RawFd, c8: &str, copy: RawFd) -> Result<(), Refusal> {
    let differs = |why: String| -> Result<(), Refusal> {
        refuse(format!(
            "{c8} already exists and differs ({why}); it is never overwritten"
        ))
    };
    let there = ctx(
        sys::openat(
            lib,
            c8,
            libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW,
            0,
        ),
        "opening the existing directory",
    )?;
    let st = ctx(
        sys::fstat(there.as_raw_fd()),
        "reading the existing directory",
    )?;
    if !is_dir(&st) || st.st_uid != cfg.trusted_uid || st.st_mode & 0o7777 != 0o755 {
        return differs("not a root-owned 0755 directory".into());
    }
    if let Err(Refusal(why)) = require_programs(there.as_raw_fd(), "the existing directory") {
        return differs(why);
    }
    for name in PROGRAMS {
        let Some(st) = ctx(sys::lstat_at(there.as_raw_fd(), name), name)? else {
            return differs(format!("{name} is missing"));
        };
        if !is_file(&st) || st.st_uid != cfg.trusted_uid || st.st_mode & 0o7777 != 0o755 {
            return differs(format!("{name} is not a root-owned 0755 regular file"));
        }
        let a = sys::openat(
            there.as_raw_fd(),
            name,
            libc::O_RDONLY | libc::O_NOFOLLOW,
            0,
        );
        let b = sys::openat(copy, name, libc::O_RDONLY | libc::O_NOFOLLOW, 0);
        let (a, b) = (ctx(a, name)?, ctx(b, name)?);
        if !same_bytes(sys::file(a), sys::file(b))? {
            return differs(format!("{name} has other content"));
        }
    }
    Ok(())
}

fn same_bytes(mut a: File, mut b: File) -> Result<bool, Refusal> {
    let (mut x, mut y) = (vec![0u8; 1 << 16], vec![0u8; 1 << 16]);
    loop {
        let n = ctx(a.read(&mut x), "comparing")?;
        let mut got = 0;
        while got < n {
            let m = ctx(b.read(&mut y[got..n]), "comparing")?;
            if m == 0 {
                return Ok(false);
            }
            got += m;
        }
        if x[..n] != y[..n] {
            return Ok(false);
        }
        if n == 0 {
            // `a` is at its end; `b` must be too.
            return Ok(ctx(b.read(&mut y[..1]), "comparing")? == 0);
        }
    }
}

/// The temporary directories of runs that were killed (`.install-<c8>-<pid>`, the pid no longer a process): they are
/// this helper's own and hold up to four programs each, and the count of builds does not see them.
fn sweep_stale(lib: RawFd) {
    for name in sys::list(lib).unwrap_or_default() {
        let Some(pid) = name
            .strip_prefix(".install-")
            .and_then(|rest| rest.rsplit_once('-'))
            .and_then(|(_, pid)| pid.parse::<i32>().ok())
        else {
            continue;
        };
        if pid != std::process::id() as i32 && !sys::alive(pid) {
            remove_temp(lib, &name);
        }
    }
}

/// Remove this run's temporary directory, if it is still there (a rename took it away on success).
fn remove_temp(lib: RawFd, temp: &str) {
    let Ok(Some(_)) = sys::lstat_at(lib, temp) else {
        return;
    };
    if let Ok(fd) = sys::openat(
        lib,
        temp,
        libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW,
        0,
    ) {
        for name in sys::list(fd.as_raw_fd()).unwrap_or_default() {
            let _ = sys::unlinkat(fd.as_raw_fd(), &name, false);
        }
    }
    let _ = sys::unlinkat(lib, temp, true);
}

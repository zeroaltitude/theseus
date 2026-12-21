//! What the pre-gate check's commands run under on the machine, where the builder's own `proc.run` of them would run
//! at L0 (`precheck::place`): the light mask over Theseus's floor, the daemon's socket and every other door the sandbox
//! lists, the operator's umask, and a cgroup of its own under the daemon's.

use std::ffi::CString;
use std::path::Path;

use theseus_kernel::mask::{Mask, MaskSpec};

/// What a command is started under.
#[derive(Debug, Clone, Default)]
pub struct Confine {
    /// The light mask; none only in a test.
    pub mask: Option<MaskSpec>,
    pub umask: Option<u32>,
    /// Where its own cgroup is made: the daemon's, once readied.
    pub cgroup: Option<theseus_kernel::cgroup::Jobs>,
}

/// The command, with what its child does before its exec: into its cgroup
/// (`procs`), under the mask, back in `cwd` under the covers, and the umask.
pub(crate) fn command(
    argv: &[String],
    cwd: &Path,
    env: &[(String, String)],
    c: &Confine,
    procs: Option<i32>,
) -> std::io::Result<tokio::process::Command> {
    use std::process::Stdio;
    let (program, args) = argv
        .split_first()
        .ok_or_else(|| std::io::Error::other("an empty command"))?;
    if let Some(why) = c.mask.as_ref().and(theseus_kernel::mask::refused_here()) {
        return Err(std::io::Error::other(why));
    }
    let mask =
        c.mask.as_ref().map(Mask::new).transpose().map_err(|e| {
            std::io::Error::other(format!("the mask over Theseus's own state: {e}"))
        })?;
    let dir = CString::new(cwd.as_os_str().as_encoded_bytes())
        .map_err(|_| std::io::Error::other("the working directory holds a NUL byte"))?;
    let umask = c.umask;
    let mut cmd = tokio::process::Command::new(program);
    cmd.args(args)
        .current_dir(cwd)
        .env_clear()
        .envs(env.iter().map(|(k, v)| (k, v)))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0);
    // SAFETY: between fork and exec, in the child alone: write(2) of a
    // constant to a descriptor opened before, the mask's raw system calls
    // (made before, allocating nothing), chdir(2) of a string made before
    // and umask(2), each async-signal-safe.
    unsafe {
        cmd.pre_exec(move || {
            if let Some(fd) = procs {
                if libc::write(fd, b"0".as_ptr().cast(), 1) != 1 {
                    return Err(std::io::Error::last_os_error());
                }
            }
            if let Some(m) = &mask {
                m.apply()
                    .map_err(|(_, n)| std::io::Error::from_raw_os_error(n))?;
                if libc::chdir(dir.as_ptr()) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
            }
            if let Some(u) = umask {
                libc::umask(u);
            }
            Ok(())
        });
    }
    Ok(cmd)
}

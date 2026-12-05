//! The sudo `proc.sudo` runs (lane D): the first `sudo` on the job's PATH that
//! root owns, never merely the first. A job runs as the owner and may write
//! in a directory early on the PATH (`~/.local/bin`, `~/bin`), so a `sudo`
//! planted there would be handed the password; one that root does not own is
//! passed over, and the result says so when none is found. Root owns the file
//! and every directory above it, none of them writable by anyone else, and the
//! file is setuid: what only root could have put there.

use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

/// The directories looked in when the job has no PATH.
pub const SYSTEM_PATH: &str = "/usr/bin:/bin:/usr/sbin:/sbin";

/// The first `sudo` on `path` (a PATH's value; the system's directories when
/// none) that [`trusted_file`] takes, canonical; else why none was.
pub fn trusted(path: Option<&str>) -> Result<PathBuf, String> {
    let mut passed = Vec::new();
    for dir in path.unwrap_or(SYSTEM_PATH).split(':') {
        // A relative entry names a directory by the job's own, which it chooses.
        if !dir.starts_with('/') {
            continue;
        }
        let named = Path::new(dir).join("sudo");
        let Ok(file) = named.canonicalize() else {
            continue;
        };
        match trusted_file(&file) {
            Ok(()) => return Ok(file),
            Err(why) => passed.push(format!("{}: {why}", named.display())),
        }
    }
    Err(match passed.is_empty() {
        true => "no sudo was found on the PATH".into(),
        false => format!(
            "no sudo that root owns was found on the PATH; passed over: {}",
            passed.join("; ")
        ),
    })
}

/// Whether `file`, canonical, is a sudo only root could have put there: a
/// regular file, setuid and root's, writable by no one else, in directories
/// that are root's alone.
pub fn trusted_file(file: &Path) -> Result<(), String> {
    let m = root_file(file)?;
    if m.mode() & 0o4000 == 0 {
        return Err("not setuid".into());
    }
    for dir in file.ancestors().skip(1) {
        let d = std::fs::metadata(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        if d.uid() != 0 || d.mode() & 0o022 != 0 {
            return Err(format!(
                "its directory {} is not root's alone",
                dir.display()
            ));
        }
    }
    Ok(())
}

/// The checks of the file alone: a regular file root owns, writable by no one
/// else; its metadata.
fn root_file(file: &Path) -> Result<std::fs::Metadata, String> {
    let m = std::fs::metadata(file).map_err(|e| e.to_string())?;
    if !m.is_file() {
        return Err("not a file".into());
    }
    if m.uid() != 0 {
        return Err(format!("owned by uid {}, not root", m.uid()));
    }
    if m.mode() & 0o022 != 0 {
        return Err("writable by others than root".into());
    }
    Ok(m)
}

/// Whether `file`, followed to the file it names, is a regular file root
/// owns, writable by no one else: the shell that is handed sudo's password
/// ([`super::SH`]) is checked so. It is named by its path in the system's own
/// directory, never looked for on a PATH, as the bash a `command` runs in as
/// root is, so its directories are the system's as sudo's own are; a symlink
/// into a directory of the owner's leads to a file of his, which is refused.
pub fn root_owned(file: &Path) -> Result<(), String> {
    root_file(&file.canonicalize().map_err(|e| e.to_string())?).map(|_| ())
}

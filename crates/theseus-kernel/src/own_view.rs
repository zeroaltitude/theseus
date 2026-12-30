//! Whether what runs below a job's wrapper has a runtime directory of its own, read from the view each process
//! has (`/proc/<pid>/mountinfo`), never from the view its job asked for. A mask is asked to cover
//! `/run/user/<uid>` whether or not it is there, and passes over one that is not (`Mask::new`); the directory can
//! come later, so its being there now says nothing of a job that runs already.

use std::collections::BTreeSet;
use std::path::PathBuf;

use crate::proc_read::{self, Read};
use crate::tree;

/// Where gpg keeps its agent's sockets: `/run/user/<uid>`.
pub fn runtime_dir() -> PathBuf {
    // SAFETY: geteuid cannot fail.
    PathBuf::from(format!("/run/user/{}", unsafe { libc::geteuid() }))
}

/// The devices of the masks' own directories mounted at `dir`, in a `mountinfo`'s text.
fn own_at(mountinfo: &str, dir: &str) -> BTreeSet<String> {
    let name = crate::mask::TMPFS_NAME.to_str().unwrap_or_default();
    mountinfo
        .lines()
        .filter_map(|l| {
            let (mount, fs) = l.split_once(" - ")?;
            let m: Vec<&str> = mount.split(' ').collect();
            let mut fs = fs.split(' ');
            let made = fs.next() == Some("tmpfs") && fs.next() == Some(name);
            (made && m.get(3) == Some(&"/") && m.get(4) == Some(&dir)).then(|| m[2].to_string())
        })
        .collect()
}

/// `pid`'s own such devices, or why they could not be read.
fn seen_by(pid: u32, dir: &str) -> Result<BTreeSet<String>, String> {
    match proc_read::read(pid, "mountinfo") {
        Read::Bytes(b) => Ok(own_at(&String::from_utf8_lossy(&b), dir)),
        Read::Gone => Err(format!("process {pid} ended as it was looked at")),
        Read::Others | Read::Failed(_) => Err(format!("the view of process {pid} cannot be read")),
    }
}

/// How many times what is below a wrapper is looked at for two looks that agree.
const LOOKS: u32 = 5;

/// Ok when every process below the wrapper `pid` runs with a runtime directory a mask made, one the wrapper
/// itself does not have: a stop of them all ends no key agent of the operator's own view. Otherwise why that is
/// not shown: one process that has none, one whose view cannot be read, none there, or a tree that never rests.
pub fn all_below(pid: u32) -> Result<(), String> {
    let dir = runtime_dir();
    let dir = dir.to_str().unwrap_or_default();
    let mut before = None;
    let mut why = String::new();
    for _ in 0..LOOKS {
        let left = tree::descendants(pid);
        if left.is_empty() {
            return Err("nothing was found below its wrapper".into());
        }
        let wrappers = seen_by(pid, dir)?;
        let without = left.iter().find_map(|p| match seen_by(p.pid, dir) {
            Ok(own) if own.is_subset(&wrappers) => Some(format!(
                "process {} has no runtime directory of its own",
                p.pid
            )),
            Ok(_) => None,
            Err(e) => Some(e),
        });
        match without {
            None if before.as_ref() == Some(&left) => return Ok(()),
            None => why = "what is below its wrapper changes at every look".into(),
            Some(w) => why = w,
        }
        before = Some(left);
    }
    Err(why)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The operator's own tmpfs there, another directory of the mask's, and a socket bound inside are not it.
    #[test]
    fn only_a_masks_own_directory_mounted_there_counts() {
        let info = "681 679 0:50 / /run/user/1000 rw,nosuid - tmpfs tmpfs rw,size=1k\n\
            735 681 0:136 / /run/user/1000/rex ro - tmpfs theseus-mask ro\n\
            749 747 259:1 /x /run/user/1000/gnupg/S.gpg-agent ro - ext4 /dev/x rw\n";
        assert!(own_at(info, "/run/user/1000").is_empty());
        let made =
            format!("{info}747 681 0:148 / /run/user/1000 rw shared:3 - tmpfs theseus-mask rw\n");
        assert_eq!(
            own_at(&made, "/run/user/1000"),
            BTreeSet::from(["0:148".to_string()])
        );
        assert!(own_at(&made, "/run/user/1001").is_empty());
    }
}

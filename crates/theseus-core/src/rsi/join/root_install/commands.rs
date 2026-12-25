//! The commands in the person's terminal follow an install (issue 175). On a rooted layout their names in `~/.local/bin` are links
//! into the directory of one build: an install that moved the service alone left `theseus` at the build before, whose command line
//! knows nothing of what the new build brought.
//!
//! They move once the new build has confirmed itself, never before: a build that does not come up healthy never had them. The
//! daemon that finds itself put back points them at itself all the same, for an install that was cut off between the two. Only a
//! link into Theseus's own directory of builds moves. A file, a link that leads elsewhere, and a name that is not there stay as
//! they are.

use std::path::{Path, PathBuf};

use super::unit::is_build;
use super::LIB_DIR;
use crate::rsi::join::install::BINARIES;

/// What became of the names.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Commands {
    /// Links that lead to the build now, and did not before.
    pub moved: Vec<String>,
    /// What is there under one of the names and is no link of Theseus's, or could not be moved; each with why.
    pub left: Vec<String>,
}

impl Commands {
    /// What was left alone, for the owner; nothing where nothing was.
    pub fn words(&self) -> Option<String> {
        (!self.left.is_empty())
            .then(|| format!("not moved to this build: {}", self.left.join(", ")))
    }
}

/// The person's own folder of commands, and the directory of builds, on this machine.
pub(super) fn here(build: &str) -> Commands {
    follow(
        &crate::config::expand_home("~/.local/bin"),
        Path::new(LIB_DIR),
        build,
    )
}

/// Whether `link`, the text of a link called `name`, leads to that program of a build in `lib`.
fn is_ours(link: &Path, lib: &Path, name: &str) -> bool {
    let dir = link.parent();
    link.file_name().is_some_and(|n| n == name)
        && dir.and_then(Path::parent) == Some(lib)
        && (dir.and_then(Path::file_name)).is_some_and(|b| b.to_str().is_some_and(is_build))
}

/// Point the links in `bin` that lead into `lib` at the one in its directory `build`.
pub(super) fn follow(bin: &Path, lib: &Path, build: &str) -> Commands {
    let mut out = Commands::default();
    for name in BINARIES {
        let (at, to) = (bin.join(name), lib.join(build).join(name));
        if std::fs::symlink_metadata(&at).is_err() {
            continue;
        }
        let link = std::fs::read_link(&at).unwrap_or_default();
        if link == to {
            continue;
        }
        if !is_ours(&link, lib, name) {
            let same = |p: &Path| std::fs::canonicalize(p).ok();
            if same(&at).is_none() || same(&at) != same(&to) {
                out.left.push(format!("{} (your own)", at.display()));
            }
            continue;
        }
        match point(&at, &to) {
            Ok(()) => out.moved.push((*name).to_string()),
            Err(e) => out.left.push(format!("{} ({e})", at.display())),
        }
    }
    out
}

/// The link `at` leads to `to`, in one step: a command given in this moment finds the one or the other.
fn point(at: &Path, to: &Path) -> std::io::Result<()> {
    // Never a link to nothing: the build before works.
    std::fs::metadata(to)?;
    let mut new = at.as_os_str().to_owned();
    new.push(".new");
    let new = PathBuf::from(new);
    if new.is_symlink() {
        std::fs::remove_file(&new)?;
    }
    std::os::unix::fs::symlink(to, &new)?;
    std::fs::rename(&new, at)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A link into the builds moves with them, and back; a file, a link elsewhere and an absent name stay.
    #[test]
    fn links_into_the_builds_follow_and_nothing_else_does() {
        let dir = tempfile::tempdir().unwrap();
        let (bin, lib) = (dir.path().join("bin"), dir.path().join("lib"));
        std::fs::create_dir_all(&bin).unwrap();
        for build in ["0a1b2c3d", "4e5f6a7b"] {
            std::fs::create_dir_all(lib.join(build)).unwrap();
            for b in BINARIES {
                std::fs::write(lib.join(build).join(b), build).unwrap();
            }
        }
        let link = |name: &str, to: &Path| std::os::unix::fs::symlink(to, bin.join(name)).unwrap();
        link("theseus", &lib.join("0a1b2c3d/theseus"));
        link("theseus-tui", &lib.join("0a1b2c3d/theseus-tui"));
        std::fs::write(bin.join("theseusd"), "my own").unwrap();
        let says = |name: &str| std::fs::read_to_string(bin.join(name)).unwrap();
        let there = follow(&bin, &lib, "4e5f6a7b");
        assert_eq!(there.moved, ["theseus", "theseus-tui"]);
        assert_eq!(
            (says("theseus"), says("theseus-tui")),
            ("4e5f6a7b".into(), "4e5f6a7b".into())
        );
        assert_eq!(says("theseusd"), "my own");
        assert!(
            there.words().unwrap().contains("theseusd (your own)"),
            "{there:?}"
        );
        assert!(!bin.join("theseus-index").exists());
        // Again it does nothing, and the way back is the same act.
        assert!(follow(&bin, &lib, "4e5f6a7b").moved.is_empty());
        assert_eq!(
            follow(&bin, &lib, "0a1b2c3d").moved,
            ["theseus", "theseus-tui"]
        );
        assert_eq!(says("theseus"), "0a1b2c3d");
        // A build that is not there takes no link with it.
        let none = follow(&bin, &lib, "99999999");
        assert!(none.moved.is_empty() && none.left.len() == 3, "{none:?}");
        assert_eq!(says("theseus"), "0a1b2c3d");
        // Links that are not one build's program of that name are somebody's own.
        for other in [
            "elsewhere/theseus",
            "lib/theseus",
            "lib/0a1b2c3d/theseusd",
            "lib/current/theseus",
        ] {
            std::fs::remove_file(bin.join("theseus")).unwrap();
            link("theseus", &dir.path().join(other));
            assert!(
                !follow(&bin, &lib, "4e5f6a7b")
                    .moved
                    .contains(&"theseus".to_string()),
                "{other}"
            );
            assert_eq!(
                std::fs::read_link(bin.join("theseus")).unwrap(),
                dir.path().join(other)
            );
        }
        let names: Vec<_> = std::fs::read_dir(&bin)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names.len(), 3, "nothing is left over: {names:?}");
    }
}

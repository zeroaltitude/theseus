//! The files the setup writes, and which of them are its own (issue 161).
//!
//! **A list says so, and nothing else does**: `setup.sums`, one `sha256sum` line for each file it wrote. A file that is not on
//! it was made by hand: it is never written, never removed. One that is on it and is no longer as it was written has been
//! changed by the person: it is added to at most, and `--remove` puts it aside. A path that is a link now is no file of
//! the setup's, whatever the list says.
//!
//! A change is made whole or not at all: each file is written beside itself and takes its place in one step, the list says
//! what is about to be written before it is, and a run that fails puts back what it changed ([`Change`]).

use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use sha2::{Digest, Sha256};

/// Whose a file is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Whose {
    /// It is not there.
    Nobody,
    /// The setup's, as it wrote it.
    Ours,
    /// The setup's, and the person changed it since.
    Changed,
    /// Made by hand, or a link, or no file.
    Theirs,
}

/// The list, and where it is.
#[derive(Debug, Clone, Default)]
pub struct Sums {
    at: PathBuf,
    /// Each path with the sums it may have: more than one only while it is being written.
    of: BTreeMap<PathBuf, Vec<String>>,
}

pub fn sum(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The bytes of the plain file `p`; none when it is not there, is a link, or is something else.
fn plain(p: &Path) -> Option<Vec<u8>> {
    let m = std::fs::symlink_metadata(p).ok()?;
    m.is_file().then(|| std::fs::read(p).ok()).flatten()
}

impl Sums {
    /// The list at `at`; an empty one when it is not there. A list that cannot be read as one is an error: what is the
    /// setup's own is then not known.
    pub fn read(at: &Path) -> Result<Self> {
        let mut of: BTreeMap<PathBuf, Vec<String>> = BTreeMap::new();
        match std::fs::symlink_metadata(at) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            _ => {
                let text = plain(at)
                    .and_then(|b| String::from_utf8(b).ok())
                    .with_context(|| format!("{} is no list of this command's", at.display()))?;
                for line in text.lines().filter(|l| !l.is_empty()) {
                    let (s, p) = line
                        .split_once("  ")
                        .filter(|(s, p)| s.len() == 64 && p.starts_with('/'))
                        .with_context(|| {
                            format!("{}: {line:?} is no sha256sum line", at.display())
                        })?;
                    of.entry(p.into()).or_default().push(s.into());
                }
            }
        }
        Ok(Self {
            at: at.to_path_buf(),
            of,
        })
    }

    pub fn whose(&self, p: &Path) -> Whose {
        if std::fs::symlink_metadata(p).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound) {
            return Whose::Nobody;
        }
        match (self.of.get(p), plain(p)) {
            (Some(sums), Some(b)) if sums.contains(&sum(&b)) => Whose::Ours,
            (Some(_), Some(_)) => Whose::Changed,
            _ => Whose::Theirs,
        }
    }

    pub fn paths(&self) -> impl Iterator<Item = &PathBuf> {
        self.of.keys()
    }

    pub fn is_empty(&self) -> bool {
        self.of.is_empty()
    }

    fn write(&self) -> Result<()> {
        let mut text = String::new();
        for (p, sums) in &self.of {
            for s in sums {
                text.push_str(&format!("{s}  {}\n", p.display()));
            }
        }
        put(&self.at, text.as_bytes(), 0o600)
    }
}

/// `bytes` at `p`, whole or not at all.
fn put(p: &Path, bytes: &[u8], mode: u32) -> Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    let dir = p.parent().context("a file in no folder")?;
    let name = p.file_name().context("a file with no name")?;
    let made = dir.join(format!(
        ".{}.{}.new",
        name.to_string_lossy(),
        std::process::id()
    ));
    let _ = std::fs::remove_file(&made);
    let write = || -> std::io::Result<()> {
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(mode)
            .open(&made)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        std::fs::rename(&made, p)
    };
    write()
        .inspect_err(|_| {
            let _ = std::fs::remove_file(&made);
        })
        .with_context(|| format!("writing {}", p.display()))
}

/// One file as it is to be.
#[derive(Debug, Clone)]
pub struct Want {
    pub path: PathBuf,
    pub bytes: Vec<u8>,
    pub mode: u32,
}

/// What a run has done so far, so that it can be undone.
pub struct Change {
    sums: Sums,
    /// The list as it was; none: there was none.
    list: Option<Vec<u8>>,
    /// Each file as it was, in the order they were changed: its bytes and mode, or none.
    was: Vec<(PathBuf, Option<(Vec<u8>, u32)>)>,
    /// Folders that were made.
    made: Vec<PathBuf>,
    /// No second run at the same time: the folder of the list, locked.
    _one: std::fs::File,
}

impl Change {
    /// Begin one, on the list at `at`, whose folder is made if it is not there. `looked` is what the plan was made from: a
    /// machine that has changed since is not changed further.
    pub fn begin(at: &Path, looked: &[(PathBuf, Whose)]) -> Result<Self> {
        use std::os::fd::AsRawFd;
        let mut made = Vec::new();
        let dir = at.parent().context("the list is in no folder")?;
        folders(dir, &mut made)?;
        let one = std::fs::File::open(dir)?;
        // SAFETY: a lock on this process's own open folder.
        if unsafe { libc::flock(one.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
            bail!("another `theseus lsp` is at work here");
        }
        let sums = Sums::read(at)?;
        if let Some((p, _)) = looked.iter().find(|(p, w)| sums.whose(p) != *w) {
            bail!(
                "{} was changed meanwhile: nothing was written. Run it again",
                p.display()
            );
        }
        Ok(Self {
            list: plain(at),
            sums,
            was: Vec::new(),
            made,
            _one: one,
        })
    }

    pub fn sums(&self) -> &Sums {
        &self.sums
    }

    /// Write `w`, which is the setup's own from now on. Never over a file made by hand.
    pub fn write(&mut self, w: &Want) -> Result<()> {
        use std::os::unix::fs::PermissionsExt;
        let whose = self.sums.whose(&w.path);
        if whose == Whose::Theirs {
            bail!("{} was made by hand", w.path.display());
        }
        folders(
            w.path.parent().context("a file in no folder")?,
            &mut self.made,
        )?;
        let mode = std::fs::metadata(&w.path).map(|m| m.permissions().mode() & 0o7777);
        let was = plain(&w.path).zip(mode.ok());
        // The list first: a run that is cut off between the two leaves a file the next one knows as its own.
        let new = sum(&w.bytes);
        self.sums
            .of
            .entry(w.path.clone())
            .or_default()
            .push(new.clone());
        self.sums.write()?;
        self.was.push((w.path.clone(), was));
        put(&w.path, &w.bytes, w.mode)?;
        self.sums.of.insert(w.path.clone(), vec![new]);
        self.sums.write()
    }

    /// Take `p` away: deleted where it is as the setup wrote it, put aside as `<p>.yours` where the person changed it (given
    /// back). A file of theirs, or none, is only taken off the list.
    pub fn remove(&mut self, p: &Path) -> Result<Option<PathBuf>> {
        use std::os::unix::fs::PermissionsExt;
        let whose = self.sums.whose(p);
        let mode = std::fs::symlink_metadata(p).map(|m| m.permissions().mode() & 0o7777);
        let was = plain(p).zip(mode.ok());
        let aside = match whose {
            Whose::Ours => {
                self.was.push((p.to_path_buf(), was));
                std::fs::remove_file(p).with_context(|| format!("removing {}", p.display()))?;
                None
            }
            Whose::Changed => {
                let to = free_name(p);
                std::fs::rename(p, &to).with_context(|| format!("moving {}", p.display()))?;
                Some(to)
            }
            Whose::Nobody | Whose::Theirs => None,
        };
        self.sums.of.remove(p);
        self.sums.write()?;
        Ok(aside)
    }

    /// Put back every file as it was, and the list. What could not be put back is said.
    pub fn undo(mut self) -> Vec<String> {
        let mut said = Vec::new();
        for (p, was) in self.was.drain(..).rev() {
            let done = match &was {
                Some((bytes, mode)) => put(&p, bytes, *mode).map_err(|e| format!("{e:#}")),
                None => std::fs::remove_file(&p).map_err(|e| e.to_string()),
            };
            if let Err(e) = done {
                said.push(format!("{} could not be put back: {e}", p.display()));
            }
        }
        let list = match &self.list {
            Some(b) => put(&self.sums.at, b, 0o600).map_err(|e| format!("{e:#}")),
            None => std::fs::remove_file(&self.sums.at).map_err(|e| e.to_string()),
        };
        if let Err(e) = list {
            said.push(format!(
                "{} could not be put back: {e}",
                self.sums.at.display()
            ));
        }
        for d in self.made.iter().rev() {
            let _ = std::fs::remove_dir(d);
        }
        said
    }

    /// The end of a removal: the list itself goes when nothing is on it, and each of `dirs` that is empty.
    pub fn finish_removal(self, dirs: &[PathBuf]) -> Result<()> {
        if self.sums.is_empty() {
            std::fs::remove_file(&self.sums.at)?;
        }
        for d in dirs {
            // Only an empty folder goes: this refuses any other.
            let _ = std::fs::remove_dir(d);
        }
        Ok(())
    }
}

/// `<p>.yours`, or with a number where that is taken.
fn free_name(p: &Path) -> PathBuf {
    let name = |n: u32| match n {
        1 => PathBuf::from(format!("{}.yours", p.display())),
        n => PathBuf::from(format!("{}.yours-{n}", p.display())),
    };
    (1..)
        .map(name)
        .find(|q| std::fs::symlink_metadata(q).is_err())
        .unwrap_or_else(|| name(1))
}

/// `dir`, made with what it lacks above it, each noted in `made`. A folder of the setup's own is this user's alone.
fn folders(dir: &Path, made: &mut Vec<PathBuf>) -> Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    let missing: Vec<&Path> = dir.ancestors().take_while(|d| !d.is_dir()).collect();
    for d in missing.into_iter().rev() {
        let own = d.ends_with("theseus-lsp");
        std::fs::DirBuilder::new()
            .mode(if own { 0o700 } else { 0o755 })
            .create(d)
            .with_context(|| format!("making {}", d.display()))?;
        made.push(d.to_path_buf());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn want(p: PathBuf, text: &str) -> Want {
        Want {
            path: p,
            bytes: text.into(),
            mode: 0o600,
        }
    }

    fn read(p: &Path) -> String {
        std::fs::read_to_string(p).unwrap()
    }

    #[test]
    fn a_file_is_ours_only_by_the_list_and_only_as_it_was_written() {
        let d = tempfile::tempdir().unwrap();
        let list = d.path().join("theseus-lsp/setup.sums");
        let (a, b) = (d.path().join("x/a.toml"), d.path().join("b.toml"));
        std::fs::write(&b, "by hand").unwrap();
        let mut c = Change::begin(&list, &[(a.clone(), Whose::Nobody)]).unwrap();
        c.write(&want(a.clone(), "one")).unwrap();
        assert!(c.write(&want(b.clone(), "two")).is_err());
        assert!(Change::begin(&list, &[]).is_err(), "one run at a time");
        drop(c);
        let s = Sums::read(&list).unwrap();
        assert_eq!((s.whose(&a), s.whose(&b)), (Whose::Ours, Whose::Theirs));
        assert_eq!(s.whose(&d.path().join("none")), Whose::Nobody);
        assert_eq!(read(&b), "by hand");
        // Changed by the person, it is added to when asked, and put aside when removed.
        std::fs::write(&a, "one, and mine").unwrap();
        assert_eq!(s.whose(&a), Whose::Changed);
        assert!(
            Change::begin(&list, &[(a.clone(), Whose::Ours)]).is_err(),
            "not as it was when it was looked at"
        );
        let mut c = Change::begin(&list, &[]).unwrap();
        let aside = c.remove(&a).unwrap().unwrap();
        assert_eq!(read(&aside), "one, and mine");
        assert_eq!(c.remove(&b).unwrap(), None);
        c.finish_removal(&[d.path().join("theseus-lsp")]).unwrap();
        assert!(!a.exists() && b.exists() && !list.parent().unwrap().exists());
    }

    /// The list names a path that is a link now: what it leads to is somebody else's.
    #[test]
    fn a_link_is_never_followed() {
        let d = tempfile::tempdir().unwrap();
        let list = d.path().join("setup.sums");
        let (a, other) = (d.path().join("a"), d.path().join("other"));
        let mut c = Change::begin(&list, &[]).unwrap();
        c.write(&want(a.clone(), "same")).unwrap();
        std::fs::write(&other, "same").unwrap();
        std::fs::remove_file(&a).unwrap();
        std::os::unix::fs::symlink(&other, &a).unwrap();
        assert_eq!(c.sums().whose(&a), Whose::Theirs);
        assert!(c.write(&want(a.clone(), "new")).is_err());
        c.remove(&a).unwrap();
        assert_eq!(read(&other), "same");
        assert!(
            std::fs::symlink_metadata(&a).is_ok(),
            "the link is not ours to take"
        );
    }

    #[test]
    fn a_run_that_fails_leaves_everything_as_it_was() {
        let d = tempfile::tempdir().unwrap();
        let list = d.path().join("theseus-lsp/setup.sums");
        let (a, b) = (
            d.path().join("theseus-lsp/a"),
            d.path().join("lib/theseus-lsp/b"),
        );
        let mut c = Change::begin(&list, &[]).unwrap();
        c.write(&want(a.clone(), "one")).unwrap();
        drop(c);
        let before = read(&list);
        let mut c = Change::begin(&list, &[]).unwrap();
        c.write(&want(a.clone(), "two")).unwrap();
        c.write(&want(b.clone(), "new")).unwrap();
        assert!(c.undo().is_empty());
        assert_eq!((read(&a).as_str(), read(&list)), ("one", before));
        assert!(!d.path().join("lib").exists(), "nor a folder it made");
        // The first run of all: nothing is left.
        let list = d.path().join("other/theseus-lsp/setup.sums");
        let mut c = Change::begin(&list, &[]).unwrap();
        c.write(&want(d.path().join("other/c"), "x")).unwrap();
        assert!(c.undo().is_empty());
        assert!(!d.path().join("other").exists());
    }

    /// Cut off between the list and the file: the next run knows both for its own.
    #[test]
    fn a_run_cut_off_leaves_nothing_the_next_does_not_know() {
        let d = tempfile::tempdir().unwrap();
        let list = d.path().join("setup.sums");
        let a = d.path().join("a");
        std::fs::write(&a, "old").unwrap();
        let line = |t: &str| format!("{}  {}\n", sum(t.as_bytes()), a.display());
        std::fs::write(&list, line("old") + &line("new")).unwrap();
        assert_eq!(Sums::read(&list).unwrap().whose(&a), Whose::Ours);
        std::fs::write(&a, "new").unwrap();
        assert_eq!(Sums::read(&list).unwrap().whose(&a), Whose::Ours);
        std::fs::write(&list, "rubbish\n").unwrap();
        assert!(Sums::read(&list).is_err());
    }
}

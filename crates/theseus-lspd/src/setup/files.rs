//! The files the setup writes, and which of them are its own (issue 161).
//!
//! **A list says so, and nothing else does**: `setup.sums`, one `sha256sum` line for each file it wrote. A file that is not on
//! it was made by hand: it is never written, never removed. Nor is one that is on it and is no longer as it was written: the
//! person changed it. A path that is a link now is no file of the setup's, whatever the list says; and the list has each path
//! as it resolved, so a folder that leads somewhere else now holds nothing of the setup's. Only the setup's own few places are
//! ever asked about: the list names none that are not.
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

/// A file as it was looked at: a plan is made from these, and done only while they are so.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Looked {
    pub path: PathBuf,
    /// Where that is, the folders on the way that are there followed.
    pub at: PathBuf,
    pub whose: Whose,
    /// The sum of what is in it, where it is a plain file.
    pub sum: Option<String>,
}

/// The list, and where it is.
#[derive(Debug, Clone, Default)]
pub struct Sums {
    at: PathBuf,
    /// Its text as it was read or written last.
    text: Option<Vec<u8>>,
    /// Each path with the sums it may have: more than one only while it is being written.
    of: BTreeMap<PathBuf, Vec<String>>,
}

pub fn sum(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// `p` with its folder as it resolves; `p` itself where that is not there.
pub fn placed(p: &Path) -> PathBuf {
    let at = p.parent().and_then(|d| d.canonicalize().ok());
    match (at, p.file_name()) {
        (Some(d), Some(n)) => d.join(n),
        _ => p.to_path_buf(),
    }
}

/// Where `p` is once the folders on its way that are there are followed.
fn leads(p: &Path) -> PathBuf {
    let mut up = p.ancestors().skip(1);
    match up.find_map(|d| Some((d, d.canonicalize().ok()?))) {
        Some((d, at)) => at.join(p.strip_prefix(d).unwrap_or(p)),
        None => p.to_path_buf(),
    }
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
        let mut was = None;
        match std::fs::symlink_metadata(at) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            _ => {
                let text = plain(at)
                    .and_then(|b| String::from_utf8(b).ok())
                    .with_context(|| format!("{} is no list of this command's", at.display()))?;
                for (n, line) in text.lines().enumerate().filter(|(_, l)| !l.is_empty()) {
                    let (s, p) = line
                        .split_once("  ")
                        .filter(|(s, p)| s.len() == 64 && p.starts_with('/'))
                        .with_context(|| {
                            format!("{}: line {} is no sha256sum line", at.display(), n + 1)
                        })?;
                    of.entry(p.into()).or_default().push(s.into());
                }
                was = Some(text.into_bytes());
            }
        }
        Ok(Self {
            at: at.to_path_buf(),
            text: was,
            of,
        })
    }

    /// The list itself goes, while it is as it was written last.
    fn drop_list(&mut self) -> Result<()> {
        if plain(&self.at) != self.text {
            bail!("{} was changed meanwhile", self.at.display());
        }
        std::fs::remove_file(&self.at).with_context(|| self.at.display().to_string())?;
        self.text = None;
        Ok(())
    }

    /// The first file on the list with the name of `mine` that is somewhere else, and is there: the list is a copy of another's.
    pub fn of_another(&self, mine: &Path) -> Option<PathBuf> {
        let at = placed(mine);
        let same = |p: &&PathBuf| p.file_name() == at.file_name() && **p != at && p.exists();
        self.of.keys().find(same).cloned()
    }

    /// Whether `p` is on the list, as it was written or not.
    pub fn has(&self, p: &Path) -> bool {
        self.of.contains_key(&placed(p))
    }

    pub fn look(&self, p: &Path) -> Looked {
        Looked {
            path: p.to_path_buf(),
            at: leads(p),
            whose: self.whose(p),
            sum: plain(p).map(|b| sum(&b)),
        }
    }

    pub fn whose(&self, p: &Path) -> Whose {
        if std::fs::symlink_metadata(p).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound) {
            return Whose::Nobody;
        }
        match (self.of.get(&placed(p)), plain(p)) {
            (Some(sums), Some(b)) if sums.contains(&sum(&b)) => Whose::Ours,
            (Some(_), Some(_)) => Whose::Changed,
            _ => Whose::Theirs,
        }
    }

    fn write(&mut self) -> Result<()> {
        let mut text = String::new();
        for (p, sums) in &self.of {
            for s in sums {
                text.push_str(&format!("{s}  {}\n", p.display()));
            }
        }
        put(&self.at, text.as_bytes(), 0o600, self.text.as_deref())?;
        self.text = Some(text.into_bytes());
        Ok(())
    }
}

/// `bytes` at `p`, whole or not at all, where `was` is there now, or nothing.
fn put(p: &Path, bytes: &[u8], mode: u32, was: Option<&[u8]>) -> Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    let dir = p.parent().context("a file in no folder")?;
    let name = p.file_name().context("a file with no name")?;
    let saying = || format!("writing {}", p.display());
    // A name nobody has: what is there under another is not this run's to take away.
    let (made, mut f) = (0..1000)
        .find_map(|n| {
            let made = dir.join(format!(
                ".{}.{}-{n}.new",
                name.to_string_lossy(),
                std::process::id()
            ));
            let f = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(mode)
                .open(&made);
            match f {
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => None,
                f => Some(f.map(|f| (made, f))),
            }
        })
        .context("no name is free beside it")
        .and_then(|f| Ok(f?))
        .with_context(saying)?;
    let mut write = || -> Result<()> {
        f.write_all(bytes)?;
        f.sync_all()?;
        if plain(p).as_deref() != was {
            bail!("it was changed meanwhile");
        }
        if was.is_none() {
            // One that came to be there in this very moment stays, where the disk can say so.
            match std::fs::hard_link(&made, p) {
                Ok(()) => return Ok(std::fs::remove_file(&made)?),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    bail!("it is there meanwhile")
                }
                Err(_) => {}
            }
        }
        Ok(std::fs::rename(&made, p)?)
    };
    write()
        .inspect_err(|_| {
            let _ = std::fs::remove_file(&made);
        })
        .with_context(saying)
}

/// One file as it is to be.
#[derive(Debug, Clone)]
pub struct Want {
    pub path: PathBuf,
    pub bytes: Vec<u8>,
    pub mode: u32,
}

/// One file before it was changed: its bytes and mode, or none; and the sum of what was written over it, none where it was taken away.
struct Was {
    path: PathBuf,
    was: Option<(Vec<u8>, u32)>,
    wrote: Option<String>,
}

/// What a run has done so far, so that it can be undone.
pub struct Change {
    sums: Sums,
    /// The list as it was; none: there was none.
    list: Option<Vec<u8>>,
    /// Each file as it was, in the order they were changed.
    was: Vec<Was>,
    /// Folders that were made.
    made: Vec<PathBuf>,
    /// No second run at the same time, with whichever state folder.
    _one: std::fs::File,
}

impl Change {
    /// Begin one, on the list at `at`, whose folder is made if it is not there, under the lock `lock`. `looked` is what the plan was made
    /// from: a machine that has changed since is not changed further.
    pub fn begin(lock: &Path, at: &Path, looked: &[Looked]) -> Result<Self> {
        use std::os::fd::AsRawFd;
        use std::os::unix::fs::OpenOptionsExt;
        let one = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(lock)
            .with_context(|| lock.display().to_string())?;
        // SAFETY: a lock on this process's own open file.
        if unsafe { libc::flock(one.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
            bail!("another `theseus lsp` is at work here");
        }
        let sums = Sums::read(at)?;
        if let Some(l) = looked.iter().find(|l| sums.look(&l.path) != **l) {
            bail!(
                "{} was changed meanwhile: nothing was done. Run it again",
                l.path.display()
            );
        }
        let mut made = Vec::new();
        let dir = at.parent().context("the list is in no folder")?;
        if std::fs::symlink_metadata(dir).is_ok_and(|m| !m.is_dir()) {
            bail!(
                "{} is a link or a file, and has to be a folder",
                dir.display()
            );
        }
        folders(dir, &mut made)?;
        Ok(Self {
            list: sums.text.clone(),
            sums,
            was: Vec::new(),
            made,
            _one: one,
        })
    }

    pub fn sums(&self) -> &Sums {
        &self.sums
    }

    /// Write `w`, which is the setup's own from now on. Never over a file that is not as the setup wrote it.
    pub fn write(&mut self, w: &Want) -> Result<()> {
        use std::os::unix::fs::PermissionsExt;
        folders(
            w.path.parent().context("a file in no folder")?,
            &mut self.made,
        )?;
        let at = placed(&w.path);
        let mode = std::fs::metadata(&w.path).map(|m| m.permissions().mode() & 0o7777);
        let was = plain(&w.path).zip(mode.ok());
        // The list first, with the old sum beside the new: a run that is cut off between the two leaves a file the next one
        // knows as its own, whichever it is.
        let new = sum(&w.bytes);
        if matches!(self.sums.whose(&w.path), Whose::Theirs | Whose::Changed) {
            bail!("{} is not as this command wrote it", w.path.display());
        }
        (self.sums.of.entry(at.clone()).or_default()).push(new.clone());
        self.sums.write()?;
        self.was.push(Was {
            path: w.path.clone(),
            was,
            wrote: Some(new.clone()),
        });
        let before = self.was.last().and_then(|w| w.was.as_ref());
        put(&w.path, &w.bytes, w.mode, before.map(|(b, _)| b.as_slice()))?;
        self.sums.of.insert(at, vec![new]);
        self.sums.write()
    }

    /// Take `p` away where it is as the setup wrote it. Whose it was; any other stays, and is on the list no more.
    pub fn remove(&mut self, p: &Path) -> Result<Whose> {
        use std::os::unix::fs::PermissionsExt;
        let whose = self.sums.whose(p);
        if whose == Whose::Ours {
            let mode = std::fs::metadata(p)?.permissions().mode() & 0o7777;
            self.was.push(Was {
                path: p.to_path_buf(),
                was: plain(p).map(|b| (b, mode)),
                wrote: None,
            });
            std::fs::remove_file(p).with_context(|| format!("removing {}", p.display()))?;
        }
        self.sums.of.remove(&placed(p));
        self.sums.write()?;
        Ok(whose)
    }

    /// `p` stays, and is on the list no more.
    pub fn forget(&mut self, p: &Path) -> Result<()> {
        self.sums.of.remove(&placed(p));
        self.sums.write()
    }

    /// Put back every file as it was, and the list. What could not be put back is said.
    pub fn undo(mut self) -> Vec<String> {
        let mut said = Vec::new();
        for Was {
            path: p,
            was,
            wrote,
        } in self.was.drain(..).rev()
        {
            let is = plain(&p);
            let now = is.as_ref().map(|b| sum(b));
            let old = was.as_ref().map(|(b, _)| sum(b));
            if now == old {
                continue;
            }
            if now != wrote {
                said.push(format!(
                    "{} was changed meanwhile, and is left as it is",
                    p.display()
                ));
                continue;
            }
            let done = match &was {
                Some((bytes, mode)) => {
                    put(&p, bytes, *mode, is.as_deref()).map_err(|e| format!("{e:#}"))
                }
                None => std::fs::remove_file(&p).map_err(|e| e.to_string()),
            };
            if let Err(e) = done {
                said.push(format!("{} could not be put back: {e}", p.display()));
            }
        }
        let list = match &self.list {
            Some(b) if self.sums.text.as_ref() == Some(b) => Ok(()),
            Some(b) => put(&self.sums.at, b, 0o600, self.sums.text.as_deref())
                .map_err(|e| format!("{e:#}")),
            None if self.sums.text.is_none() => Ok(()),
            None => self.sums.drop_list().map_err(|e| format!("{e:#}")),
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

    /// The end of a removal: the list goes, and each of `dirs` that is empty. What was still on it, a file in a folder that
    /// leads somewhere else now, is given back.
    pub fn finish_removal(&mut self, dirs: &[PathBuf]) -> Result<Vec<PathBuf>> {
        self.sums.drop_list()?;
        for d in dirs {
            // Only an empty folder goes: this refuses any other.
            let _ = std::fs::remove_dir(d);
        }
        Ok(std::mem::take(&mut self.sums.of).into_keys().collect())
    }
}

/// `dir`, made with what it lacks above it, each noted in `made`. A folder of the setup's own is this user's alone.
fn folders(dir: &Path, made: &mut Vec<PathBuf>) -> Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    let missing: Vec<&Path> = dir.ancestors().take_while(|d| !d.is_dir()).collect();
    for d in missing.into_iter().rev() {
        let own = d.ends_with("theseus-lsp") || d.ends_with("lsp");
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
        let lock = d.path().join("lock");
        let gone = Sums::default().look(&a);
        let mut c = Change::begin(&lock, &list, &[gone]).unwrap();
        c.write(&want(a.clone(), "one")).unwrap();
        assert!(c.write(&want(b.clone(), "two")).is_err());
        assert!(
            Change::begin(&lock, &list, &[]).is_err(),
            "one run at a time"
        );
        drop(c);
        let s = Sums::read(&list).unwrap();
        assert_eq!((s.whose(&a), s.whose(&b)), (Whose::Ours, Whose::Theirs));
        assert_eq!(s.whose(&d.path().join("none")), Whose::Nobody);
        assert_eq!(read(&b), "by hand");
        let looked = s.look(&a);
        // Changed by the person, it is theirs: neither written nor removed.
        std::fs::write(&a, "one, and mine").unwrap();
        assert_eq!(s.whose(&a), Whose::Changed);
        assert!(
            Change::begin(&lock, &list, &[looked]).is_err(),
            "not as it was when it was looked at"
        );
        let mut c = Change::begin(&d.path().join("lock"), &list, &[]).unwrap();
        assert!(c.write(&want(a.clone(), "two")).is_err());
        assert_eq!(c.remove(&a).unwrap(), Whose::Changed);
        assert_eq!(c.remove(&b).unwrap(), Whose::Theirs);
        let left = c.finish_removal(&[d.path().join("theseus-lsp")]).unwrap();
        assert!(left.is_empty());
        assert_eq!(
            (read(&a).as_str(), read(&b).as_str()),
            ("one, and mine", "by hand")
        );
        assert!(
            !list.parent().unwrap().exists(),
            "the list and its empty folder are gone"
        );
    }

    /// A folder that leads somewhere else now (dotfiles kept in two places): the same file there is another's.
    #[test]
    fn a_folder_that_leads_somewhere_else_holds_nothing_of_the_setups() {
        let d = tempfile::tempdir().unwrap();
        let at = |p: &str| d.path().join(p);
        let (one, two, link) = (at("one"), at("two"), at("config"));
        std::fs::create_dir_all(&one).unwrap();
        std::fs::create_dir_all(&two).unwrap();
        std::os::unix::fs::symlink(&one, &link).unwrap();
        let mut c = Change::begin(&at("lock"), &at("setup.sums"), &[]).unwrap();
        c.write(&want(link.join("a"), "same")).unwrap();
        assert_eq!(c.sums().whose(&link.join("a")), Whose::Ours);
        std::fs::write(two.join("a"), "same").unwrap();
        std::fs::remove_file(&link).unwrap();
        std::os::unix::fs::symlink(&two, &link).unwrap();
        assert_eq!(c.remove(&link.join("a")).unwrap(), Whose::Theirs);
        let left = c.finish_removal(&[]).unwrap();
        assert_eq!(left, [one.canonicalize().unwrap().join("a")]);
        assert!(two.join("a").exists() && one.join("a").exists());
    }

    /// The list names a path that is a link now: what it leads to is somebody else's.
    #[test]
    fn a_link_is_never_followed() {
        let d = tempfile::tempdir().unwrap();
        let list = d.path().join("setup.sums");
        let (a, other) = (d.path().join("a"), d.path().join("other"));
        let mut c = Change::begin(&d.path().join("lock"), &list, &[]).unwrap();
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
        let mut c = Change::begin(&d.path().join("lock"), &list, &[]).unwrap();
        c.write(&want(a.clone(), "one")).unwrap();
        drop(c);
        let before = read(&list);
        let mut c = Change::begin(&d.path().join("lock"), &list, &[]).unwrap();
        c.write(&want(a.clone(), "two")).unwrap();
        c.write(&want(b, "new")).unwrap();
        assert!(c.undo().is_empty());
        assert_eq!((read(&a).as_str(), read(&list)), ("one", before.clone()));
        // What somebody saves meanwhile is not written over.
        let mut c = Change::begin(&d.path().join("lock"), &list, &[]).unwrap();
        c.write(&want(a.clone(), "two")).unwrap();
        std::fs::write(&a, "mine").unwrap();
        assert!(c.undo()[0].contains("changed meanwhile"));
        assert_eq!((read(&a).as_str(), read(&list)), ("mine", before));
        assert!(!d.path().join("lib").exists(), "nor a folder it made");
        // The first run of all: nothing is left.
        let list = d.path().join("other/theseus-lsp/setup.sums");
        let mut c = Change::begin(&d.path().join("lock"), &list, &[]).unwrap();
        c.write(&want(d.path().join("other/c"), "x")).unwrap();
        assert!(c.undo().is_empty());
        assert!(!d.path().join("other").exists());
    }

    /// A removal that fails puts back what it took, and what is beside a file under a name like the setup's own stays.
    #[test]
    fn a_removal_that_fails_gives_everything_back() {
        let d = tempfile::tempdir().unwrap();
        let list = d.path().join("setup.sums");
        let (a, b) = (d.path().join("a"), d.path().join("b"));
        let beside = d.path().join(format!(".a.{}-0.new", std::process::id()));
        std::fs::write(&beside, "mine").unwrap();
        let mut c = Change::begin(&d.path().join("lock"), &list, &[]).unwrap();
        c.write(&want(a.clone(), "one")).unwrap();
        c.write(&want(b.clone(), "two")).unwrap();
        drop(c);
        let before = read(&list);
        let mut c = Change::begin(&d.path().join("lock"), &list, &[]).unwrap();
        c.remove(&a).unwrap();
        c.remove(&b).unwrap();
        assert!(!a.exists() && !b.exists());
        assert!(c.undo().is_empty());
        assert_eq!(
            (read(&a), read(&b), read(&list)),
            ("one".into(), "two".into(), before)
        );
        assert_eq!(read(&beside), "mine");
    }

    /// A folder that leads somewhere else than when it was looked at is another place, though nothing is there either.
    #[test]
    fn a_plan_for_one_folder_is_not_done_in_another() {
        let d = tempfile::tempdir().unwrap();
        let at = |p: &str| d.path().join(p);
        for p in ["one", "two", "state"] {
            std::fs::create_dir(at(p)).unwrap();
        }
        std::os::unix::fs::symlink(at("one"), at("config")).unwrap();
        let looked = Sums::default().look(&at("config/new/a"));
        std::fs::remove_file(at("config")).unwrap();
        std::os::unix::fs::symlink(at("two"), at("config")).unwrap();
        assert!(Change::begin(&at("lock"), &at("state/setup.sums"), &[looked]).is_err());
        // The list is not taken away once somebody else wrote it.
        let mut c = Change::begin(&at("lock"), &at("state/setup.sums"), &[]).unwrap();
        c.write(&want(at("a"), "one")).unwrap();
        std::fs::write(at("state/setup.sums"), "").unwrap();
        c.finish_removal(&[]).unwrap_err();
        assert_eq!(read(&at("state/setup.sums")), "");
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

//! The view: a tree of the broker's own that a server reads in place of its root (issue 154).
//!
//! One warm server answers for every checkout of a repository, its changed files laid over it as open documents. For
//! rust-analyzer that is enough. For ty and TypeScript's server it is not, measured (`docs/design/language-servers.md`): ty
//! never resolves an import of a file that is not on disk, open or not, and in both an emptied file still stands before
//! the one that took its place (`a.ts` for `a.tsx`, a package for a module). Each is an error the checkout does not have.
//! So their files are really there, or really not, in a tree where that harms nobody:
//!
//! - **the root's whole checkout**, in real folders of hard links: nothing is copied, and a file changed in place is
//!   changed here. A file that is replaced (git, an editor) is linked again when the broker's watch, or its client, says
//!   so. What git ignores is a link: a folder of it whole. `.git` is left out.
//! - **a file is there** when its client opens a document of that path which the root lacks, until it is closed; **a file
//!   is gone** when its client says so ([`theseus_lsp::broker::GONE`]), until it says otherwise. Both end with the client.
//!   No link is ever written through: a file here is taken away and another put in its place, so the root's never changes.
//! - **`node_modules`** is a link to the root's own; or, for a git worktree with none, a folder of links to the main
//!   checkout's packages, where one that is the workspace's own leads back into this view.
//! - **Its paths are nobody's to see**: the client speaks of the root and the server of the view, and the broker turns each
//!   into the other ([`Names`]).

use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};

use anyhow::{bail, Context, Result};
use serde_json::Value;

/// The most entries a view may have: past it, a server is not given one.
const MOST: usize = 400_000;

/// What tells a folder of views from any other: a view is only ever made, and removed, beside it.
const MARK: &str = ".theseus-lsp-view";

/// A view's folder, held by its broker for as long as the view is there: a lock on a file beside it, which no removal of the
/// view takes, and which goes with the broker's process however it ends.
#[derive(Debug)]
struct Owned {
    _lock: std::fs::File,
}

impl Owned {
    /// The view's folder `dir`, unless a living broker has it.
    fn take(dir: &Path) -> Result<Self> {
        let mut name = dir.as_os_str().to_owned();
        name.push(".lock");
        let lock = PathBuf::from(name);
        if let Some(up) = lock.parent() {
            std::fs::create_dir_all(up).with_context(|| up.display().to_string())?;
        }
        let f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&lock)
            .with_context(|| lock.display().to_string())?;
        match f.try_lock() {
            Ok(()) => Ok(Self { _lock: f }),
            Err(_) => bail!("another broker has the view {}", dir.display()),
        }
    }
}

/// What changed in the view, for the server's `didChangeWatchedFiles`: a path in the view, and LSP's kind (1 made,
/// 2 changed, 3 gone).
pub type Changes = Vec<(PathBuf, u8)>;

/// The two names of each path.
#[derive(Debug, Clone)]
pub struct Names {
    /// The root's checkout, as a path and as a URI.
    top: (String, String),
    /// The view, the same two ways.
    at: (String, String),
}

impl Names {
    fn new(top: &Path, at: &Path) -> Result<Self> {
        let two = |p: &Path| -> Option<(String, String)> {
            Some((p.to_str()?.to_string(), theseus_lsp::uri::from_path(p)?))
        };
        let at = two(at).context("the view's path is no text")?;
        // Said as the server says it, letter for letter, whatever way it writes a URI.
        if at.1 != format!("file://{}", at.0) {
            bail!("the view's path {} must be plain letters", at.0);
        }
        Ok(Self {
            top: two(top).context("the root's path is no text")?,
            at,
        })
    }

    /// A message for the server: each path of the root as the view's. A document's text is left as it is.
    pub fn theirs(&self, v: &mut Value) {
        match v {
            Value::String(s) => {
                for (from, to) in [(&self.top.1, &self.at.1), (&self.top.0, &self.at.0)] {
                    if let Some(rest) = s.strip_prefix(from.as_str()) {
                        if rest.is_empty() || rest.starts_with('/') {
                            *s = format!("{to}{rest}");
                            return;
                        }
                    }
                }
            }
            Value::Array(a) => a.iter_mut().for_each(|v| self.theirs(v)),
            Value::Object(o) => {
                for (k, v) in o.iter_mut() {
                    if !matches!(k.as_str(), "text" | "newText") {
                        self.theirs(v);
                    }
                }
            }
            _ => {}
        }
    }

    /// A message of the server's, as it was read: each path of the view as the root's, in its words too.
    pub fn ours(&self, body: Vec<u8>) -> Vec<u8> {
        let Ok(text) = String::from_utf8(body) else {
            return Vec::new();
        };
        if !text.contains(&self.at.0) {
            return text.into_bytes();
        }
        // Written inside a JSON string: a root's own quote or backslash is escaped.
        let top = Value::from(self.top.0.as_str()).to_string();
        let top = &top[1..top.len() - 1];
        text.replace(&self.at.1, &self.top.1)
            .replace(&self.at.0, top)
            .into_bytes()
    }
}

/// A server's view of its root's checkout.
#[derive(Debug)]
pub struct View {
    /// The checkout the root is in.
    top: PathBuf,
    at: PathBuf,
    names: Names,
    /// Files only the client has: there while it has them open. Paths under the top.
    laid: BTreeSet<PathBuf>,
    /// Files the client says are gone.
    gone: BTreeSet<PathBuf>,
    /// Let go last, once the view is removed.
    _owned: Owned,
}

/// `p` made of plain names.
fn plain(p: &Path) -> bool {
    !p.as_os_str().is_empty()
        && p.components()
            .all(|c| matches!(c, Component::Normal(n) if n != ".git"))
}

impl View {
    /// The view of the checkout at `top`, made anew in `dir` (its own folder: what an earlier broker left there goes).
    /// `modules`: the main checkout whose `node_modules` the checkout lacks.
    pub fn build(top: &Path, dir: &Path, modules: Option<&Path>) -> Result<Self> {
        let owned = Owned::take(dir)?;
        clear(dir)?;
        std::fs::create_dir_all(dir).with_context(|| dir.display().to_string())?;
        std::fs::write(
            dir.join(MARK),
            "a server's view; the broker makes it and removes it\n",
        )?;
        let at = dir.canonicalize()?.join("tree");
        let view = Self {
            names: Names::new(top, &at)?,
            top: top.to_path_buf(),
            at,
            laid: BTreeSet::new(),
            gone: BTreeSet::new(),
            _owned: owned,
        };
        std::fs::create_dir(&view.at)?;
        let mut folders = vec![PathBuf::new()];
        for (n, (rel, folder)) in listed(top).into_iter().enumerate() {
            if n > MOST {
                bail!(
                    "{} has over {MOST} files: too many for a view",
                    top.display()
                );
            }
            if folder {
                std::fs::create_dir(view.at.join(&rel))?;
                folders.push(rel);
            } else if let Err(e) = view.link(&rel) {
                // A file this user may not read, or one gone since: the server would not read it either.
                if e.kind() == std::io::ErrorKind::StorageFull {
                    return Err(e).context("making the view");
                }
            }
        }
        for rel in folders {
            view.ignored(&rel)?;
            let nm = rel.join("node_modules");
            let has = std::fs::symlink_metadata(view.at.join(&nm)).is_ok();
            if let Some(main) = modules.filter(|m| !has && m.join(&nm).is_dir()) {
                view.farm(main, &nm)?;
            }
        }
        Ok(view)
    }

    pub fn names(&self) -> &Names {
        &self.names
    }

    /// The checkout the view is of.
    pub fn top(&self) -> &Path {
        &self.top
    }

    /// The view's path for `p`, one of the root's checkout.
    pub fn of(&self, p: &Path) -> PathBuf {
        match p.strip_prefix(&self.top) {
            Ok(rel) if rel.as_os_str().is_empty() => self.at.clone(),
            Ok(rel) => self.at.join(rel),
            Err(_) => p.to_path_buf(),
        }
    }

    /// Put the root's `rel` in the view, which has nothing there: a hard link, or a copy where the two are on different
    /// disks; a link as one that leads to the same place.
    fn link(&self, rel: &Path) -> std::io::Result<()> {
        let (from, to) = (self.top.join(rel), self.at.join(rel));
        let m = std::fs::symlink_metadata(&from)?;
        if m.file_type().is_symlink() {
            return self.lead(&from, &to);
        }
        if !m.is_file() {
            return Ok(());
        }
        std::fs::hard_link(&from, &to).or_else(|_| std::fs::copy(&from, &to).map(|_| ()))
    }

    /// A link at `to` where the link `from` leads: into the view for a place in the checkout.
    fn lead(&self, from: &Path, to: &Path) -> std::io::Result<()> {
        // One that leads nowhere is left out.
        let Ok(end) = from.canonicalize() else {
            return Ok(());
        };
        let end = match end.strip_prefix(&self.top) {
            Ok(rel) if plain(rel) => self.at.join(rel),
            _ => end,
        };
        std::os::unix::fs::symlink(end, to)
    }

    /// What git ignores in the root's folder `rel`: each folder a link whole, each file as any other.
    fn ignored(&self, rel: &Path) -> std::io::Result<()> {
        for e in std::fs::read_dir(self.top.join(rel))?.flatten() {
            let name = e.file_name();
            let to = self.at.join(rel).join(&name);
            if name == ".git" || std::fs::symlink_metadata(&to).is_ok() {
                continue;
            }
            match e.file_type()? {
                // An installed workspace's own packages are links into the checkout: they lead into the view.
                t if t.is_dir() && name == "node_modules" && leads_back(&e.path(), &self.top) => {
                    self.farm(&self.top, &rel.join(&name))?;
                }
                t if t.is_dir() => std::os::unix::fs::symlink(e.path(), &to)?,
                // A socket, or a file gone since: nothing a server reads.
                _ => drop(self.link(&rel.join(&name))),
            }
        }
        Ok(())
    }

    /// The main checkout's packages at `nm` (a `node_modules`), as this checkout's: a folder of links, each to where the
    /// package is, one of the workspace's own to this view's.
    fn farm(&self, main: &Path, nm: &Path) -> std::io::Result<()> {
        let to = self.at.join(nm);
        std::fs::create_dir(&to)?;
        let one = |from: &Path, to: &Path| -> std::io::Result<()> {
            let Ok(end) = from.canonicalize() else {
                return Ok(());
            };
            let own = end.strip_prefix(main).ok().filter(|rel| {
                plain(rel) && !rel.components().any(|c| c.as_os_str() == "node_modules")
            });
            // Its own package that this checkout does not have is not installed here.
            let end = match own {
                Some(rel) if self.at.join(rel).is_dir() => self.at.join(rel),
                Some(_) => return Ok(()),
                None => end,
            };
            std::os::unix::fs::symlink(end, to)
        };
        for e in std::fs::read_dir(main.join(nm))?.flatten() {
            let name = e.file_name();
            if !name.to_string_lossy().starts_with('@') {
                one(&e.path(), &to.join(&name))?;
                continue;
            }
            std::fs::create_dir(to.join(&name))?;
            for p in std::fs::read_dir(e.path())?.flatten() {
                one(&p.path(), &to.join(&name).join(p.file_name()))?;
            }
        }
        Ok(())
    }

    /// `uri`'s path under the checkout, when it is one of plain names.
    fn rel(&self, uri: &str) -> Option<PathBuf> {
        let p = theseus_lsp::uri::to_path(uri)?;
        let rel = p.strip_prefix(&self.top).ok()?;
        plain(rel).then(|| rel.to_path_buf())
    }

    /// The view's folder of `rel`, made where it is not: each one made is a change. `None` where a file or a link is in
    /// the way (a folder git ignores is the root's own, and is never written in).
    fn folder(&self, rel: &Path, out: &mut Changes) -> Option<()> {
        let mut at = self.at.clone();
        for c in rel.parent()?.components() {
            at.push(c);
            match std::fs::symlink_metadata(&at) {
                Ok(m) if m.is_dir() => {}
                Ok(_) => return None,
                Err(_) => {
                    std::fs::create_dir(&at).ok()?;
                    out.push((at.clone(), 1));
                }
            }
        }
        Some(())
    }

    /// Whether every folder of the view above `rel` is the view's own, or is not there: **nothing is ever removed or
    /// written past one that is a link**, whose other end is the root's folder, or anyone's.
    fn own(&self, rel: &Path) -> bool {
        rel.ancestors()
            .skip(1)
            .all(|d| match std::fs::symlink_metadata(self.at.join(d)) {
                Ok(m) => m.is_dir(),
                Err(e) => e.kind() == std::io::ErrorKind::NotFound,
            })
    }

    /// Take `rel` out of the view, with each folder that leaves empty and the root does not have.
    fn unlink(&self, rel: &Path, out: &mut Changes) {
        let at = self.at.join(rel);
        if !self.own(rel) || std::fs::remove_file(&at).is_err() {
            return;
        }
        out.push((at, 3));
        for d in rel.ancestors().skip(1) {
            let here = self.at.join(d);
            if d.as_os_str().is_empty()
                || self.top.join(d).is_dir()
                || std::fs::remove_dir(&here).is_err()
            {
                break;
            }
            out.push((here, 3));
        }
    }

    /// Whether the view has `rel`.
    fn has(&self, rel: &Path) -> bool {
        std::fs::symlink_metadata(self.at.join(rel)).is_ok()
    }

    /// `rel` as the root has it now: linked again, or taken out. Nothing for one the client has laid over or taken away.
    fn again(&mut self, rel: &Path, out: &mut Changes) {
        if self.gone.contains(rel) {
            return;
        }
        let there = std::fs::symlink_metadata(self.top.join(rel)).is_ok_and(|m| !m.is_dir());
        if !there {
            if !self.laid.contains(rel) {
                self.unlink(rel, out);
            }
            return;
        }
        self.laid.remove(rel);
        let had = self.has(rel);
        if had && same_file(&self.top.join(rel), &self.at.join(rel)) {
            out.push((self.at.join(rel), 2));
            return;
        }
        // Through a link the root's own folder is read, and there is nothing to do.
        if self.folder(rel, out).is_none() {
            return;
        }
        if had && std::fs::remove_file(self.at.join(rel)).is_err() {
            return;
        }
        if self.link(rel).is_ok() && self.has(rel) {
            out.push((self.at.join(rel), if had { 2 } else { 1 }));
        }
    }

    /// The root's files at `paths` changed on disk, or folders of it were made or removed.
    pub fn changed<'a>(&mut self, paths: impl IntoIterator<Item = &'a Path>) -> Changes {
        let mut out = Changes::new();
        for p in paths {
            let Some(rel) = p.strip_prefix(&self.top).ok().filter(|r| plain(r)) else {
                continue;
            };
            // Each folder above it first: a client's word of a file can come before the watch's of a folder that took
            // the place of a link, and a change is never followed through one.
            let mut above: Vec<&Path> = rel.ancestors().skip(1).collect();
            above.pop();
            for d in above.into_iter().rev() {
                if real_dir(&self.top.join(d)) && !real_dir(&self.at.join(d)) {
                    self.settle(d, &mut out);
                }
            }
            self.settle(rel, &mut out);
        }
        out
    }

    /// The view's `rel` as the root has it now, a folder or a file.
    fn settle(&mut self, rel: &Path, out: &mut Changes) {
        if !self.own(rel) {
            return;
        }
        let kind = |p: PathBuf| std::fs::symlink_metadata(p).ok().map(|m| m.is_dir());
        match (kind(self.top.join(rel)), kind(self.at.join(rel))) {
            (Some(true), here) => {
                // A file or a link that became a folder goes first. The view's own link to this very folder, one git
                // ignored, stays; one to anywhere else is what the root had before.
                let whole = std::fs::read_link(self.at.join(rel));
                let whole = whole.is_ok_and(|to| to == self.top.join(rel));
                if here == Some(false) && !whole {
                    self.laid.remove(rel);
                    self.unlink(rel, out);
                }
                self.folder(&rel.join("x"), out);
            }
            // A folder that became a file goes with all that is in it, then the file is put there.
            (Some(false), Some(true)) => {
                self.emptied(rel, out);
                self.again(rel, out);
            }
            // A folder that went: its files are said one by one, and it goes with the last of them.
            (None, Some(true)) => {
                if std::fs::remove_dir(self.at.join(rel)).is_ok() {
                    out.push((self.at.join(rel), 3));
                }
            }
            _ => self.again(rel, out),
        }
    }

    /// Take the view's folder `rel` away, whatever is in it: each thing said, a folder after what it held. Its links are
    /// removed and never followed, and one above it is never passed ([`View::own`]).
    fn emptied(&mut self, rel: &Path, out: &mut Changes) {
        let at = self.at.join(rel);
        if !self.own(rel) || !real_dir(&at) {
            return;
        }
        for e in std::fs::read_dir(&at).into_iter().flatten().flatten() {
            let inner = rel.join(e.file_name());
            if e.file_type().is_ok_and(|t| t.is_dir()) {
                self.emptied(&inner, out);
            } else if std::fs::remove_file(e.path()).is_ok() {
                out.push((e.path(), 3));
            }
            self.laid.remove(&inner);
        }
        if std::fs::remove_dir(&at).is_ok() {
            out.push((at, 3));
        }
    }

    /// The client opened `uri`, or changed it: a file the view lacks is there from now on.
    pub fn opened(&mut self, uri: &str, text: &str) -> Changes {
        use std::io::Write;
        let mut out = Changes::new();
        let Some(rel) = self.rel(uri).filter(|r| !self.has(r)) else {
            return out;
        };
        if self.folder(&rel, &mut out).is_none() {
            return out;
        }
        let made = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(self.at.join(&rel))
            .and_then(|mut f| f.write_all(text.as_bytes()));
        if made.is_ok() {
            out.push((self.at.join(&rel), 1));
            self.gone.remove(&rel);
            self.laid.insert(rel);
        }
        out
    }

    /// The client closed `uri`: one that was there for it alone is not any more.
    pub fn closed(&mut self, uri: &str) -> Changes {
        let mut out = Changes::new();
        if let Some(rel) = self.rel(uri).filter(|r| self.laid.contains(r)) {
            self.laid.remove(&rel);
            self.again(&rel, &mut out);
        }
        out
    }

    /// The client says `uri` is gone, or is again as the root has it.
    pub fn gone(&mut self, uri: &str, gone: bool) -> Changes {
        let mut out = Changes::new();
        let Some(rel) = self.rel(uri) else { return out };
        if gone {
            self.laid.remove(&rel);
            self.unlink(&rel, &mut out);
            self.gone.insert(rel);
        } else if self.gone.remove(&rel) {
            self.again(&rel, &mut out);
        }
        out
    }

    /// The client left: the view is the root's again.
    pub fn reset(&mut self) -> Changes {
        let mut out = Changes::new();
        for rel in std::mem::take(&mut self.laid)
            .into_iter()
            .chain(std::mem::take(&mut self.gone))
        {
            self.again(&rel, &mut out);
        }
        out
    }
}

impl Drop for View {
    fn drop(&mut self) {
        if let Some(dir) = self.at.parent() {
            let _ = clear(dir);
        }
    }
}

/// Remove the view a broker that is no more left at `dir`; one a living broker has is left alone.
pub(crate) fn reclaim(dir: &Path) -> Result<()> {
    if !dir.exists() {
        return Ok(());
    }
    let _owned = Owned::take(dir)?;
    clear(dir)
}

/// Remove a view's folder: only one that is marked as one, or empty, and never through a link.
fn clear(dir: &Path) -> Result<()> {
    let Ok(m) = std::fs::symlink_metadata(dir) else {
        return Ok(());
    };
    let empty = || std::fs::read_dir(dir).is_ok_and(|mut d| d.next().is_none());
    if !m.is_dir() || !(dir.join(MARK).is_file() || empty()) {
        bail!("{} is there and is no view of a broker's", dir.display());
    }
    std::fs::remove_dir_all(dir).with_context(|| dir.display().to_string())
}

/// Whether a `node_modules` has a package that is a folder of the checkout `top`, outside any `node_modules`.
fn leads_back(nm: &Path, top: &Path) -> bool {
    let back = |p: &Path| {
        std::fs::symlink_metadata(p).is_ok_and(|m| m.is_symlink())
            && p.canonicalize().is_ok_and(|end| {
                end.strip_prefix(top)
                    .is_ok_and(|rel| !rel.components().any(|c| c.as_os_str() == "node_modules"))
            })
    };
    let each = |d: &Path| -> Vec<PathBuf> {
        let all = std::fs::read_dir(d).into_iter().flatten().flatten();
        all.map(|e| e.path()).collect()
    };
    each(nm).iter().any(|p| {
        let scope = p
            .file_name()
            .is_some_and(|n| n.to_string_lossy().starts_with('@'));
        back(p) || (scope && each(p).iter().any(|p| back(p)))
    })
}

/// Whether `p` is a folder, and no link to one.
fn real_dir(p: &Path) -> bool {
    std::fs::symlink_metadata(p).is_ok_and(|m| m.is_dir())
}

/// Whether the two paths are one file.
fn same_file(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    match (std::fs::symlink_metadata(a), std::fs::symlink_metadata(b)) {
        (Ok(a), Ok(b)) => (a.dev(), a.ino()) == (b.dev(), b.ino()),
        _ => false,
    }
}

/// Every folder and file of the checkout `top` that git does not ignore, by its path under it, each folder before what is
/// in it (`true` for a folder). A checkout inside it is left to its link.
fn listed(top: &Path) -> Vec<(PathBuf, bool)> {
    let mut w = ignore::WalkBuilder::new(top);
    w.hidden(false)
        .git_global(false)
        .require_git(false)
        .parents(false)
        .follow_links(false)
        .filter_entry(|e| {
            let inner = e.depth() > 0
                && e.file_type().is_some_and(|t| t.is_dir())
                && e.path().join(".git").exists();
            e.file_name() != ".git" && e.file_name() != "node_modules" && !inner
        });
    let mut out: Vec<(PathBuf, bool)> = w
        .build()
        .flatten()
        .take(MOST + 2)
        .filter_map(|e| {
            let rel = e.path().strip_prefix(top).ok()?.to_path_buf();
            let folder = e.file_type()?.is_dir();
            (!rel.as_os_str().is_empty()).then_some((rel, folder))
        })
        .collect();
    out.sort();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Rig {
        d: tempfile::TempDir,
        top: PathBuf,
    }

    fn rig(files: &[(&str, &str)]) -> Rig {
        let d = tempfile::tempdir().unwrap();
        let top = d.path().canonicalize().unwrap().join("top");
        std::fs::create_dir_all(top.join(".git")).unwrap();
        for (f, t) in files {
            write(&top, f, t);
        }
        Rig { d, top }
    }

    fn write(at: &Path, f: &str, t: &str) {
        let p = at.join(f);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, t).unwrap();
    }

    impl Rig {
        fn view(&self, modules: Option<&Path>) -> View {
            View::build(&self.top, &self.d.path().join("v"), modules).unwrap()
        }

        fn uri(&self, rel: &str) -> String {
            theseus_lsp::uri::from_path(&self.top.join(rel)).unwrap()
        }
    }

    fn read(v: &View, rel: &str) -> Option<String> {
        std::fs::read_to_string(v.at.join(rel)).ok()
    }

    fn said(v: &View, c: Changes) -> Vec<(String, u8)> {
        c.into_iter()
            .map(|(p, k)| (p.strip_prefix(&v.at).unwrap().display().to_string(), k))
            .collect()
    }

    /// The checkout's files are there as they are, what git ignores as links, and its `.git` not at all.
    #[test]
    fn a_view_has_the_checkouts_files_and_what_git_ignores() {
        let r = rig(&[
            (".gitignore", "gen/\n*.log\n"),
            ("pkg/a.py", "a = 1\n"),
            ("gen/g.py", "g = 1\n"),
            ("pkg/x.log", "x"),
            ("node_modules/zod/i.ts", "z"),
        ]);
        std::os::unix::fs::symlink("a.py", r.top.join("pkg/l.py")).unwrap();
        let v = r.view(None);
        assert_eq!(read(&v, "pkg/a.py").unwrap(), "a = 1\n");
        assert!(same_file(&r.top.join("pkg/a.py"), &v.at.join("pkg/a.py")));
        assert_eq!(read(&v, "gen/g.py").unwrap(), "g = 1\n");
        assert_eq!(read(&v, "pkg/x.log").unwrap(), "x");
        assert_eq!(read(&v, "node_modules/zod/i.ts").unwrap(), "z");
        assert_eq!(
            std::fs::read_link(v.at.join("pkg/l.py")).unwrap(),
            v.at.join("pkg/a.py"),
            "a link inside the checkout stays inside the view"
        );
        assert!(!v.at.join(".git").exists());
        let at = v.at.parent().unwrap().to_path_buf();
        drop(v);
        assert!(!at.exists(), "it goes with its broker");
        assert_eq!(
            std::fs::read_to_string(r.top.join("pkg/a.py")).unwrap(),
            "a = 1\n"
        );
    }

    /// A file only the client has is there while it is open, its folders with it, and one it says is gone is not; the
    /// root is untouched, and the client's end puts all of it back.
    #[test]
    fn a_file_is_there_or_gone_as_the_client_has_it() {
        let r = rig(&[("pkg/a.py", "a = 1\n"), ("pkg/util.py", "u = 1\n")]);
        let mut v = r.view(None);
        let c = v.opened(&r.uri("deep/er/x.py"), "z = 1\n");
        assert_eq!(
            said(&v, c),
            [
                ("deep".into(), 1),
                ("deep/er".into(), 1),
                ("deep/er/x.py".into(), 1)
            ],
            "each folder is said: ty looks for a module in no folder it was not told of"
        );
        assert_eq!(read(&v, "deep/er/x.py").unwrap(), "z = 1\n");
        assert!(
            v.opened(&r.uri("pkg/a.py"), "a = 2\n").is_empty(),
            "there already"
        );
        assert_eq!(
            read(&v, "pkg/a.py").unwrap(),
            "a = 1\n",
            "never written through"
        );

        // A module that became a package.
        let c = v.gone(&r.uri("pkg/util.py"), true);
        assert_eq!(said(&v, c), [("pkg/util.py".into(), 3)]);
        v.opened(&r.uri("pkg/util/__init__.py"), "");
        assert!(read(&v, "pkg/util.py").is_none() && read(&v, "pkg/util/__init__.py").is_some());
        assert_eq!(
            std::fs::read_to_string(r.top.join("pkg/util.py")).unwrap(),
            "u = 1\n"
        );
        assert!(!r.top.join("deep").exists() && !r.top.join("pkg/util").exists());

        let c = v.closed(&r.uri("pkg/util/__init__.py"));
        assert_eq!(
            said(&v, c),
            [("pkg/util/__init__.py".into(), 3), ("pkg/util".into(), 3)]
        );
        let c = v.reset();
        assert_eq!(
            said(&v, c),
            [
                ("deep/er/x.py".into(), 3),
                ("deep/er".into(), 3),
                ("deep".into(), 3),
                ("pkg/util.py".into(), 1)
            ]
        );
        assert_eq!(read(&v, "pkg/util.py").unwrap(), "u = 1\n");
    }

    /// The root's own changes come to the view, but not over what the client has laid.
    #[test]
    fn the_roots_changes_are_the_views() {
        let r = rig(&[
            ("a.py", "a = 1\n"),
            ("b.py", "b = 1\n"),
            ("c.py", "c = 1\n"),
        ]);
        let mut v = r.view(None);
        // Replaced, as git and most editors write.
        std::fs::remove_file(r.top.join("a.py")).unwrap();
        write(&r.top, "a.py", "a = 2\n");
        std::fs::remove_file(r.top.join("b.py")).unwrap();
        write(&r.top, "new/n.py", "n = 1\n");
        v.gone(&r.uri("c.py"), true);
        std::fs::remove_file(r.top.join("c.py")).unwrap();
        write(&r.top, "c.py", "c = 2\n");
        let paths: Vec<PathBuf> = ["a.py", "b.py", "c.py", "new", "new/n.py", ".git/x"]
            .iter()
            .map(|p| r.top.join(p))
            .collect();
        let c = v.changed(paths.iter().map(PathBuf::as_path));
        assert_eq!(
            said(&v, c),
            [
                ("a.py".into(), 2),
                ("b.py".into(), 3),
                ("new".into(), 1),
                ("new/n.py".into(), 1)
            ]
        );
        assert_eq!(read(&v, "a.py").unwrap(), "a = 2\n");
        assert_eq!(read(&v, "new/n.py").unwrap(), "n = 1\n");
        assert!(read(&v, "b.py").is_none() && read(&v, "c.py").is_none());
        v.gone(&r.uri("c.py"), false);
        assert_eq!(read(&v, "c.py").unwrap(), "c = 2\n");
        // Laid over, then the root gains it: the root's, and not removed at the close.
        v.opened(&r.uri("d.py"), "d = 1\n");
        write(&r.top, "d.py", "d = 2\n");
        v.changed([r.top.join("d.py").as_path()]);
        assert_eq!(read(&v, "d.py").unwrap(), "d = 2\n");
        assert!(v.closed(&r.uri("d.py")).is_empty());
    }

    /// A client's word of a file under a folder that took the place of a link, before the watch has said the folder: the
    /// link goes first, and what it led to is never touched (review r3, B1).
    #[test]
    fn a_change_under_a_link_that_became_a_folder_touches_nothing_it_led_to() {
        let r = rig(&[("a.py", "")]);
        let away = r.d.path().canonicalize().unwrap().join("away");
        write(&away, "nested/keep.py", "keep = 1\n");
        write(&away, "gone/keep.py", "keep = 2\n");
        std::os::unix::fs::symlink(&away, r.top.join("pkg")).unwrap();
        let kept = || {
            [("nested", "keep = 1\n"), ("gone", "keep = 2\n")]
                .iter()
                .all(|(d, t)| std::fs::read_to_string(away.join(d).join("keep.py")).unwrap() == *t)
        };
        // While the link stands, a word of a file past it changes nothing.
        let mut v = r.view(None);
        assert!(v.changed([r.top.join("pkg/nested").as_path()]).is_empty() && kept());
        assert!(v.gone(&r.uri("pkg/nested/keep.py"), true).is_empty() && kept());
        v.reset();
        std::fs::remove_file(r.top.join("pkg")).unwrap();
        write(&r.top, "pkg/nested", "a file now\n");
        // `nested` was a folder there, and `gone` is nowhere now.
        let paths = ["pkg/nested", "pkg/gone"].map(|p| r.top.join(p));
        v.changed(paths.iter().map(PathBuf::as_path));
        assert!(kept(), "nothing outside the view is removed");
        assert_eq!(read(&v, "pkg/nested").unwrap(), "a file now\n");
        assert!(!v.at.join("pkg/gone").exists());
    }

    /// Nothing is written in a folder that is a link to the root's own, nor outside the checkout, nor in its `.git`.
    #[test]
    fn nothing_is_written_outside_the_view() {
        let r = rig(&[(".gitignore", "gen/\n"), ("gen/g.py", "g = 1\n")]);
        let mut v = r.view(None);
        assert!(v.opened(&r.uri("gen/new.py"), "x\n").is_empty());
        assert!(!r.top.join("gen/new.py").exists());
        assert!(v.gone(&r.uri("gen/g.py"), true).is_empty());
        assert!(r.top.join("gen/g.py").exists());
        assert!(v.opened(&r.uri(".git/hooks/x"), "x\n").is_empty());
        let out = r.d.path().canonicalize().unwrap().join("out.py");
        let uri = theseus_lsp::uri::from_path(&out).unwrap();
        assert!(v.opened(&uri, "x\n").is_empty() && !out.exists());
    }

    /// A folder that is no view is never removed.
    #[test]
    fn only_a_view_is_ever_removed() {
        let r = rig(&[("a.py", "")]);
        let own = r.d.path().join("own");
        write(&own, "keep.txt", "mine");
        assert!(View::build(&r.top, &own, None).is_err());
        assert!(own.join("keep.txt").exists());
        let link = r.d.path().join("l");
        std::os::unix::fs::symlink(&own, &link).unwrap();
        assert!(View::build(&r.top, &link, None).is_err());
        // What a dead broker left is made anew.
        let left = r.d.path().join("v");
        write(&left, MARK, "");
        write(&left, "tree/old.py", "");
        let v = r.view(None);
        assert_eq!(read(&v, "a.py").unwrap(), "");
        assert!(read(&v, "old.py").is_none());
        // A living one's is not another's to take.
        let e = View::build(&r.top, &left, None).unwrap_err();
        assert!(
            format!("{e:#}").contains("another broker has the view"),
            "{e:#}"
        );
        assert!(reclaim(&left).is_err() && read(&v, "a.py").is_some());
        drop(v);
        assert!(!left.exists() && reclaim(&left).is_ok());
        r.view(None);
    }

    /// A file, a folder and a link take each other's place, in the order the watch says them.
    #[test]
    fn a_file_a_folder_and_a_link_take_each_others_place() {
        let r = rig(&[
            (".gitignore", "gen/\n"),
            ("pkg", "x"),
            ("conf.json/a.json", "{}"),
            ("conf.json/in/b.json", "{}"),
            ("gen/g.py", "g = 1\n"),
        ]);
        let away = r.d.path().canonicalize().unwrap().join("away");
        write(&away, "__init__.py", "old = 1\n");
        std::os::unix::fs::symlink(&away, r.top.join("lib")).unwrap();
        let mut v = r.view(None);
        assert_eq!(read(&v, "lib/__init__.py").unwrap(), "old = 1\n");
        for f in ["pkg", "lib"] {
            std::fs::remove_file(r.top.join(f)).unwrap();
        }
        write(&r.top, "pkg/__init__.py", "value = 1\n");
        write(&r.top, "lib/__init__.py", "new = 1\n");
        std::fs::remove_dir_all(r.top.join("conf.json")).unwrap();
        write(&r.top, "conf.json", "[]");
        let paths = [
            "conf.json",
            "gen",
            "lib",
            "lib/__init__.py",
            "pkg",
            "pkg/__init__.py",
            "conf.json/in/b.json",
            "conf.json/in",
            "conf.json/a.json",
        ]
        .map(|p| r.top.join(p));
        let c = v.changed(paths.iter().map(PathBuf::as_path));
        assert_eq!(read(&v, "pkg/__init__.py").unwrap(), "value = 1\n");
        assert_eq!(read(&v, "lib/__init__.py").unwrap(), "new = 1\n");
        assert_eq!(
            std::fs::read_to_string(away.join("__init__.py")).unwrap(),
            "old = 1\n",
            "where the link led is untouched"
        );
        assert_eq!(read(&v, "conf.json").unwrap(), "[]");
        assert_eq!(
            std::fs::read_link(v.at.join("gen")).unwrap(),
            r.top.join("gen"),
            "what git ignores stays the root's own folder"
        );
        let said = said(&v, c);
        for (p, kind) in [
            ("pkg", 3),
            ("pkg", 1),
            ("pkg/__init__.py", 1),
            ("lib", 3),
            ("lib/__init__.py", 1),
            ("conf.json/in/b.json", 3),
            ("conf.json", 3),
            ("conf.json", 1),
        ] {
            assert!(said.contains(&(p.into(), kind)), "{p} {kind}: {said:?}");
        }
        let once: BTreeSet<&(String, u8)> = said.iter().collect();
        assert_eq!(once.len(), said.len(), "each once: {said:?}");
    }

    /// A worktree's `node_modules`: the main checkout's packages, its own workspace's from the worktree.
    #[test]
    fn the_main_checkouts_packages_are_linked_and_the_workspaces_own_are_the_views() {
        let r = rig(&[
            ("package.json", "{}"),
            ("packages/a/i.ts", "mine\n"),
            ("packages/b/package.json", "{}"),
        ]);
        let main = r.d.path().canonicalize().unwrap().join("main");
        for (f, t) in [
            ("packages/a/i.ts", "main's\n"),
            ("packages/old/i.ts", "old\n"),
            ("node_modules/zod/i.ts", "zod\n"),
            ("node_modules/@x/y/i.ts", "y\n"),
            ("packages/b/node_modules/own/i.ts", "own\n"),
        ] {
            write(&main, f, t);
        }
        std::fs::create_dir_all(main.join("node_modules/@m")).unwrap();
        for p in ["a", "old"] {
            let to = main.join(format!("node_modules/@m/{p}"));
            std::os::unix::fs::symlink(format!("../../packages/{p}"), to).unwrap();
        }
        let v = r.view(Some(&main));
        assert_eq!(read(&v, "node_modules/zod/i.ts").unwrap(), "zod\n");
        assert_eq!(read(&v, "node_modules/@x/y/i.ts").unwrap(), "y\n");
        assert_eq!(read(&v, "node_modules/@m/a/i.ts").unwrap(), "mine\n");
        assert!(
            read(&v, "node_modules/@m/old/i.ts").is_none(),
            "not in this checkout"
        );
        assert_eq!(
            read(&v, "packages/b/node_modules/own/i.ts").unwrap(),
            "own\n"
        );
        drop(v);
        // The main checkout's own view: the same, and no path of its own package leads out.
        std::fs::create_dir_all(main.join(".git")).unwrap();
        let v = View::build(&main, &r.d.path().join("v"), None).unwrap();
        let end = v.at.join("node_modules/@m/a").canonicalize().unwrap();
        assert_eq!(end, v.at.join("packages/a"));
        assert!(!v
            .at
            .join("packages/b/node_modules")
            .canonicalize()
            .unwrap()
            .starts_with(&v.at));
    }

    #[test]
    fn the_paths_are_turned_both_ways_and_a_text_is_not() {
        let n = Names::new(Path::new("/w/a b"), Path::new("/c/v/tree")).unwrap();
        let mut m = serde_json::json!({ "textDocument": { "uri": "file:///w/a%20b/x.py", "text": "/w/a b/x" },
            "data": ["/w/a b", "/w/a bc/x", "file:///w/other"] });
        n.theirs(&mut m);
        assert_eq!(
            m,
            serde_json::json!({ "textDocument": { "uri": "file:///c/v/tree/x.py", "text": "/w/a b/x" },
                "data": ["/c/v/tree", "/w/a bc/x", "file:///w/other"] })
        );
        let body =
            br#"{"uri":"file:///c/v/tree/x.py","message":"File '/c/v/tree/x.py' is not a module"}"#;
        assert_eq!(
            String::from_utf8(n.ours(body.to_vec())).unwrap(),
            r#"{"uri":"file:///w/a%20b/x.py","message":"File '/w/a b/x.py' is not a module"}"#
        );
        assert!(Names::new(Path::new("/w"), Path::new("/c/v w")).is_err());
    }
}

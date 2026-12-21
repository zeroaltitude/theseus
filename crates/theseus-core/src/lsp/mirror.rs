//! One warm server answers for other checkouts of the repository it serves (issue 143): a self task's tree, or the
//! owner's working checkout, is mostly the same files as the served one.
//!
//! The rule, for a read-only question about a file under a mirror:
//!
//! 1. The file must be **byte-identical** in the two checkouts. It is then asked about at its path under the served
//!    root. If it differs, one line says so and the server is not asked: it knows another text.
//! 2. **Nothing of a mirror reaches the server**: no path, no text, no open, change or save. What it is asked about is
//!    its own checkout, which it reads itself.
//! 3. Each file the answer names is mapped back to the mirror **only if it is byte-identical there** too. The others
//!    are counted and named apart, as changed in this checkout ([`Asked::apart`]), for a grep. A file outside the served
//!    root (a library's) is the same for both, and is left as it is.
//! 4. The session's read rule (`readable`) is applied to the mapped path, as to every file a server names.
//!
//! **Paths.** A checkout is known by its resolved root. A path is in it only as it resolves, and a relative path is
//! carried across only when it is made of plain names and lands, resolved, exactly where it says: a `..`, or a link on
//! either side that leads anywhere else, is refused, so no answer about one file can come back as another's.
//!
//! What a mirror cannot know: a use written only in this checkout is not in the served one, so every mirrored answer
//! says where it came from.

use std::collections::{BTreeMap, HashMap};
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};

use theseus_lsp::types::Location;
use theseus_tools::paths::canonical_best_effort;

use super::readable::{Readable, MAX_FILE_BYTES};
use super::{lock, Board, Entry, Live};

/// The most changed files an answer names.
const NAMED: usize = 8;

/// A `mirrors` entry: a checkout's root, or a pattern of them, where `*` stands for any part of one name
/// (`~/.theseus/self/trees/*`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Pattern(PathBuf);

impl Pattern {
    pub(super) fn new(p: &str) -> Self {
        let p = crate::config::expand(p);
        // The part with no `*` is resolved, as the paths it is compared with are.
        let mut plain = PathBuf::new();
        let mut rest = Vec::new();
        for c in p.components() {
            match rest.is_empty() && !has_star(c) {
                true => plain.push(c),
                false => rest.push(c),
            }
        }
        let mut out = canonical_best_effort(&plain);
        out.extend(rest);
        Self(out)
    }

    /// The checkout this names that holds `at` (resolved), if one does.
    pub(super) fn root_of(&self, at: &Path) -> Option<PathBuf> {
        let mut names = at.components();
        let mut root = PathBuf::new();
        for want in self.0.components() {
            let got = names.next()?;
            let (w, g) = (want.as_os_str().to_str()?, got.as_os_str().to_str()?);
            if !fits(w, g) {
                return None;
            }
            root.push(got);
        }
        // A pattern names directories: the file is below one.
        names.next()?;
        Some(root)
    }
}

fn has_star(c: Component<'_>) -> bool {
    c.as_os_str().to_string_lossy().contains('*')
}

/// Whether `name` fits `want`, in which each `*` is any run of characters.
fn fits(want: &str, name: &str) -> bool {
    let mut parts = want.split('*');
    let first = parts.next().unwrap_or("");
    let Some(mut rest) = name.strip_prefix(first) else {
        return false;
    };
    let parts: Vec<&str> = parts.collect();
    let Some((last, middle)) = parts.split_last() else {
        return rest.is_empty();
    };
    for m in middle {
        match rest.find(m) {
            Some(i) => rest = &rest[i + m.len()..],
            None => return false,
        }
    }
    rest.ends_with(last)
}

/// A file as a call names it, and as the server that answers for it knows it.
pub(crate) struct Asked {
    /// The file the call named: what an answer shows.
    pub(super) path: PathBuf,
    /// The same file under the served root: what the server is asked about.
    pub(super) ask: PathBuf,
    pub(super) live: Arc<Live>,
    pub(super) view: View,
}

/// How the server's paths are shown: as they are, or as another checkout's.
#[derive(Clone)]
pub(super) enum View {
    Own,
    Mirror(Arc<Mirror>),
}

/// One call's look at a mirror: the two roots, and what it has compared.
pub(super) struct Mirror {
    /// The served root, resolved.
    root: PathBuf,
    /// The mirror's, resolved.
    here: PathBuf,
    /// Each relative path compared so far: whether the two files are the same.
    same: Mutex<HashMap<PathBuf, bool>>,
    /// The files an answer named that are not the same here, by relative path, with how many times.
    apart: Mutex<BTreeMap<PathBuf, usize>>,
}

/// `rel` under `root`, when it is made of plain names and is there exactly as written: no `..`, no link on the way.
fn exactly(root: &Path, rel: &Path) -> Option<PathBuf> {
    let plain = rel.components().all(|c| matches!(c, Component::Normal(_)));
    let p = root.join(rel);
    (plain && !rel.as_os_str().is_empty() && p.canonicalize().ok()? == p).then_some(p)
}

/// A regular file's bytes, at most the read rule's bound, never through a link.
fn bytes(p: &Path) -> Option<Vec<u8>> {
    let f = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(p)
        .ok()?;
    let m = f.metadata().ok()?;
    if !m.is_file() || m.len() > MAX_FILE_BYTES {
        return None;
    }
    let mut out = Vec::new();
    f.take(MAX_FILE_BYTES + 1).read_to_end(&mut out).ok()?;
    (out.len() as u64 <= MAX_FILE_BYTES).then_some(out)
}

impl Mirror {
    fn new(root: &Path, here: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
            here: here.to_path_buf(),
            same: Mutex::default(),
            apart: Mutex::default(),
        }
    }

    /// Whether `rel` is the same file, byte for byte, in the two checkouts. Compared once a call. Blocking.
    fn same(&self, rel: &Path) -> bool {
        if let Some(s) = lock(&self.same).get(rel) {
            return *s;
        }
        let read = |root: &Path| exactly(root, rel).and_then(|p| bytes(&p));
        let s = match (read(&self.root), read(&self.here)) {
            (Some(a), Some(b)) => a == b,
            _ => false,
        };
        lock(&self.same).insert(rel.to_path_buf(), s);
        s
    }

    /// The served root's file at `p` as this checkout's, when the two are the same. A file outside the served root is
    /// left as it is. `Err` is a file that is not the same here, or a path that escapes.
    fn here(&self, p: &Path) -> Result<PathBuf, PathBuf> {
        let Ok(rel) = p.strip_prefix(&self.root) else {
            // Outside by its words is not enough: a `..` or a link back into the served root is no library file.
            return match canonical_best_effort(p).starts_with(&self.root) {
                true => Err(p.to_path_buf()),
                false => Ok(p.to_path_buf()),
            };
        };
        match self.same(rel) {
            true => Ok(self.here.join(rel)),
            false => Err(rel.to_path_buf()),
        }
    }

    fn note(&self, rel: PathBuf) {
        *lock(&self.apart).entry(rel).or_default() += 1;
    }
}

fn path_of(uri: &str) -> PathBuf {
    theseus_lsp::uri::to_path(uri).unwrap_or_else(|| PathBuf::from(uri))
}

impl View {
    /// The server's `paths` as this checkout's, off the runtime's workers: none for one that is not the same here,
    /// which is counted apart.
    pub(super) async fn paths(&self, paths: Vec<PathBuf>) -> Vec<Option<PathBuf>> {
        let View::Mirror(m) = self else {
            return paths.into_iter().map(Some).collect();
        };
        let (m, n) = (m.clone(), paths.len());
        tokio::task::spawn_blocking(move || {
            paths
                .into_iter()
                .map(|p| m.here(&p).map_err(|rel| m.note(rel)).ok())
                .collect()
        })
        .await
        .unwrap_or_else(|_| vec![None; n])
    }

    /// The server's locations as this checkout's, those not the same here left out and counted apart.
    pub(super) async fn locations(&self, locs: Vec<Location>) -> Vec<Location> {
        if matches!(self, View::Own) {
            return locs;
        }
        let paths = self
            .paths(locs.iter().map(|l| path_of(&l.uri)).collect())
            .await;
        locs.into_iter()
            .zip(paths)
            .filter_map(|(mut l, p)| {
                l.uri = theseus_lsp::uri::from_path(&p?)?;
                Some(l)
            })
            .collect()
    }

    /// The path the server knows this checkout's `p` by, when it is the same file there; none when it is not, or when
    /// `p` is not of this checkout. Blocking only for a mirror's first look at a file.
    pub(super) async fn theirs(&self, p: &Path) -> Option<PathBuf> {
        let View::Mirror(m) = self else {
            return Some(p.to_path_buf());
        };
        let rel = p.strip_prefix(&m.here).ok()?.to_path_buf();
        let m = m.clone();
        tokio::task::spawn_blocking(move || m.same(&rel).then(|| m.root.join(&rel)))
            .await
            .ok()
            .flatten()
    }

    /// This checkout's root: where a text search of it runs.
    pub(super) fn root<'a>(&'a self, live: &'a Live) -> &'a Path {
        match self {
            View::Own => live.root(),
            View::Mirror(m) => &m.here,
        }
    }

    /// Where a mirrored answer came from, and the files it named that are not the same here, by count and path: only
    /// the names this session may read, the others counted. Nothing for a file of the served root.
    fn apart(&self, live: &Live, reader: &Readable) -> String {
        let View::Mirror(m) = self else {
            return String::new();
        };
        let mut out = format!(
            "[from {} on {}, where this file is the same; code written only in this checkout is not in it: fs_grep \
             finds that]",
            live.server(),
            m.root.display()
        );
        let apart = lock(&m.apart);
        if apart.is_empty() {
            return out;
        }
        let results: usize = apart.values().sum();
        let (named, hidden): (Vec<_>, Vec<_>) = apart
            .iter()
            .map(|(rel, n)| (m.here.join(rel), n))
            .partition(|(p, _)| reader.may_name(p));
        let mut names: Vec<String> = named
            .iter()
            .take(NAMED)
            .map(|(p, n)| format!("{} ({n})", p.display()))
            .collect();
        let more = named.len().saturating_sub(NAMED);
        if more > 0 {
            names.push(format!("{more} more files"));
        }
        if !hidden.is_empty() {
            names.push(
                super::readable::left_out(hidden.len())
                    .trim_end_matches('.')
                    .into(),
            );
        }
        out.push_str(&format!(
            "\n[changed in this checkout, so not from the server: {} in {}: {}. fs_grep these]",
            crate::narrative::count(results as u64, "result", "results"),
            crate::narrative::count(apart.len() as u64, "file", "files"),
            names.join(", ")
        ));
        out
    }

    /// A result's meta says that a mirror's answer is one, with the results left apart.
    pub(super) fn marked(&self, meta: &mut serde_json::Value) {
        if let View::Mirror(m) = self {
            let apart: usize = lock(&m.apart).values().sum();
            meta["mirror"] = serde_json::json!({"of": m.root, "apart": apart});
        }
    }
}

impl Asked {
    /// An answer about it as it is shown: with [`View::apart`]'s lines, for a mirror's; refused when the served
    /// checkout moved to another text of the file while the server answered.
    pub(super) async fn answer(&self, text: String, reader: &Readable) -> Result<String, String> {
        let View::Mirror(m) = &self.view else {
            return Ok(text);
        };
        let (m, theirs, ours) = (m.clone(), self.ask.clone(), self.path.clone());
        let still = tokio::task::spawn_blocking(move || {
            let rel = theirs.strip_prefix(&m.root).ok()?;
            Some(exactly(&m.root, rel).and_then(|p| bytes(&p))? == bytes(&ours)?)
        });
        if still.await.ok().flatten() != Some(true) {
            return Err(format!(
                "{} changed in one of its two checkouts while {} answered: ask again",
                self.path.display(),
                self.live.server()
            ));
        }
        let apart = self.view.apart(&self.live, reader);
        Ok(format!("{}\n{apart}", text.trim_end()))
    }
}

/// A file a server would be asked about, before any is connected to.
pub(super) struct Known {
    entry: Arc<Entry>,
    path: PathBuf,
    ask: PathBuf,
    view: View,
}

impl Board {
    /// The file `path` as the server that serves it knows it, for a read-only question; or, in one line, why it has
    /// nothing to say of it: no entry serves it, or it is a mirror's and not the same file as the served one.
    pub(super) async fn known(&self, path: &Path) -> Result<Known, String> {
        let s = self.serves(path)?;
        let Some(here) = &s.mirror else {
            return Ok(Known {
                entry: s.entry,
                path: path.to_path_buf(),
                ask: path.to_path_buf(),
                view: View::Own,
            });
        };
        let m = Arc::new(Mirror::new(&s.root, here));
        // Shown as it resolves, as every other path of an answer is.
        let (at, of) = (canonical_best_effort(path), m.clone());
        let found = tokio::task::spawn_blocking(move || {
            let rel = at.strip_prefix(&of.here).ok()?;
            let ask = of.same(rel).then(|| of.root.join(rel))?;
            Some((at, ask))
        });
        match found.await.map_err(|e| e.to_string())? {
            Some((path, ask)) => Ok(Known {
                entry: s.entry,
                path,
                ask,
                view: View::Mirror(m),
            }),
            None => Err(format!(
                "{} is not the same file as in {}, which {} serves, so its server has nothing to say of it: use \
                 fs_read and fs_grep here",
                path.display(),
                s.root.display(),
                s.entry.name
            )),
        }
    }

    /// [`Board::known`]'s file with its server connected to.
    pub(super) async fn reached(self: &Arc<Self>, k: Known) -> Result<Asked, String> {
        Ok(Asked {
            live: self.live(&k.entry).await?,
            path: k.path,
            ask: k.ask,
            view: k.view,
        })
    }

    /// The file `path` for a read-only question: its server connected to, and the file as that server knows it.
    pub(super) async fn asked(self: &Arc<Self>, path: &Path) -> Result<Asked, String> {
        let k = self.known(path).await?;
        self.reached(k).await
    }

    /// The file `path` for a call that needs the server to know this very checkout (diagnostics, a rename): under a
    /// served root, or refused in one line.
    pub(super) fn at_root(&self, path: &Path, what: &str) -> Result<(), String> {
        let s = self.serves(path)?;
        match s.mirror {
            None => Ok(()),
            Some(_) => Err(format!(
                "{} is in another checkout of what {} serves ({}): it answers questions about code that is the same \
                 in both, and has {what} only for its own",
                path.display(),
                s.entry.name,
                s.root.display()
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pattern_names_the_checkouts_its_stars_stand_for() {
        let p = Pattern::new("/nowhere/trees/*");
        let at = |s: &str| p.root_of(Path::new(s));
        assert_eq!(
            at("/nowhere/trees/one/src/a.rs"),
            Some("/nowhere/trees/one".into())
        );
        assert_eq!(at("/nowhere/trees/one"), None, "the root itself is no file");
        assert_eq!(at("/nowhere/other/one/a.rs"), None);
        let q = Pattern::new("/nowhere/tree-*-x/repo");
        assert_eq!(
            q.root_of(Path::new("/nowhere/tree-7-x/repo/a.rs")),
            Some("/nowhere/tree-7-x/repo".into())
        );
        assert_eq!(q.root_of(Path::new("/nowhere/tree-7/repo/a.rs")), None);
        for (want, name, ok) in [
            ("*", "any", true),
            ("a*b*c", "a-b-b-c", true),
            ("a*b*c", "acb", false),
            ("ab*ba", "aba", false),
            ("plain", "plain", true),
            ("plain", "plainer", false),
        ] {
            assert_eq!(fits(want, name), ok, "{want} {name}");
        }
    }

    /// The same file is mapped both ways; a changed, missing, oversized or linked one is not, nor any path with a `..`.
    #[test]
    fn only_the_same_file_at_the_same_plain_path_is_mapped() {
        let d = tempfile::tempdir().unwrap();
        let base = d.path().canonicalize().unwrap();
        let (root, here, out) = (base.join("served"), base.join("mine"), base.join("out"));
        for r in [&root, &here, &out] {
            std::fs::create_dir_all(r.join("src")).unwrap();
        }
        let both = |rel: &str, a: &str, b: &str| {
            std::fs::write(root.join(rel), a).unwrap();
            std::fs::write(here.join(rel), b).unwrap();
        };
        both("src/same.rs", "fn a() {}\n", "fn a() {}\n");
        both("src/changed.rs", "fn a() {}\n", "fn a() { }\n");
        std::fs::write(root.join("src/gone.rs"), "x\n").unwrap();
        // The same bytes, reached through a link that leads out of the mirror, and out of the root.
        std::fs::write(out.join("k.rs"), "key\n").unwrap();
        std::fs::write(root.join("src/link.rs"), "key\n").unwrap();
        std::os::unix::fs::symlink(out.join("k.rs"), here.join("src/link.rs")).unwrap();
        std::fs::write(here.join("src/knil.rs"), "key\n").unwrap();
        std::os::unix::fs::symlink(out.join("k.rs"), root.join("src/knil.rs")).unwrap();
        // A whole directory that is a link.
        std::fs::write(out.join("src/in.rs"), "in\n").unwrap();
        std::fs::create_dir_all(root.join("dir")).unwrap();
        std::fs::write(root.join("dir/in.rs"), "in\n").unwrap();
        std::os::unix::fs::symlink(out.join("src"), here.join("dir")).unwrap();
        let m = Mirror::new(&root, &here);
        assert_eq!(
            m.here(&root.join("src/same.rs")),
            Ok(here.join("src/same.rs"))
        );
        for rel in [
            "src/changed.rs",
            "src/gone.rs",
            "src/link.rs",
            "src/knil.rs",
            "dir/in.rs",
            "src/../src/same.rs",
            "../out/k.rs",
        ] {
            assert!(m.here(&root.join(rel)).is_err(), "{rel}");
        }
        // Outside the served root: the same for both checkouts, unless its words only seem outside.
        assert_eq!(m.here(&out.join("k.rs")), Ok(out.join("k.rs")));
        assert!(m.here(&out.join("../served/src/same.rs")).is_err());
        assert!(!m.same(Path::new("")));
    }
}

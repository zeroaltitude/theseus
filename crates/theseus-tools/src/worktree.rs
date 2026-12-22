//! A checkout's files as git names their contents (issue 144): a language server that serves one checkout of a
//! repository answers for another only once Theseus knows which files differ between the two. Native, through
//! gitoxide, as `git.status` reads: no git binary, no repository config that can run a program (`git` itself reads
//! `core.fsmonitor` and filters, which can), no lock taken, nothing written.
//!
//! - [`checkout_of`]: the working tree that holds a path (the nearest directory above it with a `.git`).
//! - [`first_commit`] and [`holds`]: a checkout is of the served repository when its object store holds the served
//!   checkout's first commit (the parentless one HEAD's history begins with). Worktrees share one store, a clone or a
//!   self build's tree copies it, whatever their remotes are called or spelled; an unrelated repository never holds
//!   that commit.
//! - [`ids`]: every file of a working tree that a caller keeps, by its blob id: tracked ones from the index where the
//!   stat git recorded still holds (git's own shortcut, and an entry written before the index was), hashed from their
//!   bytes where it does not; untracked ones that no ignore file names, hashed, through a cache keyed by the file's
//!   stat ([`Hashes`]). Two checkouts' lists, compared path by path, are the files that differ ([`differ`]).
//!
//! Bounded: a walk stops at its time and entry limits and says so ([`Ids::cut`]); a file over [`HASH_MAX`], or one
//! that cannot be read, is [`Id::Unread`], which is never the same as anything.
//!
//! **Only plain paths** ([`plain`]): an index is a file anyone who can write the tree can write, and gitoxide does not
//! check its entries' paths. An entry that is not made of plain names (a `..`, an absolute path, an empty or `.git`
//! component) is never read or listed: it is counted in [`Ids::refused`].

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// The largest file whose bytes are hashed: `git.status`'s.
pub const HASH_MAX: u64 = 4 * 1024 * 1024;

/// A commit, by its id: what [`first_commit`] finds and [`holds`] looks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Commit(gix::ObjectId);

/// A file's contents as git names them: its blob id, in hex.
pub fn blob_hex(data: &[u8]) -> Option<String> {
    blob_id(data).map(|i| i.to_string())
}

/// What a file of a working tree is, by its contents.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Id {
    /// A regular file's blob.
    File(gix::ObjectId),
    /// A symbolic link's blob (its target's name).
    Link(gix::ObjectId),
    /// Too large, or unreadable: never the same as anything.
    Unread,
}

/// A working tree's files ([`ids`]).
#[derive(Debug, Default)]
pub struct Ids {
    /// Each kept file, by its path in the tree (`/` separators).
    pub of: BTreeMap<String, Id>,
    /// What a limit left undone, in words; none when every file was looked at.
    pub cut: Option<String>,
    /// Entries whose paths are not plain names ([`plain`]): never read.
    pub refused: usize,
}

/// Whether `rel`, a path in a working tree, is made of plain names: no `..` or `.`, not absolute, no empty component,
/// and none named `.git`.
pub fn plain(rel: &str) -> bool {
    !rel.is_empty()
        && !rel.starts_with('/')
        && rel.split('/').all(|c| {
            !c.is_empty()
                && c != "."
                && c != ".."
                && !c.eq_ignore_ascii_case(".git")
                && !c.contains('\0')
        })
}

/// How a file differs between two working trees ([`differ`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    /// In both, not the same.
    Modified,
    /// Only in the second.
    Added,
    /// Only in the first.
    Deleted,
    /// In both, and one of the two could not be read or is a link: not known to be the same.
    Unknown,
}

/// What bounds one listing.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Time the check of tracked files may take, and the walk for untracked ones, each.
    pub scan: Duration,
    /// Entries the walk for untracked files looks at.
    pub walk: u64,
}

/// A file's stat, as a hash of it is kept against.
type Stamp = (u64, i64, i64, i64, i64, u64);

fn stamp(m: &fs::Metadata) -> Stamp {
    (
        m.len(),
        m.mtime(),
        m.mtime_nsec(),
        m.ctime(),
        m.ctime_nsec(),
        m.ino(),
    )
}

/// The hashes of files whose stat git could not vouch for, kept by path and stat: a file is hashed again only once
/// it changed. Bounded: past [`Hashes::MOST`] it starts over.
#[derive(Debug, Default)]
pub struct Hashes(HashMap<PathBuf, (Stamp, gix::ObjectId)>);

impl Hashes {
    pub const MOST: usize = 100_000;

    /// `path`'s blob id, from the cache while its stat is the one it was hashed at.
    fn of(&mut self, path: &Path, m: &fs::Metadata) -> Option<gix::ObjectId> {
        let st = stamp(m);
        if let Some((was, id)) = self.0.get(path) {
            if *was == st {
                return Some(*id);
            }
        }
        if m.len() > HASH_MAX {
            return None;
        }
        let data = crate::fs::read_regular(path, HASH_MAX, false).ok()?;
        let id = blob_id(&data)?;
        if self.0.len() >= Self::MOST {
            self.0.clear();
        }
        self.0.insert(path.to_path_buf(), (st, id));
        Some(id)
    }

    /// How many hashes are kept.
    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

fn blob_id(data: &[u8]) -> Option<gix::ObjectId> {
    gix::objs::compute_hash(gix::hash::Kind::Sha1, gix::objs::Kind::Blob, data).ok()
}

/// The working tree that holds `path`: the nearest directory at or above it with a `.git` (a directory, or a
/// worktree's file). `path` is taken as it is given; resolve it first.
pub fn checkout_of(path: &Path) -> Option<PathBuf> {
    path.ancestors()
        .find(|d| fs::symlink_metadata(d.join(".git")).is_ok_and(|m| m.is_dir() || m.is_file()))
        .map(Path::to_path_buf)
}

fn open(wd: &Path) -> Result<gix::Repository, String> {
    gix::open(wd).map_err(|e| format!("{} does not open as a git working tree: {e}", wd.display()))
}

/// The first commit of the history of `wd`'s HEAD: its parentless commit (the oldest, when merges joined more than
/// one). The walk stops after `most` commits; none past that, or for a tree with no commit.
pub fn first_commit(wd: &Path, most: usize) -> Option<Commit> {
    let repo = open(wd).ok()?;
    let head = repo.head_id().ok()?.detach();
    let walk = repo.rev_walk([head]).all().ok()?;
    let mut first: Option<(gix::ObjectId, i64)> = None;
    for (n, info) in walk.enumerate() {
        if n >= most {
            return None;
        }
        let info = info.ok()?;
        if info.parent_ids.is_empty() {
            let when = info
                .object()
                .ok()
                .and_then(|c| c.time().ok())
                .map_or(i64::MAX, |t| t.seconds);
            if first.is_none_or(|(_, w)| when < w) {
                first = Some((info.id, when));
            }
        }
    }
    first.map(|(id, _)| Commit(id))
}

/// Whether the object store of the repository whose working tree is `wd` holds the commit `id`.
pub fn holds(wd: &Path, id: Commit) -> bool {
    open(wd).is_ok_and(|r| {
        r.find_object(id.0)
            .is_ok_and(|o| o.kind == gix::object::Kind::Commit)
    })
}

/// Whether the commit checked out in the working tree `wd` holds a file or a folder at one of `rels` (paths in the tree):
/// what was there before an uncommitted change took it away. False for a tree with no commit.
pub fn committed(wd: &Path, rels: &[PathBuf]) -> bool {
    let Ok(repo) = open(wd) else { return false };
    let Ok(tree) = repo.head_tree() else {
        return false;
    };
    rels.iter()
        .any(|p| tree.lookup_entry_by_path(p).is_ok_and(|e| e.is_some()))
}

/// Every file of the working tree `wd` whose path `keep` takes, by its contents (the module's rule). The served
/// checkout's and another's, listed so, compare path by path.
pub fn ids(
    wd: &Path,
    keep: &dyn Fn(&str) -> bool,
    lim: Limits,
    hashes: &mut Hashes,
) -> Result<Ids, String> {
    let repo = open(wd)?;
    let index = repo
        .index_or_empty()
        .map_err(|e| format!("the index of {} cannot be read: {e}", wd.display()))?;
    let written = fs::metadata(repo.index_path())
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(u32::MAX, |d| d.as_secs() as u32);
    let mut out = Ids::default();
    let mut tracked = std::collections::HashSet::new();
    let started = Instant::now();
    let mut real_dirs = HashMap::new();
    for (n, e) in index.entries().iter().enumerate() {
        if n.is_multiple_of(64) && started.elapsed() >= lim.scan {
            out.cut = Some(format!(
                "the check of tracked files stopped at its limit of {} ms",
                lim.scan.as_millis()
            ));
            break;
        }
        let Ok(path) = std::str::from_utf8(e.path(&index)) else {
            continue;
        };
        if !plain(path) {
            out.refused += 1;
            continue;
        }
        tracked.insert(path.to_string());
        if e.stage_raw() != 0
            || e.mode.is_submodule()
            || e.flags.contains(gix::index::entry::Flags::SKIP_WORKTREE)
            || !keep(path)
        {
            continue;
        }
        if let Some(id) = tracked_id(wd, path, e, written, &mut real_dirs, hashes) {
            out.of.insert(path.to_string(), id);
        }
    }
    untracked(wd, keep, &tracked, lim, hashes, &mut out);
    Ok(out)
}

/// A tracked file's id: the index's when git's stat shortcut holds, else its bytes'; none when it is not there.
fn tracked_id(
    wd: &Path,
    path: &str,
    e: &gix::index::Entry,
    written: u32,
    real_dirs: &mut HashMap<PathBuf, bool>,
    hashes: &mut Hashes,
) -> Option<Id> {
    use std::os::unix::ffi::OsStrExt;
    let full = wd.join(path);
    // A leading directory that is a link is not in the working tree as git sees it.
    let mut dir = wd.to_path_buf();
    for part in Path::new(path)
        .parent()
        .into_iter()
        .flat_map(Path::components)
    {
        dir.push(part);
        let real = *real_dirs
            .entry(dir.clone())
            .or_insert_with(|| fs::symlink_metadata(&dir).is_ok_and(|m| m.is_dir()));
        if !real {
            return None;
        }
    }
    let md = match fs::symlink_metadata(&full) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        Err(_) => return Some(Id::Unread),
    };
    if md.is_dir() {
        return None;
    }
    if md.file_type().is_symlink() {
        let target = fs::read_link(&full).ok()?;
        return Some(blob_id(target.as_os_str().as_bytes()).map_or(Id::Unread, Id::Link));
    }
    let same_stat = md.len() as u32 == e.stat.size
        && (md.mtime() as u32, md.mtime_nsec() as u32) == (e.stat.mtime.secs, e.stat.mtime.nsecs)
        && (md.ctime() as u32, md.ctime_nsec() as u32) == (e.stat.ctime.secs, e.stat.ctime.nsecs)
        && md.ino() as u32 == e.stat.ino;
    if same_stat && e.stat.mtime.secs < written {
        return Some(Id::File(e.id));
    }
    Some(hashes.of(&full, &md).map_or(Id::Unread, Id::File))
}

/// The working tree's untracked files that `keep` takes and no ignore file names (the repository's own
/// `.gitignore`s and `info/exclude`, never the global one), hashed; a nested repository is not entered.
fn untracked(
    wd: &Path,
    keep: &dyn Fn(&str) -> bool,
    tracked: &std::collections::HashSet<String>,
    lim: Limits,
    hashes: &mut Hashes,
    out: &mut Ids,
) {
    let started = Instant::now();
    let mut w = ignore::WalkBuilder::new(wd);
    w.hidden(false)
        .git_ignore(true)
        .git_global(false)
        .git_exclude(true)
        .parents(false)
        .require_git(false)
        .follow_links(false)
        .filter_entry(|e| {
            if e.file_name() == ".git" {
                return false;
            }
            !(e.depth() > 0
                && e.file_type().is_some_and(|t| t.is_dir())
                && e.path().join(".git").exists())
        });
    let mut seen = 0u64;
    for e in w.build().flatten() {
        seen += 1;
        if seen > lim.walk || (seen.is_multiple_of(256) && started.elapsed() >= lim.scan) {
            let said = format!(
                "the walk for untracked files stopped at its limit of {} entries or {} ms",
                lim.walk,
                lim.scan.as_millis()
            );
            out.cut = Some(match out.cut.take() {
                Some(c) => format!("{c}; {said}"),
                None => said,
            });
            return;
        }
        if !e.file_type().is_some_and(|t| t.is_file()) {
            continue;
        }
        let Ok(rel) = e.path().strip_prefix(wd) else {
            continue;
        };
        let Some(rel) = rel.to_str() else { continue };
        if !plain(rel) {
            out.refused += 1;
            continue;
        }
        if tracked.contains(rel) || !keep(rel) {
            continue;
        }
        let id = fs::symlink_metadata(e.path())
            .ok()
            .and_then(|m| hashes.of(e.path(), &m))
            .map_or(Id::Unread, Id::File);
        out.of.insert(rel.to_string(), id);
    }
}

/// The files that differ from `base` (the served checkout's list) to `here` (another checkout's), by path.
pub fn differ(base: &Ids, here: &Ids) -> BTreeMap<String, Change> {
    let mut out = BTreeMap::new();
    for (p, a) in &base.of {
        match here.of.get(p) {
            None => {
                out.insert(p.clone(), Change::Deleted);
            }
            Some(b) if a == b && !matches!(a, Id::Unread) => {}
            Some(Id::File(_)) if matches!(a, Id::File(_)) => {
                out.insert(p.clone(), Change::Modified);
            }
            Some(_) => {
                out.insert(p.clone(), Change::Unknown);
            }
        }
    }
    for (p, b) in &here.of {
        if !base.of.contains_key(p) {
            out.insert(
                p.clone(),
                match b {
                    Id::File(_) => Change::Added,
                    _ => Change::Unknown,
                },
            );
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    fn git(dir: &Path, args: &[&str]) {
        let st = Command::new("git")
            .args([
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@example.test",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .current_dir(dir)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("HOME", dir)
            .output()
            .unwrap();
        assert!(
            st.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&st.stderr)
        );
    }

    fn have_git() -> bool {
        Command::new("git").arg("--version").output().is_ok()
    }

    const LIM: Limits = Limits {
        scan: Duration::from_secs(10),
        walk: 100_000,
    };

    #[test]
    fn only_plain_names_are_paths_in_a_tree() {
        for ok in [
            "a.rs",
            "src/a.rs",
            "crates/x/src/lib.rs",
            ".github/x.yml",
            "a..b/c",
        ] {
            assert!(plain(ok), "{ok}");
        }
        for bad in [
            "",
            "/etc/passwd",
            "../other/x.rs",
            "src/../../x.rs",
            "./a.rs",
            "a//b.rs",
            ".git/config",
            "sub/.git/hooks/x",
            "sub/.GIT/x",
            "a/",
        ] {
            assert!(!plain(bad), "{bad}");
        }
    }

    /// The cost of listing a real checkout, for the design note: `THESEUS_WORKTREE_BENCH=<dir> ... -- --ignored`.
    #[test]
    #[ignore = "a measurement on a real checkout, run by hand"]
    fn listing_a_real_checkout_takes_milliseconds() {
        let Some(dir) = std::env::var_os("THESEUS_WORKTREE_BENCH") else {
            return;
        };
        let wd = PathBuf::from(dir);
        let rs = |p: &str| p.ends_with(".rs") || p.ends_with("Cargo.toml");
        let mut h = Hashes::default();
        let t = Instant::now();
        let first = first_commit(&wd, 2_000_000);
        println!("first commit {first:?} in {:?}", t.elapsed());
        let t = Instant::now();
        assert!(holds(&wd, first.unwrap()));
        println!("holds in {:?}", t.elapsed());
        for round in 0..3 {
            let t = Instant::now();
            let ids = ids(
                &wd,
                &rs,
                Limits {
                    scan: Duration::from_secs(10),
                    walk: 1_000_000,
                },
                &mut h,
            )
            .unwrap();
            println!(
                "round {round}: {} files in {:?}, {} hashed so far, cut {:?}",
                ids.of.len(),
                t.elapsed(),
                h.len(),
                ids.cut
            );
        }
    }

    /// Two checkouts of one repository: a worktree shares the store, a clone copies it, and both hold the first
    /// commit; an unrelated repository does not. Their files differ exactly where they were changed, added, removed.
    #[test]
    fn two_checkouts_are_one_repository_and_differ_where_they_were_changed() {
        if !have_git() {
            return;
        }
        let d = tempfile::tempdir().unwrap();
        let base = d.path().canonicalize().unwrap();
        let (a, wt, clone, other) = (
            base.join("a"),
            base.join("wt"),
            base.join("clone"),
            base.join("other"),
        );
        std::fs::create_dir_all(a.join("src")).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(a.join("src/one.rs"), "fn one() {}\n").unwrap();
        std::fs::write(a.join("src/two.rs"), "fn two() {}\n").unwrap();
        std::fs::write(a.join("README.md"), "words\n").unwrap();
        std::fs::write(a.join(".gitignore"), "target/\n").unwrap();
        git(&a, &["init", "-q", "-b", "main"]);
        git(&a, &["add", "."]);
        git(&a, &["commit", "-q", "-m", "first"]);
        std::fs::write(a.join("src/two.rs"), "fn two() { 2 }\n").unwrap();
        git(&a, &["commit", "-q", "-am", "second"]);
        git(
            &a,
            &["worktree", "add", "-q", wt.to_str().unwrap(), "-b", "lane"],
        );
        git(
            &base,
            &["clone", "-q", a.to_str().unwrap(), clone.to_str().unwrap()],
        );
        std::fs::write(other.join("x.rs"), "fn x() {}\n").unwrap();
        git(&other, &["init", "-q"]);
        git(&other, &["add", "."]);
        git(&other, &["commit", "-q", "-m", "x"]);

        let first = first_commit(&a, 1000).unwrap();
        assert_eq!(first_commit(&wt, 1000), Some(first));
        assert_eq!(
            first_commit(&a, 1),
            None,
            "the walk stopped before the first commit"
        );
        for c in [&a, &wt, &clone] {
            assert!(holds(c, first), "{}", c.display());
        }
        assert!(!holds(&other, first));
        assert_eq!(checkout_of(&wt.join("src/one.rs")), Some(wt.clone()));
        assert_eq!(checkout_of(&clone.join("src")), Some(clone.clone()));

        // The worktree: one file changed, one added, one removed, an ignored file and a nested repository left alone.
        std::fs::write(wt.join("src/one.rs"), "fn one() { 1 }\n").unwrap();
        std::fs::write(wt.join("src/new.rs"), "fn new() {}\n").unwrap();
        std::fs::remove_file(wt.join("src/two.rs")).unwrap();
        std::fs::create_dir_all(wt.join("target")).unwrap();
        std::fs::write(wt.join("target/gen.rs"), "x\n").unwrap();
        std::fs::create_dir_all(wt.join("nested")).unwrap();
        git(&wt.join("nested"), &["init", "-q"]);
        std::fs::write(wt.join("nested/n.rs"), "n\n").unwrap();
        let rs = |p: &str| p.ends_with(".rs");
        let mut h = Hashes::default();
        let served = ids(&a, &rs, LIM, &mut h).unwrap();
        let mine = ids(&wt, &rs, LIM, &mut h).unwrap();
        assert_eq!(served.cut, None);
        let d = differ(&served, &mine);
        let want: BTreeMap<String, Change> = [
            ("src/new.rs", Change::Added),
            ("src/one.rs", Change::Modified),
            ("src/two.rs", Change::Deleted),
        ]
        .into_iter()
        .map(|(p, c)| (p.to_string(), c))
        .collect();
        assert_eq!(d, want);
        // The clone, untouched, is the same; `keep` decides what is listed at all.
        let theirs = ids(&clone, &rs, LIM, &mut h).unwrap();
        assert!(differ(&served, &theirs).is_empty());
        assert!(!ids(&a, &|p: &str| p.ends_with(".md"), LIM, &mut h)
            .unwrap()
            .of
            .contains_key("src/one.rs"));
        // An edit that keeps the size and is written within the same second is still seen, by its bytes.
        std::fs::write(wt.join("src/one.rs"), "fn one() { 9 }\n").unwrap();
        let again = ids(&wt, &rs, LIM, &mut h).unwrap();
        assert_ne!(again.of["src/one.rs"], mine.of["src/one.rs"]);
        // A walk with no room says where it stopped.
        let tight = Limits {
            scan: Duration::from_secs(10),
            walk: 1,
        };
        assert!(ids(&wt, &rs, tight, &mut h).unwrap().cut.is_some());
    }
}

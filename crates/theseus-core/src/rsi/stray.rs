//! A directory the loop did not open stops holding a build slot (issue 89).
//!
//! The slot count (`capacity`) used to take every directory under `<state>/self/trees/` for a build. One
//! directory the loop never opened (`orig-<item>`: three loose source files, no repository, no mark, made during an
//! item's build and left when the item's cleanup removed its own tree by slug) held the only slot of a
//! `pipeline_builds = 1` install from Dec 5 to Dec 8 with nothing running. Issue 41 chose to tell the owner and
//! touch nothing the loop cannot prove is its own; the owner's standing word is that self-improvement recovers from
//! this by itself. What proves what, here:
//!
//! - **The loop's own, and counted:** a directory with the loop's mark (`join::guard`: a phase tree, whether the
//!   mark is a reservation or made), a directory this process has open, and a directory git lists as a worktree of
//!   `[self] repo` (an item's tree, a halted build's, an owner's worktree). That is "the trees the loop opened and
//!   the trees an item owns". When git cannot be asked, nothing is proved a stray: every directory counts, as
//!   before, and nothing is moved.
//! - **A stray:** every other directory. It counts for nothing: it is no build, and no start waits on it.
//! - **Set aside, never deleted:** a stray at least [`SET_ASIDE_AFTER`] old (the newest mtime or ctime of the
//!   directory and what it holds, to a bound) that no live process uses (a working directory, an open file or a
//!   running binary under it, read from `/proc`, best effort) and that does not carry the id of an item whose
//!   build is running, is MOVED with one same-filesystem `rename` into `trees-aside-<date>-<time>` beside the
//!   trees folder. A rename is atomic and moves nothing twice; the second pass finds nothing. A process that
//!   has the directory open keeps it open after the move. Nothing prunes the aside folder.
//! - **An item's end carries its directories:** a directory whose name carries an ended item's id or slug
//!   (`orig-<slug>`) is set aside when the item's cleanup runs, at once and whatever its age: the build that made it
//!   is over (its sessions are ended before the cleanup). A name that carries a longer id of another item is that
//!   item's, not this one's. A directory in use is left.
//! - **Races:** the move holds the sweep's lock (`join::guard`: a join's opener claims its path under the same lock,
//!   and a claimed or marked name is the opener's, never a stray) and the repo lock (`tree::repo_lock`: an item's
//!   tree is opened and closed under it), takes no path a gate leases (`tree_lease`), and looks again at the
//!   directory, its mark and its users just before the rename. A directory made in the last [`SET_ASIDE_AFTER`] is
//!   too young to move, so a tree mid-open is never one.
//! - **What it cannot move** (not writable, a user, another filesystem) is left where it is and said, with the exact
//!   command that moves it ([`Stray::command`]); nothing about it holds a slot.

use std::collections::{BTreeMap, BTreeSet};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use crate::rsi::join::guard;
use crate::rsi::tree::{self, Place};

/// How old a directory the loop did not open is before the loop sets it aside: long enough that no tree being
/// opened, copied into or built in is ever taken for clutter (a build's own watchdog is on its silence).
pub const SET_ASIDE_AFTER: Duration = Duration::from_secs(6 * 3600);

/// The most entries one look at a directory reads for its age, size and file count. A directory past it is
/// not weighed in full, and not moved (it cannot be shown untouched).
const WALK_LIMIT: usize = 200_000;

/// An id or slug shorter than this is not matched inside a name: too short to mean one item.
const MIN_TOKEN: usize = 4;

/// An item the pipeline knows, as far as a directory's name goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub id: String,
    pub slug: String,
    /// Its build is running (building, reviewing or joining): a directory that carries its id may be in use.
    pub building: bool,
}

impl Item {
    pub fn of(id: &str, building: bool) -> Self {
        Self {
            id: id.to_string(),
            slug: tree::slug(id),
            building,
        }
    }
}

/// The directories under the trees folder, by what they are.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Classes {
    /// The loop's and the items': counted as builds.
    pub owned: Vec<String>,
    /// Everything else: counted as nothing.
    pub strays: Vec<String>,
    /// Whether git could be asked which directories are worktrees. When not, nothing is a stray.
    pub proved: bool,
}

/// The directories of the trees folder, sorted: real directories only (a link is none), by name.
fn dir_names(trees: &Path) -> Vec<(String, bool)> {
    let mut names: Vec<(String, bool)> = std::fs::read_dir(trees)
        .map(|d| {
            d.filter_map(Result::ok)
                .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
                .map(|e| match e.file_name().into_string() {
                    Ok(n) => (n, true),
                    // A name that is not text cannot be named in a command or a row: it counts, and is never moved.
                    Err(n) => (n.to_string_lossy().into_owned(), false),
                })
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

/// The worktrees of `[self] repo`, as canonical paths, read from what git itself wrote for each one: `gitdir`, in
/// its administrative directory (`<common git dir>/worktrees/<name>/gitdir`), holds the worktree's `.git` path as
/// raw bytes. `git worktree list` is no source here: a path with a newline cannot be told apart in its text, and
/// `-z` is newer than some gits. None when it cannot be read or decoded, so nothing is then a stray.
pub(crate) fn registered(p: &Place) -> Option<BTreeSet<PathBuf>> {
    use std::os::unix::ffi::OsStrExt;
    let common = p.git_ok(&p.repo, &["rev-parse", "--git-common-dir"]).ok()?;
    let admin = p.repo.join(common).join("worktrees");
    let rd = match std::fs::read_dir(&admin) {
        Ok(rd) => rd,
        // No worktree was ever added: none is registered.
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Some(BTreeSet::from([
                std::fs::canonicalize(&p.repo).unwrap_or_else(|_| p.repo.clone())
            ]))
        }
        Err(_) => return None,
    };
    // The main checkout is a worktree too, and `worktrees/` does not list it.
    let mut out = BTreeSet::new();
    out.insert(std::fs::canonicalize(&p.repo).unwrap_or_else(|_| p.repo.clone()));
    for e in rd {
        let e = e.ok()?;
        let raw = std::fs::read(e.path().join("gitdir")).ok()?;
        let raw = raw.strip_suffix(b"\n").unwrap_or(&raw);
        let dot_git = e.path().join(std::ffi::OsStr::from_bytes(raw));
        // A path git wrote is the worktree's `.git`: anything else is not read as one.
        if dot_git.file_name() != Some(std::ffi::OsStr::new(".git")) {
            return None;
        }
        let tree = dot_git.parent()?.to_path_buf();
        out.insert(std::fs::canonicalize(&tree).unwrap_or(tree));
    }
    Some(out)
}

/// The trees folder as it resolves.
fn trees_of(p: &Place) -> PathBuf {
    std::fs::canonicalize(p.trees()).unwrap_or_else(|_| p.trees())
}

/// Sort the directories of the trees folder into the loop's and strays. Cheap: one `git worktree list`, no look
/// inside any directory.
pub fn classify(p: &Place) -> Classes {
    let trees = trees_of(p);
    let names = dir_names(&trees);
    let listed = registered(p);
    let mut c = Classes {
        proved: listed.is_some(),
        ..Classes::default()
    };
    // A directory that holds the configured repo itself (the main checkout, or a folder above it) is the loop's
    // own: it is what every tree is cut from, and moving it would break them all.
    let repo = std::fs::canonicalize(&p.repo).ok();
    for (name, text) in names {
        let dir = trees.join(&name);
        // A name that is not text, or holds a control character, cannot be said or quoted in a command: it counts and
        // is never moved.
        let own = !text
            || name.chars().any(char::is_control)
            || guard::mark_of(p, &name).is_some()
            || guard::is_opened_here(&dir)
            || repo.as_ref().is_some_and(|r| r.starts_with(&dir))
            || listed.as_ref().is_none_or(|l| l.contains(&dir));
        match own {
            true => c.owned.push(name),
            false => c.strays.push(name),
        }
    }
    c
}

/// How many slots the trees take: the loop's and the items' only.
pub fn counted(p: &Place) -> Vec<String> {
    classify(p).owned
}

/// Whether `token` is in `name` as a whole piece: set off by the ends of the name or by `-`, `_` or `.`.
fn carries_token(name: &str, token: &str) -> bool {
    let (name, token) = (name.to_ascii_lowercase(), token.to_ascii_lowercase());
    if token.len() < MIN_TOKEN {
        return false;
    }
    let sep = |c: char| matches!(c, '-' | '_' | '.');
    name.match_indices(&token).any(|(i, _)| {
        let before = name[..i].chars().next_back().is_none_or(sep);
        let after = name[i + token.len()..].chars().next().is_none_or(sep);
        before && after
    })
}

/// The item whose id or slug `name` carries; of several, the one with the longest id or slug (the more specific
/// name is the item's), and none when two tie.
pub fn carrier<'a>(name: &str, items: &'a [Item]) -> Option<&'a Item> {
    let hit = |i: &&Item| carries_token(name, &i.id) || carries_token(name, &i.slug);
    let len = |i: &Item| {
        let (a, b) = (carries_token(name, &i.id), carries_token(name, &i.slug));
        match (a, b) {
            (true, true) => i.id.len().max(i.slug.len()),
            (true, false) => i.id.len(),
            _ => i.slug.len(),
        }
    };
    let best = items.iter().filter(hit).map(&len).max()?;
    let mut top = items.iter().filter(hit).filter(|i| len(i) == best);
    let first = top.next()?;
    match top.next() {
        Some(other) if other.id != first.id => None,
        _ => Some(first),
    }
}

/// What one look at a directory read: how recently anything in it changed, and how big it is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Weight {
    /// The newest mtime or ctime of the directory and what it holds, in unix ms.
    pub newest_ms: u64,
    pub bytes: u64,
    pub files: u64,
    /// Every entry was read: what is not read cannot prove the directory untouched.
    pub complete: bool,
}

fn stamp_ms(md: &std::fs::Metadata) -> u64 {
    let ms = |s: i64, ns: i64| (s.max(0) as u64) * 1000 + (ns.max(0) as u64) / 1_000_000;
    ms(md.mtime(), md.mtime_nsec()).max(ms(md.ctime(), md.ctime_nsec()))
}

/// Weigh `dir` without following a link, reading at most [`WALK_LIMIT`] entries.
pub fn weigh(dir: &Path) -> Weight {
    weigh_to(dir, WALK_LIMIT)
}

pub(crate) fn weigh_to(dir: &Path, limit: usize) -> Weight {
    let mut w = Weight {
        complete: true,
        ..Weight::default()
    };
    let mut todo = vec![dir.to_path_buf()];
    let mut seen = 0usize;
    while let Some(d) = todo.pop() {
        if let Ok(md) = std::fs::symlink_metadata(&d) {
            w.newest_ms = w.newest_ms.max(stamp_ms(&md));
        }
        let Ok(rd) = std::fs::read_dir(&d) else {
            w.complete = false;
            continue;
        };
        for e in rd {
            let Ok(e) = e else {
                w.complete = false;
                continue;
            };
            seen += 1;
            if seen > limit {
                w.complete = false;
                return w;
            }
            let Ok(md) = e.metadata() else {
                w.complete = false;
                continue;
            };
            w.newest_ms = w.newest_ms.max(stamp_ms(&md));
            if md.is_dir() {
                todo.push(e.path());
            } else {
                w.files += 1;
                w.bytes += md.len();
            }
        }
    }
    w
}

/// A process that has something under `dir` in use, said in words: its working directory, a file it has open or
/// the binary it runs. Best effort: what `/proc` lets this user read. None without `/proc`.
pub fn in_use(dir: &Path) -> Option<String> {
    let procs = std::fs::read_dir("/proc").ok()?;
    for e in procs.flatten() {
        let name = e.file_name();
        let Some(pid) = name
            .to_str()
            .filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        else {
            continue;
        };
        let base = e.path();
        let who = || {
            let comm = std::fs::read_to_string(base.join("comm")).unwrap_or_default();
            format!("process {pid} ({})", comm.trim())
        };
        for (link, what) in [
            ("cwd", "its working directory"),
            ("exe", "the binary it runs"),
        ] {
            if std::fs::read_link(base.join(link)).is_ok_and(|t| t.starts_with(dir)) {
                return Some(format!("{} has it as {what}", who()));
            }
        }
        if let Ok(fds) = std::fs::read_dir(base.join("fd")) {
            for fd in fds.flatten() {
                if let Ok(t) = std::fs::read_link(fd.path()) {
                    if t.starts_with(dir) {
                        return Some(format!("{} has {} open", who(), t.display()));
                    }
                }
            }
        }
    }
    None
}

/// Why a stray is still where it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Left {
    /// Younger than [`SET_ASIDE_AFTER`]: it may be a tree being made or filled. Set aside at that age.
    Young,
    /// It carries the id of an item whose build is running: left until that item ends.
    Building(String),
    /// A process uses it.
    InUse(String),
    /// Not all of it could be read (too many entries, or an unreadable part), so its age is not proven.
    Unread,
    /// The move failed: why. `sudo` when the failure is a permission one.
    NotMovable { why: String, sudo: bool },
}

/// What a move of a directory last failed with, by its path: a failure the notice cannot re-establish by looking
/// (the filesystem said no to the rename), kept until the directory is moved or gone, so the morning notice names
/// it with its command and does not promise a next tick that will fail the same way.
static FAILED: Mutex<BTreeMap<PathBuf, (String, bool)>> = Mutex::new(BTreeMap::new());

fn failed() -> std::sync::MutexGuard<'static, BTreeMap<PathBuf, (String, bool)>> {
    FAILED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// A test's failure of the rename of the directory at this path, with this errno.
#[cfg(test)]
pub(crate) static FAIL_RENAME: Mutex<Option<(PathBuf, i32)>> = Mutex::new(None);

/// A directory of the trees folder the loop did not open, as it was found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stray {
    pub name: String,
    pub dir: PathBuf,
    pub age_ms: u64,
    pub bytes: u64,
    pub files: u64,
    /// The id of the item whose id or slug its name carries.
    pub carries: Option<String>,
    /// Why it is left; none when it is due to be set aside.
    pub left: Option<Left>,
}

impl Stray {
    /// Look at the directory `name` of the trees folder `trees`.
    /// `retry`: the pass that moves looks afresh; the notice's look carries what the last move failed with.
    fn inspect(
        p: &Place,
        trees: &Path,
        name: &str,
        items: &[Item],
        now_ms: u64,
        retry: bool,
    ) -> Self {
        let dir = trees.join(name);
        let w = weigh(&dir);
        let age_ms = now_ms.saturating_sub(w.newest_ms);
        let carries = carrier(name, items);
        let recalled = || {
            failed().get(&dir).map(|(why, sudo)| Left::NotMovable {
                why: why.clone(),
                sudo: *sudo,
            })
        };
        let left = match carries {
            Some(i) if i.building => Some(Left::Building(i.id.clone())),
            // A move the filesystem refused is told as that, whatever the directory's age: an item's end tries a
            // fresh one at once (the notice's look; the pass that moves looks afresh).
            _ if !retry && recalled().is_some() => recalled(),
            _ if !w.complete => Some(Left::Unread),
            _ if age_ms < SET_ASIDE_AFTER.as_millis() as u64 => Some(Left::Young),
            _ => in_use(&dir)
                .map(Left::InUse)
                .or_else(|| cannot_move(p, trees, &dir)),
        };
        Self {
            name: name.to_string(),
            dir,
            age_ms,
            bytes: w.bytes,
            files: w.files,
            carries: carries.map(|i| i.id.clone()),
            left,
        }
    }

    /// The exact command that moves this directory aside, as the loop would run it (a permission failure needs a
    /// user that can write there: `sudo`).
    pub fn command(&self, p: &Place, now_ms: u64) -> String {
        let sudo = matches!(&self.left, Some(Left::NotMovable { sudo: true, .. }));
        command_for(p, &self.name, now_ms, sudo)
    }
}

/// Whether a user who cannot write where the move needs to cannot move `dir`: moving a directory to another parent
/// takes write permission on the directory itself (its `..` changes), on the trees folder it leaves and on the
/// folder beside it that receives it. Said before the attempt so the notice and the tick agree.
fn cannot_move(p: &Place, trees: &Path, dir: &Path) -> Option<Left> {
    let writable = |path: &Path| {
        use std::os::unix::ffi::OsStrExt;
        std::ffi::CString::new(path.as_os_str().as_bytes())
            // SAFETY: `access` reads the NUL-terminated path it is given and nothing else.
            .is_ok_and(|c| unsafe { libc::access(c.as_ptr(), libc::W_OK) } == 0)
    };
    let root = p.root();
    let dev = |d: &Path| std::fs::metadata(d).ok().map(|m| m.dev());
    if dev(trees) != dev(&root) {
        return Some(Left::NotMovable {
            why: format!(
                "{} and {} are on different filesystems, so the move is not one rename",
                trees.display(),
                root.display()
            ),
            sudo: false,
        });
    }
    let found = [dir, trees, root.as_path()]
        .into_iter()
        .find(|d| !writable(d))
        .map(|d| Left::NotMovable {
            why: format!("{} is not writable by the loop", d.display()),
            sudo: true,
        });
    found
}

/// `mkdir -p <aside> && mv <trees>/<name> <aside>/<name>`, quoted for a shell.
pub fn command_for(p: &Place, name: &str, now_ms: u64, sudo: bool) -> String {
    let aside = aside_dir(p, now_ms);
    let from = trees_of(p).join(name);
    let pre = if sudo { "sudo " } else { "" };
    format!(
        "{pre}mkdir -p {a} && {pre}mv {f} {t}",
        a = sh(&aside),
        f = sh(&from),
        t = sh(&aside.join(name))
    )
}

/// `path` as one shell word.
fn sh(path: &Path) -> String {
    format!("'{}'", path.to_string_lossy().replace('\'', r"'\''"))
}

/// The dated folder beside the trees where a pass at `now_ms` puts what it sets aside.
pub fn aside_dir(p: &Place, now_ms: u64) -> PathBuf {
    let l = crate::wake::local(now_ms);
    p.root().join(format!(
        "trees-aside-{:04}-{:02}-{:02}-{:02}{:02}{:02}",
        l.year, l.month, l.day, l.hour, l.minute, l.second
    ))
}

/// One directory set aside.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Done {
    pub name: String,
    pub from: PathBuf,
    pub to: PathBuf,
    pub age_ms: u64,
    pub bytes: u64,
    pub files: u64,
    pub carries: Option<String>,
}

impl Done {
    /// The command that puts it back.
    pub fn undo(&self) -> String {
        format!("mv {} {}", sh(&self.to), sh(&self.from))
    }
}

/// What a pass did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub moved: Vec<Done>,
    /// The strays it found and did not move, with why.
    pub left: Vec<Stray>,
}

/// Directories a failed move was already said for, so a tick every two minutes does not say it every time.
static SAID: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

fn say_once(name: &str, why: &str) {
    let key = format!("{name}: {why}");
    let first = SAID
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .insert(key);
    if first {
        tracing::warn!(tree = %name, %why, "self: a directory the loop did not open could not be set aside");
    }
}

/// Move `s` into `aside` (made when it is not yet), after one more look. Called with both locks held.
fn move_one(p: &Place, trees: &Path, s: &mut Stray, aside: &Path) -> Option<Done> {
    let fail = |s: &mut Stray, why: String, sudo: bool| {
        say_once(&s.name, &why);
        failed().insert(s.dir.clone(), (why.clone(), sudo));
        s.left = Some(Left::NotMovable { why, sudo });
        None
    };
    // Again, with the locks held: still a real directory here, not the loop's, not in use, no gate in it.
    let again = std::fs::symlink_metadata(&s.dir);
    if !again.is_ok_and(|m| m.file_type().is_dir()) {
        s.left = Some(Left::NotMovable {
            why: "it is no longer a directory there".into(),
            sudo: false,
        });
        return None;
    }
    if guard::mark_of(p, &s.name).is_some() || guard::is_opened_here(&s.dir) {
        s.left = Some(Left::Young);
        return None;
    }
    if let Some(busy) = crate::rsi::tree_lease::held(&[&s.dir]) {
        return fail(s, format!("a gate is running in {}", busy.display()), false);
    }
    if let Some(user) = in_use(&s.dir) {
        s.left = Some(Left::InUse(user));
        return None;
    }
    if let Err(e) = std::fs::create_dir_all(aside) {
        let sudo = e.kind() == std::io::ErrorKind::PermissionDenied;
        return fail(
            s,
            format!("{} could not be made: {e}", aside.display()),
            sudo,
        );
    }
    let mut to = aside.join(&s.name);
    let mut n = 1;
    while std::fs::symlink_metadata(&to).is_ok() {
        n += 1;
        to = aside.join(format!("{}-{n}", s.name));
    }
    debug_assert!(s.dir.starts_with(trees));
    #[cfg(test)]
    let renamed = match FAIL_RENAME
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .as_deref()
    {
        Some((d, errno)) if *d == s.dir => Err(std::io::Error::from_raw_os_error(*errno)),
        _ => std::fs::rename(&s.dir, &to),
    };
    #[cfg(not(test))]
    let renamed = std::fs::rename(&s.dir, &to);
    match renamed {
        Ok(()) => {
            failed().remove(&s.dir);
            Some(Done {
                name: s.name.clone(),
                from: s.dir.clone(),
                to,
                age_ms: s.age_ms,
                bytes: s.bytes,
                files: s.files,
                carries: s.carries.clone(),
            })
        }
        Err(e) => {
            let sudo = e.kind() == std::io::ErrorKind::PermissionDenied;
            fail(s, format!("it could not be moved: {e}"), sudo)
        }
    }
}

/// The pass: set aside every stray of the trees folder that is old enough and unused (module doc). Nothing happens
/// unless this process owns the trees and the folder is inside the state directory.
pub fn set_aside_old(p: &Place, items: &[Item], now_ms: u64) -> Report {
    set_aside(p, items, now_ms, true, None)
}

/// An ended item's cleanup: every stray whose name carries `item` (and no longer id of another) is set aside, at
/// once.
pub fn set_aside_carried(p: &Place, item: &Item, items: &[Item], now_ms: u64) -> Report {
    set_aside(p, items, now_ms, false, Some(item))
}

/// Whether any directory of the trees folder carries `item`: the cleanup's cheap first look.
pub fn any_carries(p: &Place, item: &Item) -> bool {
    dir_names(&trees_of(p))
        .iter()
        .any(|(n, _)| carries_token(n, &item.id) || carries_token(n, &item.slug))
}

fn set_aside(p: &Place, items: &[Item], now_ms: u64, by_age: bool, only: Option<&Item>) -> Report {
    let mut report = Report::default();
    if (by_age && p.owner.is_none()) || (p.trees().exists() && !p.trees_inside()) {
        return report;
    }
    // The sweep's lock, then the repo's: the order the sweep's own close takes them in.
    let _sweep = guard::hold_sweep();
    let _repo = tree::repo_lock();
    let c = classify(p);
    if !c.proved {
        return report;
    }
    let trees = trees_of(p);
    let aside = aside_dir(p, now_ms);
    // A failure kept for a directory that is gone, or is no stray any more, is forgotten.
    failed().retain(|d, _| {
        d.parent() != Some(trees.as_path())
            || d.file_name()
                .is_some_and(|n| c.strays.iter().any(|s| n == s.as_str()))
    });
    for name in &c.strays {
        if let Some(item) = only {
            if carrier(name, items).is_none_or(|i| i.id != item.id) {
                continue;
            }
        }
        let mut s = Stray::inspect(p, &trees, name, items, now_ms, true);
        // An item's end takes what carries its id whatever its age, and skips a directory in use.
        if !by_age && matches!(s.left, Some(Left::Young)) {
            s.left = in_use(&s.dir).map(Left::InUse);
        }
        if s.left.is_none() {
            if let Some(done) = move_one(p, &trees, &mut s, &aside) {
                report.moved.push(done);
                continue;
            }
        }
        if let Some(Left::NotMovable { why, .. }) = &s.left {
            say_once(&s.name, why);
        }
        report.left.push(s);
    }
    report
}

/// The strays now standing, with why each is left, as `now_ms` finds them (the notice's look). Moves nothing.
pub fn standing(p: &Place, items: &[Item], now_ms: u64) -> Vec<Stray> {
    let c = classify(p);
    if !c.proved {
        return Vec::new();
    }
    let trees = trees_of(p);
    c.strays
        .iter()
        .map(|n| Stray::inspect(p, &trees, n, items, now_ms, false))
        .collect()
}

/// `ms` as hours and minutes.
pub fn age_words(ms: u64) -> String {
    let m = ms / 60_000;
    match m / 60 {
        0 => format!("{m} min"),
        h => format!("{h} h {} min", m % 60),
    }
}

/// `bytes` in the largest unit that keeps it under 1024.
pub fn size_words(bytes: u64) -> String {
    let mut v = bytes as f64;
    let mut unit = "B";
    for next in ["KB", "MB", "GB", "TB"] {
        if v < 1024.0 {
            break;
        }
        v /= 1024.0;
        unit = next;
    }
    match unit {
        "B" => format!("{bytes} B"),
        _ => format!("{v:.1} {unit}"),
    }
}

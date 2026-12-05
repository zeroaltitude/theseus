//! `git.status` (the owner's amendment to #230, 2026-12-05: default safe tools for common looks): where a repository
//! stands, in one read. The branch (or the commit a detached head is at), its upstream and how far ahead of it and
//! behind it the branch is, and the staged, unstaged, untracked and conflicted files. It is what `git status` was
//! run in a shell for, and it is native, through gitoxide, as `git.diff` and `git.log` are: no git binary, no `PATH`,
//! no repository config that can run a program (`git status` itself reads `core.fsmonitor`, which can).
//!
//! **How it reads.** Staged is the index against the head's tree; unstaged is the working tree against the index,
//! through git's own stat shortcut and, where the stat moved, the file's bytes (as `git_state` reads them, to the
//! same 4 MiB); untracked is a walk of the working tree that honours `.gitignore` and `.git/info/exclude` (never the
//! global ignore file, as `fs.list`), with a directory none of whose files is tracked given as `dir/`, as git gives
//! it; conflicted is the index's entries at stages 1 to 3. Renames are not detected: they are an add and a delete.
//! The bytes are compared as they are, so a repository whose checkout converts line endings or runs a filter can
//! show a file as changed that git would not.
//!
//! **What it never does.** It reads no path under the floor and no path above the root that holds the call's path
//! (`Repo::check`, as `git.diff`), says how many it left out, and never writes: it takes no lock, refreshes no
//! index, and runs no hook. **Bounded, and it says where it stopped:** a group lists `max` files (50) and says how
//! many more there are; the check of the working tree, and the walk for untracked files, stop at a time and an entry
//! limit and say so; the commit counts for ahead and behind stop at 10,000 and say "at least".

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::{json, Value};

use crate::git::{open, tree_blobs, NotShown, Repo};
use crate::{
    parse, sys, Access, Plan, Resource, Retry, Tool, ToolClass, ToolCtx, ToolFailure, ToolOutput,
};

/// The tool's canonical name.
pub const NAME: &str = "git.status";
/// Files listed in each group when the call names none, and the most it may name.
const MAX_DEFAULT: usize = 50;
const MAX_CEILING: usize = 500;
/// The largest file whose bytes are compared to settle a stat mismatch: `git_state`'s.
const HASH_MAX: u64 = 4 * 1024 * 1024;
/// The longest a branch name or a path is shown, in characters.
const NAME_CHARS: usize = 240;
/// The commits counted each way for ahead and behind.
const COUNT_MAX: usize = 10_000;

/// What bounds the scans of one call.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Limits {
    /// Time the check of tracked files may take, and the walk for untracked ones.
    pub scan: Duration,
    /// Entries the walk for untracked files looks at.
    pub walk: u64,
}

impl Limits {
    pub(crate) const DEFAULT: Limits = Limits {
        scan: Duration::from_secs(3),
        walk: 50_000,
    };
}

pub struct Status;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StatusArgs {
    #[serde(default)]
    path: Option<String>,
    #[serde(default)]
    max: Option<usize>,
    #[serde(default)]
    untracked: Option<bool>,
}

impl Tool for Status {
    fn name(&self) -> &'static str {
        NAME
    }
    fn description(&self) -> &'static str {
        "Where a git repository stands: the branch (or the commit a detached head is at), its upstream and how far \
         ahead and behind, and the staged, unstaged, untracked and conflicted files, with a merge or rebase in \
         progress. For `git status`. Each group lists `max` files and says how many more; a limit it meets is said."
    }
    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "path": {"type": "string", "description": "A directory inside the repository. Default: the working directory."},
                "max": {"type": "integer", "minimum": 1, "maximum": MAX_CEILING, "description": "Files to list in each group. Default 50."},
                "untracked": {"type": "boolean", "description": "Look for untracked files. Default true; false skips the walk of a large tree."}
            },
            "additionalProperties": false
        })
    }
    fn class(&self) -> ToolClass {
        ToolClass::Read
    }
    fn retry(&self) -> Retry {
        Retry::SafeToRepeat
    }
    fn plan(&self, input: &Value, ctx: &ToolCtx) -> Result<Plan, String> {
        let a: StatusArgs = parse(input)?;
        checked_max(a.max)?;
        let dir = a
            .path
            .as_deref()
            .map(|p| ctx.resolve(p))
            .unwrap_or_else(|| ctx.cwd.clone());
        Ok(Plan {
            summary: format!("git status in {}", dir.display()),
            resources: vec![Resource {
                path: dir,
                access: Access::Read,
            }],
            ..Default::default()
        })
    }
    fn run(&self, input: &Value, ctx: &ToolCtx) -> Result<ToolOutput, ToolFailure> {
        let a: StatusArgs = parse(input).map_err(ToolFailure::new)?;
        let max = checked_max(a.max).map_err(ToolFailure::refusal)?;
        let r = open(ctx, a.path.as_deref())?;
        status(ctx, &r, max, a.untracked.unwrap_or(true), Limits::DEFAULT)
    }
    fn rest(&self, _left_out: &str) -> String {
        "git_status with a higher max lists them".into()
    }
}

/// The files each group lists: what the call asked, within the ceiling.
fn checked_max(max: Option<usize>) -> Result<usize, String> {
    match max {
        None => Ok(MAX_DEFAULT),
        Some(n) if (1..=MAX_CEILING).contains(&n) => Ok(n),
        Some(_) => Err(format!("max is 1 to {MAX_CEILING}")),
    }
}

// ---------------------------------------------------------------- what is found

/// How HEAD stands.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Head {
    /// On a branch with commits: its name, and its commit.
    Branch(String, String),
    /// On a branch that has no commits yet.
    Unborn(String),
    /// At a commit, on no branch.
    Detached(String),
}

/// A branch's upstream.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Upstream {
    /// None is configured, or the head is on no branch.
    None,
    /// Configured, and its tracking ref is not here (never fetched, or deleted).
    Missing(String),
    /// Where it is: the tracking ref's short name, and the commits each way; `capped` when a count met its limit.
    At {
        name: String,
        ahead: usize,
        behind: usize,
        capped: bool,
    },
}

/// A file in a group, with its letter: `A` added, `M` modified, `D` deleted, `?` modified, not compared.
type Row = (char, String);

#[derive(Default)]
struct Found {
    staged: Vec<Row>,
    unstaged: Vec<Row>,
    untracked: Vec<String>,
    conflicted: Vec<String>,
    not_shown: NotShown,
    /// What a scan left undone, in words.
    stopped: Vec<String>,
}

pub(crate) fn status(
    ctx: &ToolCtx,
    r: &Repo,
    max: usize,
    untracked: bool,
    lim: Limits,
) -> Result<ToolOutput, ToolFailure> {
    let head = head_of(&r.repo);
    let upstream = upstream_of(&r.repo, &head);
    let index = r
        .repo
        .index_or_empty()
        .map_err(|e| ToolFailure::new(format!("the index cannot be read: {e}")))?;
    let mut f = Found::default();
    let (tracked, conflicted) = tracked_paths(r, &index, &mut f);
    staged(r, &tracked, &head, &mut f);
    unstaged(r, &tracked, lim, &mut f);
    if untracked {
        untracked_files(r, &tracked, &conflicted, lim, &mut f);
    }
    let state = in_progress(&r.repo);
    Ok(render(ctx, r, &head, &upstream, state, &mut f, max))
}

/// The head: a branch, an unborn branch, or a commit.
fn head_of(repo: &gix::Repository) -> Head {
    let Ok(head) = repo.head() else {
        return Head::Detached("unknown".into());
    };
    let name = head.referent_name().map(|n| n.shorten().to_string());
    let id = repo
        .head_id()
        .ok()
        .map(|i| i.to_hex_with_len(8).to_string());
    match (name, id) {
        (Some(n), Some(i)) => Head::Branch(n, i),
        (Some(n), None) => Head::Unborn(n),
        (None, Some(i)) => Head::Detached(i),
        (None, None) => Head::Detached("unknown".into()),
    }
}

/// The branch's upstream and the commits each way, by the repository's own config: its remote and merge ref, mapped
/// through the remote's fetch refspecs to the tracking ref.
fn upstream_of(repo: &gix::Repository, head: &Head) -> Upstream {
    let Head::Branch(name, _) = head else {
        return Upstream::None;
    };
    let Ok(full) = gix::refs::FullName::try_from(format!("refs/heads/{name}")) else {
        return Upstream::None;
    };
    let Some(Ok(tracking)) =
        repo.branch_remote_tracking_ref_name(full.as_ref(), gix::remote::Direction::Fetch)
    else {
        return Upstream::None;
    };
    let short = tracking.as_ref().shorten().to_string();
    let Ok(mut up) = repo.find_reference(tracking.as_ref()) else {
        return Upstream::Missing(short);
    };
    let (Ok(tip), Ok(base)) = (repo.head_id(), up.peel_to_id()) else {
        return Upstream::Missing(short);
    };
    let (ahead, a_cut) = count_commits(repo, tip.detach(), base.detach());
    let (behind, b_cut) = count_commits(repo, base.detach(), tip.detach());
    Upstream::At {
        name: short,
        ahead,
        behind,
        capped: a_cut || b_cut,
    }
}

/// The commits reachable from `tip` and not from `hidden`, counted to `COUNT_MAX`.
fn count_commits(
    repo: &gix::Repository,
    tip: gix::ObjectId,
    hidden: gix::ObjectId,
) -> (usize, bool) {
    let Ok(walk) = repo.rev_walk([tip]).with_hidden([hidden]).all() else {
        return (0, false);
    };
    let mut n = 0;
    for info in walk {
        if info.is_err() {
            break;
        }
        n += 1;
        if n >= COUNT_MAX {
            return (n, true);
        }
    }
    (n, false)
}

/// The stage-0 entries of the index that are the root's to show: path to blob id. Conflicted paths (any stage above
/// 0) are collected as found, and returned too, whatever the call may show of them: the index owns them, so the walk
/// for untracked files must not find them again. A submodule is a commit, not a file, and is left out.
fn tracked_paths(
    r: &Repo,
    index: &gix::worktree::Index,
    f: &mut Found,
) -> (BTreeMap<String, TrackedEntry>, BTreeSet<String>) {
    let mut out = BTreeMap::new();
    let mut seen_conflict = BTreeSet::new();
    for e in index.entries() {
        let Ok(path) = std::str::from_utf8(e.path(index)) else {
            continue;
        };
        if !r.within(path) || e.mode.is_submodule() {
            continue;
        }
        if e.stage_raw() != 0 {
            if seen_conflict.insert(path.to_string()) {
                match r.check(path) {
                    Ok(()) => f.conflicted.push(path.to_string()),
                    Err(why) => f.not_shown.add(path, why),
                }
            }
            continue;
        }
        out.insert(
            path.to_string(),
            TrackedEntry {
                id: e.id,
                size: e.stat.size,
                mtime: (e.stat.mtime.secs, e.stat.mtime.nsecs),
                ctime: (e.stat.ctime.secs, e.stat.ctime.nsecs),
                ino: e.stat.ino,
                skip: e.flags.contains(gix::index::entry::Flags::SKIP_WORKTREE),
            },
        );
    }
    (out, seen_conflict)
}

/// What the status keeps of an index entry: its blob and the stat it was recorded with, as git compares it (size, the
/// modified and changed times to the nanosecond, and the inode).
struct TrackedEntry {
    id: gix::ObjectId,
    size: u32,
    mtime: (u32, u32),
    ctime: (u32, u32),
    ino: u32,
    /// A sparse checkout's entry that is not in the working tree on purpose.
    skip: bool,
}

/// Staged: the index against the head's tree, by path and blob.
fn staged(r: &Repo, tracked: &BTreeMap<String, TrackedEntry>, head: &Head, f: &mut Found) {
    let in_head = match head {
        Head::Unborn(_) => BTreeMap::new(),
        _ => tree_blobs(&r.repo, "HEAD", r.prefix.as_deref()).unwrap_or_default(),
    };
    for (path, e) in tracked {
        let letter = match in_head.get(path) {
            None => 'A',
            Some(id) if *id != e.id => 'M',
            Some(_) => continue,
        };
        match r.check(path) {
            Ok(()) => f.staged.push((letter, path.clone())),
            Err(why) => f.not_shown.add(path, why),
        }
    }
    for path in in_head.keys().filter(|p| !tracked.contains_key(*p)) {
        // Deleted in the index, unless it is a conflicted path (which `conflicted` holds).
        if f.conflicted.contains(path) {
            continue;
        }
        match r.check(path) {
            Ok(()) => f.staged.push(('D', path.clone())),
            Err(why) => f.not_shown.add(path, why),
        }
    }
    f.staged.sort_by(|a, b| a.1.cmp(&b.1));
}

/// Unstaged: each tracked file against the index, by git's stat shortcut and then by its bytes.
fn unstaged(r: &Repo, tracked: &BTreeMap<String, TrackedEntry>, lim: Limits, f: &mut Found) {
    let started = Instant::now();
    let written = fs::metadata(r.repo.index_path())
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(u32::MAX, |d| d.as_secs() as u32);
    let mut real_dirs = BTreeMap::new();
    let mut unlooked = 0usize;
    for (n, (path, e)) in tracked.iter().enumerate() {
        if e.skip {
            continue;
        }
        if n % 64 == 0 && started.elapsed() >= lim.scan {
            unlooked = tracked.len() - n;
            break;
        }
        if let Err(why) = r.check(path) {
            f.not_shown.add(path, why);
            continue;
        }
        match worktree_vs_index(&r.wd, path, e, written, &mut real_dirs) {
            Wt::Same => {}
            Wt::Modified => f.unstaged.push(('M', path.clone())),
            Wt::Deleted => f.unstaged.push(('D', path.clone())),
            Wt::Unverified => f.unstaged.push(('?', path.clone())),
        }
    }
    if unlooked > 0 {
        f.stopped.push(format!(
            "the check of tracked files stopped at its time limit of {} s, with {} not looked at",
            lim.scan.as_secs().max(1),
            sys::count(unlooked as u64, "file", "files")
        ));
    }
}

/// How a tracked file stands in the working tree.
enum Wt {
    Same,
    Modified,
    Deleted,
    /// Its stat moved and it is too large (or unreadable) to compare.
    Unverified,
}

fn worktree_vs_index(
    wd: &Path,
    path: &str,
    e: &TrackedEntry,
    written: u32,
    real_dirs: &mut BTreeMap<PathBuf, bool>,
) -> Wt {
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::MetadataExt;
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
            return Wt::Deleted;
        }
    }
    let md = match fs::symlink_metadata(&full) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Wt::Deleted,
        Err(_) => return Wt::Unverified,
    };
    if md.is_dir() {
        return Wt::Modified;
    }
    // Git's own shortcut: the stat it recorded, whole, and an entry written before the index was (a file changed in
    // the second the index was written cannot be told by its stat). Anything else is compared by its bytes.
    let same_stat = md.len() as u32 == e.size
        && (md.mtime() as u32, md.mtime_nsec() as u32) == e.mtime
        && (md.ctime() as u32, md.ctime_nsec() as u32) == e.ctime
        && md.ino() as u32 == e.ino;
    if same_stat && e.mtime.0 < written {
        return Wt::Same;
    }
    if md.len() > HASH_MAX {
        return Wt::Unverified;
    }
    let data = if md.file_type().is_symlink() {
        fs::read_link(&full)
            .map(|p| p.as_os_str().as_bytes().to_vec())
            .ok()
    } else {
        crate::fs::read_regular(&full, HASH_MAX, false).ok()
    };
    let Some(data) = data else {
        return Wt::Unverified;
    };
    match gix::objs::compute_hash(gix::hash::Kind::Sha1, gix::objs::Kind::Blob, &data) {
        Ok(id) if id == e.id => Wt::Same,
        _ => Wt::Modified,
    }
}

/// Untracked: the working tree's files that are in no index entry and in no ignore file, a directory with none
/// tracked inside it as one `dir/` and a nested repository as `dir/` too.
fn untracked_files(
    r: &Repo,
    tracked: &BTreeMap<String, TrackedEntry>,
    conflicted: &BTreeSet<String>,
    lim: Limits,
    f: &mut Found,
) {
    let top = match &r.prefix {
        Some(pre) => r.wd.join(pre),
        None => r.wd.clone(),
    };
    let mut tracked_dirs: BTreeSet<&str> = tracked
        .keys()
        .chain(conflicted)
        .flat_map(|p| p.match_indices('/').map(move |(i, _)| &p[..i]))
        .collect();
    // A root inside a larger repository is its own top: nothing is collapsed into the directories above it.
    if let Some(pre) = r.prefix.as_deref() {
        tracked_dirs.insert(pre);
        tracked_dirs.extend(pre.match_indices('/').map(|(i, _)| &pre[..i]));
    }
    let started = Instant::now();
    let nested = Arc::new(Mutex::new(Vec::<PathBuf>::new()));
    let pruned = Arc::new(Mutex::new(Vec::<PathBuf>::new()));
    let (floor, kept, cut) = (r.floor.clone(), nested.clone(), pruned.clone());
    let mut w = ignore::WalkBuilder::new(&top);
    w.hidden(false)
        .git_ignore(true)
        .git_global(false)
        .git_exclude(true)
        .parents(true)
        .require_git(false)
        .filter_entry(move |e| {
            if e.file_name() == ".git" {
                return false;
            }
            if floor.iter().any(|fl| crate::paths::within(e.path(), fl)) {
                cut.lock().unwrap().push(e.path().to_path_buf());
                return false;
            }
            // A directory with a `.git` of its own is another repository: shown whole, never entered.
            if e.depth() > 0
                && e.file_type().is_some_and(|t| t.is_dir())
                && e.path().join(".git").exists()
            {
                kept.lock().unwrap().push(e.path().to_path_buf());
                return false;
            }
            true
        });
    let (mut seen, mut found): (u64, BTreeSet<String>) = (0, BTreeSet::new());
    for e in w.build().flatten() {
        seen += 1;
        if seen > lim.walk || (seen % 256 == 0 && started.elapsed() >= lim.scan) {
            f.stopped.push(format!(
                "the walk for untracked files stopped at its limit of {} entries or {} s, so there may be more",
                sys::grouped(lim.walk),
                lim.scan.as_secs().max(1)
            ));
            break;
        }
        if !e.file_type().is_some_and(|t| t.is_file() || t.is_symlink()) {
            continue;
        }
        let rel = rel_of(&r.wd, e.path());
        if tracked.contains_key(&rel) || conflicted.contains(&rel) {
            continue;
        }
        found.insert(collapse(&rel, &tracked_dirs));
    }
    // A floor entry counts once, unless a tracked path under it already did.
    for p in pruned.lock().unwrap().iter() {
        let rel = rel_of(&r.wd, p);
        let under = format!("{rel}/");
        if !f
            .not_shown
            .floor
            .iter()
            .any(|c| *c == rel || c.starts_with(&under))
        {
            f.not_shown.add(&rel, crate::git::Out::Floor);
        }
    }
    for p in nested.lock().unwrap().iter() {
        let rel = format!("{}/", rel_of(&r.wd, p));
        if !tracked_dirs.contains(rel.trim_end_matches('/')) {
            found.insert(rel);
        }
    }
    for path in found {
        match r.check(path.trim_end_matches('/')) {
            Ok(()) => f.untracked.push(path),
            Err(why) => f.not_shown.add(&path, why),
        }
    }
}

/// `p` relative to the working tree, with `/` separators.
fn rel_of(wd: &Path, p: &Path) -> String {
    p.strip_prefix(wd)
        .unwrap_or(p)
        .to_string_lossy()
        .replace('\\', "/")
}

/// An untracked file as git shows it: the topmost directory above it with no tracked file in it, as `dir/`, else
/// the file.
fn collapse(rel: &str, tracked_dirs: &BTreeSet<&str>) -> String {
    for (i, _) in rel.match_indices('/') {
        if !tracked_dirs.contains(&rel[..i]) {
            return format!("{}/", &rel[..i]);
        }
    }
    rel.to_string()
}

/// A merge, rebase, cherry-pick, revert or bisect in progress, in words: what git's own files say.
fn in_progress(repo: &gix::Repository) -> Option<&'static str> {
    let dir = repo.git_dir();
    [
        ("rebase-merge", "a rebase is in progress"),
        ("rebase-apply", "a rebase or an `am` is in progress"),
        ("MERGE_HEAD", "a merge is in progress"),
        ("CHERRY_PICK_HEAD", "a cherry-pick is in progress"),
        ("REVERT_HEAD", "a revert is in progress"),
        ("BISECT_LOG", "a bisect is in progress"),
    ]
    .into_iter()
    .find(|(f, _)| dir.join(f).exists())
    .map(|(_, said)| said)
}

// ---------------------------------------------------------------- what is said

/// A name or a path from the repository, as one line, cut through the call's cutter.
fn shown(ctx: &ToolCtx, s: &str) -> String {
    let one = sys::clean(s);
    let (head, cut) = ctx.cut.get().head(&one, NAME_CHARS);
    format!("{head}{}", if cut { "…" } else { "" })
}

fn render(
    ctx: &ToolCtx,
    r: &Repo,
    head: &Head,
    up: &Upstream,
    state: Option<&str>,
    f: &mut Found,
    max: usize,
) -> ToolOutput {
    f.unstaged.sort_by(|a, b| a.1.cmp(&b.1));
    f.untracked.sort();
    f.conflicted.sort();
    let mut lines: Vec<String> = r.note().into_iter().collect();
    lines.push(head_words(ctx, head));
    lines.push(upstream_words(ctx, up));
    if let Some(s) = state {
        lines.push(format!("State: {s}"));
    }
    let counts = [
        f.staged.len(),
        f.unstaged.len(),
        f.untracked.len(),
        f.conflicted.len(),
    ];
    if counts.iter().all(|n| *n == 0) && f.stopped.is_empty() {
        lines.push("Working tree clean.".into());
    }
    let rows = |g: &[Row]| {
        g.iter()
            .map(|(l, p)| format!("  {l} {}", shown(ctx, p)))
            .collect::<Vec<_>>()
    };
    let plain = |g: &[String]| {
        g.iter()
            .map(|p| format!("  {}", shown(ctx, p)))
            .collect::<Vec<_>>()
    };
    group(
        &mut lines,
        "Conflicted",
        counts[3],
        plain(&f.conflicted),
        max,
    );
    group(&mut lines, "Staged", counts[0], rows(&f.staged), max);
    group(&mut lines, "Unstaged", counts[1], rows(&f.unstaged), max);
    group(&mut lines, "Untracked", counts[2], plain(&f.untracked), max);
    if f.unstaged.iter().any(|(l, _)| *l == '?') {
        lines.push(format!(
            "[? is a tracked file whose stat moved and which is too large to compare ({}), or could not be read]",
            sys::size(HASH_MAX)
        ));
    }
    lines.extend(f.not_shown.line().map(|l| format!("[{l}]")));
    lines.extend(f.stopped.iter().map(|s| format!("[{s}]")));
    let mut meta = json!({
        "repo": r.wd.to_string_lossy(), "head": head_json(head), "upstream": upstream_json(up),
        "staged": counts[0], "unstaged": counts[1], "untracked": counts[2], "conflicted": counts[3],
        "stopped": f.stopped.len(),
    });
    r.annotate(&mut meta, &f.not_shown);
    ToolOutput {
        text: lines.join("\n"),
        meta,
    }
}

fn head_words(ctx: &ToolCtx, head: &Head) -> String {
    match head {
        Head::Branch(n, _) => format!("On branch {}", shown(ctx, n)),
        Head::Unborn(n) => format!("On branch {}, with no commits yet", shown(ctx, n)),
        Head::Detached(id) => format!("HEAD detached at {id}"),
    }
}

fn upstream_words(ctx: &ToolCtx, up: &Upstream) -> String {
    match up {
        Upstream::None => "Upstream: none set".into(),
        Upstream::Missing(n) => format!(
            "Upstream: {} (its tracking ref is not here: not fetched, or deleted)",
            shown(ctx, n)
        ),
        Upstream::At {
            name,
            ahead: 0,
            behind: 0,
            capped: false,
        } => {
            format!("Upstream: {} (up to date)", shown(ctx, name))
        }
        Upstream::At {
            name,
            ahead,
            behind,
            capped,
        } => format!(
            "Upstream: {}: ahead {}{}, behind {}{}",
            shown(ctx, name),
            if *capped && *ahead >= COUNT_MAX {
                "at least "
            } else {
                ""
            },
            ahead,
            if *capped && *behind >= COUNT_MAX {
                "at least "
            } else {
                ""
            },
            behind
        ),
    }
}

/// One group: its heading with its count, the first `max` rows, and what was left out.
fn group(lines: &mut Vec<String>, name: &str, n: usize, rows: Vec<String>, max: usize) {
    if n == 0 {
        return;
    }
    lines.push(format!("{name} ({n}):"));
    lines.extend(rows.into_iter().take(max));
    if n > max {
        lines.push(format!(
            "  … and {} more, in path order: git_status with a higher max (to {MAX_CEILING}) lists them",
            n - max
        ));
    }
}

fn head_json(head: &Head) -> Value {
    match head {
        Head::Branch(n, id) => json!({"branch": n, "commit": id}),
        Head::Unborn(n) => json!({"branch": n, "unborn": true}),
        Head::Detached(id) => json!({"detached": id}),
    }
}

fn upstream_json(up: &Upstream) -> Value {
    match up {
        Upstream::None => Value::Null,
        Upstream::Missing(n) => json!({"name": n, "missing": true}),
        Upstream::At {
            name,
            ahead,
            behind,
            capped,
        } => {
            json!({"name": name, "ahead": ahead, "behind": behind, "capped": capped})
        }
    }
}

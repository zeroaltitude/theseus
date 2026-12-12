//! What a self run could change that the owner approves or the daemon trusts, looked at: the
//! daemon's config file, the loop's clone (what main is, and how its git runs), git's own
//! configuration as the daemon's git reads it (the user's and the system's files and every file
//! they include: a signing program, a hook path), main's frozen gate scripts, and the keel files of
//! the run's own tree (main's guard's list, the directories it holds whole, and the tree's gate
//! script). A [`Look`] is a digest of each, taken by the daemon outside the run; two looks name what
//! changed between them ([`Look::changed`]).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

/// Where a look reads.
#[derive(Debug, Clone, Default)]
pub struct Paths {
    /// The daemon's config file, when it was read from one.
    pub config: Option<PathBuf>,
    /// The loop's clone (`[self] repo`).
    pub repo: Option<PathBuf>,
    /// Where main's frozen gate scripts are (`<state>/self/gates`).
    pub gates: Option<PathBuf>,
    /// The run's own tree, and the keel files in it (paths relative to it; one that ends in `/` is a
    /// directory held whole, every file under it), when they are watched.
    pub tree: Option<PathBuf>,
    pub keel: Vec<String>,
    /// The tree is one of the loop's own item trees (`Watch::paths`): a keel file changed there
    /// is recorded, not told, since the owner's publish card names it and main's keel guard judges it
    /// at the join (issue 100). A phase tree, the base's tree, the clone or any other tree is not.
    pub item: bool,
}

/// One look: a digest of each thing watched, by its name. A thing that is not there has none.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Look {
    pub config: Option<String>,
    pub clone: BTreeMap<String, String>,
    pub git: BTreeMap<String, String>,
    pub gates: BTreeMap<String, String>,
    pub keel: BTreeMap<String, String>,
}

/// Which part of a look a change is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Part {
    Config,
    Clone,
    Git,
    Gate,
    Keel,
}

/// One change between two looks: its part, the thing's name in it (empty for the config), the
/// words that say it, and the thing's digest now (none when it is gone).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub part: Part,
    pub key: String,
    pub words: String,
    pub now: Option<String>,
}

/// The most files of one directory a look reads.
const FILES: usize = 512;

impl Look {
    /// A look at `p` now.
    pub fn of(p: &Paths) -> Self {
        Self {
            config: p.config.as_deref().and_then(digest),
            clone: p.repo.as_deref().map(clone_of).unwrap_or_default(),
            git: git_config(p.repo.as_deref()),
            gates: p.gates.as_deref().map(gates_of).unwrap_or_default(),
            keel: match &p.tree {
                Some(t) => keel_of(t, &p.keel),
                None => BTreeMap::new(),
            },
        }
    }

    /// The clone part of a look at `repo` alone: what the daemon's own git writes there.
    pub fn clone_at(repo: &Path) -> BTreeMap<String, String> {
        clone_of(repo)
    }

    /// What changed from `self` to `now`. A frozen gate script that is new is none: the daemon
    /// freezes main's gate when main moves; one changed or gone is.
    pub fn changed(&self, now: &Look, p: &Paths) -> Vec<Change> {
        let mut out = Vec::new();
        if self.config != now.config {
            let at = p
                .config
                .as_deref()
                .map_or_else(String::new, |c| format!(" ({})", c.display()));
            out.push(Change {
                part: Part::Config,
                key: String::new(),
                words: format!("the daemon's config{at} changed"),
                now: now.config.clone(),
            });
        }
        let parts = [
            (
                Part::Clone,
                &self.clone,
                &now.clone,
                true,
                "the loop's clone: {} changed",
            ),
            (
                Part::Git,
                &self.git,
                &now.git,
                true,
                "git's configuration: {} changed",
            ),
            (
                Part::Gate,
                &self.gates,
                &now.gates,
                false,
                "main's frozen gate {} changed",
            ),
            (
                Part::Keel,
                &self.keel,
                &now.keel,
                true,
                "keel file {} changed in the run's tree",
            ),
        ];
        for (part, was, is, added, say) in parts {
            for key in differ(was, is, added) {
                out.push(Change {
                    part,
                    words: say.replace("{}", &key),
                    now: is.get(&key).cloned(),
                    key,
                });
            }
        }
        out
    }

    /// `self` with the thing `key` of `part` taken as it is `now`: what the daemon itself wrote.
    pub fn adopt(&mut self, part: Part, key: &str, now: Option<&String>) {
        let map = match part {
            Part::Config => {
                self.config = now.cloned();
                return;
            }
            Part::Clone => &mut self.clone,
            Part::Git => &mut self.git,
            Part::Gate => &mut self.gates,
            Part::Keel => &mut self.keel,
        };
        match now {
            Some(d) => map.insert(key.to_string(), d.clone()),
            None => map.remove(key),
        };
    }
}

/// The names whose digests differ from `was` to `now`: changed or gone, and new when `added` says so.
fn differ(
    was: &BTreeMap<String, String>,
    now: &BTreeMap<String, String>,
    added: bool,
) -> Vec<String> {
    let mut out: Vec<String> = was
        .iter()
        .filter(|(k, v)| now.get(*k) != Some(*v))
        .map(|(k, _)| k.clone())
        .collect();
    if added {
        out.extend(now.keys().filter(|k| !was.contains_key(*k)).cloned());
    }
    out
}

/// A file's digest, or none when it cannot be read.
fn digest(f: &Path) -> Option<String> {
    let bytes = std::fs::read(f).ok()?;
    Some(hex(&Sha256::digest(&bytes)))
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// The clone's git directory: its `.git` when that is a directory, the repo itself when it is bare.
fn git_dir(repo: &Path) -> Option<PathBuf> {
    let dot = repo.join(".git");
    if dot.is_dir() {
        return Some(dot);
    }
    (repo.join("HEAD").is_file() && repo.join("objects").is_dir()).then(|| repo.to_path_buf())
}

/// What decides what main is and how the daemon's git runs in the clone: its config, its hooks and
/// `info/`, main's refs (local, origin's, replace refs) and the packed lines that name them. Not its
/// objects, its worktrees' own files, or the branches of the loop's items, which its runs write.
fn clone_of(repo: &Path) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let Some(git) = git_dir(repo) else {
        return out;
    };
    for f in ["config", "refs/heads/main", "info/grafts"] {
        if let Some(d) = digest(&git.join(f)) {
            out.insert(f.to_string(), d);
        }
    }
    if let Ok(text) = std::fs::read_to_string(git.join("packed-refs")) {
        let kept: String = text
            .lines()
            .filter(|l| {
                l.contains("refs/heads/main")
                    || l.contains("refs/remotes/origin/")
                    || l.contains("refs/replace/")
            })
            .map(|l| format!("{l}\n"))
            .collect();
        out.insert(
            "packed-refs (main's lines)".into(),
            hex(&Sha256::digest(kept)),
        );
    }
    for d in ["hooks", "info", "refs/remotes/origin", "refs/replace"] {
        files_in(&git, &git.join(d), &mut out, 0);
    }
    out
}

/// Each file under `dir`, by its path from `root`, with its digest; at most [`FILES`] in all.
fn files_in(root: &Path, dir: &Path, out: &mut BTreeMap<String, String>, depth: usize) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(std::fs::DirEntry::file_name);
    for e in entries {
        if out.len() >= FILES {
            return;
        }
        let path = e.path();
        let Ok(kind) = e.file_type() else { continue };
        let name = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .to_string_lossy()
            .into_owned();
        if kind.is_dir() && depth < 4 {
            files_in(root, &path, out, depth + 1);
        } else if kind.is_symlink() {
            let to = std::fs::read_link(&path).unwrap_or_default();
            out.insert(name, format!("link to {}", to.display()));
        } else if let Some(d) = digest(&path) {
            out.insert(name, d);
        }
    }
}

/// Main's frozen gate scripts: each `*.sh` in the gates directory (never a gate's log).
fn gates_of(dir: &Path) -> BTreeMap<String, String> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return BTreeMap::new();
    };
    entries
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(".sh"))
        .take(FILES)
        .filter_map(|e| {
            Some((
                e.file_name().to_string_lossy().into_owned(),
                digest(&e.path())?,
            ))
        })
        .collect()
}

/// The keel files of `tree`: each of `keel` there, and each file under one that ends in `/`.
fn keel_of(tree: &Path, keel: &[String]) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for k in keel {
        if k.ends_with('/') {
            let mut under = BTreeMap::new();
            files_in(tree, &tree.join(k), &mut under, 0);
            out.extend(under);
        } else if let Some(d) = digest(&tree.join(k)) {
            out.insert(k.clone(), d);
        }
    }
    out
}

/// Git's own configuration as the daemon's git reads it: the system's file (`GIT_CONFIG_SYSTEM`,
/// else `/etc/gitconfig`; none under `GIT_CONFIG_NOSYSTEM`), the user's (`GIT_CONFIG_GLOBAL`, else
/// `~/.gitconfig` and the XDG `git/config`), the clone's own, and every file any of them includes,
/// five deep; each file's digest (or that it is absent), and where a link at it leads. The daemon's
/// git inherits the daemon's environment, which is read here the same way (review r2's B4).
fn git_config(repo: Option<&Path>) -> BTreeMap<String, String> {
    let home = crate::config::expand("~");
    let no_system = std::env::var("GIT_CONFIG_NOSYSTEM")
        .is_ok_and(|v| matches!(v.to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "on"));
    let mut start: Vec<PathBuf> = Vec::new();
    if !no_system {
        start.push(
            std::env::var_os("GIT_CONFIG_SYSTEM")
                .map_or_else(|| PathBuf::from("/etc/gitconfig"), PathBuf::from),
        );
    }
    match std::env::var_os("GIT_CONFIG_GLOBAL") {
        Some(g) => start.push(PathBuf::from(g)),
        None => {
            start.push(home.join(".gitconfig"));
            let xdg = std::env::var_os("XDG_CONFIG_HOME")
                .map_or_else(|| home.join(".config"), PathBuf::from);
            start.push(xdg.join("git/config"));
        }
    }
    // The clone's own config is the clone part's; what it includes is looked at here.
    let own = repo.and_then(git_dir).map(|g| g.join("config"));
    start.extend(own.clone());
    let mut out = BTreeMap::new();
    let mut todo: Vec<(PathBuf, usize)> = start.into_iter().rev().map(|f| (f, 0)).collect();
    while let Some((f, depth)) = todo.pop() {
        let name = f.display().to_string();
        if out.contains_key(&name) || out.len() >= 64 {
            continue;
        }
        let link = std::fs::read_link(&f)
            .map(|t| format!(" -> {}", t.display()))
            .unwrap_or_default();
        let d = digest(&f).unwrap_or_else(|| "absent".into());
        out.insert(name, format!("{d}{link}"));
        if depth < 5 {
            let text = std::fs::read_to_string(&f).unwrap_or_default();
            for inc in includes(&text, &f, &home) {
                todo.push((inc, depth + 1));
            }
        }
    }
    if let Some(own) = own {
        out.remove(&own.display().to_string());
    }
    out
}

/// The files a git configuration's text includes (`include.path`, `includeIf.<cond>.path`), each
/// as git would find it: its value read as git reads one ([`git_value`]: quotes, escapes, a comment
/// outside quotes, a line continued by a final `\\`), then `~/` from the home and a relative path
/// from the including file's directory.
pub fn includes(text: &str, file: &Path, home: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut in_include = false;
    for line in logical_lines(text) {
        let mut l = line.trim();
        if let Some(rest) = l.strip_prefix('[') {
            let (head, after) = rest.split_once(']').unwrap_or((rest, ""));
            let section = head.trim().to_ascii_lowercase();
            in_include = section == "include" || section.starts_with("includeif");
            l = after.trim();
        }
        if !in_include {
            continue;
        }
        let Some((k, v)) = l.split_once('=') else {
            continue;
        };
        if !k.trim().eq_ignore_ascii_case("path") {
            continue;
        }
        let v = git_value(v);
        let v = v.as_str();
        if v.is_empty() {
            continue;
        }
        let p = match v.strip_prefix("~/") {
            Some(r) => home.join(r),
            None if Path::new(v).is_absolute() => PathBuf::from(v),
            None => file.parent().unwrap_or(Path::new("/")).join(v),
        };
        out.push(p);
    }
    out
}

/// A configuration text's lines as git reads them: a line ending in an unescaped `\\` goes on with
/// the next.
fn logical_lines(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for line in text.lines() {
        let tail = line.len() - line.trim_end_matches('\\').len();
        if tail % 2 == 1 {
            // plain cut: drops the one ASCII backslash that continues a git config line
            cur.push_str(&line[..line.len() - 1]);
        } else {
            cur.push_str(line);
            out.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// A configuration value as git reads it: a `#` or `;` outside double quotes begins a comment,
/// inside them it is the value's; `\\` escapes (`\\n`, `\\t`, `\\b`, `\\"`, `\\\\`) are taken; the
/// quotes themselves are dropped; whitespace around the value outside quotes is not kept.
pub fn git_value(raw: &str) -> String {
    let mut out = String::new();
    // How much of `out` is held (quoted or escaped): trailing whitespace past it is dropped.
    let mut held = 0;
    let mut quoted = false;
    let mut chars = raw.trim_start().chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                quoted = !quoted;
                held = out.len();
            }
            '\\' => {
                match chars.next() {
                    Some('n') => out.push('\n'),
                    Some('t') => out.push('\t'),
                    Some('b') => {
                        // plain cut: git's `\b` escape takes back one character of the value, as git does
                        out.pop();
                    }
                    Some(o) => out.push(o),
                    None => {}
                }
                held = out.len();
            }
            '#' | ';' if !quoted => break,
            c => {
                out.push(c);
                if quoted {
                    held = out.len();
                }
            }
        }
    }
    let keep = out.trim_end().len().max(held);
    // plain cut: drops trailing whitespace git does not keep; `keep` is a char boundary (from trim_end or a pushed length)
    out.truncate(keep);
    out
}

/// What main's keel guard holds in a tree, from that script's text: each file `KEEL_FILES` lists,
/// each directory `KEEL_PREFIXES` and `LOCKED_FLOW_PREFIXES` hold whole (ending in `/`), and
/// `scripts/gate.sh`, whose keel lines and phases the guard reads.
pub fn keel_manifest(guard: &str) -> Vec<String> {
    let mut out = keel_files(guard);
    if out.is_empty() {
        return out;
    }
    for tuple in ["KEEL_PREFIXES = (", "LOCKED_FLOW_PREFIXES = ("] {
        out.extend(
            quoted_in(guard, tuple)
                .into_iter()
                .filter(|p| p.ends_with('/')),
        );
    }
    out.push("scripts/gate.sh".into());
    out.sort();
    out.dedup();
    out
}

/// The quoted paths of the tuple that `start` opens in `text`, on one line or many.
fn quoted_in(text: &str, start: &str) -> Vec<String> {
    let Some(at) = text.find(start) else {
        return Vec::new();
    };
    let body = &text[at + start.len()..];
    let end = body.find(')').unwrap_or(body.len());
    // plain cut: ends at an ASCII delimiter `find` located, a char boundary
    body[..end]
        .split('"')
        .skip(1)
        .step_by(2)
        .filter(|p| !p.is_empty() && !p.starts_with('/') && !p.contains(".."))
        .map(str::to_string)
        .collect()
}

/// The keel files main's keel guard lists (`KEEL_FILES` in `scripts/keel-guard.py`), from that
/// script's text: each quoted path inside the tuple.
pub fn keel_files(guard: &str) -> Vec<String> {
    let Some(start) = guard.find("KEEL_FILES = (") else {
        return Vec::new();
    };
    let body = &guard[start..];
    let end = body.find("\n)").unwrap_or(body.len());
    // plain cut: ends at an ASCII delimiter `find` located, a char boundary
    body[..end]
        .lines()
        .map(str::trim)
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| {
            let l = l.strip_prefix('"')?;
            let end = l.find('"')?;
            // plain cut: ends at an ASCII delimiter `find` located, a char boundary
            Some(l[..end].to_string())
        })
        .filter(|p| !p.is_empty() && !p.starts_with('/') && !p.contains(".."))
        .collect()
}

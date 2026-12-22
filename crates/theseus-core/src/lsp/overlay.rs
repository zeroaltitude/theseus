//! Another checkout's changed files, laid over a served one for a question (issue 144).
//!
//! A warm server knows the served checkout, which a timer keeps at main. A question about another checkout of the
//! same repository (a lane, a worktree, a self build's tree) is about main plus that checkout's changes, and those are
//! exactly the files a session is working on. So, for the length of the question, the server is given that
//! checkout's text of each changed file as an open document at the served path ([`Plan`], [`Board::hold`]), asked,
//! and its answers are shown at the checkout's paths (`mirror`).
//!
//! - **What differs** is read natively from the two working trees (`theseus_tools::worktree`): each file by its git
//!   blob id, from the index where git's stat shortcut holds, hashed where it does not, untracked files included.
//!   Changed, added and removed files are laid over (a removed one as an empty text); what the server cannot be given
//!   this way is not, and every answer names it in one line ([`Plan::not_laid`]).
//! - **For ty and TypeScript through a view** (issue 154, measured): their broker gives them a tree of its own, where a
//!   file only the other checkout has is a file, and one it removed is not there (`Client::gone`), since ty resolves no
//!   import of a file that is not on disk, and an emptied file still stands before the one that took its place. A broker
//!   with no view keeps the rule of the byte-identical file (`mirror`). Their project settings (`pyproject.toml`,
//!   `tsconfig.json`, `package.json`) are laid over as any file; a lock file is named, since what is installed is the
//!   served checkout's (`lang`).
//! - **What is never laid over** (measured on rust-analyzer 1.98.1, `docs/design/language-servers.md`): a manifest or
//!   lock file, a build script, any file of a proc-macro crate, and a new file where Cargo would see a new target. A
//!   server builds and runs build scripts and macros from the served checkout's own build of reviewed main: an
//!   overlaid build script or macro source is never built or run, so answers about what it makes would be main's,
//!   and a manifest's change makes the server reload the workspace.
//! - **One set at a time, per server** ([`Laid`]): a question takes the server's gate for reading when what is laid
//!   over is what it needs, and for writing to change it first; questions that need the same set share it. So two
//!   checkouts' questions never see each other's files, and the server is put back on main before a question that
//!   needs main is asked. A set stays laid over after its question: the next question from the same checkout finds
//!   it there (a change of set costs one re-analysis of the changed crates and those that use them, 13 s on this
//!   repository for a theseus-core file, then the usual milliseconds).
//! - **Put back** by giving each document its file's text again and leaving it open (`Client::release`), never by a
//!   close alone: rust-analyzer drops a closed file until it reads it again, and a question in that moment is
//!   answered without it.
//! - **Bounded**: past [`MOST_FILES`] files or [`MOST_BYTES`] of text, a checkout is not laid over, and its answers are
//!   main's where a file is the same, as before (`mirror`).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use theseus_tools::worktree::{self, Change, Commit, Id};

use super::lang::Lang;
use super::readable::MAX_FILE_BYTES;
use super::{lock, Board, Entry, Live};

/// The most files one question lays over.
pub(super) const MOST_FILES: usize = 200;

/// The most text one question lays over.
pub(super) const MOST_BYTES: u64 = 16 << 20;

/// How long a plan is reused by what may not wait (a grep's or a read's pointers), review r1, S6.
const PLAN_FRESH: std::time::Duration = std::time::Duration::from_secs(3);

/// What the gate records of a document while it is being changed: no plan's id, so a change cut short is done again.
const UNKNOWN: &str = "?";

/// How long reading a working tree may take, each part.
const SCAN: Duration = Duration::from_secs(2);

/// The most entries the walk for untracked files looks at.
const WALK: u64 = 200_000;

/// The most commits walked to find a served checkout's first one.
const HISTORY: usize = 2_000_000;

/// What a server has laid over its served checkout now: each document's path under the served root, and the blob id
/// (hex) of the text it holds; none for one emptied, a file the other checkout removed.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Laid {
    pub(super) of: BTreeMap<PathBuf, Option<String>>,
}

/// A server's gate: what is laid over it, behind a lock a question holds for its length.
pub(crate) type Gate = Arc<tokio::sync::RwLock<Laid>>;

/// The gate a question holds: read, on the set it needs.
pub(crate) type Held = tokio::sync::OwnedRwLockReadGuard<Laid>;

/// One file a question lays over.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Lay {
    /// Its file in the other checkout; none for a file that checkout removed.
    pub(super) from: Option<PathBuf>,
    /// Its blob id (hex) when the plan was made; none for a removed file.
    pub(super) id: Option<String>,
}

/// What a question about another checkout lays over, and what it cannot.
#[derive(Debug, Default, Clone)]
pub(crate) struct Plan {
    /// By the path under the served root.
    pub(super) lay: BTreeMap<PathBuf, Lay>,
    /// Every changed file the server reads or that changes how it reads (a manifest), by its path in the working tree.
    pub(super) changed: BTreeSet<String>,
    /// The changed files not laid over, and why, by the path in the working tree.
    pub(super) not_laid: BTreeMap<String, &'static str>,
    /// What a limit left unread, in words.
    pub(super) cut: Option<String>,
    /// More than one question lays over: the count of changed files.
    pub(super) too_many: Option<usize>,
}

impl Plan {
    /// Whether the file at `rel` (in the working tree) is one the server answers about as this checkout has it: laid
    /// over, or not changed at all. Never for a plan cut short, whose unchanged files are not known.
    pub(super) fn answers(&self, rel: &str) -> Option<bool> {
        if self.too_many.is_some() {
            return None;
        }
        if self.changed.contains(rel) {
            return Some(!self.not_laid.contains_key(rel));
        }
        self.cut.is_none().then_some(true)
    }

    /// Whether the file at `rel` (in the working tree) is laid over: changed, and given to the server.
    pub(super) fn lays(&self, rel: &str) -> bool {
        self.too_many.is_none() && self.changed.contains(rel) && !self.not_laid.contains_key(rel)
    }

    /// The one line an answer adds for what the server was not given, or none.
    pub(super) fn note(&self, here: &Path) -> Option<String> {
        if let Some(n) = self.too_many {
            return Some(format!(
                "[{} differs from main in {n} files, more than one question lays over the server ({MOST_FILES} \
                 files, {} MB): answered from main where a file is the same]",
                here.display(),
                MOST_BYTES >> 20
            ));
        }
        let mut parts = Vec::new();
        if !self.not_laid.is_empty() {
            let mut names: Vec<String> = self
                .not_laid
                .iter()
                .take(6)
                .map(|(rel, why)| format!("{rel} ({why})"))
                .collect();
            if self.not_laid.len() > 6 {
                names.push(format!("{} more", self.not_laid.len() - 6));
            }
            parts.push(format!(
                "changed in this checkout and not given to the server, so what it says of them is main's: {}",
                names.join(", ")
            ));
        }
        if let Some(cut) = &self.cut {
            parts.push(format!("not every file was compared with main ({cut})"));
        }
        (!parts.is_empty()).then(|| format!("[{}]", parts.join("; ")))
    }

    /// What a result's meta says of it.
    pub(super) fn meta(&self) -> serde_json::Value {
        serde_json::json!({
            "laid": self.lay.len(),
            "not_laid": self.not_laid.keys().collect::<Vec<_>>(),
            "too_many": self.too_many,
            "cut": self.cut,
        })
    }
}

/// A served checkout's place in its working tree, and the first commit of its history: what another checkout must
/// hold to be of the same repository.
#[derive(Debug, Clone)]
pub(super) struct Served {
    /// The served working tree, resolved.
    pub(super) wt: PathBuf,
    /// The served root inside it (empty when they are one).
    pub(super) prefix: PathBuf,
    pub(super) first: Option<Commit>,
}

/// The served part `prefix` of the working tree `wt`: `wt` itself for an empty one (a join would add a `/`).
pub(super) fn part(wt: &Path, prefix: &Path) -> PathBuf {
    match prefix.as_os_str().is_empty() {
        true => wt.to_path_buf(),
        false => wt.join(prefix),
    }
}

/// Whether `rel` is a file `entry`'s server reads, by its extension.
fn read_by(entry: &Entry, rel: &str) -> bool {
    Path::new(rel)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| entry.extensions.iter().any(|x| x == e))
}

/// Why a changed file `rel` is not laid over, or none when it is.
fn not_laid_why(
    entry: &Entry,
    rel: &str,
    change: Change,
    in_macro: &dyn Fn(&str) -> bool,
    builds: &[String],
) -> Option<&'static str> {
    if !worktree::plain(rel) {
        return Some("not a plain path");
    }
    if let Some(why) = Lang::of(entry).never(rel) {
        return Some(why);
    }
    if change == Change::Unknown {
        return Some("not readable here, or a link");
    }
    if Lang::of(entry) == Lang::Rust {
        if rel.rsplit('/').next() == Some("build.rs") || builds.iter().any(|b| b == rel) {
            return Some("a build script");
        }
        if in_macro(rel) {
            return Some("in a proc-macro crate");
        }
        if change == Change::Added && new_target(rel) {
            return Some("a new target");
        }
    }
    None
}

/// Whether a new `.rs` file at `rel` is where Cargo finds a target by itself: a crate's `src/main.rs` or `src/lib.rs`,
/// or a file in `src/bin`, or in `examples`, `tests` or `benches` outside `src`.
pub(super) fn new_target(rel: &str) -> bool {
    let parts: Vec<&str> = rel.split('/').collect();
    let n = parts.len();
    let in_src = parts.contains(&"src");
    (n >= 2 && parts[n - 2] == "src" && matches!(parts[n - 1], "main.rs" | "lib.rs"))
        || parts.windows(2).any(|w| w == ["src", "bin"])
        || (!in_src
            && parts
                .iter()
                .any(|p| matches!(*p, "examples" | "tests" | "benches")))
}

/// What the served working tree's manifests say a server is never given: the directory (with its `/`, empty for the
/// root) of each proc-macro crate, and each build script a `package.build` names (`build.rs` is known by name). Read as
/// TOML, from the served checkout, whose builds the server uses.
fn never_given(wt: &Path, rels: &[&String]) -> (Vec<String>, Vec<String>) {
    let (mut macros, mut builds) = (Vec::new(), Vec::new());
    for rel in rels {
        let Ok(text) = std::fs::read_to_string(wt.join(rel)) else {
            continue;
        };
        let Ok(t) = text.parse::<toml::Table>() else {
            continue;
        };
        let dir = rel.trim_end_matches("Cargo.toml").to_string();
        let lib = t.get("lib").and_then(toml::Value::as_table);
        let says =
            |k: &str| lib.and_then(|l| l.get(k)).and_then(toml::Value::as_bool) == Some(true);
        if says("proc-macro") || says("proc_macro") {
            macros.push(dir.clone());
        }
        let build = t
            .get("package")
            .and_then(|p| p.get("build"))
            .and_then(toml::Value::as_str);
        if let Some(b) = build.filter(|b| worktree::plain(b)) {
            builds.push(format!("{dir}{b}"));
        }
    }
    (macros, builds)
}

impl Board {
    /// The served checkout of `entry`: its working tree, its root's place in it, and its first commit. Read once a
    /// daemon's life, and kept. Blocking: a walk of its history, the first time.
    pub(super) fn served(&self, entry: &Entry) -> Option<Served> {
        if let Some(s) = lock(&self.served).get(&entry.name) {
            return s.clone();
        }
        let root = theseus_tools::paths::canonical_best_effort(&entry.root);
        let found = worktree::checkout_of(&root).map(|wt| Served {
            prefix: root
                .strip_prefix(&wt)
                .map(Path::to_path_buf)
                .unwrap_or_default(),
            first: worktree::first_commit(&wt, HISTORY),
            wt,
        });
        // Not kept while there is no commit to know it by: the service may not have made the checkout yet.
        if found.as_ref().is_some_and(|f| f.first.is_some()) {
            lock(&self.served).insert(entry.name.clone(), found.clone());
        }
        found
    }

    /// Whether the working tree `wt` is a checkout of the repository `served` is: it holds the served history's first
    /// commit. Kept by the tree's path once asked; blocking, a few milliseconds the first time.
    pub(super) fn same_repository(&self, wt: &Path, served: &Served) -> bool {
        let Some(first) = served.first else {
            return false;
        };
        let key = (wt.to_path_buf(), first);
        if let Some(known) = lock(&self.checkouts).get(&key) {
            return *known;
        }
        let same = worktree::holds(wt, first);
        let mut all = lock(&self.checkouts);
        if all.len() > 4096 {
            all.clear();
        }
        all.insert(key, same);
        same
    }

    /// What a question about the checkout whose working tree is `here_wt` lays over `entry`'s server, which serves
    /// `served`. Blocking: two working trees read (milliseconds, by git's stat shortcut).
    pub(super) fn plan(
        &self,
        entry: &Entry,
        served: &Served,
        here_wt: &Path,
    ) -> Result<Plan, String> {
        let (prefix, lang) = (served.prefix.clone(), Lang::of(entry));
        let keep = |rel: &str| {
            (prefix.as_os_str().is_empty() || Path::new(rel).starts_with(&prefix))
                && (read_by(entry, rel) || lang.also_reads(rel))
        };
        let lim = worktree::Limits {
            scan: SCAN,
            walk: WALK,
        };
        let (base, mine) = {
            let mut h = lock(&self.hashes);
            (
                worktree::ids(&served.wt, &keep, lim, &mut h)?,
                worktree::ids(here_wt, &keep, lim, &mut h)?,
            )
        };
        let changes = worktree::differ(&base, &mine);
        let mut plan = Plan {
            cut: base.cut.or(mine.cut),
            ..Default::default()
        };
        let cargo: Vec<&String> = base
            .of
            .keys()
            .filter(|r| r.ends_with("Cargo.toml"))
            .collect();
        let (macros, builds) = never_given(&served.wt, &cargo);
        let in_macro = |rel: &str| macros.iter().any(|d| rel.starts_with(d.as_str()));
        let refused = base.refused + mine.refused;
        if refused > 0 {
            let said =
                format!("{refused} index entries whose paths are not plain names were not read");
            plan.cut = Some(match plan.cut.take() {
                Some(c) => format!("{c}; {said}"),
                None => said,
            });
        }
        let mut bytes = 0u64;
        for (rel, change) in &changes {
            plan.changed.insert(rel.clone());
            if let Some(why) = not_laid_why(entry, rel, *change, &in_macro, &builds) {
                plan.not_laid.insert(rel.clone(), why);
                continue;
            }
            let lay = match (change, mine.of.get(rel)) {
                (Change::Deleted, _) => Lay {
                    from: None,
                    id: None,
                },
                (_, Some(Id::File(id))) => {
                    bytes += std::fs::metadata(here_wt.join(rel)).map_or(0, |m| m.len());
                    Lay {
                        from: Some(here_wt.join(rel)),
                        id: Some(id.to_string()),
                    }
                }
                _ => {
                    plan.not_laid
                        .insert(rel.clone(), "not readable here, or a link");
                    continue;
                }
            };
            // Plain names (above), so both stay in their trees.
            let at = served.wt.join(rel);
            if !at.starts_with(&served.wt)
                || lay.from.as_ref().is_some_and(|f| !f.starts_with(here_wt))
            {
                plan.not_laid.insert(rel.clone(), "not a plain path");
                continue;
            }
            plan.lay.insert(at, lay);
        }
        if plan.lay.len() > MOST_FILES || bytes > MOST_BYTES {
            plan.too_many = Some(plan.changed.len());
            plan.lay.clear();
        }
        Ok(plan)
    }

    /// [`Board::plan`], or, when `fresh` is false, one made for the same checkout within [`PLAN_FRESH`]: a pointer on
    /// each result of a grep would otherwise read two working trees a file.
    pub(super) fn plan_for(
        &self,
        entry: &Entry,
        served: &Served,
        here_wt: &Path,
        fresh: bool,
    ) -> Result<Plan, String> {
        let key = (entry.name.clone(), here_wt.to_path_buf());
        if !fresh {
            if let Some((at, p)) = lock(&self.plans).get(&key) {
                if at.elapsed() < PLAN_FRESH {
                    return Ok(p.clone());
                }
            }
        }
        let p = self.plan(entry, served, here_wt)?;
        let mut all = lock(&self.plans);
        if all.len() > 256 {
            all.clear();
        }
        all.insert(key, (std::time::Instant::now(), p.clone()));
        Ok(p)
    }

    /// The gate of `live`'s server, read, with `plan`'s set laid over it: as it is when that is what is laid over,
    /// else changed to it first (the files that leave the set put back, the new ones laid over), then read.
    pub(super) async fn hold(
        &self,
        live: &Arc<Live>,
        plan: &BTreeMap<PathBuf, Lay>,
    ) -> Result<Held, String> {
        let want = Laid {
            of: plan
                .iter()
                .map(|(p, l)| (p.clone(), l.id.clone()))
                .collect(),
        };
        let r = live.gate.clone().read_owned().await;
        if *r == want {
            return Ok(r);
        }
        drop(r);
        let mut w = live.gate.clone().write_owned().await;
        if *w != want {
            // The server reads what changed: its next answer is a first one's (issue 145).
            live.changed();
            lay_over(live, &mut w, plan).await?;
        }
        Ok(w.downgrade())
    }

    /// The gate of `live`'s server, read, only if what is laid over now is `plan`'s set: for what may neither wait
    /// nor change it (the pointers on a grep's or a read's results).
    pub(super) fn hold_now(live: &Arc<Live>, plan: &BTreeMap<PathBuf, Lay>) -> Option<Held> {
        let r = live.gate.clone().try_read_owned().ok()?;
        let same = r.of.len() == plan.len() && plan.iter().all(|(p, l)| r.of.get(p) == Some(&l.id));
        same.then_some(r)
    }
}

/// Change what is laid over `live`'s server from `now` to `plan`'s set, under the gate held for writing. A file whose
/// text changed since its plan fails the question ("ask again"), with what was laid over recorded as it is.
async fn lay_over(
    live: &Arc<Live>,
    now: &mut Laid,
    plan: &BTreeMap<PathBuf, Lay>,
) -> Result<(), String> {
    let c = &live.client;
    let gone: Vec<PathBuf> = now
        .of
        .keys()
        .filter(|p| !plan.contains_key(*p))
        .cloned()
        .collect();
    for p in gone {
        // Recorded as put back only once it is.
        now.of.insert(p.clone(), Some(UNKNOWN.to_string()));
        c.release(&p).await.map_err(|e| e.to_string())?;
        now.of.remove(&p);
    }
    let mut moved = None;
    for (p, l) in plan {
        if now.of.get(p) == Some(&l.id) {
            continue;
        }
        // Not there in the other checkout, and so not in the server's view.
        if l.from.is_none() && c.has_view() {
            now.of.insert(p.clone(), Some(UNKNOWN.to_string()));
            c.gone(p).await.map_err(|e| e.to_string())?;
            now.of.insert(p.clone(), None);
            continue;
        }
        let (text, got) = match &l.from {
            None => (String::new(), None),
            Some(f) => {
                let f = f.clone();
                let read = tokio::task::spawn_blocking(move || text_of(&f))
                    .await
                    .map_err(|e| e.to_string())?;
                match read {
                    Some((t, id)) => (t, Some(id)),
                    None => (String::new(), None),
                }
            }
        };
        // Recorded as unknown before it is sent, and as what it is once it is: a failure or a cancel in between leaves a
        // record no plan matches, so the next question lays it over again (review r1, S2).
        now.of.insert(p.clone(), Some(UNKNOWN.to_string()));
        c.hold(p, text).await.map_err(|e| e.to_string())?;
        now.of.insert(p.clone(), got.clone());
        if got != l.id && moved.is_none() {
            moved = l.from.clone();
        }
    }
    match moved {
        None => Ok(()),
        Some(f) => Err(format!(
            "{} changed while it was being given to the server: ask again",
            f.display()
        )),
    }
}

/// A file's text and blob id (hex), read now: a regular file of at most the read rule's bound, valid UTF-8, never
/// through a link. Blocking.
pub(super) fn text_of(p: &Path) -> Option<(String, String)> {
    use std::io::Read;
    use std::os::unix::fs::OpenOptionsExt;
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
    let id = worktree::blob_hex(&out)?;
    Some((String::from_utf8(out).ok()?, id))
}

//! What changed in a granted repository since the last compile that read it
//! (`docs/design/project-context.md` §8, "After a grant").
//!
//! A grant names no file and no digest: it trusts the repository's
//! instruction files *as they change* ([`super::trust`]'s "What a grant is
//! not"). That is the design's "notify rather than ask", and the notice is
//! what this module is. Without it a grant is a standing permission whose
//! use leaves no trace: the text of a file edited after the grant enters
//! every request with an instruction's authority, and nothing in the block,
//! the ledger or the manifest says it is not the text the owner read when he
//! granted it.
//!
//! **The shape is the persona's, deliberately** ([`crate::persona`], whose
//! `Board::observe` and `persona.changed` row this mirrors): each compile
//! builds a sighting of the files' digests, compares it with the one the
//! store holds under `project.seen.<repo_id>`, and a difference is a
//! `project.changed` row and the new state, both in the turn's next frame.
//! Digests, never text. No watcher: the comparison rides the compile a
//! session's recompile already pays for.
//!
//! **The grant stores the first sighting** ([`grant`]). `Core::project_trust`
//! stores the digests of the instruction files on the chain down to the path
//! it was given (all of them) and of those a bounded walk of the root finds
//! ([`super::walk`], within an allowance) in the grant's own frame, so the first compile in any
//! directory of the repository compares with what was there when the owner
//! granted it. The notice is for a change *after* the owner looked. A granted
//! repository with no stored sighting (one granted by an earlier build) has
//! nothing to differ from: its first compile stores one and is quiet.
//!
//! **A sighting accumulates.** A compile looks only along its own chain,
//! from the root down to the session's directory, and it changes only what
//! it looked for ([`observe`]): a stored file elsewhere in the repository is
//! kept as it was stored, and is never reported gone by a compile that did
//! not look for it.
//!
//! **The posture** is `[project] on_change` (`config/project.rs`):
//!
//! - `notice` (the default): the new text is carried, and the change is
//!   named in the block and ledgered.
//! - `ask`: the *changed* files are named and not read until the owner grants
//!   the repository again; the unchanged ones are carried as before. What
//!   the owner read is **not** moved forward, so the file keeps waiting
//!   rather than arriving by itself on the next turn; only the digests
//!   already asked about move ([`Seen::asked`]), so a change that waits for
//!   days is one row and not one a turn. `project_untrust` drops the stored
//!   sighting, which makes `untrust` then `trust` the owner's accept, and a
//!   `trust` of a repository already trusted is the same accept; a
//!   `trust` naming the session's directory pins its files even where the
//!   walk did not reach them.
//!
//! **No label holds a change.** Until build 316 a conversation that carried the
//! `injection` label read no change, and once it acted none was read anywhere
//! until the owner trusted the repository again. A label is an item's now. The
//! holds a store still has end at the first start ([`super::let_go`]).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::config::OnChange;
use crate::context_files::{ContextFiles, ContextPath, Level};

use super::Found;

/// The META key prefix of a granted repository's last-seen state, by
/// `flow::spec::repo_id`.
pub const SEEN_PREFIX: &str = "project.seen.";

/// The META key of one repository's state.
pub fn seen_key(id: &str) -> String {
    format!("{SEEN_PREFIX}{id}")
}

/// What a compile saw of a granted repository: each discovered instruction
/// file's digest by the path the block shows, empty for a file the reader
/// could not read.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seen {
    pub files: BTreeMap<String, String>,
    /// At `ask` posture, the digests of the changed files the owner has
    /// already been told of, so a change that keeps waiting is one row and
    /// not one a turn. Empty at `notice`, where `files` moves instead.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub asked: BTreeMap<String, String>,
    pub at_ms: u64,
}

impl Seen {
    pub fn read(store: &crate::store::Store, id: &str) -> Option<Self> {
        store.get_meta::<Self>(&seen_key(id)).ok().flatten()
    }

    pub fn record(&self, id: &str) -> anyhow::Result<theseus_store::NewRecord> {
        theseus_store::NewRecord::json(theseus_store::kinds::META, Some(&seen_key(id)), self)
    }
}

/// One file's difference between two sightings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    /// The path as the block's header and the manifest show it.
    pub path: String,
    /// Digests; empty is absent -- a file that has appeared, or gone.
    pub old: String,
    pub new: String,
}

impl Change {
    /// A file the last sighting did not have at all.
    pub fn is_new(&self) -> bool {
        self.old.is_empty()
    }

    /// A file that was there and is not discovered now.
    pub fn is_gone(&self) -> bool {
        self.new.is_empty()
    }
}

/// What differs between two sightings, by path.
pub fn diff(old: &Seen, new: &Seen) -> Vec<Change> {
    let paths: std::collections::BTreeSet<_> = old.files.keys().chain(new.files.keys()).collect();
    paths
        .into_iter()
        .filter_map(|p| {
            let (o, n) = (old.files.get(p), new.files.get(p));
            (o != n).then(|| Change {
                path: p.clone(),
                old: o.cloned().unwrap_or_default(),
                new: n.cloned().unwrap_or_default(),
            })
        })
        .collect()
}

/// What a compile makes of a granted repository's files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Observed {
    /// The repository's id (`repo_id`) and its canonical root, for the row.
    pub id: String,
    pub root: String,
    /// What differs from what the owner last read. The block names all of
    /// them, every compile: a model reading a request must be told what it
    /// is reading whether or not the row has been written.
    pub changes: Vec<Change>,
    /// The differences not already ledgered: one row each. The same as
    /// `changes` at `notice` posture, where the sighting moves and the
    /// notice is said once; at `ask` a change that keeps waiting is already
    /// in `Seen::asked` and is not said again.
    pub fresh: Vec<Change>,
    /// The sighting to store: none while a change is held, which is what
    /// makes the file keep waiting.
    pub write: Option<Seen>,
    /// Whether this compile holds a change back: `ask` posture.
    pub ask: bool,
}

impl Observed {
    /// The paths whose change is not carried: the changed files at `ask`
    /// posture, and nothing at all at `notice`. A file that is *gone* is not
    /// withheld -- there is nothing to withhold.
    pub fn withheld(&self) -> Vec<&str> {
        if !self.ask {
            return Vec::new();
        }
        self.changes
            .iter()
            .filter(|c| !c.is_gone())
            .map(|c| c.path.as_str())
            .collect()
    }

    /// Whether `found` is one of them.
    pub fn withholds(&self, shown: &str) -> bool {
        self.withheld().contains(&shown)
    }

    /// §8's line for the block: what changed, and what this compile did
    /// about it. None when nothing changed.
    pub fn line(&self) -> Option<String> {
        if self.changes.is_empty() {
            return None;
        }
        let what = names(&self.changes);
        Some(if self.ask {
            format!(
                "Project instructions changed since the owner last read them: {what}. \
                 He asks to see a change before it is read, so their new text is not \
                 here: he accepts what is there with `theseus project trust` naming this \
                 session's directory, once he has read it."
            )
        } else {
            format!(
                "Project instructions changed since the owner last read them: {what}. \
                 Their new text is above, and the change is in his ledger."
            )
        })
    }
}

/// The changed files as the line names them: the path, and for one that has
/// appeared or gone, which of the two it is.
fn names(changes: &[Change]) -> String {
    let one = |c: &Change| match (c.is_new(), c.is_gone()) {
        (true, _) => format!("{} (new)", c.path),
        (_, true) => format!("{} (gone)", c.path),
        _ => c.path.clone(),
    };
    changes.iter().map(one).collect::<Vec<_>>().join(", ")
}

/// The sighting a grant of the repository at `root` stores, given by `path`
/// (§8, "After a grant"): the instruction files on the chain from the root
/// down to `path` (the files a compile there finds), then what
/// [`super::walk`] found under the root.
///
/// The chain is digested whole, outside the digests' allowance: a grant
/// that names a directory pins every file a compile there finds, so a file
/// the walk did not reach is pinned by a grant that names its directory.
/// Its cost is bounded by the depth of the named path (two names a
/// directory), not by an allowance. The walk's other finds are digested
/// within [`super::DIGEST_FILES`] files and [`super::WALK_TIME`], and never
/// replace a digest of the chain. A file found and not digested is not in
/// the sighting, so it is new when a compile first finds it.
pub fn grant(files: &ContextFiles, root: &Path, path: &Path, at_ms: u64) -> Seen {
    let (most, time) = (super::DIGEST_FILES, super::WALK_TIME);
    grant_within(files, root, path, at_ms, most, time)
}

/// [`grant`], with the walk's finds digested within `most` files and
/// `time`.
pub(crate) fn grant_within(
    files: &ContextFiles,
    root: &Path,
    path: &Path,
    at_ms: u64,
    most: usize,
    time: std::time::Duration,
) -> Seen {
    let dir = if path.is_dir() {
        path
    } else {
        path.parent().unwrap_or(root)
    };
    let chain = super::discover_in(Some(root), dir, None).project;
    let mut seen = sighting(files, &chain, at_ms);
    let rest: Vec<Found> = super::walk(root)
        .into_iter()
        .filter(|f| !seen.files.contains_key(&f.shown))
        .collect();
    for (shown, digest) in sighting_within(files, &rest, at_ms, most, time).files {
        seen.files.entry(shown).or_insert(digest);
    }
    seen
}

/// [`sighting`] of the first of `found` it reaches within `most` files and
/// `time`. The time is checked between files, not between the calls that
/// read one file: one read that blocks is not interrupted.
pub(crate) fn sighting_within(
    files: &ContextFiles,
    found: &[Found],
    at_ms: u64,
    most: usize,
    time: std::time::Duration,
) -> Seen {
    let start = std::time::Instant::now();
    let mut seen = sighting(files, &[], at_ms);
    for f in found.iter().take(most) {
        if start.elapsed() >= time {
            break;
        }
        seen.files
            .extend(sighting(files, std::slice::from_ref(f), at_ms).files);
    }
    seen
}

/// This compile's sighting of `found`, from the reader's own digests. The
/// reader's stat-based cache answers it, so a compile that goes on to
/// assemble the same files pays for reading them once.
pub fn sighting(files: &ContextFiles, found: &[Found], at_ms: u64) -> Seen {
    let paths: Vec<ContextPath> = found
        .iter()
        .map(|f| ContextPath {
            path: f.shown.clone(),
            level: Level::Project,
            public: false,
        })
        .collect();
    Seen {
        files: files
            .peek(&paths)
            .into_iter()
            .zip(found)
            .map(|(c, f)| (f.shown.clone(), c.file.digest.unwrap_or_default()))
            .collect(),
        asked: BTreeMap::new(),
        at_ms,
    }
}

/// What a compile of `found` in the repository `root` sees: the sighting,
/// what it differs from, and whether the change is held. One keyed store
/// read, as [`super::trust::granted`] is.
///
/// `looked` is the directories the compile looked for files in. **A
/// sighting accumulates**: a stored path whose directory is not one of them
/// was not looked for, so it is carried into this sighting as it was
/// stored, and only a path in a directory the compile looked in can be
/// gone. A compile in one directory of a repository therefore neither
/// forgets nor reports as gone what a compile in another one saw.
///
/// Called twice in a turn -- once by [`super::block`] to name the change and
/// withhold what is held, once by the turn to write the row and the state --
/// and deterministic on its inputs, so the block and the ledger cannot
/// disagree.
pub fn observe(
    cfg: &crate::config::Config,
    store: &crate::store::Store,
    files: &ContextFiles,
    root: &Path,
    found: &[Found],
    looked: &[PathBuf],
) -> Observed {
    let id = crate::flow::spec::repo_id(root);
    let ask = cfg.project.on_change() == OnChange::Ask;
    let at_ms = theseus_protocol::now_unix_ms();
    let mut now = sighting(files, found, at_ms);
    let old = Seen::read(store, &id);
    if let Some(o) = &old {
        carry(&mut now, o, looked);
    }
    // The first sighting has nothing to differ from: it is stored, and says
    // nothing.
    let changes = old.as_ref().map(|o| diff(o, &now)).unwrap_or_default();
    let asked = old.as_ref().map(|o| o.asked.clone()).unwrap_or_default();
    // What this compile asks about: every change, by its new digest, so a
    // change that keeps waiting is recognised and not said twice.
    let want: BTreeMap<String, String> = changes
        .iter()
        .map(|c| (c.path.clone(), c.new.clone()))
        .collect();
    let fresh: Vec<Change> = if ask {
        changes
            .iter()
            .filter(|c| asked.get(&c.path) != Some(&c.new))
            .cloned()
            .collect()
    } else {
        changes.clone()
    };
    let write = match &old {
        // The files are what the owner last read: nothing to say, nothing to
        // store.
        Some(_) if changes.is_empty() => None,
        // The owner has not read the change yet, so the next compile must
        // see it too: `files` stays what he read, which is what makes the
        // file keep waiting instead of arriving by itself. Only what this
        // compile asks about moves, and only when it is not already there.
        Some(o) if ask => (want != asked).then(|| Seen {
            files: o.files.clone(),
            asked: want,
            at_ms,
        }),
        // A first sighting, and every notice: what this compile read.
        _ => Some(now),
    };
    Observed {
        id,
        root: root.display().to_string(),
        changes,
        fresh,
        write,
        ask,
    }
}

/// Carry into `now` every path of `old` whose directory is not one of
/// `looked`, at the digest `old` stored for it: this compile did not look
/// for it, so it says nothing about it.
fn carry(now: &mut Seen, old: &Seen, looked: &[PathBuf]) {
    let looked: std::collections::HashSet<&Path> = looked.iter().map(PathBuf::as_path).collect();
    for (path, digest) in &old.files {
        let here = Path::new(path).parent().is_some_and(|d| looked.contains(d));
        if !here {
            now.files
                .entry(path.clone())
                .or_insert_with(|| digest.clone());
        }
    }
}

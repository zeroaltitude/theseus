//! The files a persona was carried over with, kept as the agent keeps them (build 319): what is new in the agent's folder
//! ([`look`]), taken in ([`take`]) or left, and taken back again ([`back`]). It touches the disk and asks nobody; who may
//! ask, what Jev is asked and what the owner is told is `nightly`.
//!
//! - **Only the files the import carried** and only those at the top of the folder: the notes in `memory/` come into memory
//!   by themselves (`import::notes_sync`). A file the import did not carry is not taken, and one that went stays here.
//! - **A file changed here is never overwritten**: one whose text is no longer the carried one, by its digest in the
//!   import's record. `PERSONA.md` is not in that record at all. The owner's own copy of the agent's file is taken as such.
//! - **A cut loses nothing.** The record names a change before the file is written (`untold`), and keeps it until the owner's
//!   note is; [`settle`] ends at the next run what a stop left half done. The older text lies in `.versions/<n>/`.

use std::collections::BTreeMap;
use std::fs::File;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context as _, Result};
use serde::{Deserialize, Serialize};
use similar::{ChangeTag, TextDiff};

use super::run::digest;
use super::Manifest;
use crate::import::notes_dir::{self, One};

/// One file brought up to date.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    pub persona: String,
    pub rel: String,
    /// The digests of the text that went and of the one that came.
    pub old: String,
    pub new: String,
    /// The version whose folder under `.versions/` holds the older text.
    pub version: u32,
    /// Lines that came and lines that went.
    pub added: usize,
    pub removed: usize,
}

/// Why a newer text was not taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    /// The file was changed, or taken away, here.
    Edited,
    /// It is no text that can be read.
    Unread,
    /// It is longer than a file a request carries.
    Long,
    /// The persona speaks from it, and it is longer than a persona's own text may be.
    OverCap,
    /// It was carried in parts, as it is longer than a file a request carries.
    Parts,
    /// A new line in it reads as planted to turn the agent against the owner.
    Planted,
    /// Jev could not rule that out.
    Unsure,
}

impl Why {
    /// The reason, for the owner, after the file's name.
    pub fn words(self) -> &'static str {
        match self {
            Why::Edited => "it was changed here since it was brought over, and that stays",
            Why::Unread => "the agent's file cannot be read as text",
            Why::Long => "the agent's file is longer than a message can carry",
            Why::OverCap => "the persona speaks from it, and the new text is longer than a persona's own may be",
            Why::Parts => "it was brought over in parts, which only a new import does",
            Why::Planted => "a new line in it reads as if planted to turn the agent against you",
            Why::Unsure => "Jev could not rule out that a new line in it was planted to turn the agent against you",
        }
    }

    /// Whether the owner may have the agent's text all the same, by copying it over the one here.
    pub fn may_copy(self) -> bool {
        self.is_jevs() || self == Why::Edited
    }

    /// Whether Jev said so: the same text is not asked about again.
    pub fn is_jevs(self) -> bool {
        matches!(self, Why::Planted | Why::Unsure)
    }
}

/// A newer text that was not taken: its digest, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Left {
    pub digest: String,
    pub why: Why,
}

/// A newer text that may be taken, once its new lines were asked about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Newer {
    pub rel: String,
    /// The digest of the text here, which is the carried one.
    pub held: String,
    pub digest: String,
    pub text: String,
    /// The lines the text here does not have, as they stand.
    pub lines: String,
    pub added: usize,
    pub removed: usize,
}

/// What a look at one agent's folder found.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Looked {
    pub newer: Vec<Newer>,
    pub left: BTreeMap<String, Left>,
    /// The agent's own text already lies here, by the owner's hand: the digest to record.
    pub adopt: Vec<(String, String, u64)>,
}

/// The persona's own file, and the most tokens it may have.
pub struct Soul {
    pub path: PathBuf,
    pub cap: u64,
}

/// The digest of the file at `p`, none when there is none.
fn digest_at(p: &Path) -> Option<String> {
    let there = std::fs::symlink_metadata(p).is_ok_and(|m| m.is_file());
    there
        .then(|| std::fs::read(p).ok())
        .flatten()
        .map(|b| digest(&b))
}

/// The file `AGENTS.part2.md` is a part of.
fn whole_of(rel: &str) -> Option<String> {
    let (head, ext) = rel.rsplit_once('.')?;
    let (stem, n) = head.rsplit_once(".part")?;
    (!n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())).then(|| format!("{stem}.{ext}"))
}

/// What the agent's folder, open at `top`, has that the persona's folder `dir` has not, by the import's record `m`. A file
/// longer than `limit` bytes is not taken, nor is one `guarded` names.
pub fn look(
    dir: &Path,
    m: &Manifest,
    top: &File,
    guarded: impl Fn(&str) -> bool,
    (limit, soul): (usize, Option<&Soul>),
) -> Looked {
    let mut out = Looked::default();
    let mut parts: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    for (rel, held, _) in m.files.iter().filter(|(rel, _, _)| !rel.contains('/')) {
        if let Some(whole) = whole_of(rel) {
            let part = std::fs::read(dir.join(rel)).unwrap_or_default();
            parts.entry(whole).or_default().extend(part);
            continue;
        }
        if guarded(rel) {
            continue;
        }
        let mut leave = |digest: String, why: Why| {
            out.left.insert(rel.clone(), Left { digest, why });
        };
        let text = match notes_dir::read_one(top, rel) {
            One::Gone => continue,
            One::Unread => {
                leave("unread".into(), Why::Unread);
                continue;
            }
            One::Text(t) => t,
        };
        let new = digest(text.as_bytes());
        if new == *held || m.undone.get(rel) == Some(&new) {
            continue;
        }
        let at = dir.join(rel);
        let here = digest_at(&at);
        if here.as_ref() == Some(&new) {
            out.adopt.push((rel.clone(), new, text.len() as u64));
            continue;
        }
        if here.as_ref() != Some(held) {
            leave(new, Why::Edited);
            continue;
        }
        if text.len() > limit {
            leave(new, Why::Long);
            continue;
        }
        let over = |s: &Soul| s.path == at && crate::personas::soul::tokens(&text) > s.cap;
        if soul.is_some_and(over) {
            leave(new, Why::OverCap);
            continue;
        }
        // What Jev said of this very text stands.
        if let Some(l) = m.left.get(rel).filter(|l| l.digest == new) {
            if l.why.is_jevs() {
                out.left.insert(rel.clone(), l.clone());
                continue;
            }
        }
        let was = std::fs::read_to_string(&at).unwrap_or_default();
        let (lines, added, removed) = new_lines(&was, &text);
        out.newer.push(Newer {
            rel: rel.clone(),
            held: held.clone(),
            digest: new,
            text,
            lines,
            added,
            removed,
        });
    }
    for (whole, here) in parts {
        let One::Text(text) = notes_dir::read_one(top, &whole) else {
            continue;
        };
        if text.as_bytes() != here {
            let digest = digest(text.as_bytes());
            let why = Why::Parts;
            out.left.insert(whole, Left { digest, why });
        }
    }
    out
}

/// The lines of `new` that `old` does not have, whole; and how many came and went.
fn new_lines(old: &str, new: &str) -> (String, usize, usize) {
    let (mut lines, mut added, mut removed) = (String::new(), 0, 0);
    for c in TextDiff::from_lines(old, new).iter_all_changes() {
        match c.tag() {
            ChangeTag::Insert => {
                added += 1;
                lines.push_str(c.value());
                if !c.value().ends_with('\n') {
                    lines.push('\n');
                }
            }
            ChangeTag::Delete => removed += 1,
            ChangeTag::Equal => {}
        }
    }
    (lines, added, removed)
}

/// Where the older text of `rel` lies once version `n` was replaced.
fn kept(dir: &Path, n: u32, rel: &str) -> PathBuf {
    dir.join(".versions").join(n.to_string()).join(rel)
}

/// `text` at `to`, whole or not at all, for the owner alone.
fn put(to: &Path, text: &[u8]) -> Result<()> {
    use std::io::Write as _;
    use std::os::unix::fs::OpenOptionsExt as _;
    std::fs::create_dir_all(to.parent().context("a file has a folder")?)?;
    let tmp = to.with_extension("new");
    let _ = std::fs::remove_file(&tmp);
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&tmp)?;
    f.write_all(text)?;
    f.sync_all()?;
    std::fs::rename(&tmp, to).with_context(|| format!("{} cannot be written", to.display()))
}

pub(super) fn set_digest(m: &mut Manifest, rel: &str, digest: &str, bytes: u64) {
    if let Some(f) = m.files.iter_mut().find(|(r, _, _)| r == rel) {
        (f.1, f.2) = (digest.to_string(), bytes);
    }
}

/// End what a stop left half done: a change whose file was written is in the record, and one whose file was not is no
/// change. Whether the record was written.
pub fn settle(dir: &Path, m: &mut Manifest) -> Result<bool> {
    let before = m.clone();
    // Taken back, and stopped before the record had the older text's digest.
    for (rel, taken_back) in m.undone.clone() {
        let held = m
            .files
            .iter()
            .any(|(r, d, _)| *r == rel && *d == taken_back);
        let here = digest_at(&dir.join(&rel)).filter(|d| held && *d != taken_back);
        if let Some(d) = here {
            let bytes = std::fs::metadata(dir.join(&rel))?.len();
            set_digest(m, &rel, &d, bytes);
        }
    }
    for c in std::mem::take(&mut m.untold) {
        let at = dir.join(&c.rel);
        if digest_at(&at).as_ref() != Some(&c.new) {
            continue;
        }
        let bytes = std::fs::metadata(&at)?.len();
        set_digest(m, &c.rel, &c.new, bytes);
        // That version's folder holds an older text now: the next change has one of its own.
        m.version = m.version.max(c.version + 1);
        m.untold.push(c);
    }
    let changed = *m != before;
    if changed {
        m.write(dir)?;
    }
    Ok(changed)
}

/// Take `newer` into `dir` as one more version, each older text kept beside. `m` is the record as it is now; a file changed
/// here since the look is passed over.
pub fn take(dir: &Path, m: &mut Manifest, newer: &[Newer]) -> Result<Vec<Change>> {
    let (mut done, n) = (Vec::new(), m.version);
    let mut texts = Vec::new();
    for f in newer {
        let at = dir.join(&f.rel);
        if digest_at(&at).as_ref() != Some(&f.held) {
            continue;
        }
        put(&kept(dir, n, &f.rel), &std::fs::read(&at)?)?;
        done.push(Change {
            persona: m.name.clone(),
            rel: f.rel.clone(),
            old: f.held.clone(),
            new: f.digest.clone(),
            version: n,
            added: f.added,
            removed: f.removed,
        });
        texts.push((at, f));
    }
    if done.is_empty() {
        return Ok(done);
    }
    m.untold.extend(done.iter().cloned());
    m.write(dir)?;
    for (at, f) in texts {
        put(&at, f.text.as_bytes())?;
        set_digest(m, &f.rel, &f.digest, f.text.len() as u64);
        m.left.remove(&f.rel);
    }
    m.version = n + 1;
    m.write(dir)?;
    Ok(done)
}

/// What became of taking one change back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Back {
    /// The older text stands again.
    Done,
    /// It stood already.
    Already,
    /// The file has changed again since: it stays as it is.
    Moved,
}

/// Whether `c` is taken back already.
pub fn is_back(dir: &Path, c: &Change) -> bool {
    Manifest::read(dir).is_some_and(|m| {
        m.undone.get(&c.rel) == Some(&c.new)
            && digest_at(&dir.join(&c.rel)).as_ref() == Some(&c.old)
    })
}

/// Take `c` back: the older text stands again, and the newer one is not taken a second time.
pub fn back(dir: &Path, c: &Change) -> Result<Back> {
    let Some(mut m) = Manifest::read(dir) else {
        bail!(
            "the import's record of persona {} cannot be read",
            c.persona
        );
    };
    let at = dir.join(&c.rel);
    let here = digest_at(&at);
    let stood = here.as_ref() == Some(&c.old);
    if !stood && here.as_ref() != Some(&c.new) {
        return Ok(Back::Moved);
    }
    let older = kept(dir, c.version, &c.rel);
    let text = match stood {
        true => std::fs::read(&at)?,
        false => std::fs::read(&older)
            .with_context(|| format!("the older text, {}, cannot be read", older.display()))?,
    };
    if digest(&text) != c.old {
        bail!("{} is no longer the older text", older.display());
    }
    // First what keeps the newer text out: a stop here leaves the file as the record says it is.
    m.undone.insert(c.rel.clone(), c.new.clone());
    m.untold.retain(|u| u != c);
    m.write(dir)?;
    if !stood {
        put(&at, &text)?;
    }
    set_digest(&mut m, &c.rel, &c.old, text.len() as u64);
    m.version += 1;
    m.write(dir)?;
    Ok(if stood { Back::Already } else { Back::Done })
}

/// The parts a file `rel` is carried in are named so that this module knows them.
#[cfg(test)]
pub(super) fn knows_parts(rel: &str) -> bool {
    whole_of(&super::split::part_name(rel, 2)).as_deref() == Some(rel)
}

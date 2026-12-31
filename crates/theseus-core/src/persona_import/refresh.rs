//! The files a persona was carried over with, kept as the agent keeps them (build 319): what is new in the agent's folder
//! ([`look`]), taken in ([`take`]) or left, and taken back again ([`back`]). It touches the disk and asks nobody; who may
//! ask, what Jev is asked and what the owner is told is `nightly`.
//!
//! - **Only the files the import carried** and only those at the top of the folder: the notes in `memory/` come into memory
//!   by themselves (`import::notes_sync`). A file the import did not carry is not taken, and one that went stays here.
//! - **A file changed here is never overwritten**: one whose text is no longer the carried one, by its digest in the
//!   import's record. `PERSONA.md` is not in that record at all. The owner's own copy of the agent's file is taken as such.
//!   A text is put in place by a swap of the two files ([`swap`]), and what came out is looked at: when it is not the text
//!   that was to go, the owner was quicker, and his is put back.
//! - **A cut loses nothing.** The record names a change before the file is written (`untold`), and keeps it until the owner's
//!   note is; one being taken back stands in `undoing`. [`settle`] ends at the next run what a stop left half done. The older
//!   text lies in `.versions/<n>/`, and no version's folder is written twice.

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
    /// A line in it reads as planted to turn the agent against the owner.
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
            Why::OverCap => {
                "the persona speaks from it, and the new text is longer than a persona's own may be"
            }
            Why::Parts => "it was brought over in parts, which only a new import does",
            Why::Planted => "a line in it reads as if planted to turn the agent against you",
            Why::Unsure => {
                "Jev could not rule out that a line in it was planted to turn the agent against you"
            }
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

/// A newer text that may be taken, once it was asked about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Newer {
    pub rel: String,
    /// The digest of the text here, which is the carried one.
    pub held: String,
    pub digest: String,
    pub text: String,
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
/// longer than `limit` bytes is not taken, nor is one `guarded` names. `told` is what the owner was told was left.
pub fn look(
    dir: &Path,
    m: &Manifest,
    top: &File,
    guarded: impl Fn(&str) -> bool,
    (limit, soul): (usize, Option<&Soul>),
    told: &BTreeMap<String, Left>,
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
        if new == *held || m.undone.get(rel).is_some_and(|u| u.contains(&new)) {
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
        if let Some(l) = told.get(rel).filter(|l| l.digest == new) {
            if l.why.is_jevs() {
                out.left.insert(rel.clone(), l.clone());
                continue;
            }
        }
        let was = std::fs::read_to_string(&at).unwrap_or_default();
        let (added, removed) = lines_changed(&was, &text);
        out.newer.push(Newer {
            rel: rel.clone(),
            held: held.clone(),
            digest: new,
            text,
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

/// How many lines came and went between two texts.
fn lines_changed(old: &str, new: &str) -> (usize, usize) {
    let (mut added, mut removed) = (0, 0);
    for c in TextDiff::from_lines(old, new).iter_all_changes() {
        match c.tag() {
            ChangeTag::Insert => added += 1,
            ChangeTag::Delete => removed += 1,
            ChangeTag::Equal => {}
        }
    }
    (added, removed)
}

/// Where the older text of `rel` lies once version `n` was replaced.
fn kept(dir: &Path, n: u32, rel: &str) -> PathBuf {
    dir.join(".versions").join(n.to_string()).join(rel)
}

/// `text` in a new file beside `to`, for the owner alone.
fn beside(to: &Path, text: &[u8]) -> Result<PathBuf> {
    use std::io::Write as _;
    use std::os::unix::fs::OpenOptionsExt as _;
    std::fs::create_dir_all(to.parent().context("a file has a folder")?)?;
    let tmp = to.with_extension(format!("{}.new", uuid::Uuid::now_v7().simple()));
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&tmp)?;
    f.write_all(text)?;
    f.sync_all()?;
    Ok(tmp)
}

/// The two files `a` and `b` each in the other's place, in one step.
fn exchange(a: &Path, b: &Path) -> std::io::Result<()> {
    use std::os::unix::ffi::OsStrExt as _;
    let c = |p: &Path| std::ffi::CString::new(p.as_os_str().as_bytes());
    let (a, b) = (c(a)?, c(b)?);
    let at = libc::AT_FDCWD;
    // SAFETY: both are NUL-ended paths that outlive the call, which keeps neither.
    let r = unsafe {
        libc::syscall(
            libc::SYS_renameat2,
            at,
            a.as_ptr(),
            at,
            b.as_ptr(),
            libc::RENAME_EXCHANGE,
        )
    };
    match r {
        0 => Ok(()),
        _ => Err(std::io::Error::last_os_error()),
    }
}

/// `text` in the place of the file `to`, whole or not at all, if that file's text has the digest `expect` at the moment it
/// goes. False when it has not, or when there is no file: then what lies there is as it was.
pub(super) fn swap(to: &Path, text: &[u8], expect: &str) -> Result<bool> {
    let tmp = beside(to, text)?;
    if let Err(e) = exchange(&tmp, to) {
        let _ = std::fs::remove_file(&tmp);
        return match e.kind() {
            std::io::ErrorKind::NotFound => Ok(false),
            _ => Err(e).with_context(|| format!("{} cannot be written", to.display())),
        };
    }
    let went = digest_at(&tmp).as_deref() == Some(expect);
    if !went {
        // His, written since the look. Should this fail, it lies beside, and the error names it.
        exchange(&tmp, to)
            .with_context(|| format!("what stood in {} is {}", to.display(), tmp.display()))?;
        if digest_at(&tmp) != Some(digest(text)) {
            // He wrote again in that moment: nothing of his is thrown away.
            bail!(
                "{} was written while it was put back: {} is his too",
                to.display(),
                tmp.display()
            );
        }
    }
    std::fs::remove_file(&tmp)?;
    Ok(went)
}

pub(super) fn set_digest(m: &mut Manifest, rel: &str, digest: &str, bytes: u64) {
    if let Some(f) = m.files.iter_mut().find(|(r, _, _)| r == rel) {
        (f.1, f.2) = (digest.to_string(), bytes);
    }
}

/// End what a stop left half done. A change whose file was written is in the record; one whose file was not is no change; and
/// where a third text lies, the owner wrote it: it stays, the record keeps the digest it had, so that the file counts as
/// changed here, and he is told that. One being taken back is taken back. A version whose folder was used is used up.
pub fn settle(dir: &Path, m: &mut Manifest) -> Result<()> {
    let before = m.clone();
    for c in m.undoing.clone() {
        finish_back(dir, m, &c)?;
    }
    for c in std::mem::take(&mut m.untold) {
        m.version = m.version.max(c.version + 1);
        let at = dir.join(&c.rel);
        if digest_at(&at).as_ref() == Some(&c.new) {
            let bytes = std::fs::metadata(&at)?.len();
            set_digest(m, &c.rel, &c.new, bytes);
            m.untold.push(c);
        } else if m.files.iter().any(|(r, d, _)| *r == c.rel && *d != c.old) {
            // Written, by the record, and changed by him since: the note still tells it.
            m.untold.push(c);
        }
    }
    if *m != before {
        m.write(dir)?;
    }
    Ok(())
}

/// The first half of [`take`], up to where a file is touched: each older text of `newer` in the folder of the version it
/// belongs to, and the record written with the changes and that version used up, so that nobody writes in that folder again,
/// an import made by hand after a stop included.
pub(super) fn begin(dir: &Path, m: &mut Manifest, newer: &[Newer]) -> Result<Vec<Change>> {
    let (mut begun, n) = (Vec::new(), m.version);
    for f in newer {
        let Ok(was) = std::fs::read(dir.join(&f.rel)) else {
            continue;
        };
        if digest(&was) != f.held {
            continue;
        }
        let older = kept(dir, n, &f.rel);
        std::fs::rename(beside(&older, &was)?, &older)?;
        begun.push(Change {
            persona: m.name.clone(),
            rel: f.rel.clone(),
            old: f.held.clone(),
            new: f.digest.clone(),
            version: n,
            added: f.added,
            removed: f.removed,
        });
    }
    if !begun.is_empty() {
        m.untold.extend(begun.iter().cloned());
        m.version = n + 1;
        m.write(dir)?;
    }
    Ok(begun)
}

/// Take `newer` into `dir` as one more version, each older text kept beside. `m` is the record as it is now; a file changed
/// here since the look is passed over.
pub fn take(dir: &Path, m: &mut Manifest, newer: &[Newer]) -> Result<Vec<Change>> {
    let mut done = Vec::new();
    let begun = begin(dir, m, newer)?;
    for c in &begun {
        let text = newer.iter().find(|f| f.rel == c.rel);
        let text = &text.context("a change is of a text looked at")?.text;
        if swap(&dir.join(&c.rel), text.as_bytes(), &c.old)? {
            set_digest(m, &c.rel, &c.new, text.len() as u64);
            done.push(c.clone());
        } else {
            m.untold.retain(|u| u != c);
        }
    }
    if !begun.is_empty() {
        m.write(dir)?;
    }
    Ok(done)
}

/// `raw`, with the changes of one file that follow each other as one: from the first one's older text to the last one's newer.
pub fn joined(dir: impl Fn(&str) -> PathBuf, raw: &[Change]) -> Vec<Change> {
    let mut out: Vec<Change> = Vec::new();
    for c in raw {
        let before =
            (out.iter_mut()).find(|o| o.persona == c.persona && o.rel == c.rel && o.new == c.old);
        let Some(o) = before else {
            out.push(c.clone());
            continue;
        };
        o.new = c.new.clone();
        let dir = dir(&c.persona);
        let was = std::fs::read_to_string(kept(&dir, o.version, &o.rel)).unwrap_or_default();
        let is = std::fs::read_to_string(dir.join(&o.rel)).unwrap_or_default();
        (o.added, o.removed) = lines_changed(&was, &is);
    }
    out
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
        let kept_out = m.undone.get(&c.rel).is_some_and(|u| u.contains(&c.new));
        kept_out && digest_at(&dir.join(&c.rel)).as_ref() == Some(&c.old)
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
    let here = digest_at(&dir.join(&c.rel));
    if here.as_ref() != Some(&c.old) && here.as_ref() != Some(&c.new) {
        return Ok(Back::Moved);
    }
    // First what keeps the newer text out, and what a stop is ended by.
    let out = m.undone.entry(c.rel.clone()).or_default();
    out.insert(c.new.clone());
    if !m.undoing.contains(c) {
        m.undoing.push(c.clone());
    }
    m.untold.retain(|u| u != c);
    m.write(dir)?;
    let got = finish_back(dir, &mut m, c)?;
    m.write(dir)?;
    Ok(got)
}

/// The older text of `c` in its file, and the record `m` (which the caller writes) without `c` in hand. A third text there is
/// the owner's: it stays, and the record's digest with it.
fn finish_back(dir: &Path, m: &mut Manifest, c: &Change) -> Result<Back> {
    let at = dir.join(&c.rel);
    let got = match digest_at(&at) {
        Some(d) if d == c.old => Back::Already,
        Some(d) if d == c.new => {
            let older = kept(dir, c.version, &c.rel);
            let text = std::fs::read(&older)
                .with_context(|| format!("the older text, {}, cannot be read", older.display()))?;
            if digest(&text) != c.old {
                bail!("{} is no longer the older text", older.display());
            }
            match swap(&at, &text, &c.new)? {
                true => Back::Done,
                false => Back::Moved,
            }
        }
        _ => Back::Moved,
    };
    if got != Back::Moved {
        let bytes = std::fs::metadata(&at)?.len();
        set_digest(m, &c.rel, &c.old, bytes);
        m.version += 1;
    }
    m.undoing.retain(|u| u != c);
    Ok(got)
}

/// The parts a file `rel` is carried in are named so that this module knows them.
#[cfg(test)]
pub(super) fn knows_parts(rel: &str) -> bool {
    whole_of(&super::split::part_name(rel, 2)).as_deref() == Some(rel)
}

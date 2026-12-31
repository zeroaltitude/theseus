//! The personas' files kept as their agents keep them, every night (build 319): [`Core::personas_refresh`], run by the sync
//! of the agents' notes (`import::notes_sync`) after the notes.
//!
//! - **Whose**: a persona that was carried over (its import's record) from a folder the settings name
//!   (`[import.notes.folders]`). Naming that folder is the owner's standing say; a persona of another folder, and an agent
//!   with no persona, are left alone.
//! - **What**: `refresh` (this module's half that touches the disk) finds the newer texts.
//! - **Asked first**: the newer text goes before Jev (`judge/persona_text.rs`), whole, in pieces: it is orders to an agent
//!   written by another one, and a line taken out can change what stays. What reads as planted is not taken, nor what Jev is
//!   unsure of; with no answer the file waits for the next night.
//! - **Told, not asked**: one note a night, which names each persona and file, what was not taken and why, with an Undo for
//!   what was. It goes where announcements go. What he was told is in the note's own frame ([`Told`]), so that a stop after it
//!   tells nothing twice. A text that was not taken is told of once. A night that changes nothing says
//!   nothing; health's line on the notes has the counts.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{anyhow, Context as _, Result};
use serde::{Deserialize, Serialize};
use serde_json::json;
use theseus_store::{kinds, NewRecord};

use super::refresh::{self, Back, Change, Left, Looked, Newer, Soul, Why};
use super::{run, Manifest};
use crate::import::notes_dir;
use crate::import::notes_sync::Folder;
use crate::judge::persona_text::{Said, Silent};
use crate::owner_note::told::{self, Undo};
use crate::owner_note::{note, Kind};
use crate::rpc::Core;

/// The META key of one night's changes, by its id: what its note's Undo takes back.
const KEY: &str = "persona.refresh:";
/// The META key of what the owner was told of one persona's files ([`Told`]), by its key.
const TOLD: &str = "persona.told:";

/// What the owner was told of one persona's files, written in the frame of the note that told it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Told {
    /// The import it speaks of: a new one begins anew.
    imported_ms: u64,
    /// Every change of a version below this.
    through: u32,
    /// The newer text of each file that was not taken, and why.
    left: BTreeMap<String, Left>,
}

/// One refresh at a time: two syncs at once take turns.
static ONE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// What a night did with the personas' files, for health.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Refreshed {
    /// Files brought up to date.
    pub taken: u64,
    /// Newer texts left out, told of tonight or before.
    pub left: u64,
    /// Newer texts that wait for Jev, and why he did not answer.
    pub waits: u64,
    pub silent: Option<String>,
    /// Why a persona could not be looked at.
    pub error: Option<String>,
}

impl Refreshed {
    /// Its words, none when there is nothing to say.
    pub fn words(&self) -> Option<String> {
        let mut said = Vec::new();
        if self.taken > 0 {
            said.push(format!("{} brought up to date", self.taken));
        }
        if self.left > 0 {
            said.push(format!("{} not taken", self.left));
        }
        if let (true, Some(why)) = (self.waits > 0, &self.silent) {
            said.push(format!("{} wait for Jev ({why})", self.waits));
        }
        (!said.is_empty()).then(|| format!("the personas' files: {}", said.join(", ")))
    }
}

/// One persona whose agent's folder the settings name.
struct Whose {
    key: String,
    dir: PathBuf,
    from: PathBuf,
    soul: Option<Soul>,
}

/// What a look at one persona found.
struct Seen {
    whose: Whose,
    record: Manifest,
    told: Told,
    looked: Looked,
}

/// A newer text that was not taken, as the note names it.
struct Untaken {
    persona: String,
    rel: String,
    left: Left,
    from: PathBuf,
    to: PathBuf,
}

/// What became of one persona's newer texts.
#[derive(Default)]
struct Took {
    persona: String,
    told: Told,
    changes: Vec<Change>,
    /// How many were left, and those the owner was not told of yet.
    left: u64,
    untaken: Vec<Untaken>,
}

impl Core {
    /// Every carried persona of `folders` brought up to date; none when there is no such persona.
    pub(crate) async fn personas_refresh(
        self: &Arc<Self>,
        folders: Vec<Folder>,
        stopping: impl Fn() -> bool,
    ) -> Option<Refreshed> {
        let _one = ONE.lock().await;
        let mut night = Refreshed::default();
        let core = self.clone();
        let looked = tokio::task::spawn_blocking(move || core.personas_look(&folders)).await;
        let (seen, failed) = looked.unwrap_or_else(|e| (Vec::new(), vec![e.to_string()]));
        if seen.is_empty() && failed.is_empty() {
            return None;
        }
        night.error = (!failed.is_empty()).then(|| failed.join("; "));
        let mut all = Vec::new();
        for mut s in seen {
            if stopping() {
                break;
            }
            let newer = self.personas_ask(&mut s, &mut night).await;
            let core = self.clone();
            let took = tokio::task::spawn_blocking(move || core.persona_take(s, &newer)).await;
            match took.map_err(|e| anyhow!("{e}")).and_then(|r| r) {
                Ok(t) => {
                    night.left += t.left;
                    night.taken += t.changes.len() as u64;
                    all.push(t);
                }
                Err(e) => night.error = Some(format!("{e:#}")),
            }
        }
        if let Err(e) = theseus_store::blocking(|| self.personas_tell(all)) {
            night.error = Some(format!("its note could not be written: {e:#}"));
        }
        Some(night)
    }

    /// The personas carried over from one of `folders`.
    fn personas_of(&self, folders: &[Folder]) -> Vec<(Whose, Manifest)> {
        let book = self.personas();
        let root = self.runner.state_root();
        let cap = self.cfg.context.persona_cap();
        let mut out = Vec::new();
        for key in book.keys() {
            let dir = run::dir_of(&root, &key);
            let Some(m) = Manifest::read(&dir) else {
                continue;
            };
            let real = |p: &Path| p.canonicalize().ok();
            let from = real(&crate::config::expand(&m.from));
            let named = |f: &Folder| from.is_some() && real(&f.dir) == from;
            let Some(f) = folders.iter().find(|f| named(f)) else {
                continue;
            };
            let speaks = book.get(&key).and_then(|v| v.files.first());
            let soul = speaks.map(|e| Soul {
                path: crate::config::expand(e.path()),
                cap,
            });
            let from = f.dir.clone();
            let whose = Whose {
                key,
                dir,
                from,
                soul,
            };
            out.push((whose, m));
        }
        out
    }

    /// Each of them looked at, and why one could not be.
    fn personas_look(&self, folders: &[Folder]) -> (Vec<Seen>, Vec<String>) {
        let floor = crate::toolrun::floor_paths(&self.cfg);
        let (mut seen, mut failed) = (Vec::new(), Vec::new());
        for (whose, mut record) in self.personas_of(folders) {
            let mut one = || -> Result<(Told, Looked)> {
                let _write = self.persona_writes.lock().unwrap();
                refresh::settle(&whose.dir, &mut record)?;
                let (top, real) = notes_dir::open_root(&whose.from)
                    .with_context(|| format!("{} cannot be opened", whose.from.display()))?;
                let guarded = |rel: &str| {
                    let at = real.join(rel);
                    floor.iter().any(|p| at.starts_with(p))
                };
                let limit = crate::context_files::MAX_BYTES;
                let bounds = (limit, whose.soul.as_ref());
                let told = self.persona_told(&whose.key, &record)?;
                let looked = refresh::look(&whose.dir, &record, &top, guarded, bounds, &told.left);
                Ok((told, looked))
            };
            match one() {
                Ok((told, looked)) => seen.push(Seen {
                    whose,
                    record,
                    told,
                    looked,
                }),
                Err(e) => failed.push(format!("{}: {e:#}", whose.key)),
            }
        }
        (seen, failed)
    }

    /// What the owner was told of the files of the persona `key`, whose import's record is `m`.
    fn persona_told(&self, key: &str, m: &Manifest) -> Result<Told> {
        let kept: Option<Told> = self.store.get_meta(&format!("{TOLD}{key}"))?;
        let of_it = kept.filter(|t| t.imported_ms == m.imported_ms);
        Ok(of_it.unwrap_or_else(|| Told {
            imported_ms: m.imported_ms,
            ..Told::default()
        }))
    }

    /// The newer texts Jev found nothing planted in; the others are left, or wait.
    async fn personas_ask(&self, s: &mut Seen, night: &mut Refreshed) -> Vec<Newer> {
        let mut clear = Vec::new();
        for f in std::mem::take(&mut s.looked.newer) {
            let why = match self.runner.judge.judge_persona_text(&f.rel, &f.text).await {
                Ok(Said::Clear) => {
                    clear.push(f);
                    continue;
                }
                Ok(Said::Planted) => Why::Planted,
                // A line too long to be shown whole is one nobody can vouch for.
                Ok(Said::Unsure) | Err(Silent::Cut) => Why::Unsure,
                Err(silent) => {
                    night.waits += 1;
                    night.silent = Some(silent.words().into());
                    continue;
                }
            };
            let digest = f.digest;
            s.looked.left.insert(f.rel, Left { digest, why });
        }
        clear
    }

    /// `newer` taken in, and what was left. An import made by hand since the look goes first: then nothing is done until the
    /// next night.
    fn persona_take(&self, s: Seen, newer: &[Newer]) -> Result<Took> {
        let Seen {
            whose,
            record,
            told,
            looked,
        } = s;
        let _write = self.persona_writes.lock().unwrap();
        let mut m = Manifest::read(&whose.dir).context("the import's record cannot be read")?;
        if m != record {
            return Ok(Took::default());
        }
        for (rel, digest, bytes) in &looked.adopt {
            refresh::set_digest(&mut m, rel, digest, *bytes);
        }
        let untold = |(rel, l): (&String, &Left)| {
            (told.left.get(rel) != Some(l)).then(|| Untaken {
                persona: whose.key.clone(),
                rel: rel.clone(),
                left: l.clone(),
                from: whose.from.join(rel),
                to: whose.dir.join(rel),
            })
        };
        let untaken: Vec<Untaken> = looked.left.iter().filter_map(untold).collect();
        // Told before a stop, which the record has not taken in yet.
        m.untold.retain(|c| c.version >= told.through);
        let before = m.untold.clone();
        if m != record {
            m.write(&whose.dir)?;
        }
        let took = refresh::take(&whose.dir, &mut m, newer)?;
        if !took.is_empty() {
            let fact = crate::fact::persona_import::PersonaImported {
                name: &whose.key,
                agent: &m.agent,
                version: m.version,
                files: took.len(),
                unchanged: false,
                feedback: 0,
                refreshed: true,
            };
            let row = crate::fact::row(&fact, None, None)?;
            theseus_store::blocking(|| self.store.append(&[row]))?;
            self.rec(None).announce(&fact);
        }
        for c in &took {
            self.soul_follows(&whose, &c.rel, &c.new)?;
        }
        // One a stop left untold is told with tonight's.
        let changes = before.into_iter().chain(took).collect();
        let left = looked.left.len() as u64;
        Ok(Took {
            persona: whose.key,
            told,
            changes,
            left,
            untaken,
        })
    }

    /// The persona's category names the digest of the file it speaks from: `rel`'s, when that is the one.
    fn soul_follows(&self, whose: &Whose, rel: &str, digest: &str) -> Result<()> {
        match &whose.soul {
            Some(s) if s.path == whose.dir.join(rel) => {
                self.persona_soul_digest(&whose.key, digest)
            }
            _ => Ok(()),
        }
    }

    /// The night's note, with what it told in one frame; and then each import's record without it. A stop between the two is no
    /// second note: the next night reads what was told.
    fn personas_tell(&self, all: Vec<Took>) -> Result<()> {
        let root = self.runner.state_root();
        let raw: Vec<Change> = all.iter().flat_map(|t| t.changes.clone()).collect();
        let untaken: Vec<&Untaken> = all.iter().flat_map(|t| &t.untaken).collect();
        if raw.is_empty() && untaken.is_empty() {
            return Ok(());
        }
        let done = refresh::joined(|key| run::dir_of(&root, key), &raw);
        let (title, by, body) = words(&done, &untaken);
        let (post, mut frame) = match done.is_empty() {
            true => {
                let text = note(Kind::Fyi, title, by, &body);
                self.outbox.stage_to_operator(
                    None,
                    json!({"kind": "notice", "text": text, crate::outbox::ANNOUNCE_KEY: true}),
                )?
            }
            false => {
                let id = format!("prf_{}", uuid::Uuid::now_v7().simple());
                let undo = Undo::PersonaFiles(id.clone());
                let (post, mut frame) = told::stage_timed(&self.outbox, (title, by, &body), &undo)?;
                let key = format!("{KEY}{id}");
                frame.push(NewRecord::json(kinds::META, Some(&key), &done)?);
                (post, frame)
            }
        };
        let mut told_of = Vec::new();
        for t in all {
            if t.changes.is_empty() && t.untaken.is_empty() {
                continue;
            }
            let mut told = t.told;
            let last = t.changes.iter().map(|c| c.version + 1).max();
            told.through = told.through.max(last.unwrap_or(0));
            told.left
                .extend(t.untaken.into_iter().map(|u| (u.rel, u.left)));
            let key = format!("{TOLD}{}", t.persona);
            frame.push(NewRecord::json(kinds::META, Some(&key), &told)?);
            told_of.push((t.persona, told.through));
        }
        self.store.append(&frame)?;
        self.outbox.posted(&post);
        let _write = self.persona_writes.lock().unwrap();
        for (key, through) in told_of {
            let dir = run::dir_of(&root, &key);
            if let Some(mut m) = Manifest::read(&dir) {
                m.untold.retain(|c| c.version >= through);
                m.write(&dir)?;
            }
        }
        Ok(())
    }

    /// The changes the night `id` told of.
    fn persona_files_of(&self, id: &str) -> Result<Vec<Change>> {
        let kept = self.store.get_meta(&format!("{KEY}{id}"))?;
        kept.context("that night's record is not there")
    }

    /// Whether every file of the night `id` is taken back already.
    pub(crate) fn persona_files_back(&self, id: &str) -> Result<bool> {
        let root = self.runner.state_root();
        let all = self.persona_files_of(id)?;
        Ok(theseus_store::blocking(|| {
            (all.iter()).all(|c| refresh::is_back(&run::dir_of(&root, &c.persona), c))
        }))
    }

    /// The night `id` taken back, file by file; the names of those that changed again since and stay, and whether that is all
    /// of them.
    pub(crate) fn persona_files_undo(&self, id: &str) -> Result<(Vec<String>, bool)> {
        let root = self.runner.state_root();
        let all = self.persona_files_of(id)?;
        theseus_store::blocking(|| {
            let _write = self.persona_writes.lock().unwrap();
            let mut stay = Vec::new();
            for c in &all {
                let dir = run::dir_of(&root, &c.persona);
                if refresh::back(&dir, c)? == Back::Moved {
                    stay.push(format!("{}/{}", c.persona, c.rel));
                    continue;
                }
                let speaks = self.personas().get(&c.persona).and_then(|v| {
                    let first = v.files.first()?;
                    Some(crate::config::expand(first.path()))
                });
                if speaks == Some(dir.join(&c.rel)) {
                    self.persona_soul_digest(&c.persona, &c.old)?;
                }
            }
            let none = stay.len() == all.len();
            Ok((stay, none))
        })
    }
}

/// The note: what happened, who did it, and each persona's files; then what was not taken, why, and how to take it all the
/// same. Names, counts and paths alone, never a line of a file.
fn words(done: &[Change], untaken: &[&Untaken]) -> (&'static str, &'static str, String) {
    let mut by_persona: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for c in done {
        let (rel, added, removed) = (&c.rel, c.added, c.removed);
        by_persona
            .entry(&c.persona)
            .or_default()
            .push(format!("{rel} (+{added} −{removed} lines)"));
    }
    let mut lines: Vec<String> = by_persona
        .into_iter()
        .map(|(who, files)| format!("- {who}: {}", files.join(", ")))
        .collect();
    for u in untaken {
        let (from, to) = (u.from.display(), u.to.display());
        let why = u.left.why;
        let way = match why.may_copy() {
            true => format!(" To have the agent's all the same, copy `{from}` over `{to}`."),
            false => String::new(),
        };
        let what = format!("{}/{}: {}.", u.persona, u.rel, why.words());
        lines.push(format!("- Not taken: {what}{way}"));
    }
    let title = match done.is_empty() {
        true => "An agent's file has a newer text that was not taken",
        false => "The personas' files were brought up to date",
    };
    let by = "By the nightly import, from the agents' own folders";
    (title, by, lines.join("\n"))
}

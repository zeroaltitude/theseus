//! The agents' own notes, brought in by the nightly sync (`[import.notes.folders]`, build 308).
//!
//! OpenClaw's agents keep what they learn in files: `MEMORY.md` and `memory/*.md` in each one's folder, and what else the
//! owner has read of it (`also`: a folder of guides). The owner names those folders in his settings, each with its agent; that setting, his yes on its card, is his standing say
//! (`notes::Gate` still holds every other road). None is named by default, and then nothing here runs.
//!
//! - **The daemon reads them itself**, at the end of a `theseus import sync` ([`Core::notes_sync`], from
//!   `import.sync.record`), from the folders its own settings name: no note comes in from a client, and nothing about one
//!   is asked of the caller. The read is `notes_dir::agent_notes`: no link followed, no path on the floor.
//! - **One note, one imported session**, under the agent's own tag ([`tag_of`]), so `theseus import erase --tag` takes one
//!   agent's notes back. Its label is the folder's (`sensitivity`), its place is private as every imported session's is.
//! - **Nothing is kept beside the sessions.** What is held of a note is the one session of its path under its agent's tag
//!   that is not erased. So a run cut anywhere, or run twice, goes on from what is there. Two runs at once take turns, and
//!   each reads the files in its own turn: the later one never writes what a file said before the earlier one wrote.
//! - **A changed note takes the place of its older text**: a new session, and the old one's tombstone, in ONE frame, so
//!   there is never both nor neither. A changed label is a change too.
//! - **A note whose file is gone stays.** An agent tidying its folder, a copy that stopped half way or a note held back
//!   by a check on its way here must not take a memory away. The erase does that, by the owner's hand.
//! - **A note the owner erased stays out**, whatever its file says later: a tombstone of its path is his, not a
//!   replacement's ([`REPLACED`]).
//! - **No doubles with an earlier import** ([`elsewhere`]): a note whose text another import already holds, for the same
//!   agent under the same file name, is left as it is held. Only spaces and line ends may differ, as that import cut a
//!   long file into several messages. What another import brought is never replaced nor erased from here: when such a note
//!   changes, its new text comes in and the older import keeps what it said then; when it goes back to that, the newer
//!   text goes and the older import holds it again.
//! - **It ends when it is told to**: the daemon's stop and the run's deadline are asked for at every file, every page of
//!   the imports and every note, and what was written by then is whole.
//!
//! What a note is worth, the judge says at night, as for every agent's note (`memory_pass/night.rs`).

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{anyhow, Context as _, Result};
use serde::{Deserialize, Serialize};
use theseus_protocol::import_sync::HealthSync;

use super::catalog::{Cache, Catalog};
use super::episode::{self, NOTES_SOURCE};
use super::notes_dir::{self, Note};
use super::write::{self, Counts, Frame, Sent, FRAME_RECORDS, ONE};
use super::{node_id_of, topics, Erased};
use crate::node::Body;
use crate::persona_import::nightly::Refreshed;
use crate::rpc::Core;
use crate::scrub::Cuts;
use crate::session::SessionRecord;
use crate::store::Store;

/// The last run's META key ([`LastRun`]).
pub const LAST_KEY: &str = "import.notes.last";

/// Why a session of a note is a tombstone when a newer text of the note is held instead. Any other reason is the owner's.
const REPLACED: &str = "a newer text of this note took its place";

/// The tag an agent's notes are held under.
pub fn tag_of(agent: &str) -> String {
    format!("notes-sync-{agent}")
}

/// One agent's folder, as the settings name it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Folder {
    pub agent: String,
    pub dir: PathBuf,
    pub sensitivity: String,
    /// Further folders of it to read (`also`).
    pub also: Vec<String>,
}

/// What one run did with one agent's notes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentRun {
    /// Brought in for the first time.
    pub new: u64,
    /// In place of an older text of the same note.
    pub changed: u64,
    /// Held as they are.
    pub same: u64,
    /// Held as they are by an earlier import ([`elsewhere`]).
    pub elsewhere: u64,
    /// Held, though their file is gone.
    pub gone: u64,
    /// The owner erased them: they stay out.
    pub erased: u64,
    /// Not read: too long, empty, unreadable, or named like a secret.
    pub left_out: u64,
    /// Why it stopped before its end, when it did.
    pub error: Option<String>,
}

/// The last run, stored under [`LAST_KEY`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LastRun {
    pub at_ms: u64,
    pub agents: BTreeMap<String, AgentRun>,
    /// The personas' files, kept as those agents keep them (`persona_import::nightly`).
    pub personas: Option<Refreshed>,
}

impl LastRun {
    fn sum(&self, of: impl Fn(&AgentRun) -> u64) -> u64 {
        self.agents.values().map(of).sum()
    }

    /// Whether it wrote a note.
    pub fn wrote(&self) -> bool {
        self.sum(|a| a.new + a.changed) > 0
    }

    /// The run in words: `3 new, 1 changed, 512 as they were; 2 kept whose file is gone`.
    pub fn words(&self) -> String {
        let mut out = format!(
            "{} new, {} changed, {} as they were",
            self.sum(|a| a.new),
            self.sum(|a| a.changed),
            self.sum(|a| a.same + a.elsewhere)
        );
        for (n, what) in [
            (self.sum(|a| a.gone), "kept whose file is gone"),
            (self.sum(|a| a.erased), "you erased, not brought back"),
            (self.sum(|a| a.left_out), "left out"),
        ] {
            if n > 0 {
                out.push_str(&format!("; {n} {what}"));
            }
        }
        if let Some(said) = self.personas.as_ref().and_then(Refreshed::words) {
            out.push_str(&format!("; {said}"));
        }
        out
    }

    /// What went wrong, worded, or none.
    pub fn warning(&self) -> Option<String> {
        let bad: Vec<String> = (self.agents.iter())
            .filter_map(|(a, r)| Some(format!("{a}: {}", r.error.as_ref()?)))
            .collect();
        let notes = (!bad.is_empty())
            .then(|| format!("not all agents' notes were read: {}", bad.join("; ")));
        let personas = (self.personas.as_ref())
            .and_then(|p| p.error.as_ref())
            .map(|e| format!("not all personas' files were looked at: {e}"));
        let both: Vec<String> = notes.into_iter().chain(personas).collect();
        (!both.is_empty()).then(|| both.join(". "))
    }

    /// Health's sync line with this run beside it: its words, and its warning when the sync itself has none.
    pub fn beside(&self, h: &mut HealthSync) {
        h.notes = Some(self.words());
        h.warn = h.warn.take().or_else(|| self.warning());
    }
}

/// `text` without its spaces and line ends: what two copies of one note are compared by.
fn squeezed(text: &str) -> String {
    text.chars().filter(|c| !c.is_whitespace()).collect()
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// What a run reads and writes: the store, and the imports' projection, read when it is first asked for and once a run.
pub struct At<'a> {
    store: &'a Store,
    episodes: &'a Cache,
    read: Option<Arc<Catalog>>,
}

impl<'a> At<'a> {
    pub fn new(store: &'a Store, episodes: &'a Cache) -> Self {
        Self {
            store,
            episodes,
            read: None,
        }
    }

    fn catalog(&mut self, stopping: &impl Fn() -> bool) -> Result<Option<Arc<Catalog>>> {
        if self.read.is_none() {
            let list = write::list(self.store)?;
            let got = self.episodes.at_unless(self.store, &list, stopping)?;
            self.read = got.map(|(c, _)| c);
        }
        Ok(self.read.clone())
    }
}

/// The paths of `notes` whose text another import holds already: a session not erased and not under `own`'s tag, of this
/// agent (or of none), whose place has the note's file name, and whose messages joined are the note. None once `stopping`.
fn elsewhere<'n>(
    at: &mut At<'_>,
    f: &Folder,
    notes: &[&'n Note],
    stopping: &impl Fn() -> bool,
) -> Result<Option<BTreeSet<&'n str>>> {
    let mut out = BTreeSet::new();
    if notes.is_empty() {
        return Ok(Some(out));
    }
    let Some(cat) = at.catalog(stopping)? else {
        return Ok(None);
    };
    let store = at.store;
    let mut by_name: BTreeMap<&str, Vec<&'n Note>> = BTreeMap::new();
    for n in notes {
        by_name.entry(file_name(&n.rel)).or_default().push(n);
    }
    let own = tag_of(&f.agent);
    for e in cat.placed(|place| by_name.contains_key(file_name(place))) {
        let his = (e.agent.as_ref()).is_none_or(|a| a.eq_ignore_ascii_case(&f.agent));
        if e.erased || e.tag == own || !his {
            continue;
        }
        if stopping() {
            return Ok(None);
        }
        let mut said: Vec<(u32, String)> = Vec::new();
        for (_, n) in store.session_nodes_once(&e.session_id)? {
            if let Body::Imported { idx, text, .. } = n.body {
                said.push((idx, text));
            }
        }
        said.sort_by_key(|(i, _)| *i);
        let said: String = said.iter().map(|(_, t)| squeezed(t)).collect();
        let place = e.place_name.unwrap_or_default();
        for n in by_name.get(file_name(&place)).into_iter().flatten() {
            if squeezed(&n.text) == said {
                out.insert(n.rel.as_str());
            }
        }
    }
    Ok(Some(out))
}

/// What is held of one note: its session that is not erased, how many it has had, and whether the owner erased it.
#[derive(Default)]
struct Held {
    now: Option<SessionRecord>,
    versions: u64,
    his_no: bool,
}

/// Every note held under `f`'s tag, by its path; None once `stopping`.
fn held(
    store: &Store,
    tag: &str,
    stopping: &impl Fn() -> bool,
) -> Result<Option<BTreeMap<String, Held>>> {
    let Some(sessions) = write::sessions_of_tag(store, tag, stopping)? else {
        return Ok(None);
    };
    let mut out: BTreeMap<String, Held> = BTreeMap::new();
    for rec in sessions.into_values() {
        let Some(i) = rec.imported.as_ref().filter(|i| i.source == NOTES_SOURCE) else {
            continue;
        };
        let Some(rel) = i.place.name.clone() else {
            continue;
        };
        let at = out.entry(rel).or_default();
        at.versions += 1;
        match &i.erased {
            None => at.now = Some(rec),
            Some(e) => at.his_no |= e.why.as_deref() != Some(REPLACED),
        }
    }
    Ok(Some(out))
}

/// Whether `rec` holds `n` as it is, under the label `sensitivity`.
fn as_it_is(store: &Store, rec: &SessionRecord, n: &Note, sensitivity: &str) -> Result<bool> {
    let label = (rec.imported.as_ref()).is_some_and(|i| i.labels.sensitivity == sensitivity);
    let node = store.get_node(&node_id_of(&rec.session_id, 0))?;
    let sha = n.sha256();
    Ok(label
        && matches!(node, Some((_, n)) if matches!(&n.body, Body::Imported { sha256, .. } if *sha256 == sha)))
}

/// One agent's run, the nodes the index is to forget, and whether its tag holds a tombstone.
pub struct Took {
    pub run: AgentRun,
    pub forget: Vec<String>,
    pub tombs: bool,
}

/// Bring `f`'s notes in. `floor` is every path that is never read; the daemon's stop, or the run's deadline (`stopping`),
/// ends it between two notes, and the next run goes on.
pub fn take(
    at: &mut At<'_>,
    f: &Folder,
    by: &str,
    (floor, cuts): (&[PathBuf], &Cuts),
    stopping: impl Fn() -> bool,
) -> Result<Took> {
    take_in(at, f, by, (floor, cuts), stopping, FRAME_RECORDS)
}

/// [`take`], its frames cut past `cap` records: a test's few notes are then several frames.
pub(super) fn take_in(
    at: &mut At<'_>,
    f: &Folder,
    by: &str,
    (floor, cuts): (&[PathBuf], &Cuts),
    stopping: impl Fn() -> bool,
    cap: usize,
) -> Result<Took> {
    let store = at.store;
    // Before the files are read: what this run writes is what they say while nobody else writes (the head of this file).
    let _one = ONE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut took = Took {
        run: AgentRun::default(),
        forget: Vec::new(),
        tombs: false,
    };
    let Some((walked, there)) = read(f, floor, &stopping)? else {
        return Ok(cut_short(took));
    };
    took.run.left_out =
        u64::from(walked.too_big + walked.empty + walked.unreadable + walked.secret_name);
    let tag = tag_of(&f.agent);
    let Some(mut held) = held(store, &tag, &stopping)? else {
        return Ok(cut_short(took));
    };
    took.tombs = held
        .values()
        .any(|h| h.versions > u64::from(h.now.is_some()));
    let there: BTreeSet<&str> = there.iter().map(String::as_str).collect();
    took.run.gone = (held.iter())
        .filter(|(rel, h)| h.now.is_some() && !there.contains(rel.as_str()))
        .count() as u64;
    // What is to be written, unless another import holds it: neither held as it is nor erased by the owner.
    let mut news: Vec<&Note> = Vec::new();
    for n in &walked.notes {
        if stopping() {
            return Ok(cut_short(took));
        }
        match held.get(&n.rel) {
            Some(h) if h.his_no => took.run.erased += 1,
            Some(Held { now: Some(rec), .. }) if as_it_is(store, rec, n, &f.sensitivity)? => {
                took.run.same += 1;
            }
            _ => news.push(n),
        }
    }
    let Some(others) = elsewhere(at, f, &news, &stopping)? else {
        return Ok(cut_short(took));
    };
    let mut pen = Pen {
        store,
        f,
        file: format!("the notes of {}", f.agent),
        tag,
        by,
        cuts,
        frame: Frame::new(cap),
        counts: Counts::new(store),
    };
    let mut stopped = false;
    for n in news {
        stopped = stopping();
        if stopped {
            break;
        }
        let h = held.remove(&n.rel).unwrap_or_default();
        pen.put(n, h, others.contains(n.rel.as_str()), &mut took)?;
        if pen.frame.full() {
            pen.flush()?;
            crate::pace::quiet_blocking_unless(theseus_store::pressure::BOUND, &stopping);
        }
    }
    pen.flush()?;
    if stopped {
        return Ok(cut_short(took));
    }
    if walked.cut {
        took.run.error = Some(format!(
            "more than {} notes: only the first ones were read",
            notes_dir::MAX_NOTES
        ));
    } else if !walked.missing.is_empty() {
        let named = walked.missing.join(", ");
        took.run.error = Some(format!(
            "its folder {named} is not there; the rest was read"
        ));
    }
    Ok(took)
}

/// The frame one agent's notes are written into, and what they are written with.
struct Pen<'a> {
    store: &'a Store,
    f: &'a Folder,
    tag: String,
    file: String,
    by: &'a str,
    cuts: &'a Cuts,
    frame: Frame,
    counts: Counts<'a>,
}

impl Pen<'_> {
    /// `n` into the frame, unless `by_another` import holds its text; and with it the tombstone of what `h` held of it.
    fn put(&mut self, n: &Note, h: Held, by_another: bool, took: &mut Took) -> Result<()> {
        if !by_another {
            let whose = (self.f.agent.as_str(), self.f.sensitivity.as_str());
            let v = notes_dir::agents_episode(n, &self.tag, whose, h.versions + 1);
            let e = episode::parse(&v.to_string()).map_err(|b| anyhow!("{}: {}", n.rel, b.why))?;
            let nodes = write::records_of(&e, &self.file, 1, &mut self.frame, self.cuts)?;
            write::count(self.counts.get(&self.tag)?, &e, nodes);
            self.frame.took(&self.tag, nodes, 1);
        }
        let Some(mut old) = h.now else {
            match by_another {
                true => took.run.elsewhere += 1,
                false => took.run.new += 1,
            }
            return Ok(());
        };
        let erased = Erased {
            at_ms: theseus_protocol::now_unix_ms(),
            by: self.by.to_string(),
            why: Some(REPLACED.into()),
        };
        let why = (erased, REPLACED);
        write::tombstone(self.store, &mut old, why, &mut self.frame, &mut took.forget)?;
        self.counts.get(&self.tag)?.erased += 1;
        self.frame.took(&self.tag, 0, 0);
        took.run.changed += 1;
        took.tombs = true;
        Ok(())
    }

    /// The frame written, when it holds anything.
    fn flush(&mut self) -> Result<()> {
        if self.frame.is_empty() {
            return Ok(());
        }
        let sent = Sent {
            file: &self.file,
            by: self.by,
            numbered: (None, None),
        };
        write::write_frame(self.store, &mut self.frame, &mut self.counts, &sent)
    }
}

fn cut_short(mut took: Took) -> Took {
    took.run.error = Some("stopped before its end; the next sync goes on".into());
    took
}

/// `f`'s notes and the path of every file there, none of them on the `floor`; None once `stopping`.
fn read(
    f: &Folder,
    floor: &[PathBuf],
    stopping: &impl Fn() -> bool,
) -> Result<Option<(notes_dir::Walked, Vec<String>)>> {
    let (top, real) = notes_dir::open_root(&f.dir)
        .with_context(|| format!("{} could not be opened as a folder", f.dir.display()))?;
    let guarded = |rel: &str| {
        let at = real.join(rel);
        floor
            .iter()
            .any(|p| at.starts_with(p) || p.starts_with(&at))
    };
    notes_dir::agent_notes(&top, &f.also, guarded, stopping)
        .with_context(|| format!("{} could not be read", f.dir.display()))
}

impl Core {
    /// The folders the settings name.
    pub(crate) fn notes_folders(&self) -> Vec<Folder> {
        (self.runner.cfg.import.notes.folders.iter())
            .map(|(agent, f)| Folder {
                agent: agent.clone(),
                dir: crate::config::expand(f.notes_dir.trim()),
                sensitivity: f.sensitivity.clone(),
                also: f.also.clone(),
            })
            .collect()
    }

    /// Every named folder's notes brought in, one agent after the other, then the files of the personas carried over from
    /// those folders brought up to date (`persona_import::nightly`), and the run kept for health. None when no folder
    /// is named. One agent's trouble is its own: it is said, and the others' notes come in. Never an error of the sync's.
    pub(crate) async fn notes_sync(
        self: &Arc<Self>,
        by: &str,
        late: impl Fn() -> bool + Send + Sync + 'static,
    ) -> Option<LastRun> {
        let folders = self.notes_folders();
        if folders.is_empty() {
            return None;
        }
        let agents: Vec<String> = folders.iter().map(|f| f.agent.clone()).collect();
        let (core, by) = (self.clone(), by.to_string());
        let late = Arc::new(late);
        let (over, named) = (late.clone(), folders.clone());
        let ran = tokio::task::spawn_blocking(move || {
            let stopping = || core.outbox.stopping() || late();
            let floor = crate::toolrun::floor_paths(&core.cfg);
            let cuts = core.tools.scrubber.cuts();
            let mut at = At::new(&core.store, &core.episodes);
            let mut one = |f: &Folder| -> Result<Took> {
                let took = take(&mut at, f, &by, (&floor, &cuts), stopping)?;
                if took.tombs && !stopping() {
                    // The replaced sessions' memberships go with them, as an erase's do; also those a run cut here left.
                    let board = &core.runner.ontology;
                    topics::unassign(&core.store, board, &tag_of(&f.agent), &by, stopping)?;
                }
                Ok(took)
            };
            folders.iter().map(&mut one).collect::<Vec<_>>()
        })
        .await;
        let ran = ran.unwrap_or_else(|e| {
            let why = e.to_string();
            agents.iter().map(|_| Err(anyhow!("{why}"))).collect()
        });
        let mut last = LastRun::default();
        for (agent, took) in agents.into_iter().zip(ran) {
            let run = match took {
                Ok(t) => {
                    self.forget(t.forget).await;
                    t.run
                }
                Err(e) => AgentRun {
                    error: Some(format!("{e:#}")),
                    ..AgentRun::default()
                },
            };
            last.agents.insert(agent, run);
        }
        let stopping = || self.outbox.stopping() || over();
        last.personas = self.personas_refresh(named, stopping).await;
        last.at_ms = theseus_protocol::now_unix_ms();
        let kept = theseus_store::blocking(|| self.store.put_meta(LAST_KEY, &last));
        if let Err(e) = kept {
            tracing::warn!(error = %format!("{e:#}"), "the notes' run could not be kept for health");
        }
        Some(last)
    }

    /// The last run, while a folder is named.
    pub(crate) fn notes_last(&self) -> Option<LastRun> {
        if self.runner.cfg.import.notes.folders.is_empty() {
            return None;
        }
        self.store.get_meta(LAST_KEY).ok().flatten()
    }
}

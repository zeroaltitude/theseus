//! What the job reads of the imported archive (theseus-slvl.6): the episodes
//! that are evidence about the owner, as lines of his own words.
//!
//! - **Which episodes.** By their labels, in this order: a USER-style file
//!   (`USER.md`, `user-…`), a feedback note (`feedback` in the file's path,
//!   the place's name or a topic), an SOP (`book_hint` `sop`), and a
//!   `decision_or_preference` triage. Anything else is not read at all.
//! - **Every label is read** (anything goes, 2026-11-22): a
//!   partner-confidential episode is evidence as any other.
//! - **Whose words.** A conversation (`decision`) gives the owner's own
//!   messages (`Integrity::Operator`) only. A note (a file the owner kept,
//!   or his earlier assistant's USER file about him) gives operator and
//!   agent text, never outside text.
//! - **Lines.** A note is split into its lines and bullets, a message into
//!   its paragraphs; each is cut to [`LINE_CHARS`], and an episode gives at
//!   most [`PER_EPISODE`].
//! - **What is not about him** (an assistant's instructions to itself, one task's detail) is not read off the words here:
//!   the run asks the judge about the lines it is about to draft from (`run.rs`, `about_owner.v1`).

use std::collections::BTreeSet;
use std::path::Path;
use theseus_protocol::{CardObservation, ObservationState};

use anyhow::Result;

use crate::import::{shown, write, ImportedFrom, Integrity};
use crate::node::Body;
use crate::scrub::{safe, Cuts};
use crate::store::Store;

/// The longest line kept, in characters.
pub const LINE_CHARS: usize = 300;
/// The most lines one episode gives.
pub const PER_EPISODE: usize = 40;
/// The fewest words a line has.
pub const MIN_WORDS: usize = 4;
/// Where an owner's own message stands, for the judge.
const HIS_MESSAGE: &str = "his own message";

/// What an episode is evidence of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    User,
    Feedback,
    Sop,
    Decision,
    /// A live observation (theseus-6f8t0): the owner's own words, kept at the
    /// end of an exchange by the observer.
    Live,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::User => "user",
            Kind::Feedback => "feedback",
            Kind::Sop => "sop",
            Kind::Decision => "decision",
            Kind::Live => "live",
        }
    }

    /// A note, not a conversation: its agent text counts too.
    fn note(self) -> bool {
        !matches!(self, Kind::Decision | Kind::Live)
    }
}

/// One line of the owner's words, and the node it came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub text: String,
    pub node: String,
    pub at_ms: u64,
}

/// One episode that is evidence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Episode {
    pub id: String,
    pub session_id: String,
    pub kind: Kind,
    pub end_ms: u64,
    /// The node that cites it: its summary, else its first line's.
    pub anchor: String,
    /// Where it stands, as the judge is told: the note's name, or his own message.
    pub from: String,
    /// A partner's matter ([`ImportedFrom::a_partners`]).
    pub partners: bool,
    pub lines: Vec<Line>,
}

/// What a scan found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Scan {
    pub episodes: Vec<Episode>,
    /// Records under the tags' prefix that could not be read as a tag's
    /// counts: their sessions are not read.
    pub tags_unread: u64,
}

/// What `i` is evidence of, by its labels alone.
pub fn classify(i: &ImportedFrom) -> Option<Kind> {
    let file = Path::new(&i.file)
        .file_name()
        .map(|f| f.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let name = i.place.name.as_deref().unwrap_or("").to_lowercase();
    let user = |s: &str| {
        let stem = s.split('.').next().unwrap_or("");
        stem == "user" || s.starts_with("user-") || s.starts_with("user_")
    };
    if user(&file) || user(&name) {
        return Some(Kind::User);
    }
    let feedback = |s: &str| s.contains("feedback");
    // The whole path: a note in a `feedback/` directory is feedback.
    if feedback(&i.file.to_lowercase())
        || feedback(&name)
        || i.labels.topic.iter().any(|t| feedback(&t.to_lowercase()))
    {
        return Some(Kind::Feedback);
    }
    if i.labels.book_hint.as_deref() == Some("sop") {
        return Some(Kind::Sop);
    }
    if i.triage
        .as_ref()
        .is_some_and(|t| t.category == "decision_or_preference")
    {
        return Some(Kind::Decision);
    }
    None
}

/// The lines of one text: its bullets and paragraphs, markdown marks off.
pub fn lines_of(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut open = false;
    for raw in text.lines() {
        let t = raw.trim();
        if t.is_empty() || t.starts_with("```") || t.starts_with("---") {
            open = false;
            continue;
        }
        let bullet = t.starts_with(['-', '*', '•', '>'])
            || t.starts_with('#')
            || t.chars().take_while(char::is_ascii_digit).count() > 0
                && t.trim_start_matches(|c: char| c.is_ascii_digit())
                    .starts_with(['.', ')']);
        let clean = t
            .trim_start_matches(['-', '*', '•', '>', '#', ' '])
            .trim_start_matches(|c: char| c.is_ascii_digit())
            .trim_start_matches(['.', ')', ' '])
            .replace("**", "");
        if clean.is_empty() {
            continue;
        }
        if open && !bullet {
            if let Some(last) = out.last_mut() {
                last.push(' ');
                last.push_str(&clean);
            }
        } else {
            out.push(clean);
            open = true;
        }
    }
    let cuts = Cuts::live();
    out.into_iter()
        .map(|l| cut(&cuts, &l, LINE_CHARS))
        .filter(|l| l.split_whitespace().count() >= MIN_WORDS)
        .collect()
}

fn cut(cuts: &Cuts, s: &str, max: usize) -> String {
    let one: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    safe::head_marked_with(cuts, &one, max)
}

/// Read the archive's evidence. A read for a job, off every turn: it walks
/// the tags' session records, and the nodes of the evidence episodes alone. What is `withdrawn` (labelled wrong or
/// stale), or carries an injection label, is no evidence.
pub fn scan(store: &Store, withdrawn: &BTreeSet<String>) -> Result<Scan> {
    let mut out = Scan::default();
    let list = write::list(store)?;
    out.tags_unread = list.unread.len() as u64;
    for tag in list.tags {
        let sessions = write::sessions_of_tag(store, &tag.tag, &|| false)?.unwrap_or_default();
        for (sid, rec) in sessions {
            let Some(i) = rec.imported else { continue };
            if i.erased.is_some() {
                continue;
            }
            let Some(kind) = classify(&i) else { continue };
            if let Some(e) = episode(store, &sid, (&i, kind), withdrawn)? {
                out.episodes.push(e);
            }
        }
    }
    out.episodes.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(out)
}

/// Whether `e` still stands as it was read: not erased since, and no line of it withdrawn or labelled injection.
pub fn still_there(store: &Store, e: &Episode, withdrawn: &BTreeSet<String>) -> bool {
    let nodes: BTreeSet<&String> = e.lines.iter().map(|l| &l.node).collect();
    if (nodes.iter())
        .any(|&n| withdrawn.contains(n) || crate::recall::node_injected(store, n, &e.session_id))
    {
        return false;
    }
    let rec = store.get_session::<crate::session::SessionRecord>(&e.session_id);
    matches!(rec, Ok(Some(r)) if r.imported.as_ref().is_some_and(|i| i.erased.is_none()))
}

fn episode(
    store: &Store,
    sid: &str,
    (i, kind): (&ImportedFrom, Kind),
    withdrawn: &BTreeSet<String>,
) -> Result<Option<Episode>> {
    let mut lines = Vec::new();
    let mut summary = None;
    for (_, n) in shown(store, store.session_nodes(sid)?)? {
        if withdrawn.contains(&n.id) || crate::recall::node_injected(store, &n.id, sid) {
            continue;
        }
        match n.body {
            Body::Imported {
                text, integrity, ..
            } => {
                let ok = match integrity {
                    Integrity::Operator => true,
                    Integrity::Agent => kind.note(),
                    Integrity::Outside => false,
                };
                if !ok {
                    continue;
                }
                lines.extend(lines_of(&text).into_iter().map(|text| Line {
                    text,
                    node: n.id.clone(),
                    at_ms: n.created_at_ms,
                }));
            }
            Body::ImportedSummary { .. } => summary = Some(n.id),
            _ => {}
        }
    }
    lines.truncate(PER_EPISODE);
    let Some(first) = lines.first() else {
        return Ok(None);
    };
    Ok(Some(Episode {
        id: i.episode_id.clone(),
        session_id: sid.to_string(),
        kind,
        end_ms: i.as_of.end_ms,
        anchor: summary.unwrap_or_else(|| first.node.clone()),
        from: match kind.note() || i.place.kind == "file" {
            true => i.place.name.clone().unwrap_or_else(|| "a note".into()),
            false => HIS_MESSAGE.into(),
        },
        partners: i.a_partners(),
        lines,
    }))
}

/// The open observations (theseus-6f8t0), oldest first, each as an episode
/// anchored at its first cited message: its session, its time, its one line.
/// `episodes[i]` is `observations[i]`'s. An observation citing no node is
/// left out (the observer writes at least one). Read from the store alone: no
/// archive record.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LiveScan {
    pub episodes: Vec<Episode>,
    pub observations: Vec<CardObservation>,
}

/// Every open `card.obs.<id>`, as [`LiveScan`] holds them.
pub fn observations(store: &Store) -> Result<LiveScan> {
    let mut open = super::state::observations(store, Some(ObservationState::Open))?;
    open.retain(|o| !o.nodes.is_empty());
    open.sort_by(|a, b| (a.at_ms, &a.id).cmp(&(b.at_ms, &b.id)));
    let episodes = open
        .iter()
        .map(|o| Episode {
            id: o.id.clone(),
            session_id: o.session.clone(),
            kind: Kind::Live,
            end_ms: o.at_ms,
            anchor: o.nodes[0].clone(),
            from: HIS_MESSAGE.into(),
            partners: false,
            lines: vec![Line {
                text: o.text.clone(),
                node: o.nodes[0].clone(),
                at_ms: o.at_ms,
            }],
        })
        .collect();
    Ok(LiveScan {
        episodes,
        observations: open,
    })
}

//! A repository's instruction trust (theseus-wadu, phase 2): the owner's
//! grant of one repository's `AGENTS.md` and `CLAUDE.md` to the system block,
//! and the revoke of it (`docs/design/project-context.md` §7).

use serde_json::{json, Value};
use theseus_protocol::projects::SessionProjectChanged;
use theseus_protocol::LedgerKind;
use theseus_protocol::NarrativePart::{Approval, Context, Session};
use theseus_protocol::{notify, Event};

use super::{Fact, Say};

/// A grant given or taken back. The row carries the repository's id and
/// root, who acted and by what route; `undo` names the opposite command.
pub struct ProjectTrust<'a> {
    pub id: &'a str,
    pub root: &'a str,
    /// True for a grant, false for a revoke.
    pub granted: bool,
    pub by: &'a str,
    pub via: &'a str,
}

impl Fact for ProjectTrust<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::ProjectTrust);

    fn row(&self) -> Value {
        let undo = if self.granted { "untrust" } else { "trust" };
        json!({"repo": self.id, "root": self.root, "granted": self.granted,
            "by": self.by, "via": self.via,
            "undo": format!("theseus project {undo} {}", self.root)})
    }

    fn narrate(&self, say: &mut Say<'_>) {
        let what = if self.granted {
            "trusted: its AGENTS.md and CLAUDE.md join the system block from the next turn"
        } else {
            "no longer trusted: its instruction files are named, not read"
        };
        say.line(Approval, format!("Repository {} {what}.", self.id));
    }
}

/// `project.changed` (§8, "After a grant"): one of a granted repository's
/// instruction files is not what the last compile that read it saw. One row
/// a file, riding the turn's next frame with the sighting that now stands.
/// Digests, never text: the file holds the text, and the owner reads the
/// file.
///
/// It is the ledger's half of the notice; the block's half is
/// `project_context::change::Observed::line`, which puts the same fact in
/// the model's own transcript.
pub struct ProjectChanged<'a> {
    /// The repository's id (`repo_id`) and its canonical root.
    pub id: &'a str,
    pub root: &'a str,
    /// The file, as the block's header and the manifest show it.
    pub path: &'a str,
    /// Digests; empty is absent -- a file that has appeared, or gone.
    pub old: &'a str,
    pub new: &'a str,
    /// Whether this compile read the new text: false at `ask` posture, where
    /// the file waits for the owner to grant the repository again.
    pub carried: bool,
}

impl Fact for ProjectChanged<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::ProjectChanged);

    fn row(&self) -> Value {
        json!({"repo": self.id, "root": self.root, "path": self.path,
            "old": self.old, "new": self.new, "carried": self.carried})
    }

    fn narrate(&self, say: &mut Say<'_>) {
        let what = match (self.old.is_empty(), self.new.is_empty()) {
            (true, _) => "is new",
            (_, true) => "is gone",
            _ => "changed",
        };
        let did = match self.carried {
            true => "its text is carried",
            false => "it is named and not read until the repository is granted again",
        };
        say.line(
            Context,
            format!(
                "Context: {} {what} in the trusted repository {}: {did}.",
                self.path, self.id
            ),
        );
    }
}

/// What a conversation files its work under changed (issue 157): its row, the notification that has every open page read
/// it again, and a line. Ids alone: a project's title is private, and the row is read wherever the session's are.
pub struct SessionProject<'a> {
    pub session_id: &'a str,
    pub was: Option<&'a str>,
    pub project: Option<&'a str>,
    /// One talk of it alone, by its turns; else the conversation.
    pub turns: &'a [String],
    pub by: &'a str,
    pub via: &'a str,
}

impl Fact for SessionProject<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::SessionProject);
    const METHOD: Option<&'static str> = Some(notify::SESSION_PROJECT);

    fn row(&self) -> Value {
        let mut row =
            json!({"was": self.was, "project": self.project, "by": self.by, "via": self.via});
        if !self.turns.is_empty() {
            row["turns"] = json!(self.turns);
        }
        row
    }

    fn event(&self) -> Option<Event> {
        Some(Event::SessionProject(SessionProjectChanged {
            session_id: self.session_id.into(),
            project: self.project.map(str::to_string),
            by: self.by.into(),
        }))
    }

    fn narrate(&self, say: &mut Say<'_>) {
        let what = match (self.project, self.turns.is_empty()) {
            (Some(p), true) => format!("files its work under {p}"),
            (Some(p), false) => format!("has one talk filed under {p}"),
            (None, true) => "is in no project".into(),
            (None, false) => "has one talk filed under no project".into(),
        };
        say.line(
            Session,
            format!("Project: {} {what} now ({}).", self.session_id, self.by),
        );
    }
}

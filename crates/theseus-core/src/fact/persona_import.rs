//! The persona import's fact (theseus-a8n7). A row holds ids, counts and
//! digests, never the agent's words.

use serde_json::{json, Value};
use theseus_protocol::LedgerKind;
use theseus_protocol::NarrativePart::Session;

use super::{Fact, Say};

/// A persona's files were carried over (`persona.imported`), and this much
/// feedback was found in its notes. Written only when the
/// import wrote something: a dry run writes nothing. The nightly sync writes
/// it too, for the files it brought up to date (build 319).
pub struct PersonaImported<'a> {
    pub name: &'a str,
    pub agent: &'a str,
    pub version: u32,
    pub files: usize,
    pub unchanged: bool,
    pub feedback: usize,
    /// The nightly sync brought `files` of them up to date, by itself.
    pub refreshed: bool,
}

impl Fact for PersonaImported<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::PersonaImported);

    fn row(&self) -> Value {
        let mut row = json!({"persona": self.name, "agent": self.agent, "version": self.version,
               "files": self.files, "unchanged": self.unchanged,
               "feedback": self.feedback});
        if self.refreshed {
            row["refreshed"] = json!(true);
        }
        row
    }

    fn narrate(&self, say: &mut Say<'_>) {
        if self.refreshed {
            let (name, agent, n) = (self.name, self.agent, self.version);
            let files = self.files;
            let line = format!(
                "Persona {name} brought up to date from agent {agent} as version {n} ({files} files)."
            );
            say.line(Session, line);
            return;
        }
        say.line(
            Session,
            format!(
                "Persona {} imported from agent {} as version {} ({} files, {} pieces of feedback found in its notes).",
                self.name,
                self.agent,
                self.version,
                self.files,
                self.feedback
            ),
        );
    }
}

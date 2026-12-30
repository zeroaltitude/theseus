//! The persona import's fact (theseus-a8n7). A row holds ids, counts and
//! digests, never the agent's words.

use serde_json::{json, Value};
use theseus_protocol::LedgerKind;
use theseus_protocol::NarrativePart::Session;

use super::{Fact, Say};

/// A persona's files were carried over (`persona.imported`), and this much
/// feedback was found in its notes. Written only when the
/// import wrote something: a dry run writes nothing.
pub struct PersonaImported<'a> {
    pub name: &'a str,
    pub agent: &'a str,
    pub version: u32,
    pub files: usize,
    pub unchanged: bool,
    pub feedback: usize,
}

impl Fact for PersonaImported<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::PersonaImported);

    fn row(&self) -> Value {
        json!({"persona": self.name, "agent": self.agent, "version": self.version,
               "files": self.files, "unchanged": self.unchanged,
               "feedback": self.feedback})
    }

    fn narrate(&self, say: &mut Say<'_>) {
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

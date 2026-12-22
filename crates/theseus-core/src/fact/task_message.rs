//! A task's messages (issue 148, `task_message.rs`) and a panel's steps (`task_panel.rs`): each message sent
//! (`task.messaged`), each read by its receiver (`task.message_read`), and each step of a panel (`task.panel`).

use serde_json::{json, Value};
use theseus_protocol::LedgerKind;
use theseus_protocol::NarrativePart::Session;

use super::{Fact, Say};
use crate::task_message::Sent;

/// A message put in a task's inbox (`task.messaged`), in the sender's session. The row keeps no copy of the
/// words: they are in the inbox record, and in the receiver's node once read.
pub struct TaskMessaged<'a> {
    pub to: &'a str,
    pub to_short: &'a str,
    pub message: &'a Sent,
}

impl Fact for TaskMessaged<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::TaskMessaged);

    fn row(&self) -> Value {
        json!({"message": self.message.id, "to": self.to, "from": self.message.from,
            "role": self.message.role, "kind": self.message.kind,
            "chars": self.message.text.chars().count()})
    }

    fn narrate(&self, say: &mut Say<'_>) {
        say.line(
            Session,
            format!(
                "A message ({} characters) went to task {}: it reads it at its next step, as outside text.",
                self.message.text.chars().count(),
                self.to_short
            ),
        );
    }
}

/// Messages a task read at a loop boundary (`task.message_read`), in its own session: their nodes ride in the
/// same frame as this row.
pub struct TaskMessageRead<'a> {
    pub messages: &'a [String],
    pub loop_index: u32,
}

impl Fact for TaskMessageRead<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::TaskMessageRead);

    fn row(&self) -> Value {
        json!({"messages": self.messages, "loop": self.loop_index})
    }

    fn narrate(&self, say: &mut Say<'_>) {
        say.line(
            Session,
            format!(
                "{} from other tasks joined this turn before loop {}, as outside text.",
                crate::narrative::count(self.messages.len() as u64, "message", "messages"),
                self.loop_index
            ),
        );
    }
}

/// A panel's step (`task.panel`): opened, a wave started, or ended; its whole state rides in the META record,
/// and the row says what changed.
pub struct TaskPanelStep<'a> {
    pub panel: &'a str,
    pub title: &'a str,
    /// `opened`, `wave`, `verdict`, or `ended`.
    pub step: &'a str,
    pub round: u32,
    pub detail: Value,
}

impl Fact for TaskPanelStep<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::TaskPanel);

    fn row(&self) -> Value {
        json!({"panel": self.panel, "title": self.title, "step": self.step, "round": self.round,
            "detail": self.detail})
    }

    fn narrate(&self, say: &mut Say<'_>) {
        say.line(
            Session,
            format!(
                "The panel \"{}\": {} (round {}).",
                self.title, self.step, self.round
            ),
        );
    }
}

//! What he mentioned, put into tasks (issue 167): one row for each message that was worked through, or that a call was paid
//! for. Counts and money, never his words: those are the tasks' own.

use serde_json::{json, Value};
use theseus_protocol::LedgerKind;
use theseus_protocol::NarrativePart::Session;

use super::{Fact, Say};

/// `todo.noted`. Its cost is the day's model spend (`day_ceiling::SPEND_KINDS`).
pub struct TodoNoted<'a> {
    pub turn: &'a str,
    /// `todo.v1`'s judgment; none where the turn wrote the task down itself.
    pub judgment: Option<&'a str>,
    pub model: &'a str,
    pub cost_usd: f64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    /// What the message was put into, what of it was written down or asked about, and how many he is asked about.
    pub things: u32,
    pub written: u32,
    pub asked: u32,
    pub failed: Option<&'a str>,
}

impl Fact for TodoNoted<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::TodoNoted);

    fn row(&self) -> Value {
        let mut v = json!({"turn": self.turn, "judgment": self.judgment, "model": self.model,
               "cost_usd": self.cost_usd,
               "input_tokens": self.input_tokens, "output_tokens": self.output_tokens,
               "things": self.things, "written": self.written, "asked": self.asked});
        if let Some(f) = self.failed {
            v["failed"] = json!(f);
        }
        v
    }

    fn narrate(&self, say: &mut Say<'_>) {
        say.line(
            Session,
            format!(
                "What the owner mentioned: {} read, {} on his list, {} asked about, for {}.",
                self.things,
                self.written,
                self.asked,
                crate::narrative::dollars(theseus_judge::price::usd_to_micros(self.cost_usd))
            ),
        );
    }
}

//! A person's messages taken into the turn that was running when they came
//! (`turn.steered`, theseus-qu1lc; `turn/steer_step.rs`).

use serde_json::{json, Value};
use theseus_protocol::NarrativePart::Model;
use theseus_protocol::{notify, Event, LedgerKind};

use super::{Fact, Say};
use crate::trace::Trace;

/// The loop boundary took `nodes` (one per message, in arrival order) into
/// the turn, before the loop `loop_index`'s model call. Their nodes ride in
/// the same frame as this row, and each message's queued request is answered
/// with the turn's result.
pub struct TurnSteered<'a> {
    pub nodes: &'a [String],
    pub loop_index: u32,
    /// The longest any waited in the queue, in milliseconds.
    pub waited_ms: u64,
}

impl Fact for TurnSteered<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::TurnSteered);

    fn row(&self) -> Value {
        json!({"nodes": self.nodes, "loop": self.loop_index, "waited_ms": self.waited_ms})
    }

    fn span(&self, trace: &mut Trace) {
        trace.mark(
            "steered",
            "mark",
            json!({"messages": self.nodes.len(), "loop": self.loop_index, "waited_ms": self.waited_ms}),
        );
    }

    fn narrate(&self, say: &mut Say<'_>) {
        say.line(
            Model,
            format!(
                "{} message(s) sent while this turn ran join it before loop {} ({} ms queued), \
                 and none runs as a turn of its own.",
                self.nodes.len(),
                self.loop_index,
                self.waited_ms
            ),
        );
    }
}

/// A message sent into a running turn, answered beside it (build 314; `turn/beside_step.rs`). Its row rides in the frame
/// that settles the call, with the post.
pub struct AnsweredBeside<'a> {
    pub session_id: &'a str,
    /// The words' node; none when the message wanted none.
    pub node: Option<&'a str>,
    pub model: &'a str,
    /// The work still owes the message something.
    pub more: bool,
    /// From the message's arrival to its words, and the call's own time, in milliseconds.
    pub waited_ms: u64,
    pub call_ms: u64,
    pub usage: &'a theseus_protocol::Usage,
    pub cost_usd: f64,
}

impl Fact for AnsweredBeside<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::TurnAnsweredBeside);
    const METHOD: Option<&'static str> = Some(notify::NODE_WRITTEN);

    /// The surfaces read the words from the session's history, which has them from now (`crate::answered`).
    fn event(&self) -> Option<Event> {
        let node = self.node?;
        Some(Event::NodeWritten(theseus_protocol::NodeWritten {
            session_id: self.session_id.into(),
            node_id: node.into(),
            kind: theseus_protocol::NodeWritten::ANSWER.into(),
        }))
    }

    fn row(&self) -> Value {
        json!({"node": self.node, "model": self.model, "more": self.more, "waited_ms": self.waited_ms,
               "call_ms": self.call_ms, "usage": self.usage, "cost_usd": self.cost_usd})
    }

    fn narrate(&self, say: &mut Say<'_>) {
        let what = match (self.node, self.more) {
            (None, _) => "wants no words back",
            (Some(_), true) => "is answered beside the turn, and the turn still owes it something",
            (Some(_), false) => "is answered beside the turn",
        };
        say.line(
            Model,
            format!(
                "A message sent while this turn runs {what} ({} ms, ${:.4}).",
                self.waited_ms, self.cost_usd
            ),
        );
    }
}

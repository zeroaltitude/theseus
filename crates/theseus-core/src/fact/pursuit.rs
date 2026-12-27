//! The pursuit's rows (issue 73, Phase 2; `pursuit.rs`): opened on the owner's
//! yes, driven turn after turn, waiting on one named question to him, ended.
//! Each rides a frame its site writes anyway: the opening's the task's open,
//! the rest the pursuit's turn's end.

use serde_json::{json, Value};
use theseus_protocol::LedgerKind;
use theseus_protocol::NarrativePart::Context;

use super::{Fact, Say};
use crate::pursuit::Pursuit;

/// `pursuit.opened`: a task opened to pursue the owner's yes.
pub struct PursuitOpened<'a> {
    pub pursuit: &'a Pursuit,
}

impl Fact for PursuitOpened<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::PursuitOpened);

    fn row(&self) -> Value {
        crate::pursuit::opened_row(self.pursuit)
    }

    fn narrate(&self, say: &mut Say<'_>) {
        say.line(
            Context,
            format!(
                "Context: pursuing \"{}\" on the owner's yes, with a budget of {}.",
                self.pursuit.title,
                self.pursuit.budget()
            ),
        );
    }
}

/// `pursuit.driven`: a pursuit's turn that would have ended and reported
/// parks on the driver's wake instead. `progress` says whether the turn moved
/// (a plan item closed, a file changed, a command run); `idle` counts the turns
/// in a row that did not; `advice` is delay.v1's course when it was asked.
pub struct PursuitDriven<'a> {
    pub session: &'a str,
    pub progress: bool,
    pub idle: u32,
    pub items_done: u32,
    pub items: u32,
    pub next_at_ms: u64,
    pub advice: Option<&'a str>,
}

impl Fact for PursuitDriven<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::PursuitDriven);

    fn row(&self) -> Value {
        let mut v = json!({"session": self.session, "progress": self.progress, "idle": self.idle,
                           "items_done": self.items_done, "items": self.items,
                           "next_at_ms": self.next_at_ms});
        if let Some(a) = self.advice {
            v["advice"] = json!(a);
        }
        v
    }

    fn narrate(&self, say: &mut Say<'_>) {
        let how = if self.progress {
            "it moved".to_string()
        } else {
            format!("{} idle turn(s) in a row", self.idle)
        };
        say.line(Context, format!("Context: the pursuit goes on ({how})."));
    }
}

/// `pursuit.asked`: a pursuit waits on one named question to the owner
/// (three idle turns, or the adviser's stop, or its day's turns spent).
pub struct PursuitAsked<'a> {
    pub session: &'a str,
    pub question: &'a str,
    pub why: &'a str,
}

impl Fact for PursuitAsked<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::PursuitAsked);

    fn row(&self) -> Value {
        json!({"session": self.session, "question": self.question, "why": self.why})
    }

    fn narrate(&self, say: &mut Say<'_>) {
        say.line(
            Context,
            format!("Context: the pursuit waits on the owner ({}).", self.why),
        );
    }
}

/// `pursuit.ended`: `done` or `failed` when the task closed itself, or
/// `abandoned` when the owner stopped it.
pub struct PursuitEnded<'a> {
    pub session: &'a str,
    pub how: &'a str,
    pub turns: u32,
}

impl Fact for PursuitEnded<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::PursuitEnded);

    fn row(&self) -> Value {
        json!({"session": self.session, "how": self.how, "turns": self.turns})
    }

    fn narrate(&self, say: &mut Say<'_>) {
        say.line(
            Context,
            format!("Context: the pursuit ended, {}.", self.how),
        );
    }
}

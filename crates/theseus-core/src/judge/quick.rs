//! The reply's shape (issue 131, the owner's design of 2026-12-16 16:20): two questions route.v23 asks beside
//! `model`, in the same call, "does this need tools" and "does it lean on much history". The turn acts on them
//! (`turn::route_step::quick`): a quick reply that needs neither is compiled for the model that answers it with a
//! small history budget and no tools, which is what lets a fast model with a small window take a quick reply from
//! a long conversation.
//!
//! Only an answer that can act counts: a judgment that acts, answered, each answer at its question's
//! `confirm` bar or over it. Anything else (unsure, unanswered, an older route pack that asks neither) is no
//! shape, and the turn is compiled as it always was.

use theseus_judge::band::Band;
use theseus_judge::{Answer, Ask, Judgment};

/// The shape's two questions left out of `ask`: where nothing reads them.
pub(super) fn unasked(ask: &mut Ask) {
    ask.asked
        .retain(|a| ![TOOLS, HISTORY].contains(&a.def.as_str()));
}

/// The tools question's id in the route pack, and its two options.
pub const TOOLS: &str = "tools";
/// The reply needs a tool (the question's `no_match`).
pub const NEEDS_TOOLS: &str = "needs_tools";
/// The reply is words alone.
pub const NO_TOOLS: &str = "no_tools";
/// The reply needs tools that only read (issue 132, route.v23): a file read, a folder listed, files searched.
pub const READS: &str = "reads";
/// The history question's id in the route pack.
pub const HISTORY: &str = "history";

/// How much of the conversation before the message a good reply leans on: the history question's options.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum History {
    /// The message stands on its own.
    None,
    /// The last exchange or two.
    Recent,
    /// More than that (the question's `no_match`).
    Much,
}

impl History {
    fn of(id: &str) -> Option<Self> {
        match id {
            "none" => Some(Self::None),
            "recent" => Some(Self::Recent),
            "much" => Some(Self::Much),
            _ => None,
        }
    }

    /// The option's id, as the pack names it.
    pub fn id(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Recent => "recent",
            Self::Much => "much",
        }
    }
}

/// The two answers, each only where it can act.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Shape {
    /// `Some(false)`: the reply needs no tool; `Some(true)`: it needs one.
    pub tools: Option<bool>,
    pub history: Option<History>,
    /// The tools it needs only read (issue 132, route.v23's `reads`): `tools` is `Some(true)` with it.
    pub reads: bool,
    /// The reply needs no tool, answered at the tools question's act bar (issue 137): Jev's tool picks load nothing.
    pub no_tools_acts: bool,
}

impl Shape {
    /// A quick reply: no tool, and no more history than the last exchange or two. What history it leans on.
    pub fn quick(&self) -> Option<History> {
        match (self.tools, self.history) {
            (Some(false), Some(h @ (History::None | History::Recent))) => Some(h),
            _ => None,
        }
    }

    /// A reply whose tools only read (issue 132): it is offered `tool_allow::READS` alone.
    pub fn reads(&self) -> bool {
        self.reads && self.tools == Some(true)
    }
}

/// The shape a route judgment answered, or none: see the module comment for what counts.
pub fn shape_of(j: &Judgment) -> Option<Shape> {
    if !j.actionable() {
        return None;
    }
    let sure = |q: &str| {
        let a = j.answer(q)?;
        match &a.answer {
            Answer::Choice { choice, .. } if a.band.band != Band::Escalate => Some(choice.clone()),
            _ => None,
        }
    };
    let tools = sure(TOOLS);
    let no_tools_acts = j.answer(TOOLS).is_some_and(|a| {
        a.band.band == Band::Act
            && matches!(&a.answer, Answer::Choice { choice, .. } if choice == NO_TOOLS)
    });
    let shape = Shape {
        tools: tools.as_deref().and_then(|c| match c {
            NO_TOOLS => Some(false),
            NEEDS_TOOLS | READS => Some(true),
            _ => None,
        }),
        history: sure(HISTORY).and_then(|c| History::of(&c)),
        reads: tools.as_deref() == Some(READS),
        no_tools_acts,
    };
    (shape != Shape::default()).then_some(shape)
}

#[cfg(test)]
mod tests;

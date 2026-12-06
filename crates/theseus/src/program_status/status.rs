//! The conversation's state as the terminal's records (issue 78, line 1): what a
//! client hears from the daemon, and the reports it makes of it. Pure: no I/O and
//! no clock. A client feeds it the events of the conversation and writes the
//! reports that come back, in order with its own output.
//!
//! The root record follows the conversation:
//!
//! | what happens | the root says |
//! | --- | --- |
//! | the client starts, nothing is running | `idle` |
//! | a turn runs | `working`, the call in flight in words (`Read README.md`), else `thinking` |
//! | an approval waits | `blocked`, kind `permission`, the card's one line |
//! | the owner's question waits | `blocked`, kind `question`, the question |
//! | the turn ends | `done`, the reply's first line |
//! | the turn fails, is refused or is cut | `error`, why |
//! | the owner interrupts | `idle` |
//!
//! The reports are the root's alone, so a caller that wants a record for each
//! running task or job adds them (`children`, line 2).

use theseus_protocol::term::words::summarize;
use theseus_protocol::work::ask::OWNER_ASK;
use theseus_protocol::{ConfirmRequest, ConfirmResolved, Event, TurnSubmitResult};

use super::records::Records;
use super::wire::{Kind, Report, State};
use crate::outcome::TurnEnd;

/// What a turn is doing when no card waits on the owner.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Phase {
    Idle,
    Working,
    /// Ended well: the reply's first line.
    Done(String),
    /// Ended badly: why.
    Failed(String),
}

/// A card that waits on the owner.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Ask {
    /// The correlation id its answer names.
    id: String,
    kind: Kind,
    /// Its one line.
    line: String,
    /// A spend-limit question: declined, nothing runs after it.
    budget: bool,
}

impl Ask {
    /// An approval says who wants to do what; the model's own question says the
    /// question. A card with neither says why the gate holds the call.
    fn of(c: &ConfirmRequest) -> Self {
        let owner_ask = c.tool == OWNER_ASK;
        let line = if owner_ask {
            c.input
                .get("question")
                .and_then(|q| q.as_str())
                .map(str::to_string)
        } else {
            c.plain
                .as_ref()
                .and_then(|p| p.lines().into_iter().next())
                .filter(|l| !l.trim().is_empty())
        };
        Self {
            id: c.correlation_id.clone(),
            kind: if owner_ask {
                Kind::Question
            } else {
                Kind::Permission
            },
            line: line.unwrap_or_else(|| c.reason.clone()),
            budget: c.budget.is_some(),
        }
    }
}

/// The root record of one conversation.
#[derive(Debug)]
pub struct Status {
    /// Only this session's events count; none: every event the connection
    /// brings is the conversation's (`ask`'s connection hears one session).
    session: Option<String>,
    records: Records,
    phase: Phase,
    /// The calls proposed and not yet ended, oldest first, each as words.
    flight: Vec<(String, String)>,
    /// The cards that wait on the owner, oldest first.
    asks: Vec<Ask>,
}

impl Status {
    pub fn new(session: Option<&str>) -> Self {
        Self {
            session: session.map(str::to_string),
            records: Records::default(),
            phase: Phase::Idle,
            flight: Vec::new(),
            asks: Vec::new(),
        }
    }

    /// The conversation is this session from now on: the one the client opened
    /// or came back to.
    pub fn follow(&mut self, session: &str) {
        if self.session.as_deref() != Some(session) {
            self.session = Some(session.to_string());
        }
    }

    /// The client is up and has nothing to do: the first report of a screen the
    /// owner sits at.
    pub fn idle(&mut self) -> Vec<Report> {
        self.phase = Phase::Idle;
        self.sync()
    }

    /// What a read of the session says it is doing, for a client that joins a
    /// conversation already under way, or that lost events and read it again:
    /// whether a turn runs, and the cards that wait (the whole set, which
    /// replaces the one held).
    pub fn observed(&mut self, working: bool, confirms: &[ConfirmRequest]) -> Vec<Report> {
        self.flight.clear();
        self.asks = confirms.iter().map(Ask::of).collect();
        self.phase = if working { Phase::Working } else { Phase::Idle };
        self.sync()
    }

    /// One event of the daemon's. The reports it makes, none when it changes
    /// nothing a terminal shows.
    pub fn event(&mut self, e: &Event) -> Vec<Report> {
        if self
            .session
            .as_deref()
            .zip(e.session_id())
            .is_some_and(|(mine, theirs)| mine != theirs)
        {
            return Vec::new();
        }
        match e {
            Event::TurnStarted(_) => {
                self.phase = Phase::Working;
                self.flight.clear();
            }
            Event::ToolProposed(p) => self
                .flight
                .push((p.tool_use_id.clone(), summarize(&p.tool, &p.input))),
            Event::ToolEnded(t) => self.flight.retain(|(id, _)| *id != t.tool_use_id),
            Event::ConfirmRequested(c) => {
                if !self.asks.iter().any(|a| a.id == c.correlation_id) {
                    self.asks.push(Ask::of(c));
                }
            }
            Event::ConfirmResolved(r) => self.resolved(r),
            Event::TurnEnded(r) => return self.ended(r),
            Event::TurnFailed(f) => return self.failed(&f.error),
            _ => return Vec::new(),
        }
        self.sync()
    }

    /// A turn's result, as `turn.ended` carries it and `turn.submit` returns it.
    pub fn ended(&mut self, r: &TurnSubmitResult) -> Vec<Report> {
        self.flight.clear();
        let end = TurnEnd::of(r);
        self.phase = match end {
            TurnEnd::Done => Phase::Done(first_line(&r.output)),
            TurnEnd::Stopped => Phase::Idle,
            // Parked on a card: the card is the state. Its event may have been
            // missed (a watch that began after it), so the result names it.
            TurnEnd::Waiting | TurnEnd::SpendLimit => {
                self.parked(r, end);
                Phase::Idle
            }
            TurnEnd::Failed | TurnEnd::Refused | TurnEnd::Cut => {
                Phase::Failed(end.words(&r.stop_reason))
            }
        };
        self.sync()
    }

    /// A turn failed, with the daemon's words for why.
    pub fn failed(&mut self, why: &str) -> Vec<Report> {
        self.flight.clear();
        self.phase = Phase::Failed(why.to_string());
        self.sync()
    }

    /// The owner interrupted: nothing runs now.
    pub fn interrupted(&mut self) -> Vec<Report> {
        self.flight.clear();
        self.phase = Phase::Idle;
        self.sync()
    }

    /// The client is leaving: the root is cleared, and every record under it.
    pub fn finish(&mut self) -> Vec<Report> {
        self.flight.clear();
        self.asks.clear();
        self.phase = Phase::Idle;
        self.records.clear(None).into_iter().collect()
    }

    /// A card closed. The last one closing lets the turn go on, unless nothing
    /// is left to run: its execution was cancelled, or it was a spend limit
    /// declined (the session then waits for the owner's next message).
    fn resolved(&mut self, r: &ConfirmResolved) {
        let Some(at) = self.asks.iter().position(|a| a.id == r.correlation_id) else {
            return;
        };
        let ask = self.asks.remove(at);
        if self.asks.is_empty() {
            self.phase = if r.cancelled || (ask.budget && !r.approved) {
                Phase::Idle
            } else {
                Phase::Working
            };
        }
    }

    /// A turn that ended parked names its card: add it when no event did.
    fn parked(&mut self, r: &TurnSubmitResult, end: TurnEnd) {
        let id = r.awaiting_confirm.clone().unwrap_or_default();
        if self.asks.iter().any(|a| a.id == id) || (id.is_empty() && !self.asks.is_empty()) {
            return;
        }
        let line = match end {
            TurnEnd::SpendLimit => "the session reached its spend limit",
            _ => "a call waits for your approval",
        };
        self.asks.push(Ask {
            id,
            kind: Kind::Permission,
            line: line.to_string(),
            budget: end == TurnEnd::SpendLimit,
        });
    }

    /// What the root says now.
    fn root(&self) -> Report {
        if let Some(a) = self.asks.first() {
            return Report::root(State::Blocked).kind(a.kind).msg(&a.line);
        }
        match &self.phase {
            Phase::Idle => Report::root(State::Idle),
            Phase::Working => {
                let doing = self.flight.last().map_or("thinking", |(_, w)| w.as_str());
                Report::root(State::Working).msg(doing)
            }
            Phase::Done(line) => Report::root(State::Done).msg(line),
            Phase::Failed(why) => Report::root(State::Error).msg(why),
        }
    }

    fn sync(&mut self) -> Vec<Report> {
        self.records.set(self.root()).into_iter().collect()
    }
}

/// A reply's first line that says something: the first that is not blank.
fn first_line(text: &str) -> String {
    text.lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or_default()
        .to_string()
}

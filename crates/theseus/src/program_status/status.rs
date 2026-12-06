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
//! | the owner interrupts (a stop that ends the turn as `stopped`, as a result or as a failure) | `idle` |
//!
//! A record for each running task and job sits under the root (`children`, line
//! 2): `tasks/<id>` and `jobs/<id>`, a title, a progress when the plan has one,
//! cleared when the work ends. A task that asks the owner is `blocked` on its
//! record, and the root is `blocked` while any card waits, the conversation's
//! own or a task's.

use theseus_protocol::term::words::summarize;
use theseus_protocol::work::ask::OWNER_ASK;
use theseus_protocol::work::{Progress, QuestionKind, WorkKind, WorkState, WorkView};
use theseus_protocol::{ConfirmRequest, ConfirmResolved, Event, TurnSubmitResult};

use super::records::Records;
use super::wire::{Id, Kind, Report, State};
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

/// What a running task or job is to a terminal: a record of its own under the
/// conversation's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Child {
    job: bool,
    /// The daemon's id for it.
    id: String,
    title: String,
    /// A percentage, when the task's plan says how far it has come.
    progress: Option<u32>,
    /// A task that waits on the owner: why, the question's words, and since when.
    asks: Option<(Kind, String, u64)>,
}

impl Child {
    /// The view of a task or job that is running, or none. A task is running
    /// while it works, waits on its calls or asks the owner; a job while it runs.
    /// One that ended, was cancelled or is paused, a conversation, a wake and the
    /// rest are no record.
    pub fn of(v: &WorkView) -> Option<Self> {
        let running = v.state.working() && !v.paused;
        match v.kind {
            WorkKind::Task if running || v.state == WorkState::NeedsYou => Some(Self {
                job: false,
                id: v.id.clone(),
                title: crate::render::task_tree::name(v),
                progress: v.progress.as_ref().and_then(percent),
                asks: v.question.as_ref().map(|q| {
                    let kind = match q.kind {
                        QuestionKind::Ask => Kind::Question,
                        _ => Kind::Permission,
                    };
                    (kind, q.prompt.clone(), v.attention.since_ms)
                }),
            }),
            WorkKind::Job if running => Some(Self {
                job: true,
                id: v.id.clone(),
                title: v.title.clone(),
                progress: None,
                asks: None,
            }),
            _ => None,
        }
    }

    fn id(&self) -> Option<Id> {
        if self.job {
            Id::job(&self.id)
        } else {
            Id::task(&self.id)
        }
    }

    /// Its record: `working`, or `blocked` on its question, with its title and,
    /// when the plan says, how far it has come.
    fn report(&self, id: Id) -> Report {
        let mut r = match &self.asks {
            Some((kind, words, _)) => Report::child(id, State::Blocked).kind(*kind).msg(words),
            None => Report::child(id, State::Working),
        }
        .title(&self.title);
        if let Some(p) = self.progress {
            r = r.progress(p);
        }
        r
    }
}

/// How far a plan has come, in percent, when it has steps.
fn percent(p: &Progress) -> Option<u32> {
    (p.steps_total > 0).then(|| p.steps_done.min(p.steps_total).saturating_mul(100) / p.steps_total)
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
    /// The questions the running tasks ask, oldest first: the conversation waits
    /// on them too.
    task_asks: Vec<Ask>,
}

impl Status {
    pub fn new(session: Option<&str>) -> Self {
        Self {
            session: session.map(str::to_string),
            records: Records::default(),
            phase: Phase::Idle,
            flight: Vec::new(),
            asks: Vec::new(),
            task_asks: Vec::new(),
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
            Event::TurnFailed(f) => return self.failed(f.class.as_deref(), &f.error),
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

    /// A turn failed, with the daemon's words for why and its `class` when it
    /// names one. A stop is no failure, though the daemon tells an aborted turn
    /// as one: `stopped` is an operator's or the owner's stop and `stopping` the
    /// daemon's own, and both leave nothing running, so the owner's interrupt is
    /// idle however it arrives.
    pub fn failed(&mut self, class: Option<&str>, why: &str) -> Vec<Report> {
        if matches!(class, Some("stopped" | "stopping")) {
            return self.interrupted();
        }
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

    /// The work running now, the whole set: a record for each, and a `clear` for
    /// each that was there and is not. The root is said first when it changed, so
    /// the children are always under a record that exists.
    pub fn children(&mut self, live: &[Child]) -> Vec<Report> {
        let mut asking: Vec<(u64, Ask)> = live
            .iter()
            .filter_map(|c| {
                let (kind, words, since) = c.asks.clone()?;
                let line = match c.title.trim() {
                    "" => words,
                    title => format!("{title}: {words}"),
                };
                let ask = Ask {
                    id: c.id.clone(),
                    kind,
                    line,
                    budget: false,
                };
                Some((since, ask))
            })
            .collect();
        asking.sort_by_key(|(since, _)| *since);
        self.task_asks = asking.into_iter().map(|(_, a)| a).collect();
        let mut out = self.sync();
        let want: Vec<Report> = live
            .iter()
            .filter_map(|c| c.id().map(|id| c.report(id)))
            .collect();
        let gone: Vec<Id> = self
            .records
            .children()
            .filter(|have| !want.iter().any(|w| w.id() == Some(*have)))
            .cloned()
            .collect();
        // What ended goes first, so its place is free for work that was waiting.
        out.extend(gone.iter().filter_map(|id| self.records.clear(Some(id))));
        out.extend(want.into_iter().filter_map(|w| self.records.set(w)));
        out
    }

    /// The client is leaving: the root is cleared, and every record under it.
    pub fn finish(&mut self) -> Vec<Report> {
        self.flight.clear();
        self.asks.clear();
        self.task_asks.clear();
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
        if let Some(a) = self.asks.first().or(self.task_asks.first()) {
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

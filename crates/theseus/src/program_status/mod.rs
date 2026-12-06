//! Theseus reports its state to the terminal with the Program Status Protocol
//! (issue 78): an open terminal escape sequence, OSC 7501, by which a program
//! tells its terminal whether it is idle, working, waiting on the user, finished
//! or failed, and why. A terminal that reads it shows that on the program's tab,
//! in a session picker, or on a phone, so the owner sees at a glance which
//! conversation needs him. `docs/program-status.md` is the guide: every state and
//! when it is sent.
//!
//! - [`wire`]: one report as bytes, and the rules the protocol sets (base64, one
//!   line, a message at most 2,048 bytes, a sequence under 4,096).
//! - [`records`]: what each record last said, so a report that changes nothing
//!   sends nothing, and the 256-record cap.
//! - [`status`]: the conversation's state from what the daemon sends, as the root
//!   record's reports.
//! - [`Sink`]: where the reports go, which is nowhere unless the terminal can show
//!   them.
//! - [`Reporter`]: a status and its sink, what a client holds.
//!
//! The library holds the words and the bytes; each client feeds it what it hears
//! from the daemon and writes what comes back, in order with its own output. A
//! report is a zero-width sequence, so it moves no cursor.

pub mod records;
pub mod status;
#[cfg(test)]
mod tests_children;
#[cfg(test)]
mod tests_status;
#[cfg(test)]
mod tests_wire;
pub mod wire;

pub use records::Records;
pub use status::{Child, Status};
pub use wire::{Id, Kind, Report, State, APP, MAX_MSG, MAX_RECORDS, MAX_SEQUENCE, MAX_TITLE};

use serde_json::Value;
use theseus_protocol::work::WorkView;
use theseus_protocol::{ConfirmRequest, Event, TurnSubmitResult};

/// Where reports go: bytes for the terminal, or nothing. Nothing is sent where
/// the terminal cannot show it, by the rule the CLI already uses for any escape:
/// the stream must be a terminal (never a pipe or a file), `NO_COLOR` unset or
/// empty, `TERM` not `dumb`, and no `--plain`. Feature detection (`OSC 7501 ; ?`)
/// is optional in the protocol, and Theseus does not ask: a terminal that does not
/// read the sequence ignores it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sink {
    on: bool,
    tmux: bool,
}

impl Sink {
    /// Sends nothing.
    pub const fn off() -> Self {
        Self {
            on: false,
            tmux: false,
        }
    }

    /// `on`: the terminal can show a report. `tmux`: wrap each in tmux's
    /// passthrough.
    pub const fn new(on: bool, tmux: bool) -> Self {
        Self { on, tmux }
    }

    /// For this process's stdout: on when it shows styles (`styled_stdout`: a
    /// terminal, `NO_COLOR` unset or empty, `TERM` not `dumb`, no `--plain`),
    /// wrapped when `TMUX` is set.
    pub fn stdout() -> Self {
        Self::here(crate::render::style::styled_stdout())
    }

    /// `on`, and tmux's wrapper from this process's environment.
    pub fn here(on: bool) -> Self {
        Self::new(on, std::env::var_os("TMUX").is_some_and(|v| !v.is_empty()))
    }

    pub const fn is_on(&self) -> bool {
        self.on
    }

    /// The bytes for `reports`, in order; none when off.
    pub fn bytes(&self, reports: &[Report]) -> Vec<u8> {
        if !self.on {
            return Vec::new();
        }
        reports.iter().flat_map(|r| r.bytes(self.tmux)).collect()
    }
}

/// A [`Status`] and the [`Sink`] its reports go to: what a client holds. Each
/// method returns the bytes to write, none when the sink is off or the event
/// changes nothing a terminal shows, so a client's hook is one call and one
/// write, in order with its own output.
#[derive(Debug)]
pub struct Reporter {
    status: Status,
    sink: Sink,
}

impl Reporter {
    /// `session`: the conversation's, when the client knows it; none, and every
    /// event the connection brings is the conversation's.
    pub fn new(sink: Sink, session: Option<&str>) -> Self {
        Self {
            status: Status::new(session),
            sink,
        }
    }

    /// Reports nothing.
    pub fn off() -> Self {
        Self::new(Sink::off(), None)
    }

    pub const fn is_on(&self) -> bool {
        self.sink.is_on()
    }

    /// The conversation is this session from now on.
    pub fn follow(&mut self, session: &str) {
        if self.is_on() {
            self.status.follow(session);
        }
    }

    /// The client is up and idle.
    pub fn idle(&mut self) -> Vec<u8> {
        self.say(Status::idle)
    }

    /// A read of the session: whether a turn runs, and the cards that wait.
    pub fn observed(&mut self, working: bool, confirms: &[ConfirmRequest]) -> Vec<u8> {
        self.say(|s| s.observed(working, confirms))
    }

    /// A notification, as a connection hands it over; one that is no event of
    /// this build's reports nothing.
    pub fn notification(&mut self, method: &str, params: &Value) -> Vec<u8> {
        match Event::from_notification(method, params) {
            Ok(Some(e)) => self.event(&e),
            _ => Vec::new(),
        }
    }

    pub fn event(&mut self, e: &Event) -> Vec<u8> {
        self.say(|s| s.event(e))
    }

    /// A turn's result, as `turn.submit` returns it.
    pub fn ended(&mut self, r: &TurnSubmitResult) -> Vec<u8> {
        self.say(|s| s.ended(r))
    }

    /// A turn that failed, in the daemon's words and its class when it has one;
    /// a stop that aborted the turn is the owner's interrupt, not a failure.
    pub fn failed(&mut self, class: Option<&str>, why: &str) -> Vec<u8> {
        self.say(|s| s.failed(class, why))
    }

    /// The work running now, from the views a client holds of its conversation's
    /// tree: a record for each task and job, and a `clear` for each that ended.
    pub fn children<'a>(&mut self, views: impl IntoIterator<Item = &'a WorkView>) -> Vec<u8> {
        if !self.is_on() {
            return Vec::new();
        }
        let live: Vec<Child> = views.into_iter().filter_map(Child::of).collect();
        self.say(|s| s.children(&live))
    }

    /// The owner interrupted.
    pub fn interrupted(&mut self) -> Vec<u8> {
        self.say(Status::interrupted)
    }

    /// The client is leaving: every record is cleared.
    pub fn finish(&mut self) -> Vec<u8> {
        self.say(Status::finish)
    }

    fn say(&mut self, f: impl FnOnce(&mut Status) -> Vec<Report>) -> Vec<u8> {
        if !self.is_on() {
            return Vec::new();
        }
        self.sink.bytes(&f(&mut self.status))
    }
}

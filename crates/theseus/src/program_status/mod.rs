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
//! - [`Sink`]: where the reports go, which is nowhere unless the terminal can show
//!   them.
//!
//! The library holds the words and the bytes; each client feeds it what it hears
//! from the daemon and writes what comes back, in order with its own output. A
//! report is a zero-width sequence, so it moves no cursor.

pub mod records;
#[cfg(test)]
mod tests_wire;
pub mod wire;

pub use records::Records;
pub use wire::{Id, Kind, Report, State, APP, MAX_MSG, MAX_RECORDS, MAX_SEQUENCE, MAX_TITLE};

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

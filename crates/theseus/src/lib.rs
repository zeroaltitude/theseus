//! The `theseus` CLI's library (theseus-7yx, step 10a): what a client of
//! `theseusd` needs to talk to it and to show what it says. The CLI's binary
//! is built on it, and so is the TUI (design `stage2` §2.9). It is the
//! `theseus` package's library, named `theseus_client`: a library named like
//! the binary collides with it in `cargo doc --bins`.
//!
//! - [`client`]: a connection to a daemon, over its socket or a spawned
//!   `theseusd --stdio`. It prints nothing and knows no command line.
//! - [`attach`]: a file as `turn.submit` carries it, for `ask --attach` and
//!   the chat's image by path (theseus-vjzt).
//! - [`render`]: what a terminal shows of the daemon's answers and events, as
//!   [`render::Line`]s, each a text with a style tag. The CLI prints the
//!   text, and the TUI styles it by its tag.
//! - [`seen`]: what the operator has seen, one file per machine, shared by the
//!   CLI and the TUI (theseus-yus0).
//! - [`current`]: the current thread of a terminal (theseus-j0yh).
//! - [`outcome`]: how a turn ended, as `theseus ask`'s exit code
//!   (theseus-n88g.2).
//! - [`names`]: what a session is called, in every client (theseus-0n1v).
//! - [`notify`]: how a ping reaches the owner (a toast under WSL, OSC 9, the
//!   bell), and the notices that make one (theseus-f0bi9).
//! - [`program_status`]: Theseus's state as the Program Status Protocol's
//!   records (OSC 7501), for a terminal that reads them (issue 78).
//! - [`resolve`]: the one rule by which a command names a session, an
//!   execution or a question: its id, or a unique end of it (theseus-0n1v).

pub mod attach;
pub mod client;
pub mod current;
pub mod mcp_lines;
pub mod names;
pub mod notify;
pub mod outcome;
pub mod program_status;
pub mod render;
pub mod resolve;
pub mod rewind;
pub mod seen;
pub mod shown;

pub use client::{CallError, Conn};

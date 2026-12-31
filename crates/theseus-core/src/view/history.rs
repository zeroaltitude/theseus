//! The history tool's interface (design §6, rung 3; trim item 5: ONE look-back tool, with a place and a label
//! argument). A public tool (`places::public_tool`), so a shared place's class admits it too; a tool ceiling can
//! still leave it out (a role without the `context` family), and where its family is not loaded by default it is
//! deferred, found by the turn's tool search. Bare, it returns the [`PAGE_EXCHANGES`] exchanges before
//! the oldest one in full view, one line each; called again with the page's cursor, the ones before those,
//! with no horizon. Every page passes the gate, which reads only whether an exchange's place is known: any
//! place, for every reader (anything goes, 2026-11-22). Implemented by the history work (`history_tool`).

use serde::{Deserialize, Serialize};

use super::timeline::Cursor;
use super::{Handle, PointOfView};

/// The tool's name.
pub const HISTORY_TOOL: &str = "context.history";
/// Exchanges on one page.
pub const PAGE_EXCHANGES: usize = 100;
/// Pages a turn may read without asking.
pub const LOOKS_PER_TURN: u32 = 5;

/// The tool's arguments. All optional: bare is "the 100 before what is in view, here".
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HistoryArgs {
    /// Another place, any of the owner's; `"*"`: every place, newest first; absent: here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<String>,
    /// A label's timeline: a topic or a thing by its id (`topic:…`, `file:…`), or one of Jev's four content
    /// labels (`personal`, `secret`, `confidential`, `injection`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Words to search for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub words: Option<String>,
    /// The `next` of the previous page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<Cursor>,
    /// Open one line to its full text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open: Option<Handle>,
    /// A time span (`"last week"`, `"2026-11-20"`, `"from 3 to 5 November"`): only its exchanges, newest first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when: Option<String>,
    /// A span's start, read as `when` is (its start); with `to` or alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// A span's end, read as `when` is (its end, not included); with `from` or alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    /// The agents' own notes: one agent's by its name, `"*"` every agent's; newest first, or searched by `words`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    /// With `place: "import"`: one import source's conversations only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// With `place: "import"`: only conversations holding one of these labels (names in a string, or a list).
    #[serde(
        default,
        deserialize_with = "terms",
        skip_serializing_if = "Option::is_none"
    )]
    pub include: Option<String>,
    /// Leave out what holds any of these labels (content flags, import labels): it only ever narrows.
    #[serde(
        default,
        deserialize_with = "terms",
        skip_serializing_if = "Option::is_none"
    )]
    pub exclude: Option<String>,
    /// Text to find in the stored past itself, word for word (issue 110, `history_tool::raw`): every match, newest
    /// first, never the words index and never a summary.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw: Option<String>,
    /// With `raw`, or a raw handle's `open`: the readable part of the model's reasoning too, where a tool call may be
    /// shown (the owner's own turn in a private place, or his terminal). Off by default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thinking: Option<bool>,
}

/// A list of label names as one string of names: the tool's schema takes a string, and a list of strings is
/// read as the same names.
fn terms<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Names {
        One(String),
        Many(Vec<String>),
    }
    Ok(Option::<Names>::deserialize(d)?.map(|n| match n {
        Names::One(s) => s,
        Names::Many(v) => v.join(","),
    }))
}

/// One line of a page: his words exactly, and a line of what Theseus did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryLine {
    pub handle: Handle,
    pub place: String,
    pub at_ms: u64,
    pub his_words: String,
    /// The `did` line; `None` reads "reply not summarised".
    pub did: Option<String>,
    /// Whose words they are: the owner's mark's person (`owner`, a chat author), none when no mark proves one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub person: Option<String>,
    /// With no `did` line: the final reply's first characters, shown as its beginning.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_begins: Option<String>,
    /// Whether what the line shows of the reply derives from outside text: its exchange read an External
    /// result (its `did` line's mark, or its turn's own nodes), so the reply or its summary may quote it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub outside: bool,
    /// On a content label's page: what the label was on, and whether the owner removed it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub labels: Option<String>,
    /// The exchange's own tool calls (`ladder::ran`, issue 103), in the code's words: shown to the owner in a
    /// private place, for an exchange of a private place; none anywhere else.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ran: Option<String>,
    /// Where the words it shows are read from, for a page kept by reference (issue 49). Never sent.
    #[serde(skip)]
    pub quotes: LineQuotes,
}

/// The quotes a line's texts begin with: his words, the `did` line, the reply's beginning; none for a text
/// that shows no node's words.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LineQuotes {
    pub words: Option<Quoted>,
    pub did: Option<Quoted>,
    pub reply: Option<Quoted>,
}

/// A quote a text begins with, and the whole text of its field, as it was read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Quoted {
    pub quote: crate::quotes::Quote,
    pub field: String,
}

/// How a page ends: told apart, so the model knows whether it may ask or should offer to go on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PageEnd {
    More,
    HistoryExhausted,
    AllowanceUsed,
    /// The walk read its bound of records before its page was full: a limit of the tool, not the end of
    /// history; it resumes from a token the tool keeps for the turn.
    ScanLimit,
    /// A words search in a fork reached the end of its walk with hits the fork's cut held (the source's words
    /// after the point): those may have filled the search's bounded top hits and crowded out earlier ones, so
    /// the list may be incomplete. Never told as the end of history.
    SearchCut,
    /// A words search whose bound was reached with hits no longer on record among those it took (gone, erased,
    /// or stale index entries): a live match below them may have been left out, so the list may be
    /// incomplete. Never told as the end of history.
    SearchStale,
}

/// One page, newest first, with a stable cursor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryPage {
    pub lines: Vec<HistoryLine>,
    pub next: Option<Cursor>,
    pub end: PageEnd,
}

/// The tool.
pub trait History {
    /// `looks` is how many pages this turn has read already.
    fn page(
        &self,
        pov: &PointOfView,
        args: &HistoryArgs,
        looks: u32,
    ) -> anyhow::Result<HistoryPage>;
}

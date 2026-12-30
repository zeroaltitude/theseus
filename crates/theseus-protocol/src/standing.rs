//! Standing (theseus-a7vi): the owner's standing orders, preferences and
//! facts, one record each. No request carries one and nothing writes one since
//! build 315: a rule for every conversation is a line of his own instruction
//! file. **`standing.list`** is their history, a read.

use serde::{Deserialize, Serialize};

/// What a record is: an order, a preference, or a fact about the owner.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum StandingKind {
    #[default]
    Order,
    Preference,
    Fact,
}

impl StandingKind {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Order => "order",
            Self::Preference => "preference",
            Self::Fact => "fact",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        [Self::Order, Self::Preference, Self::Fact]
            .into_iter()
            .find(|k| k.name() == s)
    }
}

/// The surfaces a record may be scoped to (theseus-slvl.4): what the turn's
/// input came through. `terminal` is the CLI and the TUI, `cockpit` the web
/// UI, `discord` the binding's text, `voice` its spoken turns, `mcp` the
/// MCP server.
pub const SURFACES: [&str; 5] = ["terminal", "discord", "voice", "cockpit", "mcp"];

/// Where a record holds: one session, one place (a transport target such as
/// `discord:channel:<id>`), one surface (`terminal`, `discord`, `voice`,
/// `cockpit`, `mcp`), one persona, or everywhere.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case", tag = "kind", content = "of")]
pub enum StandingScope {
    Session(String),
    Place(String),
    /// Turns whose input came through this surface, wherever the session is.
    Surface(String),
    /// Turns that speak as this persona (a `[personas]` key), wherever they
    /// are (theseus-a8n7): what an imported agent's feedback becomes once the
    /// owner keeps it.
    Persona(String),
    #[default]
    Everywhere,
}

impl StandingScope {
    /// `everywhere`, `place:<target>`, `surface:<name>`, or `session:<id>`.
    pub fn words(&self) -> String {
        match self {
            Self::Session(s) => format!("session:{s}"),
            Self::Place(p) => format!("place:{p}"),
            Self::Surface(s) => format!("surface:{s}"),
            Self::Persona(p) => format!("persona:{p}"),
            Self::Everywhere => "everywhere".into(),
        }
    }

    /// The scope `words()` wrote, read back: `everywhere`, `place:<target>`,
    /// `surface:<name>` (one of [`SURFACES`]), `session:<id>`, or
    /// `persona:<key>`. Any other form is refused with the list of forms.
    pub fn from_words(s: &str) -> Result<Self, String> {
        Ok(match s.trim().split_once(':') {
            None if s.trim() == "everywhere" => Self::Everywhere,
            Some(("place", p)) if !p.is_empty() => Self::Place(p.to_string()),
            Some(("session", id)) if !id.is_empty() => Self::Session(id.to_string()),
            Some(("surface", n)) if SURFACES.contains(&n) => Self::Surface(n.to_string()),
            Some(("surface", n)) => {
                return Err(format!(
                    "`{n}` is no surface: write {}",
                    SURFACES.join(", ")
                ))
            }
            Some(("persona", n)) if !n.is_empty() => Self::Persona(n.to_string()),
            _ => {
                return Err(format!(
                    "`{s}` is no scope: write everywhere, place:TARGET, surface:NAME, \
                     persona:NAME, or session:ID"
                ))
            }
        })
    }
}

/// One record, as stored (a META record keyed `standing:<id>`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct StandingRecord {
    /// `std_` and a UUIDv7.
    pub id: String,
    pub kind: StandingKind,
    /// What it says. Empty in a revoke.
    pub text: String,
    pub scope: StandingScope,
    pub since_ms: u64,
    /// When it lapses by itself; none holds until revoked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(type = "number | null"))]
    pub until_ms: Option<u64>,
    /// The node it came from, or the surface that made it (`cli`, `discord`).
    pub source: String,
    /// The record this one ends: a revoke, or the older half of an edit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ends: Option<String>,
}

/// A record as `standing.list` shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct StandingInfo {
    #[serde(flatten)]
    pub record: StandingRecord,
    /// `revoked`, `replaced`, `expired`, or `live`: in force when the records were retired.
    pub state: String,
    /// When it ended, if it did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(type = "number | null"))]
    pub ended_ms: Option<u64>,
    /// The record that replaced it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replaced_by: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct StandingListParams {
    /// Who asks. The text of a preference or a fact goes only to the owner,
    /// from a private place; to anyone else it reads `(private)`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub discord: Option<crate::DiscordOrigin>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct StandingListResult {
    /// Every record, the ended ones too, by when each began.
    pub records: Vec<StandingInfo>,
}

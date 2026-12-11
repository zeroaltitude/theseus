//! The selectors and the admission table (trim item 2: the order is a TABLE, and the tests iterate it). A row
//! is one band of rule 6's admission order: its slot, whether it is a floor (never cut), and the one
//! [`Selector`] that fills it. A row's priority is its index in [`ADMISSION`]: over the ceiling, cut from the
//! end. Every band is laid for every turn, whoever is present (anything goes, 2026-11-22).

use serde::{Deserialize, Serialize};

use super::{Piece, PointOfView, Slot, Snapshot};

mod beside;
pub mod everywhere;
pub mod glance;
mod here;
mod make;
mod people;
pub mod run;
pub mod sources;
#[cfg(test)]
mod tests;
pub mod walk;

pub use beside::{Beside, IN_PLAY_EXCHANGES};
pub use everywhere::{Everywhere, EVERYWHERE_EXCHANGES};
pub use here::{Here, FLOOR_EXCHANGES};
pub use make::UNSUMMARISED;
pub use people::{
    People, MOST_PEOPLE, PEOPLE_TOKENS, PERSON_TOKENS, RECENT_LINES, RECENT_LINE_TOKENS,
    RECENT_TOKENS,
};
pub use run::{assemble, assemble_counted, table, Assembled, Fixed, Part};

/// One band of the admission order; each has exactly one selector.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Band {
    /// A, fixed, counted first.
    Frame,
    /// I: the clock, the branch line, the ticker, his message.
    Now,
    /// G: the words of the newest three exchanges in the window.
    Floor,
    /// G: the rest of the window's words.
    WindowWords,
    /// F: EVERYWHERE, the newest exchanges from every place this conversation does not show, a line each.
    Everywhere,
    /// C.
    Waiting,
    /// B, in the front: who am I talking to, each person present by name, description and guidance.
    WhoAndWhere,
    /// G: the ladder, newest nodes first.
    Ladder,
    /// G: the window's tool results (thinned by today's clearing pass, trim item 14).
    WindowTools,
    /// H: a reached exchange.
    Reached,
    /// H: a joined task's card.
    TaskCard,
    /// H: named things.
    Named,
    /// H, the topic block: what is at hand, the things named in the newest exchanges here and the topics the
    /// judge filed them under.
    InPlay,
    /// H: recall.
    Recall,
    /// B, beside the message: each person present but the owner, their newest exchanges in other places.
    PeopleRecent,
    /// A band no longer laid, as an old view record names it (slot E's `past7`, `past30`, `past_older`, removed
    /// 2026-11-24; slot F's `elsewhere_words` and `elsewhere_replies`, which EVERYWHERE replaced the same day):
    /// those names, and no other, read as this one; a name this build does not know is refused, as it always
    /// was. Only ever read from a stored record: no row of [`ADMISSION`] has it, so no view lays it.
    #[serde(
        alias = "past7",
        alias = "past30",
        alias = "past_older",
        alias = "elsewhere_words",
        alias = "elsewhere_replies"
    )]
    Retired,
}

impl Band {
    /// This band's row of [`ADMISSION`]. Every band a selector lays has one; [`Band::Retired`] is only read.
    pub fn row(self) -> &'static Row {
        ADMISSION
            .iter()
            .find(|r| r.band == self)
            .expect("every band laid has a row; tests_view holds it")
    }

    /// Its priority: the index of its row (0 is admitted first and cut last).
    pub fn priority(self) -> usize {
        ADMISSION
            .iter()
            .position(|r| r.band == self)
            .unwrap_or(usize::MAX)
    }
}

/// One row of the admission table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    pub band: Band,
    pub slot: Slot,
    /// A floor is never cut (rule 8): slot I and the window's floor.
    pub floor: bool,
}

const fn row(band: Band, slot: Slot, floor: bool) -> Row {
    Row { band, slot, floor }
}

/// Rule 6's admission order, as data. Within one row: newest first, then by id. Frame is counted first and is
/// never cut either (it is the compiler's, as built); it is not a floor because it is not chosen.
pub const ADMISSION: &[Row] = &[
    row(Band::Frame, Slot::Frame, false),
    row(Band::Now, Slot::Now, true),
    row(Band::Floor, Slot::Here, true),
    row(Band::WindowWords, Slot::Here, false),
    row(Band::Everywhere, Slot::Elsewhere, false),
    row(Band::Waiting, Slot::Waiting, false),
    row(Band::WhoAndWhere, Slot::WhoAndWhere, false),
    row(Band::Ladder, Slot::Here, false),
    row(Band::WindowTools, Slot::Here, false),
    row(Band::Reached, Slot::Called, false),
    row(Band::TaskCard, Slot::Called, false),
    row(Band::Named, Slot::Called, false),
    row(Band::InPlay, Slot::Called, false),
    row(Band::Recall, Slot::Called, false),
    row(Band::PeopleRecent, Slot::WhoAndWhere, false),
];

/// A selection rule: `(point of view, snapshot) -> pieces`. It names the source it wants, why (each piece's
/// reasons) and in which form; it does not render and knows no other selector. Runs once per turn, on the
/// first call, from the turn's one snapshot. Implemented by the assembler, one per [`Band`].
pub trait Selector {
    /// The row it fills.
    fn band(&self) -> Band;
    /// Its pieces, before the gate.
    fn select(&self, pov: &PointOfView, snap: &dyn Snapshot) -> anyhow::Result<Vec<Piece>>;
}

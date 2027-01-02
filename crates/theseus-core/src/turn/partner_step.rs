//! A partner's talk (374, `crate::partners`) draws on nothing but itself. Every other turn sees everything of the owner's, wherever it is
//! (anything goes, 2026-11-22): recall, the newest exchanges of every place, his notes of today, his files. What answers another server
//! has none of it to give away. The rule is held where a request takes its parts: the spec ([`TurnRunner::partner_spec`]), recall
//! (`recall_first`), the view ([`OWN`]), the block beside the message (`now_rendered`), and the history tool, which such a talk is not
//! offered and which refuses it (`history_tool`).

use super::{Target, Turn, TurnRunner};
use crate::compiler::RequestSpec;
use crate::partners::PREFIX;
use crate::view::select::{Band, Selector};

/// The bands that hold the talk's own place and no other.
const OWN: [Band; 6] = [
    Band::Frame,
    Band::Now,
    Band::Floor,
    Band::WindowWords,
    Band::WindowTools,
    Band::Ladder,
];

/// Of a view anchored at `place`, what it may lay: in a partner's talk, its own place alone.
pub(super) fn only_its_own(place: &str, selectors: &mut Vec<Box<dyn Selector + '_>>) {
    if place.starts_with(PREFIX) {
        selectors.retain(|s| OWN.contains(&s.band()));
    }
}

impl TurnRunner {
    /// Whether `session` is a talk with a partner.
    pub(crate) fn with_partner(&self, session: &str) -> bool {
        (self.outbox.target(session)).is_some_and(|t| t.starts_with(PREFIX))
    }

    /// In a partner's talk, the spec without the owner's files, his persona, his profile's words, his directory and his guidance.
    pub(super) fn partner_spec(&self, t: &mut Turn<'_>, target: &Target, spec: &mut RequestSpec) {
        if !self.with_partner(t.tc.session_id) {
            return;
        }
        let bare = Target {
            persona: None,
            system: None,
            engages: false,
            ..target.clone()
        };
        *spec = self.spec_of(&bare, t.tc.place(), Vec::new());
        t.own_file = None;
    }
}

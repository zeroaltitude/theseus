//! The owner's standing records in the turn's spec (theseus-a7vi): the block
//! goes first in the system's second block, once a turn with the spec, and
//! the compile's manifest lists what it carried. The situation check
//! refuses a compile that dropped one (`standing::missing`).
//!
//! The records scoped to the turn's surface (theseus-slvl.4) are a second
//! block, "Standing here:", in the request's tail (`standing::Block::here_held`),
//! so the system is byte-identical across surfaces; the check holds it too
//! (`standing::missing_here`).

use super::{Turn, TurnRunner};
use crate::compiler::{Compiled, RequestSpec};
use crate::standing::{Block, Scope};

/// What a turn holds of the records: the system block and the tail block it
/// carries (for the manifest and the checks), and the surface its input came
/// through.
#[derive(Default)]
pub(super) struct Held {
    pub(super) block: Option<Block>,
    pub(super) here: Option<Block>,
    pub(super) surface: Option<&'static str>,
}

impl TurnRunner {
    /// Read the records of the turn's scope from memory and put their block
    /// in `spec`; `t` keeps it for the manifest and the check. A set that
    /// cannot be read is warned of and the turn goes without (the check has
    /// nothing to hold it to). A session that is given its input alone has none of them, and nothing else of this install in `spec`.
    pub(super) fn stand(&self, t: &mut Turn<'_>, spec: &mut RequestSpec) {
        if self.input_alone(t.tc.session_id) {
            return Self::alone(spec);
        }
        (t.standing.block, t.standing.here) = self.standing_blocks(
            t.tc.session_id,
            t.tc.place().class,
            t.standing.surface,
            t.target.persona.as_deref(),
        );
        if let Some(block) = &t.standing.block {
            block.apply(spec);
        }
    }

    /// The system's block and the tail's (the records of `surface`) of
    /// `session_id`'s scope in a place of `class`, from memory.
    pub(super) fn standing_blocks(
        &self,
        session_id: &str,
        class: crate::places::PlaceClass,
        surface: Option<&'static str>,
        persona: Option<&str>,
    ) -> (Option<Block>, Option<Block>) {
        let all = match self.standing.all(&self.store) {
            Ok(a) => a,
            Err(e) => {
                tracing::warn!(error = %format!("{e:#}"),
                    "the standing records cannot be read: this turn goes without them");
                return (None, None);
            }
        };
        let place = self.target_of(session_id);
        let scope = Scope {
            session: session_id,
            place: place.as_deref(),
            surface,
            persona,
        };
        let now = theseus_protocol::now_unix_ms();
        // A record kept from a message that is gone or cannot be read is not
        // shown (`view_gate::standing_held`); no place or seal holds one.
        let held = crate::view_gate::standing_held(
            self,
            session_id,
            crate::standing::live(&all, Some(scope), now)
                .iter()
                .map(|r| (r.id.as_str(), r.source.as_str())),
        );
        (
            Block::of_held(&all, scope, class, now, &held),
            Block::here_held(&all, scope, class, now, &held),
        )
    }

    /// A compilation this compile made lists the records its system carried.
    pub(super) fn standing_listed(t: &Turn<'_>, compiled: &mut Compiled) {
        if compiled.new_compilation {
            if let Some(b) = &t.standing.block {
                compiled.compilation.manifest.standing = b.used.clone();
            }
        }
    }
}

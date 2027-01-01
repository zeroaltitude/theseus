//! The gate behind the view's seam (issue 44; `docs/design/view-gate.md`): [`Permit`] is the [`Gate`] every
//! selector's pieces pass. Anything goes (2026-11-22): it admits every piece that names its source place.
//! Who is present, where the turn is, a seal, a veil or a move withholds nothing; the seam's own check stays
//! ([`super::gate::admit_checked`]: a piece with no source place is not admitted, and only
//! [`super::gate::Admitted::code`] lays code's own text).

use super::gate::{Admitted, Gate};
use super::{Piece, PointOfView};
use crate::view_gate::Verified;

/// The gate the view's pieces pass, for one turn.
pub struct Permit;

impl Permit {
    /// A turn's permit, which its verified point of view alone makes.
    pub fn of(_verified: Verified) -> Self {
        Permit
    }

    /// A permit for a reader that has no turn's `Verified` to hand (the judges' inbound state when no core is
    /// attached, and its replay over a copy of a store): as [`Self::of`].
    pub fn unscoped() -> Self {
        Permit
    }
}

impl Gate for Permit {
    fn admit(&self, _pov: &PointOfView, piece: Piece) -> Option<Admitted<Piece>> {
        super::gate::admit_checked(piece)
    }
}

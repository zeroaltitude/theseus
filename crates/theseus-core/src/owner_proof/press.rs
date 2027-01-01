//! What stands for the owner's word where main's guard asks for it, beside his signature: his own request, for the work that it led to
//! (build 325).
//!
//! **[`Pressed`]** is the commit of such work. Only [`Pressed::asked`] makes one, from the daemon's own record, and whoever runs main's
//! guard with it ([`super::door`]) takes a `Pressed` and nothing else. (It is named for the press on a card that once was the only
//! such word; the guard's variable still is.)
//!
//! This directory passes main's guard by the owner's signature alone (`scripts/keel-guard.py`, `SIGNATURE_ALONE`).

use theseus_kernel::Kernel;

use crate::exchange::cause;
use crate::landing::{book, LAND};
use crate::store::Store;

/// A commit that the owner's request led to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pressed(String);

impl Pressed {
    /// His request for the work that the call `call` lands, or why it is none. From the record alone: the book has this landing, not
    /// merged yet; the call is one of `work.land` in the session that the book names; and that call's turn is followed back to his own
    /// message, through the call that opened each task between.
    pub(crate) fn asked(
        store: &Store,
        kernel: &Kernel,
        call: &str,
    ) -> anyhow::Result<Result<Self, &'static str>> {
        let waits = |l: &book::Landing| l.call == call && l.step == book::Step::Waits;
        let Some(l) = book::read(store)?.into_iter().find(waits) else {
            return Ok(Err("it is no landing that waits to be merged"));
        };
        let called =
            (kernel.action(call)?).is_some_and(|a| a.tool == LAND && a.session_id == l.session);
        Ok(
            match called && cause::owners_call(store, &l.session, call) {
                true => Ok(Self(l.commit)),
                false => {
                    Err("the turn that asked to land it is not shown to be his request's work")
                }
            },
        )
    }

    pub fn commit(&self) -> &str {
        &self.0
    }

    /// One for a test of what is done with it.
    #[cfg(test)]
    pub(crate) fn for_tests(commit: &str) -> Self {
        Self(commit.to_string())
    }
}

//! A self gate's failed test that fails the same way on the unmodified base (issue 80;
//! `crate::rsi::base_red`): `self.base.red`, one row a test. It carries its `SELF_ROWS` fields beside every
//! `self.*` row's `what`, `why`, `numbers` and `undo`, in the pipeline's [`Moved`] shape, so `self.log`
//! shows it as written and the nightly read (`rsi::backlog::base_red`) files an item from it.

use serde_json::Value;
use theseus_protocol::LedgerKind;
use theseus_protocol::NarrativePart::Approval;

pub use super::rsi_pipeline::Moved;
use super::{Fact, Say};

/// A failed test that fails the same way on the base: main's red.
#[derive(Debug, Clone, PartialEq)]
pub struct BaseRed(pub Moved);

impl Fact for BaseRed {
    const KIND: Option<LedgerKind> = Some(LedgerKind::SelfBaseRed);

    fn row(&self) -> Value {
        self.0.row()
    }

    fn narrate(&self, say: &mut Say<'_>) {
        say.line(Approval, format!("Base red: {}.", self.0.what));
    }
}

//! The identity's fact (372): this state has one, or another one than it had.

use serde_json::{json, Value};
use theseus_protocol::LedgerKind;

use super::Fact;

/// This state learned who it is (`identity.set`): the public half alone, why it is new, and which one went before.
pub struct IdentitySet<'a> {
    pub id: &'a str,
    pub origin: &'a str,
    pub before: Option<&'a str>,
}

impl Fact for IdentitySet<'_> {
    const KIND: Option<LedgerKind> = Some(LedgerKind::IdentitySet);

    fn row(&self) -> Value {
        json!({"id": self.id, "origin": self.origin, "before": self.before})
    }
}

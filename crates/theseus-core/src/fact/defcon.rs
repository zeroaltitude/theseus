//! DEFCON's rows (issue 87, slice 4), hash-chained like every row: `defcon.raised` (the display worsened),
//! `defcon.read` (a reading of the judge, or of the code when the judge did not answer), `defcon.decayed` (a
//! decay step), `defcon.acked` (the owner's press: it clears the display and locks nothing), `defcon.locked` (the
//! owner's Lock: it closes nothing), and `ledger.unverified` (the ledger walk found a broken link). The tender
//! builds each row's data from fixed words and numbers (`defcon/tend.rs`); these types give it its kind.

use serde_json::Value;
use theseus_protocol::LedgerKind;

use super::Fact;

macro_rules! defcon_fact {
    ($(#[$m:meta])* $name:ident, $kind:ident) => {
        $(#[$m])*
        pub struct $name<'a>(pub &'a Value);

        impl Fact for $name<'_> {
            const KIND: Option<LedgerKind> = Some(LedgerKind::$kind);

            fn row(&self) -> Value {
                self.0.clone()
            }
        }
    };
}

defcon_fact!(
    /// The display worsened: `{from, to, floor, signals, why}`.
    DefconRaised,
    DefconRaised
);
defcon_fact!(
    /// A reading: `{from, to, judged, concern, floor, outcome, after_ack, hard, soft, pack, judgment}`.
    DefconRead,
    DefconRead
);
defcon_fact!(
    /// A decay step: `{from, to, quiet_ms, cleared}`.
    DefconDecayed,
    DefconDecayed
);
defcon_fact!(
    /// The owner's acknowledgement: `{signals, all, by, via, from, to}`; his reset to normal adds `{reset: true, soft,
    /// soft_through}`: the soft signals it closed, and the ledger position that bounds them.
    DefconAcked,
    DefconAcked
);
defcon_fact!(
    /// The owner's Lock: `{by, via, from, to}`.
    DefconLocked,
    DefconLocked
);
defcon_fact!(
    /// The ledger walk found a broken link: `{position, kind, seq, fault, detail}`.
    LedgerUnverified,
    LedgerUnverified
);

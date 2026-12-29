//! Channel bindings (M3c): each binding's latest status, which health shows.
//!
//! Nothing waits for a binding to start (theseus-q4v): what must reach its
//! channels is in the outbox, and it delivers that when it can. One thing
//! does: a continuation in a place the starting binding has not named yet. A
//! place's class is what the binding says of it, and an unnamed place is
//! shared, so a private place's work taken up in a restart's first seconds ran
//! its whole turn without the shell and file tools it had before. The driver
//! leaves it queued until the binding has named its places
//! ([`Core::await_places`]).

use std::collections::BTreeMap;
use std::sync::{Arc, RwLock};

use serde_json::Value;
use theseus_protocol::{BindingStatus, LedgerKind};

use super::Core;
use crate::ledger::LedgerRow;

#[derive(Default)]
pub struct BindingBoard {
    status: RwLock<BTreeMap<String, BindingStatus>>,
}

impl BindingBoard {
    /// A binding reports its state; health shows the latest report.
    pub fn set(&self, status: BindingStatus) {
        self.status
            .write()
            .unwrap()
            .insert(status.kind.clone(), status);
    }

    /// Every binding's latest report, by kind.
    pub fn all(&self) -> Vec<BindingStatus> {
        self.status.read().unwrap().values().cloned().collect()
    }
}

/// A starting binding's word that it has places to name. Dropped, however the
/// binding ended, no continuation waits for it.
pub struct PlacesAwaited(Arc<Core>);

impl Drop for PlacesAwaited {
    fn drop(&mut self) {
        self.0.places_named();
    }
}

impl Core {
    /// A binding is starting. Until it says [`places_named`](Self::places_named),
    /// or the answer is dropped, the driver begins no continuation in a place
    /// it has not named. Called before the driver starts.
    pub fn await_places(self: &Arc<Self>) -> PlacesAwaited {
        self.runner.place_rule.await_names();
        PlacesAwaited(self.clone())
    }

    /// The binding has named every place it has, those its bindings file names
    /// and those it made itself: what was held for them goes on.
    pub fn places_named(&self) {
        let held = self.runner.place_rule.named();
        if held > 0 {
            tracing::info!(
                held,
                "the binding named its places: the work held for them goes on"
            );
            self.admission.notify_waiters();
        }
    }

    /// Whether `e` is queued for a turn that waits for a starting binding to
    /// name its place.
    /// A place that cannot be read is not waited for: the turn is a shared
    /// place's (`TurnRunner::view_of`). A binding whose token could not be read
    /// connects when a retry reads it, and the work waits as long: begun
    /// without its tools, a task would end its turn and be over.
    pub(crate) fn place_awaited(&self, e: &theseus_kernel::Execution) -> bool {
        if e.state != theseus_kernel::ExecState::Queued {
            return false;
        }
        let rule = &self.runner.place_rule;
        let waits = (self.runner.classed_at(&e.session_id))
            .is_ok_and(|place| rule.may_be_named(place.as_deref()));
        if waits && rule.held_for_name(&e.id) {
            tracing::info!(execution_id = %e.id, "held until the starting binding names its place");
        }
        waits
    }

    /// The Discord binding's places, from its bindings file (the place rule,
    /// theseus-nbsh): each one's class follows from them. Told as the binding
    /// starts, before it reads a message from any of them; until then a guild
    /// place is shared.
    pub fn bind_places(&self, places: Vec<crate::places::BoundPlace>) {
        // Each place's given category, at its first bind (theseus-8kk.1).
        if let Err(e) = self.bind_categories(&places) {
            tracing::warn!(error = %format!("{e:#}"), "the places' categories were not made");
        }
        // A ceiling's family that names no tool here offers nothing (step
        // 38a): the binding's start says so, in health too, with the rest of
        // what it finds (`place_warnings`, theseus-ext.11).
        self.runner.place_rule.bind(places);
    }

    /// The guilds the bindings file trusts whole (theseus-rdqg; each has its
    /// own word, step 38a), by id: told with its places, so health names each
    /// private channel there as in a trusted guild, which is never read.
    pub fn trust_guilds(&self, trusted: std::collections::BTreeSet<String>) {
        self.runner.place_rule.trust_guilds(trusted);
    }

    /// Whether the bindings file binds a voice channel: the self card says
    /// `/join` only then (theseus-slvl.8).
    pub fn bind_voice(&self, bound: bool) {
        self.runner.place_rule.bind_voice(bound);
    }

    /// Who can view a guild channel bound `private = true`, outside a trusted
    /// guild, as the binding read it at its start (the place rule's one
    /// check): everyone who can, the bot aside, by id and name, or why that
    /// cannot be read. Health warns while anyone besides the owner can;
    /// recorded once a start.
    pub fn private_place_viewed(
        &self,
        channel: u64,
        name: &str,
        viewers: std::result::Result<Vec<(u64, String)>, String>,
    ) {
        let owners = self.runner.place_rule.owners(&self.cfg);
        let viewed = match viewers {
            Ok(v) => crate::places::Viewed::Others(
                v.into_iter()
                    .filter(|(id, _)| !owners.contains(&format!("discord:{id}")))
                    .map(|(_, name)| name)
                    .collect(),
            ),
            Err(why) => crate::places::Viewed::Unread(why),
        };
        let place = format!("discord:channel:{channel}");
        if let crate::places::Viewed::Others(o) = &viewed {
            if !o.is_empty() {
                tracing::warn!(place, others = ?o,
                    "a channel bound private can be viewed by people besides the owner");
            }
        }
        self.rec(None).record(&crate::fact::place::PlaceViewed {
            place: &place,
            name,
            viewed: &viewed,
        });
        self.runner.place_rule.viewed(&place, viewed);
    }

    /// A ledger row written on behalf of a binding (`discord.*`), so its traffic
    /// sits in the same readable history as everything else.
    /// Every such row rides the next frame of the store, and costs no frame
    /// and no fdatasync of its own (theseus-ht8b; the owner, 2026-11-12:
    /// "all rows ride along"). One with no frame behind it is written within
    /// `store::DEFER_WITHIN`, and a crash between the row and its frame
    /// loses the row, deliberately.
    pub fn binding_ledger(&self, kind: LedgerKind, session_id: Option<&str>, data: Value) {
        if let Err(e) = self
            .store
            .defer_ledger(&LedgerRow::new(kind, session_id, None, data))
        {
            tracing::warn!(error = %e, kind = kind.as_str(), "binding ledger append failed");
        }
    }

    /// `binding_ledger` for a row on the path a person waits on
    /// (theseus-ck0n): a message out, before its lane's next write. It used
    /// to append on a blocking thread so that its frame's sync (1.4 s under
    /// a neighbour's IO, 2026-10-04) never held the reply's next edit; since
    /// theseus-ht8b no binding row takes a frame of its own at all, so this
    /// is `binding_ledger` and is kept only for the callers that say which
    /// path they are on.
    pub fn binding_ledger_soon(&self, kind: LedgerKind, session_id: Option<&str>, data: Value) {
        self.binding_ledger(kind, session_id, data);
    }
}

//! Classifications created at run time (issue 118, line Create; `docs/design/judge-rubrics.md`, section 5).
//!
//! - **A record of the creation.** A `rubric.created` ledger row, scoped [`SCOPE`] and keyed `rc_<classification>`,
//!   names the new classification and the stage it is asked at. Its versions are `rubric.version` records in its own
//!   scope (`rubric:<classification>`), source [`CREATED`], as every other rubric's are; a removal is a `rubric.live`
//!   row whose mode is `retired`. Nothing is updated or deleted.
//! - **Asked and recorded, nothing more.** A created classification is asked in shadow at its stage, its newest
//!   version, beside the packs that point already asks, and its judgments are recorded as every judgment is. No code
//!   reads its answers: acting on them takes code written for it, so it cannot be placed in a canary or live.
//! - **Where it can be asked** is [`ASKED_AT`]: a stage whose point can ask one more pack on the state it already
//!   builds. Today that is `after_user_message` (the inbound batch, on its shared state); the other stages have no
//!   point that asks a pack it does not name, and a create there is refused, saying so.
//! - **Read with the ladder** (`JudgeService::read_ladder`), after serving, then kept, and read again as the tool
//!   writes. A point never reads the store (theseus-289c): until the warm read none is asked.

use std::sync::{Arc, Mutex, PoisonError};

use anyhow::Result;
use serde_json::json;
use theseus_judge::pack::{Builder, Pack, Point};
use theseus_protocol::LedgerKind;
use theseus_store::{kinds, NewRecord};

use super::rubrics::{self, Rubric};
use crate::ledger::LedgerRow;
use crate::store::Store;

/// The scope of the creations' rows.
pub const SCOPE: &str = "rubric.created";
/// The source of a created classification's versions.
pub const CREATED: &str = "created";

/// The stages a created classification can be asked at: the point that asks it and the state it is asked on.
pub const ASKED_AT: &[(&str, Point, Builder)] =
    &[("after_user_message", Point::Inbound, Builder::Inbound)];

/// A creation's row key.
pub fn key(classification: &str) -> String {
    format!("rc_{classification}")
}

/// One created classification, read back.
#[derive(Debug, Clone, PartialEq)]
pub struct Creation {
    pub classification: String,
    pub stage: String,
    pub at_ms: u64,
}

/// Every created classification, oldest first.
pub fn read(store: &Store) -> Result<Vec<Creation>> {
    let mut out = Vec::new();
    for r in store.scope_after(SCOPE, 0)? {
        let Ok(row) = r.decode::<LedgerRow>() else {
            continue;
        };
        if !row.is_kind(LedgerKind::RubricCreated.as_str()) {
            continue;
        }
        let d = &row.data;
        if let (Some(c), Some(s)) = (d["classification"].as_str(), d["stage"].as_str()) {
            out.push(Creation {
                classification: c.to_string(),
                stage: s.to_string(),
                at_ms: row.at_unix_ms,
            });
        }
    }
    Ok(out)
}

/// A creation's record, for the frame that writes its first version beside it.
pub fn record(classification: &str, stage: &str) -> Result<NewRecord> {
    Ok(NewRecord::json(
        kinds::LEDGER,
        Some(&key(classification)),
        &LedgerRow::new(
            LedgerKind::RubricCreated,
            None,
            None,
            json!({"classification": classification, "stage": stage}),
        ),
    )?
    .scoped(SCOPE))
}

/// Whether the newest live row of `stored` retires it.
pub fn retired(stored: &rubrics::Stored) -> bool {
    stored.newest_live().is_some_and(|l| l.mode == "retired")
}

/// The version each created classification asks now: its newest record, unless removed. Oldest creation first.
pub fn asked(store: &Store) -> Result<Vec<(Rubric, Arc<Pack>)>> {
    let mut out = Vec::new();
    for c in read(store)? {
        let stored = rubrics::read(store, &c.classification)?;
        if retired(&stored) {
            continue;
        }
        let Some(r) = stored.rubrics.iter().rev().find(|r| r.source == CREATED) else {
            continue;
        };
        match r.pack() {
            Some(p) => out.push((r.clone(), Arc::new(p))),
            None => {
                tracing::warn!(rubric = %r.id, "judge: a created classification's version does not load; it is not asked")
            }
        }
    }
    Ok(out)
}

/// The created versions a point asks, kept after the warm read.
#[derive(Default)]
pub struct Asked {
    loaded: Mutex<Option<Vec<Arc<Pack>>>>,
}

impl Asked {
    /// Read them from the store now (the warm read's, and again after the tool writes).
    pub fn read(&self, store: &Store) {
        let read = match asked(store) {
            Ok(v) => v.into_iter().map(|(_, p)| p).collect(),
            Err(e) => {
                tracing::warn!(error = %format!("{e:#}"), "judge: the created classifications cannot be read; none is asked");
                Vec::new()
            }
        };
        *self.loaded.lock().unwrap_or_else(PoisonError::into_inner) = Some(read);
    }

    /// The versions asked at `point`, from what is loaded: none before the warm read.
    pub fn at(&self, point: Point) -> Vec<Arc<Pack>> {
        self.loaded
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .map(|v| v.iter().filter(|p| p.point == point).cloned().collect())
            .unwrap_or_default()
    }

    /// A loaded version by name.
    pub fn get(&self, name: &str) -> Option<Arc<Pack>> {
        self.loaded
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()?
            .iter()
            .find(|p| p.name() == name)
            .cloned()
    }

    /// Whether `name` is a created classification's version asked now.
    pub fn is_created(&self, name: &str) -> bool {
        self.get(name).is_some()
    }
}

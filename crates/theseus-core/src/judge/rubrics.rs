//! Rubrics as stored data (issue 118; `docs/design/judge-rubrics.md`): every version of every classification's
//! rubric, shipped, retired or learned, is a record in the store, and which version a build wires is recorded the
//! same way.
//!
//! - **`rubric.version`**: one ledger row per version, scoped `rubric:<classification>` and keyed
//!   `rb_<classification>_<n>`. `n` counts that classification's records from 1 and only goes up: the writer gives
//!   the newest stored `n` plus one, under [`WRITER`], in the frame that writes the record. The row holds the
//!   classification, the pack's name and version, the sha256 of its text, the text whole, its source and its stage.
//!   A record is never updated or deleted: a change is a new version, which is a new record.
//! - **`rubric.live`**: keyed `lv_<classification>_<n>` (its own `n`), the record this build wires for the
//!   classification and its mode (`live`, `shadow`, `off`), or `retired` when the build wires none any more. Written
//!   only when that differs from the newest one stored.
//! - **A judgment points at its record** by the `pack` and `pack_sha256` it has always carried ([`find`]); the one
//!   archived pair of digests (`pack::SAME_TEXT`) counts as one text. No stored record gains a field, so the store's
//!   format does not change.
//! - **Seeded after serving** ([`missing`], written by `Core::warm_ladder` between turns): the versions whose text has
//!   no record get one, oldest version first; a store already seeded writes nothing.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, PoisonError};

use anyhow::Result;
use serde_json::{json, Value};
use theseus_judge::pack::{self, Pack};
use theseus_protocol::LedgerKind;
use theseus_store::{kinds, NewRecord};

use super::lineage::Learned;
use crate::config::PackMode;
use crate::ledger::LedgerRow;
use crate::store::Store;

/// One writer of rubric records at a time in this process, so two seeds never give one `n` twice.
pub static WRITER: Mutex<()> = Mutex::new(());

/// Where a version came from.
pub const SHIPPED: &str = "shipped";
pub const RETIRED: &str = "retired";
pub const LEARNED: &str = "learned";
/// A version written from the classifications tool, for a classification the build has (issue 118, line Update).
pub const DRAFTED: &str = "drafted";

/// A classification's scope.
pub fn scope(classification: &str) -> String {
    format!("rubric:{classification}")
}

/// A rubric record's id.
pub fn id_of(classification: &str, n: u64) -> String {
    format!("rb_{classification}_{n}")
}

/// A live record's id.
pub fn live_id_of(classification: &str, n: u64) -> String {
    format!("lv_{classification}_{n}")
}

/// One stored rubric version.
#[derive(Debug, Clone, PartialEq)]
pub struct Rubric {
    pub id: String,
    pub classification: String,
    pub n: u64,
    pub name: String,
    pub version: u32,
    pub sha256: String,
    pub source: String,
    pub stage: String,
    pub text: String,
    pub at_ms: u64,
}

impl Rubric {
    pub(crate) fn data(&self) -> Value {
        json!({
            "id": self.id, "classification": self.classification, "n": self.n, "name": self.name,
            "version": self.version, "sha256": self.sha256, "source": self.source, "stage": self.stage,
            "text": self.text,
        })
    }

    fn of(row: &LedgerRow) -> Option<Self> {
        let d = &row.data;
        let s = |k: &str| d[k].as_str().map(str::to_string);
        Some(Self {
            id: s("id")?,
            classification: s("classification")?,
            n: d["n"].as_u64()?,
            name: s("name")?,
            version: u32::try_from(d["version"].as_u64()?).ok()?,
            sha256: s("sha256")?,
            source: s("source").unwrap_or_default(),
            stage: s("stage").unwrap_or_default(),
            text: s("text").unwrap_or_default(),
            at_ms: row.at_unix_ms,
        })
    }

    /// The version parsed, under this build's loader.
    pub fn pack(&self) -> Option<Pack> {
        Pack::parse(&self.text).ok()
    }
}

/// One stored live record.
#[derive(Debug, Clone, PartialEq)]
pub struct Live {
    pub id: String,
    pub classification: String,
    pub n: u64,
    /// The rubric record wired, none when `mode` is `retired`.
    pub rubric: Option<String>,
    pub name: Option<String>,
    pub mode: String,
    pub at_ms: u64,
}

impl Live {
    fn of(row: &LedgerRow) -> Option<Self> {
        let d = &row.data;
        let s = |k: &str| d[k].as_str().map(str::to_string);
        Some(Self {
            id: s("id")?,
            classification: s("classification")?,
            n: d["n"].as_u64()?,
            rubric: s("rubric"),
            name: s("name"),
            mode: s("mode")?,
            at_ms: row.at_unix_ms,
        })
    }
}

/// A classification's stored records, oldest first.
#[derive(Debug, Clone, Default)]
pub struct Stored {
    pub rubrics: Vec<Rubric>,
    pub live: Vec<Live>,
}

impl Stored {
    pub fn newest_live(&self) -> Option<&Live> {
        self.live.last()
    }

    /// The record of `name` whose text is `sha256`'s.
    pub fn find(&self, name: &str, sha256: &str) -> Option<&Rubric> {
        self.rubrics
            .iter()
            .find(|r| r.name == name && pack::same_text(name, &r.sha256, sha256))
    }
}

/// Every classification whose records a reader reads: every embedded and retired family's.
pub fn classifications() -> Vec<String> {
    pack::readable_ids()
}

/// One classification's stored records.
pub fn read(store: &Store, classification: &str) -> Result<Stored> {
    let mut out = Stored::default();
    for r in store.scope_after(&scope(classification), 0)? {
        let Ok(row) = r.decode::<LedgerRow>() else {
            continue;
        };
        if row.is_kind(LedgerKind::RubricVersion.as_str()) {
            out.rubrics.extend(Rubric::of(&row));
        } else if row.is_kind(LedgerKind::RubricLive.as_str()) {
            out.live.extend(Live::of(&row));
        }
    }
    out.rubrics.sort_by_key(|r| r.n);
    out.live.sort_by_key(|l| l.n);
    Ok(out)
}

/// Every classification's stored records, by classification: the build's, and those created at run time.
pub fn read_all(store: &Store) -> Result<BTreeMap<String, Stored>> {
    let mut ids = classifications();
    ids.extend(
        super::created::read(store)?
            .into_iter()
            .map(|c| c.classification),
    );
    ids.into_iter()
        .map(|c| Ok((c.clone(), read(store, &c)?)))
        .collect()
}

/// The record a judgment of `name` with text `sha256` points at, if stored.
pub fn find(store: &Store, name: &str, sha256: &str) -> Result<Option<Rubric>> {
    let classification = name.rsplit_once(".v").map_or(name, |(id, _)| id);
    Ok(read(store, classification)?.find(name, sha256).cloned())
}

/// The version a judgment of `name` with text `sha256` was judged with, parsed: its stored record, else a retired
/// text this build carries under the same digest (before the seed has run). How a build that no longer runs a
/// version still reads its judgments (issue 120).
pub fn pack_of(store: &Store, name: &str, sha256: &str) -> Option<Arc<Pack>> {
    if let Ok(Some(r)) = find(store, name, sha256) {
        if let Some(p) = r.pack() {
            return Some(Arc::new(p));
        }
    }
    pack::retired_text(name, sha256).map(|(_, p)| Arc::new(p))
}

/// A version this build knows, to be recorded: its pack, its text and where it came from.
struct Known {
    pack: Arc<Pack>,
    text: String,
    source: &'static str,
    at_ms: u64,
}

/// Every version this build knows, by classification, in the order they are recorded: retired by version, then
/// shipped by version, then learned by when they were written.
fn known(learned: &[Learned]) -> BTreeMap<String, Vec<Known>> {
    let mut out: BTreeMap<String, Vec<Known>> = BTreeMap::new();
    for (_, text) in pack::RETIRED_TEXTS {
        if let Ok(p) = Pack::parse(text) {
            out.entry(p.id.clone()).or_default().push(Known {
                pack: Arc::new(p),
                text: (*text).to_string(),
                source: RETIRED,
                at_ms: 0,
            });
        }
    }
    for (_, text) in pack::EMBEDDED {
        if let Ok(p) = Pack::parse(text) {
            out.entry(p.id.clone()).or_default().push(Known {
                pack: Arc::new(p),
                text: (*text).to_string(),
                source: SHIPPED,
                at_ms: 0,
            });
        }
    }
    for v in out.values_mut() {
        v.sort_by_key(|k| (k.source == SHIPPED, k.pack.version));
    }
    let mut learned: Vec<&Learned> = learned.iter().collect();
    learned.sort_by_key(|l| l.at_ms);
    for l in learned {
        out.entry(l.pack.id.clone()).or_default().push(Known {
            pack: l.pack.clone(),
            text: l.text.clone(),
            source: LEARNED,
            at_ms: l.at_ms,
        });
    }
    out
}

/// The version of `classification` this build wires, and its mode: the one `judge::WIRED` lists, else its newest
/// embedded version (asked by a point outside the ladder, at its wired mode). None when it has no embedded version.
fn wired_version(classification: &str) -> Option<(Arc<Pack>, PackMode)> {
    let packs = pack::embedded().as_ref().ok()?;
    let mut family: Vec<&Arc<Pack>> = packs.iter().filter(|p| p.id == classification).collect();
    family.sort_by_key(|p| p.version);
    let listed = family
        .iter()
        .find(|p| super::WIRED.iter().any(|(n, _)| *n == p.name()));
    let p = listed.or(family.last())?;
    Some(((*p).clone(), super::wired_mode(&p.name())))
}

/// What a seed writes: the records missing from the store, in one list for one frame. Empty when the store holds a
/// record of every version this build knows and the wiring it records is this build's.
pub fn missing(store: &Store, learned: &[Learned]) -> Result<Vec<NewRecord>> {
    let mut out = Vec::new();
    let known = known(learned);
    let mut classes: BTreeSet<String> = classifications().into_iter().collect();
    classes.extend(known.keys().cloned());
    for c in classes {
        let stored = read(store, &c)?;
        let mut n = stored.rubrics.last().map_or(0, |r| r.n);
        let mut have: Vec<Rubric> = stored.rubrics.clone();
        for k in known.get(&c).map(Vec::as_slice).unwrap_or_default() {
            let name = k.pack.name();
            if have
                .iter()
                .any(|r| r.name == name && pack::same_text(&name, &r.sha256, &k.pack.sha256))
            {
                continue;
            }
            n += 1;
            let r = Rubric {
                id: id_of(&c, n),
                classification: c.clone(),
                n,
                name,
                version: k.pack.version,
                sha256: k.pack.sha256.clone(),
                source: k.source.to_string(),
                stage: k.pack.point.stage().to_string(),
                text: k.text.clone(),
                at_ms: k.at_ms,
            };
            out.push(record(LedgerKind::RubricVersion, &r.id, &c, r.data())?);
            have.push(r);
        }
        // Which version this build wires.
        let now = wired_version(&c).and_then(|(p, mode)| {
            let r = have
                .iter()
                .find(|r| r.name == p.name() && pack::same_text(&r.name, &r.sha256, &p.sha256))?;
            Some((r.id.clone(), r.name.clone(), mode.as_str().to_string()))
        });
        let last = stored.newest_live();
        let changed = match (&now, last) {
            (Some((id, _, mode)), Some(l)) => l.rubric.as_deref() != Some(id) || &l.mode != mode,
            (Some(_), None) => true,
            (None, Some(l)) => l.mode != "retired",
            (None, None) => false,
        };
        if changed {
            let ln = last.map_or(0, |l| l.n) + 1;
            let lid = live_id_of(&c, ln);
            let data = match &now {
                Some((id, name, mode)) => json!({
                    "id": lid, "classification": c, "n": ln, "rubric": id, "name": name, "mode": mode,
                }),
                None => json!({"id": lid, "classification": c, "n": ln, "mode": "retired"}),
            };
            out.push(record(LedgerKind::RubricLive, &lid, &c, data)?);
        }
    }
    Ok(out)
}

pub(crate) fn record(
    kind: LedgerKind,
    key: &str,
    classification: &str,
    data: Value,
) -> Result<NewRecord> {
    Ok(NewRecord::json(
        kinds::LEDGER,
        Some(key),
        &LedgerRow::new(kind, None, None, data),
    )?
    .scoped(&scope(classification)))
}

/// Write what is missing, in one frame, under [`WRITER`]: the number of records written.
pub fn seed(store: &Store, learned: &[Learned]) -> Result<usize> {
    let _one = WRITER.lock().unwrap_or_else(PoisonError::into_inner);
    let records = missing(store, learned)?;
    if !records.is_empty() {
        store.append(&records)?;
    }
    Ok(records.len())
}

#[cfg(test)]
#[path = "tests_rubrics.rs"]
mod tests;

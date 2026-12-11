//! Rollback (design §2.7, "Moving down"): each pack's rules, its file's and
//! those its adoption gives it (`adopt`), checked as each event lands
//! (`learn::check_all`) and again by the nightly run. An event is a
//! `pack.event` row scoped to its pack id and local day, so a restart reads
//! the day's events back before it counts, and no count resets.
//!
//! A rollback is a `pack.mode` row (`rolled_back`, `who: system`, the rule,
//! its words), its sentence on the owner's surfaces, and health's line.
//! Moving down needs nobody. A rollback by an adopted rule is a day's
//! brake: its row's `until` is the next local midnight, when the pack
//! stands where it stood before. Every other rollback stands until a
//! promotion. The events a rule counts are today's after the version's
//! latest row, so a promotion starts the count again.

use std::collections::BTreeSet;

use anyhow::Result;
use theseus_judge::learn::{self, CanaryEvent, Fired, RollbackRule};
use theseus_protocol::packs::PackModeRow;
use theseus_protocol::LedgerKind;

use super::{adopt, id_of, Ladder, Loaded, Rung};
use crate::ledger::LedgerRow;
use crate::store::Store;

/// Who writes a rule's rollback.
pub const SYSTEM: &str = "system";

/// The local midnight after `now`.
pub fn next_midnight(now: u64) -> u64 {
    let today = crate::learning::local_midnight(now);
    // Half a day into tomorrow, then back to its midnight: a day of 23 or
    // 25 hours still lands on it.
    crate::learning::local_midnight(today + learn::DAY_MS + learn::DAY_MS / 2)
}

/// A pack version's rules: its file's, then those its adoption gives its
/// pack id that its file does not already declare. A file's own rule wins
/// over the adoption's of the same kind (route.v10 declares 5 pins a day, and
/// adoption's 3 for every route version must not arm beside it, theseus-ervz9);
/// the adoption's stays the rule of a version whose file names none (route.v5
/// to v8 name no pins rule). A learned version (25f) keeps its parent's rules
/// by construction (`propose::text_only`), so its rules are its lineage's
/// compiled-in version's: the wired one of its id. A retired version (issue
/// 44) keeps its own file's rules (`pack::retired_rollback`), never the wired
/// version's: a stored adoption of `route.v8` is still checked by route.v8's.
pub fn rules_of(pack: &str) -> Vec<RollbackRule> {
    let root = || {
        crate::judge::WIRED
            .iter()
            .find(|(n, _)| id_of(n) == id_of(pack))
            .and_then(|(n, _)| theseus_judge::pack::by_name(n))
            .map(|p| p.rollback.clone())
    };
    let mut out = theseus_judge::pack::by_name(pack)
        .map(|p| p.rollback.clone())
        .or_else(|| theseus_judge::pack::retired_rollback(pack))
        .or_else(root)
        .unwrap_or_default();
    for r in adopt::rules(id_of(pack)) {
        if !out.iter().any(|o| same_kind(o, &r)) {
            out.push(r);
        }
    }
    out
}

/// Whether two rules are the same rule with possibly different numbers: the
/// same name, and for a label count the same label.
fn same_kind(a: &RollbackRule, b: &RollbackRule) -> bool {
    match (a, b) {
        (
            RollbackRule::LabelsPerDay { label: x, .. },
            RollbackRule::LabelsPerDay { label: y, .. },
        ) => x == y,
        _ => a.name() == b.name(),
    }
}

/// Pack ids braked today by their own step: the notices' brake is a
/// `judge.paused` row with `what: "notices"`, naming its day, which
/// security-notices writes keyed by that day (`notice::paused_key`) and
/// scoped `judge:security`. It is read by its key, never by a scan of
/// `judge:security`, which holds every security judgment (26a's join). Its
/// pack is `security`.
pub fn brakes_today(store: &Store, day: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let key = crate::judge::notice::paused_key(day);
    let Ok(Some(r)) = store.ledger_by_key(&key) else {
        return out;
    };
    let Ok(row) = r.decode::<LedgerRow>() else {
        return out;
    };
    let d = &row.data;
    if row.kind == LedgerKind::JudgePaused.as_str()
        && d["what"].as_str() == Some("notices")
        && d["day"].as_str() == Some(day)
    {
        out.insert(
            d["pack"]
                .as_str()
                .map_or("security", |p| id_of(p))
                .to_string(),
        );
    }
    out
}

impl Ladder {
    /// An event a pack's rules count, as it lands: kept as a `pack.event`
    /// row (scoped to its pack id and today), then every version of the pack
    /// that acts is checked. Returns the rollbacks it wrote. Four of the nine
    /// kinds never arrive here in production: no call site builds a
    /// `TaskSpend`, `OperatorStop`, `OnPath` or `RoleSwitch`, so their rules
    /// cannot fire; `tests_rollback_census` in theseus-judge holds the list.
    pub fn land(&self, pack: &str, event: CanaryEvent) -> Vec<PackModeRow> {
        self.with(|l, me| {
            me.adopt_before_count(l);
            let id = id_of(pack).to_string();
            let spend = matches!(event, CanaryEvent::TaskSpend { .. });
            let f = crate::fact::ladder::PackEventLanded {
                pack,
                event: &event,
            };
            let written = crate::fact::row(&f, None, None)
                .map(|r| r.scoped(&super::events_scope(&id, &l.day)))
                .and_then(|r| me.store().append(&[r]));
            match written {
                Ok(p) => l
                    .events
                    .entry(id.clone())
                    .or_default()
                    .push((p.first().copied().unwrap_or_default(), event)),
                Err(e) => {
                    tracing::warn!(error = %format!("{e:#}"), pack, "judge: an event the ladder counts was not written");
                }
            }
            me.check_in(l, Some(&id), spend)
        })
    }

    /// Check every version that acts (of `only` the pack id given), and roll
    /// back each one a rule fires for. `spend` says the spend rule's input
    /// moved or the nightly check asked, so a decision it declines is
    /// recorded (`note_spend_held`).
    pub(crate) fn check_in(
        &self,
        l: &mut Loaded,
        only: Option<&str>,
        spend: bool,
    ) -> Vec<PackModeRow> {
        let versions: Vec<String> = l
            .rows
            .keys()
            .cloned()
            .chain(self.wired_packs().into_iter().map(|(p, _)| p))
            .filter(|p| only.is_none_or(|id| id_of(p) == id))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let mut out = Vec::new();
        for pack in versions {
            let s = self.standing_in(l, &pack);
            if !s.rung.acts() {
                continue;
            }
            let events: Vec<CanaryEvent> = l
                .events
                .get(id_of(&pack))
                .map(|v| {
                    v.iter()
                        .filter(|(p, _)| *p > s.position)
                        .map(|(_, e)| e.clone())
                        .collect()
                })
                .unwrap_or_default();
            let rules = rules_of(&pack);
            if spend {
                self.note_spend_held(&pack, &rules, &events);
            }
            let Some(fired) = learn::check_all(&rules, &events).into_iter().next() else {
                continue;
            };
            match self.roll_back_in(l, &pack, s.rung, s.share, &fired) {
                Ok(row) => out.push(row),
                Err(e) => {
                    tracing::warn!(error = %format!("{e:#}"), pack, "judge: a rollback was not written");
                }
            }
        }
        out
    }

    /// A decision the spend rule declined to make, each a
    /// `judge.spend.suppressed` row (theseus-ig13o F3): the pack version, why,
    /// and the numbers. A rule that holds its tongue says so, so a quiet one
    /// is never taken for one that is working. Asked when a task's spend
    /// lands and at the nightly check; any other event leaves the same
    /// numbers and no new decision.
    fn note_spend_held(&self, pack: &str, rules: &[RollbackRule], events: &[CanaryEvent]) {
        for rule in rules {
            let Some(held) = learn::spend_suppressed(rule, events) else {
                continue;
            };
            let f = crate::fact::ladder::SpendSuppressed {
                pack,
                rule: rule.name(),
                held: &held,
            };
            if let Err(e) = crate::fact::row(&f, None, None).and_then(|r| self.store().append(&[r]))
            {
                tracing::warn!(error = %format!("{e:#}"), pack, "judge: a suppressed spend decision was not written");
            }
        }
    }

    /// A rule's rollback: its row, a brake's `until` the next midnight.
    fn roll_back_in(
        &self,
        l: &mut Loaded,
        pack: &str,
        from: Rung,
        share: Option<f64>,
        fired: &Fired,
    ) -> Result<PackModeRow> {
        let brake = adopt::rules(id_of(pack))
            .iter()
            .any(|r| r.name() == fired.rule);
        let row = PackModeRow {
            pack: pack.into(),
            mode: Rung::RolledBack.as_str().into(),
            from: from.as_str().into(),
            share,
            who: SYSTEM.into(),
            by: SYSTEM.into(),
            via: "ladder".into(),
            why: format!("rule {}", fired.rule),
            rule: Some(fired.rule.clone()),
            words: Some(fired.why.clone()),
            until_ms: brake.then(|| next_midnight(self.now())),
            ..PackModeRow::default()
        };
        self.write_in(l, row)
    }

    /// The nightly check (25c's run): read the ladder again from the store,
    /// and check every pack's rules on the day's events.
    pub fn recheck(&self) -> Vec<PackModeRow> {
        // A failed read is already warned in `reread`; the check runs on what stands.
        let _ = self.reread();
        self.with(|l, me| {
            me.adopt_before_count(l);
            me.check_in(l, None, true)
        })
    }

    /// An adoption still waiting for its quiet moment (the warm read defers it)
    /// is written before an event is kept or a rule counts: a version's count
    /// starts at its own row, never at the events its family had that day
    /// before it went live (issue 101: directive.v3 lands on a day
    /// directive.v2's "wrong capture" labels already rolled v2 back), and the
    /// event that arrives counts after it. Only on a ladder actually read: the
    /// empty stand-in `with` hands over when the store cannot be read knows no
    /// row, and adopting there would write live rows over the owner's.
    fn adopt_before_count(&self, l: &mut Loaded) {
        if l.read && adopt::missing(self, l) {
            adopt::adopt_missing(self, l);
        }
    }
}

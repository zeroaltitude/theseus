//! What was paid beside the turns (342): judging, memory and the rest of Upkeep, speech, and (366) what a conversation paid
//! that no turn of its booked: a question to another model, an answer beside a turn, a call whose end nobody knows, and the
//! calls of a turn that a restart cut off. A turn's calls say what they cost before the turn books them ([`turns`]); one
//! that has booked nothing when the daemon starts again never will.
//!
//! Jev alone writes about 2,000 rows a day, so a page never sums them: they are kept in one META record, by six hours and by
//! whose they are, with the position read so far. The day-total thread reads on every minute and writes it each [`PAGE`]
//! rows, so a start reads at most a page again; while the past is read for the first time, each [`PAST`] pages. A window
//! takes its whole steps from here, and its two ends from the rows.
//!
//! Not here, since no row says what they cost: the conversations' summaries and the nightly guidance (today's sum alone is
//! kept), and a replay of a past turn and a self-exam's review (`day_unbooked.rs`).

use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;

use anyhow::Result;
use serde::{Deserialize, Serialize};
use theseus_kernel::{usd_to_micros, SessionKind};
use theseus_protocol::Usage;
use theseus_store::pages::{ledger_kind, ledger_kind_session};
use theseus_store::{kinds, Page};

use crate::ledger::LedgerRow;
use crate::rpc::Core;
use crate::store::Store;

/// The record's key; a new one when [`of`] changes what a row counts, and the past is read again.
const KEY: &str = "spend.beside.6";
pub(crate) const STEP: u64 = 6 * 3_600_000;
/// Rows read at a time, and the most a start reads again.
const PAGE: usize = 512;
/// Pages between two writes of the record while there are more to read.
const PAST: usize = 20;

/// The kinds: what the day's own spend counts beside a turn's calls, and Jev's.
fn kinds() -> impl Iterator<Item = &'static str> {
    let days = crate::day_ceiling::counted_kinds();
    days.filter(|k| !k.starts_with("action.") && !k.starts_with("completion."))
        .chain(["judge.call"])
        .chain(OWN)
}

/// Every kind whose dollars are in a sum: these, and the turns' own.
#[cfg(test)]
pub(crate) fn every_kind() -> impl Iterator<Item = &'static str> {
    kinds().chain(TURNS)
}

/// What a conversation paid itself outside its turns' books. Of an `action.` row, [`of`] says when it is that.
const OWN: [&str; 7] = [
    "aws.hands.settled",
    "extend.hands.settled",
    "profile.asked",
    "turn.answered_beside",
    "action.outcome_unknown",
    "action.resolved",
    "completion.late_after_cancel",
];

/// The rows that tell which turn booked its calls and which never will, and for which project a turn was ([`Said`]).
const TURNS: [&str; 6] = [
    "provider.call",
    "turn.ended",
    "turn.failed",
    "server.started",
    "turn.started",
    "session.project",
];

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Cost {
    pub micros: u64,
    pub calls: u64,
    pub usage: Usage,
    /// What of it is the most that a call may have cost, whose end nobody saw.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub at_most: u64,
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

/// By `whose|model`, where speech's whose is its session.
pub(crate) type Costs = BTreeMap<String, Cost>;

fn add(to: &mut Costs, whose: String, c: &Cost) {
    let its = to.entry(whose).or_default();
    its.micros += c.micros;
    its.calls += c.calls;
    its.at_most += c.at_most;
    crate::turn::add_usage(&mut its.usage, &c.usage);
}

/// What a row paid beside the turns.
fn of(row: &LedgerRow) -> Option<(String, Cost)> {
    let x = &row.data;
    let micros = match row.kind.as_str() {
        // A learning run's own calls are in the run's row.
        "judge.call" if matches!(x["budget"].as_str(), Some("replay" | "backfill")) => 0,
        "judge.call" => x["cost_micros"].as_u64().unwrap_or(0),
        "judge.proposal" => usd_to_micros(x["writer_usd"].as_f64().unwrap_or(0.0)),
        // A call's own turn books it. Nobody but the start after it books one at its reservation.
        "action.outcome_unknown" if x["cost_basis"] != "reservation" => 0,
        // What was known later than that: no more than it adds to what was counted.
        "action.resolved" | "completion.late_after_cancel" if x["day_micros"].is_u64() => {
            x["day_micros"].as_u64().unwrap_or(0)
        }
        _ => usd_to_micros(x["cost_usd"].as_f64().unwrap_or(0.0)),
    };
    let whose = match (row.kind.split('.').next()?, &row.session_id) {
        (
            "speech" | "aws" | "extend" | "profile" | "turn" | "action" | "completion" | "provider",
            Some(s),
        ) => s,
        ("judge", _) => "judging",
        ("synthesis" | "people" | "card" | "onto" | "todo", _) => "memory",
        _ => "other",
    };
    let model = x["model"].as_str().unwrap_or("model not recorded");
    let usage = serde_json::from_value(x["usage"].clone()).unwrap_or_default();
    let cost = Cost {
        micros,
        calls: 1,
        usage,
        at_most: match row.kind == "action.outcome_unknown" {
            true => micros,
            false => 0,
        },
    };
    (micros > 0).then(|| (format!("{whose}|{model}"), cost))
}

/// A call of a turn that has not booked it.
#[derive(Clone, Serialize, Deserialize)]
struct Call {
    at: u64,
    turn: String,
    whose: String,
    cost: Cost,
}

/// A turn of a conversation that was attached to a project when it began (366): that project for good, and all it cost. Or one
/// of a talk that he filed by hand (367), which goes before that: under a project, or under none.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Said {
    pub project: Option<String>,
    /// By hand: a turn that goes on from it is filed with it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub filed: bool,
    pub session: String,
    pub at: u64,
    pub micros: u64,
}

/// The project a turn of `session` that begins now is for, where the conversation is attached: to one that has ended, none.
/// Nothing is said of a task's or a routine's, whose costs are a task's.
pub(crate) fn project_of(store: &Store, session: &str) -> Option<Option<String>> {
    let rec = store.get_session::<crate::session::SessionRecord>(session);
    rec.ok()??.project?;
    talks(store, session).then(|| crate::project::involved::attached(store, session))
}

/// Whether what is said in `session` is a talk of its own, and no task's or routine's work.
pub(crate) fn talks(store: &Store, session: &str) -> bool {
    let rec = store.get_session::<crate::session::SessionRecord>(session);
    rec.ok()
        .flatten()
        .is_some_and(|r| r.kind != SessionKind::Task)
        && crate::routine::spec_of(store, session).is_none()
}

#[derive(Default, Serialize, Deserialize)]
struct Kept {
    through: u64,
    steps: BTreeMap<u64, Costs>,
    /// The calls of the turns under way, by turn.
    open: BTreeMap<String, Vec<Call>>,
    /// The calls of the turns that were cut off.
    lost: Vec<Call>,
    /// The turns that were said for a project, by turn, and of each session its newest turn.
    said: BTreeMap<String, Said>,
    newest: BTreeMap<String, String>,
    /// What each conversation is attached to, as its changes say: for the turns whose start did not say it yet.
    attached: BTreeMap<String, String>,
    /// Rows read since it was written.
    #[serde(skip)]
    unkept: usize,
}

impl Kept {
    /// What `row` says of its turn's books.
    fn turns(&mut self, core: &Core, at: u64, row: &LedgerRow) {
        match (row.kind.as_str(), &row.turn_id) {
            ("server.started", _) => {
                for (turn, calls) in std::mem::take(&mut self.open) {
                    let its = self.newest.iter().find(|(_, t)| **t == turn);
                    if let Some(s) = its.map(|(s, _)| s.clone()) {
                        self.follow(core, (&s, &turn), at);
                    }
                    for c in calls {
                        self.for_project(Some(&turn), &c.whose, c.cost.micros);
                        self.lost.push(c);
                    }
                }
            }
            ("session.project", Some(_)) => {
                let Some(s) = &row.session_id else { return };
                let project = row.data["project"].as_str();
                for turn in row.data["turns"].as_array().into_iter().flatten() {
                    if let Some(turn) = turn.as_str() {
                        self.file(&core.store, (s, turn), at, project);
                    }
                }
            }
            ("session.project", None) => {
                if let Some(s) = row.session_id.as_ref().filter(|s| talks(&core.store, s)) {
                    match row.data["project"].as_str() {
                        Some(p) => self.attached.insert(s.clone(), p.into()),
                        None => self.attached.remove(s),
                    };
                }
            }
            ("turn.started", Some(turn)) => {
                let Some(s) = &row.session_id else { return };
                self.newest.insert(s.clone(), turn.clone());
                self.open.entry(turn.clone()).or_default();
                let project = match row.data.get("project") {
                    Some(p) => p.as_str(),
                    None => self.attached.get(s).map(String::as_str),
                };
                if let Some(project) = project.map(str::to_string) {
                    let said = Said {
                        project: Some(project),
                        filed: false,
                        session: s.clone(),
                        at: row.at_unix_ms,
                        micros: 0,
                    };
                    self.said.insert(turn.clone(), said);
                }
            }
            ("provider.call", Some(turn)) => {
                let call = of(row).map(|(whose, cost)| Call {
                    at: row.at_unix_ms,
                    turn: turn.clone(),
                    whose,
                    cost,
                });
                self.open.entry(turn.clone()).or_default().extend(call);
            }
            (_, Some(turn)) => {
                self.open.remove(turn);
                if let Some(s) = &row.session_id {
                    self.follow(core, (s, turn), at);
                }
                let usd = row.data["cost_usd"].as_f64().unwrap_or(0.0);
                self.for_project(Some(turn), "", usd_to_micros(usd));
            }
            _ => {}
        }
    }

    /// A turn that ended by the row `at` goes with the talk it is part of, by the Log's own cut, where he filed that by hand.
    fn follow(&mut self, core: &Core, (session, turn): (&str, &str), at: u64) {
        let by_hand = |s: &&Said| s.filed;
        let mut its = self.said.values().filter(|s| s.session == session);
        if !its.any(|s| s.filed) || self.said.get(turn).filter(by_hand).is_some() {
            return;
        }
        let from = core.goes_on_from(turn, at).ok().flatten();
        let from = from.and_then(|t| self.said.get(&t)).filter(by_hand);
        if let Some(project) = from.map(|s| s.project.clone()) {
            self.file(&core.store, (session, turn), at, project.as_deref());
        }
    }

    /// `turn` is filed by hand, by what the row `at` says, with what it cost before.
    fn file(&mut self, store: &Store, its: (&str, &str), at: u64, project: Option<&str>) {
        if !self.said.contains_key(its.1) {
            let Some(new) = self.cost_so_far(store, its, at) else {
                return;
            };
            self.said.insert(its.1.into(), new);
        }
        if let Some(said) = self.said.get_mut(its.1) {
            (said.project, said.filed) = (project.map(str::to_string), true);
        }
    }

    /// What `turn`, or the newest turn of `whose` session where none is named, cost goes to the project it was said for, if to any.
    fn for_project(&mut self, turn: Option<&String>, whose: &str, micros: u64) {
        let session = whose.split('|').next().unwrap_or_default();
        let turn = turn.or(self.newest.get(session));
        if let Some(said) = turn.and_then(|t| self.said.get_mut(t)) {
            said.micros += micros;
        }
    }

    /// What `turn` of `session` cost by the rows before `at`, as a turn that is filed by hand now: none of no such turn.
    fn cost_so_far(&self, store: &Store, (session, turn): (&str, &str), at: u64) -> Option<Said> {
        let x = crate::exchange::exchange(store, turn).ok()??;
        let lost = self.lost.iter().filter(|c| c.turn == turn);
        let mut micros: u64 = lost.map(|c| c.cost.micros).sum();
        let (mut from, mut more) = (0, true);
        while more {
            let got = page_of(store, from, None, Some((session, x.start_ms))).ok()??;
            let its = (got.0.iter())
                .filter(|(p, r)| *p < at && r.turn_id.as_deref() == Some(turn))
                .map(|(_, r)| match r.kind.as_str() {
                    "turn.ended" | "turn.failed" => {
                        usd_to_micros(r.data["cost_usd"].as_f64().unwrap_or(0.0))
                    }
                    k if TURNS.contains(&k) => 0,
                    _ => of(r)
                        .filter(|(whose, _)| whose.starts_with("ses_"))
                        .map_or(0, |(_, c)| c.micros),
                });
            micros += its.sum::<u64>();
            more = got.2 && got.1.is_some_and(|last| last < at);
            from = got.1.unwrap_or(from);
        }
        Some(Said {
            project: None,
            filed: true,
            session: session.into(),
            at: x.start_ms,
            micros,
        })
    }

    fn costs(&self) -> impl Iterator<Item = (&String, &Cost)> {
        let lost = self.lost.iter().map(|c| (&c.whose, &c.cost));
        self.steps.values().flatten().chain(lost)
    }
}

#[derive(Default)]
pub(crate) struct Beside {
    kept: Mutex<Option<Kept>>,
    total: Mutex<Option<u64>>,
}

impl Beside {
    /// All of it in dollars, from memory: none until the past is read.
    pub(crate) fn total_usd(&self) -> Option<f64> {
        self.total.lock().unwrap().map(|m| m as f64 / 1e6)
    }

    /// Reads the next page: whether it was the last. None while the ledger's index is rebuilt.
    pub(crate) fn read_on(&self, core: &Core) -> Result<Option<bool>> {
        let store = &core.store;
        let mut kept = self.kept.lock().unwrap();
        let k = kept.get_or_insert_with(|| {
            let was = store.get_meta::<Kept>(KEY).ok().flatten();
            // One ahead of the log is from before the store was put back to an older copy.
            was.filter(|k| k.through <= store.last_position())
                .unwrap_or_default()
        });
        let Some((rows, last, more)) = page(store, k.through, None)? else {
            return Ok(None);
        };
        for (at, r) in &rows {
            if TURNS.contains(&r.kind.as_str()) {
                k.turns(core, *at, r);
            } else if let Some((whose, cost)) = of(r) {
                // What is not a conversation's own is Upkeep's, whatever turn it was for.
                if whose.starts_with("ses_") {
                    k.for_project(r.turn_id.as_ref(), &whose, cost.micros);
                }
                let step = k.steps.entry(r.at_unix_ms / STEP).or_default();
                add(step, whose, &cost);
            }
        }
        k.through = last.unwrap_or(k.through);
        k.unkept += rows.len();
        if k.unkept >= if more { PAST * PAGE } else { PAGE } {
            store.put_meta(KEY, k)?;
            k.unkept = 0;
        }
        if !more {
            *self.total.lock().unwrap() = Some(k.costs().map(|(_, c)| c.micros).sum());
        }
        Ok(Some(!more))
    }

    /// What each conversation paid outside its turns' books, in micros: none until the past is read.
    pub(crate) fn by_session(&self) -> Option<HashMap<String, u64>> {
        self.total_usd()?;
        let kept = self.kept.lock().unwrap();
        let mut out = HashMap::new();
        for (whose, c) in kept.as_ref()?.costs() {
            let session = whose.split('|').next().unwrap_or_default();
            if session.starts_with("ses_") {
                *out.entry(session.to_string()).or_default() += c.micros;
            }
        }
        Some(out)
    }

    /// What the record says of `turn`, where it was said for a project or filed by hand.
    pub(crate) fn said_of(&self, turn: &str) -> Option<Said> {
        let kept = self.kept.lock().unwrap();
        kept.as_ref()?.said.get(turn).cloned()
    }

    /// The turns that were said for a project, the oldest first.
    pub(crate) fn said(&self) -> Vec<(String, Said)> {
        let kept = self.kept.lock().unwrap();
        let said = kept.iter().flat_map(|k| &k.said);
        let mut said: Vec<_> = said.map(|(t, s)| (t.clone(), s.clone())).collect();
        said.sort_by_key(|(_, s)| s.at);
        said
    }

    /// What `session` paid outside its turns' books, as far as that is read.
    pub(crate) fn paid_by(&self, session: &str) -> f64 {
        let kept = self.kept.lock().unwrap();
        let costs = kept.iter().flat_map(|k| k.costs());
        let its = costs.filter(|(w, _)| w.split('|').next() == Some(session));
        its.map(|(_, c)| c.micros).sum::<u64>() as f64 / 1e6
    }

    /// What was paid from `since` to `until`, both included: none while the past is still being read.
    pub(crate) fn window(&self, core: &Core, since: u64, until: u64) -> Result<Option<Costs>> {
        let store = &core.store;
        if self.read_on(core)? != Some(true) {
            return Ok(None);
        }
        let mut out = Costs::new();
        let whole = |s: u64| s * STEP >= since && (s + 1) * STEP - 1 <= until;
        for (_, costs) in (self.kept.lock().unwrap().iter())
            .flat_map(|k| &k.steps)
            .filter(|(s, _)| whole(**s))
        {
            costs.iter().for_each(|(w, c)| add(&mut out, w.clone(), c));
        }
        for c in (self.kept.lock().unwrap().iter())
            .flat_map(|k| &k.lost)
            .filter(|c| (since..=until).contains(&c.at))
        {
            add(&mut out, c.whose.clone(), &c.cost);
        }
        let mut ends = vec![since / STEP, until / STEP];
        ends.dedup();
        for step in ends.into_iter().filter(|s| !whole(*s)) {
            let (a, b) = (since.max(step * STEP), until.min(step * STEP + STEP - 1));
            let mut after = Some(0);
            while let Some(from) = after {
                let Some((rows, last, more)) = page(store, from, Some((a, b)))? else {
                    return Ok(None);
                };
                let inside = rows
                    .iter()
                    .map(|(_, r)| r)
                    .filter(|r| (a..=b).contains(&r.at_unix_ms));
                inside
                    .filter_map(of)
                    .for_each(|(w, c)| add(&mut out, w, &c));
                after = last.filter(|_| more);
            }
        }
        Ok(Some(out))
    }
}

type Rows = (Vec<(u64, LedgerRow)>, Option<u64>, bool);

/// The rows after `after`, the oldest first: with `within`, those written about then.
fn page(store: &Store, after: u64, within: Option<(u64, u64)>) -> Result<Option<Rows>> {
    page_of(store, after, within, None)
}

/// Those of one session alone from a moment on, where one is named.
fn page_of(
    store: &Store,
    after: u64,
    within: Option<(u64, u64)>,
    of: Option<(&str, u64)>,
) -> Result<Option<Rows>> {
    const SLACK: u64 = 60_000;
    let got = store.ledger_page(&Page {
        kind: kinds::LEDGER,
        tags: (kinds().chain(TURNS.into_iter().filter(|_| within.is_none())))
            .map(|k| of.map_or_else(|| ledger_kind(k), |(s, _)| ledger_kind_session(k, s)))
            .collect(),
        after: Some(after),
        before: None,
        since_ms: (within.map(|w| w.0).or(of.map(|o| o.1))).map(|t| t.saturating_sub(SLACK)),
        until_ms: within.map(|w| w.1 + SLACK),
        limit: PAGE,
    })?;
    Ok(got.map(|g| {
        let rows = g.records.iter();
        let rows = rows.filter_map(|r| Some((r.position, r.decode().ok()?)));
        (rows.collect(), g.last, g.more)
    }))
}

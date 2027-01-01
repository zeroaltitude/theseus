//! `fleet.list` (343): the Fleet page's rows, each with its part. Who belongs where is `part.rs`'s rule, and the sums are
//! `ledger.spend --by part`'s own. Beside the booked turns it reads the task executions by their index, and one record for
//! each thing it names: never the ledger, and no list of every session.

use std::collections::HashMap;

use theseus_kernel::{left_usd, micros_to_usd, ExecState, Execution};
use theseus_protocol::work::card::StartedBy;
use theseus_protocol::{fleet::*, now_unix_ms, LedgerSpendParams, SpendGroup};

use super::server::RpcFailure;
use super::spend::micros;
use super::Core;
use crate::part::{bound_name, Sorter};
use crate::session::SessionRecord;

/// How long a boat that is back stands on the page before it is an older one.
const BACK_MS: u64 = 7 * 24 * 60 * 60 * 1000;

/// `2 helpers`, `1 check`, or nothing for none.
fn count(n: usize, one: &str) -> Option<String> {
    let s = if n == 1 { "" } else { "s" };
    (n > 0).then(|| format!("{n} {one}{s}"))
}

/// `in DM @ada`, `at the terminal`: a place, as a sentence says it.
fn whereabouts(key: &str, name: &str) -> String {
    match key {
        "place:cli" => "at the terminal".into(),
        "place:web" => "on the web".into(),
        "place:mcp" => "with another program".into(),
        _ => format!("in {name}"),
    }
}

/// Who a boat is, before its sums: its own execution and its hands'.
#[derive(Default)]
struct Boat {
    own: Option<Execution>,
    hands: Vec<Execution>,
}

impl Core {
    pub(super) fn fleet_list(&self, p: FleetListParams) -> Result<FleetListResult, RpcFailure> {
        let window = LedgerSpendParams {
            until_ms: p.at_ms,
            ..Default::default()
        };
        let Some(turns) = self.booked_turns(&window, None)? else {
            return Ok(FleetListResult {
                building: true,
                ..Default::default()
            });
        };
        let mut sorter = Sorter::new(self);
        let (names, beside) = self.by_part(&mut sorter, &window, &turns)?;
        let mut groups = names.0;
        let mut out = FleetListResult::default();
        for g in groups.values() {
            let part = g.part.clone().unwrap_or_default();
            *out.parts.entry(part).or_default() += g.usd;
        }
        out.parts.values_mut().for_each(|usd| *usd = micros(*usd));
        if beside.is_none() {
            out.parts.remove("upkeep");
        }

        let mut boats = self.launched(&mut sorter, &mut groups, p.at_ms)?;
        let mut ship = SpendGroup::default();
        for (key, g) in groups {
            if key.starts_with("place:") {
                join(&mut ship, &g);
            }
            match key.split_once(':').unwrap_or_default() {
                ("work", "self-before") => out.rows.push(row(
                    &g,
                    FleetDeck::Before,
                    FleetState::Over,
                    format!("the old loop, {} runs; it is gone", g.sessions),
                )),
                ("place", "before") => out.rows.push(row(
                    &g,
                    FleetDeck::Before,
                    FleetState::Over,
                    format!("{} talks whose place nobody wrote down", g.sessions),
                )),
                ("work", _) => {
                    let boat = boats.remove(&key).unwrap_or_default();
                    let r = self.boat(&g, boat, &p)?;
                    out.older += u64::from(r.deck == FleetDeck::Older);
                    if r.deck != FleetDeck::Older || p.older {
                        out.rows.push(r);
                    }
                }
                ("place", _) => out.rows.push(self.port(&g, p.at_ms.is_none())?),
                _ => {}
            }
        }
        if p.at_ms.is_none() {
            self.questions(&mut sorter, &mut out.rows)?;
        }
        let ship = self.ship(ship, &out.rows)?;
        out.rows.extend(ship);
        out.rows
            .sort_by(|a, b| (a.deck, b.at_ms, &a.key).cmp(&(b.deck, a.at_ms, &b.key)));
        Ok(out)
    }

    /// Puts each open question on the row of the place or the task it was asked in, as its turn is. A port with one opens where
    /// it was asked.
    fn questions(&self, sorter: &mut Sorter<'_>, rows: &mut [FleetRow]) -> anyhow::Result<()> {
        for a in self.kernel.pending_confirms()? {
            let turn = self
                .record(Some(&a.session_id))?
                .and_then(|r| r.last_turn_id);
            let (key, _) = sorter.of(&a.session_id, turn.as_deref());
            let Some(r) = rows.iter_mut().find(|r| r.key == key) else {
                continue;
            };
            if r.deck == FleetDeck::Port && r.asks.is_empty() {
                r.open = Some(a.session_id);
            }
            r.asks.push(a.correlation_id);
        }
        Ok(())
    }

    /// Every task's execution under the name it counts for, and that name in `groups`: a boat with no turn yet has no sum
    /// yet, and is out all the same.
    fn launched(
        &self,
        sorter: &mut Sorter<'_>,
        groups: &mut HashMap<String, SpendGroup>,
        at_ms: Option<u64>,
    ) -> anyhow::Result<HashMap<String, Boat>> {
        let mut boats: HashMap<String, Boat> = HashMap::new();
        for e in self.kernel.tasks(None)? {
            if at_ms.is_some_and(|at| e.created_at_ms > at) {
                continue;
            }
            let (key, label) = sorter.of(&e.session_id, None);
            groups.entry(key.clone()).or_insert_with(|| SpendGroup {
                part: Some("work".into()),
                key: key.clone(),
                label,
                ..Default::default()
            });
            let own = key.strip_prefix("work:") == Some(&e.session_id);
            let boat = boats.entry(key).or_default();
            match own {
                true => boat.own = Some(e),
                false => boat.hands.push(e),
            }
        }
        Ok(boats)
    }

    /// Theseus himself, who is where he was spoken with last; none before the first word.
    fn ship(&self, mut sum: SpendGroup, rows: &[FleetRow]) -> Result<Option<FleetRow>, RpcFailure> {
        let ports = rows.iter().filter(|r| r.deck == FleetDeck::Port);
        let Some(at) = ports.max_by_key(|r| r.at_ms) else {
            return Ok(None);
        };
        let talks = at.state == FleetState::Talking;
        let word = if talks { "talking" } else { "last" };
        let info = self.record(at.open.as_deref())?.map(|r| r.info());
        let on = info.and_then(|i| i.profile.or(i.model));
        let mut said = vec![format!("{word} {}", whereabouts(&at.key, &at.name))];
        said.extend(on);
        sum.label = "Theseus".into();
        (sum.key, sum.open) = ("ship".into(), at.open.clone());
        sum.part = Some("place".into());
        Ok(Some(row(&sum, FleetDeck::Ship, at.state, said.join(" · "))))
    }

    fn record(&self, session: Option<&str>) -> anyhow::Result<Option<SessionRecord>> {
        session.map_or(Ok(None), |s| self.store.get_session(s))
    }

    fn run_of(&self, session: Option<&str>) -> anyhow::Result<Option<Execution>> {
        let id = self.record(session)?.and_then(|r| r.execution_id);
        id.map_or(Ok(None), |id| self.kernel.execution(&id))
    }

    fn port(&self, g: &SpendGroup, now: bool) -> Result<FleetRow, RpcFailure> {
        let talks = match g.sessions {
            1 => "one talk".into(),
            n => format!("{n} talks"),
        };
        let mut r = row(g, FleetDeck::Port, FleetState::Quiet, talks);
        if let Some(e) = self.run_of(g.open.as_deref().filter(|_| now))? {
            if matches!(e.state, ExecState::Running | ExecState::Queued) {
                r.state = FleetState::Talking;
            }
            self.budget(&mut r, &e);
        }
        Ok(r)
    }

    fn boat(
        &self,
        g: &SpendGroup,
        boat: Boat,
        p: &FleetListParams,
    ) -> Result<FleetRow, RpcFailure> {
        let its = g.key.strip_prefix("work:").unwrap_or_default();
        let own = match boat.own {
            // A routine's own conversation is no task.
            None => self.run_of(Some(its))?,
            own => own,
        };
        let routine = crate::routine::spec_of(&self.store, its).is_some();
        let goes = |e: &Execution| !ended(e, p.at_ms);
        // A routine waits for its next time between its runs: it is out while one of them is.
        let out = match routine {
            true => boat.hands.iter().any(goes),
            false => own.as_ref().is_some_and(goes),
        };
        let state = match (&own, routine) {
            (Some(e), false) => stands(e, p.at_ms),
            (_, true) if out => FleetState::Working,
            _ => FleetState::Quiet,
        };
        let at = g.last_ms.or(own.as_ref().map(|e| e.updated_at_ms));
        let now = p.at_ms.unwrap_or_else(now_unix_ms);
        let deck = match out {
            true => FleetDeck::Out,
            false if at.unwrap_or(0).saturating_add(BACK_MS) >= now => FleetDeck::Back,
            false => FleetDeck::Older,
        };
        let mut r = row(g, deck, state, String::new());
        (r.open, r.at_ms) = (Some(its.to_string()), at.unwrap_or(0));
        if deck == FleetDeck::Older && !p.older {
            return Ok(r);
        }
        let mut said: Vec<String> = self.project_over(its)?.into_iter().collect();
        if let Some(e) = &own {
            said.extend(self.asked_for(e, routine));
            if deck == FleetDeck::Out && p.at_ms.is_none() {
                self.budget(&mut r, e);
            }
            if r.state == FleetState::Failed {
                said.extend(e.ended_reason.clone());
            }
        }
        for h in &boat.hands {
            let Some(rec) = self.record(Some(&h.session_id))? else {
                continue;
            };
            let up = h.parent.as_deref().map(|id| self.kernel.execution(id));
            let up = up.transpose()?.flatten();
            r.hands.push(FleetHand {
                session: h.session_id.clone(),
                under: up.map_or(its.into(), |u| u.session_id),
                name: (rec.title.or(rec.label)).unwrap_or_else(|| crate::task::short(&h.id)),
                check: rec.task.is_some_and(|t| t.check.is_some()),
                state: stands(h, p.at_ms),
                turns: rec.turns,
                tools: rec.tool_calls,
                usd: micros(rec.cost_usd),
            });
        }
        let checks = r.hands.iter().filter(|h| h.check).count();
        let helpers = r.hands.len() - checks;
        said.extend(count(helpers, if routine { "run" } else { "helper" }));
        said.extend(count(checks, "check"));
        r.line = said.join(" · ");
        Ok(r)
    }

    fn budget(&self, r: &mut FleetRow, e: &Execution) {
        r.left_usd = left_usd(self.kernel.room(e));
        r.limit_usd = r.left_usd.map(|_| micros_to_usd(e.budget.limit_micros));
    }

    /// The project the run's record hangs under, by its parents alone.
    fn project_over(&self, session: &str) -> anyhow::Result<Option<String>> {
        let mut id = Some(crate::task_graph::of_session(session));
        for _ in 0..32 {
            let Some(at) = id else { break };
            let Some(t) = crate::task_graph::get(&self.store, &at)? else {
                break;
            };
            if crate::project::is_project(&t) {
                return Ok(Some(t.title));
            }
            id = t.parent;
        }
        Ok(None)
    }

    /// `asked in DM @ada`, or who started it; nothing where the place is bound no more or was never written down.
    fn asked_for(&self, e: &Execution, routine: bool) -> Option<String> {
        if routine {
            return Some("a routine".into());
        }
        let started = crate::started::of(self, e)?;
        if started.by == StartedBy::Conversation {
            let up = self.kernel.execution(e.parent.as_deref()?).ok()??;
            let place = self.runner.target_of(&up.session_id)?;
            return Some(format!("asked in {}", bound_name(self, &place)?));
        }
        Some(started.words())
    }
}

/// What `g` is, without what only its kind knows.
fn row(g: &SpendGroup, deck: FleetDeck, state: FleetState, line: String) -> FleetRow {
    let (mut tokens_in, mut cached, mut tokens_out) = (0, 0, 0);
    for u in g.flows.iter().map(|f| &f.usage) {
        cached += u.cache_read_input_tokens;
        tokens_in += u.input_tokens + u.cache_read_input_tokens + u.cache_creation_input_tokens;
        tokens_out += u.output_tokens;
    }
    FleetRow {
        key: g.key.clone(),
        part: g.part.clone().unwrap_or_default(),
        deck,
        state,
        name: g.label.clone(),
        line,
        open: g.open.clone().filter(|_| deck != FleetDeck::Before),
        turns: g.turns,
        tools: g.tools.unwrap_or(0),
        tokens_in,
        cached,
        tokens_out,
        usd: g.usd,
        limit_usd: None,
        left_usd: None,
        at_ms: g.last_ms.unwrap_or(0),
        hands: Vec::new(),
        asks: Vec::new(),
    }
}

/// The ship is her ports together.
fn join(ship: &mut SpendGroup, port: &SpendGroup) {
    ship.usd = micros(ship.usd + port.usd);
    ship.turns += port.turns;
    ship.tools = Some(ship.tools.unwrap_or(0) + port.tools.unwrap_or(0));
    ship.last_ms = ship.last_ms.max(port.last_ms);
    ship.flows.extend(port.flows.iter().cloned());
}

/// Whether it had ended `at` then, or has by now.
fn ended(e: &Execution, at: Option<u64>) -> bool {
    e.state.is_terminal() && at.is_none_or(|at| e.updated_at_ms <= at)
}

fn stands(e: &Execution, at: Option<u64>) -> FleetState {
    match e.state {
        ExecState::Complete if ended(e, at) => FleetState::Reported,
        ExecState::Cancelled if ended(e, at) => FleetState::Stopped,
        _ if ended(e, at) => FleetState::Failed,
        _ if at.is_some() => FleetState::Out,
        ExecState::Running => FleetState::Working,
        _ => FleetState::Waiting,
    }
}

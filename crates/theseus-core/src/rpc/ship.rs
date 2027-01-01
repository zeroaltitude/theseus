//! `ship.deck` (344): the benches, the boats and their people for the Ship. Who belongs where is `part.rs`'s rule. It reads
//! the newest booked turns back from the ledger's end, and the tasks by their index: never the whole ledger.

use std::collections::HashSet;
use std::sync::Arc;

use serde_json::Value;
use theseus_kernel::ExecState;
use theseus_protocol::fleet::{FleetAtWork, FleetNowParams, FleetNowResult, FleetTurn};
use theseus_protocol::ship::{DeckBoat, DeckSail, DeckTurn, ShipDeckParams, ShipDeckResult};
use theseus_protocol::work::card::StartedBy;
use theseus_protocol::{
    error_code, method, now_unix_ms, sent_back, LedgerEntry, LedgerTailParams, Level, SessionKind,
    SessionListParams,
};

use super::boats::Boat;
use super::server::{or_empty, parse, reply, Conn, RpcFailure};
use super::Core;
use crate::node::Node;
use crate::part::{Belongs, Sorter};

/// What `rpc_ship` answers.
pub(super) const OWN: [&str; 3] = [method::SHIP_DECK, method::FLEET_NOW, method::LOG_READ];
/// What is drawn at most (design 340): her benches, the boats, and the benches of each.
const BENCHES: usize = 40;
const BOATS: usize = 20;
const BOAT_BENCHES: usize = 12;
/// The boats further out, of which only a sail is seen.
const SAILS: usize = 400;
/// How much of a turn's last words a row shows.
const SAID: usize = 200;
/// The kinds of row that book a turn.
pub(super) const BOOKED: [&str; 2] = ["turn.ended", "turn.failed"];
/// The turns read back at a time, and how many times: a stretch of work longer than this hides her older turns.
pub(super) const PAGE: usize = 300;
pub(super) const PAGES: usize = 20;

fn sail_of(b: Boat) -> DeckSail {
    let last = b.hands.into_iter().max_by_key(|e| e.updated_at_ms);
    let run = b.own.or(last);
    let why = run.as_ref().and_then(|e| e.ended_reason.as_deref());
    DeckSail {
        sent_back: !b.out && sent_back(why),
        state: run.map_or(String::new(), |e| e.state.as_str().into()),
        session_id: b.session,
        title: b.name,
        out: b.out,
        at_ms: b.at_ms,
    }
}

pub(super) fn turn_of(r: LedgerEntry, place: Option<String>) -> Option<DeckTurn> {
    let d = r.data;
    let n = |k: &str| d[k].as_u64().unwrap_or(0);
    Some(DeckTurn {
        turn_id: r.turn_id?,
        session_id: r.session_id?,
        position: r.position,
        place,
        at_ms: r.at_unix_ms,
        ms: n("elapsed_ms"),
        usd: d["cost_usd"].as_f64().unwrap_or(0.0),
        loops: n("loops"),
        calls: n("tool_calls"),
        model: d["model"].as_str().map(str::to_string),
        failed: r.kind == "turn.failed",
    })
}

impl Core {
    /// Her places are his private ones too, so only his own surfaces read it, as `place.list` leaves them out.
    pub(super) async fn rpc_ship(
        self: Arc<Self>,
        name: &str,
        params: Value,
        conn: Conn<'_>,
    ) -> Result<Value, RpcFailure> {
        if !conn.surface.reads_private() {
            let why = "the Ship is read from your own terminal or the web UI";
            return Err(RpcFailure::new(error_code::REFUSED, why));
        }
        if name == method::FLEET_NOW {
            self.push.ensure(&self).await?;
            let p: FleetNowParams = parse(or_empty(params))?;
            return reply(super::import::blocking(move || Ok(self.fleet_now(&p))).await??);
        }
        if name == method::LOG_READ {
            let p = parse(params)?;
            return reply(super::import::blocking(move || Ok(self.log_read(&p))).await??);
        }
        let p: ShipDeckParams = parse(params)?;
        let read = super::import::blocking(move || Ok(self.ship_deck(&p)));
        reply(read.await??)
    }

    pub(super) fn ship_deck(&self, p: &ShipDeckParams) -> Result<ShipDeckResult, RpcFailure> {
        let now = p.at_ms.unwrap_or_else(now_unix_ms);
        let mut sorter = Sorter::new(self);
        let mut out = ShipDeckResult::default();
        self.benches(&mut sorter, now, &mut out)?;
        self.boats(&mut sorter, p.at_ms, &mut out)?;
        for b in &out.boats {
            let (rows, _) =
                self.newest_rows(&BOOKED, Some(&b.session_id), None, BOAT_BENCHES, now)?;
            let its = rows.into_iter().filter_map(|r| turn_of(r, None));
            out.turns.extend(its);
        }
        for e in self.kernel.open_executions()? {
            // What runs now says nothing of an older deck.
            if p.at_ms.is_none() && matches!(e.state, ExecState::Running | ExecState::Queued) {
                let (key, name) = self.works_for(&mut sorter, &e.session_id, now)?;
                if let Some(at) = key.strip_prefix("place:") {
                    out.places.insert(at.into(), name);
                }
                out.now.insert(e.session_id, key);
            }
        }
        let hers = out.now.iter().filter(|(_, k)| k.starts_with("place:"));
        let mut ids: Vec<String> = hers.map(|(s, _)| s.clone()).collect();
        ids.extend(out.turns.iter().map(|t| t.session_id.clone()));
        ids.extend(out.boats.iter().map(|b| b.session_id.clone()));
        ids.sort();
        ids.dedup();
        let ids = Some(ids);
        let asked = SessionListParams {
            ids,
            ..Default::default()
        };
        out.sessions = self.session_list_of(asked)?.sessions;
        Ok(out)
    }

    /// Who is at work, from what the board keeps in memory, and what each of `p.of` was for. Nothing at rest is read.
    pub(super) fn fleet_now(&self, p: &FleetNowParams) -> Result<FleetNowResult, RpcFailure> {
        let mut sorter = Sorter::new(self);
        let mut out = FleetNowResult::default();
        let mut runs = HashSet::new();
        for v in self.push.snapshot(0).1 {
            // A talk that waits for its task is not one he talks in now.
            let talks = matches!(v.state.as_str(), "running" | "queued");
            if v.attention.level != Level::Working || !(talks || v.kind == SessionKind::Task) {
                continue;
            }
            if talks {
                runs.insert(v.session_id.clone());
            }
            let (key, name) = self.works_for(&mut sorter, &v.session_id, now_unix_ms())?;
            let since_ms = v.attention.since_ms;
            match out.at_work.iter_mut().find(|w| w.key == key) {
                Some(w) => w.since_ms = w.since_ms.min(since_ms),
                None => out.at_work.push(FleetAtWork {
                    open: key.strip_prefix("work:").unwrap_or(&v.session_id).into(),
                    key,
                    name,
                    since_ms,
                }),
            }
        }
        for (s, turn) in &p.of {
            // With no turn asked for, its last one says where it is: to look for where it was opened reads its whole talk.
            let last = || self.record(Some(s)).ok().flatten()?.last_turn_id;
            let turn = turn.clone().or_else(last);
            out.names.push(sorter.of(s, turn.as_deref()));
        }
        if let Some(n) = p.turns {
            out.turns = self.newest_turns(&mut sorter, n.min(BENCHES), &runs)?;
        }
        Ok(out)
    }

    /// The newest `n` turns, whoever's they are: `runs` are the sessions whose turn goes on.
    fn newest_turns(
        &self,
        sorter: &mut Sorter<'_>,
        n: usize,
        runs: &HashSet<String>,
    ) -> Result<Vec<FleetTurn>, RpcFailure> {
        let kinds = [BOOKED[0], BOOKED[1], "turn.started"];
        let (rows, _) = self.newest_rows(&kinds, None, None, 3 * n, now_unix_ms())?;
        let (mut seen, mut talks, mut out) = (HashSet::new(), HashSet::new(), Vec::new());
        for r in rows.into_iter().rev() {
            let goes_on = r.kind == "turn.started";
            let Some(turn) = turn_of(r, None) else {
                continue;
            };
            // The start of a turn whose end was read, or of one that a stop of the daemon cut off: only the newest of a
            // session that runs goes on.
            let newest = talks.insert(turn.session_id.clone()) && runs.contains(&turn.session_id);
            if !seen.insert(turn.turn_id.clone()) || goes_on && !newest {
                continue;
            }
            let (key, name) = sorter.of(&turn.session_id, Some(&turn.turn_id));
            let reply =
                crate::exchange::exchange(&self.store, &turn.turn_id)?.and_then(|x| x.reply);
            let text = self
                .words_at(reply.as_deref())?
                .map_or(String::new(), |(.., text)| text);
            let said = crate::scrub::safe::first_line(&text, SAID, SAID).0;
            out.push(FleetTurn {
                what: self.what_is(&key)?.into(),
                key,
                name,
                said: Some(said.to_string()).filter(|s| !s.is_empty()),
                runs: goes_on,
                turn,
            });
            if out.len() == n {
                break;
            }
        }
        Ok(out)
    }

    /// The node `id` with where it stands and its words, masked before anybody cuts them.
    pub(super) fn words_at(&self, id: Option<&str>) -> anyhow::Result<Option<(u64, Node, String)>> {
        let read = id.map_or(Ok(None), |id| self.store.get_node(id))?;
        Ok(read.map(|(at, node)| {
            let text = crate::ladder::did::words(&node).unwrap_or_default();
            (at, node, self.exits.text(&text).0.into_owned())
        }))
    }

    /// The small word for what `key` names.
    pub(super) fn what_is(&self, key: &str) -> Result<&'static str, RpcFailure> {
        let Some(its) = key.strip_prefix("work:") else {
            return Ok("place");
        };
        if crate::routine::spec_of(&self.store, its).is_some() {
            return Ok("routine");
        }
        // A run of his task, or a look into it, is opened in Theseus's name too, and hangs under that task.
        let by = (self.run_of(Some(its))?).and_then(|e| crate::started::of(self, &e));
        let record = crate::task_graph::get(&self.store, &crate::task_graph::of_session(its))?;
        let given = record.is_some_and(|t| t.parent.is_some());
        let own = by.is_some_and(|s| s.by == StartedBy::Theseus) && !given || its == "self-before";
        Ok(if own { "own" } else { "task" })
    }

    /// What a session at work works for: its running turn's own place, which need not be where the session was opened.
    fn works_for(
        &self,
        sorter: &mut Sorter<'_>,
        session: &str,
        now: u64,
    ) -> Result<Belongs, RpcFailure> {
        let (rows, _) = self.newest_rows(&["turn.started"], Some(session), None, 1, now)?;
        let turn = rows.first().and_then(|r| r.turn_id.as_deref());
        let of = sorter.of(session, turn);
        Ok(match of.0 == "place:before" {
            true => sorter.of(session, None),
            false => of,
        })
    }

    /// The newest `n` rows of `kinds` before `before` by `now`, the oldest first, and where the next page ends.
    pub(super) fn newest_rows(
        &self,
        kinds: &[&str],
        session: Option<&str>,
        before: Option<u64>,
        n: usize,
        now: u64,
    ) -> Result<(Vec<LedgerEntry>, Option<u64>), RpcFailure> {
        let mut got = self.ledger_tail(LedgerTailParams {
            n: Some(n),
            kinds: kinds.iter().map(|k| k.to_string()).collect(),
            session_id: session.map(str::to_string),
            before: Some(before.unwrap_or(u64::MAX)),
            until_ms: Some(now),
            ..Default::default()
        })?;
        got.rows.retain(|r| r.at_unix_ms <= now);
        Ok((got.rows, got.older))
    }

    /// The newest turns that were said in a place, whoever's work stands between them.
    fn benches(
        &self,
        sorter: &mut Sorter<'_>,
        now: u64,
        out: &mut ShipDeckResult,
    ) -> Result<(), RpcFailure> {
        let mut before = None;
        for _ in 0..PAGES {
            let (rows, older) = self.newest_rows(&BOOKED, None, before, PAGE, now)?;
            for r in rows.into_iter().rev() {
                let Some(s) = &r.session_id else { continue };
                let (key, name) = sorter.of(s, r.turn_id.as_deref());
                if let Some(at) = key.strip_prefix("place:") {
                    out.turns.extend(turn_of(r, Some(at.into())));
                    out.places.insert(at.into(), name);
                    if out.turns.len() == BENCHES {
                        break;
                    }
                }
            }
            before = older;
            if before.is_none() || out.turns.len() == BENCHES {
                break;
            }
        }
        out.turns.reverse();
        Ok(())
    }

    /// The boats out and back, as Fleet has them, and who helps whom.
    fn boats(
        &self,
        sorter: &mut Sorter<'_>,
        at: Option<u64>,
        out: &mut ShipDeckResult,
    ) -> Result<(), RpcFailure> {
        let now = at.unwrap_or_else(now_unix_ms);
        let mut all = self.boats_at(sorter, at)?;
        for b in &all {
            let hands = b.hands.iter().map(|e| e.session_id.clone());
            out.hands.extend(hands.map(|s| (s, b.session.clone())));
        }
        out.out = all.iter().filter(|b| b.out).count() as u32;
        out.back_day = all.iter().filter(|b| b.back(now, 1)).count() as u32;
        out.back_week = all.iter().filter(|b| b.back(now, 7)).count() as u32;
        all.retain(|b| b.out || b.back(now, 7));
        // Where more are out than the chart holds, those that ask him come first.
        let asks = self.sessions_that_need_him()?;
        let asks: HashSet<String> = asks.into_iter().map(|s| s.session_id).collect();
        let rank = |b: &Boat| (b.out, b.out && asks.contains(&b.session), b.at_ms);
        all.sort_by(|a, b| (rank(b), &a.session).cmp(&(rank(a), &b.session)));
        let far = all.split_off(all.len().min(BOATS));
        out.far = far.into_iter().take(SAILS).map(sail_of).collect();
        for b in all {
            let why = b.own.as_ref().and_then(|e| e.ended_reason.as_deref());
            out.boats.push(DeckBoat {
                project: self.project_over(&b.session)?,
                sent_back: !b.out && sent_back(why),
                session_id: b.session,
                out: b.out,
                at_ms: b.at_ms,
            });
        }
        Ok(())
    }
}

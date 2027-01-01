//! `ship.deck` (344): the benches, the boats and their people for the Ship. Who belongs where is `part.rs`'s rule. It reads
//! the newest booked turns back from the ledger's end, and the tasks by their index: never the whole ledger.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use serde_json::Value;
use theseus_kernel::ExecState;
use theseus_protocol::ship::{DeckBoat, DeckTurn, ShipDeckParams, ShipDeckResult};
use theseus_protocol::{error_code, now_unix_ms, LedgerEntry, LedgerTailParams, SessionListParams};

use super::server::{parse, reply, Conn, RpcFailure};
use super::Core;
use crate::part::{Belongs, Sorter};

/// What is drawn at most (design 340): her benches, the boats, and the benches of each.
const BENCHES: usize = 40;
const BOATS: usize = 20;
const BOAT_BENCHES: usize = 12;
/// The kinds of row that book a turn.
const BOOKED: [&str; 2] = ["turn.ended", "turn.failed"];
/// The turns read back at a time, and how many times: a stretch of work longer than this hides her older turns.
const PAGE: usize = 300;
const PAGES: usize = 20;
const DAY_MS: u64 = 24 * 60 * 60 * 1000;

fn turn_of(r: LedgerEntry, place: Option<String>) -> Option<DeckTurn> {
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
        params: Value,
        conn: Conn<'_>,
    ) -> Result<Value, RpcFailure> {
        if !conn.surface.reads_private() {
            let why = "the Ship is read from your own terminal or the web UI";
            return Err(RpcFailure::new(error_code::REFUSED, why));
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
        self.boats(&mut sorter, now, &mut out)?;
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
    fn newest_rows(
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

    /// The tasks that nobody's task holds, and a routine while a run of it goes; what helps one of them is its hand.
    fn boats(
        &self,
        sorter: &mut Sorter<'_>,
        now: u64,
        out: &mut ShipDeckResult,
    ) -> Result<(), RpcFailure> {
        let mut own = HashMap::new();
        let mut hands: BTreeMap<String, DeckBoat> = BTreeMap::new();
        for e in self.kernel.tasks(None)? {
            let goes = !e.state.is_terminal() || e.updated_at_ms > now;
            let (key, _) = sorter.of(&e.session_id, None);
            let Some(top) = key
                .strip_prefix("work:ses_")
                .filter(|_| e.created_at_ms <= now)
            else {
                continue;
            };
            let boat = DeckBoat {
                session_id: format!("ses_{top}"),
                out: goes,
                at_ms: if goes {
                    now.min(e.updated_at_ms)
                } else {
                    e.updated_at_ms
                },
                project: None,
            };
            if boat.session_id == e.session_id {
                own.insert(e.session_id, boat);
                continue;
            }
            out.hands.insert(e.session_id, boat.session_id.clone());
            let of = hands.entry(boat.session_id.clone()).or_insert(boat.clone());
            (of.out, of.at_ms) = (of.out || goes, of.at_ms.max(boat.at_ms));
        }
        // A routine has no task of its own: its runs say whether it is out.
        for (id, boat) in hands {
            own.entry(id).or_insert(boat);
        }
        let back = |b: &DeckBoat, days: u64| !b.out && b.at_ms + days * DAY_MS >= now;
        let mut all: Vec<DeckBoat> = own.into_values().collect();
        all.retain(|b| b.out || back(b, 7));
        // Where more are out than the chart holds, those that ask him come first.
        let asks = self.sessions_that_need_him()?;
        let asks: HashSet<String> = asks.into_iter().map(|s| s.session_id).collect();
        let rank = |b: &DeckBoat| (b.out, b.out && asks.contains(&b.session_id), b.at_ms);
        all.sort_by(|a, b| (rank(b), &a.session_id).cmp(&(rank(a), &b.session_id)));
        out.out = all.iter().filter(|b| b.out).count() as u32;
        out.back_day = all.iter().filter(|b| back(b, 1)).count() as u32;
        out.back_week = all.iter().filter(|b| back(b, 7)).count() as u32;
        all.truncate(BOATS);
        for b in &mut all {
            b.project = self.project_over(&b.session_id)?;
        }
        out.boats = all;
        Ok(())
    }

    /// The project the work's record hangs under, read by its parents alone.
    pub(super) fn project_over(&self, session: &str) -> anyhow::Result<Option<String>> {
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
}

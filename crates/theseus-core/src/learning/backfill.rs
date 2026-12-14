//! Backfill (M5 25d; design §2.9): a pack's judged points rebuilt from the
//! recorded history since a date, and judged in shadow, so the first holdout
//! exists on day one.
//!
//! - **The owner's press, each run** (issue 125; it was a standing setting,
//!   `[judge] backfill_consent`, now retired). A backfill sends the owner's
//!   history to Jev, so every run is his own act: `theseus judge backfill`
//!   from his own terminal or the web UI ([`Core::history_press`]: an
//!   agent's or a job's process, and a channel, are refused), or his press
//!   of Approve on the card `judge_backfill` makes in his own conversation
//!   (`backfill_tool.rs`), which runs exactly what the card listed, once.
//!   Each run's `judge.backfill` row records how it was pressed (`consent`:
//!   `terminal` or the call's id) and who pressed it.
//! - **The events** are the points the live pack would have judged: for
//!   `loop.v1`, each turn the baseline ended with no tool calls (its
//!   `turn.ended` row), in the pack's shadow sample. Each input is rebuilt
//!   with the live point's own input function at the event's time as `now`
//!   (`rebuild`); a pack whose input the store can't rebuild is refused with
//!   the reason.
//! - **Judged in shadow**, with the live point's context fields (session,
//!   execution, turn, the baseline's decision, the class), so 25c's system
//!   labels reach them, plus `purpose: backfill`, the run, and
//!   `event_at_ms`, which the report's holdout split reads as the
//!   judgment's time. Each is keyed by its event (the pack, session, and
//!   turn hashed), so an event that version judged (live, or by an earlier
//!   backfill) is skipped, and a second run writes nothing.
//! - **Spend** is a replay's: its estimate is checked first against
//!   `[judge] replay_limit_usd`, and refused with the numbers.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use anyhow::{bail, Context as _};
use serde_json::json;
use theseus_judge::price::{micros_to_usd, usd_to_micros};
use theseus_judge::{Ask, Input, Judgment, Mode, Pack};
use theseus_protocol::judge_runs::{JudgeBackfillParams, JudgeBackfillResult, ReplayLeftOut};
use theseus_store::NewRecord;

use super::audit::pack_named;
use super::read_scope;
use super::rebuild::{loop_input, unrebuildable, TurnEnd};
use super::replay::Caller;
use crate::fact;
use crate::node::Node;
use crate::rpc::Core;

/// An event's judgment id: the pack and the event hashed, so a backfill of
/// the same event is the same judgment.
pub fn event_id(pack: &str, session: &str, turn: &str) -> String {
    use sha2::Digest;
    let mut h = sha2::Sha256::new();
    for part in [pack, "backfill", session, turn] {
        h.update(part.as_bytes());
        h.update([0]);
    }
    let d = h.finalize();
    let hex: String = d[..16].iter().map(|b| format!("{b:02x}")).collect();
    format!("jdg_{hex}")
}

/// Whether `pack` can be backfilled: its input can be rebuilt from the record, and it is not a content pack
/// (a content state is one item's, and no event of the record is its point).
pub fn backfillable(pack: &Pack) -> anyhow::Result<()> {
    if let Some(why) = unrebuildable(pack.builder) {
        bail!("{} can't be backfilled: {why}", pack.name());
    }
    if pack.builder == theseus_judge::pack::Builder::Content {
        bail!(
            "{} can't be backfilled: a content state is one item's, kept in the judgment's \
             blob, and no event of the record is its point",
            pack.name()
        );
    }
    Ok(())
}

/// The local midnight that begins `date` (`2026-10-01`).
pub fn day_start(date: &str) -> anyhow::Result<u64> {
    let bad = || anyhow::anyhow!("--since is a local day such as 2026-10-01, not {date:?}");
    let mut it = date.trim().splitn(3, '-');
    let (y, m, d) = (
        it.next()
            .and_then(|x| x.parse::<i64>().ok())
            .ok_or_else(bad)?,
        it.next()
            .and_then(|x| x.parse::<i64>().ok())
            .ok_or_else(bad)?,
        it.next()
            .and_then(|x| x.parse::<i64>().ok())
            .ok_or_else(bad)?,
    );
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) || y < 1970 {
        return Err(bad());
    }
    let days = crate::wake::days_from_civil(y, m as u32, d as u32);
    let utc = (days * 86_400_000) as u64;
    let offset = crate::wake::local(utc).offset_secs * 1000;
    Ok((utc as i64 - offset).max(0) as u64)
}

/// How a run over recorded history was pressed (issue 125): `consent` is what its row records, `terminal` for the
/// owner's own terminal or web UI, else the call whose card he pressed; with the card's event keys and its end,
/// the run judges exactly those and no event after it.
pub(crate) struct Pressed<'a> {
    pub consent: String,
    pub who: &'a str,
    pub via: &'a str,
    pub only: Option<&'a BTreeSet<String>>,
    pub until_ms: Option<u64>,
}

/// What a backfill would send ([`Core::backfill_plan`]): the events' keys, and the numbers a card says.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Planned {
    /// The keys of the events that would be judged, in the run's order.
    pub keys: Vec<String>,
    /// Every event since the day, up to `until_ms`.
    pub events: u32,
    /// Of those, already judged by this version.
    pub already: u32,
    /// Of those, whose state cannot be rebuilt.
    pub left_out: u32,
    /// The sessions the judged events are in.
    pub sessions: u32,
    /// The states' bytes, as Jev would read them.
    pub bytes: u64,
    pub estimate_micros: u64,
    pub limit_micros: u64,
    pub until_ms: u64,
}

impl<'a> Pressed<'a> {
    pub(crate) fn terminal(who: &'a str, via: &'a str) -> Self {
        Self {
            consent: "terminal".into(),
            who,
            via,
            only: None,
            until_ms: None,
        }
    }
}

impl Core {
    /// The owner's own press for a run that sends his recorded history to Jev (issue 125): his own terminal, the
    /// web UI or a DM with him (`places::owner_in_person_of`); an agent's or a job's process, and a channel, are
    /// refused and the refusal is recorded as `judge_act`'s are. It replaced `[judge] backfill_consent`, a
    /// standing setting: the run is something done, each time, by him.
    pub(crate) fn history_press(
        &self,
        who: &crate::approval::Answerer,
        method: &'static str,
        what: &str,
    ) -> anyhow::Result<()> {
        let verdict = crate::places::owner_in_person_of(
            who,
            &self.runner.place_rule,
            &self.cfg,
            "a run that sends your recorded history to Jev is your own press, each time",
            "a run over your recorded history is started",
        );
        let Err(why) = verdict else {
            return Ok(());
        };
        let r = crate::approval::Refusal {
            who: who.who(),
            via: who.via(),
            why: format!("{why}. Nothing was sent"),
        };
        self.refused(crate::rpc::Act::JudgeRun { method, what }, who, &r)?;
        Err(r.into())
    }

    /// `judge.backfill`: the owner's run, from a private place
    /// (`judge_act(Act::JudgeRun)`), on his own press (`history_press`), on a thread
    /// of its own at low priority.
    pub async fn judge_backfill(
        self: &Arc<Self>,
        p: JudgeBackfillParams,
        who: impl Into<crate::approval::Answerer>,
    ) -> anyhow::Result<JudgeBackfillResult> {
        let who = who.into();
        if !self.cfg.judge.enabled {
            bail!("the judge is off ([judge] enabled = false): nothing is backfilled");
        }
        let pack = pack_named(&p.pack)?;
        let since = day_start(&p.since)?;
        let what = format!("backfill of {} since {}", pack.name(), p.since.trim());
        self.judge_act(
            &who,
            crate::rpc::Act::JudgeRun {
                method: theseus_protocol::method::JUDGE_BACKFILL,
                what: &what,
            },
        )?;
        self.history_press(&who, theseus_protocol::method::JUDGE_BACKFILL, &what)?;
        backfillable(&pack)?;
        let core = Arc::downgrade(self);
        let rt = tokio::runtime::Handle::current();
        let (who_s, via) = (who.who(), who.via());
        let rx = super::tender::on_low_thread(move || match core.upgrade() {
            Some(c) => c.backfill_run(&rt, &pack, since, &Pressed::terminal(&who_s, &via)),
            None => Err(anyhow::anyhow!(
                "the daemon stopped before the backfill ran"
            )),
        })?;
        rx.await.context("the backfill's thread ended")?.1
    }

    /// The events `pack`'s live point would have judged since `since_ms`:
    /// `loop.v1`'s turns the baseline ended with no tool calls, in its shadow
    /// sample.
    pub(crate) fn backfill_events(
        &self,
        pack: &Pack,
        since_ms: u64,
    ) -> anyhow::Result<Vec<TurnEnd>> {
        let share = self.cfg.judge.sample_of(&pack.name(), pack.sample);
        Ok(self
            .turn_ends(None, since_ms)?
            .into_iter()
            .filter(|e| e.stop_reason == "no_tool_calls")
            .filter(|e| crate::judge::sampled(&e.turn_id, share))
            .collect())
    }

    /// Each event's state, built as the live point builds it, from the
    /// session's nodes at the event's time.
    pub(crate) fn backfill_state(
        &self,
        pack: &Pack,
        e: &TurnEnd,
        nodes: &[Node],
    ) -> Result<theseus_judge::Prepared, String> {
        let input = Input::Loop(loop_input(nodes, e, self.is_task_session(&e.session_id)));
        theseus_judge::prepare(pack, &input, &self.runner.judge.scrub()).map_err(|x| x.to_string())
    }

    /// What a backfill of `pack` since `since_ms` up to `until_ms` would send, sending and keeping nothing: the
    /// card's numbers (issue 125). The events are the run's own ([`Self::backfill_events`], less those that
    /// version judged); `bytes` are their states as prepared (scrubbed, as Jev would read them); the estimate is
    /// the run's own check against `[judge] replay_limit_usd`.
    pub(crate) fn backfill_plan(
        &self,
        pack: &Arc<Pack>,
        since_ms: u64,
        until_ms: u64,
    ) -> anyhow::Result<Planned> {
        let events: Vec<TurnEnd> = self
            .backfill_events(pack, since_ms)?
            .into_iter()
            .filter(|e| e.at_ms <= until_ms)
            .collect();
        let mut scope = read_scope(&self.store, &pack.id)?;
        let live: BTreeSet<String> = scope
            .judgments
            .remove(&pack.name())
            .unwrap_or_default()
            .into_iter()
            .filter(|s| s.context("purpose") != Some("backfill"))
            .filter_map(|s| s.context("turn").map(str::to_string))
            .collect();
        let mut plan = Planned {
            events: events.len() as u32,
            until_ms,
            limit_micros: usd_to_micros(self.cfg.judge.replay_limit_usd),
            ..Default::default()
        };
        let mut nodes: HashMap<String, Vec<Node>> = HashMap::new();
        let mut sessions = BTreeSet::new();
        let mut asks: Vec<Ask> = Vec::new();
        for e in &events {
            let key = event_id(&pack.name(), &e.session_id, &e.turn_id);
            if live.contains(&e.turn_id) || self.store.ledger_by_key(&key)?.is_some() {
                plan.already += 1;
                continue;
            }
            let ns = nodes.entry(e.session_id.clone()).or_insert_with(|| {
                self.store
                    .session_nodes(&e.session_id)
                    .map(|v| v.into_iter().map(|(_, n)| n).collect())
                    .unwrap_or_default()
            });
            let Ok(prepared) = self.backfill_state(pack, e, ns) else {
                plan.left_out += 1;
                continue;
            };
            plan.bytes += prepared.state.json.len() as u64;
            sessions.insert(e.session_id.clone());
            let context =
                json!({"session": e.session_id, "turn": e.turn_id, "purpose": "backfill"});
            let mut ask = Ask::new(pack.clone(), &prepared, Mode::Shadow, context);
            ask.id = Some(key.clone());
            asks.push(ask);
            plan.keys.push(key);
        }
        plan.sessions = sessions.len() as u32;
        if !asks.is_empty() {
            let rt = tokio::runtime::Handle::try_current()
                .context("no runtime to price the backfill on")?;
            let built = self.runner.judge.jev()?;
            let caller = Caller::new(&rt, built, plan.limit_micros).with_ceiling(&self.runner);
            plan.estimate_micros = caller.estimate(asks.iter())?;
        }
        Ok(plan)
    }

    /// The events a pressed run judges: the run's own since `since_ms`, none after the press's end (now, from a
    /// terminal), and only the card's keys when the press was a card's. With the end it ran to.
    fn pressed_events(
        &self,
        pack: &Arc<Pack>,
        since_ms: u64,
        pressed: &Pressed<'_>,
    ) -> anyhow::Result<(u64, Vec<TurnEnd>)> {
        let until_ms = pressed
            .until_ms
            .unwrap_or_else(theseus_protocol::now_unix_ms);
        let events = self
            .backfill_events(pack, since_ms)?
            .into_iter()
            .filter(|e| e.at_ms <= until_ms)
            .filter(|e| {
                pressed
                    .only
                    .is_none_or(|k| k.contains(&event_id(&pack.name(), &e.session_id, &e.turn_id)))
            })
            .collect();
        Ok((until_ms, events))
    }

    pub(crate) fn backfill_run(
        &self,
        rt: &tokio::runtime::Handle,
        pack: &Arc<Pack>,
        since_ms: u64,
        pressed: &Pressed<'_>,
    ) -> anyhow::Result<JudgeBackfillResult> {
        let _rt = rt.enter();
        let id = crate::new_id("bkf");
        let (until_ms, events) = self.pressed_events(pack, since_ms, pressed)?;
        // What that version judged: live ones by their turn, backfilled ones
        // by their key.
        let mut scope = read_scope(&self.store, &pack.id)?;
        let live: BTreeSet<String> = scope
            .judgments
            .remove(&pack.name())
            .unwrap_or_default()
            .into_iter()
            .filter(|s| s.context("purpose") != Some("backfill"))
            .filter_map(|s| s.context("turn").map(str::to_string))
            .collect();
        let mut r = JudgeBackfillResult {
            id: id.clone(),
            pack: pack.name(),
            since_ms,
            until_ms,
            consent: pressed.consent.clone(),
            events: events.len() as u32,
            limit_usd: self.cfg.judge.replay_limit_usd,
            ..Default::default()
        };
        let mut nodes: HashMap<String, Vec<Node>> = HashMap::new();
        let mut asks: Vec<Ask> = Vec::new();
        for e in &events {
            let key = event_id(&pack.name(), &e.session_id, &e.turn_id);
            if live.contains(&e.turn_id) || self.store.ledger_by_key(&key)?.is_some() {
                r.already += 1;
                continue;
            }
            let ns = nodes.entry(e.session_id.clone()).or_insert_with(|| {
                self.store
                    .session_nodes(&e.session_id)
                    .map(|v| v.into_iter().map(|(_, n)| n).collect())
                    .unwrap_or_default()
            });
            let prepared = match self.backfill_state(pack, e, ns) {
                Ok(p) => p,
                Err(reason) => {
                    r.left_out.push(ReplayLeftOut {
                        judgment: key,
                        reason,
                    });
                    continue;
                }
            };
            let blob = self.store.blobs().put(prepared.state.json.as_bytes())?;
            let task = self.is_task_session(&e.session_id);
            let context = json!({
                "session": e.session_id, "turn": e.turn_id, "loops": e.loops,
                "baseline": "until_no_tool_calls", "decision": e.stop_reason,
                "class": crate::judge::loop_end::class(task, e.tool_calls), "blob": blob,
                "on_path_ms": 0, "purpose": "backfill", "run": id, "event_at_ms": e.at_ms,
            });
            let mut ask = Ask::new(pack.clone(), &prepared, Mode::Shadow, context);
            ask.id = Some(key);
            asks.push(ask);
        }
        let built = self.runner.judge.jev()?;
        let mut caller = Caller::new(rt, built, usd_to_micros(self.cfg.judge.replay_limit_usd))
            .with_ceiling(&self.runner);
        let estimate = caller.estimate(asks.iter())?;
        r.estimate_usd = micros_to_usd(estimate);
        if estimate > caller.limit {
            self.outbox.notify_estimate_refused(
                "backfill",
                micros_to_usd(caller.limit),
                micros_to_usd(estimate),
            );
            bail!(
                "the backfill of {} over {} events would reserve {}, past [judge] \
                 replay_limit_usd ({}); nothing was sent",
                pack.name(),
                asks.len(),
                crate::narrative::dollars(estimate),
                crate::narrative::dollars(caller.limit)
            );
        }
        for ask in asks {
            let key = ask.id.clone().unwrap_or_default();
            match caller.ask(ask) {
                Some(j) if j.outcome == theseus_judge::Outcome::Answered => r.judged += 1,
                Some(_) => r.failed += 1,
                None => r.left_out.push(ReplayLeftOut {
                    judgment: key,
                    reason: caller.left_reason(),
                }),
            }
        }
        r.cost_usd = micros_to_usd(caller.spent);
        if !caller.called.is_empty() {
            self.write_backfill(pack, &r, &caller.called, pressed.who, pressed.via)?;
        }
        Ok(r)
    }

    /// The run's frame: each judgment's `judge.call` row, scoped
    /// `judge:<pack id>` where the report reads it, and the `judge.backfill`
    /// row.
    fn write_backfill(
        &self,
        pack: &Pack,
        r: &JudgeBackfillResult,
        called: &[Judgment],
        who: &str,
        via: &str,
    ) -> anyhow::Result<()> {
        let scope = crate::rpc::judge::scope_of(&pack.id);
        let mut records: Vec<NewRecord> = Vec::new();
        for j in called {
            let f = fact::judge::JudgeCall {
                judgment: j,
                budget: "backfill",
            };
            let session = j.context.get("session").and_then(|v| v.as_str());
            let mut rec = fact::row(&f, session, None)?;
            rec.key = Some(j.id.clone());
            records.push(rec.scoped(&scope));
        }
        let f = fact::judge_runs::JudgeBackfilled {
            result: r,
            who,
            via,
        };
        let mut rec = fact::row(&f, None, None)?;
        rec.key = Some(r.id.clone());
        records.push(rec.scoped(&scope));
        self.store.append(&records)?;
        self.rec(None).announce(&f);
        Ok(())
    }
}

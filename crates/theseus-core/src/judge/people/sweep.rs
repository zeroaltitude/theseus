//! The nightly sweep (theseus-j8qb; the owner's design for live people,
//! theseus-u5n8, step 3): what the live point's Jev gate (`people_seen.v1`)
//! let pass. At quiet time once a day, `[judge] learning_hour` local (a
//! missed day once, as soon as it may, never within 10 minutes of a start:
//! the learning tender's `due` and `tend`), one pass (`run.rs`: the
//! `[people] extract_profile` extraction, then `people.v1` on each kept
//! candidate) for each conversation, never a task's, that got human text
//! since the last sweep (the last day, the first time) that no extraction
//! read: the gate shut there, or no due point came. Proposals only, never
//! memberships, in every place; the extraction's
//! `people.extracted` row has the purpose `sweep`.
//!
//! - **What it reads.** The session's human-facing lines (`lines`) written
//!   in the window after its newest extraction (any purpose). The live
//!   mark (META `judge.people.<session>`) moves in the pass's frame to the
//!   newest human message read, never back, so the live point does not ask
//!   the gate about the same text again.
//! - **Under a daily cap**, `[people] sweep_usd_per_day` (2.0; 0 turns it
//!   off, as `[people] live = false` does): a session whose worst case (the
//!   extractor's at `extract::MAX_TOKENS`, and Jev's projection) would pass
//!   what is left of the local day under its stop (`[kernel]
//!   spend_limit_hard_multiple` times the cap) is not begun; at the cap itself,
//!   and at each multiple of it, the owner is told and it goes on. The day's
//!   account is the nightly sync's too (`money.rs`), written after each
//!   session; the day's ceiling holds each call too. Paced
//!   by the machine's quiet between sessions, and it stops when the daemon
//!   does. A session the live point is deciding is left to it.
//! - **Its row**, `people.swept` (due, swept, found, judged, spent, the cap,
//!   why it stopped), in one frame with its META mark (`people.sweep.last`:
//!   when, the local day, and that day's spend).

use crate::sweep_notice::SweepId;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use theseus_judge::price::Micros;
use theseus_kernel::{micros_to_usd, usd_to_micros};
use theseus_store::{kinds, NewRecord};
use tokio::time::Instant;

use super::backfill::jev_projected;
use super::live::MARK_PREFIX;
use super::run::{meta, Session};
use super::{fold, lines, Line, PACK, SCOPE};
use crate::judge::exchange_end::{is_human, Mark};
use crate::judge::spend;
use crate::learning::tender::{due, tend};
use crate::ledger::LedgerRow;
use crate::node::Node;
use crate::pace::pace;
use crate::rpc::Core;
use crate::session::SessionRecord;

/// The last run's META key.
pub const LAST_RUN: &str = "people.sweep.last";
/// The window of a first run: a day.
pub const FIRST_WINDOW_MS: u64 = 24 * 3_600_000;

/// The last run: when, its local day, and what that day's runs of the sweep
/// spent (the day's account, which the sync shares, is `money.rs`'s).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SweepMark {
    pub at_ms: u64,
    pub day: String,
    pub spent_usd: f64,
}

/// One session due.
pub(super) struct Due {
    pub(super) sid: String,
    pub(super) title: String,
    pub(super) lines: Vec<Line>,
    /// The live mark, moved to the newest human message read.
    pub(super) mark: Option<NewRecord>,
    pub(super) known: HashSet<String>,
}

/// What a run did.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Swept {
    pub due: u64,
    pub swept: u64,
    pub candidates: u64,
    pub judged: u64,
    pub spent: Micros,
    pub stopped: Option<String>,
    /// The sessions passed (the nightly sync's people step keeps the rest
    /// for its next run, theseus-pjmj7).
    pub done: Vec<String>,
}

impl Core {
    /// The sweep's tender, after serving: nothing when the cap is 0 or
    /// `[people] live` is off.
    pub fn people_sweep_after_serving(self: &Arc<Self>) {
        let cfg = &self.runner.cfg.people;
        if cfg.sweep_usd_per_day <= 0.0 || !cfg.live {
            return;
        }
        let core = Arc::downgrade(self);
        let started = Instant::now();
        tokio::spawn(async move {
            // A run that wrote no mark (a failed one) is not due again at once.
            let ran = Arc::new(AtomicU64::new(0));
            let (read, ran_at) = (core.clone(), ran.clone());
            let next = move || -> Option<(Duration, &'static str)> {
                let c = read.upgrade()?;
                let stored = theseus_store::blocking(|| c.store.get_meta::<SweepMark>(LAST_RUN))
                    .ok()
                    .flatten()
                    .map(|m| m.at_ms);
                let here = ran_at.load(Ordering::Relaxed);
                let last = stored.max((here > 0).then_some(here));
                let now = theseus_protocol::now_unix_ms();
                let (at, trigger) = due(now, c.runner.cfg.judge.learning_hour, last);
                Some((Duration::from_millis(at.saturating_sub(now)), trigger))
            };
            let run = move |trigger: &'static str| {
                let core = core.clone();
                ran.store(theseus_protocol::now_unix_ms(), Ordering::Relaxed);
                async move {
                    let Some(c) = core.upgrade() else { return };
                    match c.people_sweep(trigger).await {
                        Ok(s) => tracing::info!(
                            due = s.due,
                            swept = s.swept,
                            spent_usd = micros_to_usd(s.spent),
                            "people: the sweep ran"
                        ),
                        Err(e) => {
                            tracing::warn!(error = %format!("{e:#}"), "people: the sweep did not run");
                        }
                    }
                }
            };
            tend(started, next, run).await;
        });
    }

    /// One run of the sweep, `trigger` saying why (`nightly`, `missed`).
    pub async fn people_sweep(&self, trigger: &str) -> anyhow::Result<Swept> {
        let now = theseus_protocol::now_unix_ms();
        let today = spend::local_day(now);
        let last: Option<SweepMark> = theseus_store::blocking(|| self.store.get_meta(LAST_RUN))?;
        let from_ms = last
            .as_ref()
            .map_or(now.saturating_sub(FIRST_WINDOW_MS), |m| m.at_ms);
        let swept_before = last.filter(|m| m.day == today).map_or(0.0, |m| m.spent_usd);
        // The nightly sync's people step shares this day's money (theseus-pjmj7).
        let before = theseus_store::blocking(|| self.people_day(&today))?.used();
        // The merge of equal name keys needs no model, so it runs with the sweep
        // whatever the pack and the cap say (theseus-jrffh).
        if let Err(e) = theseus_store::blocking(|| self.people_same_merge()) {
            tracing::warn!(error = %format!("{e:#}"), "the merge of equal name keys failed");
        }
        let mut out = Swept::default();
        theseus_store::blocking(|| self.runner.judge.read_ladder());
        match self
            .runner
            .judge
            .pack_on(&self.runner.judge.placed(PACK, ""))
        {
            true => self.sweep_sessions(from_ms, now, &mut out).await?,
            false => out.stopped = Some(format!("{PACK} is off")),
        }
        let spent_usd = micros_to_usd(out.spent);
        let f = crate::fact::people::PeopleSwept {
            trigger,
            from_ms,
            due: out.due,
            swept: out.swept,
            candidates: out.candidates,
            judged: out.judged,
            spent_usd,
            cap_usd: self.runner.cfg.people.sweep_usd_per_day,
            spent_before_usd: micros_to_usd(before),
            stopped: out.stopped.as_deref(),
        };
        let mark = SweepMark {
            // Successful extractions have their own durable positions. Keep the
            // window open until every due session was actually reached.
            at_ms: if out.stopped.is_none() && out.done.len() as u64 == out.due {
                now
            } else {
                from_ms
            },
            day: today,
            spent_usd: swept_before + spent_usd,
        };
        self.people_write(&[crate::fact::row(&f, None, None)?, meta(LAST_RUN, &mark)?])
            .await?;
        self.rec(None).announce(&f);
        Ok(out)
    }

    /// The due sessions, each passed under the day's money.
    async fn sweep_sessions(&self, from_ms: u64, now: u64, out: &mut Swept) -> anyhow::Result<()> {
        let mut plan = theseus_store::blocking(|| self.sweep_plan(from_ms, now))?;
        plan.retain(|d| self.people_judged_in(&d.sid));
        // The tender has its own cadence and no client waiting on it, so it
        // takes no wall-clock deadline: that is the nightly sync's alone.
        self.pass_plan(plan, "sweep", None, out).await
    }

    /// Why no further session is begun, `left` of them waiting: the daemon is
    /// stopping, or `deadline` has passed.
    fn pass_ends(&self, deadline: Option<std::time::Instant>, left: u64) -> Option<String> {
        if self.outbox.stopping() {
            return Some(format!("the daemon is stopping, {left} conversations left"));
        }
        // `std`'s instant, not `tokio`'s `Instant` above: this is real wall
        // clock, which a test's paused timer must not move.
        deadline
            .is_some_and(|d| std::time::Instant::now() >= d)
            .then(|| format!("the run passed its wall-clock deadline, {left} conversations left"))
    }

    /// The due sessions, each passed under the day's money, in order: the
    /// sweep's (`purpose` `sweep`) and the nightly sync's. A session whose
    /// worst case would pass the day's stop is not begun, nor is any after it;
    /// nor is any once `deadline` has passed, which is how the nightly sync
    /// bounds this loop on wall time (theseus-ectzg).
    pub(super) async fn pass_plan(
        &self,
        plan: Vec<Due>,
        purpose: &str,
        deadline: Option<std::time::Instant>,
        out: &mut Swept,
    ) -> anyhow::Result<()> {
        out.due = plan.len() as u64;
        for (i, d) in plan.into_iter().enumerate() {
            let left = out.due - i as u64;
            if i > 0 {
                pace().await;
            }
            out.stopped = match self.pass_ends(deadline, left) {
                None => self.pass_one(d, purpose, (deadline, left), out).await?,
                why => why,
            };
            if out.stopped.is_some() {
                break;
            }
        }
        Ok(())
    }

    /// One session of the plan, alone on the day's account from the look at
    /// what is left to the write of what it cost. `Some` says why the run
    /// stops.
    async fn pass_one(
        &self,
        d: Due,
        purpose: &str,
        (deadline, left): (Option<std::time::Instant>, u64),
        out: &mut Swept,
    ) -> anyhow::Result<Option<String>> {
        let extractor = match self.people_extractor(d.lines.len() as u32).await {
            Ok(t) => t,
            Err(why) => return Ok(Some(why)),
        };
        let model = &extractor.0.model;
        let Some(price) = self.runner.catalog.get(model).cloned() else {
            return Ok(Some(format!("no price for {model}")));
        };
        let request = self.people_request(model, &d.title, &d.lines);
        let est = crate::compiler::estimate(&request, price.bytes_per_token, None).tokens;
        let worst = price.reserve_micros(super::extract::MAX_TOKENS, est) + jev_projected();
        let line = usd_to_micros(self.runner.cfg.people.sweep_usd_per_day);
        let mut money = self.people_money().await?;
        // The other job's session may have taken a while.
        if let Some(why) = self.pass_ends(deadline, left) {
            return Ok(Some(why));
        }
        let cap = self.runner.day_stop(line).saturating_sub(money.spent());
        if worst > cap {
            self.people_stopped(line, money.spent(), worst, left);
            return Ok(Some(format!(
                "at the day's cap: the next conversation's worst case ({}) would pass what is left \
                 ({}), {left} conversations left for tomorrow's",
                crate::narrative::dollars(worst),
                crate::narrative::dollars(cap),
            )));
        }
        let deciding = &self.runner.judge.people.deciding;
        if !deciding.lock().unwrap().insert(d.sid.clone()) {
            return Ok(None);
        }
        let pass = match money.hold(worst).await {
            Ok(()) => {
                let session = Session {
                    sid: &d.sid,
                    title: &d.title,
                    lines: d.lines,
                    purpose,
                    mark: d.mark,
                    known: d.known,
                };
                let pass = self.propose_people_on(session, extractor, Some(cap)).await;
                let spent = pass.as_ref().map_or_else(|e| e.spent, |p| p.spent);
                money.settle(spent).await;
                out.spent += spent;
                self.runner
                    .sweep_heads_up(SweepId::People, line, money.spent(), 0);
                pass
            }
            Err(e) => Err(format!("the day's money was not written: {e:#}").into()),
        };
        deciding.lock().unwrap().remove(&d.sid);
        let p = match pass {
            Ok(p) => p,
            Err(why) => return Ok(Some(format!("{why}, {left} conversations left"))),
        };
        out.swept += 1;
        out.candidates += p.candidates;
        out.judged += p.judged;
        if p.incomplete {
            return Ok(Some(super::run::RUN_CAP.to_string()));
        }
        out.done.push(d.sid);
        Ok(None)
    }

    /// The owner is told once a day that the reading has stopped
    /// (theseus-3i6d1, D8): `spent` today under `line`, the next session's
    /// worst case, and how many wait.
    fn people_stopped(&self, line: Micros, spent: Micros, worst: Micros, left: u64) {
        self.runner
            .sweep_heads_up(SweepId::People, line, spent, worst);
        self.outbox.notify_rule(
            None,
            crate::rule_notice::Notice {
                rule: crate::rule_notice::Rule::D8,
                limit_usd: micros_to_usd(self.runner.day_stop(line)),
                spent_usd: micros_to_usd(spent),
                next_usd: micros_to_usd(worst),
                scope: &crate::rule_notice::today(),
                more: &waiting(left),
                ..crate::rule_notice::Notice::default()
            },
        );
    }

    /// The conversations in every place with human text since `from_ms` that no
    /// extraction read, the newest first, each with its lines, its moved
    /// mark and the names it was asked about: one scan of `judge:people`.
    fn sweep_plan(&self, from_ms: u64, now: u64) -> anyhow::Result<Vec<Due>> {
        let mut extracted: HashMap<String, u64> = HashMap::new();
        let mut known: HashMap<String, HashSet<String>> = HashMap::new();
        for r in self.store.scope_after(SCOPE, 0)? {
            let Ok(row) = r.decode::<LedgerRow>() else {
                continue;
            };
            let Some(sid) = row.session_id.clone() else {
                continue;
            };
            match row.kind.as_str() {
                "people.extracted" if row.data["failed"].as_str() != Some(super::run::RUN_CAP) => {
                    let at = extracted.entry(sid).or_default();
                    *at = (*at).max(r.position);
                }
                "judge.call" => {
                    if let Some(name) = row.data["context"]["candidate"]["name"].as_str() {
                        known.entry(sid).or_default().insert(fold(name));
                    }
                }
                _ => {}
            }
        }
        let mut sessions: Vec<SessionRecord> = self.store.live_sessions()?;
        sessions.retain(|s| s.task.is_none() && s.last_active_ms >= from_ms);
        sessions.sort_by_key(|s| std::cmp::Reverse(s.last_active_ms));
        let mut plan = Vec::new();
        for s in sessions {
            let sid = s.session_id;
            let after = extracted.get(&sid).copied().unwrap_or(0);
            let fresh: Vec<(u64, Node)> = self
                .store
                .scope_after(&sid, after)?
                .iter()
                .filter(|r| r.kind == kinds::NODE)
                .filter_map(|r| Some((r.position, r.decode::<Node>().ok()?)))
                .filter(|(_, n)| n.created_at_ms >= from_ms)
                .collect();
            let Some((through, through_ms)) = fresh
                .iter()
                .rev()
                .find(|(_, n)| is_human(n))
                .map(|(p, n)| (*p, n.created_at_ms))
            else {
                continue;
            };
            let found = lines(&self.store, &fresh);
            if found.is_empty() {
                continue;
            }
            let key = format!("{MARK_PREFIX}{sid}");
            let held: Option<Mark> = self.store.get_meta(&key)?;
            let mark = match held.is_none_or(|m| m.through < through) {
                true => Some(meta(
                    &key,
                    &Mark {
                        judgment: String::new(),
                        through,
                        through_ms,
                        at_ms: now,
                    },
                )?),
                false => None,
            };
            plan.push(Due {
                known: known.remove(&sid).unwrap_or_default(),
                title: s.title.unwrap_or_default(),
                sid,
                lines: found,
                mark,
            });
        }
        Ok(plan)
    }
}

/// How many conversations wait for the next day's read.
fn waiting(n: u64) -> String {
    format!(
        "{} for tomorrow.",
        crate::narrative::count(n, "conversation waits", "conversations wait")
    )
}

//! The nightly OpenClaw sync's people step (theseus-pjmj7): the people
//! extraction (`run.rs`) over the imported sessions a sync created or
//! appended to, reading only their new messages.
//!
//! - **What it reads.** The nodes of each session written after its mark
//!   (META `judge.people.<session>`, the live point's own key: an imported
//!   session never takes a live turn, so nothing else moves it). The mark is
//!   a WAL position, so an append's nodes are exactly the ones after it. The
//!   pass moves it, in its own frame, to the newest node read; a session with
//!   nothing after its mark costs no read of its text, and one whose new
//!   nodes hold no human-facing line only has its mark moved.
//! - **On the sweep's day.** `[people] sweep_usd_per_day` is one budget a
//!   local day, and the two jobs spend on one account of it (`money.rs`), one
//!   session at a time. A session whose worst case would pass the day's stop
//!   is not begun, and stays in the sync's list for the next run.
//! - **Off with the sweep**: a cap of 0, or `[people] live = false`, turns
//!   it off, and the sessions are not kept for later.
//! - **Under the run's deadline too** (theseus-ectzg): the nightly sync hands
//!   down what is left of its wall clock, and the session loop stops there
//!   with the rest kept for the next run. The sweep's own tender passes none.

use anyhow::Result;
use theseus_store::kinds;

use super::live::MARK_PREFIX;
use super::run::meta;
use super::sweep::{Due, Swept};
use super::{lines, PACK};
use crate::judge::exchange_end::Mark;
use crate::node::Node;
use crate::rpc::Core;
use crate::session::SessionRecord;

impl Core {
    /// The sessions of `todo` with nodes past their marks, each with its new
    /// lines and its mark moved; and the ones with nothing new (done).
    fn people_sync_plan(&self, todo: &[String], now: u64) -> Result<(Vec<Due>, Vec<String>)> {
        let mut known = self.people_known()?;
        let mut plan = Vec::new();
        let mut nothing = Vec::new();
        let mut sessions: Vec<SessionRecord> = Vec::new();
        for sid in todo {
            match self.store.get_session::<SessionRecord>(sid)? {
                Some(r) if r.imported.as_ref().is_some_and(|i| i.erased.is_none()) => {
                    sessions.push(r);
                }
                _ => nothing.push(sid.clone()),
            }
        }
        sessions.sort_by_key(|s| std::cmp::Reverse(s.last_active_ms));
        for s in sessions {
            let sid = s.session_id;
            let key = format!("{MARK_PREFIX}{sid}");
            let held: Option<Mark> = self.store.get_meta(&key)?;
            let after = held.as_ref().map_or(0, |m| m.through);
            let fresh: Vec<(u64, Node)> = self
                .store
                .scope_after(&sid, after)?
                .iter()
                .filter(|r| r.kind == kinds::NODE)
                .filter_map(|r| Some((r.position, r.decode::<Node>().ok()?)))
                .collect();
            let Some((through, through_ms)) = fresh.last().map(|(p, n)| (*p, n.created_at_ms))
            else {
                nothing.push(sid);
                continue;
            };
            let mark = meta(
                &key,
                &Mark {
                    judgment: String::new(),
                    through,
                    through_ms,
                    at_ms: now,
                },
            )?;
            plan.push(Due {
                known: known.remove(&sid).unwrap_or_default(),
                title: s.title.unwrap_or_default(),
                sid,
                lines: lines(&self.store, &fresh),
                mark: Some(mark),
            });
        }
        Ok((plan, nothing))
    }

    /// The people extraction over `todo`'s sessions' new messages, under what
    /// is left of the sweep's day. `done` names the sessions that need no
    /// more; the rest wait for the next run.
    pub async fn people_sync(&self, todo: Vec<String>) -> Result<Swept> {
        self.people_sync_within(todo, None).await
    }

    /// [`Core::people_sync`], stopping where it is once `deadline` passes: the
    /// nightly sync's run is capped on wall time as well as on the day's
    /// spend (theseus-ectzg, `crate::rpc::import_sync`). `None` is no cap,
    /// which is what every caller but that sync wants.
    pub(crate) async fn people_sync_within(
        &self,
        todo: Vec<String>,
        deadline: Option<std::time::Instant>,
    ) -> Result<Swept> {
        let now = theseus_protocol::now_unix_ms();
        let cfg = &self.runner.cfg.people;
        let mut out = Swept::default();
        if cfg.sweep_usd_per_day <= 0.0 || !cfg.live {
            out.stopped = Some(
                "the people sweep is off ([people] sweep_usd_per_day = 0 or live = false)".into(),
            );
            out.done = todo;
            return Ok(out);
        }
        theseus_store::blocking(|| self.runner.judge.read_ladder());
        if !self
            .runner
            .judge
            .pack_on(&self.runner.judge.placed(PACK, ""))
        {
            out.stopped = Some(format!("{PACK} is off"));
            return Ok(out);
        }
        let (mut plan, nothing) = theseus_store::blocking(|| self.people_sync_plan(&todo, now))?;
        plan.retain(|d| self.people_judged_in(&d.sid));
        out.done = nothing;
        // A session whose new nodes hold no line only has its mark moved.
        let (read, bare): (Vec<Due>, Vec<Due>) =
            plan.into_iter().partition(|d| !d.lines.is_empty());
        if !bare.is_empty() {
            let marks: Vec<_> = bare.iter().filter_map(|d| d.mark.clone()).collect();
            self.people_write(&marks).await?;
            out.done.extend(bare.into_iter().map(|d| d.sid));
        }
        self.pass_plan(read, "sync", deadline, &mut out).await?;
        Ok(out)
    }
}

//! `list.clear` and `list.unclear` (issue 139): the owner clears rows from the
//! terminal UI's list, and brings them back. Nothing is erased or archived:
//! the session, its history, recall, the ledger and `theseus history` are as
//! they were.
//!
//! - **The mark** is a META record per execution, `list.cleared:<execution id>`
//!   (`ClearMark`: when, and the WAL position of the execution's record it
//!   covered), written with one `list.cleared` row (the count and the ids, never
//!   a title or a word of text), in one frame. No stored record gains a field,
//!   so the store's format is unchanged: a build before this one never asks
//!   for the keys and lists every row.
//! - **It holds until something happens.** Any later record of the execution
//!   (a message's turn, a wake that fires, a question, a task started under it)
//!   is past the mark's position, and the push's view stops saying
//!   `cleared_at_ms`; nothing is written for it. A view that needs the owner or
//!   works never says it.
//! - **Refusals are the daemon's**, in words: a task that is not done (done is
//!   complete, cancelled, or a failure the owner dismissed), and any row that
//!   works, waits on the owner, waits on a call or a task, has a wake or a
//!   routine scheduled, or has a task under it not done.
//! - Routed on from `retry.rs` (its `OWN`), which keeps the dispatch's size.
//! - Both are the owner's, judged as `execution.dismiss` is (`Act::Session`:
//!   the owner, from a private place), and refused by the CLI's client inside
//!   a job (`client::OPERATORS`).

use std::collections::HashMap;
use std::sync::Arc;

use serde_json::{json, Value};
use theseus_kernel::{ExecState, Execution, SessionKind, Wake};
use theseus_protocol::list_clear::{
    ClearMark, ListClearParams, ListClearResult, ListKeepParams, ListKeptParams, ListKeptResult,
    ListRefusal, ListRow, ListUnclearResult, CLEARED_PREFIX, KEPT,
};
use theseus_protocol::work::shelf::Shelf;
use theseus_protocol::{error_code, method, LedgerKind};
use theseus_store::{kinds, NewRecord};

use super::confirms::Act;
use super::server::{route, Conn, RpcFailure};
use super::Core;
use crate::approval::{Answerer, Refusal};
use crate::ledger::LedgerRow;
use crate::session::SessionRecord;

/// A row as asked for, found: the id it was asked by, its execution and the
/// position of that execution's record.
struct Found {
    asked: String,
    pos: u64,
    e: Execution,
}

impl Core {
    pub(super) fn rpc_list_clear(
        self: &Arc<Self>,
        m: &str,
        params: Value,
        conn: Conn<'_>,
    ) -> Result<Value, RpcFailure> {
        let who = |p: &ListClearParams| conn.answerer(None, p.discord.clone());
        match m {
            method::LIST_CLEAR => route(params, |p| self.clear_rows(&p, &who(&p)).map_err(failure)),
            method::LIST_KEPT => route(params, |p: ListKeptParams| {
                self.drawers_of(&conn.answerer(None, p.discord))
            }),
            method::LIST_KEEP => route(params, |p: ListKeepParams| {
                let who = conn.answerer(None, p.discord.clone());
                if who.agent.is_some() {
                    self.his_drawers(&who)?;
                }
                self.keep_drawer(&p, &who).map_err(failure)
            }),
            _ => route(params, |p| self.unclear_rows(&p, &who(&p)).map_err(failure)),
        }
    }

    /// The drawers he keeps open, in the drawers' order; one that is no drawer (an older build's) is none.
    pub(crate) fn kept_drawers(&self) -> anyhow::Result<Vec<Shelf>> {
        let kept: Vec<Shelf> = self.store.get_meta(KEPT)?.unwrap_or_default();
        let drawer = |s: &Shelf| !s.is_now() && kept.contains(s);
        Ok(Shelf::ALL.into_iter().filter(drawer).collect())
    }

    /// `list.kept`: for him, in a private place, and for no agent that asks through his terminal.
    fn drawers_of(&self, who: &Answerer) -> Result<ListKeptResult, RpcFailure> {
        self.his_drawers(who)?;
        Ok(ListKeptResult {
            kept: self.kept_drawers()?,
        })
    }

    fn his_drawers(&self, who: &Answerer) -> Result<(), RpcFailure> {
        let why = match &who.agent {
            Some(a) => Err(format!("{a} asked")),
            None => crate::places::owner_in_private(who, &self.runner.place_rule, &self.cfg),
        };
        why.map_err(|why| {
            RpcFailure::new(
                error_code::REFUSED,
                format!("which drawers are kept open is the owner's alone: {why}"),
            )
        })
    }

    /// `list.keep`: one drawer more, or one less, under a lock of its own, so that of two at once neither is lost.
    fn keep_drawer(&self, p: &ListKeepParams, who: &Answerer) -> anyhow::Result<ListKeptResult> {
        self.judge_act(
            who,
            Act::Session {
                method: method::LIST_KEEP,
                what: "Which drawers are kept open",
            },
        )?;
        anyhow::ensure!(
            !p.drawer.is_now(),
            "{} is always shown: it is no drawer",
            p.drawer.name()
        );
        let _held = self.store.lock_task(KEPT);
        let mut kept = self.kept_drawers()?;
        if kept.contains(&p.drawer) != p.keep {
            kept.retain(|d| *d != p.drawer);
            if p.keep {
                kept.push(p.drawer);
            }
            self.store.put_meta(KEPT, &kept)?;
        }
        Ok(ListKeptResult {
            kept: self.kept_drawers()?,
        })
    }

    /// The owner clears the rows `p` names from the list: those that may be,
    /// in one frame; the rest refused with why.
    pub fn clear_rows(
        &self,
        p: &ListClearParams,
        who: &Answerer,
    ) -> anyhow::Result<ListClearResult> {
        let what = format!("Clearing {} rows from the list", p.len());
        self.judge_act(
            who,
            Act::Session {
                method: method::LIST_CLEAR,
                what: &what,
            },
        )?;
        let (found, mut refused) = self.find_rows(p)?;
        let asks = self.questions_by_execution()?;
        let now = self.kernel.now_ms();
        let mut out = ListClearResult {
            at_ms: now,
            ..Default::default()
        };
        let mut records = Vec::new();
        for f in found {
            if let Some(why) =
                self.why_not_cleared(&f.e, asks.get(&f.e.id).copied().unwrap_or(0))?
            {
                refused.push(ListRefusal { id: f.asked, why });
                continue;
            }
            let key = format!("{CLEARED_PREFIX}{}", f.e.id);
            let held = self
                .store
                .get_meta::<ClearMark>(&key)?
                .is_some_and(|m| m.holds(f.pos));
            if !held {
                let mark = ClearMark {
                    at_ms: now,
                    upto: f.pos,
                };
                records.push(NewRecord::json(kinds::META, Some(&key), &mark)?);
            }
            out.cleared.push(ListRow {
                session_id: f.e.session_id,
                execution_id: f.e.id,
            });
        }
        if !records.is_empty() {
            let ids: Vec<&str> = out
                .cleared
                .iter()
                .map(|r| r.execution_id.as_str())
                .collect();
            let sessions: Vec<&str> = out.cleared.iter().map(|r| r.session_id.as_str()).collect();
            records.push(row(
                LedgerKind::ListCleared,
                json!({"count": ids.len(), "executions": ids, "sessions": sessions,
                       "refused": refused.len()}),
            )?);
            self.store.append(&records)?;
        }
        out.refused = refused;
        Ok(out)
    }

    /// The owner brings the rows `p` names back into the list: their marks
    /// end, in one frame.
    pub fn unclear_rows(
        &self,
        p: &ListClearParams,
        who: &Answerer,
    ) -> anyhow::Result<ListUnclearResult> {
        let what = format!("Bringing {} rows back into the list", p.len());
        self.judge_act(
            who,
            Act::Session {
                method: method::LIST_UNCLEAR,
                what: &what,
            },
        )?;
        let (found, refused) = self.find_rows(p)?;
        let mut out = ListUnclearResult {
            not_cleared: refused.into_iter().map(|r| r.id).collect(),
            ..Default::default()
        };
        let mut records = Vec::new();
        for f in found {
            let key = format!("{CLEARED_PREFIX}{}", f.e.id);
            let Some(mark) = self.store.get_meta::<ClearMark>(&key)? else {
                out.not_cleared.push(f.asked);
                continue;
            };
            records.push(NewRecord::delete_meta(&key));
            if mark.holds(f.pos) {
                out.restored.push(ListRow {
                    session_id: f.e.session_id,
                    execution_id: f.e.id,
                });
            } else {
                out.not_cleared.push(f.asked);
            }
        }
        if !records.is_empty() {
            let ids: Vec<&str> = out
                .restored
                .iter()
                .map(|r| r.execution_id.as_str())
                .collect();
            let sessions: Vec<&str> = out.restored.iter().map(|r| r.session_id.as_str()).collect();
            records.push(row(
                LedgerKind::ListUncleared,
                json!({"count": ids.len(), "executions": ids, "sessions": sessions}),
            )?);
            self.store.append(&records)?;
        }
        Ok(out)
    }

    /// Each row `p` names, by session or by execution, with its execution
    /// and that record's position; an id that names nothing is refused.
    fn find_rows(&self, p: &ListClearParams) -> anyhow::Result<(Vec<Found>, Vec<ListRefusal>)> {
        let (mut found, mut refused) = (Vec::new(), Vec::new());
        let mut seen = std::collections::HashSet::new();
        let by_session = p.sessions.iter().map(|s| (s, true));
        let by_execution = p.executions.iter().map(|s| (s, false));
        for (id, session) in by_session.chain(by_execution) {
            let exec = if session {
                self.store
                    .get_session::<SessionRecord>(id)?
                    .and_then(|r| r.execution_id)
            } else {
                Some(id.clone())
            };
            let at = match exec.as_deref() {
                Some(e) => self.kernel.execution_at(e)?,
                None => None,
            };
            match at {
                Some((pos, e)) if seen.insert(e.id.clone()) => found.push(Found {
                    asked: id.clone(),
                    pos,
                    e,
                }),
                Some(_) => {}
                None => refused.push(ListRefusal {
                    id: id.clone(),
                    why: format!("no conversation or execution {id} to clear"),
                }),
            }
        }
        Ok((found, refused))
    }

    /// When the owner cleared the execution `id`, while the mark holds.
    pub(super) fn cleared_at(&self, id: &str) -> anyhow::Result<Option<u64>> {
        let Some(mark) = self
            .store
            .get_meta::<ClearMark>(&format!("{CLEARED_PREFIX}{id}"))?
        else {
            return Ok(None);
        };
        let at = self.kernel.execution_at(id)?;
        Ok(at.filter(|(pos, _)| mark.holds(*pos)).map(|_| mark.at_ms))
    }

    /// How many questions wait on the owner, by execution.
    fn questions_by_execution(&self) -> anyhow::Result<HashMap<String, usize>> {
        let mut n = HashMap::new();
        for a in self.kernel.pending_confirms()? {
            *n.entry(a.execution_id).or_default() += 1;
        }
        Ok(n)
    }

    /// Why `e` may not leave the list, in words; none when it may.
    pub(super) fn why_not_cleared(
        &self,
        e: &Execution,
        questions: usize,
    ) -> anyhow::Result<Option<String>> {
        if let Some(why) = state_refusal(e) {
            return Ok(Some(why));
        }
        if questions > 0 {
            return Ok(Some(format!(
                "it waits on you: {questions} question{}",
                if questions == 1 { "" } else { "s" }
            )));
        }
        if !e.outstanding.is_empty() {
            return Ok(Some("a call it made is still running".into()));
        }
        // A panel goes as one, and so does what it hangs from (issue 156).
        let own = std::iter::once(e.clone()).filter(|e| e.kind == SessionKind::Task);
        for t in own.chain(self.kernel.task_tree(&e.id)?) {
            if let Some(why) = crate::task_panel::holds(&self.store, &self.kernel, &t.session_id)? {
                return Ok(Some(match t.id == e.id {
                    true => why.into(),
                    false => format!("a panel under it is in the way: {why}"),
                }));
            }
        }
        if let Some(w) = e.wakes.iter().min_by_key(|w| w.due_at_ms) {
            let routine = w.purpose == theseus_kernel::Purpose::Routine;
            let what = match (routine, w.paused_at_ms.is_some()) {
                (true, true) => "a routine, paused".to_string(),
                (true, false) => format!("a routine, next at {}", crate::push::hm(w.due_at_ms)),
                (false, _) => format!("a wake at {}", crate::push::hm(w.due_at_ms)),
            };
            return Ok(Some(format!("it has something scheduled: {what}")));
        }
        let open = self
            .kernel
            .tasks(Some(e.id.as_str()))?
            .iter()
            .filter(|t| !t.state.is_terminal())
            .count();
        if open > 0 {
            return Ok(Some(format!(
                "{open} of its tasks {} not done",
                if open == 1 { "is" } else { "are" }
            )));
        }
        Ok(None)
    }
}

/// What `e`'s own state says against clearing it, in words.
fn state_refusal(e: &Execution) -> Option<String> {
    let task = e.kind == SessionKind::Task;
    if e.state.is_failure() && e.dismissal().is_none() {
        return Some("it failed and still asks for you: dismiss it first".into());
    }
    match e.state {
        ExecState::Queued | ExecState::Running => Some("it is working".into()),
        ExecState::Waiting if task => Some("the task is not done: it is waiting".into()),
        ExecState::Waiting => match &e.wake {
            None | Some(Wake::Input) => None,
            Some(Wake::Confirm { .. } | Wake::Budget { .. }) => Some("it waits on you".into()),
            Some(Wake::Actions { .. }) => Some("it waits on a call it made".into()),
            Some(Wake::Execution { .. }) => Some("it waits on a task".into()),
            Some(Wake::DueAt { at_ms }) => Some(format!(
                "it has something scheduled: it goes on at {}",
                crate::push::hm(*at_ms)
            )),
        },
        _ => None,
    }
}

/// A row of the owner's clears: counts and ids, never words.
fn row(kind: LedgerKind, data: Value) -> anyhow::Result<NewRecord> {
    NewRecord::json(kinds::LEDGER, None, &LedgerRow::new(kind, None, None, data))
}

/// A refusal of the owner's act stays one; any other error is the params'.
fn failure(e: anyhow::Error) -> RpcFailure {
    match e.downcast::<Refusal>() {
        Ok(r) => RpcFailure {
            code: error_code::REFUSED,
            message: format!(
                "from {} through {}: {}. The list is as it was.",
                r.who, r.via, r.why
            ),
            data: json!({"who": r.who, "via": r.via, "why": r.why}),
        },
        Err(e) => RpcFailure::invalid(e),
    }
}

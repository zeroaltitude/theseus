//! `log.read` (352): one stretch of time with every place in it. Who belongs where is `part.rs`'s rule, which task is a boat
//! and when it was back `boats.rs`'s. It reads the turns booked in the stretch back from the ledger's end, one exchange and two
//! nodes for each that was said in a place, and the tasks by their index: no talk whole, and never the whole ledger.

use std::collections::{HashMap, HashSet};

use theseus_kernel::{micros_to_usd, Action, ActionState, ExecState, Execution, BUDGET_TOOL};
use theseus_protocol::fleet::FleetState;
use theseus_protocol::log::{LogAsk, LogBoat, LogReadParams, LogResult, LogTurn};
use theseus_protocol::ship::DeckTurn;
use theseus_protocol::{now_unix_ms, BudgetAsk, ConfirmRequest, LedgerEntry};

use super::server::RpcFailure;
use super::ship::{turn_of, BOOKED, PAGE, PAGES};
use super::spend::micros;
use super::Core;
use crate::exchange::{exchange, mark, touch_position, Exchange, Opener, Peer, Root, OWNER};
use crate::node::{Body, Node};
use crate::part::{Belongs, Sorter};
use crate::scrub::safe;

/// How much of what was said a closed line holds.
const SAID: usize = 240;
/// The rows read at a time where only what is new is asked for.
const NEW: usize = 40;
/// What a turn's end and its start are booked as.
const TOLD: [&str; 3] = [BOOKED[0], BOOKED[1], "turn.started"];
/// What a question is booked as, and what closes one that was answered or ran out.
const ASKED: [&str; 2] = ["tool.confirm_requested", "budget.asked"];
const CLOSED: [&str; 2] = ["action.confirm_answered", "action.expired"];
/// Later than any row: to ask for a moment reads the rows of its minute.
const ALWAYS: u64 = u64::MAX / 4;
/// What stands for a text that was erased.
const ERASED: &str = "erased";
/// The nodes around a turn's beginning that may say what it began with.
const FIRST: usize = 12;
/// How many turns of one talk are read back for the one that began it.
const BACK: usize = 30;

/// The question that its own row holds; none of a row that does not hold it whole.
fn question_of(r: &LedgerEntry) -> Option<ConfirmRequest> {
    if r.kind == ASKED[0] {
        return serde_json::from_value(r.data.clone()).ok();
    }
    Some(ConfirmRequest {
        correlation_id: r.data["correlation_id"].as_str()?.into(),
        session_id: r.session_id.clone()?,
        tool: BUDGET_TOOL.into(),
        budget: Some(BudgetAsk {
            needed_usd: r.data["needed_usd"].as_f64()?,
            ..Default::default()
        }),
        ..Default::default()
    })
}

/// How and when the question `a` ended, by the row that closed it, else by what it was settled with; none where neither says.
pub(super) fn ended(a: &Action, rows: &[LedgerEntry]) -> Option<(&'static str, u64)> {
    let its = |r: &&LedgerEntry| r.data["correlation_id"] == a.correlation_id.as_str();
    if let Some(r) = rows.iter().find(its) {
        let out = r.kind == CLOSED[1] || r.data["by"] == super::EXPIRY;
        return Some((if out { "It expired" } else { "Answered" }, r.at_unix_ms));
    }
    let why = a.resolution.as_deref().unwrap_or_default();
    let declined = why
        .strip_prefix("declined by ")
        .and_then(|w| w.split_once(": "));
    let how = match declined.map_or(why, |(_, why)| why) {
        w if w.starts_with("superseded by") => "A newer question came instead",
        w if w.starts_with("superseded") => "A newer message came instead",
        w if w.starts_with("withdrawn") => "Withdrawn",
        _ if a.state == ActionState::Cancelled => "Stopped",
        _ => return None,
    };
    Some((how, a.settled_at_ms?))
}

/// A task or a routine's run, and the sessions whose turns and dollars are its own.
struct Run {
    name: String,
    exec: Execution,
    sessions: Vec<String>,
    turns: Vec<u64>,
}

/// The name of who wrote a message, where a record says: him, a person in a channel, a program.
fn who(
    x: &Exchange,
    ask: &str,
    author: Option<&str>,
    store: &crate::store::Store,
) -> Option<String> {
    let m = mark(store, ask).ok().flatten();
    let person = m.as_ref().map_or_else(|| x.person.clone(), |m| m.person());
    if person.as_deref() == Some(OWNER) {
        return Some("You".into());
    }
    let m = m?;
    match m.peer {
        Peer::Transport => author.map(|a| a.trim_start_matches("discord:").into()),
        Peer::Agent if m.agent.is_some() => m.agent,
        _ => Some("A program".into()),
    }
}

impl Core {
    pub(super) fn log_read(&self, p: &LogReadParams) -> Result<LogResult, RpcFailure> {
        // So that what was said a moment ago has its project.
        self.beside.read_on(self)?;
        if let Some(project) = &p.project {
            return self.said_for(project);
        }
        let now = p.until_ms.unwrap_or_else(now_unix_ms);
        let mut sorter = Sorter::new(self);
        let mut out = LogResult::default();
        let (mut work, mut before) = (Vec::new(), p.to.map(|to| to + 1));
        // A row is found by when it was written, a moment after its turn ended: a read back goes by its place alone.
        let by = p.until_ms.filter(|_| p.to.is_none()).unwrap_or(ALWAYS);
        let mut seen = HashSet::new();
        out.last = p.after.unwrap_or(0);
        let size = if p.after.is_some() { NEW } else { 2 * PAGE };
        'back: for _ in 0..PAGES {
            let (rows, older) = self.newest_rows(&TOLD, None, before, size, by)?;
            for r in rows.into_iter().rev() {
                if p.after.is_some_and(|a| r.position <= a) {
                    break 'back;
                }
                let Some(cut) = self.log_row(&r, &mut seen)? else {
                    continue;
                };
                out.older = Some((r.position, r.at_unix_ms));
                if r.at_unix_ms < p.since_ms {
                    break 'back;
                }
                out.last = out.last.max(r.position);
                let Some(turn) = turn_of(r, None) else {
                    continue;
                };
                let (key, name) = sorter.of(&turn.session_id, Some(&turn.turn_id));
                match key.starts_with("work:ses_") {
                    true if cut => {}
                    true => work.push((turn, name)),
                    false => {
                        let t = self.log_turn(turn, (key, name))?;
                        out.turns.push(LogTurn { cut, ..t });
                    }
                }
            }
            before = older;
            if before.is_none() {
                out.older = None;
                break;
            }
        }
        if p.after.is_none() {
            self.begun_before(&mut sorter, &mut out.turns)?;
        }
        if p.until_ms.is_none() {
            self.goes_on(&mut sorter, &mut out.turns)?;
        }
        (out.turns).sort_by_key(|t| (t.turn.at_ms - t.turn.ms.min(t.turn.at_ms), t.turn.position));
        out.asks = self.log_asks(&mut sorter, p.since_ms, p.until_ms.unwrap_or(ALWAYS))?;
        out.boats = self.log_boats(&mut sorter, (p.since_ms, now), work)?;
        Ok(out)
    }

    /// The questions asked from `since` to `until`, each as its own row has it, and how it ended.
    fn log_asks(
        &self,
        sorter: &mut Sorter<'_>,
        since: u64,
        until: u64,
    ) -> Result<Vec<LogAsk>, RpcFailure> {
        let (mut out, mut before) = (Vec::new(), None);
        let (mut ends, mut seen) = (HashMap::new(), HashSet::new());
        // By each row's own time: one at the edge was written a moment after it.
        for _ in 0..PAGES {
            let (rows, older) = self.newest_rows(&ASKED, None, before, PAGE, ALWAYS)?;
            before = older.filter(|_| rows.first().is_some_and(|r| r.at_unix_ms >= since));
            for r in rows
                .iter()
                .filter(|r| r.at_unix_ms >= since && r.at_unix_ms <= until)
            {
                let Some(q) = question_of(r).filter(|q| seen.insert(q.correlation_id.clone()))
                else {
                    continue;
                };
                let Some(a) = self.kernel.action(&q.correlation_id)? else {
                    continue;
                };
                if !ends.contains_key(&q.session_id) {
                    let (rows, _) =
                        self.newest_rows(&CLOSED, Some(&q.session_id), None, PAGE, ALWAYS)?;
                    ends.insert(q.session_id.clone(), rows);
                }
                let end = ended(&a, &ends[&q.session_id]);
                if end.is_none() && !a.awaits_confirm() {
                    continue;
                }
                let name = sorter.of(&q.session_id, r.turn_id.as_deref()).1;
                let name = self.exits.text(&name).0.into_owned();
                out.push(LogAsk {
                    what: safe::head(&self.asked_words(&q, &name), SAID).0.to_string(),
                    id: q.correlation_id,
                    session_id: q.session_id,
                    at_ms: r.at_unix_ms,
                    name,
                    how: end.map(|(how, _)| how.into()),
                    end_ms: end.map(|(_, at)| at),
                });
            }
            if before.is_none() {
                break;
            }
        }
        out.sort_by_key(|a| a.at_ms);
        Ok(out)
    }

    /// The newest turns that were said for `project`, and when the newest that is left out began.
    fn said_for(&self, project: &str) -> Result<LogResult, RpcFailure> {
        let (mut sorter, mut out) = (Sorter::new(self), LogResult::default());
        let said = self.beside.said().into_iter().rev();
        for (turn_id, s) in said.filter(|(_, s)| s.project.as_deref() == Some(project)) {
            if out.turns.len() == PAGE {
                out.older = Some((0, s.at));
                break;
            }
            let belongs = sorter.of(&s.session, Some(&turn_id));
            let turn = DeckTurn {
                turn_id,
                session_id: s.session,
                at_ms: s.at,
                usd: micros_to_usd(s.micros),
                ..Default::default()
            };
            out.turns.push(self.log_turn(turn, belongs)?);
        }
        out.turns.reverse();
        Ok(out)
    }

    fn log_turn(&self, turn: DeckTurn, (key, name): Belongs) -> anyhow::Result<LogTurn> {
        let read = match key.starts_with("place:") {
            true => exchange(&self.store, &turn.turn_id)?,
            false => None,
        };
        let mut out = LogTurn {
            turn,
            key,
            name,
            on: true,
            ..Default::default()
        };
        let Some(x) = read else {
            return Ok(out);
        };
        if let Some(p) = self.beside.said_of(&x.turn_id).and_then(|s| s.project) {
            let p = crate::task_graph::get(&self.store, &p)?;
            out.project =
                p.map(|p| super::project_attach::attached(std::slice::from_ref(&p), &p.id));
        }
        self.cut_of(&x, &mut out)?;
        let cut = |text: &str| Some(safe::head(text, SAID).0.to_string()).filter(|s| !s.is_empty());
        out.more =
            Some(x.messages.len() as u32 - u32::from(x.ask.is_some() && !x.messages.is_empty()));
        out.more = out.more.filter(|n| *n > 0);
        out.woke = match x.opened_by {
            Opener::Report => Some("A report came back".into()),
            Opener::Prompt => Some("A prompt".into()),
            Opener::Wake => Some("A reminder".into()),
            _ => None,
        };
        let gone = |n: &Node| matches!(n.body, Body::Erased { .. });
        if let Some((at, node, text)) = self.words_at(x.ask.as_deref())? {
            out.who = who(&x, &node.id, node.author.as_deref(), &self.store);
            out.said = Some(cut(&text).unwrap_or_else(|| "a file".into()));
            match gone(&node) {
                // What stands in its place was written when it was erased, and not where it was said.
                true => out.said = Some(ERASED.into()),
                false => out.from = Some(at),
            }
        }
        out.answer = (self.words_at(x.reply.as_deref())?).and_then(|(_, n, text)| match gone(&n) {
            true => Some(ERASED.into()),
            false => cut(&text),
        });
        Ok(out)
    }

    /// Where a turn began, whether it goes on from another, and from which moment.
    fn cut_of(&self, x: &Exchange, out: &mut LogTurn) -> anyhow::Result<()> {
        let root = Root::Place(&x.place);
        // What a rebuild wrote stands after all of them.
        let began = touch_position(&self.store, root, x.start_ms, &x.turn_id)?;
        out.from = began.filter(|_| !x.rebuilt);
        out.on = match x.opened_by {
            Opener::Continuation => true,
            Opener::Unknown => x.ask.is_none(),
            _ => false,
        };
        if matches!(x.opened_by, Opener::Wake | Opener::Continuation) {
            self.came_with(x, out)?;
        }
        Ok(())
    }

    /// The turn that `turn` goes on from, as the page cuts a talk (`talksOf`): the one before it, or of a late result the one
    /// that was under way when its call was made. Of the turns before the row `at`; none where it opens a talk of its own.
    pub(crate) fn goes_on_from(&self, turn: &str, at: u64) -> Result<Option<String>, RpcFailure> {
        let Some(x) = exchange(&self.store, turn)? else {
            return Ok(None);
        };
        let mut t = LogTurn::default();
        self.cut_of(&x, &mut t)?;
        let mut before = t.on.then_some(at);
        while before.is_some() {
            let (rows, older) =
                self.newest_rows(&TOLD[2..], Some(&x.session_id), before, NEW, ALWAYS)?;
            let from = rows.into_iter().rev().find(|r| {
                let then = t.since_ms.is_none_or(|made| r.at_unix_ms <= made);
                then && r.turn_id.as_deref() != Some(turn)
            });
            if let Some(r) = from {
                return Ok(r.turn_id);
            }
            before = older;
        }
        Ok(None)
    }

    /// What was written as a turn without a message began, just before its exchange: the line of the wake that opened it
    /// (`wake::fired_text`), masked; or the results that came late, by when the newest of their calls was made.
    fn came_with(&self, x: &Exchange, t: &mut LogTurn) -> anyhow::Result<()> {
        let Some(began) = t.from else {
            return Ok(());
        };
        let page =
            self.history_page(&x.session_id, Some(FIRST), None, Some(began + FIRST as u64))?;
        let its = |n: &Node| !matches!(n.body, Body::AssistantMessage { .. });
        let at = page.nodes.partition_point(|(at, _)| *at < began);
        let first = page.nodes[..at]
            .iter()
            .rposition(|(_, n)| !its(n))
            .map_or(0, |i| i + 1);
        for (at, n) in page.nodes[first..].iter().take_while(|(_, n)| its(n)) {
            if let Body::ToolResult {
                late: true,
                correlation_id: Some(id),
                ..
            } = &n.body
            {
                let made = self.kernel.action(id)?.map(|a| a.planned_at_ms);
                t.since_ms = t.since_ms.max(made);
            }
            if n.author.as_deref().is_some_and(|a| a.starts_with("wake:")) {
                let words = crate::ladder::did::words(n).unwrap_or_default();
                let words = self.exits.text(&words).0;
                let note = words.strip_prefix("⏰").and_then(|w| w.split_once("): "));
                let note = note.map_or(&*words, |(_, note)| note);
                (t.from, t.said) = (Some(*at), Some(safe::head(note, SAID).0.to_string()));
            }
        }
        Ok(())
    }

    /// A turn of `e` goes on at this moment.
    fn at_it(&self, e: &Execution) -> bool {
        e.state == ExecState::Running || self.kernel.is_held(&e.id)
    }

    /// Whether the turn of `r`, which is read newest first, was cut off; none where `r` is the start of one whose end was read,
    /// or is another read's, or that goes on.
    fn log_row(
        &self,
        r: &LedgerEntry,
        seen: &mut HashSet<Option<String>>,
    ) -> Result<Option<bool>, RpcFailure> {
        let start = r.kind == TOLD[2];
        let told = seen.insert(r.turn_id.clone()) && (!start || self.was_cut(r)?);
        Ok(told.then_some(start))
    }

    /// Whether the turn that `start` began was cut off by a stop of the daemon: it has no end, and does not go on.
    fn was_cut(&self, start: &LedgerEntry) -> Result<bool, RpcFailure> {
        let (Some(s), Some(turn)) = (&start.session_id, &start.turn_id) else {
            return Ok(false);
        };
        if exchange(&self.store, turn)?.is_none_or(|x| x.end_ms.is_some()) {
            return Ok(false);
        }
        let (newest, _) = self.newest_rows(&TOLD[2..], Some(s), None, 1, ALWAYS)?;
        let goes_on = self.run_of(Some(s))?.is_some_and(|e| self.at_it(&e));
        Ok(!goes_on || newest.iter().all(|r| r.turn_id.as_ref() != Some(turn)))
    }

    /// The turns before the stretch that one in it goes on from, back to the one that began the talk.
    fn begun_before(
        &self,
        sorter: &mut Sorter<'_>,
        turns: &mut Vec<LogTurn>,
    ) -> Result<(), RpcFailure> {
        let mut first: HashMap<String, LogTurn> = HashMap::new();
        for t in turns.iter().filter(|t| t.key.starts_with("place:")) {
            let its = first.entry(t.turn.session_id.clone()).or_insert(t.clone());
            if t.turn.position < its.turn.position {
                *its = t.clone();
            }
        }
        for (session, t) in first.into_iter().filter(|(_, t)| t.on) {
            let at = Some(t.turn.position);
            let (rows, _) = self.newest_rows(&TOLD, Some(&session), at, 2 * BACK, ALWAYS)?;
            let mut seen = HashSet::new();
            for r in rows.into_iter().rev() {
                let Some(cut) = self.log_row(&r, &mut seen)? else {
                    continue;
                };
                let Some(turn) = turn_of(r, None) else {
                    continue;
                };
                let of = sorter.of(&session, Some(&turn.turn_id));
                let t = self.log_turn(turn, of)?;
                let on = t.on;
                turns.push(LogTurn { cut, ..t });
                if !on {
                    break;
                }
            }
        }
        Ok(())
    }

    /// The turns that go on in a place.
    fn goes_on(&self, sorter: &mut Sorter<'_>, turns: &mut Vec<LogTurn>) -> Result<(), RpcFailure> {
        for e in self.kernel.open_executions()? {
            if !self.at_it(&e) {
                continue;
            }
            let (rows, _) =
                self.newest_rows(&["turn.started"], Some(&e.session_id), None, 1, ALWAYS)?;
            let Some(turn) = rows.into_iter().find_map(|r| turn_of(r, None)) else {
                continue;
            };
            let (key, name) = sorter.of(&e.session_id, Some(&turn.turn_id));
            let ended = exchange(&self.store, &turn.turn_id)?.is_none_or(|x| x.end_ms.is_some());
            if key.starts_with("place:") && !ended {
                let t = self.log_turn(turn, (key, name))?;
                turns.push(LogTurn { runs: true, ..t });
            }
        }
        Ok(())
    }

    /// The tasks and the routines' runs that began, ended or worked from `since` to `now`; `work` are the turns of that time
    /// that are no place's. A routine's own turn, which no run of it holds, stands for itself.
    fn log_boats(
        &self,
        sorter: &mut Sorter<'_>,
        (since, now): (u64, u64),
        work: Vec<(DeckTurn, String)>,
    ) -> Result<Vec<LogBoat>, RpcFailure> {
        let (mut runs, mut of): (Vec<Run>, HashMap<String, usize>) = Default::default();
        for b in self.boats_at(sorter, None)? {
            let base = runs.len();
            let up: HashMap<String, Option<String>> = (b.hands.iter())
                .map(|e| (e.id.clone(), e.parent.clone()))
                .collect();
            let held = |id: &Option<String>| id.as_ref().is_some_and(|id| up.contains_key(id));
            let (tops, hands): (Vec<_>, Vec<_>) =
                (b.hands.into_iter()).partition(|e| b.own.is_none() && !held(&e.parent));
            for exec in b.own.into_iter().chain(tops) {
                of.insert(exec.session_id.clone(), runs.len());
                runs.push(Run {
                    name: b.name.clone(),
                    sessions: vec![exec.session_id.clone()],
                    exec,
                    turns: Vec::new(),
                });
            }
            for e in hands {
                let mut top = e.id.clone();
                // No chain of helpers is this long: a loop in the record ends here.
                for _ in 0..64 {
                    match up.get(&top).filter(|above| held(above)) {
                        Some(Some(above)) => top.clone_from(above),
                        _ => break,
                    }
                }
                let its = (runs[base..].iter()).position(|r| r.exec.id == top);
                let i = base + its.unwrap_or(0);
                of.insert(e.session_id.clone(), i);
                runs[i].sessions.push(e.session_id);
            }
        }
        let mut out = Vec::new();
        for (t, name) in work {
            match of.get(&t.session_id) {
                Some(i) => runs[*i].turns.push(t.at_ms),
                None => out.push(LogBoat {
                    session_id: t.session_id,
                    name: self.exits.text(&name).0.into_owned(),
                    state: match t.failed {
                        true => FleetState::Failed,
                        false => FleetState::Reported,
                    },
                    start_ms: t.at_ms - t.ms.min(t.at_ms),
                    end_ms: Some(t.at_ms),
                    usd: micros(t.usd),
                    line: None,
                    turns: vec![t.at_ms],
                }),
            }
        }
        for r in runs {
            let end_ms = self.end_of(&r.exec);
            let within = |at: u64| at >= since && at <= now;
            let ended = end_ms.is_some_and(within);
            if r.turns.is_empty() && !ended && !within(r.exec.created_at_ms) {
                continue;
            }
            let mut usd = 0.0;
            for s in &r.sessions {
                usd += self.record(Some(s))?.map_or(0.0, |rec| rec.cost_usd);
                usd += self.beside.paid_by(s);
            }
            let line = ended.then(|| self.exits.text(&self.outcome_line(&r.exec)).0.into_owned());
            out.push(LogBoat {
                name: self.exits.text(&r.name).0.into_owned(),
                state: self.stands(&r.exec, None),
                start_ms: r.exec.created_at_ms,
                end_ms,
                usd: micros(usd),
                line: line.map(|l| safe::head(&l, SAID).0.to_string()),
                turns: r.turns,
                session_id: r.exec.session_id,
            });
        }
        out.sort_by(|a, b| (a.start_ms, &a.session_id).cmp(&(b.start_ms, &b.session_id)));
        Ok(out)
    }
}

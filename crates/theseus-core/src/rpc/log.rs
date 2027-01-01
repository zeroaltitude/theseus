//! `log.read` (352): one stretch of time with every place in it. Who belongs where is `part.rs`'s rule, which task is a boat
//! and when it was back `boats.rs`'s. It reads the turns booked in the stretch back from the ledger's end, one exchange and two
//! nodes for each that was said in a place, and the tasks by their index: no talk whole, and never the whole ledger.

use std::collections::HashMap;

use theseus_kernel::{ExecState, Execution};
use theseus_protocol::fleet::FleetState;
use theseus_protocol::log::{LogBoat, LogReadParams, LogResult, LogTurn};
use theseus_protocol::now_unix_ms;
use theseus_protocol::ship::DeckTurn;

use super::server::RpcFailure;
use super::ship::{turn_of, BOOKED, PAGE, PAGES};
use super::spend::micros;
use super::Core;
use crate::exchange::{exchange, mark, touch_position, Exchange, Opener, Peer, Root, OWNER};
use crate::part::Sorter;
use crate::scrub::safe;

/// How much of what was said a closed line holds.
const SAID: usize = 240;
/// The rows read at a time where only what is new is asked for.
const NEW: usize = 20;
/// Later than any row: to ask for a moment reads the rows of its minute.
const ALWAYS: u64 = u64::MAX / 4;
/// How many turns of one talk are read back for the one that began it.
const BACK: usize = 30;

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
        let now = p.until_ms.unwrap_or_else(now_unix_ms);
        let mut sorter = Sorter::new(self);
        let mut out = LogResult::default();
        let (mut work, mut before) = (Vec::new(), p.to.map(|to| to + 1));
        // A row is found by when it was written, a moment after its turn ended: a read back goes by its place alone.
        let by = p.until_ms.filter(|_| p.to.is_none()).unwrap_or(ALWAYS);
        out.last = p.after.unwrap_or(0);
        let size = if p.after.is_some() { NEW } else { PAGE };
        'back: for _ in 0..PAGES {
            let (rows, older) = self.newest_rows(&BOOKED, None, before, size, by)?;
            for r in rows.into_iter().rev() {
                out.older = Some((r.position, r.at_unix_ms));
                let known = p.after.is_some_and(|a| r.position <= a);
                if known || r.at_unix_ms < p.since_ms {
                    break 'back;
                }
                out.last = out.last.max(r.position);
                let Some(turn) = turn_of(r, None) else {
                    continue;
                };
                let (key, name) = sorter.of(&turn.session_id, Some(&turn.turn_id));
                match key.starts_with("work:ses_") {
                    true => work.push((turn, name)),
                    false => out.turns.push(self.log_turn(turn, key, name)?),
                }
            }
            before = older;
            if before.is_none() {
                out.older = None;
                break;
            }
        }
        if p.after.is_none() {
            self.begun_before(&mut out.turns)?;
        }
        if p.until_ms.is_none() {
            self.goes_on(&mut sorter, &mut out.turns)?;
        }
        (out.turns).sort_by_key(|t| (t.turn.at_ms - t.turn.ms.min(t.turn.at_ms), t.turn.position));
        out.boats = self.log_boats(&mut sorter, (p.since_ms, now), work)?;
        Ok(out)
    }

    fn log_turn(&self, turn: DeckTurn, key: String, name: String) -> anyhow::Result<LogTurn> {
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
        let root = Root::Place(&x.place);
        // What a rebuild wrote stands after all of them.
        let began = touch_position(&self.store, root, x.start_ms, &x.turn_id)?;
        out.from = began.filter(|_| !x.rebuilt);
        out.on = match x.opened_by {
            Opener::Continuation => true,
            Opener::Unknown => x.ask.is_none(),
            _ => false,
        };
        let cut = |text: &str| Some(safe::head(text, SAID).0.to_string()).filter(|s| !s.is_empty());
        out.woke = match x.opened_by {
            Opener::Report => Some("A report came back".into()),
            Opener::Prompt => Some("A prompt".into()),
            Opener::Wake => {
                let note = self.wake_note(&out)?;
                out.said = note.as_deref().and_then(cut);
                Some("A reminder".into())
            }
            _ => None,
        };
        if let Some((at, node, text)) = self.words_at(x.ask.as_deref())? {
            out.from = Some(at);
            out.who = who(&x, &node.id, node.author.as_deref(), &self.store);
            out.said = cut(&text).or_else(|| Some("a file".into()));
        }
        out.answer = (self.words_at(x.reply.as_deref())?).and_then(|(.., text)| cut(&text));
        Ok(out)
    }

    /// What a wake was set for, from the line it wrote as its turn began (`wake::fired_text`), masked.
    fn wake_note(&self, t: &LogTurn) -> anyhow::Result<Option<String>> {
        let Some(from) = t.from else {
            return Ok(None);
        };
        let after = Some(from.saturating_sub(1));
        let page = self.history_page(&t.turn.session_id, Some(4), after, None)?;
        let wake = |a: &str| a.starts_with("wake:");
        let node = (page.nodes.iter()).find(|(_, n)| n.author.as_deref().is_some_and(wake));
        let words = node.and_then(|(_, n)| crate::ladder::did::words(n));
        Ok(words.map(|w| {
            let w = self.exits.text(&w).0;
            let note = w.strip_prefix("⏰").and_then(|w| w.split_once("): "));
            note.map_or(&*w, |(_, note)| note).to_string()
        }))
    }

    /// The turns before the stretch that one in it goes on from, back to the one that began the talk.
    fn begun_before(&self, turns: &mut Vec<LogTurn>) -> Result<(), RpcFailure> {
        let mut first: HashMap<String, LogTurn> = HashMap::new();
        for t in turns.iter().filter(|t| t.key.starts_with("place:")) {
            let its = first.entry(t.turn.session_id.clone()).or_insert(t.clone());
            if t.turn.position < its.turn.position {
                *its = t.clone();
            }
        }
        for (session, t) in first.into_iter().filter(|(_, t)| t.on) {
            let at = Some(t.turn.position);
            let (rows, _) = self.newest_rows(&BOOKED, Some(&session), at, BACK, ALWAYS)?;
            for turn in rows.into_iter().rev().filter_map(|r| turn_of(r, None)) {
                let t = self.log_turn(turn, t.key.clone(), t.name.clone())?;
                let on = t.on;
                turns.push(t);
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
            if !matches!(e.state, ExecState::Running | ExecState::Queued) {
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
                let t = self.log_turn(turn, key, name)?;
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

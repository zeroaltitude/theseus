//! What he mentions becomes a task (issue 167). Three steps, each in one place:
//!
//! 1. **Heard**: `todo.v1` rides the request his message already gets (`judge/inbound.rs`) and says whether it names
//!    something of his own to do. A yes is one entry of META `todo.heard` and nothing else.
//! 2. **Written down**, once the turn has ended, since the turn's own model may have written it down, set the reminder, or
//!    done it: a small model puts the message into its things ([`words`]), the judge looks at each again and says what may be
//!    done about it (`judge/help.rs`), and one frame, under the plan's lock, writes the tasks, what he is told and asked, and
//!    takes the entry away. So a message is worked through once, whatever stops in between, and what he undid is not made
//!    again.
//! 3. **Told**, with the one question, in the message that tells what the turn changed (`acts/help.rs`).
//!
//! Only the owner's own typed words come here (`capture::expect`). What he says where others read is told to him in his
//! direct messages, in Home's frame, and nothing of it is said or shown there. No judge, no model or no money: nothing is
//! made of the message; it is tried again a few times, and then left with a row that says so. A list that changed while it was
//! being read, by him or by another conversation, is read again before anything is written (`Read::list`).

pub mod offer;
pub mod words;

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use anyhow::{Context as _, Result};
use serde::{Deserialize, Serialize};
use serde_json::json;
use theseus_judge::builders::{HelpInput, HelpOption};
use theseus_judge::price::{micros_to_usd, usd_to_micros, Micros};
use theseus_kernel::{Purpose, WakeRun};
use theseus_protocol::help::{Apart, Help, HelpBy, HelpHow, RemindAt, Slot};
use theseus_protocol::stage::ToDo;
use theseus_protocol::tasks::{TaskKind, TaskRecord};
use theseus_protocol::LedgerKind;
use theseus_store::NewRecord;

use super::acts::help::Noted;
use super::acts::{Hand, LOCK};
use super::drive::Due;
use super::habits;
use super::kept::meta;
use super::planned::{planned, whose_by_record, Whose};
use super::stage::at;
use crate::judge::help::Judged;
use crate::node::{Body, Node};
use crate::places::PlaceClass;
use crate::rpc::Core;
use crate::store::Store;
use crate::task_graph as graph;
use words::{There, Thing, Told, Wake};

const KEY: &str = "todo.heard";
/// The lock its record is read and written under; taken with none held but the plan's.
const BOOK: &str = "todo.heard";
/// How often a message is tried, and how long it waits after a try that came to nothing.
const TRIES: u32 = 3;
const AGAIN_MS: u64 = 3 * 3_600_000;
/// How soon it looks again while the turn of a message goes on.
const LOOK_MS: u64 = 3_000;
/// A turn with no end on record is over after this long, where its conversation runs nothing.
const LOST_MS: u64 = 10 * 60_000;
/// The most that wait; an older one goes.
const WAIT: usize = 50;
/// The tasks of his list that the call is shown, those changed last.
const SHOWN: usize = 60;
/// How many of his list the judge is asked about beside a thing that the call found nowhere: may it be there already?
const NEAR: usize = 3;
/// How often a message is read anew at once, where his list changed meanwhile.
const ANEW: usize = 3;

/// When it looks next, and that one look is at it.
#[derive(Debug, Default)]
pub struct Ear {
    due: Due,
    busy: AtomicBool,
}

impl Ear {
    /// A message was heard, or a turn has ended.
    pub fn poke(&self) {
        self.due.poke();
    }
}

/// The one look that is at work; with it gone, the next may begin.
struct AtIt(Arc<Core>);

impl Drop for AtIt {
    fn drop(&mut self) {
        self.0.tools.heard.busy.store(false, Ordering::Release);
        self.0.tools.heard.poke();
    }
}

/// A message that names something of his own to do, until it is worked through.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Heard {
    pub session: String,
    pub turn: String,
    /// The node of his message.
    pub node: String,
    pub at_ms: u64,
    /// The judgment that said so.
    pub judgment: String,
    #[serde(default)]
    pub tries: u32,
    #[serde(default)]
    pub next_ms: u64,
}

pub fn waiting(store: &Store) -> Result<Vec<Heard>> {
    Ok(store.get_meta(KEY)?.unwrap_or_default())
}

fn record(all: &[Heard]) -> Result<NewRecord> {
    meta(KEY, &all)
}

/// Keep `h` for when its turn has ended: a turn's messages once each.
pub fn hear(store: &Store, h: Heard) -> Result<()> {
    let _book = store.lock_task(BOOK);
    let mut all = waiting(store)?;
    if all.iter().any(|x| x.node == h.node && x.turn == h.turn) {
        return Ok(());
    }
    all.push(h);
    let over = all.len().saturating_sub(WAIT);
    all.drain(..over);
    store.append(&[record(&all)?])?;
    Ok(())
}

/// What the call came to, and what it cost.
#[derive(Default)]
struct Worded {
    things: Vec<Thing>,
    model: String,
    cost: Micros,
    usage: Option<theseus_protocol::Usage>,
}

/// What is read of a message before anything is asked.
struct Read {
    message: String,
    reply: String,
    said_ms: u64,
    shared: bool,
    /// The turn read what others wrote.
    outside: bool,
    did: Vec<There>,
    /// What is open on his list, those changed last first.
    open: Vec<There>,
    /// The open ones that were there before the turn, and whose reminder the turn has not set itself.
    before: BTreeSet<String>,
    /// Which tasks were his then, each as it was: what is written goes by this list or not at all.
    list: List,
    /// The tasks the turn made for him itself, which nobody has said anything about; and whether each is as the turn left it.
    made: Vec<(TaskRecord, bool)>,
}

type List = BTreeSet<(String, u64)>;

/// Why nothing was made of a message this time, in a word of the code's own: it goes into the row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Not {
    /// Nothing is there to be made, for good.
    Gone,
    /// Try again later.
    Now(&'static str),
}

impl Not {
    fn word(self) -> &'static str {
        match self {
            Not::Gone => "gone",
            Not::Now(why) => why,
        }
    }
}

/// An error of the store's or the kernel's: its words stay in the log.
fn unread(e: anyhow::Error) -> Not {
    tracing::warn!(error = %format!("{e:#}"), "what he mentioned could not be read or written");
    Not::Now("store")
}

impl Core {
    /// The driver's tick: the next message whose turn has ended, in a job of its own.
    pub(crate) fn hear_if_due(self: &Arc<Self>) {
        let ear = &self.tools.heard;
        let now = self.kernel.now_ms();
        if !ear.due.is(now) || ear.busy.swap(true, Ordering::AcqRel) {
            return;
        }
        ear.due.looks();
        let next = theseus_store::blocking(|| self.next_heard(now));
        let h = match next {
            Ok(Ok(h)) => h,
            Ok(Err(until)) => {
                ear.due.at(until);
                ear.busy.store(false, Ordering::Release);
                return;
            }
            Err(e) => {
                tracing::warn!(error = %format!("{e:#}"), "what he mentioned was not read: again in a minute");
                ear.due.at(now + 60_000);
                ear.busy.store(false, Ordering::Release);
                return;
            }
        };
        // However it ends, the next one is looked at.
        let at_it = AtIt(self.clone());
        tokio::spawn(async move { at_it.0.work_through(&h).await });
    }

    /// The first message that can be worked through now, or when to look again.
    fn next_heard(&self, now: u64) -> Result<std::result::Result<Heard, u64>> {
        let mut until = super::drive::NEVER;
        for h in waiting(&self.store)? {
            if h.next_ms > now {
                until = until.min(h.next_ms);
            } else if self.turn_over(&h, now)? {
                return Ok(Ok(h));
            } else {
                until = until.min(now + LOOK_MS);
            }
        }
        Ok(Err(until))
    }

    fn turn_over(&self, h: &Heard, now: u64) -> Result<bool> {
        let ex = crate::exchange::exchange(&self.store, &h.turn)?;
        if ex.is_some_and(|e| e.end_ms.is_some()) {
            return Ok(true);
        }
        let rec = self
            .store
            .get_session::<crate::session::SessionRecord>(&h.session)?;
        let exec = rec.and_then(|r| r.execution_id);
        let e = exec.map(|id| self.kernel.execution(&id)).transpose()?;
        let runs = e.flatten().is_some_and(|e| {
            matches!(
                e.state,
                theseus_kernel::ExecState::Running | theseus_kernel::ExecState::Queued
            )
        });
        Ok(!runs && now > h.at_ms + LOST_MS)
    }

    /// One message, whole: worked through, or put off, or left.
    async fn work_through(self: &Arc<Self>, h: &Heard) {
        let mut why = Not::Now("changed");
        for _ in 0..ANEW {
            match self.write_down(h).await {
                Ok(()) => return,
                Err(e) => why = e,
            }
            // His list is another one now: read again, at once.
            if why != Not::Now("changed") {
                break;
            }
        }
        let left = why == Not::Gone || h.tries + 1 >= TRIES;
        let why = why.word();
        tracing::info!(turn = %h.turn, left, why, "nothing was written down of what he mentioned");
        let kept = theseus_store::blocking(|| -> Result<()> {
            let _book = self.store.lock_task(BOOK);
            let mut all = waiting(&self.store)?;
            let mut records = Vec::new();
            match left {
                true => {
                    all.retain(|x| x.node != h.node || x.turn != h.turn);
                    records.push(Worded::default().row(h, (0, 0), Some("left"))?);
                }
                false => {
                    let mine = all
                        .iter_mut()
                        .find(|x| x.node == h.node && x.turn == h.turn);
                    if let Some(x) = mine {
                        x.tries += 1;
                        x.next_ms = self.kernel.now_ms() + AGAIN_MS;
                    }
                }
            }
            records.push(record(&all)?);
            self.store.append(&records)?;
            Ok(())
        });
        if let Err(e) = kept {
            tracing::warn!(error = %format!("{e:#}"), "what he mentioned stands where it stood");
        }
    }

    async fn write_down(self: &Arc<Self>, h: &Heard) -> std::result::Result<(), Not> {
        let read = theseus_store::blocking(|| self.heard_read(h)).map_err(unread)?;
        let read = read.ok_or(Not::Gone)?;
        let worded = self.worded(h, &read).await?;
        let Err(why) = self.judged_and_written(h, &read, &worded).await else {
            return Ok(());
        };
        // The call was paid for: it is in the day's limit whatever came after it.
        let row = worded.row(h, (0, 0), Some(why.word())).map_err(unread)?;
        theseus_store::blocking(|| self.store.append(&[row])).map_err(unread)?;
        Err(why)
    }

    /// Each thing of the message looked at again by the judge, and what holds written down.
    async fn judged_and_written(
        self: &Arc<Self>,
        h: &Heard,
        read: &Read,
        worded: &Worded,
    ) -> std::result::Result<(), Not> {
        let known = theseus_store::blocking(|| habits::all(&self.store)).map_err(unread)?;
        let things = self.items(read, &worded.things);
        let (options, kinds) = habits::offered(&known);
        let now = self.kernel.now_ms();
        let asked = inputs(read, &things, &options, now);
        let judged = self.runner.judge.judge_help(&h.session, asked).await;
        let judged: Option<Vec<Judged>> = judged.into_iter().collect();
        let mut judged = judged.ok_or(Not::Now("no_judgment"))?.into_iter();
        let mut noted = Vec::new();
        // The times he asks to be reminded at of what the turn wrote down, where the call did not see that it is that.
        let mut times: Vec<(String, Option<(u64, bool)>)> = Vec::new();
        for mut i in things {
            let mut j = judged.next().ok_or(Not::Now("no_judgment"))?;
            let same = judged.by_ref().take(i.near.len()).collect::<Vec<_>>();
            let near = i.near.iter().zip(same).filter(|(_, j)| j.same);
            let named = i.there.iter().filter(|_| j.same);
            // A reminder that the turn set for this very thing is not set again. A thing with a date of its own is on his list
            // all the same, and that reminder is its own from then on; so it is of a task that stands there.
            let mut all: Vec<&There> = Vec::new();
            for x in named.chain(near.map(|(x, _)| x)) {
                // Named by the call and found beside it: it is one.
                if !all.contains(&x) {
                    all.push(x);
                }
            }
            let (mut set, same): (Vec<&There>, Vec<&There>) =
                all.into_iter().partition(|x| x.task.is_none());
            // One that the turn set for itself reminds him of nothing. A thing with no date and no task is left at that.
            if !same.is_empty() || (i.due.is_some() && j.dated) {
                set.retain(|x| x.comes.is_some());
            }
            let takes = match &set[..] {
                [one] if (i.due.is_some() && j.dated) || same.len() == 1 => one.wake.clone(),
                _ => None,
            };
            if !set.is_empty() && takes.is_none() {
                // One that does more than remind stays what it is; the thing is on his list, and reminds him no second time.
                let dated = i.due.filter(|(ms, _)| j.dated && *ms > now);
                let task = i
                    .task
                    .clone()
                    .or_else(|| same.first().and_then(|x| x.task.clone()));
                let comes = (set.iter().filter_map(|x| x.comes.clone())).max_by_key(|a| a.at_ms);
                let known = comes.is_some() && (dated.is_some() || task.is_some());
                if j.his && same.len() <= 1 && known {
                    noted.push(Noted {
                        task,
                        title: i.title.clone(),
                        due_at_ms: dated.map(|(ms, _)| ms),
                        help: Help {
                            apart: comes,
                            by: HelpBy::Owner,
                            ..Help::default()
                        },
                        ..Noted::default()
                    });
                }
                continue;
            }
            let same: Vec<There> = same.into_iter().cloned().collect();
            if let Some(w) = &takes {
                (i.remind, i.names_a_time, j.reminded) = (Some((w.at_ms, true)), true, true);
            }
            if !same.is_empty() {
                let before =
                    |x: &&There| x.task.as_ref().is_some_and(|id| read.before.contains(id));
                let on_list: Vec<&There> = same.iter().filter(before).collect();
                match &on_list[..] {
                    // It stood on his list before, and now he asks to be reminded of it.
                    [one] if same.len() == 1 => {
                        noted.extend(again(&i, &j, one, now).map(|n| Noted { takes, ..n }));
                    }
                    [] if i.names_a_time => {
                        let at = i.remind.filter(|(ms, _)| j.reminded && j.his && *ms > now);
                        let of = same.iter().find_map(|x| x.task.clone());
                        times.extend(of.map(|id| (id, at)));
                    }
                    _ => {}
                }
                continue;
            }
            let mine = times.iter().filter(|(id, _)| Some(id) == i.task.as_ref());
            let mine: Vec<Option<(u64, bool)>> = mine.map(|(_, at)| *at).collect();
            if let (Some(at), false) = (mine.first(), i.names_a_time) {
                // Two times for one thing: which it is, is asked.
                let one = mine.iter().all(|x| x == at);
                (i.names_a_time, i.remind) = (true, at.filter(|_| one));
                j.reminded = i.remind.is_some();
            }
            let one = self.noted(&i, &j, (read, &known, &kinds), now);
            noted.extend(one.map(|n| Noted {
                takes: takes.filter(|w| n.help.remind == Some(RemindAt::At(w.at_ms))),
                ..n
            }));
        }
        theseus_store::blocking(|| self.heard_written(h, read, worded, &noted))
            .map_err(unread)?
            .then_some(())
            .ok_or(Not::Now("changed"))
    }

    /// Which tasks are his, each at its version.
    fn his_list(tasks: &[TaskRecord]) -> List {
        (tasks.iter())
            .filter(|t| is_his(tasks, t))
            .map(|t| (t.id.clone(), t.version))
            .collect()
    }

    /// The message, its answer, what its turn did, and his list; none where the message is gone.
    fn heard_read(&self, h: &Heard) -> Result<Option<Read>> {
        let nodes = self.store.session_nodes(&h.session)?;
        let mine = |n: &&Node| n.turn_id.as_deref() == Some(h.turn.as_str());
        let of_turn: Vec<&Node> = nodes.iter().map(|(_, n)| n).filter(mine).collect();
        let Some((message, said_ms)) = nodes.iter().find_map(|(_, n)| match &n.body {
            Body::UserMessage { text, .. } if n.id == h.node => {
                Some((text.clone(), n.created_at_ms))
            }
            _ => None,
        }) else {
            return Ok(None);
        };
        let reply = crate::task::last_message(of_turn.iter().copied());
        let start = of_turn.first().map_or(h.at_ms, |n| n.created_at_ms);
        let tasks = graph::all(&self.store)?;
        let get = |id: &str| tasks.iter().find(|t| t.id == id);
        let did_of = super::kept::did(&self.store, &h.turn)?;
        let mut did: Vec<There> = Vec::new();
        let mut made: Vec<(TaskRecord, bool)> = Vec::new();
        for d in &did_of {
            let Some(t) = get(&d.id) else { continue };
            did.push(There::task(
                t,
                said_of(t, self.kernel.now_ms()),
                t.state.is_closed(),
            ));
            let free = !t.state.is_closed() && ToDo::of(&t.owner) != ToDo::Theseus;
            let unsaid = super::more::get(&self.store, &t.id)?.help.is_none();
            if d.new && free && unsaid && t.kind == TaskKind::Item && planned(&tasks, t) {
                made.push((t.clone(), d.as_left));
            }
        }
        // What the turn noted for itself, and the reminders and checks it set.
        for t in tasks.iter().filter(|t| {
            t.origin.session == h.session && t.created_at_ms >= start && t.session.is_none()
        }) {
            if !did.iter().any(|d| d.task.as_deref() == Some(&t.id)) {
                did.push(There::task(t, t.title.clone(), t.state.is_closed()));
            }
        }
        for (e, w) in self.kernel.pending_wakes()? {
            // A task's own reminder is the task's, which is there already.
            let of_a_task = super::remind::is_milestones(&w);
            if e.session_id == h.session && w.set_at_ms >= start && !of_a_task {
                // A check of the model's own comes back to it, and is no reminder of his.
                let his = w.purpose == Purpose::Remind;
                let what = if his { "a reminder" } else { "a check" };
                did.push(There {
                    task: None,
                    words: format!(
                        "{what} is set for {}: {}",
                        at(w.due_at_ms, self.kernel.now_ms()),
                        w.note
                    ),
                    over: false,
                    due: None,
                    comes: his.then(|| Apart {
                        wake: w.id.clone(),
                        at_ms: w.due_at_ms,
                        held: false,
                    }),
                    // One that takes a turn of its own does more than remind, and stays what it is.
                    wake: (w.run == WakeRun::Notice && w.repeat.is_none()).then(|| Wake {
                        execution: e.id.clone(),
                        id: w.id.clone(),
                        at_ms: w.due_at_ms,
                        note: w.note.clone(),
                    }),
                });
            }
        }
        let mut open: Vec<&TaskRecord> = (tasks.iter())
            .filter(|t| is_his(&tasks, t) && !t.state.is_closed())
            .filter(|t| !did.iter().any(|d| d.task.as_deref() == Some(&t.id)))
            .collect();
        open.sort_by_key(|t| std::cmp::Reverse(t.updated_at_ms));
        let open: Vec<There> = (open.into_iter())
            .map(|t| There::task(t, said_of(t, self.kernel.now_ms()), false))
            .collect();
        // One whose change he has taken back is left as he has it now.
        let changed = (did_of.iter()).filter(|d| !d.new && !d.reminds && d.as_left);
        let changed = changed.filter(|d| get(&d.id).is_some_and(|t| !t.state.is_closed()));
        let before = (open.iter().filter_map(|x| x.task.clone()))
            .chain(changed.map(|d| d.id.clone()))
            .collect();
        Ok(Some(Read {
            before,
            message,
            reply: reply.map(|(_, t)| t).unwrap_or_default(),
            said_ms,
            shared: self.runner.class_of(&h.session) == PlaceClass::Shared,
            outside: of_turn.iter().any(|n| crate::external::is_outside(n)),
            did,
            open,
            list: Self::his_list(&tasks),
            made,
        }))
    }

    /// The message in its things, by a small model within the day's limit.
    async fn worded(&self, h: &Heard, read: &Read) -> std::result::Result<Worded, Not> {
        let (live, _) = self.live_profile();
        let site = crate::job_model::Site {
            name: "todo",
            pin: self.cfg.tasks.notes_profile.as_deref(),
            job: theseus_judge::builders::JobKind::Todo,
        };
        let target = self.runner.job_target(&live, site).await;
        let (target, _) = target.map_err(|e| {
            tracing::warn!(error = %e, "[tasks] notes_profile: what he mentions is not put into words");
            Not::Now("no_model")
        })?;
        let provider = self.runner.providers.get(&target.provider).cloned();
        let provider = provider.ok_or(Not::Now("no_model"))?;
        let scrubber = self.tools.scrubber.clone();
        let said = crate::wake::local(read.said_ms);
        let said_at = format!("{} {}", said.weekday(), said.full());
        let shown = read.open.len().min(SHOWN);
        let request = words::request(
            &target.model,
            self.runner.catalog.forcing(&target.model),
            &Told {
                said_at: &said_at,
                message: &read.message,
                reply: &read.reply,
                did: &read.did,
                open: &read.open[..shown],
            },
            &|t| scrubber.scrub(t).0,
        );
        let need = (self.audit_reserve(&request)).ok_or(Not::Now("no_price"))?;
        let limit = usd_to_micros(self.cfg.tasks.notes_usd_per_day);
        let spent = self.notes_spent_today().map_err(unread)?;
        let after = spent.saturating_add(need);
        let stop = self.runner.day_stop(limit);
        let today = crate::rule_notice::today();
        let line = |spent| crate::rule_notice::Over {
            what: "Today's reading of your messages for tasks",
            scope: &today,
            key: "[tasks] notes_usd_per_day",
            line: limit,
            spent,
            stop,
        };
        if after > stop {
            self.outbox.notify_line_stopped(line(spent), need);
            return Err(Not::Now("no_money"));
        }
        let hold = self.runner.day_hold(need, "todo");
        let hold = hold.map_err(|_| Not::Now("no_money"))?;
        // Only of a call that is made.
        self.outbox.notify_over(line(after));
        let started_ms = theseus_protocol::now_unix_ms();
        let mut quiet = |_: crate::provider::Delta<'_>| {};
        let answered = provider.stream_message(&request, &mut quiet).await;
        let cost = answered.as_ref().map_or(need, |r| {
            self.runner.priced(r, &target.model, need, started_ms)
        });
        hold.settle(cost);
        let (model, usage, things) = match &answered {
            Ok(r) if crate::provider::hit_cap(r.stop_reason.as_deref()) => {
                (r.model.clone(), Some(r.usage.clone()), None)
            }
            Ok(r) => (
                r.model.clone(),
                Some(r.usage.clone()),
                words::parse(&r.content, &read.message, (read.did.len(), shown)),
            ),
            Err(_) => (target.model.clone(), None, None),
        };
        let why = match (&answered, &things) {
            (Err(_), _) => Some("provider"),
            (_, None) => Some("unreadable"),
            _ => None,
        };
        let worded = Worded {
            things: things.unwrap_or_default(),
            model,
            cost,
            usage,
        };
        let Some(why) = why else {
            return Ok(worded);
        };
        // Booked all the same: it was paid for.
        let row = worded.row(h, (0, 0), Some(why)).map_err(unread)?;
        theseus_store::blocking(|| self.store.append(&[row])).map_err(unread)?;
        Err(Not::Now(why))
    }

    /// What the calls of today cost, from their rows.
    fn notes_spent_today(&self) -> Result<Micros> {
        let (_, since, _) = {
            let c = self.kernel.day_ceiling();
            c.day_of(c.now())
        };
        let rows =
            theseus_store::blocking(|| self.synthesis_rows(LedgerKind::TodoNoted, Some(since)))?;
        Ok(rows
            .iter()
            .filter_map(|r| r.data["cost_usd"].as_f64())
            .map(usd_to_micros)
            .fold(0, Micros::saturating_add))
    }

    /// The things to be judged: those of the message, each with the task that is there where one was named, and those the turn
    /// wrote down itself.
    fn items(&self, read: &Read, things: &[Thing]) -> Vec<Item> {
        let kc = self.kernel.config();
        let now = self.kernel.now_ms();
        let date = |w: &Option<String>| {
            let w = w.as_deref()?;
            words::date(w, read.said_ms, &kc.zone, kc.wakes.max_ahead_ms)
        };
        // The reminders that the turn set: one of them may be this thing's.
        let set: Vec<There> = (read.did.iter().filter(|x| x.task.is_none()))
            .cloned()
            .collect();
        let mut out: Vec<Item> = Vec::new();
        for t in things {
            let there = t
                .there
                .and_then(|n| (read.did.iter().chain(&read.open)).nth(n));
            let made = there
                .and_then(|x| x.task.as_ref())
                .is_some_and(|id| read.made.iter().any(|(m, _)| m.id == *id));
            if made {
                // It is asked about as the turn wrote it down, below.
                continue;
            }
            let due = date(&t.when);
            // Where the call named the reminder that the turn set, the task may stand there all the same.
            let mut near = match there.filter(|x| x.task.is_some()) {
                Some(_) => vec![],
                None => near(&t.title, due, read),
            };
            near.extend(
                set.iter()
                    .filter(|x| !near.contains(x))
                    .cloned()
                    .collect::<Vec<_>>(),
            );
            out.push(Item {
                near,
                as_left: true,
                task: None,
                title: t.title.clone(),
                due,
                remind: date(&t.remind),
                names_a_time: t.remind.is_some(),
                there: there.cloned(),
                kind: t.kind.clone(),
                times: offer::times(now, due, &kc.zone),
            });
        }
        for (m, as_left) in &read.made {
            let id = |t: &&Thing| {
                let there = t.there.and_then(|n| read.did.get(n));
                there.and_then(|x| x.task.as_deref()) == Some(m.id.as_str())
            };
            let thing = things.iter().find(id);
            // A date's hour is not kept beside the task: nine o'clock is a day alone.
            let due = (m.due_at_ms).map(|ms| (ms, crate::wake::local(ms).hm() != "09:00"));
            out.push(Item {
                near: set.clone(),
                as_left: *as_left,
                task: Some(m.id.clone()),
                title: m.title.clone(),
                due,
                remind: thing.and_then(|t| date(&t.remind)),
                names_a_time: thing.is_some_and(|t| t.remind.is_some()),
                there: None,
                kind: thing.map(|t| t.kind.clone()).unwrap_or_default(),
                times: offer::times(now, due, &kc.zone),
            });
        }
        out
    }

    /// What is written down of one thing, as it was judged; none for one that is not his, or is there already.
    fn noted(
        &self,
        i: &Item,
        j: &Judged,
        (read, known, kinds): (&Read, &[theseus_protocol::help::Habit], &[String]),
        now: u64,
    ) -> Option<Noted> {
        if !j.his {
            return None;
        }
        let due = match i.task {
            Some(_) => i.due,
            None => i.due.filter(|_| j.dated),
        };
        // What the turn wrote down for him with a date reminds him then, and he was told so: nothing is left to ask.
        if i.task.is_some()
            && j.said.is_none()
            && !j.reminded
            && due.is_some_and(|(ms, _)| ms > now)
        {
            return None;
        }
        let kc = self.kernel.config();
        // The times go with the date that holds.
        let times = match due == i.due {
            true => i.times.clone(),
            false => offer::times(now, due, &kc.zone),
        };
        let known_kind = (j.kind.as_deref())
            .and_then(|k| k.strip_prefix('k')?.parse::<usize>().ok())
            .and_then(|n| kinds.get(n).cloned());
        // Only a kind the judge named is one whose answers are taken for this one too. A name the call gave it is a new
        // kind's, unless he was asked about one of that name and the judge says that this is none of it.
        let new = Some(&i.kind).filter(|k| !k.is_empty());
        let new = new.filter(|k| !kinds.iter().any(|x| x.eq_ignore_ascii_case(k)));
        let kind = known_kind.clone().or_else(|| new.cloned());
        let assumed = known_kind.and_then(|k| habits::assumed(known, &k));
        // A run may begin out of his words, or of what is assumed, only where nothing of others stands between.
        let may_look = super::look::Looking::may_begin(
            false,
            !read.outside && !read.shared && i.as_left && !j.given,
            self.cfg.tasks.auto(),
        );
        let help = |remind: Option<RemindAt>, look: bool, by: HelpBy| Help {
            remind,
            says: None,
            apart: None,
            look,
            looks: u32::from(look),
            by,
            kind: kind.clone(),
        };
        let asks = |first: Option<HelpHow>| {
            let budget = theseus_kernel::usd(super::drive::budget(&self.kernel));
            offer::choices(j, first, &times, now, &budget)
        };
        let ask = |first| (help(None, false, HelpBy::Nobody), asks(first));
        let mut assumes = None;
        // A time he names to be reminded at says that he wants to be.
        let said = j.said.or(j.reminded.then_some(HelpHow::Remind));
        let requested = i.remind.map(|(ms, _)| ms);
        let requested = requested.filter(|ms| j.reminded && *ms > now);
        // What the turn wrote down with a date reminds him then, and he was told so.
        let told = i.task.is_some() && due.is_some_and(|(ms, _)| ms > now);
        let beside = (requested.map(RemindAt::At)).or(told.then_some(RemindAt::Due));
        let (h, choices) = match said {
            Some(HelpHow::Keep) => (help(None, false, HelpBy::Owner), vec![]),
            Some(HelpHow::Remind) => match (requested, due) {
                (Some(ms), _) => (help(Some(RemindAt::At(ms)), false, HelpBy::Owner), vec![]),
                (None, Some((ms, _))) if ms > now && !i.names_a_time => {
                    (help(Some(RemindAt::Due), false, HelpBy::Owner), vec![])
                }
                // He wants to be reminded, and when is not sure, or over: which time is the question.
                _ => ask(Some(HelpHow::Remind)),
            },
            Some(HelpHow::Look) if may_look => (help(beside, true, HelpBy::Owner), vec![]),
            // The reminder beside it holds, whatever he answers about the rest.
            Some(how) => match beside {
                Some(r) => (
                    help(Some(r), false, HelpBy::Owner),
                    offer::beside_reminder(asks(Some(how)), r),
                ),
                None => ask(Some(how)),
            },
            None => {
                let done = assumed.and_then(|a| match a.how {
                    HelpHow::Keep => Some(help(None, false, HelpBy::Assumed)),
                    HelpHow::Look => may_look.then(|| help(None, true, HelpBy::Assumed)),
                    // That time may have passed today, or it has no date of its own.
                    HelpHow::Remind => {
                        let slot = a.slot.unwrap_or(Slot::Then);
                        let r = offer::remind_at(slot, now, due, &kc.zone)?;
                        Some(help(Some(r), false, HelpBy::Assumed))
                    }
                    HelpHow::Do => None,
                });
                match done {
                    // What he is asked if it is assumed no more by the time it is written.
                    Some(h) => {
                        assumes = assumed;
                        (h, asks(assumed.map(|a| a.how)))
                    }
                    None => ask(assumed.map(|a| a.how)),
                }
            }
        };
        Some(Noted {
            task: i.task.clone(),
            title: i.title.clone(),
            due_at_ms: due.map(|(ms, _)| ms),
            help: h,
            reminds: None,
            if_none: false,
            takes: None,
            assumes,
            choices,
        })
    }

    /// The tasks, what he is told and asked, the call's row, and that the message is worked through: one frame, under the
    /// plan's lock. False where his list is not the one that was read any more: nothing is written then.
    fn heard_written(
        &self,
        h: &Heard,
        read: &Read,
        worded: &Worded,
        noted: &[Noted],
    ) -> Result<bool> {
        let home = self.home()?.session_id;
        let plan = self.store.lock_task(LOCK);
        let book = self.store.lock_task(BOOK);
        let mut all = waiting(&self.store)?;
        let there = all.len();
        all.retain(|x| x.node != h.node || x.turn != h.turn);
        if all.len() == there {
            // Another look worked it through.
            return Ok(true);
        }
        let tasks = graph::all(&self.store)?;
        if !noted.is_empty() && Self::his_list(&tasks) != read.list {
            return Ok(false);
        }
        let hand = Hand {
            by: "Theseus".into(),
            turn: Some((h.session.clone(), h.turn.clone())),
            there: !read.shared,
            outside: read.outside,
            ..Hand::default()
        };
        let key = format!(
            "act_{}",
            h.node.split_once('_').map_or(h.node.as_str(), |(_, t)| t)
        );
        let mut records = vec![record(&all)?];
        let mut post = None;
        let mut changes = vec![];
        let mut done = vec![];
        let mut taken = vec![];
        let mut asked = 0;
        if !noted.is_empty() {
            let mut out = self
                .with_world_of(&h.session, key, false, |w| {
                    super::acts::help::noted(w, tasks, noted, &hand)
                })
                .map_err(|n| anyhow::anyhow!("{}", n.words()))
                .context("what he mentioned was not written down")?;
            // Where he is told: his direct messages, but for a conversation of his own on another surface, which shows it over
            // the box he writes in.
            asked = out
                .told()
                .map_or(0, |c| c.asks.iter().filter(|a| a.open()).count());
            let here = self.outbox.target(&h.session);
            let dm = read.shared || here.is_some();
            if let Some(told) = out.told().filter(|c| dm && !c.lines.is_empty()) {
                let from = (!read.shared).then_some(h.session.as_str());
                let from = super::asked::own_place(&self.outbox, from);
                let body = super::asked::undo_body(told);
                let (a, more) = self.outbox.stage_to_operator(from, body)?;
                out.told_by(&a.correlation_id);
                records.extend(more);
                post = Some(a);
            }
            // The frame is the conversation's where it is private, and Home's where others read.
            let session = if read.shared { &home } else { &h.session };
            let who = json!({"by": "Theseus", "session": session});
            let (more, said) = out.frame(&self.session_rec(session), session, &who)?;
            records.extend(more);
            changes = said;
            taken = std::mem::take(&mut out.taken);
            done = out.changed;
        }
        records.push(worded.row(h, (noted.len(), asked), None)?);
        self.store.append(&records)?;
        drop(book);
        drop(plan);
        if let Some(a) = &post {
            self.outbox.posted(a);
        }
        for w in &taken {
            // Its task reminds him then: once.
            if let Err(e) = self.kernel.cancel_wake(&w.execution, &w.id, "Theseus") {
                tracing::warn!(error = %format!("{e:#}"), wake = w.id, "a reminder that its task took over stands beside it");
            }
        }
        let session = if read.shared { &home } else { &h.session };
        self.engine_wrote(session, &changes);
        for (_, t, _) in &done {
            self.reminders_follow(t, "Theseus");
        }
        self.tools.drive.poke();
        // What was written down now is asked about for a project, as what the turn itself wrote is.
        let new = done.iter().filter(|(verb, _, _)| *verb == "created");
        (self.tools.filing).left(session, new.map(|(_, t, _)| t));
        Ok(true)
    }
}

impl Worded {
    /// The call's row: how many of its things were `written` down and are `asked` about, or why none was.
    fn row(
        &self,
        h: &Heard,
        (written, asked): (usize, usize),
        failed: Option<&'static str>,
    ) -> Result<NewRecord> {
        let f = crate::fact::todo::TodoNoted {
            turn: &h.turn,
            judgment: &h.judgment,
            model: &self.model,
            cost_usd: micros_to_usd(self.cost),
            input_tokens: self.usage.as_ref().map_or(0, |u| u.input_tokens),
            output_tokens: self.usage.as_ref().map_or(0, |u| u.output_tokens),
            things: self.things.len() as u32,
            written: written as u32,
            asked: asked as u32,
            failed,
        };
        crate::fact::row(&f, Some(&h.session), Some(&h.turn))
    }
}

/// What the judge is asked: each thing as it was named, and then beside each that it may be already, in this order.
fn inputs(read: &Read, things: &[Item], options: &[HelpOption], now: u64) -> Vec<HelpInput> {
    let mut asked: Vec<HelpInput> = Vec::new();
    for i in things {
        let one = HelpInput {
            message: read.message.clone(),
            reply: read.reply.clone(),
            thing: i.title.clone(),
            date: i.due.map(|(ms, _)| at(ms, read.said_ms)),
            remind_at: i.remind.map(|(ms, _)| at(ms, read.said_ms)),
            there: i.there.as_ref().map(|x| x.words.clone()),
            times: offer::for_judge(&i.times, now),
            kinds: options.to_vec(),
        };
        // What the call did not find on his list may stand there all the same.
        let near = i.near.iter().map(|there| HelpInput {
            there: Some(there.words.clone()),
            times: vec![],
            kinds: vec![],
            ..one.clone()
        });
        let near: Vec<HelpInput> = near.collect();
        asked.push(one);
        asked.extend(near);
    }
    asked
}

/// What he asks of `t`, which stood on his list before: to be reminded at the time he names; with none, at its date. With no
/// such date, or a time that does not read, the turn's own answer asks him when: that is no second question.
fn again(i: &Item, j: &Judged, t: &There, now: u64) -> Option<Noted> {
    let named = i.remind.map(|(ms, _)| ms);
    let named = named.filter(|ms| j.reminded && *ms > now);
    let its = t.due.filter(|ms| *ms > now);
    let said = i.due.map(|(ms, _)| ms).filter(|ms| j.dated && *ms > now);
    let at_a_date = || match said.filter(|ms| its != Some(*ms)) {
        // The date that he says, where that is not the one it has.
        Some(ms) => Some(RemindAt::At(ms)),
        None => its.map(|_| RemindAt::Due),
    };
    let wants = j.said == Some(HelpHow::Remind) && !i.names_a_time;
    let reminds = (named.map(RemindAt::At)).or_else(|| at_a_date().filter(|_| wants))?;
    j.his.then(|| Noted {
        task: t.task.clone(),
        title: i.title.clone(),
        reminds: Some(reminds),
        if_none: named.is_none(),
        ..Noted::default()
    })
}

/// Whether `t` stands on his list, open or ended.
fn is_his(tasks: &[TaskRecord], t: &TaskRecord) -> bool {
    t.kind == TaskKind::Item && whose_by_record(tasks, t) == Whose::His
}

/// What stands on his list, or was done in the turn, that a thing the call found nowhere may be: all that the turn did, and
/// the few of his open tasks that are for the same time or share most words with it. The judge says which is the same.
fn near(title: &str, due: Option<(u64, bool)>, read: &Read) -> Vec<There> {
    let of = |x: &There| {
        let then = due.is_some_and(|(ms, _)| x.due == Some(ms));
        (words::shared(title, &x.words), then)
    };
    let mut open: Vec<((usize, bool), &There)> = (read.open.iter())
        .map(|x| (of(x), x))
        .filter(|((n, then), _)| *n > 0 || *then)
        .collect();
    open.sort_by_key(|((n, then), _)| std::cmp::Reverse(n + usize::from(*then)));
    let open = open.into_iter().take(NEAR).map(|(_, x)| x);
    let mut did: Vec<&There> = read.did.iter().collect();
    did.sort_by_key(|x| std::cmp::Reverse(words::shared(title, &x.words)));
    let did = did.into_iter().take(words::THINGS);
    did.chain(open).cloned().collect()
}

/// A thing to be judged.
struct Item {
    /// The task the turn wrote down for it.
    task: Option<String>,
    title: String,
    due: Option<(u64, bool)>,
    /// The time he asks to be reminded at; and that he named one at all, which may not read, or be over.
    remind: Option<(u64, bool)>,
    names_a_time: bool,
    /// What is there already, as the call named it; else what may be.
    there: Option<There>,
    near: Vec<There>,
    /// Nothing was changed in it since the turn wrote it down: what his message asks of it begins by itself only then.
    as_left: bool,
    kind: String,
    times: Vec<(Slot, u64)>,
}

/// A task as the call and the judge are shown it: its title, and its date.
fn said_of(t: &TaskRecord, now_ms: u64) -> String {
    match t.due_at_ms {
        Some(d) => format!("{} ({})", t.title, at(d, now_ms)),
        None => t.title.clone(),
    }
}

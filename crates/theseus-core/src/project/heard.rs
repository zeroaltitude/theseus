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
//! made of the message; it is tried again a few times, and then left with a row that says so.

pub mod offer;
pub mod words;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use anyhow::{Context as _, Result};
use serde::{Deserialize, Serialize};
use serde_json::json;
use theseus_judge::builders::HelpInput;
use theseus_judge::price::{micros_to_usd, usd_to_micros, Micros};
use theseus_protocol::help::{Help, HelpBy, HelpHow, RemindAt, Slot};
use theseus_protocol::stage::{ToDo, HIS};
use theseus_protocol::tasks::{TaskKind, TaskRecord};
use theseus_protocol::LedgerKind;
use theseus_store::NewRecord;

use super::acts::help::Noted;
use super::acts::{Hand, LOCK};
use super::drive::Due;
use super::habits;
use super::kept::meta;
use super::planned::{planned, whose, Whose};
use super::stage::at;
use crate::judge::help::Judged;
use crate::node::{Body, Node};
use crate::places::PlaceClass;
use crate::rpc::Core;
use crate::store::Store;
use crate::task_graph as graph;
use words::{There, Thing, Told};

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

/// A message that names something of his own to do, until it is worked through.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Heard {
    pub session: String,
    pub turn: String,
    /// The node of his message.
    pub node: String,
    pub at_ms: u64,
    /// The judgment that said so; none where the turn wrote a task down for him itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub judgment: Option<String>,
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

/// What the call came to.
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
    open: Vec<There>,
    /// The tasks the turn made for him itself, which nobody has said anything about.
    made: Vec<TaskRecord>,
}

/// Why nothing was made of a message this time.
enum Not {
    /// Nothing is there to be made, for good.
    Never(&'static str),
    /// Try again later.
    Now(String),
}

impl From<anyhow::Error> for Not {
    fn from(e: anyhow::Error) -> Self {
        Not::Now(format!("{e:#}"))
    }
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
        let core = self.clone();
        tokio::spawn(async move {
            core.work_through(&h).await;
            core.tools.heard.busy.store(false, Ordering::Release);
            core.tools.heard.poke();
        });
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
        let Err(why) = self.write_down(h).await else {
            return;
        };
        let (left, why) = match why {
            Not::Never(why) => (true, why.to_string()),
            Not::Now(why) => (h.tries + 1 >= TRIES, why),
        };
        tracing::info!(turn = %h.turn, left, why, "nothing was written down of what he mentioned");
        let kept = theseus_store::blocking(|| -> Result<()> {
            let _book = self.store.lock_task(BOOK);
            let mut all = waiting(&self.store)?;
            match left {
                true => all.retain(|x| x.node != h.node || x.turn != h.turn),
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
            self.store.append(&[record(&all)?])?;
            Ok(())
        });
        if let Err(e) = kept {
            tracing::warn!(error = %format!("{e:#}"), "what he mentioned stands where it stood");
        }
    }

    async fn write_down(self: &Arc<Self>, h: &Heard) -> std::result::Result<(), Not> {
        let read = theseus_store::blocking(|| self.heard_read(h))?;
        let read = read.ok_or(Not::Never("the message is not there any more"))?;
        let worded = match h.judgment {
            Some(_) => self.worded(h, &read).await?,
            // The turn wrote it down itself, and nothing says that the message holds more.
            None => Worded {
                things: vec![],
                model: String::new(),
                cost: 0,
                usage: None,
            },
        };
        let known = theseus_store::blocking(|| habits::all(&self.store))?;
        let things = self.items(&read, &worded.things);
        let (options, kinds) = habits::offered(&known);
        let now = self.kernel.now_ms();
        let asked: Vec<HelpInput> = (things.iter())
            .map(|i| HelpInput {
                message: read.message.clone(),
                reply: read.reply.clone(),
                thing: i.title.clone(),
                date: i.due.or(i.remind).map(|(ms, _)| at(ms, read.said_ms)),
                there: i.there.clone(),
                times: offer::for_judge(&i.times, now),
                kinds: options.clone(),
            })
            .collect();
        let judged = self.runner.judge.judge_help(&h.session, asked).await;
        if judged.iter().any(Option::is_none) {
            return Err(Not::Now("no judgment of it came".into()));
        }
        let noted: Vec<Noted> = (things.iter().zip(judged.into_iter().flatten()))
            .filter_map(|(i, j)| self.noted(i, &j, (&read, &known, &kinds), now))
            .collect();
        theseus_store::blocking(|| self.heard_written(h, &read, &worded, &noted))?;
        Ok(())
    }

    /// The message, its answer, what its turn did, and his list; none where the message is gone.
    fn heard_read(&self, h: &Heard) -> Result<Option<Read>> {
        let nodes = self.store.session_nodes(&h.session)?;
        let mine = |n: &&Node| n.turn_id.as_deref() == Some(h.turn.as_str());
        let of_turn: Vec<&Node> = nodes.iter().map(|(_, n)| n).filter(mine).collect();
        let Some(message) = nodes.iter().find_map(|(_, n)| match &n.body {
            Body::UserMessage { text, .. } if n.id == h.node => Some(text.clone()),
            _ => None,
        }) else {
            return Ok(None);
        };
        let reply = crate::task::last_message(of_turn.iter().copied());
        let start = of_turn.first().map_or(h.at_ms, |n| n.created_at_ms);
        let tasks = graph::all(&self.store)?;
        let get = |id: &str| tasks.iter().find(|t| t.id == id);
        let agents = |_: &str| false;
        let his = |t: &&TaskRecord| {
            t.kind == TaskKind::Item && whose(t, &|id| get(id), &agents) == Whose::His
        };
        let did_of = super::kept::did(&self.store, &h.turn)?;
        let mut did: Vec<There> = Vec::new();
        let mut made: Vec<TaskRecord> = Vec::new();
        for (id, new) in &did_of {
            let Some(t) = get(id) else { continue };
            did.push(There {
                task: Some(t.id.clone()),
                words: said_of(t, self.kernel.now_ms()),
                over: t.state.is_closed(),
            });
            let free = !t.state.is_closed() && ToDo::of(&t.owner) != ToDo::Theseus;
            let unsaid = super::more::get(&self.store, &t.id)?.help.is_none();
            if *new && free && unsaid && t.kind == TaskKind::Item && planned(&tasks, t) {
                made.push(t.clone());
            }
        }
        // What the turn noted for itself, and the reminders and checks it set.
        for t in tasks.iter().filter(|t| {
            t.origin.session == h.session && t.created_at_ms >= start && t.session.is_none()
        }) {
            if !did.iter().any(|d| d.task.as_deref() == Some(&t.id)) {
                did.push(There {
                    task: Some(t.id.clone()),
                    words: t.title.clone(),
                    over: t.state.is_closed(),
                });
            }
        }
        for (e, w) in self.kernel.pending_wakes()? {
            if e.session_id == h.session && w.set_at_ms >= start {
                did.push(There {
                    task: None,
                    words: format!(
                        "a reminder is set for {}: {}",
                        at(w.due_at_ms, self.kernel.now_ms()),
                        w.note
                    ),
                    over: false,
                });
            }
        }
        let mut open: Vec<&TaskRecord> = (tasks.iter())
            .filter(his)
            .filter(|t| !t.state.is_closed())
            .filter(|t| !did.iter().any(|d| d.task.as_deref() == Some(&t.id)))
            .collect();
        open.sort_by_key(|t| std::cmp::Reverse(t.updated_at_ms));
        let open = (open.into_iter().take(SHOWN))
            .map(|t| There {
                task: Some(t.id.clone()),
                words: said_of(t, self.kernel.now_ms()),
                over: false,
            })
            .collect();
        Ok(Some(Read {
            message,
            reply: reply.map(|(_, t)| t).unwrap_or_default(),
            said_ms: h.at_ms,
            shared: self.runner.class_of(&h.session) == PlaceClass::Shared,
            outside: of_turn.iter().any(|n| crate::external::is_outside(n)),
            did,
            open,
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
        let (target, _) = target.map_err(|e| Not::Now(format!("[tasks] notes_profile {e}")))?;
        let provider = (self.runner.providers.get(&target.provider).cloned())
            .ok_or_else(|| Not::Now(format!("no provider {:?}", target.provider)))?;
        let scrubber = self.tools.scrubber.clone();
        let said = crate::wake::local(read.said_ms);
        let said_at = format!("{} {}", said.weekday(), said.full());
        let request = words::request(
            &target.model,
            self.runner.catalog.forcing(&target.model),
            &Told {
                said_at: &said_at,
                message: &read.message,
                reply: &read.reply,
                did: &read.did,
                open: &read.open,
            },
            &|t| scrubber.scrub(t).0,
        );
        let need = (self.audit_reserve(&request))
            .ok_or_else(|| Not::Now(format!("no price for {}", target.model)))?;
        let limit = usd_to_micros(self.cfg.tasks.notes_usd_per_day);
        let spent = self.notes_spent_today()?;
        if spent.saturating_add(need) > limit {
            return Err(Not::Now(format!(
                "[tasks] notes_usd_per_day: ${:.2} of ${:.2} is spent today",
                micros_to_usd(spent),
                micros_to_usd(limit)
            )));
        }
        let hold = self.runner.day_hold(need, "todo").map_err(Not::Now)?;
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
                words::parse(&r.content, &read.message, (read.did.len(), read.open.len())),
            ),
            Err(_) => (target.model.clone(), None, None),
        };
        let worded = Worded {
            things: things.clone().unwrap_or_default(),
            model,
            cost,
            usage,
        };
        if things.is_none() {
            let why = match answered {
                Err(e) => format!("{e:#}"),
                Ok(_) => "the answer held nothing that could be read".into(),
            };
            // Booked all the same: it was paid for.
            let row = self.noted_row(h, &worded, 0, 0, Some(&why))?;
            theseus_store::blocking(|| self.store.append(&[row]))?;
            return Err(Not::Now(why));
        }
        Ok(worded)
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
        let mut out: Vec<Item> = Vec::new();
        for t in things {
            let there = t
                .there
                .and_then(|n| (read.did.iter().chain(&read.open)).nth(n));
            let made = there
                .and_then(|x| x.task.as_ref())
                .is_some_and(|id| read.made.iter().any(|m| m.id == *id));
            if made {
                // It is asked about as the turn wrote it down, below.
                continue;
            }
            let due = date(&t.when);
            out.push(Item {
                task: None,
                title: t.title.clone(),
                due,
                remind: date(&t.remind),
                there: there.map(|x| x.words.clone()),
                kind: t.kind.clone(),
                times: offer::times(now, due, &kc.zone),
            });
        }
        for m in &read.made {
            let id = |t: &&Thing| {
                let there = t.there.and_then(|n| read.did.get(n));
                there.and_then(|x| x.task.as_deref()) == Some(m.id.as_str())
            };
            let thing = things.iter().find(id);
            // A date's hour is not kept beside the task: nine o'clock is a day alone.
            let due = (m.due_at_ms).map(|ms| (ms, crate::wake::local(ms).hm() != "09:00"));
            out.push(Item {
                task: Some(m.id.clone()),
                title: m.title.clone(),
                due,
                remind: thing.and_then(|t| date(&t.remind)),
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
        if !j.his || (i.there.is_some() && j.same) {
            return None;
        }
        let due = match i.task {
            Some(_) => i.due,
            None => i.due.filter(|_| j.dated),
        };
        let kc = self.kernel.config();
        // The times go with the date that holds.
        let times = match due == i.due {
            true => i.times.clone(),
            false => offer::times(now, due, &kc.zone),
        };
        let known_kind = (j.kind.as_deref())
            .and_then(|k| k.strip_prefix('k')?.parse::<usize>().ok())
            .and_then(|n| kinds.get(n).cloned());
        let kind = known_kind.or_else(|| Some(i.kind.clone()).filter(|k| !k.is_empty()));
        // A run may begin out of his words, or of what is assumed, only where nothing of others stands between.
        let may_look = super::look::Looking::may_begin(
            false,
            !read.outside && !read.shared,
            self.cfg.tasks.auto(),
        );
        let help = |remind: Option<RemindAt>, look: bool, by: HelpBy| Help {
            remind,
            look,
            by,
            kind: kind.clone(),
        };
        let asks = |first: Option<HelpHow>| {
            let budget = theseus_kernel::usd(super::drive::budget(&self.kernel));
            offer::choices(j, first, &times, now, &budget)
        };
        let kept = || help(None, false, HelpBy::Nobody);
        let requested = i.remind.map(|(ms, _)| ms).filter(|ms| *ms > now);
        let assumed = || kind.as_deref().and_then(|k| habits::assumed(known, k));
        let (h, choices) = match j.said {
            Some(HelpHow::Keep) => (help(None, false, HelpBy::Owner), vec![]),
            Some(HelpHow::Remind) => match (requested, due) {
                (Some(ms), _) => (help(Some(RemindAt::At(ms)), false, HelpBy::Owner), vec![]),
                (None, Some((ms, _))) if ms > now => {
                    (help(Some(RemindAt::Due), false, HelpBy::Owner), vec![])
                }
                // He wants to be reminded and named no time: which one is the question.
                _ => (kept(), asks(Some(HelpHow::Remind))),
            },
            Some(HelpHow::Look) if may_look => (help(None, true, HelpBy::Owner), vec![]),
            Some(how) => (kept(), asks(Some(how))),
            None => match assumed() {
                Some(a) if a.how == HelpHow::Keep => (help(None, false, HelpBy::Assumed), vec![]),
                Some(a) if a.how == HelpHow::Look && may_look => {
                    (help(None, true, HelpBy::Assumed), vec![])
                }
                Some(a) if a.how == HelpHow::Remind => {
                    let slot = a.slot.unwrap_or(Slot::Then);
                    match offer::time_of(slot, now, due, &kc.zone) {
                        Some(ms) => (help(Some(RemindAt::At(ms)), false, HelpBy::Assumed), vec![]),
                        // That time has passed today, or it has no date of its own.
                        None => (kept(), asks(Some(HelpHow::Remind))),
                    }
                }
                other => (kept(), asks(other.map(|a| a.how))),
            },
        };
        Some(Noted {
            task: i.task.clone(),
            title: i.title.clone(),
            due_at_ms: due.map(|(ms, _)| ms),
            help: h,
            choices,
        })
    }

    /// The tasks, what he is told and asked, the call's row, and that the message is worked through: one frame, under the
    /// plan's lock.
    fn heard_written(
        &self,
        h: &Heard,
        read: &Read,
        worded: &Worded,
        noted: &[Noted],
    ) -> Result<()> {
        let home = self.home()?.session_id;
        let plan = self.store.lock_task(LOCK);
        let book = self.store.lock_task(BOOK);
        let mut all = waiting(&self.store)?;
        let there = all.len();
        all.retain(|x| x.node != h.node || x.turn != h.turn);
        if all.len() == there {
            // Another look worked it through.
            return Ok(());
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
        let asked = noted.iter().filter(|n| !n.choices.is_empty()).count();
        records.push(self.noted_row(h, worded, noted.len(), asked, None)?);
        let mut post = None;
        let mut changes = vec![];
        let mut done = vec![];
        if !noted.is_empty() {
            let tasks = graph::all(&self.store)?;
            let mut out = self
                .with_world_of(&h.session, key, false, |w| {
                    super::acts::help::noted(w, tasks, noted, &hand)
                })
                .map_err(|n| anyhow::anyhow!("{}", n.words()))
                .context("what he mentioned was not written down")?;
            // Where he is told: his direct messages, but for a conversation of his own on another surface, which shows it over
            // the box he writes in.
            let here = self.outbox.target(&h.session);
            let dm = read.shared || here.is_some_and(|t| t.starts_with("discord:dm:"));
            if let Some(told) = out.told().filter(|c| dm && !c.lines.is_empty()) {
                let from = (!read.shared).then_some(h.session.as_str());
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
            done = out.changed.iter().map(|(_, t, _)| t.clone()).collect();
        }
        self.store.append(&records)?;
        drop(book);
        drop(plan);
        if let Some(a) = &post {
            self.outbox.posted(a);
        }
        self.engine_wrote(if read.shared { &home } else { &h.session }, &changes);
        for t in &done {
            self.reminders_follow(t, "Theseus");
        }
        self.tools.drive.poke();
        // What was written down now is asked about for a project as what the turn itself wrote is.
        self.tools.filing.push(&h.session);
        Ok(())
    }

    fn noted_row(
        &self,
        h: &Heard,
        w: &Worded,
        written: usize,
        asked: usize,
        failed: Option<&str>,
    ) -> Result<NewRecord> {
        let f = crate::fact::todo::TodoNoted {
            turn: &h.turn,
            judgment: h.judgment.as_deref(),
            model: &w.model,
            cost_usd: micros_to_usd(w.cost),
            input_tokens: w.usage.as_ref().map_or(0, |u| u.input_tokens),
            output_tokens: w.usage.as_ref().map_or(0, |u| u.output_tokens),
            things: w.things.len() as u32,
            written: written as u32,
            asked: asked as u32,
            failed,
        };
        crate::fact::row(&f, Some(&h.session), Some(&h.turn))
    }
}

/// A thing to be judged.
struct Item {
    /// The task the turn wrote down for it.
    task: Option<String>,
    title: String,
    due: Option<(u64, bool)>,
    /// The time he asks to be reminded at.
    remind: Option<(u64, bool)>,
    /// What is there already, in words.
    there: Option<String>,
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

/// Whether a task the turn wrote down is one he is asked about: his, or nobody's yet.
pub fn asked_about(t: &TaskRecord) -> bool {
    t.kind == TaskKind::Item && (t.owner == HIS || ToDo::of(&t.owner) == ToDo::Unsaid)
}

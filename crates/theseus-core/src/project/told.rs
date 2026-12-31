//! **What is late or stuck, said once** (issue 157): one message in the owner's direct messages, at the hour of the morning
//! note, that names what became late, what has stood blocked for two days, and which project's budget is used up. A day with
//! nothing new says nothing, and no model is asked. Where a morning note goes (`initiative/morning.rs`), they are said in that
//! one, and in no message of their own; the look is the same look, once a day.
//!
//! A task that is his to do and that nobody has touched for a month is brought up too, once, with what he can say of it; one a
//! day, the one that has stood longest.
//!
//! What was said is kept with the message that said it (META `plan.said`), and counts only once that message is with him: one
//! that could not be delivered is said again. A new date, or a change of the task, makes it news again.

use std::collections::BTreeMap;

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::json;
use theseus_kernel::ActionState;
use theseus_protocol::help::HelpBy;
use theseus_protocol::stage::{Stage, ToDo, Why};
use theseus_protocol::tasks::{TaskKind, TaskRecord};
use theseus_protocol::work::shelf::Shelf;

use super::acts::LOCK;
use super::kept::meta;
use super::{next, week};
use crate::rpc::Core;
use crate::task_graph as graph;

const SAID: &str = "plan.said";
/// The day it was looked at last.
pub(crate) const LOOKED: &str = "plan.told_day";
/// For how long a task stands blocked before it is said to be stuck.
const STUCK_MS: u64 = 2 * week::DAY_MS;
/// For how long a task of his stands untouched before it is brought up.
const STOOD_MS: u64 = 30 * week::DAY_MS;
/// The most named of each kind; the rest are counted.
const NAMED: usize = 10;

/// What is kept: what was said, by what it is about ([`Word::keys`]), with the message that said it; and since when each task
/// that stands blocked has stood so, as the daily look found it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Book {
    #[serde(default)]
    said: BTreeMap<String, Said>,
    #[serde(default)]
    blocked: BTreeMap<String, Stood>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Said {
    post: String,
    at_ms: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Stood {
    line: String,
    since_ms: u64,
}

/// One thing that is to be said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Word {
    pub kind: Kind,
    pub id: String,
    pub title: String,
    /// Since when, or why.
    pub what: String,
    /// What it says, each by its kind, its task or project, and what makes it the same thing said again: the date it was due,
    /// since when it stands, or which budget.
    pub keys: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Late,
    Stuck,
    UsedUp,
    /// His, with no date, and untouched for a month.
    Stood,
}

fn key(kind: Kind, id: &str, of: &str) -> String {
    let kind = match kind {
        Kind::Late => "late",
        Kind::Stuck => "stuck",
        Kind::UsedUp => "used_up",
        Kind::Stood => "stood",
    };
    format!("{kind}:{id}:{of}")
}

/// How many of each kind one message names: ten, or as many as it holds.
fn most(all: &[Word]) -> usize {
    let fits = |n: &usize| week::fits(&text(all, *n));
    (1..=NAMED).rev().find(fits).unwrap_or(1)
}

/// Of `all`, those that one message names, the first of each kind. The others are counted in it, and are said the next day.
pub fn named(all: &[Word]) -> Vec<Word> {
    let most = most(all);
    let mut n = BTreeMap::new();
    let mut one = |w: &&Word| {
        let n: &mut usize = n.entry(w.kind).or_default();
        *n += 1;
        *n <= most
    };
    all.iter().filter(|w| one(w)).cloned().collect()
}

/// The message, a line for each thing; empty for nothing.
pub fn words(all: &[Word]) -> String {
    text(all, most(all))
}

fn text(all: &[Word], most: usize) -> String {
    let of = |k: Kind| -> Vec<&Word> { all.iter().filter(|w| w.kind == k).collect() };
    let mut out: Vec<String> = Vec::new();
    for (kind, head) in [
        (Kind::Late, "Late:"),
        (Kind::Stuck, "Standing still for two days or more:"),
        (Kind::UsedUp, "Budget used up:"),
        (Kind::Stood, "Still to do?"),
    ] {
        let these = of(kind);
        if these.is_empty() {
            continue;
        }
        out.push(head.into());
        for w in these.iter().take(most) {
            out.push(week::line(&w.title, &w.what));
        }
        if these.len() > most {
            out.push(format!("- and {} more", these.len() - most));
        }
    }
    out.join("\n")
}

impl Core {
    /// What is late, stuck or used up and has not been said to him yet, the late first. The caller holds the plan's lock, and
    /// marks what its message names in that message's frame ([`named`], [`Core::plan_words_said`]).
    pub(crate) fn plan_owed_words(&self) -> Result<Vec<Word>> {
        let all = graph::all_shown(&self.store, &self.kernel)?;
        let now = self.kernel.now_ms();
        let book: Book = self.store.get_meta(SAID)?.unwrap_or_default();
        let unsaid = |k: &String| !book.said.get(k).is_some_and(|s| self.is_said(&s.post));
        let blocked = self.blocked_now(&all);
        let (shelves, stages) = self.record_shelves(&all, &[]);
        let his = |t: &&TaskRecord| is_open_task(t, &shelves);
        let mut out: Vec<Word> = Vec::new();
        for t in all.iter().filter(his) {
            // Of what he only keeps nothing is said (`help::Help`).
            let help = super::more::get(&self.store, &t.id)?.help;
            if ToDo::of(&t.owner) != ToDo::Theseus && help.is_some_and(|h| h.keeps()) {
                continue;
            }
            let paused = stages.get(&t.id).is_some_and(|s| s.stage == Stage::Paused);
            let late = t.due_at_ms.filter(|_| next::late(t, now) && !paused);
            // Stood so as the daily look first found it, and still for the same reason.
            let stuck = blocked.get(&t.id).filter(|line| {
                let had = book.blocked.get(&t.id);
                had.is_some_and(|h| h.line == **line && h.since_ms + STUCK_MS <= now)
            });
            let since = || {
                book.blocked
                    .get(&t.id)
                    .map_or(0, |h| h.since_ms)
                    .to_string()
            };
            let mut said: Vec<(String, String)> = Vec::new();
            if let Some(d) = late {
                let what = format!("it was due {}", super::stage::day(d, now));
                said.push((key(Kind::Late, &t.id, &d.to_string()), what));
            }
            if let Some(line) = stuck {
                said.push((key(Kind::Stuck, &t.id, &since()), line.clone()));
            }
            let kind = if late.is_some() {
                Kind::Late
            } else {
                Kind::Stuck
            };
            // One line for a task, whatever there is to say of it.
            if said.iter().any(|(k, _)| unsaid(k)) {
                let (keys, what): (Vec<_>, Vec<_>) = said.into_iter().unzip();
                out.push(Word {
                    kind,
                    id: t.id.clone(),
                    title: t.title.clone(),
                    what: what.join(". "),
                    keys,
                });
            }
        }
        let yours = |t: &&TaskRecord| {
            let stands = stages.get(&t.id).map(|s| s.stage);
            let still = t.due_at_ms.is_none() && t.updated_at_ms + STOOD_MS <= now;
            // One that he said to just keep is not brought up; one that is kept because he gave no answer is.
            let kept = || {
                let help = super::more::get(&self.store, &t.id)
                    .unwrap_or_default()
                    .help;
                help.is_some_and(|h| h.keeps() && h.by != HelpBy::Nobody)
            };
            still && stands == Some(Stage::WithYou) && !kept()
        };
        let mut stood: Vec<&TaskRecord> = all.iter().filter(his).filter(yours).collect();
        stood.sort_by_key(|t| t.updated_at_ms);
        out.extend(stood.into_iter().map(|t| Word {
            kind: Kind::Stood,
            id: t.id.clone(),
            title: t.title.clone(),
            what: format!(
                "it has stood since {}. Is it still yours, shall Theseus do it, or won't it be done?",
                super::stage::day(t.updated_at_ms, now)
            ),
            keys: vec![key(Kind::Stood, &t.id, &t.version.to_string())],
        }));
        for p in all
            .iter()
            .filter(|p| super::is_project(p) && !p.state.is_closed())
        {
            let Some(takes) = super::more::get(&self.store, &p.id)?.takes else {
                continue;
            };
            let info = super::takes::info_of(&self.store, &all, &p.id)?;
            if let Some(i) = info.filter(theseus_protocol::projects::TakesInfo::used_up) {
                out.push(Word {
                    kind: Kind::UsedUp,
                    id: p.id.clone(),
                    title: p.title.clone(),
                    what: format!(
                        "{} of {} spent. Theseus takes no more of its tasks until you give it another",
                        theseus_kernel::usd(i.spent_micros),
                        theseus_kernel::usd(i.budget_micros)
                    ),
                    keys: vec![key(Kind::UsedUp, &p.id, &takes.id)],
                });
            }
        }
        out.retain(|w| w.keys.iter().any(unsaid));
        out.sort_by_key(|w| w.kind);
        // Those that have stood are last, the longest first: one a day.
        let others = out.iter().filter(|w| w.kind != Kind::Stood).count();
        out.truncate(others + 1);
        Ok(out)
    }

    /// Whether the message `post` has told him, or still may: one that ended without reaching him has not.
    fn is_said(&self, post: &str) -> bool {
        let a = self.kernel.outbox_action(post).ok().flatten();
        a.is_some_and(|a| !matches!(a.state, ActionState::Failed | ActionState::Cancelled))
    }

    /// The tasks of his that stand blocked now, each with its line; but for those whose project has used up its budget, which
    /// the project says, once, and not each of them; and for what Theseus noted for itself, which waits for nobody (build 318).
    fn blocked_now(&self, all: &[TaskRecord]) -> BTreeMap<String, String> {
        let (shelves, stages) = self.record_shelves(all, &[]);
        let tree = super::stage::Tree::of(all);
        let not_told = |t: &TaskRecord| {
            let kept = super::doing::get(&self.store, &t.id).ok().flatten();
            matches!(
                self.with_reads(|r| r.why(&tree, t, kept.as_ref())),
                Why::Spent(_) | Why::Noted
            )
        };
        (all.iter().filter(|t| is_open_task(t, &shelves)))
            .filter_map(|t| Some((t, stages.get(&t.id)?)))
            .filter(|(t, s)| s.stage == Stage::Blocked && !not_told(t))
            .map(|(t, s)| (t.id.clone(), s.line.clone()))
            .collect()
    }

    /// The daily look, for the frame of its message: `words`, those the message names ([`named`]), are said by `post`, and what
    /// stands blocked now has stood so since it was first found. It is written also on a day with nothing to say, with no words.
    pub(crate) fn plan_words_said(
        &self,
        words: &[Word],
        post: &str,
    ) -> Result<theseus_store::NewRecord> {
        let mut book: Book = self.store.get_meta(SAID)?.unwrap_or_default();
        let all = graph::all_shown(&self.store, &self.kernel)?;
        let open = |id: &str| all.iter().any(|t| t.id == id && !t.state.is_closed());
        // What was said of a task that has ended is forgotten.
        (book.said).retain(|k, _| k.split(':').nth(1).is_some_and(open));
        let at_ms = self.kernel.now_ms();
        for k in words.iter().flat_map(|w| &w.keys) {
            let post = post.to_string();
            book.said.insert(k.clone(), Said { post, at_ms });
        }
        let had = std::mem::take(&mut book.blocked);
        for (id, line) in self.blocked_now(&all) {
            let since_ms = (had.get(&id).filter(|h| h.line == line)).map_or(at_ms, |h| h.since_ms);
            book.blocked.insert(id, Stood { line, since_ms });
        }
        meta(SAID, &book)
    }

    /// The driver's tick: once a day, from the hour of the morning note on.
    pub(crate) fn tell_plan_if_due(&self) {
        let now = self.kernel.now_ms();
        let here = crate::wake::local(now);
        if here.hour < self.cfg.initiative.morning_hour {
            return;
        }
        let day = format!("{:04}-{:02}-{:02}", here.year, here.month, here.day);
        let told = |c: &Self| {
            let last = c.told_day.lock().unwrap_or_else(|e| e.into_inner());
            last.as_deref() == Some(day.as_str())
        };
        // Where a morning note may still go today, it is in that one, and in no message of its own.
        if told(self) || self.morning_tells() {
            return;
        }
        {
            let mut last = self.told_day.lock().unwrap_or_else(|e| e.into_inner());
            if last.as_deref() == Some(day.as_str()) {
                return;
            }
            // Where he has no direct messages yet, it waits for them; what came while the daemon was down is said now.
            if !self.runner.place_rule.owner_dm_bound() {
                return;
            }
            *last = Some(day.clone());
        }
        let done = self.store.get_meta::<String>(LOOKED).ok().flatten();
        if done.as_deref() == Some(day.as_str()) {
            return;
        }
        if let Err(e) = self.tell_plan(&day) {
            tracing::warn!(error = %format!("{e:#}"), "what is late or stuck was not said today");
        }
    }

    fn tell_plan(&self, day: &str) -> Result<()> {
        let _plan = self.store.lock_task(LOCK);
        let owed = self.plan_owed_words()?;
        let said = named(&owed);
        let mut records = vec![meta(LOOKED, &day)?];
        let mut post = None;
        if !said.is_empty() {
            let text = words(&owed);
            let (a, more) =
                (self.outbox).stage_to_operator(None, json!({"kind": "notice", "text": text}))?;
            records.extend(more);
            post = Some(a);
        }
        let by = post.as_ref().map_or("", |a| a.correlation_id.as_str());
        records.push(self.plan_words_said(&said, by)?);
        self.store.append(&records)?;
        if let Some(a) = &post {
            self.outbox.posted(a);
        }
        Ok(())
    }
}

/// The record of a daily look that found `ids` standing as they do now, at `since_ms`.
#[cfg(test)]
pub(crate) fn stood_since(core: &Core, ids: &[&String], since_ms: u64) -> theseus_store::NewRecord {
    let mut book: Book = core.store.get_meta(SAID).unwrap().unwrap_or_default();
    let all = graph::all_shown(&core.store, &core.kernel).unwrap();
    let now = core.blocked_now(&all);
    for id in ids {
        let line = now[*id].clone();
        book.blocked.insert((*id).clone(), Stood { line, since_ms });
    }
    meta(SAID, &book).unwrap()
}

/// Whether a daily look finds `id` standing blocked.
#[cfg(test)]
pub(crate) fn stands_blocked(core: &Core, id: &str) -> bool {
    let all = graph::all_shown(&core.store, &core.kernel).unwrap();
    core.blocked_now(&all).contains_key(id)
}

/// A task of his that has not ended, with no run of its own.
fn is_open_task(t: &TaskRecord, shelves: &BTreeMap<String, Shelf>) -> bool {
    let shown = shelves.get(&t.id).is_some_and(|s| *s != Shelf::Agents);
    t.kind == TaskKind::Item && t.session.is_none() && !t.state.is_closed() && shown
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One message for all of it, by kind, with what is over ten counted.
    #[test]
    fn several_are_said_in_one_message() {
        let w = |kind, title: &str, what: &str| Word {
            kind,
            id: "tsk_1".into(),
            title: title.into(),
            what: what.into(),
            keys: vec![],
        };
        assert_eq!(words(&[]), "");
        let mut all = vec![
            w(Kind::Late, "Chart the reef", "it was due Fri 18 Dec"),
            w(
                Kind::Stuck,
                "Order the rope",
                "Blocked by “Measure the rope”",
            ),
        ];
        assert_eq!(
            words(&all),
            "Late:\n- “Chart the reef”: it was due Fri 18 Dec\nStanding still for two days or more:\n- “Order the rope”: \
             Blocked by “Measure the rope”"
        );
        all.extend((0..11).map(|_| w(Kind::Late, "Paint", "it was due Mon 14 Dec")));
        assert!(words(&all).contains("- and 2 more"));
        // Those that are only counted are said another day.
        assert_eq!(named(&all).len(), 11);
        // And one message holds what it names, whatever they are called.
        for w in &mut all {
            w.title = "Harbour ".repeat(25);
            w.what = "it waits for the tide ".repeat(12);
        }
        assert!(week::fits(&words(&all)) && named(&all).len() < 11);
    }
}

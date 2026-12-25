//! **What is late or stuck, said once** (issue 157): one message in the owner's direct messages, at the hour of the morning
//! note, and in that note where one goes (`initiative/morning_day.rs`), that names what became late, what has stood blocked for two days, and which project's budget is used up. A day with
//! nothing new says nothing, and no model is asked.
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
use theseus_protocol::stage::Stage;
use theseus_protocol::tasks::{TaskKind, TaskRecord};
use theseus_protocol::work::shelf::Shelf;

use super::acts::LOCK;
use super::kept::meta;
use super::next;
use crate::rpc::Core;
use crate::task_graph as graph;

const SAID: &str = "plan.said";
/// The day it was looked at last.
pub(crate) const LOOKED: &str = "plan.told_day";
/// For how long a task stands blocked before it is said to be stuck.
const STUCK_MS: u64 = 2 * super::week::DAY_MS;
/// For how long a task of his stands untouched before it is brought up.
const STOOD_MS: u64 = 30 * super::week::DAY_MS;
/// The most named of each kind; the rest are counted.
const NAMED: usize = 10;

/// What was said, by what it is about ([`Word::key`]): the message that said it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Said {
    post: String,
    at_ms: u64,
}

/// One thing that is to be said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Word {
    pub kind: Kind,
    pub id: String,
    pub title: String,
    /// Since when, or why.
    pub what: String,
    /// What makes it the same thing said again: its date, its version, or which budget.
    pub of: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Late,
    Stuck,
    UsedUp,
    /// His, with no date, and untouched for a month.
    Stood,
}

impl Word {
    fn key(&self) -> String {
        let kind = match self.kind {
            Kind::Late => "late",
            Kind::Stuck => "stuck",
            Kind::UsedUp => "used_up",
            Kind::Stood => "stood",
        };
        format!("{kind}:{}:{}", self.id, self.of)
    }
}

/// The message, a line for each thing; empty for nothing.
pub fn words(all: &[Word]) -> String {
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
        for w in these.iter().take(NAMED) {
            out.push(format!("- \u{201c}{}\u{201d}: {}", w.title, w.what));
        }
        if these.len() > NAMED {
            out.push(format!("- and {} more", these.len() - NAMED));
        }
    }
    out.join("\n")
}

impl Core {
    /// What is late, stuck or used up and has not been said to him yet, the late first. The caller holds the plan's lock, and
    /// marks what it says in the frame of its message ([`Core::plan_words_said`]).
    pub(crate) fn plan_owed_words(&self) -> Result<Vec<Word>> {
        let all = graph::all_shown(&self.store, &self.kernel)?;
        let now = self.kernel.now_ms();
        let said: BTreeMap<String, Said> = self.store.get_meta(SAID)?.unwrap_or_default();
        let (shelves, stages) = self.record_shelves(&all, &[]);
        let his = |t: &&TaskRecord| {
            let shown = shelves.get(&t.id).is_some_and(|s| *s != Shelf::Agents);
            t.kind == TaskKind::Item && t.session.is_none() && !t.state.is_closed() && shown
        };
        let mut out: Vec<Word> = Vec::new();
        for t in all.iter().filter(his) {
            let word = |kind, what: String, of: String| Word {
                kind,
                id: t.id.clone(),
                title: t.title.clone(),
                what,
                of,
            };
            let paused = stages.get(&t.id).is_some_and(|s| s.stage == Stage::Paused);
            if let Some(d) = t.due_at_ms.filter(|_| next::late(t, now) && !paused) {
                let since = format!("it was due {}", super::stage::day(d, now));
                out.push(word(Kind::Late, since, d.to_string()));
                continue;
            }
            let blocked = stages.get(&t.id).filter(|s| s.stage == Stage::Blocked);
            if let Some(s) = blocked.filter(|_| t.updated_at_ms + STUCK_MS <= now) {
                out.push(word(Kind::Stuck, s.line.clone(), t.version.to_string()));
            }
        }
        let yours = |t: &&TaskRecord| {
            let stands = stages.get(&t.id).map(|s| s.stage);
            let still = t.due_at_ms.is_none() && t.updated_at_ms + STOOD_MS <= now;
            still && stands == Some(Stage::WithYou)
        };
        let mut stood: Vec<&TaskRecord> = all.iter().filter(his).filter(yours).collect();
        stood.sort_by_key(|t| t.updated_at_ms);
        let stood = stood.into_iter().map(|t| Word {
            kind: Kind::Stood,
            id: t.id.clone(),
            title: t.title.clone(),
            what: format!(
                "it has stood since {}. Is it still yours, shall Theseus do it, or won't it be done?",
                super::stage::day(t.updated_at_ms, now)
            ),
            of: t.version.to_string(),
        });
        // One that is late is said to be that.
        let late: Vec<String> = out.iter().map(|w| w.id.clone()).collect();
        out.extend(stood.filter(|w| !late.contains(&w.id)));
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
                    of: takes.id,
                });
            }
        }
        out.retain(|w| !said.get(&w.key()).is_some_and(|s| self.is_said(&s.post)));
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

    /// `words` said by the message `post`, for that message's own frame. What was said of a task that has ended is forgotten.
    pub(crate) fn plan_words_said(
        &self,
        words: &[Word],
        post: &str,
    ) -> Result<theseus_store::NewRecord> {
        let mut said: BTreeMap<String, Said> = self.store.get_meta(SAID)?.unwrap_or_default();
        let open = |id: &str| {
            let t = graph::get(&self.store, id).ok().flatten();
            t.is_some_and(|t| !t.state.is_closed())
        };
        said.retain(|k, _| k.split(':').nth(1).is_some_and(open));
        let at_ms = self.kernel.now_ms();
        for w in words {
            let post = post.to_string();
            said.insert(w.key(), Said { post, at_ms });
        }
        meta(SAID, &said)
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
        let mut records = vec![meta(LOOKED, &day)?];
        let mut post = None;
        if !owed.is_empty() {
            let body = json!({"kind": "notice", "text": words(&owed)});
            let (a, more) = self.outbox.stage_to_operator(None, body)?;
            records.push(self.plan_words_said(&owed, &a.correlation_id)?);
            records.extend(more);
            post = Some(a);
        }
        self.store.append(&records)?;
        if let Some(a) = &post {
            self.outbox.posted(a);
        }
        Ok(())
    }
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
            of: "7".into(),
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
        assert_eq!(all[0].key(), "late:tsk_1:7");
    }
}

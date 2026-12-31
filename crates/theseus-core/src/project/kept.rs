//! What is kept beside the records of what the owner plans, in META (issue 157): what an act changed so that it can be
//! given back, what he is told of another hand's acts, and whose words a goal is. New keys with payloads of their own: no stored record changes shape.

use std::collections::BTreeMap;

use anyhow::Result;
use serde::{Deserialize, Serialize};
use theseus_protocol::plan::{PlanChange, PlanLine, PlanMore};
use theseus_protocol::stage::ToDo;
use theseus_protocol::tasks::{TaskKind, TaskRecord, TaskState};
use theseus_store::{kinds, NewRecord};

use super::more::Order;
use crate::store::Store;

/// What `owed` keeps.
const OWED: &str = "plan.owed";
pub(super) const UNDO: &str = "plan.undo:";
/// What was changed by another hand than his: one record, the newest last.
pub(super) const CHANGES: &str = "plan.changes";
pub(super) const MARKS: &str = "plan.marks:";
/// What a line of what changed says of a task that is Theseus's now.
pub(super) const THESEUS_DOES: &str = "Theseus's to do";
/// Whose words, when they are his.
pub const HIS: &str = "owner";
/// The most of his own words, added to a task, that the line about it shows, in characters.
const HIS_WORDS_SHOWN: usize = 160;

/// What a plan's act may change in a record, and whose words it holds: an undo gives back these and nothing else, and only
/// in a task that is as the act left it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Side {
    pub(super) title: String,
    objective: String,
    acceptance: Vec<String>,
    pub(super) state: TaskState,
    pub(super) parent: Option<String>,
    deps: Vec<String>,
    due_at_ms: Option<u64>,
    /// Whose it is to do; none in what was kept before a task had that.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    owner: Option<String>,
    pub(super) title_by: Option<String>,
    pub(super) marks: Marks,
    /// What it has beside its record (`more.rs`).
    #[serde(default, skip_serializing_if = "PlanMore::is_empty")]
    pub(super) more: PlanMore,
}

impl Side {
    fn of(t: &TaskRecord, title_by: Option<String>, marks: Marks, more: PlanMore) -> Self {
        Self {
            title: t.title.clone(),
            objective: t.objective.clone(),
            acceptance: t.acceptance.clone(),
            state: t.state,
            parent: t.parent.clone(),
            deps: t.deps.clone(),
            due_at_ms: t.due_at_ms,
            owner: Some(t.owner.clone()),
            title_by,
            marks,
            more,
        }
    }

    /// What was said of when it reminds him; that a date moves its reminder along is no such word.
    fn reminder(&self) -> Option<theseus_protocol::help::RemindAt> {
        use theseus_protocol::help::RemindAt::Before;
        let r = self.more.help.as_ref()?.remind?;
        Some(match r {
            Before { slot, .. } => Before { slot, at_ms: 0 },
            r => r,
        })
    }

    /// `t` as the store has it, with its marks.
    pub(super) fn read(store: &Store, t: &TaskRecord) -> Result<Self> {
        let title = store.get_meta::<String>(&crate::task_graph::title_by_key(&t.id))?;
        let title = title.filter(|m| !m.is_empty());
        let more = super::more::get(store, &t.id)?;
        Ok(Self::of(t, title, marks(store, &t.id)?, more))
    }

    /// The same plan, by every act on it: that work on it began or stopped is none.
    pub(super) fn alike(&self, now: &Self) -> bool {
        let coarse = |s: TaskState| match s {
            TaskState::Accepted | TaskState::InProgress => TaskState::Accepted,
            s => s,
        };
        coarse(self.state) == coarse(now.state)
            && Self {
                state: now.state,
                owner: self.owner.clone().or_else(|| now.owner.clone()),
                // What looking into it found is nobody's act on the plan.
                more: PlanMore {
                    found: now.more.found.clone(),
                    ..self.more.clone()
                },
                // A yes to it is no change of it.
                marks: Marks {
                    yes: now.marks.yes.clone(),
                    ..self.marks.clone()
                },
                ..self.clone()
            } == *now
    }

    /// Whose the words are that stand as they stood in `was`.
    pub(super) fn words_of(&mut self, was: &Self) {
        if self.title == was.title {
            self.title_by.clone_from(&was.title_by);
        }
        if self.objective == was.objective {
            self.marks.objective.clone_from(&was.marks.objective);
        }
        if self.acceptance == was.acceptance {
            self.marks.acceptance.clone_from(&was.marks.acceptance);
        }
    }

    /// These again in `t`, where the acts that left `after` changed them: work that has begun since goes on.
    pub(super) fn put_back(&self, after: &Self, t: &mut TaskRecord) {
        fn set<T: Clone + PartialEq>(at: &mut T, was: &T, after: &T) {
            if was != after {
                at.clone_from(was);
            }
        }
        set(&mut t.title, &self.title, &after.title);
        set(&mut t.objective, &self.objective, &after.objective);
        set(&mut t.acceptance, &self.acceptance, &after.acceptance);
        set(&mut t.state, &self.state, &after.state);
        set(&mut t.parent, &self.parent, &after.parent);
        set(&mut t.deps, &self.deps, &after.deps);
        set(&mut t.due_at_ms, &self.due_at_ms, &after.due_at_ms);
        if let (Some(was), Some(after)) = (&self.owner, &after.owner) {
            set(&mut t.owner, was, after);
        }
    }

    /// Whose it is to do, in words (`“A” is …`); none where nobody said.
    fn whose(&self) -> Option<&'static str> {
        match ToDo::of(self.owner.as_deref().unwrap_or_default()) {
            ToDo::Theseus => Some(THESEUS_DOES),
            ToDo::His => Some("yours to do"),
            ToDo::Unsaid => None,
        }
    }

    /// What he said himself that `now` has after the goal as it was, when that is all that changed of the goal: said of
    /// it, in the words of its line.
    fn his_words_after(&self, now: &Self) -> Option<String> {
        let his = now.marks.objective.as_deref() == Some(HIS);
        let more = (now.objective.strip_prefix(&self.objective)).filter(|_| his)?;
        let more = more.strip_prefix(';').unwrap_or(more);
        let from = now.objective.len() - more.len();
        (!more.trim().is_empty()).then(|| his_words(GOAL, &now.objective, from))
    }

    /// The same of what done means: a line of his more, and every other as it was.
    fn his_line_after(&self, now: &Self) -> Option<String> {
        let his = now.marks.acceptance.as_deref() == Some(HIS);
        let (line, kept) = now.acceptance.split_last().filter(|_| his)?;
        (kept == self.acceptance).then(|| his_words(DONE, line, 0))
    }

    /// What became of a task between `self` and `now`, in the words of its own line (`“A” is …`); none for nothing.
    /// `place` says where a parent's id is.
    pub(super) fn became(
        &self,
        now: &Self,
        kind: TaskKind,
        place: &dyn Fn(Option<&str>) -> String,
    ) -> Option<String> {
        let mut out: Vec<String> = Vec::new();
        let named = |t: &str| format!("\u{201c}{t}\u{201d}");
        if self.title != now.title {
            out.push(format!("called {} now", named(&now.title)));
        }
        if self.state != now.state {
            match (self.state.is_closed(), now.state.is_closed()) {
                (true, false) => out.push("open again".into()),
                (_, true) if kind == TaskKind::Project => {
                    out.push(format!("closed as {}", ended(now.state)));
                }
                // Said last: it is a sentence's own verb.
                (_, true) if now.state == TaskState::Abandoned => {}
                (_, true) => out.push(ended(now.state).into()),
                _ if now.state == TaskState::Suspended => out.push("paused".into()),
                _ if self.state == TaskState::Suspended => out.push("not paused any more".into()),
                // Ended and opened again by the same turn: what had been begun is not.
                _ if now.state == TaskState::InProgress => out.push("begun".into()),
                _ => out.push("not begun any more".into()),
            }
        }
        if self.parent != now.parent {
            out.push(format!("{} now", place(now.parent.as_deref())));
        }
        if self.due_at_ms != now.due_at_ms {
            out.push(match now.due_at_ms {
                Some(d) => format!("due {} now", date(d)),
                None => "without a date now".into(),
            });
        }
        let given = self.more.given != now.more.given;
        let theseus = now.whose() == Some(THESEUS_DOES);
        if let Some(g) = now.more.given.as_ref().filter(|_| given) {
            out.push(format!("with {} now", g.said()));
        } else if given && !theseus && self.owner == now.owner && !now.state.is_closed() {
            out.push("yours to do again".into());
        }
        // Who has it says whose it is.
        let whose = !given || now.more.given.is_none();
        if whose && self.owner.is_some() && self.owner != now.owner {
            let whose = now.whose().unwrap_or("nobody's in particular");
            out.push(format!("{whose} now"));
        }
        out.extend(more_became(&self.more, &now.more));
        out.extend(super::acts::help::became(
            &self.more,
            &now.more,
            (now.due_at_ms, now.whose() == Some(THESEUS_DOES)),
            now.state == TaskState::Suspended,
        ));
        let (his, line) = (self.his_words_after(now), self.his_line_after(now));
        let goal = his.is_none() && self.objective != now.objective;
        let done = line.is_none() && self.acceptance != now.acceptance;
        out.extend(his.into_iter().chain(line));
        let others: Vec<&str> = [
            (GOAL, goal),
            (DONE, done),
            ("what it waits for", self.deps != now.deps),
            ("its notes", self.more.notes != now.more.notes),
            ("its links", self.more.links != now.more.links),
        ]
        .into_iter()
        .filter_map(|(what, moved)| moved.then_some(what))
        .collect();
        if !others.is_empty() {
            out.push(format!("changed in {}", others.join(" and ")));
        }
        let wont = kind != TaskKind::Project
            && self.state != now.state
            && now.state == TaskState::Abandoned;
        let wont = wont.then_some(theseus_protocol::plan::DROP.past);
        match (out.is_empty(), wont) {
            (true, wont) => wont.map(String::from),
            (false, None) => Some(out.join(", ")),
            (false, Some(wont)) => Some(format!("{}, and {wont}", out.join(", "))),
        }
    }
}

const GOAL: &str = "what it is for";
const DONE: &str = "what done means";

/// That his own words, `whole` from its byte `from` on, were added to `what`, and the words: masked as he wrote them, and only
/// then put on one line and cut, since a value whose whitespace has changed is one that no later mask knows. While a value is
/// still loading no mask knows it at all, and one too short is never masked: then the words are left out, wherever in
/// `whole` or in the line shown it is.
fn his_words(what: &str, whole: &str, from: usize) -> String {
    let said = format!("changed by your own words, added to {what}");
    let cuts = crate::scrub::Cuts::live();
    if !cuts.settled() || crate::scrub::holds_unmaskable(whole) {
        return said;
    }
    // From after a value that began before his words, if one does.
    let words = cuts.mask(&whole[cuts.after(whole, from)..]);
    let line: Vec<&str> = words.text().split_whitespace().collect();
    let line = line.join(" ");
    // One line can hold a short value that his line breaks kept apart.
    if crate::scrub::holds_unmaskable(&line) {
        return said;
    }
    let cut = crate::scrub::safe::head_marked(&line, HIS_WORDS_SHOWN);
    let shown = format!("{said}: \u{201c}{cut}\u{201d}");
    // The cut's ellipsis, and the quotes, can end a short value: the excerpt is checked as it is shown.
    if crate::scrub::holds_unmaskable(&shown) {
        return said;
    }
    shown
}

/// `2026-12-25`, by the daemon's clock.
fn date(ms: u64) -> String {
    let l = crate::wake::local(ms);
    format!("{}-{:02}-{:02}", l.year, l.month, l.day)
}

/// What became of what a task has beside its record, in the words of its own line (`“A” is …`).
fn more_became(was: &PlanMore, now: &PlanMore) -> Vec<String> {
    let mut out = Vec::new();
    if was.priority != now.priority {
        out.push(match now.priority {
            Some(p) => format!("of priority \u{201c}{}\u{201d} now", p.word()),
            None => "without a priority now".into(),
        });
    }
    if was.start_at_ms != now.start_at_ms {
        out.push(match now.start_at_ms {
            Some(s) => format!("not to begin before {} now", date(s)),
            None => "without a start date now".into(),
        });
    }
    if was.takes != now.takes {
        out.push(match &now.takes {
            Some(t) => format!(
                "worked on by Theseus by itself now, {} at a time, for up to {} in all",
                match t.at_once {
                    1 => "1 task".to_string(),
                    n => format!("{n} tasks"),
                },
                theseus_kernel::usd(t.budget_micros)
            ),
            None => "one from which Theseus takes no more tasks by itself; what it has begun goes on, within its own budget".into(),
        });
    }
    out
}

/// An end in a word.
pub(super) fn ended(s: TaskState) -> &'static str {
    match s {
        TaskState::Done => "done",
        TaskState::Failed => "failed",
        _ => theseus_protocol::plan::DROP.state,
    }
}

/// What the plan keeps of a task beside its record. Whose words the goal and what done means are, apart: a session's, or
/// his; absent, the record's own origin says.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Marks {
    /// How many acts have changed it: work on it (a claim, a run) is none, so an undo knows whether the plan is as it left
    /// it, also where somebody changed it and changed it back.
    #[serde(default)]
    pub rev: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub objective: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub acceptance: Option<String>,
    /// His yes for a project's next task: what he said it to, whole ([`said_yes_to`]). Whatever changes any of that but his own
    /// hand, makes it a yes to something else.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub yes: Option<String>,
    /// The conversations whose words went into its notes and links: their labels go with these into a run.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub noted_by: Vec<String>,
}

/// The mark of all that a run of `t` is told and of all that says when it may begin, in the place it is: what a yes is to.
pub fn said_yes_to(t: &TaskRecord, more: &PlanMore, place: &str) -> String {
    use sha2::{Digest, Sha256};
    let all = serde_json::json!([
        t.title,
        t.objective,
        t.acceptance,
        t.due_at_ms,
        t.deps,
        more.start_at_ms,
        more.notes,
        more.links,
        place
    ]);
    hex::encode(&Sha256::digest(all.to_string().as_bytes())[..16])
}

/// Whether he has said yes to `t` as it is now, in `place`, for a project's next task. What he never said it of is asked about.
pub fn has_yes(store: &Store, t: &TaskRecord, place: &str) -> Result<bool> {
    let Some(yes) = marks(store, &t.id)?.yes else {
        return Ok(false);
    };
    Ok(yes == said_yes_to(t, &super::more::get(store, &t.id)?, place))
}

pub fn marks(store: &Store, task: &str) -> Result<Marks> {
    Ok(store
        .get_meta::<Marks>(&format!("{MARKS}{task}"))?
        .unwrap_or_default())
}

/// Whose the goal is, and whose what done means is.
pub fn goal_hands(
    store: &Store,
    t: &TaskRecord,
) -> Result<(crate::content::Hand, crate::content::Hand)> {
    use crate::content::Hand;
    let by = marks(store, &t.id)?;
    let origin = || match (t.is_owners(), t.origin.session.is_empty()) {
        (true, _) => Hand::Owner,
        (false, false) => Hand::Model(t.origin.session.clone()),
        (false, true) => Hand::Unproven(None),
    };
    let of = |s: &Option<String>| match s.as_deref() {
        None => origin(),
        Some(HIS) => Hand::Owner,
        Some(s) => Hand::Model(s.to_string()),
    };
    Ok((of(&by.objective), of(&by.acceptance)))
}

/// What an act changed, or all the acts of one turn, so that it can be given back in one press.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(super) struct Undoing {
    pub(super) entries: Vec<UndoOne>,
    /// How many acts it holds.
    #[serde(default)]
    pub(super) acts: u32,
    /// Every task these acts dropped, also one that was opened again since.
    #[serde(default)]
    pub(super) dropped: std::collections::BTreeSet<String>,
    /// What was Theseus's already and was given it again: its words are as they were, and he is told all the same.
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub(super) again: std::collections::BTreeSet<String>,
    /// His order of a place, before these acts and after them, each with its count.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) orders: BTreeMap<String, (Order, Order)>,
    /// The tasks that were put in it, and where, in words.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) placed: BTreeMap<String, String>,
    pub(super) done: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct UndoOne {
    pub(super) id: String,
    pub(super) kind: TaskKind,
    /// None for a task the act made.
    pub(super) before: Option<Side>,
    pub(super) after: Side,
}

impl Undoing {
    /// Words that a turn puts back as they were before it (`had`: what it did before this) are again whose they were.
    pub(super) fn words_put_back(&mut self, had: &Undoing) {
        for e in &mut self.entries {
            let first = had.entries.iter().find(|x| x.id == e.id);
            let whole = first.filter(|x| e.before.as_ref().is_some_and(|b| x.after.alike(b)));
            if let Some(b) = whole.and_then(|x| x.before.as_ref()) {
                e.after.words_of(b);
            }
        }
    }

    /// `later`'s changes with these before them: for each task what it was before the first and what it is after the
    /// last. Where somebody else changed a task in between, what it was is what they left: an undo never goes behind
    /// another's change.
    pub(super) fn take(&mut self, later: Undoing) {
        self.acts += 1;
        self.again.extend(later.again.iter().cloned());
        self.placed.extend(later.placed.clone());
        for (place, (was, now)) in &later.orders {
            match self.orders.get_mut(place).filter(|(_, at)| at == was) {
                Some((_, at)) => at.clone_from(now),
                // Somebody else changed it in between: an undo never goes behind that.
                None => {
                    self.orders
                        .insert(place.clone(), (was.clone(), now.clone()));
                }
            }
        }
        for e in &later.entries {
            let gone = |s: &Side| s.state == TaskState::Abandoned;
            // One the turn made itself, and nobody has touched since, is taken back by it, and is no loss.
            let made = self.entries.iter().any(|x| {
                let same = e.before.as_ref().is_some_and(|b| x.after.alike(b));
                x.id == e.id && x.before.is_none() && same
            });
            if !made && gone(&e.after) && e.before.as_ref().is_some_and(|b| !gone(b)) {
                self.dropped.insert(e.id.clone());
            }
        }
        for e in later.entries {
            // Work that began or stopped between two acts is neither's: no undo takes it back.
            if let Some(x) = self.entries.iter_mut().find(|x| x.id == e.id) {
                let begun = e.before.as_ref().filter(|b| x.after.alike(b));
                let mine = x.before.as_mut().filter(|b| b.state == x.after.state);
                if let Some((was, now)) = mine.zip(begun) {
                    was.state = now.state;
                }
            }
            match self.entries.iter_mut().find(|x| x.id == e.id) {
                Some(x) if e.before.as_ref().is_some_and(|b| x.after.alike(b)) => x.after = e.after,
                Some(x) => *x = e,
                None => self.entries.push(e),
            }
        }
    }

    /// What he is told of it: what each task has become since the turn began, the same thing of several in one line.
    /// `more`: what is said beside whose a task is now, of the task as it is.
    pub(super) fn lines(
        &self,
        place: &dyn Fn(Option<&str>) -> String,
        more: &dyn Fn(&str, bool) -> String,
    ) -> Vec<PlanLine> {
        let mut out: Vec<PlanLine> = Vec::new();
        for e in &self.entries {
            let (what, title) = match &e.before {
                Some(b) => {
                    let given = b.owner != e.after.owner && !e.after.state.is_closed();
                    let more = match given {
                        true => more(&e.id, false),
                        false => String::new(),
                    };
                    let what = b.became(&e.after, e.kind, place);
                    (what.map(|w| w + &more), &b.title)
                }
                None if e.after.state == TaskState::Abandoned => (None, &e.after.title),
                None => {
                    let what = match e.kind {
                        TaskKind::Project => "a project now".to_string(),
                        _ => {
                            let at = place(e.after.parent.as_deref());
                            match at.strip_prefix("in ") {
                                Some(whole) => format!("added to {whole}"),
                                None => format!("added {at}"),
                            }
                        }
                    };
                    // Written down and given away in the one turn: who has it says whose it is.
                    let with = e
                        .after
                        .more
                        .given
                        .as_ref()
                        .map(|g| format!("with {}", g.said()));
                    let what = match with.as_deref().or(e.after.whose()) {
                        Some(whose) if e.kind.is_item() && !e.after.state.is_closed() => {
                            format!("{what}, and {whose}{}", more(&e.id, true))
                        }
                        _ => what,
                    };
                    // Made and finished in the one turn.
                    let what = match e.after.state.is_closed() {
                        true => format!("{what}, and {} already", ended(e.after.state)),
                        false => what,
                    };
                    (Some(what), &e.after.title)
                }
            };
            let Some(what) = what else { continue };
            let at = (out.iter().position(|l| l.what == what)).unwrap_or_else(|| {
                out.push(PlanLine {
                    what,
                    ..Default::default()
                });
                out.len() - 1
            });
            out[at].ids.push(e.id.clone());
            out[at].titles.push(title.clone());
        }
        out
    }
}

/// The projects and milestones, each at its version, whose reminders have still to follow an act: written with the act, and
/// taken off once they have. What stops between is done at the next start, and nothing else is: a reminder that he put off
/// or cancelled himself stays as he left it.
pub fn owed(store: &Store) -> Result<BTreeMap<String, u64>> {
    Ok(store.get_meta(OWED)?.unwrap_or_default())
}

pub fn owed_record(all: &BTreeMap<String, u64>) -> Result<NewRecord> {
    meta(OWED, all)
}

pub(super) fn undoing(store: &Store, id: &str) -> Result<Option<Undoing>> {
    store.get_meta(&format!("{UNDO}{id}"))
}

/// A task that a turn changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Did {
    pub id: String,
    /// The turn made it.
    pub new: bool,
    /// It is as the turn left it.
    pub as_left: bool,
    /// The turn said itself when it reminds him.
    pub reminds: bool,
}

/// What `turn` did to the plan; what he took back since too.
pub fn did(store: &Store, turn: &str) -> Result<Vec<Did>> {
    let base = super::acts::undo_of(turn);
    let (mut id, mut n) = (base.clone(), 1);
    let mut out: Vec<Did> = Vec::new();
    while let Some(u) = undoing(store, &id)? {
        for e in &u.entries {
            if out.iter().any(|d| d.id == e.id) {
                continue;
            }
            let t = crate::task_graph::get(store, &e.id)?;
            let now = t.map(|t| Side::read(store, &t)).transpose()?;
            out.push(Did {
                id: e.id.clone(),
                new: e.before.is_none(),
                as_left: now.is_some_and(|now| e.after.alike(&now)),
                reminds: e
                    .before
                    .as_ref()
                    .is_some_and(|b| b.reminder() != e.after.reminder()),
            });
        }
        n += 1;
        id = format!("{base}_{n}");
    }
    Ok(out)
}

/// The conversations the words of `t` came from: a run under it takes their marks.
pub fn words_from(store: &Store, t: &TaskRecord) -> Result<Vec<String>> {
    let (goal, done) = goal_hands(store, t)?;
    let title = crate::task_graph::title_hand(store, t)?;
    let mut from: Vec<String> = ([goal, done, title].into_iter())
        .filter_map(|h| match h {
            crate::content::Hand::Model(s) => Some(s),
            _ => None,
        })
        .collect();
    from.push(t.origin.session.clone());
    // And those whose words are in its notes and links.
    from.extend(marks(store, &t.id)?.noted_by);
    Ok(from)
}

/// What `turn` left behind that comes by itself (issue 167): a task it gave Theseus, or one of his with a date, which reminds
/// him. In the words of a promise that is kept.
pub fn comes(store: &Store, turn: &str, now_ms: u64) -> Result<Option<String>> {
    // The turn's last undo: what he took back is not coming.
    let base = super::acts::undo_of(turn);
    let (mut id, mut n, mut last) = (base.clone(), 1, None);
    while let Some(u) = undoing(store, &id)? {
        n += 1;
        id = format!("{base}_{n}");
        last = Some(u);
    }
    let Some(u) = last.filter(|u| !u.done) else {
        return Ok(None);
    };
    for id in u.entries.iter().map(|e| &e.id).chain(&u.again) {
        let Some(t) = crate::task_graph::get(store, id)? else {
            continue;
        };
        if t.state.is_closed() || t.state == TaskState::Suspended {
            continue;
        }
        let given = || -> Result<bool> {
            let d = super::doing::get(store, id)?;
            Ok(d.is_some_and(|d| d.turn.as_deref() == Some(turn)))
        };
        return Ok(Some(match ToDo::of(&t.owner) {
            ToDo::Theseus if given()? => format!("“{}” is Theseus's to do", t.title),
            ToDo::His if super::remind::reminds_at(store, &t)?.is_some_and(|d| d > now_ms) => {
                format!("“{}” has a reminder", t.title)
            }
            _ => continue,
        }));
    }
    Ok(None)
}

/// An undo's id as it is written, and with how many acts it was told where more may have come: `und_…:3`.
pub(super) fn undo_name(name: &str) -> (&str, Option<u32>) {
    let n = name.trim();
    match n.rsplit_once(':') {
        Some((id, acts)) => (id, acts.parse().ok()),
        None => (n, None),
    }
}

/// The closed projects an undo of `id` opens again, by their review's routine: it is stopped before that.
pub fn reviews_of(store: &Store, id: &str) -> Result<Vec<String>> {
    let Some(u) = undoing(store, undo_name(id).0)? else {
        return Ok(vec![]);
    };
    let mut out = Vec::new();
    for e in u.entries.iter().filter(|e| e.kind == TaskKind::Project) {
        let t = crate::task_graph::get(store, &e.id)?;
        out.extend(t.filter(|t| t.state.is_closed()).and_then(|t| t.review));
    }
    Ok(out)
}

pub(super) fn meta<T: Serialize>(key: &str, v: &T) -> Result<NewRecord> {
    NewRecord::json(kinds::META, Some(key), v)
}

/// The lines kept of what he knows already: the last ones, and all of the last weeks.
const LINES: usize = 300;
const KEPT_MS: u64 = 21 * 86_400_000;

/// What was changed by another hand than his, the oldest first. `reached`: whether the message with that id is with him; a
/// post that waits, or could not be delivered, has told him nothing.
pub fn changes(store: &Store, reached: &dyn Fn(&str) -> bool) -> Result<Vec<PlanChange>> {
    let mut all: Vec<PlanChange> = store.get_meta(CHANGES)?.unwrap_or_default();
    for c in &mut all {
        c.told = c.post.as_deref().is_some_and(reached);
    }
    Ok(all)
}

/// `changes`, written, without the old ones he knows of. One he has still to be told of never goes.
pub(super) fn changes_record(mut all: Vec<PlanChange>, now_ms: u64) -> Result<NewRecord> {
    let mut over = all.len().saturating_sub(LINES);
    all.retain(|c| {
        let goes = over > 0 && !c.news() && c.at_ms + KEPT_MS < now_ms;
        over -= usize::from(goes);
        !goes
    });
    meta(CHANGES, &all)
}

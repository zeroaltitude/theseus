//! The acts on what Theseus does about a task of his (issue 167; `theseus_protocol::help`): what he mentioned written down
//! ([`noted`]), kept, reminded of or looked into, his answer to the one question about it, and what is assumed of a kind of
//! thing. The rule, the check and the frame are the parent's.
//!
//! - **What is done about a task is his to say**: by his hand, or in his own words in a turn he began that read nothing of
//!   others (`Hand::is_his_word`). Nobody else sets it.
//! - **One question, one answer.** It is about the task as it stood when he was asked, and is taken once, under the plan's
//!   lock, whether by a press or in words. An answer is a part of what asked: the one Undo there takes both back.

use theseus_protocol::help::{
    self, Apart, Habit, HabitAnswer, Help, HelpBy, HelpChoice, HelpHow, PlanAsk, RemindAt, Slot,
};
use theseus_protocol::plan::{PlanAct, PlanChange, PlanMore, INBOX};
use theseus_protocol::plan_more::MorePatch;
use theseus_protocol::stage::{self, ToDo};
use theseus_protocol::tasks::{TaskKind, TaskRecord, TaskState};

use super::{broken, named, no, Asked, Desk, Hand, No, World, Written};
use crate::project::habits;
use crate::project::heard::offer::{before, kept_as};
use crate::project::heard::words::Wake;
use crate::project::kept::{changes, Side, UndoOne, Undoing};
use crate::project::look::{self, Ended, Looking, Looks};
use crate::project::planned::by_id;
use crate::project::remind::{due_id, still};
use crate::project::stage::at;

/// What of the help this act has changed so far, beside `PlanMore`.
#[derive(Default)]
pub(super) struct Helping {
    looks: Option<Looks>,
    habits: Option<Vec<Habit>>,
    /// The questions this answers: the change that asked, the task, and the answer in words.
    answers: Vec<(String, String, String)>,
    /// The change whose undo this goes into: an answer to its question.
    pub(super) folds: Option<String>,
    /// An undo that took back nothing but what is assumed.
    pub(super) only_habit: bool,
    /// What a look found is put on its task: no act on the plan, so what he may take back stays as it was.
    pub(super) found: bool,
    /// What a message of his named: he is told of it also where only a question is new.
    pub(super) notes: bool,
}

/// One thing of a message of his, to be written down; or one that the turn wrote down itself, to be asked about.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Noted {
    /// The task that is there; none for a new one.
    pub task: Option<String>,
    pub title: String,
    pub due_at_ms: Option<u64>,
    pub help: Help,
    /// Only this, of a task that stood on his list before: when he asks to be reminded of it.
    pub reminds: Option<RemindAt>,
    /// He asked to be reminded of a task that stood on his list, and named no time: this holds where it has no reminder yet.
    pub if_none: bool,
    /// The reminder that the turn set for it, by its execution and id: it is the task's own from now on, and that one goes.
    pub takes: Option<Wake>,
    /// What `help` goes by where it is assumed: it holds only while this still is.
    pub assumes: Option<HabitAnswer>,
    /// What he is asked about it, where nothing is assumed; none where nothing is asked.
    pub choices: Vec<HelpChoice>,
}

/// What a message of his named, written down and asked about in one frame, as Theseus's hand in the turn it began.
pub fn noted(
    w: &World<'_>,
    tasks: Vec<TaskRecord>,
    things: &[Noted],
    hand: &Hand,
) -> Result<Written, No> {
    let mut d = Desk::new(w, tasks, hand, &Asked::default());
    d.helping.notes = true;
    let mut asks: Vec<PlanAsk> = Vec::new();
    let mut taken: Vec<Wake> = Vec::new();
    for n in things {
        if n.if_none && d.reminds(n.task.as_deref())? {
            continue;
        }
        // He has chosen another time for it before, which stays: this one is a second reminder, and stays the conversation's.
        if let (Some(id), Some(w)) = (&n.task, &n.takes) {
            if d.chosen(id)?.is_some_and(|ms| ms != w.at_ms) {
                let second = Apart {
                    wake: w.id.clone(),
                    at_ms: w.at_ms,
                    held: false,
                };
                d.reminded_apart(id, Some(&second))?;
                continue;
            }
        }
        if let (Some(id), Some(r)) = (&n.task, n.reminds) {
            let open = by_id(&d.now, id).is_some_and(|t| !t.state.is_closed());
            if open && hand.is_his_word() {
                // One that he holds stays silent, and is not promised: then the reminder of the turn's stands.
                if d.help_to(id, HelpHow::Remind, Some(r)).is_ok() {
                    taken.extend(d.takes_wake(id, n.takes.as_ref())?);
                }
            }
            continue;
        }
        if let (Some(id), true) = (&n.task, n.help.apart.is_some()) {
            d.reminded_apart(id, n.help.apart.as_ref())?;
            continue;
        }
        let id = match &n.task {
            Some(id) => {
                // Ended, given away or answered since: nothing is asked of it.
                let t = by_id(&d.now, id).filter(|t| !t.state.is_closed());
                let free = t.is_some_and(|t| ToDo::of(&t.owner) != ToDo::Theseus);
                if !free || d.beside(id)?.help.is_some() {
                    continue;
                }
                id.clone()
            }
            None => {
                d.add(&PlanAct::Add {
                    to: INBOX.into(),
                    title: n.title.clone(),
                    objective: None,
                    acceptance: vec![],
                    due: None,
                    milestone: false,
                    waits_for: vec![],
                    owner: Some(stage::HIS.into()),
                    budget_usd: None,
                    more: MorePatch::default(),
                })?;
                // Written down by an earlier try that was cut off: it is there, and is not asked about twice.
                if d.there.take().is_some() {
                    continue;
                }
                let t = d.now.last_mut().expect("a task was just added");
                t.due_at_ms = n.due_at_ms;
                t.id.clone()
            }
        };
        d.at(&id)?.owner = stage::HIS.into();
        let (help, choices) = d.still(n)?;
        if help.look {
            d.look_into(&id)?;
        }
        let mut m = d.beside(&id)?;
        m.help = Some(help);
        // What is over the few that one message can ask about is kept.
        if !choices.is_empty() && asks.len() < help::ASKED {
            let t = d.get(&id)?;
            asks.push(PlanAsk {
                task: id.clone(),
                seen: seen(t, &m),
                // Two of one name are told apart by their dates.
                title: match t.due_at_ms {
                    Some(d) => format!("{}, {}", t.title, at(d, d)),
                    None => t.title.clone(),
                },
                choices: choices.to_vec(),
                answered: None,
            });
        }
        d.more.insert(id.clone(), m);
        taken.extend(d.takes_wake(&id, n.takes.as_ref())?);
    }
    d.check()?;
    let mut out = d.done(None, &[])?;
    out.act = "note";
    out.taken = taken;
    out.asks(asks);
    Ok(out)
}

/// He moved the reminder of `task`, or cancelled it (`None`), where reminders are listed: the task says so from then on. The
/// wake is moved already.
pub fn reminder_moved(
    w: &World<'_>,
    tasks: Vec<TaskRecord>,
    (task, to): (&str, Option<u64>),
    hand: &Hand,
) -> Result<Written, No> {
    let mut d = Desk::new(w, tasks, hand, &Asked::default());
    d.quiet = true;
    let mut m = d.beside(task)?;
    let mut h = m.help.unwrap_or_default();
    (h.remind, h.by) = (to.map(RemindAt::At), HelpBy::Owner);
    // Cancelled, its words go with it.
    h.says = h.says.filter(|_| to.is_some());
    m.help = Some(h);
    d.more.insert(task.into(), m);
    let what = if to.is_some() {
        "its reminder moved"
    } else {
        "its reminder cancelled"
    };
    let entry = d.note(what, None);
    d.at(task)?.evidence.push(entry);
    d.done(None, &[])
}

/// What a look came to, put on its task: no act he takes back, and no message of its own (the run's report is that).
pub fn looked(
    w: &World<'_>,
    tasks: Vec<TaskRecord>,
    (task, how): (&str, &Ended),
    hand: &Hand,
) -> Result<Written, No> {
    let mut d = Desk::new(w, tasks, hand, &Asked::default());
    d.quiet = true;
    d.helping.found = true;
    let mut looks = d.looks()?;
    looks.remove(task);
    d.helping.looks = Some(looks);
    if let (Ended::Found(f), Some(_)) = (how, by_id(&d.now, task)) {
        let mut m = d.beside(task)?;
        m.found = Some(f.clone());
        d.more.insert(task.into(), m);
        let what = if f.failed {
            "looked into, in vain"
        } else {
            "looked into"
        };
        let entry = d.note(what, None);
        d.at(task)?.evidence.push(entry);
    }
    d.done(None, &[])
}

/// The mark of a task as he is asked about it: all that a run of it would be told, whose it is, and whether it stands held or
/// was opened again since. Where it lies is no part of it: Theseus may move it to a project meanwhile.
fn seen(t: &TaskRecord, more: &PlanMore) -> String {
    let again = t.evidence.iter().filter(|e| e.identity == "reopened");
    // Its reminder too: what he moved since is not moved back by an answer, and one that a conversation set since is there.
    let remind = more.help.as_ref().and_then(|h| h.remind);
    let apart = more.help.as_ref().and_then(|h| h.apart.as_ref());
    format!(
        "{}:{}:{}:{}:{remind:?}:{apart:?}",
        crate::project::kept::said_yes_to(t, more, ""),
        ToDo::of(&t.owner) as u8,
        u8::from(t.state == TaskState::Suspended),
        again.count()
    )
}

/// `a reminder on Sat 26 Dec, 09:00`, `kept, and nothing said of it`: what an answer came to, for the message that asked.
fn answer_words(how: HelpHow, at_ms: Option<u64>, now_ms: u64) -> String {
    match (how, at_ms) {
        (HelpHow::Keep, _) => "kept, and nothing is said of it".into(),
        (HelpHow::Look, _) => "Theseus looks into it".into(),
        (HelpHow::Do, _) => "Theseus does it".into(),
        (HelpHow::Remind, Some(ms)) => format!("a reminder on {}", at(ms, now_ms)),
        (HelpHow::Remind, None) => "a reminder at its date".into(),
    }
}

/// What is said of what is done about a new task, after its place: `, with a reminder on Sat 26 Dec, 09:00`.
pub(super) fn beside_new(help: Option<&Help>, due: Option<u64>, now_ms: u64) -> String {
    let Some(h) = help else {
        // As every dated task of his was before.
        return due.map_or(String::new(), |d| {
            format!(", with a reminder on {}", at(d, now_ms))
        });
    };
    let mut out = String::new();
    let reminds = h.reminds_at(due);
    if let Some(d) = due.filter(|d| reminds != Some(*d)) {
        out.push_str(&format!(", for {}", at(d, now_ms)));
    }
    if let Some(a) = &h.apart {
        let ms = at(a.at_ms, now_ms);
        out.push_str(&format!(", with the reminder that is set already, on {ms}"));
    }
    if let Some(r) = reminds {
        out.push_str(&format!(", with a reminder on {}", at(r, now_ms)));
    }
    if h.look {
        out.push_str(", and Theseus looks into it");
    }
    if let (HelpBy::Assumed, Some(k)) = (h.by, &h.kind) {
        out.push_str(&format!(", as you always answered for {k}"));
    }
    out
}

/// What became of what is done about a task, in the words of its own line (`“A” is …`); none where nobody said a thing.
/// `held`: he has paused the task, and no reminder of it is promised.
pub(in crate::project) fn became(
    was: &PlanMore,
    now: &PlanMore,
    (due, theseus): (Option<u64>, bool),
    held: bool,
) -> Option<String> {
    if was.help == now.help {
        return None;
    }
    let Some(h) = &now.help else {
        return Some("without a word on what Theseus does about it".into());
    };
    // Nor is it one that the words of its reminder went with its old date.
    let words = |w: &Help| Help {
        says: h.says.clone(),
        ..w.clone()
    };
    if h.by == HelpBy::Nobody || was.help.as_ref().map(words).as_ref() == Some(h) {
        return None;
    }
    let on = |ms: u64| at(ms, theseus_protocol::now_unix_ms());
    let mut out = Vec::new();
    let known = was.help.as_ref().and_then(|w| w.apart.as_ref());
    let second = (h.apart.as_ref()).filter(|a| known.is_none_or(|w| w.wake != a.wake));
    let looks = h.looks > was.help.as_ref().map_or(0, |w| w.looks);
    // A look and a second reminder leave its own as it was, which may be paused where reminders are listed: nothing is said
    // of that.
    let same = help::reminds_at(was.help.as_ref(), due) == h.reminds_at(due);
    let as_it_was = same && (looks || second.is_some());
    if let Some(a) = second.filter(|_| same && h.remind.is_some()) {
        out.push(format!("to be reminded of on {} too", on(a.at_ms)));
    }
    if let Some(ms) = h.reminds_at(due).filter(|_| !as_it_was && !held) {
        let beside = h.apart.as_ref().map_or(String::new(), |a| {
            format!(", beside what a conversation had set for {}", on(a.at_ms))
        });
        out.push(format!("to be reminded of on {}{beside}", on(ms)));
    }
    // Each look is a run of its own, and is said as one.
    match was.help.as_ref().map_or(0, |w| w.looks) {
        n if h.looks <= n => {}
        0 => out.push("looked into by Theseus now".into()),
        _ => out.push("looked into by Theseus once more now".into()),
    }
    let had = was.help.as_ref().is_some_and(|w| w.remind.is_some())
        || (was.help.is_none() && due.is_some());
    if let (Some(a), None) = (&h.apart, h.remind) {
        let ms = on(a.at_ms);
        out.push(
            // By its id: one that he has moved is the same one.
            match was
                .help
                .as_ref()
                .and_then(|w| Some(&w.apart.as_ref()?.wake))
                == Some(&a.wake)
            {
                true => format!("with no reminder but what a conversation had set for {ms}"),
                false if due == Some(a.at_ms) => {
                    format!("reminded of on {ms} by what is set already")
                }
                false => format!("reminded of on {ms} by what is set already, and not at its date"),
            },
        );
    } else if h.keeps() && !theseus {
        out.push("only kept now, with nothing said of it".into());
    } else if had && h.remind.is_none() {
        out.push("without a reminder now".into());
    }
    let mut said = (!out.is_empty()).then(|| out.join(" and "))?;
    if let (HelpBy::Assumed, Some(k)) = (h.by, &h.kind) {
        said.push_str(&format!(", as you always answered for {k}"));
    }
    Some(said)
}

/// What an undo says of a task whose only change was that a conversation had set a reminder of it.
pub(super) const APART_STAYS: &str =
    "Left as it is, since the reminder is a conversation's: cancel it where your reminders are listed";

/// Whether a conversation's reminder became known on the task with the change from `was`, none for a new task, to `after`; it
/// may have known of an earlier one.
pub(super) fn newly_apart(was: Option<&Side>, after: &Side) -> bool {
    let apart = |s: &Side| Some(s.more.help.as_ref()?.apart.as_ref()?.wake.clone());
    apart(after).is_some() && was.and_then(apart) != apart(after)
}

/// Whether that was all of the change: it cannot be taken back here, since the reminder itself stands.
pub(super) fn only_apart(e: &UndoOne) -> bool {
    let Some(b) = e.before.as_ref().filter(|b| newly_apart(Some(b), &e.after)) else {
        return false;
    };
    let mut b = b.clone();
    b.more.help.clone_from(&e.after.more.help);
    b.marks.rev = e.after.marks.rev;
    b.alike(&e.after)
}

/// What an undo says of the reminders that conversations set for its tasks: they stand.
pub(super) fn apart_undone(u: &Undoing) -> &'static str {
    let stands = |e: &UndoOne| !only_apart(e) && newly_apart(e.before.as_ref(), &e.after);
    match u.entries.iter().any(stands) {
        true => " The reminder that a conversation had set stays: cancel it where your reminders are listed.",
        false => "",
    }
}

impl Desk<'_> {
    /// What is done about `n`, and what is asked: what was assumed of its kind may be assumed no more by now.
    fn still<'n>(&self, n: &'n Noted) -> Result<(Help, &'n [HelpChoice]), No> {
        let Some(a) = n.assumes else {
            return Ok((n.help.clone(), &n.choices));
        };
        let kind = n.help.kind.as_deref().unwrap_or_default();
        if habits::assumed(&self.habits()?, kind) == Some(a) {
            return Ok((n.help.clone(), &[]));
        }
        let kept = Help {
            kind: n.help.kind.clone(),
            ..Help::default()
        };
        Ok((kept, &n.choices))
    }

    /// Whether the task `id` reminds him already.
    fn reminds(&self, id: Option<&str>) -> Result<bool, No> {
        let Some(t) = id.and_then(|id| by_id(&self.now, id)) else {
            return Ok(false);
        };
        let h = self.beside(&t.id)?.help;
        Ok(help::reminds_at(h.as_ref(), t.due_at_ms).is_some_and(|ms| ms > self.w.now_ms))
    }

    /// The time that he chose for the reminder of `id`, where it is still ahead; its date is none.
    fn chosen(&self, id: &str) -> Result<Option<u64>, No> {
        let h = self.beside(id)?.help.filter(|h| h.by == HelpBy::Owner);
        let ms = h.and_then(|h| h.remind).and_then(RemindAt::at_ms);
        Ok(ms.filter(|ms| *ms > self.w.now_ms))
    }

    /// The reminder `w`, that a turn set, is the one of `id` now, and says what it said.
    fn takes_wake(&mut self, id: &str, w: Option<&Wake>) -> Result<Option<Wake>, No> {
        let Some(w) = w else { return Ok(None) };
        let mut m = self.beside(id)?;
        if let Some(h) = &mut m.help {
            h.says = Some(w.note.clone()).filter(|n| !n.trim().is_empty());
        }
        self.more.insert(id.into(), m);
        Ok(Some(w.clone()))
    }

    /// `id` has a reminder in a conversation: it says nothing itself, not at its date either. A time that he gave it
    /// himself stays beside that, where it is another.
    fn reminded_apart(&mut self, id: &str, comes: Option<&Apart>) -> Result<(), No> {
        let t = by_id(&self.now, id).filter(|t| !t.state.is_closed());
        let mut m = self.beside(id)?;
        let mut h = m.help.unwrap_or_default();
        let at_ms = h.remind.and_then(RemindAt::at_ms);
        let named = h.by == HelpBy::Owner && at_ms.is_some() && at_ms != comes.map(|a| a.at_ms);
        if t.is_none() || !self.hand.is_his_word() {
            return Ok(());
        }
        h.remind = h.remind.filter(|_| named);
        // Its words go with a reminder that this takes the place of.
        h.says = h.says.filter(|_| named);
        (h.apart, h.by) = (comes.cloned(), HelpBy::Owner);
        m.help = Some(h);
        self.more.insert(id.into(), m);
        Ok(())
    }

    fn looks(&self) -> Result<Looks, No> {
        match &self.helping.looks {
            Some(l) => Ok(l.clone()),
            None => look::all(self.w.store).map_err(broken),
        }
    }

    fn habits(&self) -> Result<Vec<Habit>, No> {
        match &self.helping.habits {
            Some(h) => Ok(h.clone()),
            None => habits::all(self.w.store).map_err(broken),
        }
    }

    /// A look into `id`, for the engine to begin; or why it may not.
    fn look_into(&mut self, id: &str) -> Result<(), No> {
        let his_word = self.hand.is_his_word();
        if !Looking::may_begin(self.hand.his, his_word, self.w.auto) {
            return Err(No::NotHis(
                "Theseus looks into a task when the owner presses that himself ([tasks] start is \"ask\", or this is not his \
                 own word). Nothing changed."
                    .into(),
            ));
        }
        let mut looks = self.looks()?;
        if looks.contains_key(id) {
            return no(format!(
                "Theseus looks into {} already",
                named(self.get(id)?)
            ));
        }
        looks.insert(
            id.into(),
            Looking {
                at_ms: self.w.now_ms,
                pressed: self.hand.his,
                his_word,
                mark: String::new(),
                nth: 0,
                budget_micros: self.w.look_micros,
                run: None,
            },
        );
        self.helping.looks = Some(looks);
        Ok(())
    }

    /// What of `p` says what Theseus does about `id`.
    /// `alone`: nothing else of the task is changed with it.
    pub(super) fn patch_help(&mut self, id: &str, p: &MorePatch, alone: bool) -> Result<(), No> {
        let (how, when) = (
            p.help.as_deref().map(str::trim),
            p.remind.as_deref().map(str::trim),
        );
        let how = match (how, when) {
            (None, None) => return Ok(()),
            // The reminder alone goes: whose the task is, and a look, stay.
            (None | Some("remind"), Some("none")) => return self.no_reminder(id),
            (None, Some(_)) => HelpHow::Remind,
            (Some("none"), _) if super::super::is_project(self.get(id)?) => {
                let mut m = self.beside(id)?;
                m.help = None;
                self.more.insert(id.into(), m);
                return Ok(());
            }
            (Some(h), _) => match HelpHow::named(h) {
                Some(HelpHow::Do) => {
                    return no(
                        "that Theseus does a task is said by whose it is (`owner`: `theseus`)",
                    )
                }
                Some(h) => h,
                None => {
                    return no(format!(
                        "what Theseus does about a task is `keep`, `remind` or `look`, not `{h}`"
                    ))
                }
            },
        };
        let remind = match when {
            None => None,
            Some("" | "due") => Some(RemindAt::Due),
            Some(w) => Some(RemindAt::At((self.w.when)(w)?)),
        };
        let at_ms = match remind {
            Some(RemindAt::At(ms)) => Some(ms),
            _ => None,
        };
        let Some((change, ask)) = self.asked_in(id)? else {
            return self.help_to(id, how, remind);
        };
        // A question about it that is open is answered by this, where it still is the question he was asked; by his own press
        // it is as good as the button there. Else it is over, and says nothing of the next thing of its kind.
        let fresh = alone && ask.seen == seen(self.get(id)?, &self.beside(id)?);
        if fresh && self.hand.his {
            self.helping.folds = Some(change.clone());
        }
        self.help_to(id, how, remind)?;
        if fresh {
            let same = |c: &&HelpChoice| c.how == how && c.at_ms == at_ms;
            let slot = ask.choices.iter().find(same).and_then(|c| c.slot);
            return self.answered(id, &change, (how, at_ms, slot));
        }
        let words = answer_words(how, at_ms, self.w.now_ms);
        self.helping.answers.push((change, id.into(), words));
        Ok(())
    }

    /// `id` is kept, reminded of or looked into from now on, by his word; `remind`: when, which may be said beside a look too.
    fn help_to(&mut self, id: &str, how: HelpHow, remind: Option<RemindAt>) -> Result<(), No> {
        if !self.hand.is_his_word() {
            return Err(No::NotHis(
                "What Theseus does about a task is the owner's to say, in his own words. Nothing changed.".into(),
            ));
        }
        self.open(id)?;
        let mut m = self.beside(id)?;
        let mut h = m.help.clone().unwrap_or_default();
        h.by = HelpBy::Owner;
        match self.get(id)?.kind {
            TaskKind::Milestone => {
                return no("a milestone reminds by its date, and nothing else is done about it")
            }
            // What comes into it starts so.
            TaskKind::Project => {
                if remind.and_then(RemindAt::at_ms).is_some() {
                    return no("a project's tasks are reminded of at their own dates");
                }
                h.remind = (how == HelpHow::Remind).then_some(RemindAt::Due);
                h.look = how == HelpHow::Look;
            }
            TaskKind::Item => {
                let whose = ToDo::of(&self.get(id)?.owner);
                let due = self.get(id)?.due_at_ms;
                let remind = match how {
                    HelpHow::Remind => Some(remind.unwrap_or(RemindAt::Due)),
                    _ => remind,
                };
                // One that has come, or was cancelled, is no reminder any more.
                h.apart = h.apart.and_then(|a| still(a, self.w.pending));
                if let Some(r) = remind {
                    self.may_remind(id, r)?;
                    let then = help::reminds_at(
                        Some(&Help {
                            remind,
                            ..Help::default()
                        }),
                        due,
                    );
                    if let Some(there) = self.is_there(id, &h, then)? {
                        return no(there);
                    }
                }
                match how {
                    HelpHow::Keep if remind.is_some() => {
                        return no("what is only kept has no reminder: say one or the other")
                    }
                    HelpHow::Keep if h.keeps() && h.apart.is_some() => {
                        // It is not the task's: silence is not promised while it stands.
                        let ms = h.apart.map_or(0, |a| a.at_ms);
                        return no(format!(
                            "{} says nothing itself, and a conversation has set a reminder of it on {}: cancel it where \
                             your reminders are listed",
                            named(self.get(id)?),
                            at(ms, self.w.now_ms)
                        ));
                    }
                    HelpHow::Remind => h.remind = remind,
                    HelpHow::Look if whose == ToDo::Theseus => {
                        return no(format!(
                            "{} is Theseus's to do: it finds out what it needs",
                            named(self.get(id)?)
                        ))
                    }
                    HelpHow::Look => {
                        self.not_held(id)?;
                        self.look_into(id)?;
                        // One that nobody said a word about reminds at its date, and goes on doing so.
                        let had = (m.help.is_none() && due.is_some()).then_some(RemindAt::Due);
                        h.remind = remind.or(had).or(h.remind);
                        h.look = true;
                        h.looks += 1;
                    }
                    _ => {
                        (h.remind, h.says, h.look) = (None, None, false);
                        let mut looks = self.looks()?;
                        if looks.get(id).is_some_and(|l| l.run.is_none()) {
                            looks.remove(id);
                            self.helping.looks = Some(looks);
                        }
                    }
                }
                self.take_up(id)?;
                if whose == ToDo::Unsaid || (whose == ToDo::Theseus && how == HelpHow::Keep) {
                    self.free_of_run(id)?;
                    self.at(id)?.owner = stage::HIS.into();
                }
            }
        }
        m.help = Some(h);
        self.more.insert(id.into(), m);
        Ok(())
    }

    /// That a reminder of `id` at `then` is there already, where it is a conversation's, or one that he has paused.
    fn is_there(&self, id: &str, h: &Help, then: Option<u64>) -> Result<Option<String>, No> {
        let own = (self.w.pending)(&due_id(id)).filter(|(ms, held)| *held && Some(*ms) == then);
        let apart = h.apart.as_ref().filter(|a| Some(a.at_ms) == then);
        let Some((ms, held)) = apart.map(|a| (a.at_ms, a.held)).or(own) else {
            return Ok(None);
        };
        let by = apart.map_or("", |_| ": a conversation has set it");
        let held = match held {
            true => ". It is paused: resume it where your reminders are listed",
            false => "",
        };
        let (what, on) = (named(self.get(id)?), at(ms, self.w.now_ms));
        Ok(Some(format!(
            "{what} has a reminder on {on} already{by}{held}"
        )))
    }

    /// `id` reminds him no more, by his word; nothing else of it changes.
    fn no_reminder(&mut self, id: &str) -> Result<(), No> {
        if !self.hand.is_his_word() {
            return Err(No::NotHis(
                "What Theseus does about a task is the owner's to say, in his own words. Nothing changed.".into(),
            ));
        }
        self.open(id)?;
        if self.get(id)?.kind != TaskKind::Item {
            return no("a milestone reminds by its date, and a project's tasks by theirs");
        }
        let mut m = self.beside(id)?;
        let mut h = m.help.unwrap_or_default();
        (h.remind, h.says, h.by) = (None, None, HelpBy::Owner);
        m.help = Some(h);
        self.more.insert(id.into(), m);
        Ok(())
    }

    /// That `id` can remind him then: the time is ahead, and he does not hold the task.
    fn may_remind(&self, id: &str, r: RemindAt) -> Result<(), No> {
        let t = self.get(id)?;
        let at_ms = match r {
            RemindAt::Due if ToDo::of(&t.owner) == ToDo::Theseus => {
                return no(format!(
                    "{} is Theseus's to do, and its date is when it is due from Theseus: say a time to be reminded at",
                    named(t)
                ))
            }
            RemindAt::Due => t.due_at_ms,
            r => r.at_ms(),
        };
        match at_ms {
            None => no(format!("say when to remind him of {}", named(t))),
            Some(ms) if ms <= self.w.now_ms => no(format!(
                "that time is over: say another to remind him of {}",
                named(t)
            )),
            Some(_) => self.not_held(id),
        }
    }

    /// Nothing is said of a task that he holds, and nothing begins: so nothing of the kind is promised either.
    pub(super) fn not_held(&self, id: &str) -> Result<(), No> {
        let t = self.get(id)?;
        match t.state {
            TaskState::Suspended => no(format!(
                "{} is paused, and nothing is done about it until it goes on: resume it first",
                named(t)
            )),
            _ => Ok(()),
        }
    }

    /// What comes into a project that says what is done about its tasks starts so, where nobody said it of the task: by his
    /// own word alone, and never a run that would not begin by itself anyway.
    pub(super) fn comes_into(&mut self, id: &str) -> Result<(), No> {
        let t = self.get(id)?;
        if t.kind != TaskKind::Item
            || !self.hand.is_his_word()
            || ToDo::of(&t.owner) == ToDo::Theseus
        {
            return Ok(());
        }
        let due = t.due_at_ms;
        let mut at = t;
        for _ in 0..64 {
            match at.parent.as_deref().and_then(|p| by_id(&self.now, p)) {
                Some(up) => at = up,
                None => break,
            }
        }
        let (root, mut m) = (at.id.clone(), self.beside(id)?);
        if root == id || m.help.is_some() {
            return Ok(());
        }
        let Some(p) = self.beside(&root)?.help else {
            return Ok(());
        };
        let look = p.look && Looking::may_begin(self.hand.his, true, self.w.auto);
        let remind = p.remind.filter(|_| due.is_some());
        if p.keeps() || look || remind.is_some() {
            if look {
                self.look_into(id)?;
            }
            m.help = Some(Help {
                remind,
                says: None,
                apart: None,
                look,
                looks: u32::from(look),
                by: HelpBy::Project,
                kind: None,
            });
            self.more.insert(id.into(), m);
            if ToDo::of(&self.get(id)?.owner) == ToDo::Unsaid {
                self.at(id)?.owner = stage::HIS.into();
            }
        }
        Ok(())
    }

    /// The date of `id` was changed: a reminder that was to come so long before it goes with it; where that is over by now, it
    /// comes at the date. The words that a conversation gave it may name the old time, and go.
    pub(super) fn goes_with_date(
        &mut self,
        id: &str,
        p: &theseus_protocol::plan::PlanPatch,
    ) -> Result<(), No> {
        let (due, mut m) = (self.get(id)?.due_at_ms, self.beside(id)?);
        let was = by_id(&self.was, id).and_then(|t| t.due_at_ms);
        let Some(h) = m.help.as_mut().filter(|_| p.due.is_some() && was != due) else {
            return Ok(());
        };
        h.says = None;
        if let (Some(RemindAt::Before { slot, .. }), Some(due)) = (h.remind, due) {
            let ms = before(slot, due, self.w.when).filter(|ms| *ms > self.w.now_ms);
            h.remind = Some(kept_as(slot, ms.unwrap_or(due)));
        }
        self.more.insert(id.into(), m);
        Ok(())
    }

    /// A date he gives a task that nobody said a word about is when he is reminded of it, as it is for every task.
    pub(super) fn dated(
        &mut self,
        id: &str,
        p: &theseus_protocol::plan::PlanPatch,
    ) -> Result<(), No> {
        let given = p.due.is_some() && self.get(id)?.due_at_ms.is_some();
        if !given || !self.hand.is_his_word() || self.get(id)?.kind != TaskKind::Item {
            return Ok(());
        }
        let mut m = self.beside(id)?;
        let unsaid = m
            .help
            .as_ref()
            .is_some_and(|h| h.by == HelpBy::Nobody && h.keeps());
        if unsaid {
            m.help = None;
            self.more.insert(id.into(), m);
        }
        Ok(())
    }

    /// The open question about `id`, and the change that asked it.
    fn asked_in(&self, id: &str) -> Result<Option<(String, PlanAsk)>, No> {
        let all = changes(self.w.store, self.w.reached).map_err(broken)?;
        let open = |c: &PlanChange| {
            let a = c.asks.iter().find(|a| a.task == id && a.open())?;
            Some((c.id.clone(), a.clone()))
        };
        Ok(all.iter().rev().filter(|c| !c.undone).find_map(open))
    }

    /// His answer to the question `a` names.
    pub(super) fn answer(&mut self, a: &PlanAct) -> Result<(), No> {
        let PlanAct::Answer {
            id: change,
            task,
            choice,
            how,
            when,
        } = a
        else {
            unreachable!("asked for Answer alone")
        };
        if !self.hand.is_his_word() {
            return Err(No::NotHis(
                "Only the owner answers that. Nothing changed.".into(),
            ));
        }
        let all = changes(self.w.store, self.w.reached).map_err(broken)?;
        let gone = || No::Words("there is no such question. Nothing changed.".into());
        let c = all.iter().find(|c| c.id == *change).ok_or_else(gone)?;
        let ask = c.asks.iter().find(|x| x.task == *task).ok_or_else(gone)?;
        if let Some(said) = &ask.answered {
            return Err(No::Stale(format!(
                "You answered that already: “{}”, {said}. Nothing changed.",
                ask.title
            )));
        }
        let t = self.get(task)?.clone();
        if c.undone || t.state.is_closed() || seen(&t, &self.beside(task)?) != ask.seen {
            return Err(No::Stale(format!(
                "“{}” is not as it was when you were asked. Nothing changed: say it on the task itself.",
                ask.title
            )));
        }
        let picked = match choice {
            Some(n) => ask.choices.get(*n as usize).ok_or_else(gone)?.clone(),
            None => {
                let how = how.as_deref().map(str::trim).unwrap_or("remind");
                let how = HelpHow::named(how).ok_or_else(|| {
                    No::Words(format!(
                        "an answer is `keep`, `remind`, `look` or `do`, not `{how}`"
                    ))
                })?;
                let when = when
                    .as_deref()
                    .map(str::trim)
                    .filter(|w| !matches!(*w, "" | "due"));
                HelpChoice {
                    label: String::new(),
                    how,
                    at_ms: when.map(|w| (self.w.when)(w)).transpose()?,
                    slot: None,
                }
            }
        };
        if picked.at_ms.is_some_and(|ms| ms <= self.w.now_ms) {
            return Err(No::Stale(format!(
                "That time is over: say another for “{}”. Nothing changed.",
                ask.title
            )));
        }
        let slot = picked.slot.or_else(|| {
            // The same time by another word is the same answer.
            let same = |c: &&HelpChoice| c.how == picked.how && c.at_ms == picked.at_ms;
            ask.choices.iter().find(same).and_then(|c| c.slot)
        });
        self.helping.folds = Some(change.clone());
        match picked.how {
            HelpHow::Do => {
                let ids = vec![task.clone()];
                self.start(
                    task,
                    &PlanAct::Start {
                        ids,
                        budget_usd: None,
                        say: None,
                        without: None,
                    },
                )?;
            }
            how => {
                // A button that stands for a time by its date goes with the date; a time that he says is that time.
                let kept = |ms| match picked.slot {
                    Some(s) => kept_as(s, ms),
                    None => RemindAt::At(ms),
                };
                self.help_to(task, how, picked.at_ms.map(kept))?
            }
        }
        self.answered(task, change, (picked.how, picked.at_ms, slot))
    }

    /// The question `change` asked about `id` is answered so: once, and it counts for its kind of thing.
    fn answered(
        &mut self,
        id: &str,
        change: &str,
        (how, at_ms, slot): (HelpHow, Option<u64>, Option<Slot>),
    ) -> Result<(), No> {
        let words = answer_words(how, at_ms, self.w.now_ms);
        self.helping.answers.push((change.into(), id.into(), words));
        // At its own date is a kind of time; any other that he names himself is not, and is never assumed (`habits.rs`).
        let at_its_date = (how == HelpHow::Remind && at_ms.is_none()).then_some(Slot::Then);
        let slot = slot.or(at_its_date);
        let kind = self.beside(id)?.help.and_then(|h| h.kind);
        if let Some(kind) = kind {
            let mut all = self.habits()?;
            let title = self.get(id)?.title.clone();
            habits::answered(
                &mut all,
                &kind,
                &title,
                HabitAnswer { how, slot },
                self.w.now_ms,
            );
            self.helping.habits = Some(all);
        }
        Ok(())
    }

    /// `Habit`: what is assumed for a kind of thing, set by his hand or in his words.
    pub(super) fn habit(
        &mut self,
        kind: &str,
        how: &str,
        slot: Option<&str>,
    ) -> Result<String, No> {
        if !self.hand.is_his_word() {
            return Err(No::NotHis(
                "Only the owner says what is assumed. Nothing changed.".into(),
            ));
        }
        let to = habits::named(how, slot)?;
        let mut all = self.habits()?;
        habits::set(&mut all, kind, to)?;
        self.helping.habits = Some(all);
        Ok(match to {
            Some(a) => format!("From now on, for {}: {}.", kind.trim(), a.said()),
            None => format!("You are asked again about {}.", kind.trim()),
        })
    }

    /// What `u` assumed is assumed no more, whatever of `u` can still be taken back; the kinds, in words.
    pub(super) fn assumed_back(&mut self, u: &Undoing) -> Result<Option<String>, No> {
        let assumed = |s: &Side| {
            let h = s.more.help.as_ref().filter(|h| h.by == HelpBy::Assumed)?;
            h.kind.clone()
        };
        // One that was assumed before `u`, which changed something else, is not what is taken back.
        let mut kinds: Vec<String> = (u.entries.iter())
            .filter_map(|e| {
                assumed(&e.after)
                    .filter(|k| e.before.as_ref().and_then(assumed).as_ref() != Some(k))
            })
            .collect();
        kinds.sort();
        kinds.dedup();
        let mut all = self.habits()?;
        // One that is not assumed any more, or that he has set by hand since, stays as it is.
        kinds.retain(|k| habits::taken_back(&mut all, k));
        if kinds.is_empty() {
            return Ok(None);
        }
        self.helping.habits = Some(all);
        Ok(Some(format!(
            "You are asked again about {}.",
            theseus_protocol::plan::listed(&kinds)
        )))
    }

    /// Whether Theseus is looking into `id` now: until that has ended, the task stays.
    pub(super) fn looked_into(&self, id: &str) -> Result<bool, No> {
        Ok(self.looks()?.get(id).is_some_and(|l| l.run.is_some()))
    }

    /// What is asked for and has not begun goes with the act that takes its reason away: an undo, the task's end, its being
    /// given to Theseus. One that stays is of the task as he leaves it; what another hand made of it since is not begun
    /// (`look.rs`).
    fn looks_follow(&mut self) -> Result<(), No> {
        let mut looks = self.looks()?;
        let had = looks.clone();
        let mut gone = Vec::new();
        for (id, l) in looks.iter_mut().filter(|(_, l)| l.run.is_none()) {
            let Some(t) = by_id(&self.now, id) else {
                gone.push(id.clone());
                continue;
            };
            let m = self.beside(id)?;
            let asked = m.help.as_ref().filter(|h| h.look).map_or(0, |h| h.looks);
            if l.nth == 0 {
                l.nth = asked;
            }
            if asked < l.nth.max(1) || t.state.is_closed() || ToDo::of(&t.owner) == ToDo::Theseus {
                gone.push(id.clone());
            } else if l.mark.is_empty() || self.goes_on(id, &l.mark)? {
                l.mark = look::mark(t, &m);
            }
        }
        looks.retain(|id, _| !gone.contains(id));
        if looks != had {
            self.helping.looks = Some(looks);
        }
        Ok(())
    }

    /// Whether the look he asked for at `mark` is of the task as this act found it, and the act is his own: then it goes on
    /// with what he makes of the task. What another hand made of it in between is not approved by whatever he does next.
    fn goes_on(&self, id: &str, mark: &str) -> Result<bool, No> {
        let Some(was) = by_id(&self.was, id).filter(|_| self.hand.is_his_word()) else {
            return Ok(false);
        };
        let more = crate::project::more::get(self.w.store, id).map_err(broken)?;
        Ok(look::mark(was, &more) == mark)
    }

    /// The records of all that, for the act's frame.
    pub(super) fn help_metas(&mut self, out: &mut Written) -> Result<(), No> {
        self.looks_follow()?;
        if let Some(l) = &self.helping.looks {
            out.metas.push(look::record(l).map_err(broken)?);
        }
        if let Some(h) = &self.helping.habits {
            out.metas.push(habits::record(h).map_err(broken)?);
        }
        Ok(())
    }

    /// The questions this act answered, in what asked them; `whole`: the undo it went into, with what it says now.
    pub(super) fn answers_told(
        &self,
        out: &mut Written,
        whole: Option<&Undoing>,
    ) -> Result<(), No> {
        if self.helping.answers.is_empty() {
            return Ok(());
        }
        let mut all = match out.changes.take() {
            Some(all) => all,
            None => changes(self.w.store, self.w.reached).map_err(broken)?,
        };
        for (change, task, words) in &self.helping.answers {
            let Some(c) = all.iter_mut().find(|c| c.id == *change) else {
                continue;
            };
            if let Some(a) = c.asks.iter_mut().find(|a| a.task == *task) {
                a.answered = Some(words.clone());
            }
            if let Some(u) = whole.filter(|_| self.helping.folds.as_ref() == Some(change)) {
                c.lines = self.said_of(u);
                c.acts = u.acts;
            }
            out.retold = Some(c.clone());
        }
        out.changes = Some(all);
        Ok(())
    }

    /// Whether `t` reminds at another time than before this act, or no more.
    pub(super) fn reminds_anew(&self, t: &TaskRecord) -> Result<bool, No> {
        let was = by_id(&self.was, &t.id);
        let before = crate::project::more::get(self.w.store, &t.id).map_err(broken)?;
        let now = self.beside(&t.id)?;
        let at = |t: Option<&TaskRecord>, m: &PlanMore| {
            theseus_protocol::help::reminds_at(m.help.as_ref(), t.and_then(|t| t.due_at_ms))
        };
        Ok(at(was, &before).is_some() || at(Some(t), &now).is_some())
    }
}

impl Written {
    /// The questions about what this act wrote down go into what he is told of it, at most so many open ones at once.
    fn asks(&mut self, mut asks: Vec<PlanAsk>) {
        let told = self.told.clone();
        let mut all = self.changes.iter_mut().flatten();
        if let Some(c) = all.find(|c| Some(&c.id) == told.as_ref()) {
            let open = c.asks.iter().filter(|a| a.open()).count();
            asks.truncate(help::ASKED.saturating_sub(open));
            c.asks.extend(asks);
        }
    }

    /// The message with the id `post` is the one that asks, and says what he answered, from now on.
    pub fn retold_by(&mut self, post: &str) {
        let id = self.retold.as_ref().map(|c| c.id.clone());
        let mut all = self.changes.iter_mut().flatten();
        if let Some(c) = all.find(|c| Some(&c.id) == id.as_ref()) {
            c.post = Some(post.to_string());
        }
    }
}

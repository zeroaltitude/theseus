//! What is on, day by day (issues 157 and 167): the calendar's events beside the owner's own tasks, each with how it stands
//! and what Theseus does about it. The one answer that the page, the terminal, his direct messages and the morning note
//! show (`theseus_protocol::today`). [`today`] makes it from what the daemon has read already: no model, no clock, no
//! store.
//!
//! - **Each thing once.** A task that starts or is due on one of the days is on that day; else it is late, or asks him, or
//!   is worked on. A task's own reminder is the task (`remind::is_milestones`), and is no line beside it.
//! - **His alone**: only what `task.list` counts as his (`TaskListResult::stages`), and the milestones of his projects.
//! - **The order** is the clock's, then the daemon's one order of tasks (`TaskListResult::next`).

use std::collections::{BTreeMap, BTreeSet};

use theseus_protocol::calendar::{CalendarEvent, CalendarStatus, CalendarWindow};
use theseus_protocol::help::Help;
use theseus_protocol::plan::PlanPlace;
use theseus_protocol::stage::{Family, Stage, TaskStage, ToDo};
use theseus_protocol::tasks::{TaskKind, TaskListResult, TaskRecord, TaskState};
use theseus_protocol::today::{Day, DayEvent, DayItem, DayKind, TodayResult};
use theseus_protocol::WakeInfo;

use super::remind;

/// One day on the daemon's clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub from_ms: u64,
    pub to_ms: u64,
}

impl Span {
    fn holds(&self, ms: u64) -> bool {
        (self.from_ms..self.to_ms).contains(&ms)
    }
}

/// The day of `now` and those after it, `n` in all: each from its midnight to the next, so that a day on which the clock is
/// changed is 23 or 25 hours long.
pub fn spans(now: u64, n: u32, midnight: &dyn Fn(u64) -> u64) -> Vec<Span> {
    const HOUR: u64 = 3_600_000;
    let mut out = Vec::new();
    let mut from_ms = midnight(now);
    for _ in 0..n {
        // Noon of the next day is on that day, whatever the clock did.
        let to_ms = midnight(from_ms + 36 * HOUR);
        out.push(Span { from_ms, to_ms });
        from_ms = to_ms;
    }
    out
}

/// What is read beside the days.
pub struct Reads<'a> {
    pub list: &'a TaskListResult,
    pub wakes: &'a [WakeInfo],
    pub calendars: Vec<CalendarWindow>,
    /// `09:00`.
    pub hm: &'a dyn Fn(u64) -> String,
    /// `2026-12-25` and `Fri 25 Dec` of a moment.
    pub day: &'a dyn Fn(u64) -> (String, String),
    /// The known secrets out of a text, whole, before anything cuts it.
    pub mask: &'a dyn Fn(&str) -> String,
    /// Whether Theseus looks into a task now, or is about to (`look.rs`).
    pub looks: &'a dyn Fn(&str) -> bool,
    /// Whether Theseus begins a task by itself when its time comes (`takes.rs`).
    pub taken: &'a dyn Fn(&str) -> bool,
    /// The first moment of a moment's day.
    pub midnight: &'a dyn Fn(u64) -> u64,
}

/// What puts a task on its line of a day.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum On {
    /// It starts then.
    Start,
    /// It is due then; `begun`: it has a start of its own, before that.
    Due { begun: bool },
    /// It starts and is due on that day.
    Both,
    /// He is reminded of it then, at another time than it is due.
    Remind,
    /// No time of its own.
    None,
}

/// What a line of a day goes by, beside the task and how it stands.
pub struct About<'a> {
    pub on: On,
    /// What was said that is done about it.
    pub help: Option<&'a Help>,
    pub now: u64,
    /// When he is reminded of it on that day, still to come, in order: each with its words, `15:00`.
    pub reminds: Vec<(u64, String)>,
    /// Theseus begins it by itself when its time comes: its project lets it, he has said yes to it, and there is money.
    pub taken: bool,
    /// He has paused its reminder by itself (Ops, Wakes): none goes until he lets it go on.
    pub silent: bool,
    /// A reminder of it that a conversation set is still to come: of one that he only keeps too, its line says so.
    pub apart: bool,
}

/// What Theseus does about a task, by how it stands and what the line is about: `Theseus is on it`, `Theseus reminds you`,
/// `yours`. Its reminder goes when `help` has it go: at its date where nothing else was said, never of one he only keeps; and it
/// is promised until it has gone, also of one whose start is past, which is his to do by then.
pub fn does(t: &TaskRecord, s: &TaskStage, a: &About<'_>) -> String {
    let on = a.on;
    let keeps = his_help(t, a.help).is_some_and(Help::keeps) && !a.apart;
    let its = ToDo::of(&t.owner) == ToDo::Theseus;
    let then = remind::of(a.help, t).filter(|ms| on != On::Start && *ms > a.now && !a.silent);
    let reminded = then.is_some() && then == t.due_at_ms;
    let dated = matches!(on, On::Start | On::Due { .. } | On::Both);
    let does = match (s.stage, on) {
        // What it asks, or what it waits for, is its line.
        (Stage::Blocked | Stage::Failed, _) => s.line.clone(),
        (Stage::Paused, _) => return "paused".into(),
        (_, On::Remind) => REMINDS.into(),
        (Stage::InProgress, _) if s.run.is_some() => "Theseus is on it".into(),
        (Stage::InProgress, _) => s.line.clone(),
        (Stage::Ready, _) => "Theseus starts on it".into(),
        // Its line has the time.
        (Stage::Scheduled, On::Due { begun: true }) if its => {
            "Theseus is to be done by then".into()
        }
        (Stage::Scheduled, _) if its && dated => "Theseus starts on it".into(),
        (Stage::Scheduled, _) if a.taken && dated => "Theseus takes it in its turn".into(),
        (Stage::Scheduled | Stage::WithYou, _) if reminded && dated => REMINDS.into(),
        // His, and what is done about it beside that, its reminder too.
        (Stage::Scheduled, _) if a.silent && dated => SILENT.into(),
        (Stage::WithYou, _) if a.silent => SILENT.into(),
        (Stage::Scheduled, _) if dated => return yours(s, keeps),
        (Stage::WithYou, _) => return yours(s, keeps),
        _ => s.line.clone(),
    };
    // Each that goes is said: all but the one that these words are of already.
    let told = match on {
        _ if does != REMINDS => None,
        On::Remind => a.reminds.first().map(|r| r.0),
        _ => then,
    };
    let rest = a.reminds.iter().filter(|r| Some(r.0) != told);
    let rest: Vec<&str> = rest.map(|r| r.1.as_str()).collect();
    match &rest[..] {
        [] => does,
        at if does == REMINDS => format!("{does}, and at {}", at.join(" and ")),
        at => and_reminds(&does, &at.join(" and ")),
    }
}

/// `what`, and that he is reminded at `at`.
pub(crate) fn and_reminds(what: &str, at: &str) -> String {
    let stop = if what.ends_with(['.', '?', '!']) {
        ""
    } else {
        "."
    };
    format!("{what}{stop} {REMINDS} at {at}")
}

const REMINDS: &str = "Theseus reminds you";
const SILENT: &str = "yours, its reminder paused";

fn yours(s: &TaskStage, keeps: bool) -> String {
    let said = s.helps.clone().filter(|_| !keeps);
    said.unwrap_or_else(|| "yours".into())
}

/// What he said is done about a task of his beside its being there. One that is Theseus's to do is not only kept, whatever was
/// said of it before.
pub fn his_help<'a>(t: &TaskRecord, help: Option<&'a Help>) -> Option<&'a Help> {
    help.filter(|_| ToDo::of(&t.owner) != ToDo::Theseus)
}

/// What a line of a day is made from.
struct Lines<'a> {
    now: u64,
    by: BTreeMap<&'a str, &'a TaskRecord>,
    r: &'a Reads<'a>,
}

impl<'a> Lines<'a> {
    /// His own that are open: his tasks, and the milestones of his projects that are; in his order.
    fn his(&self) -> Vec<&'a TaskRecord> {
        let list = self.r.list;
        let project = |t: &TaskRecord| t.parent.as_deref().and_then(|p| self.by.get(p).copied());
        let mut his: Vec<&TaskRecord> = (list.records.iter())
            .filter(|t| !t.state.is_closed() && t.session.is_none())
            .filter(|t| match t.kind {
                TaskKind::Item => list.stages.contains_key(&t.id),
                TaskKind::Milestone => project(t).is_some_and(|p| !p.state.is_closed()),
                TaskKind::Project => false,
            })
            .collect();
        let place: BTreeMap<&str, usize> = (list.next.iter().enumerate())
            .map(|(i, id)| (id.as_str(), i))
            .collect();
        his.sort_by_key(|t| {
            let at = place.get(t.id.as_str()).copied().unwrap_or(usize::MAX);
            (at, t.created_at_ms)
        });
        his
    }

    /// What was said that Theseus does about it.
    fn help(&self, t: &TaskRecord) -> Option<&'a Help> {
        self.r.list.more.get(&t.id)?.help.as_ref()
    }

    /// He has paused its reminder, and not the task.
    fn silent(&self, t: &TaskRecord) -> bool {
        let id = remind::due_id(&t.id);
        self.r.wakes.iter().any(|w| w.paused && w.wake_id == id)
    }

    /// The reminder that a conversation set for it, as it stands now: one that has come, was cancelled or is paused is none.
    /// Of a task that is paused it is none of the task's: it goes all the same, and is a line of its own.
    fn apart(&self, t: &TaskRecord) -> Option<&'a WakeInfo> {
        let paused = self.r.list.stages.get(&t.id);
        if t.state == TaskState::Suspended || paused.is_some_and(|s| s.stage == Stage::Paused) {
            return None;
        }
        let id = &self.help(t)?.apart.as_ref()?.wake;
        let mut wakes = self.r.wakes.iter();
        wakes.find(|w| w.wake_id == *id && !w.paused && w.due_at_ms > self.now)
    }

    /// When he is reminded of it, in order, as its wakes go (`remind.rs`): none of one that he holds, and one that has gone is
    /// said. One that a conversation set (`apart`) is a reminder of it all the same, and is no line of its own beside it.
    fn reminds(&self, t: &TaskRecord, apart: Option<&WakeInfo>) -> Vec<u64> {
        let help = self.help(t);
        // Where nothing was said it reminds at its date; a milestone has notices of its own.
        let own = remind::of(help, t).filter(|ms| t.kind == TaskKind::Item && *ms > self.now);
        let own = own.filter(|_| t.state != TaskState::Suspended && !self.silent(t));
        let mut all: Vec<u64> = own.into_iter().chain(apart.map(|w| w.due_at_ms)).collect();
        all.sort_unstable();
        all.dedup();
        all
    }

    /// The reminders that are lines of their own: his that say themselves once, and of those that repeat the next one of a
    /// reminder that a conversation set for a task of his; `told` names those that stand on their task's line.
    fn loose(&self, told: &BTreeSet<&str>) -> Vec<&'a WakeInfo> {
        let list = self.r.list;
        let open = |t: &&TaskRecord| !t.state.is_closed();
        let set_for = |t: &TaskRecord| {
            let help = list.more.get(&t.id)?.help.as_ref()?;
            Some(help.apart.as_ref()?.wake.as_str())
        };
        let set: BTreeSet<&str> = (list.records.iter().filter(open))
            .filter_map(set_for)
            .collect();
        (self.r.wakes.iter())
            .filter(|w| !told.contains(w.wake_id.as_str()))
            .filter(|w| his_reminder(w, set.contains(w.wake_id.as_str())))
            .collect()
    }

    /// Theseus looks into it now: one that he holds waits.
    fn looks(&self, t: &TaskRecord) -> bool {
        (self.r.looks)(&t.id) && t.state != TaskState::Suspended
    }

    /// `also`: when he is reminded on that day, in order.
    fn of(&self, t: &TaskRecord, at: Option<u64>, on: On, also: &[u64]) -> DayItem {
        let r = self.r;
        let stage = r.list.stages.get(&t.id).cloned().map(|mut s| {
            s.line = (r.mask)(&s.line);
            s
        });
        let get = |id: &str| self.by.get(id).copied();
        let mut place = PlanPlace::of(&get, t, r.list.shelves.get(&t.id).copied());
        place.words = (r.mask)(&place.words);
        let reminds: Vec<(u64, String)> = also.iter().map(|ms| (*ms, (r.hm)(*ms))).collect();
        let times: Vec<&str> = reminds.iter().map(|r| r.1.as_str()).collect();
        let times = (!times.is_empty()).then(|| times.join(" and "));
        let about = About {
            on,
            help: self.help(t),
            now: self.now,
            reminds,
            taken: (r.taken)(&t.id),
            silent: self.silent(t),
            apart: self.apart(t).is_some(),
        };
        let what = |s: &TaskStage| does(t, s, &about);
        DayItem {
            id: t.id.clone(),
            title: (r.mask)(&t.title),
            kind: match t.kind {
                TaskKind::Milestone => DayKind::Milestone,
                _ => DayKind::Task,
            },
            at_ms: at,
            at: at.map(r.hm),
            starts: matches!(on, On::Start | On::Both),
            due: (t.due_at_ms.filter(|_| on == On::Both)).map(r.hm),
            place: Some(place),
            does: stage
                .as_ref()
                .map(|s| (r.mask)(&what(s)))
                .unwrap_or_default(),
            stage,
            late_days: None,
            reminds: times,
        }
    }
}

/// The days `spans`, the first of them today.
pub fn today(now: u64, spans: &[Span], mut r: Reads<'_>) -> TodayResult {
    let start = spans.first().map_or(now, |s| s.from_ms);
    let mut out = TodayResult {
        calendars: std::mem::take(&mut r.calendars),
        ..Default::default()
    };
    let events = events_of(&mut out.calendars, r.mask);
    let lines = Lines {
        now,
        by: r.list.records.iter().map(|t| (t.id.as_str(), t)).collect(),
        r: &r,
    };
    let mut on: Vec<Vec<DayItem>> = vec![Vec::new(); spans.len()];
    // The reminders that stand on the lines of the tasks they are of.
    let mut told: BTreeSet<&str> = BTreeSet::new();
    let day = |ms: Option<u64>| ms.and_then(|ms| spans.iter().position(|s| s.holds(ms)));
    for t in lines.his() {
        // On the day it starts, and on the day it is due.
        let begins = r.list.more.get(&t.id).and_then(|m| m.start_at_ms);
        let begins = begins.filter(|ms| Some(*ms) != t.due_at_ms);
        let begun = begins.is_some();
        let begins = begins.filter(|ms| *ms >= start);
        let help = lines.help(t);
        let keeps = his_help(t, help).is_some_and(Help::keeps);
        let apart = lines.apart(t);
        let reminds: Vec<(usize, u64)> = (lines.reminds(t, apart).into_iter())
            .filter_map(|ms| Some((day(Some(ms))?, ms)))
            .collect();
        let also = |on: usize| -> Vec<u64> {
            (reminds.iter().filter(|(d, _)| *d == on))
                .map(|(_, ms)| *ms)
                .collect()
        };
        // Of one that he only keeps it is not said that it is late.
        let past = t.due_at_ms.filter(|ms| *ms < start);
        if past.is_some() && keeps {
            continue;
        }
        told.extend(apart.map(|w| w.wake_id.as_str()));
        if let Some(ms) = past.filter(|_| reminds.is_empty()) {
            // From midnight to midnight, to the nearest day: one on which the clock is changed is a day too.
            let days = (start - (r.midnight)(ms) + 43_200_000) / 86_400_000;
            out.late.push(DayItem {
                at: None,
                late_days: Some(days.max(1) as u32),
                ..lines.of(t, Some(ms), On::Due { begun }, &[])
            });
            continue;
        }
        let (first, last) = (day(begins), day(t.due_at_ms));
        // On one day it is one line: from its start on, that it is due.
        let one = first.is_some() && first == last;
        let ahead = begins.is_some_and(|ms| ms > now);
        if let Some(d) = first.filter(|_| !one || ahead) {
            let kind = if one { On::Both } else { On::Start };
            on[d].push(lines.of(t, begins, kind, &also(d)));
        }
        if let Some(d) = last.filter(|_| !one || !ahead) {
            on[d].push(lines.of(t, t.due_at_ms, On::Due { begun }, &also(d)));
        }
        // The day he is reminded, where it is on that day for nothing else, and until it has been said.
        let mut reminded: Vec<usize> = reminds.iter().map(|(d, _)| *d).collect();
        reminded.dedup();
        reminded.retain(|d| Some(*d) != first && Some(*d) != last);
        for d in &reminded {
            let all = also(*d);
            on[*d].push(lines.of(t, all.first().copied(), On::Remind, &all));
        }
        // Its days are after these, or it has none: it is told here only for what goes on now.
        if first.or(last).is_none() && reminded.is_empty() {
            let i = lines.of(t, None, On::None, &[]);
            let stage = i.stage.as_ref().map(|s| s.stage.family());
            if i.asks() {
                out.asks.push(i);
            } else if stage == Some(Family::Working) || lines.looks(t) {
                out.working.push(i);
            }
        }
    }
    for w in lines.loose(&told) {
        if let Some(d) = day(Some(w.due_at_ms)) {
            on[d].push(DayItem {
                id: w.wake_id.clone(),
                title: (r.mask)(w.title.as_ref().unwrap_or(&w.note)),
                kind: DayKind::Reminder,
                at_ms: Some(w.due_at_ms),
                at: Some((r.hm)(w.due_at_ms)),
                does: REMINDS.into(),
                ..DayItem::default()
            });
        }
    }
    for (s, mut items) in spans.iter().zip(on) {
        // Stable: of two at one time, his order holds.
        items.sort_by_key(|i| i.at_ms);
        let (day, words) = (r.day)(s.from_ms);
        out.days.push(Day {
            day,
            words,
            from_ms: s.from_ms,
            to_ms: s.to_ms,
            events: events_on(s, &events, r.hm),
            items,
        });
    }
    out
}

/// The events of his calendars, taken out of them, each with the place of its own; one he declined is none.
fn events_of(
    calendars: &mut [CalendarWindow],
    mask: &dyn Fn(&str) -> String,
) -> Vec<(u32, CalendarEvent)> {
    let mut out = Vec::new();
    for (i, c) in (0..).zip(calendars) {
        let events = std::mem::take(&mut c.events);
        // One that could not be read may still hold what it knew before: a day says nothing of it but that.
        if !matches!(c.status, CalendarStatus::Ok | CalendarStatus::BusyOnly) {
            continue;
        }
        for mut e in events {
            if e.self_response.as_deref() == Some("declined") {
                continue;
            }
            for s in [&mut e.title, &mut e.location].into_iter().flatten() {
                *s = mask(s);
            }
            out.push((i, e));
        }
    }
    out
}

/// A reminder of his that is no task's, and says itself once: one that repeats is said when it comes, and is no news of a
/// day, unless it was set for a task of his (`set`).
fn his_reminder(w: &WakeInfo, set: bool) -> bool {
    use theseus_protocol::notices::{MILESTONE_MARK, OVERDUE_MARK};
    let of_a_task = w.note.starts_with(MILESTONE_MARK) || w.note.starts_with(OVERDUE_MARK);
    let once = set || (w.every.is_none() && w.next.is_none());
    w.purpose.as_deref() == Some("remind") && !of_a_task && once && !w.paused
}

/// Whether two events are at the same time: all-day ones, a block of a calendar that says only that he is busy (it may be
/// the same event), and one that only touches the other's end, are not.
fn overlaps(a: &CalendarEvent, b: &CalendarEvent) -> bool {
    !a.busy && !b.busy && !a.all_day && !b.all_day && a.start_ms < b.end_ms && b.start_ms < a.end_ms
}

fn events_on(s: &Span, all: &[(u32, CalendarEvent)], hm: &dyn Fn(u64) -> String) -> Vec<DayEvent> {
    // One with no length is on the day it is at.
    let here = |e: &CalendarEvent| e.start_ms < s.to_ms && e.end_ms.max(e.start_ms + 1) > s.from_ms;
    let mut on: Vec<&(u32, CalendarEvent)> = all.iter().filter(|(_, e)| here(e)).collect();
    on.sort_by_key(|(c, e)| (!e.all_day, e.start_ms, *c));
    // The same event in two of his calendars is one line; two of one calendar are two, whatever they are called.
    let mut out: Vec<DayEvent> = Vec::new();
    for (calendar, e) in &on {
        let same = |x: &DayEvent| {
            let at = (x.event.start_ms, x.event.end_ms) == (e.start_ms, e.end_ms);
            x.calendar != *calendar && at && e.same.is_some() && x.event.same == e.same
        };
        if out.iter().any(same) {
            continue;
        }
        let from = (e.start_ms >= s.from_ms).then(|| hm(e.start_ms));
        let to = (e.end_ms <= s.to_ms).then(|| hm(e.end_ms));
        out.push(DayEvent {
            calendar: *calendar,
            event: e.clone(),
            at: match (e.all_day, from, to) {
                (true, ..) | (_, None, None) => "all day".into(),
                (_, Some(f), Some(_)) if e.end_ms <= e.start_ms => f,
                (_, Some(f), Some(t)) => format!("{f}\u{2013}{t}"),
                (_, Some(f), None) => format!("from {f}"),
                (_, None, Some(t)) => format!("until {t}"),
            },
            clash: false,
        });
    }
    let clash: Vec<bool> = (0..out.len())
        .map(|i| (0..out.len()).any(|j| i != j && overlaps(&out[i].event, &out[j].event)))
        .collect();
    for (e, c) in out.iter_mut().zip(clash) {
        e.clash = c;
    }
    out
}

#[cfg(test)]
#[path = "tests_today.rs"]
mod tests;

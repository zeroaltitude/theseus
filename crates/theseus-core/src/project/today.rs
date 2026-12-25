//! What is on, day by day (issues 157 and 167): the calendar's events beside the owner's own tasks, each with how it stands
//! and what Theseus does about it. The one answer that the page, the terminal, his direct messages and the morning note
//! show (`theseus_protocol::today`). [`today`] makes it from what the daemon has read already: no model, no clock, no
//! store.
//!
//! - **Each thing once.** A task that starts or is due on one of the days is on that day; else it is late, or asks him, or
//!   is worked on. A task's own reminder is the task (`remind::is_milestones`), and is no line beside it.
//! - **His alone**: only what `task.list` counts as his (`TaskListResult::stages`), and the milestones of his projects.
//! - **The order** is the clock's, then the daemon's one order of tasks (`TaskListResult::next`).

use std::collections::BTreeMap;

use theseus_protocol::calendar::{CalendarEvent, CalendarStatus, CalendarWindow};
use theseus_protocol::plan::PlanPlace;
use theseus_protocol::stage::{Family, Stage, TaskStage, ToDo};
use theseus_protocol::tasks::{TaskKind, TaskListResult, TaskRecord};
use theseus_protocol::today::{Day, DayEvent, DayItem, DayKind, TodayResult};
use theseus_protocol::WakeInfo;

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
    /// What Theseus does about a task, where more is known than its stage says.
    pub does: &'a dyn Fn(&TaskRecord, &TaskStage) -> Option<String>,
    /// The known secrets out of a text, whole, before anything cuts it.
    pub mask: &'a dyn Fn(&str) -> String,
}

/// What Theseus does about a task, by how it stands: `Theseus is on it`, `Theseus reminds you`, `yours`.
/// `timed`: a time of its own puts it on a day.
pub fn does(t: &TaskRecord, s: &TaskStage, timed: bool) -> String {
    let whose = ToDo::of(&t.owner);
    match (s.stage, timed) {
        // What it asks, or what it waits for, is its line.
        (Stage::Blocked | Stage::Failed, _) => s.line.clone(),
        (Stage::InProgress, _) if s.run.is_some() => "Theseus is on it".into(),
        (Stage::InProgress, _) => s.line.clone(),
        (Stage::Ready, _) => "Theseus starts on it".into(),
        // Its line has the time.
        (Stage::Scheduled, true) if whose == ToDo::Theseus => "Theseus starts on it".into(),
        (Stage::Scheduled, true) => "Theseus reminds you".into(),
        (Stage::Paused, _) => "paused".into(),
        (Stage::WithYou, _) => "yours".into(),
        _ => s.line.clone(),
    }
}

/// The days `spans`, the first of them today.
pub fn today(now: u64, spans: &[Span], r: Reads<'_>) -> TodayResult {
    let by: BTreeMap<&str, &TaskRecord> =
        r.list.records.iter().map(|t| (t.id.as_str(), t)).collect();
    let get = |id: &str| by.get(id).copied();
    let start = spans.first().map_or(now, |s| s.from_ms);
    let mut out = TodayResult::default();
    let mut on: Vec<Vec<DayItem>> = vec![Vec::new(); spans.len()];
    let open = |t: &&TaskRecord| !t.state.is_closed() && t.session.is_none();
    let mut his: Vec<&TaskRecord> = (r.list.records.iter())
        .filter(open)
        .filter(|t| match t.kind {
            TaskKind::Item => r.list.stages.contains_key(&t.id),
            // Of a project of his that is open.
            TaskKind::Milestone => t
                .parent
                .as_deref()
                .and_then(get)
                .is_some_and(|p| !p.state.is_closed()),
            TaskKind::Project => false,
        })
        .collect();
    let place: BTreeMap<&str, usize> = (r.list.next.iter().enumerate())
        .map(|(i, id)| (id.as_str(), i))
        .collect();
    his.sort_by_key(|t| {
        (
            place.get(t.id.as_str()).copied().unwrap_or(usize::MAX),
            t.created_at_ms,
        )
    });
    for t in his {
        let stage = r.list.stages.get(&t.id);
        // On the day it starts, and on the day it is due.
        let begins = (r.list.more.get(&t.id).and_then(|m| m.start_at_ms)).filter(|ms| *ms >= start);
        let item = |at: Option<u64>| DayItem {
            id: t.id.clone(),
            title: (r.mask)(&t.title),
            kind: match t.kind {
                TaskKind::Milestone => DayKind::Milestone,
                _ => DayKind::Task,
            },
            at_ms: at,
            at: at.map(r.hm),
            starts: at.is_some() && at == begins && at != t.due_at_ms,
            place: Some(PlanPlace::of(&get, t, r.list.shelves.get(&t.id).copied())),
            stage: stage.cloned(),
            does: match stage {
                Some(s) => (r.mask)(&(r.does)(t, s).unwrap_or_else(|| does(t, s, at.is_some()))),
                None => String::new(),
            },
            late_days: None,
        };
        let working = stage.is_some_and(|s| s.stage.family() == Family::Working);
        let day = |ms: Option<u64>| ms.and_then(|ms| spans.iter().position(|s| s.holds(ms)));
        if let Some(ms) = t.due_at_ms.filter(|ms| *ms < start) {
            let mut i = item(Some(ms));
            i.at = None;
            i.late_days = Some(((start - ms) / 86_400_000) as u32 + 1);
            out.late.push(i);
            continue;
        }
        let (first, last) = (day(begins), day(t.due_at_ms));
        if let Some(d) = first {
            on[d].push(item(begins));
        }
        if let Some(d) = last.filter(|_| last != first) {
            on[d].push(item(t.due_at_ms));
        }
        // Its days are after these, or it has none: it is told here only for what goes on now.
        if first.or(last).is_none() {
            let i = item(None);
            if i.asks() {
                out.asks.push(i);
            } else if working {
                out.working.push(i);
            }
        }
    }
    for w in r.wakes.iter().filter(|w| his_reminder(w)) {
        if let Some(d) = spans.iter().position(|s| s.holds(w.due_at_ms)) {
            on[d].push(DayItem {
                id: w.wake_id.clone(),
                title: (r.mask)(w.title.as_ref().unwrap_or(&w.note)),
                kind: DayKind::Reminder,
                at_ms: Some(w.due_at_ms),
                at: Some((r.hm)(w.due_at_ms)),
                does: "Theseus reminds you".into(),
                ..DayItem::default()
            });
        }
    }
    let mut calendars = r.calendars;
    // One that could not be read may still hold what it knew before: a day says nothing of it but that.
    for c in &mut calendars {
        if !matches!(c.status, CalendarStatus::Ok | CalendarStatus::BusyOnly) {
            c.events.clear();
        }
    }
    let events: Vec<(u32, CalendarEvent)> = (calendars.iter_mut().enumerate())
        .flat_map(|(i, c)| {
            std::mem::take(&mut c.events)
                .into_iter()
                .map(move |e| (i as u32, e))
        })
        .filter(|(_, e)| e.self_response.as_deref() != Some("declined"))
        .map(|(i, mut e)| {
            for s in [&mut e.title, &mut e.location].into_iter().flatten() {
                *s = (r.mask)(s);
            }
            (i, e)
        })
        .collect();
    out.calendars = calendars;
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

/// A reminder of his that is no task's, and says itself once: one that repeats is said when it comes, and is no news of a
/// day.
fn his_reminder(w: &WakeInfo) -> bool {
    use theseus_protocol::notices::{MILESTONE_MARK, OVERDUE_MARK};
    let of_a_task = w.note.starts_with(MILESTONE_MARK) || w.note.starts_with(OVERDUE_MARK);
    w.purpose.as_deref() == Some("remind") && !of_a_task && w.every.is_none() && w.next.is_none()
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
    // The same event in two of his calendars is one line.
    let mut out: Vec<DayEvent> = Vec::new();
    for (calendar, e) in &on {
        let same = |x: &DayEvent| {
            e.title.is_some()
                && x.event.title == e.title
                && (x.event.start_ms, x.event.end_ms) == (e.start_ms, e.end_ms)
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

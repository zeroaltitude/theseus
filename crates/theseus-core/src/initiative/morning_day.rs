//! The day in the morning note (issues 157 and 167): what is on today, what Theseus does about each, and what it needs from
//! the owner. The lines are the daemon's own words from the records (`project::today`), set under what the persona says and
//! never given to a model. Pure.
//!
//! - **What brings a note** is something that is on today: an event that is not over, a task or a milestone whose day it is.
//!   What goes on, what is late from before and what asks him stand in a note that goes anyway: they were said when they
//!   began, and a note that repeats them every morning says nothing.
//! - **Not in it**: what he said to just keep, what is paused, a reminder that has gone off, a routine.
//! - **It fits**: a title is cut at [`TITLE`], and lines are left out from the end, counted, until the whole message is under
//!   Discord's limit ([`fitted`]).

use theseus_protocol::stage::Stage;
use theseus_protocol::today::{DayItem, DayKind, TodayResult};

/// The most of a title that is said.
const TITLE: usize = 80;
/// The most lines of what is on, and of what asks him.
const ON: usize = 12;
const NEEDS: usize = 3;
/// What a message may hold on Discord, less a little: it counts in UTF-16.
const ROOM: usize = 1_950;

/// The day as the note says it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct MorningDay {
    /// `Fri 25 Dec`.
    pub date: String,
    pub on: Vec<String>,
    pub needs: Vec<String>,
    /// One of the lines is of today: it is worth a message of its own.
    pub brings: bool,
}

impl MorningDay {
    /// What is said of `t` at `now`; `kept` names what he has said to just keep.
    pub fn of(t: &TodayResult, now: u64, kept: &dyn Fn(&str) -> bool) -> Self {
        let mut out = MorningDay::default();
        let Some(day) = t.days.first() else {
            return out;
        };
        out.date = day.words.clone();
        let mut on: Vec<(bool, u64, String)> = Vec::new();
        for e in &day.events {
            let ev = &e.event;
            // One of many days is news on its first.
            let begins = !ev.all_day || ev.start_ms >= day.from_ms;
            if ev.end_ms.max(ev.start_ms + 1) > now {
                out.brings |= begins;
                on.push((!ev.all_day, ev.start_ms, e.line(TITLE)));
            }
        }
        let said = |i: &&DayItem| {
            let paused = i.stage.as_ref().is_some_and(|s| s.stage == Stage::Paused);
            !paused && !kept(&i.id)
        };
        for i in day.items.iter().filter(said) {
            let gone = i.kind == DayKind::Reminder && i.at_ms.is_some_and(|at| at <= now);
            if gone {
                continue;
            }
            out.brings = true;
            match i.asks() {
                true => out.needs.push(i.line(TITLE)),
                false => on.push((true, i.at_ms.unwrap_or(u64::MAX), i.line(TITLE))),
            }
        }
        for i in t.working.iter().filter(said) {
            on.push((true, u64::MAX, i.line(TITLE)));
        }
        // Stable: what has no time keeps the daemon's order.
        on.sort_by_key(|(later, at, _)| (*later, *at));
        out.on = on.into_iter().map(|(_, _, l)| l).collect();
        let (asks, late): (Vec<&DayItem>, Vec<&DayItem>) =
            t.late.iter().filter(said).partition(|i| i.asks());
        out.needs.extend(
            asks.into_iter()
                .chain(t.asks.iter().filter(said))
                .map(|i| i.line(TITLE)),
        );
        match late.len() {
            0 => {}
            1 => out.on.push("1 task is late".into()),
            n => out.on.push(format!("{n} tasks are late")),
        }
        out
    }

    fn is_empty(&self) -> bool {
        self.on.is_empty() && self.needs.is_empty()
    }

    fn text(&self, on: usize, needs: usize) -> String {
        let mut out = Vec::new();
        let mut part = |head: String, all: &[String], most: usize| {
            if all.is_empty() {
                return;
            }
            out.push(head);
            out.extend(all.iter().take(most).cloned());
            if all.len() > most {
                out.push(format!("and {} more, on Work", all.len() - most));
            }
        };
        part(format!("**Today, {}**", self.date), &self.on, on);
        part("**Theseus needs from you**".into(), &self.needs, needs);
        out.join("\n")
    }
}

/// How long Discord takes a text to be.
fn long(s: &str) -> usize {
    s.encode_utf16().count()
}

/// The note's text: what the persona said and the night's own lines (`before`), then the day, as many of its lines as fit
/// under a head of `head` characters. What stands before it is cut, by whole lines, only where it leaves no room by itself.
pub(crate) fn fitted(before: &str, day: &MorningDay, head: usize) -> String {
    let room = ROOM.saturating_sub(head);
    let before = whole_lines(before.trim_end(), room);
    if day.is_empty() {
        return before;
    }
    let (mut on, mut needs) = (day.on.len().min(ON), day.needs.len().min(NEEDS));
    loop {
        let text = day.text(on, needs);
        let gap = if before.is_empty() { 0 } else { 2 };
        if long(&before) + gap + long(&text) <= room {
            return match before.is_empty() {
                true => text,
                false => format!("{before}\n\n{text}"),
            };
        }
        match (on, needs) {
            (0, 0) => return before,
            (0, _) => needs -= 1,
            _ => on -= 1,
        }
    }
}

/// `s` in `room`, cut between lines, with how many are left out.
fn whole_lines(s: &str, room: usize) -> String {
    if long(s) <= room {
        return s.to_string();
    }
    let lines: Vec<&str> = s.lines().collect();
    for n in (0..lines.len()).rev() {
        let t = format!(
            "{}\nand {} more lines",
            lines[..n].join("\n"),
            lines.len() - n
        );
        if long(&t) <= room {
            return t;
        }
    }
    String::new()
}

#[cfg(test)]
mod tests {
    use super::*;
    use theseus_protocol::calendar::CalendarEvent;
    use theseus_protocol::stage::TaskStage;
    use theseus_protocol::today::{Day, DayEvent};

    const NOW: u64 = 1_000;

    fn item(id: &str, at: Option<u64>, stage: Stage, asks: bool) -> DayItem {
        DayItem {
            id: id.into(),
            title: id.into(),
            at_ms: at,
            at: at.map(|a| format!("t{a}")),
            stage: Some(TaskStage {
                stage,
                line: String::new(),
                asks,
                unsaid: false,
                run: None,
                without: None,
                offers: vec![],
            }),
            does: "yours".into(),
            ..Default::default()
        }
    }

    fn event(title: &str, from: u64, to: u64, all_day: bool) -> DayEvent {
        DayEvent {
            at: format!("{from}–{to}"),
            event: CalendarEvent {
                title: Some(title.into()),
                start_ms: from,
                end_ms: to,
                all_day,
                ..Default::default()
            },
            ..Default::default()
        }
    }

    fn day(events: Vec<DayEvent>, items: Vec<DayItem>) -> TodayResult {
        TodayResult {
            days: vec![Day {
                words: "Fri 25 Dec".into(),
                from_ms: 500,
                to_ms: 9_000,
                events,
                items,
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    fn of(t: &TodayResult) -> MorningDay {
        MorningDay::of(t, NOW, &|id| id == "kept")
    }

    /// A day with nothing brings nothing; what goes on, is late or asks brings nothing either, and stands in a note that
    /// goes anyway.
    #[test]
    fn a_note_comes_for_what_is_on_today_and_for_nothing_else() {
        assert_eq!(of(&day(vec![], vec![])).brings, false);
        let quiet = TodayResult {
            late: vec![
                item("a", Some(1), Stage::WithYou, false),
                item("b", Some(2), Stage::WithYou, false),
            ],
            working: vec![item("w", None, Stage::InProgress, false)],
            asks: vec![item("q", None, Stage::Blocked, true)],
            ..day(vec![], vec![])
        };
        let m = of(&quiet);
        assert!(!m.brings);
        assert_eq!(m.on, ["w: yours", "2 tasks are late"]);
        assert_eq!(m.needs, ["q: yours"]);
        assert!(of(&day(vec![event("Tide", 2_000, 3_000, false)], vec![])).brings);
        let due = item("d", Some(4_000), Stage::Scheduled, false);
        assert!(of(&day(vec![], vec![due])).brings);
    }

    /// What is over, has gone off, is paused or is only kept is not said, and brings nothing; an event of many days is news
    /// on its first.
    #[test]
    fn what_is_over_paused_or_only_kept_is_not_in_it() {
        let mut gone = item("gone", Some(900), Stage::Scheduled, false);
        gone.kind = DayKind::Reminder;
        let t = day(
            vec![event("over", 600, 1_000, false)],
            vec![
                gone,
                item("held", Some(4_000), Stage::Paused, false),
                item("kept", Some(4_000), Stage::Scheduled, false),
            ],
        );
        assert_eq!(
            of(&t),
            MorningDay {
                date: "Fri 25 Dec".into(),
                ..Default::default()
            }
        );
        let away = of(&day(vec![event("Away", 100, 8_000, true)], vec![]));
        assert_eq!((away.brings, away.on.len()), (false, 1));
        assert!(of(&day(vec![event("Away", 500, 8_000, true)], vec![])).brings);
    }

    /// Events and tasks by the clock; a task of today that asks is among what it needs, once.
    #[test]
    fn the_lines_are_by_the_clock_and_each_thing_is_said_once() {
        let t = day(
            vec![event("Tide", 3_000, 3_500, false)],
            vec![
                item("dentist", Some(2_000), Stage::Scheduled, false),
                item("rope", Some(5_000), Stage::Blocked, true),
            ],
        );
        let m = of(&t);
        assert_eq!(m.on, ["t2000 dentist: yours", "3000–3500 Tide"]);
        assert_eq!(m.needs, ["t5000 rope: yours"]);
        assert_eq!(
            fitted("Good morning.", &m, 40),
            "Good morning.\n\n**Today, Fri 25 Dec**\nt2000 dentist: yours\n3000–3500 Tide\n\
             **Theseus needs from you**\nt5000 rope: yours"
        );
        assert!(!fitted("", &m, 40).starts_with('\n'));
    }

    /// Whatever the titles, the night's lines and the head come to, it is one message that Discord takes, and what is left
    /// out is counted.
    #[test]
    fn the_whole_note_fits_in_one_message() {
        let m = MorningDay {
            date: "Fri 25 Dec".into(),
            on: (0..40)
                .map(|i| format!("{i} {}", "\u{1f9ed}".repeat(80)))
                .collect(),
            needs: vec!["What length?".into(); 9],
            brings: true,
        };
        let text = fitted("Good morning.", &m, 60);
        assert!(long(&text) + 60 <= 2_000, "{}", long(&text));
        assert!(text.contains("more, on Work"), "{text}");
        let night = (0..200)
            .map(|i| format!("a change of the night {i}"))
            .collect::<Vec<_>>()
            .join("\n");
        let text = fitted(&night, &m, 60);
        assert!(long(&text) + 60 <= 2_000);
        assert!(text.ends_with("more lines, in `theseus ledger`"), "{text}");
        // A little room left shows less of the day, never half a line.
        let text = fitted(&"x".repeat(1_700), &m, 60);
        assert!(
            long(&text) + 60 <= 2_000 && text.contains("and 40 more, on Work"),
            "{text}"
        );
    }
}

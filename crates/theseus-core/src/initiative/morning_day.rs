//! The day in the morning note (issues 157 and 167): what is on today, what Theseus does about each, and what it needs from
//! the owner. The lines are the daemon's own words from the records (`project::today`), set under what the persona says and
//! never given to a model. Pure.
//!
//! - **What brings a note** is something that is on today: an event that is not over, a task or a milestone whose day it is;
//!   and what is late or stuck and has not been said yet (`project::told`), which is said here once. What goes on, what was
//!   late before and what asks him stand in a note that goes anyway: a note that repeats them every morning says nothing.
//! - **Not in it**: what he said to just keep, what is paused, a reminder that has gone off, a routine.
//! - **A calendar that could not be read** is said in a note that goes anyway, by its own name for it.
//! - **It fits**: a title is cut at [`TITLE`], and lines are left out from the end, counted, until the whole message is under
//!   Discord's limit ([`fitted`]).

use crate::project::told::{Kind, Word};
use theseus_protocol::stage::Stage;
use theseus_protocol::today::{DayItem, DayKind, TodayResult};

/// The most of a title that is said.
const TITLE: usize = 80;
/// The most lines of what is on, of what is said once, and of what asks him.
const ON: usize = 12;
const OWED: usize = 6;
const NEEDS: usize = 3;
/// What a message may hold on Discord, less a little: it counts in UTF-16.
const ROOM: usize = 1_950;
/// What of it is the day's, where what stands before it would take all.
const DAYS: usize = 700;

/// The day as the note says it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct MorningDay {
    /// `Fri 25 Dec`.
    pub date: String,
    pub on: Vec<String>,
    pub needs: Vec<String>,
    /// What is late or stuck and was not said before, in the order of the words it was given.
    pub owed: Vec<String>,
    /// One of the lines is of today, or is new: it is worth a message of its own.
    pub brings: bool,
}

impl MorningDay {
    /// What is said of `t` at `now`; `kept` names what he has said to just keep, and `owed` is what has still to be said once.
    pub fn of(t: &TodayResult, now: u64, kept: &dyn Fn(&str) -> bool, owed: &[Word]) -> Self {
        let mut out = MorningDay {
            brings: !owed.is_empty(),
            ..Default::default()
        };
        let today = t.days.iter().take(1).flat_map(|d| &d.items);
        let on_it = |w: &Word| today.clone().find(|i| i.id == w.id);
        out.owed = owed.iter().map(|w| owed_line(w, on_it(w))).collect();
        // Said there, it is not said a second time here.
        let once = |i: &&DayItem| !owed.iter().any(|w| w.id == i.id);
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
            // Of one that he only keeps, a reminder that a conversation set is said all the same: it goes.
            !paused && (!kept(&i.id) || i.reminds.is_some())
        };
        for i in day.items.iter().filter(said).filter(once) {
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
        for i in t.working.iter().filter(said).filter(once) {
            on.push((true, u64::MAX, i.line(TITLE)));
        }
        // Stable: what has no time keeps the daemon's order.
        on.sort_by_key(|(later, at, _)| (*later, *at));
        out.on = on.into_iter().map(|(_, _, l)| l).collect();
        let (asks, late): (Vec<&DayItem>, Vec<&DayItem>) = t
            .late
            .iter()
            .filter(said)
            .filter(once)
            .partition(|i| i.asks());
        out.needs.extend(
            asks.into_iter()
                .chain(t.asks.iter().filter(said).filter(once))
                .map(|i| i.line(TITLE)),
        );
        match late.len() {
            0 => {}
            1 => out.on.push("1 task is late".into()),
            n => out.on.push(format!("{n} tasks are late")),
        }
        // It brings no note; one that goes anyway does not look as if his calendar were empty.
        out.on.extend(t.unread());
        out
    }

    /// Whether it holds no word of his day.
    pub fn is_empty(&self) -> bool {
        self.on.is_empty() && self.needs.is_empty() && self.owed.is_empty()
    }

    fn text(&self, (on, owed, needs): (usize, usize, usize)) -> String {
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
        part("**Late, or standing still**".into(), &self.owed, owed);
        part("**Theseus needs from you**".into(), &self.needs, needs);
        out.join("\n")
    }
}

/// `“Chart the reef” is late: it was due Fri 18 Dec`; of one that is on today too, when, and when he is reminded: its line of
/// the day is left out for this one.
fn owed_line(w: &Word, on: Option<&DayItem>) -> String {
    let title = theseus_protocol::today::one_line(&w.title, TITLE);
    let mut what = theseus_protocol::today::one_line(&w.what, 160);
    if let Some(at) = on.and_then(|i| i.reminds.as_deref()) {
        let stop = if what.ends_with(['.', '?', '!']) {
            ""
        } else {
            "."
        };
        what.push_str(&format!("{stop} Theseus reminds you at {at}"));
    }
    match w.kind {
        Kind::Late => format!("\u{201c}{title}\u{201d} is late: {what}"),
        Kind::Stuck => {
            let on = on.and_then(DayItem::when);
            let on = on.map(|w| format!(", and is on today ({w})"));
            let on = on.unwrap_or_default();
            format!("\u{201c}{title}\u{201d} has stood for two days or more{on}: {what}")
        }
        Kind::UsedUp | Kind::Stood => format!("\u{201c}{title}\u{201d}: {what}"),
    }
}

/// How long Discord takes a text to be.
fn long(s: &str) -> usize {
    s.encode_utf16().count()
}

/// What stands over the day in the note.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Before<'a> {
    /// What the persona said.
    pub said: &'a str,
    /// The night's own lines, each with its Undo: they are of this day alone, and come before all else that has to fit.
    pub night: &'a str,
    /// The starts and the ends of builds: what is not in this note is in the next.
    pub builds: &'a [String],
}

/// The note as it goes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Fitted {
    pub text: String,
    /// How many of what is to be said once are in it, from the first on.
    pub owed: usize,
    /// How many of the builds' lines, from the first on.
    pub builds: usize,
}

/// The note's text under a head of `head` characters: [`Before`], then the day, as many of its lines as fit. The night's lines
/// go first, then what the persona said; the day has [`DAYS`] of what is left, or all of it; and the builds' lines the rest.
pub(crate) fn fitted(before: &Before<'_>, day: &MorningDay, head: usize) -> Fitted {
    let room = ROOM.saturating_sub(head);
    let joined = |parts: &[&str]| -> String {
        let parts: Vec<&str> = parts.iter().copied().filter(|p| !p.is_empty()).collect();
        parts.join("\n\n")
    };
    let night = whole_lines(before.night.trim(), room);
    let said = whole_lines(before.said.trim(), room.saturating_sub(long(&night) + 2));
    let first = joined(&[&said, &night]);
    let left = room.saturating_sub(long(&first) + 2);
    let days = match day.is_empty() {
        true => 0,
        false => DAYS.min(left),
    };
    let builds = |n: usize| -> String {
        let mut l = before.builds[..n].to_vec();
        if n > 0 && n < before.builds.len() {
            l.push(format!(
                "- {} more, in the next note",
                before.builds.len() - n
            ));
        }
        l.join("\n")
    };
    let fits = |n: &usize| long(&builds(*n)) + 2 + days <= left;
    let n = (0..=before.builds.len()).rev().find(fits).unwrap_or(0);
    let first = joined(&[&first, &builds(n)]);
    let mut out = Fitted {
        text: first.clone(),
        owed: 0,
        builds: n,
    };
    if day.is_empty() {
        return out;
    }
    let mut most = (
        day.on.len().min(ON),
        day.owed.len().min(OWED),
        day.needs.len().min(NEEDS),
    );
    loop {
        let text = joined(&[&first, &day.text(most)]);
        if long(&text) <= room {
            out.text = text;
            out.owed = most.1;
            return out;
        }
        // What is on goes first from its end; what is said once goes last.
        match &mut most {
            (0, 0, 0) => return out,
            (on @ 1.., ..) => *on -= 1,
            (_, _, needs @ 1..) => *needs -= 1,
            (_, owed, _) => *owed -= 1,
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
                helps: None,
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
        MorningDay::of(t, NOW, &|id| id == "kept", &[])
    }

    /// A day with nothing brings nothing; what goes on, is late or asks brings nothing either, and stands in a note that
    /// goes anyway.
    #[test]
    fn a_note_comes_for_what_is_on_today_and_for_nothing_else() {
        assert!(!of(&day(vec![], vec![])).brings);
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

    /// A calendar that could not be read brings no note, and is said in one.
    #[test]
    fn a_calendar_that_could_not_be_read_is_said_and_brings_nothing() {
        use theseus_protocol::calendar::{CalendarStatus, CalendarWindow};
        let mut t = day(vec![], vec![]);
        t.calendars = vec![CalendarWindow {
            label: "Home".into(),
            status: CalendarStatus::Unreachable,
            ..Default::default()
        }];
        let m = of(&t);
        assert!(!m.brings);
        assert_eq!(m.on, ["The calendar Home could not be read"]);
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
        let mut kept = item("kept", Some(4_000), Stage::WithYou, false);
        kept.reminds = Some("t4000".into());
        assert!(of(&day(vec![], vec![kept])).brings);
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
        let good = Before {
            said: "Good morning.",
            ..Default::default()
        };
        assert_eq!(
            fitted(&good, &m, 40).text,
            "Good morning.\n\n**Today, Fri 25 Dec**\nt2000 dentist: yours\n3000–3500 Tide\n\
             **Theseus needs from you**\nt5000 rope: yours"
        );
        assert!(!fitted(&Before::default(), &m, 40).text.starts_with('\n'));
    }

    fn word(kind: Kind, id: &str) -> Word {
        Word {
            kind,
            id: id.into(),
            title: id.to_uppercase(),
            what: "it was due Fri 18 Dec".into(),
            keys: vec![],
        }
    }

    /// What is late or stuck is said once, brings a note by itself, and is in it at no second place; the count says of which it
    /// is, so that no more than that is marked as said.
    #[test]
    fn what_is_late_is_said_once_and_brings_a_note() {
        let t = TodayResult {
            late: vec![
                item("old", Some(1), Stage::WithYou, false),
                item("new", Some(2), Stage::WithYou, false),
            ],
            asks: vec![item("stuck", None, Stage::Blocked, true)],
            ..day(vec![], vec![])
        };
        let owed = [word(Kind::Late, "new"), word(Kind::Stuck, "stuck")];
        let m = MorningDay::of(&t, NOW, &|_| false, &owed);
        assert!(m.brings && m.needs.is_empty());
        assert_eq!(m.on, ["1 task is late"], "the one that was said before");
        let Fitted { text, owed: n, .. } = fitted(&Before::default(), &m, 40);
        assert_eq!(n, 2);
        assert!(
            text.contains("“NEW” is late: it was due Fri 18 Dec\n“STUCK” has stood"),
            "{text}"
        );
        // One that stands still and is due today is one line, with its time.
        let still = item("stuck", Some(4_000), Stage::Blocked, false);
        let m = MorningDay::of(&day(vec![], vec![still]), NOW, &|_| false, &owed[1..]);
        assert!(m.on.is_empty() && m.needs.is_empty());
        assert_eq!(
            m.owed,
            ["“STUCK” has stood for two days or more, and is on today (t4000): it was due Fri 18 Dec"]
        );
        let mut both = item("stuck", Some(4_000), Stage::Blocked, false);
        (both.starts, both.due) = (true, Some("t8000".into()));
        let m = MorningDay::of(&day(vec![], vec![both]), NOW, &|_| false, &owed[1..]);
        assert!(
            m.owed[0].contains("on today (from t4000, due t8000):"),
            "{:?}",
            m.owed
        );
        // One that he is reminded of today, late since yesterday: one line, with its reminder.
        let mut again = item("new", Some(4_000), Stage::WithYou, false);
        again.reminds = Some("t4000".into());
        let t = day(vec![], vec![again]);
        let m = MorningDay::of(&t, NOW, &|_| false, &owed[..1]);
        assert!(m.on.is_empty() && m.needs.is_empty());
        assert_eq!(
            m.owed,
            ["“NEW” is late: it was due Fri 18 Dec. Theseus reminds you at t4000"]
        );
        let many: Vec<Word> = (0..9).map(|i| word(Kind::Late, &format!("t{i}"))).collect();
        let m = MorningDay::of(&day(vec![], vec![]), NOW, &|_| false, &many);
        let Fitted { text, owed: n, .. } = fitted(&Before::default(), &m, 40);
        assert_eq!((n, text.contains("and 3 more")), (6, true), "{text}");
        let none = fitted(&Before::default(), &m, 1_900);
        assert_eq!(none.owed, 0, "what does not fit is not said");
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
            owed: vec![],
            brings: true,
        };
        let text = |b: Before<'_>, m: &MorningDay| {
            let f = fitted(&b, m, 60);
            assert!(long(&f.text) + 60 <= 2_000, "{}", long(&f.text));
            f
        };
        let good = Before {
            said: "Good morning.",
            ..Default::default()
        };
        let f = text(good, &m);
        assert!(f.text.contains("more, on Work"), "{}", f.text);
        // The builds' lines give way to the day, whole lines, and those that are left out are counted: the next note has them.
        let builds: Vec<String> = (0..60)
            .map(|i| format!("- started work on: thing {i}"))
            .collect();
        let long_night = Before {
            builds: &builds,
            ..good
        };
        let f = text(long_night, &m);
        assert!(f.builds > 5 && f.builds < 60, "{}", f.builds);
        let left = format!("- {} more, in the next note\n\n**Today, ", 60 - f.builds);
        assert!(f.text.contains(&left) && f.text.contains(&builds[f.builds - 1]));
        assert!(!f.text.contains(&builds[f.builds]));
        let alone = text(long_night, &MorningDay::default());
        assert!(alone.builds > f.builds);
        // The night's own, each with its Undo, are whole as long as they fit at all: the day takes what they leave.
        let undo = (0..22)
            .map(|i| {
                format!("a change of the night {i}, and how to take it back: `theseus undo {i}`")
            })
            .collect::<Vec<_>>()
            .join("\n");
        let f = text(
            Before {
                night: &undo,
                ..long_night
            },
            &m,
        );
        assert!(f.text.contains(&undo), "{}", f.text);
        assert_eq!(f.builds, 0);
        let more = undo.repeat(3);
        let f = text(
            Before {
                night: &more,
                ..good
            },
            &m,
        );
        assert!(f.text.ends_with(" more lines"), "{}", f.text);
    }
}

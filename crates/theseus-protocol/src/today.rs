//! `project.today` (issues 157 and 167): what is on, day by day. The calendar's events beside the owner's own tasks, with
//! how each stands and what Theseus does about it. The owner's, on a private connection only: it holds the titles of his
//! events and his tasks. A read: nothing of it is stored, and it is in no notification and no ledger row.
//!
//! One answer for the page, the terminal, his direct messages and the morning note (`theseus_core::project::today` makes
//! it), and one set of words for the three that write it out ([`TodayResult::lines`]).

use serde::{Deserialize, Serialize};

use crate::calendar::{CalendarEvent, CalendarStatus, CalendarWindow};
use crate::plan::PlanPlace;
use crate::stage::TaskStage;

/// The most days one answer holds.
pub const MOST_DAYS: u32 = 14;

/// `project.today`: today and the days after it, on the daemon's clock.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TodayParams {
    /// How many days, today the first (1 where it is left out, 14 at the most).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub days: Option<u32>,
    /// Set by the Discord binding: the channel and user it was asked from, which the place rule judges.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub discord: Option<crate::DiscordOrigin>,
}

/// What a line of a day is.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DayKind {
    #[default]
    Task,
    Milestone,
    /// A reminder that is no task's: `wake.at`'s.
    Reminder,
}

/// One task, milestone or reminder.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DayItem {
    /// `tsk_…`, or a reminder's `wak_…`.
    pub id: String,
    pub title: String,
    pub kind: DayKind,
    /// The time that puts it on its day: when it is due, or when it starts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub at_ms: Option<u64>,
    /// That time is when it starts, not when it is due.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub starts: bool,
    /// `09:00` of that time on the daemon's clock.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub at: Option<String>,
    /// `17:00`, where that time is its start and it is due later on the same day.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub due: Option<String>,
    /// How many days late it is, for one that is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub late_days: Option<u32>,
    /// Where it is, of a task or a milestone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub place: Option<PlanPlace>,
    /// How it stands.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub stage: Option<TaskStage>,
    /// What Theseus does about it, in a few words: `Theseus reminds you`.
    pub does: String,
    /// `10:00`, where he is reminded of it on this day and that is still to come: `does` has it in words. For the morning
    /// note alone, whose line of what is late says it too; it is not sent.
    #[serde(skip)]
    #[cfg_attr(test, ts(skip))]
    pub reminds: Option<String>,
}

impl DayItem {
    /// Whether it asks the owner for something.
    pub fn asks(&self) -> bool {
        self.stage.as_ref().is_some_and(|s| s.asks)
    }

    /// When it is on its day: `17:00`, `from 09:00`, `from 09:00, due 17:00`.
    pub fn when(&self) -> Option<String> {
        let at = self.at.as_deref()?;
        Some(match (self.starts, &self.due) {
            (true, Some(due)) => format!("from {at}, due {due}"),
            (true, None) => format!("from {at}"),
            _ => at.to_string(),
        })
    }

    /// `15:00 Ring the dentist: Theseus reminds you`, at most `title` characters of its title.
    pub fn line(&self, title: usize) -> String {
        let at = self.when().map(|w| format!("{w} "));
        let late = self.late_days.map(|n| match n {
            1 => ", a day late".to_string(),
            n => format!(", {n} days late"),
        });
        let mut title = one_line(&self.title, title);
        let does = match self.does.is_empty() {
            true => String::new(),
            false => {
                title.truncate(title.trim_end_matches(['.', ':']).len());
                format!(": {}", self.does)
            }
        };
        format!(
            "{}{title}{does}{}",
            at.unwrap_or_default(),
            late.unwrap_or_default()
        )
    }
}

/// An event on one day, of the calendar at `calendar` in [`TodayResult::calendars`].
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DayEvent {
    pub calendar: u32,
    pub event: CalendarEvent,
    /// `09:00–09:30`, or `all day`; of one that began before this day or goes on after it, what is of this day.
    pub at: String,
    /// Another event of the day overlaps it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub clash: bool,
}

impl DayEvent {
    /// `09:00–09:30 Harbour committee`, at most `title` characters of its title.
    pub fn line(&self, title: usize) -> String {
        let name = match (&self.event.title, self.event.busy) {
            (Some(t), _) if !t.trim().is_empty() => one_line(t, title),
            (_, true) => "Busy".to_string(),
            _ => "(no title)".to_string(),
        };
        let clash = if self.clash {
            " (at the same time as another)"
        } else {
            ""
        };
        format!("{} {name}{clash}", self.at)
    }
}

/// One day.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Day {
    /// `2026-12-25`, as a date is typed.
    pub day: String,
    /// `Fri 25 Dec`.
    pub words: String,
    pub from_ms: u64,
    pub to_ms: u64,
    /// By their start, the all-day ones first; one he declined is left out.
    pub events: Vec<DayEvent>,
    /// By their time, then in his order.
    pub items: Vec<DayItem>,
}

impl Day {
    /// The day's events and items as one list by the clock, a line each.
    pub fn lines(&self) -> Vec<String> {
        let events =
            (self.events.iter()).map(|e| ((!e.event.all_day, e.event.start_ms), e.line(WHOLE)));
        let items =
            (self.items.iter()).map(|i| ((true, i.at_ms.unwrap_or(u64::MAX)), i.line(WHOLE)));
        let mut all: Vec<((bool, u64), String)> = events.chain(items).collect();
        all.sort_by_key(|(at, _)| *at);
        all.into_iter().map(|(_, l)| l).collect()
    }
}

/// What is on.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TodayResult {
    /// Today first.
    pub days: Vec<Day>,
    /// Open, and its day is over: in his order. None of these is on a day above.
    pub late: Vec<DayItem>,
    /// What Theseus works on now and has no date in these days.
    pub working: Vec<DayItem>,
    /// What asks him something and is none of the above.
    pub asks: Vec<DayItem>,
    /// The calendars that were read, their events told by day; one that could not be read says why.
    pub calendars: Vec<CalendarWindow>,
}

/// The morning note's and the terminal's lines, in the order they are read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TodayLines {
    pub on: Vec<String>,
    /// What he is needed for.
    pub needs: Vec<String>,
    /// A calendar that could not be read.
    pub unread: Vec<String>,
}

impl TodayResult {
    /// Whether there is nothing at all to say of today.
    pub fn is_empty_today(&self) -> bool {
        self.days
            .first()
            .is_none_or(|d| d.events.is_empty() && d.items.is_empty())
            && self.late.is_empty()
            && self.working.is_empty()
            && self.asks.is_empty()
    }

    /// The calendars that could not be read, a line each.
    pub fn unread(&self) -> Vec<String> {
        (self.calendars.iter())
            .filter(|c| {
                !matches!(
                    c.status,
                    CalendarStatus::Ok | CalendarStatus::BusyOnly | CalendarStatus::Off
                )
            })
            .map(|c| format!("The calendar {} could not be read", c.label))
            .collect()
    }

    /// What stands where a day has nothing: with a calendar that could not be read, only what is known.
    pub fn nothing(&self) -> &'static str {
        match self.unread().is_empty() {
            true => "Nothing is on.",
            false => "Nothing is known to be on.",
        }
    }

    /// Today, a line for each thing, each thing once: by the clock, then what is late, then what Theseus works on. What asks
    /// him stands apart, with what it asks.
    pub fn lines(&self) -> TodayLines {
        let mut out = TodayLines {
            unread: self.unread(),
            ..Default::default()
        };
        let mut timed: Vec<(bool, u64, String)> = Vec::new();
        let day = self.days.first();
        for e in day.iter().flat_map(|d| &d.events) {
            timed.push((!e.event.all_day, e.event.start_ms, e.line(WHOLE)));
        }
        let on = day.iter().flat_map(|d| &d.items);
        for i in on.chain(&self.late).chain(&self.working).chain(&self.asks) {
            match (i.asks(), i.at_ms.filter(|_| i.late_days.is_none())) {
                (true, _) => out.needs.push(i.line(WHOLE)),
                (false, Some(at)) => timed.push((true, at, i.line(WHOLE))),
                (false, None) => timed.push((true, u64::MAX, i.line(WHOLE))),
            }
        }
        // Stable: what has no time keeps the order it came in.
        timed.sort_by_key(|(later, at, _)| (*later, *at));
        out.on = timed.into_iter().map(|(_, _, l)| l).collect();
        out
    }
}

/// `v` as it is, at most `most` lines, and what is left out counted.
pub fn at_most(mut v: Vec<String>, most: usize) -> Vec<String> {
    if v.len() > most {
        let left = v.len() - most;
        v.truncate(most);
        v.push(format!("and {left} more"));
    }
    v
}

/// The longest a title is (`plan`'s own limit): where a line stands by itself, it is said whole.
const WHOLE: usize = 200;

/// `s` on one line, `most` characters of it at the most.
pub fn one_line(s: &str, most: usize) -> String {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    match s.char_indices().nth(most) {
        Some(_) => {
            let cut: String = s.chars().take(most.saturating_sub(1)).collect();
            format!("{}\u{2026}", cut.trim_end())
        }
        None => s,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stage::Stage;

    fn item(title: &str, at: Option<(u64, &str)>, does: &str, asks: bool) -> DayItem {
        DayItem {
            id: format!("tsk_{title}"),
            title: title.into(),
            at_ms: at.map(|a| a.0),
            at: at.map(|a| a.1.into()),
            stage: Some(TaskStage {
                stage: if asks { Stage::Blocked } else { Stage::WithYou },
                asks,
                pill: Default::default(),
                beside: String::new(),
                line: String::new(),
                unsaid: false,
                run: None,
                without: None,
                helps: None,
                offers: vec![],
                reason: None,
            }),
            does: does.into(),
            ..Default::default()
        }
    }

    fn event(at: &str, start_ms: u64, title: &str, all_day: bool) -> DayEvent {
        DayEvent {
            at: at.into(),
            event: CalendarEvent {
                start_ms,
                title: Some(title.into()),
                all_day,
                ..Default::default()
            },
            ..Default::default()
        }
    }

    /// Events and tasks are one list by the clock, an all-day event first, what has no time after what has one; what asks him
    /// is said once, apart.
    #[test]
    fn today_is_one_list_by_the_clock_and_each_thing_is_in_it_once() {
        let mut late = item("Paint the buoys.", Some((1, "09:00")), "yours", false);
        late.late_days = Some(2);
        late.at = None;
        let t = TodayResult {
            days: vec![Day {
                events: vec![
                    event("09:00–09:30", 9, "Harbour\n committee", false),
                    event("all day", 0, "Holiday", true),
                ],
                items: vec![
                    item(
                        "Ring the dentist",
                        Some((8, "08:00")),
                        "Theseus reminds you",
                        false,
                    ),
                    item("Order the rope", Some((10, "10:00")), "which length?", true),
                ],
                ..Default::default()
            }],
            late: vec![late],
            working: vec![item("Compare the two", None, "Theseus is on it", false)],
            ..Default::default()
        };
        let l = t.lines();
        assert_eq!(
            l.on,
            [
                "all day Holiday",
                "08:00 Ring the dentist: Theseus reminds you",
                "09:00–09:30 Harbour committee",
                "Paint the buoys: yours, 2 days late",
                "Compare the two: Theseus is on it",
            ]
        );
        assert_eq!(l.needs, ["10:00 Order the rope: which length?"]);
        assert!(!t.is_empty_today());
        assert!(TodayResult::default().is_empty_today());
    }

    /// A list too long says how much it leaves out, and one that fits is as it was.
    #[test]
    fn a_long_day_is_cut_and_counted() {
        let v = |n: usize| (0..n).map(|i| i.to_string()).collect::<Vec<_>>();
        assert_eq!(at_most(v(3), 3), v(3));
        assert_eq!(at_most(v(5), 3), ["0", "1", "2", "and 2 more"]);
    }

    /// Only a calendar that was asked and did not answer is named; one that is off is his own choice.
    #[test]
    fn a_calendar_that_did_not_answer_is_named() {
        let c = |label: &str, status| CalendarWindow {
            label: label.into(),
            status,
            ..Default::default()
        };
        let t = TodayResult {
            calendars: vec![
                c("Home", CalendarStatus::Ok),
                c("Boat", CalendarStatus::Unreachable),
                c("None", CalendarStatus::Off),
            ],
            ..Default::default()
        };
        assert_eq!(t.unread(), ["The calendar Boat could not be read"]);
        assert_eq!(t.nothing(), "Nothing is known to be on.");
        assert_eq!(TodayResult::default().nothing(), "Nothing is on.");
    }
}

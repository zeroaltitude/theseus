//! A day made from given facts, at a given time: no test here asks what time it is.

use super::*;
use theseus_protocol::calendar::CalendarStatus;
use theseus_protocol::plan::INBOX;
use theseus_protocol::tasks::TaskState;

const HOUR: u64 = 3_600_000;
const DAY: u64 = 24 * HOUR;
/// A midnight of a clock with no zone.
const MON: u64 = 20_000 * DAY;

fn midnight(ms: u64) -> u64 {
    ms / DAY * DAY
}

fn task(id: &str, due: Option<u64>) -> TaskRecord {
    TaskRecord {
        id: id.into(),
        title: id.to_uppercase(),
        parent: Some(INBOX.into()),
        owner: "owner".into(),
        due_at_ms: due,
        ..Default::default()
    }
}

fn stage(stage: Stage, asks: bool, run: bool) -> TaskStage {
    TaskStage {
        stage,
        pill: Default::default(),
        beside: String::new(),
        line: format!("line of {}", stage.word()),
        asks,
        unsaid: false,
        run: run.then(|| "ses_run".to_string()),
        without: None,
        helps: None,
        offers: vec![],
        reason: None,
    }
}

fn event(key: &str, from: u64, to: u64) -> CalendarEvent {
    CalendarEvent {
        key: key.into(),
        same: Some(key.into()),
        title: Some(key.into()),
        start_ms: from,
        end_ms: to,
        ..Default::default()
    }
}

fn reminder(id: &str, note: &str, at: u64) -> WakeInfo {
    serde_json::from_value(serde_json::json!({
        "wake_id": id, "short": id, "session_id": "ses_home", "execution_id": "exe_home", "due_at_ms": at,
        "due_local": "", "note": note, "set_at_ms": 0, "state": "waiting", "purpose": "remind", "title": note}))
    .unwrap()
}

struct World {
    list: TaskListResult,
    wakes: Vec<WakeInfo>,
    calendars: Vec<CalendarWindow>,
    looks: Vec<&'static str>,
    taken: Vec<&'static str>,
}

impl World {
    fn new(tasks: Vec<(TaskRecord, Option<TaskStage>)>) -> Self {
        let mut list = TaskListResult::default();
        for (t, s) in tasks {
            if let Some(s) = s {
                list.stages.insert(t.id.clone(), s);
            }
            list.next.push(t.id.clone());
            list.records.push(t);
        }
        World {
            list,
            wakes: vec![],
            calendars: vec![],
            looks: vec![],
            taken: vec![],
        }
    }

    fn calendar(mut self, label: &str, events: Vec<CalendarEvent>) -> Self {
        self.calendars.push(CalendarWindow {
            id: label.into(),
            label: label.into(),
            status: CalendarStatus::Ok,
            events,
            ..Default::default()
        });
        self
    }

    fn days(&self, now: u64, n: u32) -> TodayResult {
        let hm = |ms: u64| format!("{:02}:{:02}", ms % DAY / HOUR, ms % HOUR / 60_000);
        let day = |ms: u64| (format!("day-{}", ms / DAY), format!("Day {}", ms / DAY));
        today(
            now,
            &spans(now, n, &midnight),
            Reads {
                list: &self.list,
                wakes: &self.wakes,
                calendars: self.calendars.clone(),
                hm: &hm,
                day: &day,
                mask: &|s| s.replace("hush", "[redacted]"),
                looks: &|id| self.looks.contains(&id),
                taken: &|id| self.taken.contains(&id),
                midnight: &midnight,
            },
        )
    }
}

fn ids(v: &[DayItem]) -> Vec<&str> {
    v.iter().map(|i| i.id.as_str()).collect()
}

/// Each task is in one place: on its day, late, asking, or worked on; one with no date that nobody works on is on no day.
#[test]
fn each_task_is_told_once_where_it_belongs() {
    let yours = || Some(stage(Stage::WithYou, false, false));
    let w = World::new(vec![
        (task("noon", Some(MON + 12 * HOUR)), yours()),
        (
            task("early", Some(MON + 9 * HOUR)),
            Some(stage(Stage::Blocked, true, false)),
        ),
        (task("tomorrow", Some(MON + DAY + HOUR)), yours()),
        (task("far", Some(MON + 9 * DAY)), yours()),
        (
            task("farasks", Some(MON + 9 * DAY)),
            Some(stage(Stage::Blocked, true, false)),
        ),
        (task("late", Some(MON - HOUR)), yours()),
        (task("later", Some(MON - 30 * HOUR)), yours()),
        (task("at_midnight", Some(MON - DAY)), yours()),
        (
            task("run", None),
            Some(stage(Stage::InProgress, false, true)),
        ),
        (task("asks", None), Some(stage(Stage::Blocked, true, false))),
        (task("idle", None), yours()),
        // What the daemon does not count as his has no stage.
        (task("agents", Some(MON + 9 * HOUR)), None),
        (
            TaskRecord {
                state: TaskState::Done,
                ..task("done", Some(MON + 9 * HOUR))
            },
            Some(stage(Stage::Done, false, false)),
        ),
    ]);
    let t = w.days(MON + 10 * HOUR, 2);
    assert_eq!(ids(&t.days[0].items), ["early", "noon"]);
    assert_eq!(ids(&t.days[1].items), ["tomorrow"]);
    assert_eq!(ids(&t.late), ["late", "later", "at_midnight"]);
    let late: Vec<_> = t.late.iter().map(|i| i.late_days).collect();
    assert_eq!(late, [Some(1), Some(2), Some(1)]);
    assert_eq!(ids(&t.working), ["run"]);
    assert_eq!(ids(&t.asks), ["farasks", "asks"]);
    assert_eq!(t.days[0].day, format!("day-{}", MON / DAY));
}

/// One with a start is on the day it starts and on the day it is due, and once where that is one day; a start that is past
/// says nothing any more. Two at one time stand in the daemon's order.
#[test]
fn a_start_and_a_date_are_each_on_their_day() {
    use theseus_protocol::plan_more::PlanMore;
    let its = |id: &str, due| (task(id, due), Some(stage(Stage::Scheduled, false, false)));
    let mut w = World::new(vec![
        its("two", Some(MON + DAY + HOUR)),
        its("one", Some(MON + 5 * HOUR)),
        its("begun", None),
        its("first", Some(MON + 5 * HOUR)),
    ]);
    for (id, start) in [
        ("two", MON + 9 * HOUR),
        ("one", MON + 3 * HOUR),
        ("begun", MON - DAY),
    ] {
        let more = PlanMore {
            start_at_ms: Some(start),
            ..Default::default()
        };
        w.list.more.insert(id.into(), more);
    }
    w.list.next = ["first", "one", "two", "begun"].map(String::from).to_vec();
    let t = w.days(MON, 2);
    let on = |d: usize| -> Vec<(&str, bool, Option<&str>)> {
        (t.days[d].items.iter())
            .map(|i| (i.id.as_str(), i.starts, i.at.as_deref()))
            .collect()
    };
    let (three, five, nine) = (Some("03:00"), Some("05:00"), Some("09:00"));
    assert_eq!(
        on(0),
        [
            ("one", true, three),
            ("first", false, five),
            ("two", true, nine)
        ]
    );
    assert_eq!(on(1), [("two", false, Some("01:00"))]);
    assert_eq!(
        t.days[0].items[0].line(80),
        "from 03:00, due 05:00 ONE: Theseus reminds you"
    );
    // Its reminder comes when it is due, on the other day.
    assert_eq!(t.days[0].items[2].line(80), "from 09:00 TWO: yours");
    // Once it has begun, what is ahead of it is that it is due.
    let t = w.days(MON + 4 * HOUR, 1);
    let one = t.days[0].items.iter().find(|i| i.id == "one").unwrap();
    assert_eq!(one.line(80), "05:00 ONE: Theseus reminds you");
}

/// A milestone of an open project is on its day; one of a project that is closed is on none.
#[test]
fn a_milestone_is_on_its_day_while_its_project_is_open() {
    let project = |id: &str, state| TaskRecord {
        kind: TaskKind::Project,
        parent: None,
        state,
        ..task(id, None)
    };
    let stone = |id: &str, of: &str| TaskRecord {
        kind: TaskKind::Milestone,
        parent: Some(of.into()),
        ..task(id, Some(MON + 9 * HOUR))
    };
    let w = World::new(vec![
        (project("open", TaskState::Accepted), None),
        (project("closed", TaskState::Done), None),
        (stone("m1", "open"), None),
        (stone("m2", "closed"), None),
    ]);
    let t = w.days(MON, 1);
    assert_eq!(ids(&t.days[0].items), ["m1"]);
    assert_eq!(t.days[0].items[0].kind, DayKind::Milestone);
}

/// A task's own reminder is the task; a reminder of its own is a line, and one that repeats is none.
#[test]
fn a_reminder_is_a_line_unless_it_is_a_tasks_or_repeats() {
    let mut w = World::new(vec![]);
    let mut daily = reminder("wak_daily", "Water the plants", MON + 8 * HOUR);
    daily.every = Some("1d".into());
    let mut run = reminder("wak_run", "a routine", MON + 8 * HOUR);
    run.purpose = Some("routine".into());
    w.wakes = vec![
        reminder("wak_own", "Take the bread out", MON + 7 * HOUR),
        reminder("wak_task", "⚑ Ring the dentist", MON + 8 * HOUR),
        WakeInfo {
            paused: true,
            ..reminder("wak_held", "Air the sails", MON + 8 * HOUR)
        },
        daily,
        run,
        reminder("wak_next", "Bins", MON + 2 * DAY),
    ];
    let t = w.days(MON, 2);
    assert_eq!(ids(&t.days[0].items), ["wak_own"]);
    assert_eq!(
        t.days[0].items[0].line(80),
        "07:00 Take the bread out: Theseus reminds you"
    );
    assert!(t.days[1].items.is_empty());
}

/// Events: the all-day ones first, then by the clock; one over midnight is on both days with what is of each; two at one
/// time are marked, one that begins as the other ends is not; a declined one is left out, one in two calendars is one, and
/// two that are not the same are two, whatever they are called and wherever they are.
#[test]
fn a_days_events_are_in_order_and_say_what_is_of_this_day() {
    let mut declined = event("no", MON + 9 * HOUR, MON + 10 * HOUR);
    declined.self_response = Some("declined".into());
    let mut all_day = event("holiday", MON, MON + DAY);
    all_day.all_day = true;
    let w = World::new(vec![])
        .calendar(
            "Home",
            vec![
                event("late", MON + 23 * HOUR, MON + 26 * HOUR),
                event("b", MON + 9 * HOUR + 30 * 60_000, MON + 11 * HOUR),
                event("a", MON + 9 * HOUR, MON + 10 * HOUR),
                event("c", MON + 11 * HOUR, MON + 12 * HOUR),
                declined,
                all_day,
                event("point", MON + 13 * HOUR, MON + 13 * HOUR),
            ],
        )
        .calendar("Boat", vec![event("a", MON + 9 * HOUR, MON + 10 * HOUR)]);
    let t = w.days(MON + 5 * HOUR, 2);
    let said = |d: usize| -> Vec<(String, bool)> {
        (t.days[d].events.iter())
            .map(|e| (format!("{} {}", e.at, e.event.key), e.clash))
            .collect()
    };
    let review = |key: &str| CalendarEvent {
        title: Some("Review".into()),
        ..event(key, MON, MON + HOUR)
    };
    let one = World::new(vec![]).calendar("Home", vec![review("r1"), review("r2")]);
    let two = World::new(vec![]).calendar("Home", vec![review("r1")]);
    for w in [one, two.calendar("Boat", vec![review("r2")])] {
        let t = w.days(MON, 1);
        assert_eq!(t.days[0].events.len(), 2);
        assert!(t.days[0].events.iter().all(|e| e.clash));
    }
    let on = |s: &str, c| (s.to_string(), c);
    assert_eq!(
        said(0),
        [
            on("all day holiday", false),
            on("09:00–10:00 a", true),
            on("09:30–11:00 b", true),
            on("11:00–12:00 c", false),
            on("13:00 point", false),
            on("from 23:00 late", false),
        ]
    );
    assert_eq!(said(1), [on("until 02:00 late", false)]);
    assert!(
        t.calendars.iter().all(|c| c.events.is_empty()),
        "they are told by day"
    );
    assert_eq!(t.days[0].events[1].calendar, 0);
}

/// A day on which the clock is changed is as long as it is, and the next begins where it ends.
#[test]
fn days_follow_the_clock_over_a_change() {
    // The second day has 23 hours, the third 25.
    let edges = [0, DAY, 2 * DAY - HOUR, 3 * DAY, 4 * DAY].map(|d| MON + d);
    let midnight = |ms: u64| *edges.iter().rev().find(|e| **e <= ms).unwrap();
    let s = spans(MON + 20 * HOUR, 4, &midnight);
    let got: Vec<(u64, u64)> = s.iter().map(|s| (s.from_ms, s.to_ms)).collect();
    let want: Vec<(u64, u64)> = edges.windows(2).map(|w| (w[0], w[1])).collect();
    assert_eq!(got, want);
}

/// What Theseus does about it, by how it stands and whose it is.
#[test]
fn what_theseus_does_is_said_in_a_few_words() {
    let his = task("a", Some(MON));
    let its = TaskRecord {
        owner: "theseus".into(),
        ..task("a", Some(MON))
    };
    let due = On::Due { begun: false };
    let about = |on: On| About {
        on,
        help: None,
        now: MON - HOUR,
        reminds: vec![],
        taken: false,
        silent: false,
        apart: false,
    };
    let say = |t: &TaskRecord, s: Stage, run: bool| does(t, &stage(s, false, run), &about(due));
    let at = |t: &TaskRecord, on: On| does(t, &stage(Stage::Scheduled, false, false), &about(on));
    assert_eq!(at(&his, On::Start), "yours");
    assert_eq!(at(&his, On::Both), "Theseus reminds you");
    assert_eq!(at(&its, On::Start), "Theseus starts on it");
    assert_eq!(
        at(&its, On::Due { begun: true }),
        "Theseus is to be done by then"
    );
    assert_eq!(say(&his, Stage::Scheduled, false), "Theseus reminds you");
    assert_eq!(say(&its, Stage::Scheduled, false), "Theseus starts on it");
    assert_eq!(say(&its, Stage::InProgress, true), "Theseus is on it");
    assert_eq!(say(&its, Stage::Ready, false), "Theseus starts on it");
    // Its start is past, so it is his to do already; its reminder is still to come, until it has gone.
    assert_eq!(say(&his, Stage::WithYou, false), "Theseus reminds you");
    let gone = About {
        now: MON,
        ..about(due)
    };
    let gone = does(&his, &stage(Stage::WithYou, false, false), &gone);
    assert_eq!(gone, "yours");
    let kept = Help::default();
    let kept = About {
        help: Some(&kept),
        ..about(due)
    };
    let kept = does(&his, &stage(Stage::WithYou, false, false), &kept);
    assert_eq!(kept, "yours");
    assert_eq!(say(&his, Stage::Paused, false), "paused");
    // What it asks or waits for is said whole.
    assert_eq!(say(&its, Stage::Blocked, false), "line of Blocked");
}

/// A date of which nothing was said reminds, also while the task waits for another; one that he has paused does not.
#[test]
fn a_plain_date_reminds_behind_a_blocker_too() {
    let blocked = |id: &str, h: u64| {
        let s = stage(Stage::Blocked, false, false);
        (task(id, Some(MON + h * HOUR)), Some(s))
    };
    let mut w = World::new(vec![blocked("plain", 19), blocked("still", 20)]);
    w.wakes.push(WakeInfo {
        paused: true,
        ..reminder(&remind::due_id("still"), "\u{2691} still", MON + 20 * HOUR)
    });
    assert_eq!(
        w.days(MON + HOUR, 1).days[0].lines(),
        [
            "19:00 PLAIN: line of Blocked. Theseus reminds you at 19:00",
            "20:00 STILL: line of Blocked",
        ]
    );
}

/// A reminder that a conversation set for a task is on that task's line, whatever he chose for the task, and is no second line
/// beside it; one that is paused is promised nowhere, and of a task that is paused it is a line of its own.
#[test]
fn a_conversations_reminder_is_on_the_line_of_its_task() {
    use theseus_protocol::help::{Apart, RemindAt};
    use theseus_protocol::plan_more::PlanMore;
    let with = |helps: &str| {
        let mut s = stage(Stage::WithYou, false, false);
        s.helps = Some(helps.into());
        Some(s)
    };
    let mut w = World::new(vec![
        // Kept but for it; it at its date; with one of its own on the same day; late, and it is today.
        (
            task("call", Some(MON + 15 * HOUR)),
            with("Theseus reminds you Mon, 15:00"),
        ),
        (
            task("rope", None),
            with("Theseus reminds you Mon, 11:00 and Mon, 14:00"),
        ),
        (
            task("old", Some(MON - DAY)),
            with("Theseus reminds you Mon, 10:00 and Mon, 16:00"),
        ),
        (
            task("quiet", Some(MON + 12 * HOUR)),
            with("Kept: nothing is said of it"),
        ),
        (
            task("held", Some(MON + 13 * HOUR)),
            Some(stage(Stage::Paused, false, false)),
        ),
        // Its line says what it waits for, and all the same when he is reminded; so does one whose own reminder is paused.
        (
            task("wait", Some(MON + 17 * HOUR)),
            Some(stage(Stage::Blocked, false, false)),
        ),
        (
            task("mixed", Some(MON + 18 * HOUR)),
            with("Its reminder on Mon, 11:00 is paused · Theseus reminds you Mon, 18:00"),
        ),
    ]);
    for (id, own, at) in [
        ("wait", None, 17),
        ("mixed", Some(11), 18),
        ("call", None, 15),
        ("rope", Some(11), 14),
        ("old", Some(16), 10),
        ("quiet", None, 9),
        ("held", None, 8),
    ] {
        let wake = format!("wak_{id}");
        w.wakes
            .push(reminder(&wake, &format!("say {id}"), MON + at * HOUR));
        let help = Help {
            remind: own.map(|h| RemindAt::At(MON + h * HOUR)),
            apart: Some(Apart {
                wake,
                at_ms: MON + at * HOUR,
                held: id == "quiet",
            }),
            ..Default::default()
        };
        let more = PlanMore {
            help: Some(help),
            ..Default::default()
        };
        w.list.more.insert(id.into(), more);
    }
    let at = |w: &World, id: &str| w.wakes.iter().position(|x| x.wake_id == id).unwrap();
    let (quiet, held) = (at(&w, "wak_quiet"), at(&w, "wak_held"));
    w.wakes[quiet].paused = true;
    // Every morning: the next one is said beside the task that he holds, also where no other that repeats is.
    w.wakes[held].every = Some("1d".into());
    w.wakes.push(WakeInfo {
        paused: true,
        ..reminder(&remind::due_id("mixed"), "\u{2691} mixed", MON + 11 * HOUR)
    });
    let t = w.days(MON + HOUR, 1);
    assert_eq!(
        t.days[0].lines(),
        [
            "08:00 say held: Theseus reminds you",
            "10:00 OLD: Theseus reminds you, and at 16:00",
            "11:00 ROPE: Theseus reminds you, and at 14:00",
            "12:00 QUIET: yours",
            "13:00 HELD: paused",
            "15:00 CALL: Theseus reminds you Mon, 15:00",
            "17:00 WAIT: line of Blocked. Theseus reminds you at 17:00",
            "18:00 MIXED: yours, its reminder paused. Theseus reminds you at 18:00",
        ]
    );
    let reminds = |id: &str| {
        let i = t.days[0].items.iter().find(|i| i.id == id).unwrap();
        i.reminds.clone()
    };
    assert_eq!(reminds("call").as_deref(), Some("15:00"));
    assert_eq!(reminds("rope").as_deref(), Some("11:00 and 14:00"));
    assert_eq!(reminds("quiet"), None);
}

/// What he answered about a task is what its line says, and the day he is reminded is a day of it: one he only keeps is never
/// late, one that is looked into is worked on, and a reminder at another time than its date has a line of its own.
#[test]
fn a_task_is_on_the_day_he_is_reminded_and_says_what_he_chose() {
    use theseus_protocol::help::{Found, RemindAt};
    use theseus_protocol::plan_more::PlanMore;
    let said = |helps: &str| {
        let mut s = stage(Stage::WithYou, false, false);
        s.helps = Some(helps.into());
        Some(s)
    };
    let mut w = World::new(vec![
        (
            task("dentist", Some(MON + DAY + 9 * HOUR)),
            said("Theseus reminds you Mon, 18:00"),
        ),
        (
            task("oil", Some(MON + 16 * HOUR)),
            said("Theseus reminds you Mon, 15:00"),
        ),
        (
            task("kept", Some(MON - DAY)),
            said("Kept: nothing is said of it"),
        ),
        (
            task("today", Some(MON + 12 * HOUR)),
            said("Kept: nothing is said of it"),
        ),
        (task("rope", None), said("Theseus looks into it")),
        (task("salt", None), said("Theseus looked into it")),
        (
            task("old", Some(MON - DAY)),
            said("Theseus reminds you Mon, 10:00"),
        ),
    ]);
    let help = |remind: Option<u64>, look: bool| Help {
        remind: remind.map(RemindAt::At),
        look,
        ..Default::default()
    };
    for (id, h, found) in [
        ("dentist", help(Some(MON + 18 * HOUR), false), false),
        ("oil", help(Some(MON + 15 * HOUR), false), false),
        ("kept", help(None, false), false),
        ("today", help(None, false), false),
        ("rope", help(None, true), false),
        ("salt", help(None, true), true),
        ("old", help(Some(MON + 10 * HOUR), false), false),
    ] {
        let more = PlanMore {
            help: Some(h),
            found: found.then(Found::default),
            ..Default::default()
        };
        w.list.more.insert(id.into(), more);
    }
    // A second look, with what the first one found still there; and one that waits, since he holds the task.
    w.list.more.get_mut("rope").unwrap().found = Some(Found::default());
    w.looks = vec!["rope", "held"];
    w.list.records.push(TaskRecord {
        state: TaskState::Suspended,
        ..task("held", None)
    });
    w.list
        .stages
        .insert("held".into(), stage(Stage::Paused, false, false));
    let t = w.days(MON + HOUR, 2);
    let on = |d: usize| t.days[d].lines();
    assert_eq!(
        on(0),
        [
            "10:00 OLD: Theseus reminds you",
            "12:00 TODAY: yours",
            "16:00 OIL: Theseus reminds you Mon, 15:00",
            "18:00 DENTIST: Theseus reminds you",
        ]
    );
    assert_eq!(on(1), ["09:00 DENTIST: Theseus reminds you Mon, 18:00"]);
    let reminds: Vec<_> = (t.days[0].items.iter())
        .map(|i| i.reminds.as_deref())
        .collect();
    assert_eq!(reminds, [Some("10:00"), None, Some("15:00"), Some("18:00")]);
    assert!(t.late.is_empty(), "{:?}", ids(&t.late));
    assert_eq!(ids(&t.working), ["rope"]);
    assert_eq!(t.working[0].line(80), "ROPE: Theseus looks into it");
    // A reminder that has been said is no news of the day any more; the day it is due still is.
    let later = w.days(MON + 19 * HOUR, 2);
    assert_eq!(ids(&later.days[0].items), ["today", "oil"]);
    assert_eq!(ids(&later.days[1].items), ["dentist"]);
    assert_eq!(ids(&later.late), ["old"]);
    // Theseus's to do from now on: what was said while it was his is over.
    let its = |id: &str| w.list.records.iter().position(|t| t.id == id).unwrap();
    let (dentist, kept) = (its("dentist"), its("kept"));
    for i in [dentist, kept] {
        w.list.records[i].owner = "theseus".into();
    }
    let t = w.days(MON + HOUR, 2);
    // But a time that he named holds, whoever does the task.
    let named = t.days[0].items.iter().find(|i| i.id == "dentist").unwrap();
    assert_eq!(named.line(80), "18:00 DENTIST: Theseus reminds you");
    assert_eq!(ids(&t.late), ["kept"]);
}

/// A task that Theseus takes by itself when its time comes is not his in the meantime; and a reminder at a time that he named is
/// said on the line that the task has that day, whoever does it, until it has gone.
#[test]
fn a_line_says_who_begins_and_that_he_is_reminded_too() {
    use theseus_protocol::help::RemindAt;
    use theseus_protocol::plan_more::PlanMore;
    let owned = |id: &str, owner: &str, due: Option<u64>| TaskRecord {
        owner: owner.into(),
        ..task(id, due)
    };
    let dated = || Some(stage(Stage::Scheduled, false, false));
    let mut w = World::new(vec![
        (owned("next", "agent", None), dated()),
        (owned("not_yet", "agent", None), dated()),
        (owned("rope", "theseus", Some(MON + 17 * HOUR)), dated()),
    ]);
    w.taken = vec!["next"];
    let start = |ms: u64| PlanMore {
        start_at_ms: Some(ms),
        ..Default::default()
    };
    w.list.more.insert("next".into(), start(MON + 11 * HOUR));
    w.list.more.insert("not_yet".into(), start(MON + 12 * HOUR));
    let named = PlanMore {
        help: Some(Help {
            remind: Some(RemindAt::At(MON + 15 * HOUR)),
            ..Default::default()
        }),
        ..Default::default()
    };
    w.list.more.insert("rope".into(), named);
    assert_eq!(
        w.days(MON + 9 * HOUR, 1).days[0].lines(),
        [
            "from 11:00 NEXT: Theseus takes it in its turn",
            "from 12:00 NOT_YET: yours",
            "17:00 ROPE: Theseus starts on it. Theseus reminds you at 15:00",
        ]
    );
    let later = w.days(MON + 16 * HOUR, 1).days[0].lines();
    assert_eq!(later[2], "17:00 ROPE: Theseus starts on it");
    // He has paused that reminder by itself: the task goes on, and nothing is promised.
    let held = |id: &str| WakeInfo {
        paused: true,
        ..reminder(&remind::due_id(id), "⚑ it", MON + 15 * HOUR)
    };
    w.wakes = vec![held("rope")];
    let line = |w: &World| w.days(MON + 9 * HOUR, 1).days[0].lines();
    assert_eq!(line(&w)[2], "17:00 ROPE: Theseus starts on it");
    w.list.records[2].owner = "owner".into();
    assert_eq!(line(&w)[2], "17:00 ROPE: yours, its reminder paused");
    w.wakes[0].paused = false;
    assert_eq!(
        line(&w)[2],
        "17:00 ROPE: yours",
        "or what its stage says of it"
    );
}

/// A calendar that could not be read gives no events, also not those it knew before; a busy block clashes with nothing; and a
/// known secret is masked in a title.
#[test]
fn what_is_not_known_now_is_not_said_and_what_is_secret_is_masked() {
    let mut busy = event("busy", MON + 9 * HOUR, MON + 10 * HOUR);
    (busy.busy, busy.title) = (true, None);
    let mut w = World::new(vec![(
        task("hush now", Some(MON + 9 * HOUR)),
        Some(stage(Stage::WithYou, false, false)),
    )])
    .calendar(
        "Home",
        vec![event("a hush", MON + 9 * HOUR, MON + 10 * HOUR), busy],
    )
    .calendar(
        "Boat",
        vec![event("stale", MON + 9 * HOUR, MON + 10 * HOUR)],
    );
    w.list.records[0].title = "hush now".into();
    w.calendars[1].status = CalendarStatus::Unreachable;
    let t = w.days(MON, 1);
    let said: Vec<String> = t.days[0].events.iter().map(|e| e.line(80)).collect();
    assert_eq!(said, ["09:00–10:00 a [redacted]", "09:00–10:00 Busy"]);
    assert_eq!(t.days[0].items[0].title, "[redacted] now");
    assert_eq!(t.unread(), ["The calendar Boat could not be read"]);
}

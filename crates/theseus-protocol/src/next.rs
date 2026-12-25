//! **What comes next** (issue 157): the one function that puts open tasks in an order ([`order`]), what "what is open",
//! "what is next" and "what is late" answer with (`project.next`), and the week of a project as its records say it
//! (`project.week`).
//!
//! The daemon asks [`order`] and sends the ids; a surface draws a list by them and sorts nothing itself.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::plan::PlanPlace;
use crate::plan_more::Priority;
use crate::stage::TaskStage;

/// An open task, as far as its place in the order goes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Item {
    pub id: String,
    /// What his order is kept for: a project's id, or the Inbox's.
    pub place: String,
    /// Where he put it in that place's order; none where he did not.
    pub hand: Option<usize>,
    pub priority: Priority,
    /// When it is to be done, or what it is part of.
    pub due_ms: Option<u64>,
    pub created_ms: u64,
}

impl Item {
    /// How soon it goes where he did not say it by hand: the priority, the date, then what was written down first.
    fn key(&self) -> (Priority, u64, u64, &str) {
        let due = self.due_ms.unwrap_or(u64::MAX);
        (self.priority, due, self.created_ms, &self.id)
    }

    /// Its place within what it is in: his own order first.
    fn within(&self) -> (usize, (Priority, u64, u64, &str)) {
        (self.hand.unwrap_or(usize::MAX), self.key())
    }
}

/// **The order**: in each place his own order, then priority, then dates, then age; and the places side by side by the same
/// priority and dates, so that what he put before another in a place always comes before it.
pub fn order(items: &[Item]) -> Vec<String> {
    let mut by: HashMap<&str, Vec<&Item>> = HashMap::new();
    for i in items {
        by.entry(&i.place).or_default().push(i);
    }
    // Each place's own, the last one first, so that its head is taken off the end.
    let mut places: Vec<Vec<&Item>> = by.into_values().collect();
    for p in &mut places {
        p.sort_by(|a, b| b.within().cmp(&a.within()));
    }
    let mut out = Vec::with_capacity(items.len());
    while let Some(head) = (places.iter_mut())
        .filter(|p| !p.is_empty())
        .min_by(|a, b| a.last().map(|i| i.key()).cmp(&b.last().map(|i| i.key())))
        .and_then(Vec::pop)
    {
        out.push(head.id.clone());
    }
    out
}

/// What is asked of the tracker.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NextAsk {
    /// Everything that has not ended.
    Open,
    /// What can be begun now: it waits for nothing, its start has come, and nobody is at it.
    #[default]
    Next,
    /// What is open though the day it was due on is over.
    Late,
}

/// `project.next`: a read.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NextParams {
    #[serde(default)]
    pub ask: NextAsk,
    /// In this project alone, by its id, the end of it or its title; `inbox` for what is in none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub project: Option<String>,
    /// The first this many; the rest are counted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub limit: Option<u32>,
}

/// A task in such an answer.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NextRow {
    pub id: String,
    pub title: String,
    /// As it is shown here: an act on it says so.
    #[serde(default)]
    pub version: u64,
    pub place: PlanPlace,
    pub stage: TaskStage,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub priority: Option<Priority>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub due_at_ms: Option<u64>,
    /// Its date in words, by the daemon's clock.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub due: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub late: bool,
    /// Nobody said whose it is.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub nobodys: bool,
}

/// The project an answer is of, as it is shown: a press that gives it a budget, or takes one away, says so.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NextOf {
    pub id: String,
    pub title: String,
    pub version: u64,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NextResult {
    pub ask: NextAsk,
    /// Where it was asked of one project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub project: Option<NextOf>,
    /// In the order.
    pub rows: Vec<NextRow>,
    /// How many more there are than are listed.
    pub more: u32,
}

impl NextRow {
    /// `“Chart the moorings” · Harbour survey › Drawings · Yours · first · due Fri 25 Dec, 09:00, late`
    pub fn line(&self) -> String {
        let mut out = format!(
            "\u{201c}{}\u{201d} \u{b7} {} \u{b7} {}",
            self.title,
            self.place.said(),
            self.stage.line
        );
        if let Some(p) = self.priority {
            out.push_str(&format!(" \u{b7} {}", p.word()));
        }
        // A line that is its date says it already.
        if let Some(d) = self.due.as_ref().filter(|d| !self.stage.line.contains(*d)) {
            out.push_str(&format!(" \u{b7} due {d}"));
        }
        if self.late {
            out.push_str(", late");
        }
        out
    }
}

impl NextResult {
    /// Those that nobody was given yet: what a project's budget is a yes to, shown before he gives it.
    pub fn nobodys(&self) -> impl Iterator<Item = &NextRow> {
        self.rows.iter().filter(|r| r.nobodys)
    }

    /// What stands over the rows, the same on every surface.
    pub fn head(&self) -> String {
        let n = self.rows.len() as u32 + self.more;
        let tasks = if n == 1 {
            "1 task"
        } else {
            &format!("{n} tasks")
        };
        match (self.ask, n) {
            (NextAsk::Open, 0) => "Nothing is open.".into(),
            (NextAsk::Next, 0) => "Nothing can be begun now.".into(),
            (NextAsk::Late, 0) => "Nothing is late.".into(),
            (NextAsk::Open, _) => format!("Open, {tasks}:"),
            (NextAsk::Next, _) => format!("Next, {tasks}, the first of them first:"),
            (NextAsk::Late, _) => format!("Late, {tasks}:"),
        }
    }

    /// The whole answer, a line a task.
    pub fn lines(&self) -> Vec<String> {
        let rows = self.rows.iter().map(NextRow::line);
        let more = (self.more > 0).then(|| format!("and {} more", self.more));
        std::iter::once(self.head())
            .chain(rows)
            .chain(more)
            .collect()
    }
}

/// `project.week`: what the last days of a project came to, from its records alone. No model is asked.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WeekParams {
    /// The project, by its id, the end of it, or its title.
    pub id: String,
    /// The last this many days: seven where nothing is said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub days: Option<u32>,
}

/// A task and what is said of it.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WeekRow {
    pub id: String,
    pub title: String,
    pub what: String,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WeekResult {
    /// The project's title.
    pub title: String,
    pub since_ms: u64,
    /// What ended, began, was added, or changed.
    pub moved: Vec<WeekRow>,
    /// What is open and did not move, what is late first.
    pub still: Vec<WeekRow>,
    /// What is proposed next: the first of the order.
    pub next: Vec<WeekRow>,
    /// What its runs cost in these days, and how many they were.
    pub cost_micros: u64,
    pub runs: u32,
    /// What was spent could not be read: the two above say nothing.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cost_unknown: bool,
    /// All of it as it is posted.
    pub text: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use Priority::{First, Later, Normal};

    fn item(id: &str, place: &str, hand: Option<usize>, p: Priority, due: Option<u64>) -> Item {
        Item {
            id: id.into(),
            place: place.into(),
            hand,
            priority: p,
            due_ms: due,
            created_ms: 1,
        }
    }

    /// KEY: his order, then the priority, then the date, then age.
    #[test]
    fn his_order_comes_first_then_priority_then_dates() {
        let mut all = vec![
            item("late-prio", "p", None, Later, Some(1)),
            item("undated", "p", None, Normal, None),
            item("dated", "p", None, Normal, Some(50)),
            item("sooner", "p", None, Normal, Some(20)),
            item("first", "p", None, First, None),
            item("hand-2", "p", Some(1), Normal, None),
            item("hand-1", "p", Some(0), Later, None),
        ];
        let want = [
            "hand-1",
            "hand-2",
            "first",
            "sooner",
            "dated",
            "undated",
            "late-prio",
        ];
        assert_eq!(order(&all), want);
        // In whatever order they are read.
        all.reverse();
        assert_eq!(order(&all), want);
        all.push(Item {
            created_ms: 0,
            ..item("older", "p", None, Normal, None)
        });
        let got = order(&all);
        let at = |id: &str| got.iter().position(|x| x == id).unwrap();
        assert!(at("older") < at("undated") && at("dated") < at("older"));
    }

    /// Two places are read side by side by priority and date, and his order in each of them holds.
    #[test]
    fn places_are_merged_and_his_order_in_each_holds() {
        let all = [
            item("a1", "a", Some(0), Normal, Some(90)),
            item("a2", "a", Some(1), First, None),
            item("b1", "b", None, First, None),
            item("b2", "b", None, Normal, Some(10)),
            item("b3", "b", None, Later, None),
        ];
        assert_eq!(order(&all), ["b1", "b2", "a1", "a2", "b3"]);
        assert!(order(&[]).is_empty());
    }

    /// The answer's words: what stands over it, a line a task, the rest counted, and a date said once.
    #[test]
    fn an_answer_reads_the_same_everywhere() {
        use crate::stage::Why;
        let row = |stage: Why, due: Option<&str>, late| NextRow {
            id: "tsk_1".into(),
            title: "Chart the moorings".into(),
            version: 1,
            place: PlanPlace {
                id: "tsk_p".into(),
                words: "Harbour survey".into(),
                drawer: None,
            },
            stage: stage.view(),
            priority: Some(First),
            due_at_ms: None,
            due: due.map(Into::into),
            late,
            nobodys: false,
        };
        let r = NextResult {
            ask: NextAsk::Late,
            project: None,
            rows: vec![row(Why::RunWorks, Some("Fri 18 Dec, 09:00"), true)],
            more: 2,
        };
        assert_eq!(
            r.lines(),
            [
                "Late, 3 tasks:",
                "“Chart the moorings” · Harbour survey · In progress · first · due Fri 18 Dec, 09:00, late",
                "and 2 more",
            ]
        );
        let once = row(
            Why::DatePassed("Fri 18 Dec, 09:00".into()),
            Some("Fri 18 Dec, 09:00"),
            true,
        );
        assert!(once
            .line()
            .ends_with("Yours since Fri 18 Dec, 09:00 · first, late"));
        assert_eq!(NextResult::default().lines(), ["Nothing can be begun now."]);
    }
}

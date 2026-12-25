//! What Theseus does about a task of the owner's (issue 167): keeps it, reminds him of it, looks into it. It is held beside
//! the task's record (`plan_more::PlanMore::help`); *do* is no help of its own, it is the task being Theseus's to do
//! (`stage::THESEUS`). Here are the types, the words every surface says them in, and the question he is asked once.

use serde::{Deserialize, Serialize};

/// One thing Theseus can do about a task, as a call names it.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HelpHow {
    /// Nothing: it is on his list, and nothing is said of it.
    Keep,
    Remind,
    Look,
    Do,
}

impl HelpHow {
    pub const ALL: [HelpHow; 4] = [HelpHow::Keep, HelpHow::Remind, HelpHow::Look, HelpHow::Do];

    /// As a call says it.
    pub fn word(self) -> &'static str {
        match self {
            HelpHow::Keep => "keep",
            HelpHow::Remind => "remind",
            HelpHow::Look => "look",
            HelpHow::Do => "do",
        }
    }

    pub fn named(s: &str) -> Option<HelpHow> {
        let s = s.trim().to_ascii_lowercase();
        Self::ALL.into_iter().find(|h| h.word() == s)
    }

    /// As its button says it.
    pub fn act(self) -> &'static str {
        match self {
            HelpHow::Keep => "Just keep it",
            HelpHow::Remind => "Remind me",
            HelpHow::Look => "Look into it",
            HelpHow::Do => "Have Theseus do it",
        }
    }

    /// The question that offers it first; `many`: of several things.
    fn asks(self) -> &'static str {
        match self {
            HelpHow::Keep => "Shall I do anything about it?",
            HelpHow::Remind => "Shall I remind you?",
            HelpHow::Look => "Shall I look into it?",
            HelpHow::Do => "Shall I do it?",
        }
    }
}

/// When he is reminded of a task.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RemindAt {
    /// At its date, whatever that is by then.
    Due,
    /// At this time, unix ms.
    At(u64),
    /// So long before its date, as he chose it (`HourBefore`, `EveningBefore`): the time as the date is now. It goes with the
    /// date, and without one it is no time.
    Before { slot: Slot, at_ms: u64 },
}

impl RemindAt {
    /// Its time where it is not the date itself.
    pub fn at_ms(self) -> Option<u64> {
        match self {
            RemindAt::Due => None,
            RemindAt::At(at_ms) | RemindAt::Before { at_ms, .. } => Some(at_ms),
        }
    }
}

/// Whose word it is.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HelpBy {
    /// Nobody said: he was asked, or could not be, and it is kept.
    #[default]
    Nobody,
    /// The owner, by a press or in his words.
    Owner,
    /// His project's: what comes into it starts so.
    Project,
    /// Taken from what he answered before for this kind of thing.
    Assumed,
}

/// A reminder that a conversation set: which, and when it comes. It is the conversation's, and is cancelled where reminders
/// are listed.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Apart {
    pub wake: String,
    pub at_ms: u64,
    /// He has paused it there: it does not come until he resumes it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub held: bool,
}

/// What Theseus does about a task: with neither of the two it is kept.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Help {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub remind: Option<RemindAt>,
    /// What the reminder says beside the task's title, where a conversation had set it with words of its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub says: Option<String>,
    /// A reminder of it that is a conversation's: it does more than remind, or comes beside a time that he chose for the task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub apart: Option<Apart>,
    /// Theseus looks into it, or has.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub look: bool,
    /// How often he has had it looked into: each time is a run of its own.
    #[serde(default, skip_serializing_if = "none_yet")]
    pub looks: u32,
    pub by: HelpBy,
    /// What kind of thing it is, in a few words: his answers are kept by it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub kind: Option<String>,
}

fn none_yet(n: &u32) -> bool {
    *n == 0
}

impl Help {
    /// He is asked nothing of it and told nothing: also not at its date, and not that it is late.
    pub fn keeps(&self) -> bool {
        self.remind.is_none() && !self.look
    }

    /// When he is reminded, of a task with this date.
    pub fn reminds_at(&self, due: Option<u64>) -> Option<u64> {
        match self.remind? {
            RemindAt::Due => due,
            RemindAt::Before { at_ms, .. } => due.map(|_| at_ms),
            RemindAt::At(ms) => Some(ms),
        }
    }
}

/// When a task reminds him: the one rule that setting, moving, delivering and promising a reminder ask. A task of which
/// nothing is said reminds at its date, as every task did before.
pub fn reminds_at(help: Option<&Help>, due: Option<u64>) -> Option<u64> {
    help.map_or(due, |h| h.reminds_at(due))
}

/// What looking into a task found.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Found {
    /// A few lines, with their links.
    pub text: String,
    pub at_ms: u64,
    /// The run that found it.
    pub run: String,
    /// It came to nothing, and `text` says why.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub failed: bool,
}

/// The kinds of time that are offered: a button's, and what his answers are kept by, since a time itself is gone by the
/// next day.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Slot {
    ThisEvening,
    Tomorrow,
    Weekend,
    NextWeek,
    HourBefore,
    EveningBefore,
    /// At its own date.
    Then,
}

impl Slot {
    pub const ALL: [Slot; 7] = [
        Slot::ThisEvening,
        Slot::Tomorrow,
        Slot::Weekend,
        Slot::NextWeek,
        Slot::HourBefore,
        Slot::EveningBefore,
        Slot::Then,
    ];

    pub fn word(self) -> &'static str {
        match self {
            Slot::ThisEvening => "this_evening",
            Slot::Tomorrow => "tomorrow",
            Slot::Weekend => "weekend",
            Slot::NextWeek => "next_week",
            Slot::HourBefore => "hour_before",
            Slot::EveningBefore => "evening_before",
            Slot::Then => "then",
        }
    }

    pub fn named(s: &str) -> Option<Slot> {
        Self::ALL.into_iter().find(|x| x.word() == s.trim())
    }

    /// As a button says it, and a sentence.
    pub fn said(self) -> &'static str {
        match self {
            Slot::ThisEvening => "This evening",
            Slot::Tomorrow => "Tomorrow morning",
            Slot::Weekend => "Saturday morning",
            Slot::NextWeek => "Next Monday",
            Slot::HourBefore => "An hour before",
            Slot::EveningBefore => "The evening before",
            Slot::Then => "At its time",
        }
    }
}

/// One answer he may give to the question about a task.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HelpChoice {
    /// What its button says.
    pub label: String,
    pub how: HelpHow,
    /// For a reminder: when, unix ms.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub at_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub slot: Option<Slot>,
}

/// The most that one message asks about: a menu each, and Undo. What is over is kept, as without an answer.
pub const ASKED: usize = 4;

/// The question about one new task, asked once: no answer leaves it as it is, kept.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanAsk {
    /// The task, by its whole id, and the mark of its words and date as he was asked: with others it is another question. Where
    /// it lies may change.
    pub task: String,
    pub seen: String,
    pub title: String,
    /// The first one is what fits best.
    pub choices: Vec<HelpChoice>,
    /// What he answered, in words; the question is over.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub answered: Option<String>,
}

impl PlanAsk {
    pub fn open(&self) -> bool {
        self.answered.is_none()
    }

    /// `Shall I remind you?`
    pub fn question(&self) -> &'static str {
        self.choices.first().map_or(HelpHow::Keep, |c| c.how).asks()
    }
}

/// What is asked under a list of what changed in `tasks` tasks: one question for one thing, one for all of several; none when
/// nothing is open.
pub fn asked(asks: &[PlanAsk], tasks: usize) -> Option<String> {
    let open: Vec<&PlanAsk> = asks.iter().filter(|a| a.open()).collect();
    match open[..] {
        [] => None,
        [a] if asks.len() == 1 && tasks <= 1 => Some(a.question().to_string()),
        [a] => Some(format!("“{}”: {}", a.title, a.question())),
        _ => Some("Shall I do anything about them?".into()),
    }
}

/// What is assumed for a kind of thing, or what he has answered for it so far.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Habit {
    /// The kind, in a few words: `things to buy`.
    pub kind: String,
    /// Things of the kind, the newest last.
    pub titles: Vec<String>,
    /// What he answered, the newest last.
    pub answers: Vec<HabitAnswer>,
    /// What is done with the next one of the kind, without asking him.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub assumed: Option<HabitAnswer>,
    /// He set it by hand: nothing he answers changes it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub set: bool,
    pub at_ms: u64,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct HabitAnswer {
    pub how: HelpHow,
    /// For a reminder: which kind of time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub slot: Option<Slot>,
}

impl HabitAnswer {
    /// `a reminder this evening`, `kept, and nothing said`.
    pub fn said(self) -> String {
        match (self.how, self.slot) {
            (HelpHow::Keep, _) => "kept, and nothing said".into(),
            (HelpHow::Look, _) => "Theseus looks into it".into(),
            (HelpHow::Do, _) => "Theseus does it".into(),
            (HelpHow::Remind, None) => "a reminder at a time of your own".into(),
            (HelpHow::Remind, Some(Slot::Then)) => "a reminder at its time".into(),
            (HelpHow::Remind, Some(s)) => format!("a reminder {}", s.said().to_lowercase()),
        }
    }
}

impl Habit {
    /// `things to buy: a reminder this evening`, with why.
    pub fn line(&self) -> String {
        let last = self.answers.last();
        match (self.assumed, last) {
            (Some(a), _) if self.set => format!("{}: {}, as you set it", self.kind, a.said()),
            (Some(a), _) => format!("{}: {}, as you always answered", self.kind, a.said()),
            (None, Some(a)) => format!("{}: you are asked; last time: {}", self.kind, a.said()),
            (None, None) => format!("{}: you are asked", self.kind),
        }
    }
}

/// `project.habits`: what Theseus assumes, and what he answered for each kind of thing.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HabitsResult {
    pub habits: Vec<Habit>,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// KEY: when he is reminded, for every help there is and for a task of before.
    #[test]
    fn a_task_reminds_at_one_time_or_at_none() {
        let due = Some(50);
        assert_eq!(reminds_at(None, due), due, "a task of before this");
        assert_eq!(reminds_at(None, None), None);
        let kept = Help::default();
        assert!(kept.keeps());
        assert_eq!(
            reminds_at(Some(&kept), due),
            None,
            "kept: also not at its date"
        );
        let at = |r| Help {
            remind: Some(r),
            ..Help::default()
        };
        assert_eq!(reminds_at(Some(&at(RemindAt::Due)), due), due);
        assert_eq!(reminds_at(Some(&at(RemindAt::Due)), None), None);
        assert_eq!(reminds_at(Some(&at(RemindAt::At(7))), due), Some(7));
        let looks = Help {
            look: true,
            ..Help::default()
        };
        assert!(!looks.keeps());
        assert_eq!(reminds_at(Some(&looks), due), None);
    }

    #[test]
    fn one_thing_is_asked_about_and_several_together() {
        let ask = |title: &str, how, answered: Option<&str>| PlanAsk {
            task: title.into(),
            seen: String::new(),
            title: title.into(),
            choices: vec![HelpChoice {
                label: String::new(),
                how,
                at_ms: None,
                slot: None,
            }],
            answered: answered.map(Into::into),
        };
        let one = ask("Buy rope", HelpHow::Remind, None);
        assert_eq!(
            asked(std::slice::from_ref(&one), 1).as_deref(),
            Some("Shall I remind you?")
        );
        let two = ask("A course", HelpHow::Look, None);
        assert_eq!(
            asked(&[one, two.clone()], 2).as_deref(),
            Some("Shall I do anything about them?")
        );
        let done = ask("Buy rope", HelpHow::Remind, Some("this evening"));
        assert_eq!(
            asked(&[done.clone(), two.clone()], 2).as_deref(),
            Some("“A course”: Shall I look into it?")
        );
        assert_eq!(asked(&[done], 1), None);
        // One of several that is asked about is named.
        assert_eq!(
            asked(&[two], 3).as_deref(),
            Some("“A course”: Shall I look into it?")
        );
    }

    #[test]
    fn every_word_a_call_says_is_read_back() {
        for h in HelpHow::ALL {
            assert_eq!(HelpHow::named(h.word()), Some(h));
            assert_eq!(serde_json::to_value(h).unwrap(), h.word());
        }
        for s in Slot::ALL {
            assert_eq!(Slot::named(s.word()), Some(s));
            assert_eq!(serde_json::to_value(s).unwrap(), s.word());
        }
    }
}

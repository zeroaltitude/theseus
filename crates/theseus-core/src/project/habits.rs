//! What he answers for a kind of thing, and what is assumed of it (issue 167), in one META record, `plan.habits`: the one
//! list he can read and change. The judge says which kind a thing is of (`help.v1`'s `kind`); this counts the answers.
//!
//! - **[`AGREED`] equal answers in a row**, and the next thing of the kind is not asked about. A reminder is the same
//!   answer when it is at the same *kind* of time, since the time itself is gone by the next day.
//! - **"Do it" is never assumed**, however often he said it: it becomes the first button, and stays a press.
//! - What he sets by hand stands until he sets another; an Undo of something assumed takes the assumption off.

use anyhow::Result;
use theseus_judge::builders::{HelpOption, HELP_KINDS};
use theseus_protocol::help::{Habit, HabitAnswer, HelpHow, Slot};
use theseus_store::NewRecord;

use super::kept::meta;
use crate::store::Store;

const KEY: &str = "plan.habits";
/// How many equal answers in a row are taken for the next one too.
pub const AGREED: usize = 3;
/// The kinds that are kept, those he was asked about last.
const KINDS: usize = 40;
const TITLES: usize = 5;
const ANSWERS: usize = 6;
/// The longest a kind is, in characters.
pub const KIND_CHARS: usize = 60;

pub fn all(store: &Store) -> Result<Vec<Habit>> {
    Ok(store.get_meta(KEY)?.unwrap_or_default())
}

pub fn record(all: &[Habit]) -> Result<NewRecord> {
    meta(KEY, &all)
}

fn at<'h>(all: &'h mut [Habit], kind: &str) -> Option<&'h mut Habit> {
    let want = kind.trim().to_lowercase();
    all.iter_mut().find(|h| h.kind.to_lowercase() == want)
}

/// What the judge is offered: the kinds that something is assumed for, what he set himself first, then those he was asked
/// about last, each with examples; and what each key means.
pub fn offered(all: &[Habit]) -> (Vec<HelpOption>, Vec<String>) {
    let mut newest: Vec<&Habit> = all.iter().collect();
    newest.sort_by_key(|h| std::cmp::Reverse((h.set, h.assumed.is_some(), h.at_ms)));
    newest.truncate(HELP_KINDS);
    let options = newest.iter().enumerate().map(|(n, h)| {
        let examples: Vec<String> = (h.titles.iter().rev().take(3))
            .map(|t| format!("“{t}”"))
            .collect();
        HelpOption {
            key: format!("k{n}"),
            means: match examples.is_empty() {
                true => h.kind.clone(),
                false => format!("{}: {}", h.kind, examples.join(", ")),
            },
        }
    });
    (
        options.collect(),
        newest.iter().map(|h| h.kind.clone()).collect(),
    )
}

/// What is assumed for a thing of `kind`.
pub fn assumed(all: &[Habit], kind: &str) -> Option<HabitAnswer> {
    let want = kind.trim().to_lowercase();
    all.iter()
        .find(|h| h.kind.to_lowercase() == want)?
        .assumed
        .filter(|a| a.how != HelpHow::Do)
}

/// He was asked about `title`, a thing of `kind`, and answered `a`.
pub fn answered(all: &mut Vec<Habit>, kind: &str, title: &str, a: HabitAnswer, now_ms: u64) {
    let kind = kind.trim();
    if kind.is_empty() {
        return;
    }
    if at(all, kind).is_none() {
        all.push(Habit {
            kind: kind.to_string(),
            ..Habit::default()
        });
        // The one he was asked about longest ago makes room, unless he set it.
        if all.len() > KINDS {
            let others = all.len() - 1;
            let oldest = (all.iter().enumerate().take(others))
                .filter(|(_, h)| !h.set)
                .min_by_key(|(_, h)| h.at_ms)
                .map(|(n, _)| n);
            if let Some(n) = oldest {
                all.remove(n);
            }
        }
    }
    let Some(h) = at(all, kind) else { return };
    h.at_ms = now_ms;
    h.titles.retain(|t| t != title);
    h.titles.push(title.to_string());
    h.titles.drain(..h.titles.len().saturating_sub(TITLES));
    h.answers.push(a);
    h.answers.drain(..h.answers.len().saturating_sub(ANSWERS));
    if h.set {
        return;
    }
    let last = h.answers.iter().rev().take(AGREED);
    let agree = h.answers.len() >= AGREED && last.clone().all(|x| *x == a);
    // One other answer, and he is asked again.
    // Nor is a time that he named himself, which is gone by the next day.
    let holds = a.how != HelpHow::Do && (a.how != HelpHow::Remind || a.slot.is_some());
    h.assumed = (agree && holds).then_some(a);
    looked_at(all);
}

/// No more is assumed than the judge is shown ([`offered`]): of what was learned, he is asked again about the kind he was
/// asked about longest ago.
fn looked_at(all: &mut [Habit]) {
    while all.iter().filter(|h| h.assumed.is_some()).count() > HELP_KINDS {
        let learned = all.iter_mut().filter(|h| h.assumed.is_some() && !h.set);
        let Some(h) = learned.min_by_key(|h| h.at_ms) else {
            return;
        };
        h.assumed = None;
        h.answers.clear();
    }
}

/// He took back something that was assumed for `kind`: he is asked again. False where nothing was assumed out of his answers
/// any more; what he has set by hand stands.
pub fn taken_back(all: &mut [Habit], kind: &str) -> bool {
    let Some(h) = at(all, kind).filter(|h| h.assumed.is_some() && !h.set) else {
        return false;
    };
    h.assumed = None;
    h.answers.clear();
    true
}

/// He sets what is assumed for `kind`, or, with none, that he is asked. The kind must be one there is.
pub fn set(all: &mut [Habit], kind: &str, to: Option<HabitAnswer>) -> Result<(), String> {
    let known: Vec<String> = all.iter().map(|h| h.kind.clone()).collect();
    let set = all.iter().filter(|h| h.set).count();
    let Some(h) = at(all, kind) else {
        return Err(match known.is_empty() {
            true => "nothing is assumed yet".into(),
            false => format!(
                "there is no kind “{}”: {}",
                kind.trim(),
                theseus_protocol::plan::listed(&known)
            ),
        });
    };
    // One more would never be looked at (`offered`).
    if to.is_some() && !h.set && set >= HELP_KINDS {
        return Err(format!(
            "{HELP_KINDS} kinds are set already, and no more are looked at: have yourself asked again about one of them first"
        ));
    }
    h.set = to.is_some();
    h.assumed = to;
    if to.is_none() {
        h.answers.clear();
    }
    looked_at(all);
    Ok(())
}

/// `keep`, `remind` with its kind of time, `look`; none for `ask`.
pub fn named(how: &str, slot: Option<&str>) -> Result<Option<HabitAnswer>, String> {
    let slot = match slot.map(str::trim).filter(|s| !s.is_empty()) {
        Some(s) => {
            let all: Vec<&str> = Slot::ALL.iter().map(|s| s.word()).collect();
            Some(
                Slot::named(s)
                    .ok_or_else(|| format!("a kind of time is one of {}", all.join(", ")))?,
            )
        }
        None => None,
    };
    let how = match how.trim() {
        "ask" => return Ok(None),
        h => HelpHow::named(h).filter(|h| *h != HelpHow::Do),
    };
    let how = how.ok_or("what is assumed is `keep`, `remind`, `look` or `ask`; that Theseus does something is never assumed")?;
    if how == HelpHow::Remind && slot.is_none() {
        return Err("say which kind of time: this_evening, weekend, then (its own date)…".into());
    }
    Ok(Some(HabitAnswer {
        how,
        slot: slot.filter(|_| how == HelpHow::Remind),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const EVENING: HabitAnswer = HabitAnswer {
        how: HelpHow::Remind,
        slot: Some(Slot::ThisEvening),
    };
    const KEEP: HabitAnswer = HabitAnswer {
        how: HelpHow::Keep,
        slot: None,
    };

    /// KEY: three equal answers and he is not asked, one other and he is again; "do it" never.
    #[test]
    fn the_same_answer_three_times_is_assumed() {
        let mut all = vec![];
        let kind = "things to buy";
        for (n, title) in ["Milk", "Eggs", "Rope"].iter().enumerate() {
            assert_eq!(assumed(&all, kind), None, "after {n}");
            answered(&mut all, kind, title, EVENING, n as u64);
        }
        assert_eq!(assumed(&all, "Things to buy "), Some(EVENING));
        answered(&mut all, kind, "A boat", KEEP, 9);
        assert_eq!(assumed(&all, kind), None);
        assert_eq!(all[0].titles, ["Milk", "Eggs", "Rope", "A boat"]);
        let does = HabitAnswer {
            how: HelpHow::Do,
            slot: None,
        };
        for _ in 0..5 {
            answered(&mut all, "tables", "Sort it", does, 1);
        }
        assert_eq!(assumed(&all, "tables"), None);
    }

    /// KEY (review 3): a reminder at a time of his own is another answer: it breaks the row, and is assumed by itself never.
    #[test]
    fn a_time_of_his_own_is_an_answer_and_no_habit() {
        let mut all = vec![];
        let look = HabitAnswer {
            how: HelpHow::Look,
            slot: None,
        };
        let own = HabitAnswer {
            how: HelpHow::Remind,
            slot: None,
        };
        for a in [look, look, own, look] {
            answered(&mut all, "courses", "t", a, 1);
        }
        assert_eq!(assumed(&all, "courses"), None);
        for _ in 0..4 {
            answered(&mut all, "calls", "t", own, 1);
        }
        assert_eq!(assumed(&all, "calls"), None);
    }

    /// Taken back, he is asked until he has answered three times anew.
    #[test]
    fn what_he_takes_back_is_asked_again() {
        let mut all = vec![];
        for t in ["a", "b", "c"] {
            answered(&mut all, "calls", t, EVENING, 1);
        }
        assert!(taken_back(&mut all, "calls") && !taken_back(&mut all, "calls"));
        assert_eq!(assumed(&all, "calls"), None);
        answered(&mut all, "calls", "d", EVENING, 2);
        assert_eq!(assumed(&all, "calls"), None);
    }

    /// What he set stands against his answers, until he says `ask`.
    #[test]
    fn what_he_set_stands() {
        let mut all = vec![];
        answered(&mut all, "calls", "a", KEEP, 1);
        assert!(set(&mut all, "letters", Some(KEEP)).is_err());
        set(&mut all, "calls", named("remind", Some("weekend")).unwrap()).unwrap();
        for _ in 0..4 {
            answered(&mut all, "calls", "b", KEEP, 2);
        }
        let weekend = Some(HabitAnswer {
            how: HelpHow::Remind,
            slot: Some(Slot::Weekend),
        });
        assert!(
            !taken_back(&mut all, "calls"),
            "his own word, not his answers"
        );
        assert_eq!(assumed(&all, "calls"), weekend);
        set(&mut all, "calls", named("ask", None).unwrap()).unwrap();
        assert_eq!(assumed(&all, "calls"), None);
        assert!(named("do", None).is_err() && named("remind", None).is_err());
    }

    #[test]
    fn only_so_many_kinds_are_kept_and_the_judge_sees_the_latest() {
        let mut all = vec![];
        for n in 0..(KINDS + 5) {
            answered(&mut all, &format!("kind {n}"), "t", KEEP, n as u64);
        }
        assert_eq!(all.len(), KINDS);
        let (options, kinds) = offered(&all);
        assert_eq!(options.len(), HELP_KINDS);
        assert_eq!(kinds[0], format!("kind {}", KINDS + 4));
        assert_eq!(options[0].key, "k0");
    }

    /// KEY (review 9): what he set for a kind he was not asked about for long is still looked at; and one that would not be is
    /// refused, not confirmed.
    #[test]
    fn what_he_set_is_always_looked_at() {
        let mut all = vec![];
        for n in 0..(HELP_KINDS + 5) {
            answered(&mut all, &format!("kind {n}"), "t", KEEP, n as u64);
        }
        set(&mut all, "kind 0", Some(EVENING)).unwrap();
        assert_eq!(offered(&all).1[0], "kind 0");
        for n in 1..HELP_KINDS {
            set(&mut all, &format!("kind {n}"), Some(KEEP)).unwrap();
        }
        let next = format!("kind {HELP_KINDS}");
        let no = set(&mut all, &next, Some(KEEP)).unwrap_err();
        assert!(no.contains("asked again about one"), "{no}");
        set(&mut all, "kind 0", Some(KEEP)).unwrap();
        set(&mut all, "kind 1", None).unwrap();
        set(&mut all, &next, Some(KEEP)).unwrap();
        assert!(offered(&all).1.contains(&next));
        // What was learned makes room for what he sets, and is asked about again; so it is where all the places are taken.
        for t in ["a", "b", "c"] {
            answered(&mut all, "late", t, KEEP, 99);
        }
        assert_eq!(assumed(&all, "late"), None);
        let active = all.iter().filter(|h| h.assumed.is_some());
        assert_eq!(active.count(), HELP_KINDS);
    }
}

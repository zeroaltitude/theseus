//! What he is offered for a new task of his: the times that code makes, those still ahead, and the few choices that fit, in
//! the order the judge gives (issue 167).

use theseus_judge::builders::HelpOption;
use theseus_kernel::TimeZone;
use theseus_protocol::help::{HelpChoice, HelpHow, RemindAt, Slot};

use crate::judge::help::Judged;
use crate::project::stage::{at, day};
use crate::wake::local;

const HOUR: u64 = 3_600_000;
const EVENING: &str = "18:00";
const MORNING: &str = "09:00";
/// The most answers of one question, "Just keep it" among them: with Undo they are one row of buttons.
const CHOICES: usize = 4;

/// The times a reminder of a thing can be offered at, each once, from `now_ms`; `due`: its date, and whether that names an
/// hour.
pub fn times(now_ms: u64, due: Option<(u64, bool)>, zone: &TimeZone) -> Vec<(Slot, u64)> {
    let mut out: Vec<(Slot, u64)> = Vec::new();
    for (s, ms) in slots(now_ms, due, zone) {
        // A minute from now is no time to be offered.
        if ms > now_ms + 10 * 60_000 && !out.iter().any(|(_, x)| *x == ms) {
            out.push((s, ms));
        }
    }
    out
}

/// The kinds of time that fit a thing: two of them may be one time, as tomorrow is Saturday on a Friday.
fn slots(now_ms: u64, due: Option<(u64, bool)>, zone: &TimeZone) -> Vec<(Slot, u64)> {
    let on = |words: &str| {
        theseus_kernel::when::parse_calendar(words, now_ms, zone).and_then(Result::ok)
    };
    let date = |ms: u64, hm: &str| {
        let l = local(ms);
        on(&format!("{}-{:02}-{:02} {hm}", l.year, l.month, l.day))
    };
    let of = |all: Vec<(Slot, Option<u64>)>| -> Vec<(Slot, u64)> {
        (all.into_iter())
            .filter_map(|(s, ms)| Some((s, ms?)))
            .collect()
    };
    match due {
        Some((due, hour)) => {
            let before = date(due.saturating_sub(24 * HOUR), EVENING);
            of(vec![
                (Slot::HourBefore, hour.then(|| due.saturating_sub(HOUR))),
                (Slot::EveningBefore, before),
                (Slot::Then, Some(due)),
            ])
        }
        None => of(vec![
            (Slot::ThisEvening, on(&format!("today {EVENING}"))),
            (Slot::Tomorrow, on(&format!("tomorrow {MORNING}"))),
            (Slot::Weekend, on(&format!("sat {MORNING}"))),
            (Slot::NextWeek, on(&format!("mon {MORNING}"))),
        ]),
    }
}

/// The time of `slot` for a thing with this date, where it is still ahead. What he always answers may be a time by the
/// calendar also for a thing with a date: it holds where that is no later than the date.
fn time_of(slot: Slot, now_ms: u64, due: Option<(u64, bool)>, zone: &TimeZone) -> Option<u64> {
    let by = due.map_or(u64::MAX, |(d, _)| d);
    let mut all = slots(now_ms, due, zone);
    all.extend(
        slots(now_ms, None, zone)
            .into_iter()
            .filter(|(_, ms)| *ms <= by),
    );
    (all.into_iter())
        .find(|(s, ms)| *s == slot && *ms > now_ms)
        .map(|(_, ms)| ms)
}

/// A reminder at `slot`, where that is still ahead. At its time is at its date, whatever that is by then.
pub fn remind_at(
    slot: Slot,
    now_ms: u64,
    due: Option<(u64, bool)>,
    zone: &TimeZone,
) -> Option<RemindAt> {
    Some(kept_as(slot, time_of(slot, now_ms, due, zone)?))
}

/// The reminder that `slot` stands for, which comes at `at_ms` as the date is now.
pub fn kept_as(slot: Slot, at_ms: u64) -> RemindAt {
    match slot {
        Slot::Then => RemindAt::Due,
        Slot::HourBefore | Slot::EveningBefore => RemindAt::Before { slot, at_ms },
        _ => RemindAt::At(at_ms),
    }
}

/// When a reminder `slot` before a date comes, for the date `due`; `when`: a date's words to its time.
pub fn before(slot: Slot, due: u64, when: &dyn Fn(&str) -> Result<u64, String>) -> Option<u64> {
    match slot {
        Slot::HourBefore => Some(due.saturating_sub(HOUR)),
        Slot::EveningBefore => {
            let l = local(due.saturating_sub(24 * HOUR));
            let on = format!("{}-{:02}-{:02} {EVENING}", l.year, l.month, l.day);
            when(&on).ok()
        }
        _ => None,
    }
}

/// As the judge reads them.
pub fn for_judge(times: &[(Slot, u64)], now_ms: u64) -> Vec<HelpOption> {
    (times.iter())
        .map(|(s, ms)| HelpOption {
            key: s.word().into(),
            means: format!("{}: {}", s.said(), at(*ms, now_ms)),
        })
        .collect()
}

/// What a button says of a time: `This evening, 18:00`, `Sat 26 Dec, 09:00`. It stays there after midnight: "tomorrow" would
/// be another day by then, and an evening that has passed is refused.
fn label(slot: Slot, ms: u64, now_ms: u64) -> String {
    let hm = local(ms).hm();
    match slot {
        Slot::ThisEvening => format!("{}, {hm}", slot.said()),
        Slot::Tomorrow | Slot::Weekend | Slot::NextWeek => at(ms, now_ms),
        Slot::HourBefore => format!("{}, {hm}", slot.said()),
        Slot::EveningBefore => format!("{}, {} {hm}", slot.said(), day(ms, now_ms)),
        Slot::Then => format!("At its time, {}", at(ms, now_ms)),
    }
}

/// The choices for a thing, what fits best first and "Just keep it" last. `first`: what his words, or his answers so far,
/// name; `budget`: what "do it" may cost.
pub fn choices(
    j: &Judged,
    first: Option<HelpHow>,
    times: &[(Slot, u64)],
    now_ms: u64,
    budget: &str,
) -> Vec<HelpChoice> {
    let mut fits: Vec<HelpHow> = first.into_iter().chain(j.fits.iter().copied()).collect();
    fits.extend([HelpHow::Remind, HelpHow::Look]);
    // What the answer gave him already is not offered.
    fits.retain(|h| !(j.given && matches!(h, HelpHow::Look | HelpHow::Do)));
    let mut ranked = times.to_vec();
    ranked.sort_by_key(|(s, _)| j.when.iter().position(|w| w == s).unwrap_or(usize::MAX));
    let best = fits[0];
    // Two times where a reminder is what fits, one beside the rest.
    let most = if best == HelpHow::Remind { 2 } else { 1 };
    let mut out: Vec<HelpChoice> = Vec::new();
    for how in fits {
        if how == HelpHow::Keep || out.iter().any(|c| c.how == how) {
            continue;
        }
        // It does not offer to do what the judge did not put first.
        if how == HelpHow::Do && best != HelpHow::Do {
            continue;
        }
        match how {
            HelpHow::Remind => {
                let mut picked: Vec<(Slot, u64)> = ranked.iter().take(most).copied().collect();
                picked.sort_by_key(|(_, ms)| *ms);
                out.extend(picked.into_iter().map(|(s, ms)| HelpChoice {
                    label: label(s, ms, now_ms),
                    how,
                    at_ms: Some(ms),
                    slot: Some(s),
                }));
            }
            _ => out.push(HelpChoice {
                label: match how {
                    HelpHow::Do => format!("{}, up to {budget}", how.act()),
                    _ => how.act().into(),
                },
                how,
                at_ms: None,
                slot: None,
            }),
        }
    }
    out.truncate(CHOICES - 1);
    out.push(HelpChoice {
        label: HelpHow::Keep.act().into(),
        how: HelpHow::Keep,
        at_ms: None,
        slot: None,
    });
    out
}

/// The choices beside a reminder that stands already: what fits best, or that reminder alone.
pub fn beside_reminder(choices: Vec<HelpChoice>, at: RemindAt) -> Vec<HelpChoice> {
    let first = choices.into_iter().next();
    let (at_ms, slot) = match at {
        RemindAt::Due => (None, Some(Slot::Then)),
        r => (r.at_ms(), None),
    };
    let only = HelpChoice {
        label: "Only remind me".into(),
        how: HelpHow::Remind,
        at_ms,
        slot,
    };
    first.into_iter().chain([only]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(c: &[HelpChoice]) -> Vec<&str> {
        c.iter()
            .map(|c| c.label.split(',').next().unwrap())
            .collect()
    }

    /// A place's zone and a morning in it, so that the machine's own clock says nothing here.
    fn morning() -> (TimeZone, u64) {
        let zone = theseus_kernel::KernelConfig::default().zone;
        let now = theseus_kernel::when::parse_calendar("2026-10-14 10:00", 0, &zone);
        (zone, now.unwrap().unwrap())
    }

    /// KEY: what fits comes first, "Just keep it" is always there, and it never offers to do what nobody put first.
    #[test]
    fn the_choices_are_few_and_in_the_order_of_what_fits() {
        let (zone, now) = morning();
        let t = times(now, None, &zone);
        let judged = |fits: &[HelpHow], when: &[Slot]| Judged {
            fits: fits.to_vec(),
            when: when.to_vec(),
            ..Judged::default()
        };
        use HelpHow::{Do, Keep, Look, Remind};
        let milk = judged(
            &[Remind, Keep, Look, Do],
            &[Slot::Weekend, Slot::ThisEvening],
        );
        let c = choices(&milk, None, &t, now, "$5.00");
        assert_eq!(
            labels(&c),
            ["This evening", "Sat 17 Oct", "Look into it", "Just keep it"]
        );
        let course = judged(&[Look, Remind, Do, Keep], &[Slot::Tomorrow]);
        let c = choices(&course, None, &t, now, "$5.00");
        assert_eq!(labels(&c), ["Look into it", "Thu 15 Oct", "Just keep it"]);
        let table = judged(&[Do, Look], &[]);
        let c = choices(&table, None, &t, now, "$5.00");
        assert_eq!(c[0].label, "Have Theseus do it, up to $5.00");
        assert_eq!(c.last().unwrap().how, Keep);
        assert!(c.len() <= CHOICES);
        // With no judgment of it there is still something to say.
        let c = choices(&Judged::default(), None, &t, now, "$5.00");
        assert_eq!(c[0].how, Remind);
    }

    /// A thing at an hour is offered an hour before; one on a day is not; nothing that has passed is offered.
    #[test]
    fn a_dated_thing_is_offered_times_before_it() {
        let (zone, now) = morning();
        let on = |w: &str| {
            theseus_kernel::when::parse_calendar(w, now, &zone)
                .unwrap()
                .unwrap()
        };
        let slots =
            |due| -> Vec<Slot> { times(now, due, &zone).into_iter().map(|(s, _)| s).collect() };
        assert_eq!(
            slots(Some((on("2026-10-16 15:00"), true))),
            [Slot::HourBefore, Slot::EveningBefore, Slot::Then]
        );
        assert_eq!(
            slots(Some((on("2026-10-16"), false))),
            [Slot::EveningBefore, Slot::Then]
        );
        assert_eq!(slots(Some((on("2026-10-14 10:30"), true))), [Slot::Then]);
        let evening = on("2026-10-14 19:00");
        let late: Vec<Slot> = times(evening, None, &zone)
            .into_iter()
            .map(|(s, _)| s)
            .collect();
        assert!(!late.contains(&Slot::ThisEvening), "{late:?}");
    }

    /// KEY (review 9): two kinds of time may be one time: it is offered once, and what he always answers finds it by either.
    #[test]
    fn a_kind_of_time_is_there_though_another_is_the_same_time() {
        let zone = theseus_kernel::KernelConfig::default().zone;
        for (now, one, other) in [
            // A Friday, then a Sunday.
            ("2026-10-16 10:00", Slot::Tomorrow, Slot::Weekend),
            ("2026-10-18 10:00", Slot::Tomorrow, Slot::NextWeek),
        ] {
            let now = theseus_kernel::when::parse_calendar(now, 0, &zone);
            let now = now.unwrap().unwrap();
            let all = times(now, None, &zone);
            let at = time_of(one, now, None, &zone).unwrap();
            assert_eq!(all.iter().filter(|(_, ms)| *ms == at).count(), 1);
            assert_eq!(time_of(other, now, None, &zone), Some(at));
            // A thing that has a date is reminded of then too, where that is in time (review 10).
            let day = 24 * HOUR;
            assert_eq!(
                time_of(other, now, Some((at + day, false)), &zone),
                Some(at)
            );
            assert_eq!(time_of(other, now, Some((at - HOUR, true)), &zone), None);
            assert!(!times(now, Some((at + day, false)), &zone)
                .iter()
                .any(|(s, _)| *s == other));
        }
    }
}

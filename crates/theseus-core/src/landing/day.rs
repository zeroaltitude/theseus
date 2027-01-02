//! The morning note's one line of the work on Theseus himself: what landed in the last day, how long it took from done to live and
//! what it cost, and what is open and why. From the book and the tasks' own spend; no model is asked.

use theseus_kernel::{usd, Micros, SessionKind};
use theseus_protocol::today::one_line;

use super::book::{self, Landing, Step};
use super::pass::CALLED_OFF;
use crate::rpc::Core;

const DAY_MS: u64 = 86_400_000;
/// How many titles are said of each, and how much of why one is open.
const TITLES: usize = 4;
const WHY: usize = 120;

impl Core {
    /// The line at `now`; none when nothing landed and nothing is open.
    pub(crate) fn landings_line(&self, now: u64) -> Option<String> {
        let all = book::read(&self.store).ok()?;
        // What a conversation has spent is not one piece's cost; what a task has is, its helpers' included.
        let cost = |l: &Landing| {
            let e = self.kernel.execution(&l.execution).ok()??;
            (e.kind == SessionKind::Task).then_some(e.budget.spent_micros)
        };
        line(&all, now.saturating_sub(DAY_MS), &cost)
    }
}

fn line(all: &[Landing], since: u64, cost: &dyn Fn(&Landing) -> Option<Micros>) -> Option<String> {
    let live: Vec<&Landing> = (all.iter())
        .filter(|l| l.step == Step::Live && l.ended_ms >= since)
        .collect();
    // One that did not go through is open until a later one of its caller's or of its title does, or the program holds it.
    let open = |(n, l): (usize, &Landing)| {
        let why = match &l.step {
            Step::Waits => l.waits.as_deref().unwrap_or("it is being tested"),
            Step::Merged => "on main, and its install goes on",
            // Called off is over: nobody waits for it.
            Step::Stopped(why) if why == CALLED_OFF => return None,
            Step::NotLive(why) | Step::Stopped(why) if l.ended_ms >= since => why,
            _ => return None,
        };
        let after = |o: &Landing| match l.step {
            Step::NotLive(_) => o.step == Step::Live,
            // A conversation lands one piece and then another; a task has one.
            _ => o.title == l.title || o.execution == l.execution && cost(l).is_some(),
        };
        let over = !l.goes_on() && all[n + 1..].iter().any(after);
        (!over).then(|| format!("{} ({})", l.title, one_line(why, WHY)))
    };
    let open: Vec<String> = all.iter().enumerate().filter_map(open).collect();
    let mut said = vec![];
    if !live.is_empty() {
        let titles: Vec<String> = live.iter().map(|l| l.title.clone()).collect();
        let took: u64 = live
            .iter()
            .map(|l| l.ended_ms.saturating_sub(l.at_ms))
            .sum();
        let hours = took as f64 / live.len() as f64 / 3_600_000.0;
        let mut line = format!(
            "{} live since yesterday: {}. From done to live {hours:.1} hours",
            live.len(),
            some(&titles)
        );
        // A task that landed twice is paid once.
        let mut tasks: Vec<(&str, Micros)> = (live.iter())
            .filter_map(|l| Some((l.execution.as_str(), cost(l)?)))
            .collect();
        let pieces = tasks.len() as u64;
        tasks.sort_unstable();
        tasks.dedup();
        let whole: Micros = tasks.iter().map(|(_, m)| m).sum();
        if let Some(each) = whole.checked_div(pieces) {
            line.push_str(&format!(", {} each", usd(each)));
        }
        said.push(line);
    }
    if !open.is_empty() {
        said.push(format!("Open: {}", some(&open)));
    }
    (!said.is_empty()).then(|| format!("**Work on Theseus:** {}.", said.join(". ")))
}

/// The first [`TITLES`] of `all`, and how many more there are.
fn some(all: &[String]) -> String {
    let first = all[..all.len().min(TITLES)].join("; ");
    match all.len().saturating_sub(TITLES) {
        0 => first,
        n => format!("{first}; and {n} more"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR: u64 = 3_600_000;

    fn of(title: &str, task: &str, step: Step, ended_ms: u64) -> Landing {
        Landing {
            title: title.into(),
            execution: task.into(),
            step,
            at_ms: 100 * HOUR,
            ended_ms,
            ..Landing::default()
        }
    }

    fn said(all: &[Landing]) -> Option<String> {
        line(all, 100 * HOUR, &|l| {
            (l.execution != "talk").then_some(1_500_000)
        })
    }

    #[test]
    fn a_day_with_nothing_to_say_says_nothing() {
        assert_eq!(said(&[]), None);
        let old = |step| of("Trim the sails", "a", step, 99 * HOUR);
        let all = [
            old(Step::Live),
            old(Step::Stopped("x".into())),
            old(Step::NotLive("x".into())),
        ];
        assert_eq!(said(&all), None, "all of it was said on its own day");
    }

    #[test]
    fn what_is_live_has_its_hours_and_its_dollars_and_what_is_open_its_why() {
        let mut waits = of("Mend the oars", "c", Step::Waits, 0);
        waits.waits = Some("all work is paused".into());
        let all = [
            of("Trim the sails", "a", Step::Live, 101 * HOUR),
            of("Coil the rope", "a", Step::Live, 102 * HOUR),
            of("Ask the tide", "talk", Step::Live, 103 * HOUR),
            waits,
        ];
        let want = "**Work on Theseus:** 3 live since yesterday: Trim the sails; Coil the rope; Ask the tide. From done to live \
                    2.0 hours, $0.75 each. Open: Mend the oars (all work is paused).";
        assert_eq!(said(&all).unwrap(), want);
        // His conversation alone: what it cost is not known, and no number is made up.
        assert!(!said(&all[2..3]).unwrap().contains('$'));
    }

    #[test]
    fn what_was_stopped_is_open_until_it_goes_through() {
        let stopped = of(
            "Trim the sails",
            "a",
            Step::Stopped("the gate is red".into()),
            101 * HOUR,
        );
        let not_live = of(
            "Coil the rope",
            "b",
            Step::NotLive("no room".into()),
            101 * HOUR,
        );
        let all = [
            stopped,
            not_live,
            of("Trim the sails", "a", Step::Live, 102 * HOUR),
        ];
        let open = said(&all[..2]).unwrap();
        assert_eq!(
            open,
            "**Work on Theseus:** Open: Trim the sails (the gate is red); Coil the rope (no room)."
        );
        assert!(
            !said(&all).unwrap().contains("Open"),
            "the last install holds both"
        );
        let off = |task, why: &str| {
            of(
                "Trim the sails",
                task,
                Step::Stopped(why.into()),
                101 * HOUR,
            )
        };
        assert_eq!(said(&[off("a", CALLED_OFF)]), None, "nobody waits for it");
        let another = of("Mend the oars", "talk", Step::Live, 102 * HOUR);
        let open = said(&[off("talk", "the gate is red"), another]).unwrap();
        assert!(
            open.contains("Open: Trim the sails (the gate is red)"),
            "{open}"
        );
    }
}

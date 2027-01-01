//! A running task's checkpoints (theseus-ypnxt.9): the pure half. A task is
//! one long turn of many loops, so its model, picked once from its brief
//! ([`super::brief`]), would never move. At a loop boundary a task asks
//! the route pack about its recent state, and this module says when to ask
//! ([`Tally`]), what the pack reads ([`text`], at most [`MAX_TOKENS`]), and
//! what the verdict does (`routing::decide`, asked with the profile the task is on as its
//! base and the hold the last checkpoint left, `TurnRunner::checkpoint_decision`):
//!
//! - **Jev decides** (theseus-ej6bj, the owner: "I categorically disagree with
//!   caps") at each trigger: the verdict's pick is where the task goes, up or
//!   down, with no base, no count of moves, no step down, and a `short`
//!   context a pick like another. The cache hold is the one hysteresis.

use super::effort;
use crate::config::routing::TaskCheckpoints;
use crate::config::Effort;
use crate::scrub::{safe, Cuts};

/// The most the pack reads, in tokens (estimated at [`CHARS_PER_TOKEN`] characters, which is
/// conservative for English).
pub const MAX_TOKENS: usize = 2_000;
/// A token, in characters, for the bound.
pub const CHARS_PER_TOKEN: usize = 3;
/// The brief's share of the text, in characters: a longer one gives its first third and its last two, since an order
/// often opens with how the work is done and says what the work is at its end (build 324).
pub const BRIEF_CHARS: usize = 1_500;
/// The plan's steps the text shows, at most.
pub const MAX_STEPS: usize = 12;
/// The loops the text shows, at most.
pub const LOOP_LINES: usize = 6;
const STEP_CHARS: usize = 100;
const FAILED_CHARS: usize = 160;
const LAST_CHARS: usize = 120;

/// Why a checkpoint is asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trigger {
    /// This many loops in a row each had a failed tool result.
    Failing(u32),
    /// This many loops in a row ended no plan step and said no new words. A routine look at the work, not a sign
    /// that it is stuck: a model that works without a word is quiet for hours (build 324).
    Quiet(u32),
    /// The task's current step moved from one to another.
    Phase { from: String, to: String },
    /// The last open step of the plan was marked done: the report is next.
    Report,
}

impl Trigger {
    /// The row's `trigger`.
    pub fn key(&self) -> &'static str {
        match self {
            Trigger::Failing(_) => "failing",
            Trigger::Quiet(_) => "quiet",
            Trigger::Phase { .. } => "phase",
            Trigger::Report => "report",
        }
    }

    /// The one plain line the pack reads.
    pub fn line(&self) -> String {
        match self {
            Trigger::Failing(n) => format!("failing: {n} failed loops in a row"),
            Trigger::Quiet(n) => {
                format!("a routine look: {n} loops since a plan step was done or a new word said")
            }
            Trigger::Phase { from, to } => {
                let cuts = Cuts::live();
                format!("phase: {} → {}", cut(&cuts, from, 60), cut(&cuts, to, 60))
            }
            Trigger::Report => "before the report".into(),
        }
    }
}

/// What one loop showed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Seen {
    /// A tool result of the loop was an error, as the runner marks one.
    pub failed: bool,
    /// A plan step was marked done, or the progress words changed.
    pub advanced: bool,
    /// The task's current step moved: (from, to).
    pub phase: Option<(String, String)>,
    /// The last open step of the plan was marked done.
    pub report: bool,
}

/// The counts that decide when a task asks, one per task.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tally {
    failing: u32,
    quiet: u32,
    /// Loops since the last ask; none before the first.
    since: Option<u32>,
    /// A phase change or a report that came inside the window: asked when it
    /// closes.
    pending: Option<Trigger>,
}

impl Tally {
    /// Take a loop's observation. `flight`: a checkpoint is in flight, so none
    /// is asked (the counts keep running). Returns the trigger to ask for, if
    /// any, and marks the ask: at most one per `min_loops_between` loops, the
    /// first at once.
    pub fn observe(&mut self, cfg: &TaskCheckpoints, seen: &Seen, flight: bool) -> Option<Trigger> {
        let recovered = !seen.failed && self.failing > 0;
        self.failing = if seen.failed { self.failing + 1 } else { 0 };
        // A recovery after a failing run is progress.
        self.quiet = if seen.advanced || recovered {
            0
        } else {
            self.quiet + 1
        };
        self.since = self.since.map(|s| s.saturating_add(1));
        if let Some((from, to)) = &seen.phase {
            self.pending = Some(Trigger::Phase {
                from: from.clone(),
                to: to.clone(),
            });
        }
        if seen.report {
            self.pending = Some(Trigger::Report);
        }
        let open = self.since.is_none_or(|s| s >= cfg.min_loops_between);
        if flight || !open {
            return None;
        }
        let trigger = match (&self.pending, self.failing, self.quiet) {
            (Some(Trigger::Report), _, _) => Some(Trigger::Report),
            (_, f, _) if f >= cfg.failing_streak => Some(Trigger::Failing(f)),
            (_, _, q) if q >= cfg.quiet_loops => Some(Trigger::Quiet(q)),
            (Some(p), _, _) => Some(p.clone()),
            _ => None,
        }?;
        self.pending = None;
        self.since = Some(0);
        Some(trigger)
    }
}

/// One loop's own line, for the text: its words, and what it did, since most loops say nothing (build 324).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LoopLine {
    pub index: u32,
    /// The loop's `say`.
    pub say: Option<String>,
    /// The tools it called, each with its count, in the order it first called them.
    pub calls: Vec<(String, u32)>,
    /// How many of its results were errors.
    pub errors: u32,
    /// The first line of its first failed result.
    pub failed: Option<String>,
    /// The last line of its newest result ([`last_line`]).
    pub last: Option<String>,
}

impl LoopLine {
    /// The names of a loop's calls as [`LoopLine::calls`].
    pub fn count<'n>(names: impl Iterator<Item = &'n str>) -> Vec<(String, u32)> {
        let mut out: Vec<(String, u32)> = Vec::new();
        for name in names {
            match out.iter_mut().find(|(n, _)| n == name) {
                Some((_, k)) => *k += 1,
                None => out.push((name.to_string(), 1)),
            }
        }
        out
    }

    fn line(&self, cuts: &Cuts) -> String {
        let mut out = format!("- loop {}: ", self.index);
        out.push_str(&match &self.say {
            Some(s) => cut(cuts, s, 120),
            None => "(no words)".into(),
        });
        let made: u32 = self.calls.iter().map(|(_, k)| k).sum();
        if made > 0 {
            let names: Vec<String> = (self.calls.iter())
                .map(|(n, k)| match k {
                    1 => n.clone(),
                    k => format!("{n} ×{k}"),
                })
                .collect();
            let ended = match self.errors {
                0 => "all ok".to_string(),
                e => format!("{e} of {made} failed"),
            };
            out.push_str(&format!(" — called {}: {ended}", names.join(", ")));
        }
        match (&self.failed, &self.last) {
            (Some(f), _) => out.push_str(&format!("; failed: {}", cut(cuts, f, FAILED_CHARS))),
            (None, Some(l)) => out.push_str(&format!("; last line: {}", cut(cuts, l, LAST_CHARS))),
            _ => {}
        }
        out
    }
}

/// A result's last line that is its own: the notes a tool lays around a result stand in brackets, and one of those is
/// taken only where there is nothing else.
pub fn last_line(content: &str) -> Option<&str> {
    let lines = || content.lines().map(str::trim).filter(|l| !l.is_empty());
    lines()
        .rfind(|l| !(l.starts_with('[') && l.ends_with(']')))
        .or_else(|| lines().next_back())
}

/// A run of loops on one model, for the text: which model did the work, and how much of it failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ran {
    pub model: String,
    pub loops: u32,
    /// The loops with a failed call.
    pub failed: u32,
}

/// The runs the text names, at most.
const MAX_RANS: usize = 4;

/// Take a loop that ran on `model`.
pub fn note_ran(ran: &mut Vec<Ran>, model: &str, failed: bool) {
    if ran.last().is_none_or(|r| r.model != model) {
        ran.push(Ran {
            model: model.to_string(),
            loops: 0,
            failed: 0,
        });
    }
    if let Some(r) = ran.last_mut() {
        r.loops += 1;
        r.failed += u32::from(failed);
    }
}

fn ran_line(ran: &[Ran]) -> Option<String> {
    let runs: Vec<String> = (ran[ran.len().saturating_sub(MAX_RANS)..].iter())
        .map(|r| {
            let failed = match r.failed {
                0 => "none".to_string(),
                n => n.to_string(),
            };
            format!(
                "{} for {} loops ({failed} with a failed call)",
                r.model, r.loops
            )
        })
        .collect();
    (!runs.is_empty()).then(|| format!("Ran by: {}\n", runs.join(", then ")))
}

fn cut(cuts: &Cuts, s: &str, n: usize) -> String {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    match s.chars().count() <= n {
        true => s,
        false => safe::head_marked_with(cuts, &s, n.saturating_sub(1)),
    }
}

/// The brief within `n` characters: whole, or its first third and its last two.
fn ends(cuts: &Cuts, s: &str, n: usize) -> String {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.chars().count() <= n {
        return s;
    }
    let (first, room) = (n / 3, n - n / 3);
    let (head, tail, _) =
        safe::ends_with(cuts, &s, first.saturating_sub(1), room.saturating_sub(2));
    format!("{head}… …{tail}")
}

/// The estimated tokens of `s`: conservative.
pub fn tokens(s: &str) -> usize {
    s.chars().count().div_ceil(CHARS_PER_TOKEN)
}

/// What the pack reads about a task: the brief within [`BRIEF_CHARS`]
/// characters, the plan's steps with their states (at most [`MAX_STEPS`]),
/// the last [`LOOP_LINES`] loops' lines, each with its calls and how they ended
/// ([`LoopLine`]), and the trigger, in at most [`MAX_TOKENS`]: the oldest loops go
/// first, then the plan's last steps, then the brief's tail; the trigger's
/// line stays.
pub fn text(brief: &str, plan: &[(String, &str)], loops: &[LoopLine], trigger: &Trigger) -> String {
    render(
        brief,
        plan,
        loops,
        trigger,
        (None, MAX_TOKENS * CHARS_PER_TOKEN),
    )
}

/// What the work shows of its own effort, for the pack to read beside the
/// loops (theseus-ujzuh): the level the loops ran at, and whether a checkpoint
/// raised it; how many checkpoints this turn (or task) has asked, and how many
/// in a row found the work failing. A failure after more careful effort reads
/// differently from one at the first level.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Evidence {
    /// Which models ran the turn's loops, oldest first ([`note_ran`]).
    pub ran: Vec<Ran>,
    /// The effort the last loop's request carried; none when unknown.
    pub effort: Option<Effort>,
    /// The level before a checkpoint raised it, and the loop it was raised at.
    pub raised: Option<(Effort, u32)>,
    /// Checkpoints asked so far, this one included.
    pub checkpoints: u32,
    /// Checkpoints in a row, this one included, that found the work failing.
    pub failing: u32,
}

impl Evidence {
    /// A loop's request ran at `level`: a rise is a raise from the level
    /// before, and a fall to or below where the raise started ends it, so the
    /// text never says "raised" of work that came back down.
    pub fn note(&mut self, level: Effort, index: u32) {
        if let Some(was) = self.effort.filter(|was| level > *was) {
            self.raised = Some((was, index));
        }
        if self.raised.is_some_and(|(from, _)| level <= from) {
            self.raised = None;
        }
        self.effort = Some(level);
    }

    /// The lines the text carries: the effort (when known) and the checkpoints.
    fn lines(&self) -> String {
        let mut out = ran_line(&self.ran).unwrap_or_default();
        if let Some(e) = self.effort {
            out.push_str(&format!("Effort: {}", effort::name(e)));
            if let Some((from, at)) = self.raised {
                out.push_str(&format!(
                    ", raised from {} at loop {at}",
                    effort::name(from)
                ));
            }
            out.push('\n');
        }
        out.push_str(&format!(
            "Checkpoints this turn: {}, failing {} in a row\n",
            self.checkpoints, self.failing
        ));
        out
    }
}

/// [`text`] with the work's effort evidence, kept whole when the text is cut
/// (as the trigger's line is).
pub fn text_with(
    brief: &str,
    plan: &[(String, &str)],
    loops: &[LoopLine],
    trigger: &Trigger,
    evidence: &Evidence,
) -> String {
    render(
        brief,
        plan,
        loops,
        trigger,
        (Some(evidence), MAX_TOKENS * CHARS_PER_TOKEN),
    )
}

/// [`text`] within `max` characters.
#[cfg(test)]
fn text_within(
    brief: &str,
    plan: &[(String, &str)],
    loops: &[LoopLine],
    trigger: &Trigger,
    max: usize,
) -> String {
    render(brief, plan, loops, trigger, (None, max))
}

fn render(
    brief: &str,
    plan: &[(String, &str)],
    loops: &[LoopLine],
    trigger: &Trigger,
    (evidence, max): (Option<&Evidence>, usize),
) -> String {
    let cuts = Cuts::live();
    let steps: Vec<String> = plan
        .iter()
        .take(MAX_STEPS)
        .map(|(title, state)| format!("- [{state}] {}", cut(&cuts, title, STEP_CHARS)))
        .collect();
    let recent = &loops[loops.len().saturating_sub(LOOP_LINES)..];
    let lines: Vec<String> = recent.iter().map(|l| l.line(&cuts)).collect();
    let (mut from, mut steps_n, mut brief_n) = (0, steps.len(), BRIEF_CHARS);
    loop {
        let mut out = format!("Task: {}\n", ends(&cuts, brief, brief_n));
        if steps_n > 0 {
            out.push_str("Plan:\n");
            steps[..steps_n]
                .iter()
                .for_each(|s| out.push_str(&format!("{s}\n")));
        }
        if from < lines.len() {
            out.push_str("Recent loops:\n");
            lines[from..]
                .iter()
                .for_each(|s| out.push_str(&format!("{s}\n")));
        }
        if let Some(ev) = evidence {
            out.push_str(&ev.lines());
        }
        out.push_str(&format!("Now: {}", trigger.line()));
        if out.chars().count() <= max {
            return out;
        }
        if from < lines.len() {
            from += 1;
        } else if steps_n > 0 {
            steps_n -= 1;
        } else if brief_n > 40 {
            brief_n /= 2;
        } else {
            return safe::head_with(&cuts, &out, max).0.to_string();
        }
    }
}

#[cfg(test)]
mod tests_cut;

#[cfg(test)]
mod tests {
    use super::super::tests::verdict;
    use super::super::{decide, Ask, Decision, Hold, HoldNext, Pick, Profiles, Reason, Verdict};
    use super::*;
    use crate::config::RoutingConfig;

    fn cfg() -> RoutingConfig {
        RoutingConfig::default()
    }

    // Jev's rule (theseus-ej6bj): no base, no cap, no step down; the cache hold
    // is the one hysteresis. A verdict is route.v10's: a sure `model` answer.

    fn open(model: &str, sure: bool) -> Verdict {
        // Carrying route.v10's own declared `no_match`, as a live answer has
        // since theseus-ig13o. `model::decide` reads it: an answer under its
        // bar runs it, and route.v10's is `parent`, which stays on the turn's
        // own profile, `unsure` — see `the_declared_default_is_what_the_live_path_runs`.
        let declared = theseus_judge::pack::by_name(crate::judge::inbound::ROUTE_PACK)
            .and_then(|p| p.question("model").and_then(|q| q.no_match.clone()));
        let pick = |choice: &str, sure| {
            Box::new(Pick {
                choice: choice.into(),
                confidence: 0.9,
                sure,
                no_match: declared.clone(),
            })
        };
        Verdict {
            mode: model.into(),
            model: Some(pick(model, sure)),
            ..verdict("", 0.9)
        }
    }

    fn go_open(pick: &str, current: &str, est: u64, hold: Option<&Hold>) -> Decision {
        let (ps, v) = (options(), open(pick, true));
        decide(&cfg(), &ps, &ask(&v, current, est, hold))
    }

    /// The step's ask: the task's profile is the base.
    fn ask<'a>(v: &'a Verdict, current: &'a str, est: u64, hold: Option<&'a Hold>) -> Ask<'a> {
        Ask {
            verdict: v,
            base: current,
            context_tokens: est,
            hold,
            images: false,
        }
    }

    /// The option models, each under the template's name.
    fn options() -> Profiles {
        let c = crate::catalog::Catalog::builtin();
        ["haiku", "sonnet", "opus", "fable"]
            .iter()
            .map(|name| {
                let model = super::super::model::OPTIONS
                    .iter()
                    .find(|(o, _)| o == name)
                    .unwrap()
                    .1;
                let e = c.get(model).unwrap();
                let p = super::super::Profile {
                    provider: "anthropic".into(),
                    model: model.into(),
                    unusable: None,
                    short_cost: Some(super::super::short_cost(e)),
                    vision: e.vision,
                };
                ((*name).to_string(), p)
            })
            .collect()
    }

    fn up(d: &Decision) -> (&str, Reason, bool) {
        (d.profile.as_str(), d.reason, d.switch)
    }

    /// A pick of a dearer model moves the task up.
    #[test]
    fn a_dearer_pick_moves_a_task_up() {
        let d = go_open("opus", "haiku", 1_000, None);
        assert_eq!(up(&d), ("opus", Reason::Verdict, true));
    }

    /// Jev decides at each trigger (theseus-ej6bj): a cheaper pick moves the
    /// task down at once, as a dearer one moves it up. There is no base to go
    /// back to, no step down, and no hold toward one.
    #[test]
    fn a_cheaper_pick_moves_a_task_down_at_once() {
        let d = go_open("sonnet", "opus", 1_000, None);
        assert_eq!(up(&d), ("sonnet", Reason::Verdict, true));
        assert_eq!(d.hold, HoldNext::Clear);
        // Below where the task started is no different: nothing is a floor.
        let d = go_open("haiku", "sonnet", 1_000, None);
        assert_eq!(up(&d), ("haiku", Reason::Verdict, true));
    }

    /// The cache hold is the one hysteresis, and it is about money, so it
    /// holds a cold move either way: the first agreeing verdict waits, the
    /// second moves.
    #[test]
    fn a_cold_move_either_way_waits_for_a_second_agreeing_verdict() {
        for (pick, from, to) in [("opus", "haiku", "opus"), ("sonnet", "opus", "sonnet")] {
            let first = go_open(pick, from, 100_000, None);
            assert_eq!(up(&first), (from, Reason::CacheHold, false), "{pick}");
            let HoldNext::Set(h) = &first.hold else {
                panic!("a hold")
            };
            assert_eq!((h.mode.as_str(), h.profile.as_str()), (pick, to));
            let second = go_open(pick, from, 100_000, Some(h));
            assert_eq!(up(&second), (to, Reason::Verdict, true), "{pick}");
        }
    }

    /// A hold toward one pick does not carry a different one: the row breaks.
    #[test]
    fn a_hold_toward_another_profile_does_not_move_the_task() {
        let first = go_open("opus", "haiku", 100_000, None);
        let HoldNext::Set(h) = &first.hold else {
            panic!("a hold")
        };
        let other = go_open("sonnet", "haiku", 100_000, Some(h));
        assert!(!other.switch, "{other:?}");
        assert_eq!(other.reason, Reason::CacheHold);
    }

    /// A verdict that picks the profile the task is on moves nothing and
    /// clears the hold.
    #[test]
    fn the_tasks_own_pick_stays_and_clears_the_hold() {
        let d = go_open("sonnet", "sonnet", 100_000, None);
        assert_eq!(up(&d), ("sonnet", Reason::Verdict, false));
        assert_eq!(d.hold, HoldNext::Clear);
    }

    /// A Haiku pick over Opus is a pick like another for a task: it moves it, as a
    /// verdict.
    #[test]
    fn a_cheaper_pick_moves_a_task_as_a_verdict() {
        let ps = options();
        let v = open("haiku", true);
        let d = decide(&cfg(), &ps, &ask(&v, "opus", 1_000, None));
        assert_eq!(up(&d), ("haiku", Reason::Verdict, true));
    }

    /// No count of moves is an input: the same verdict answers the same at
    /// any point in a task's life (there is no `max_switches`).
    #[test]
    fn the_rule_has_no_cap_on_moves() {
        for _ in 0..5 {
            let d = go_open("opus", "haiku", 1_000, None);
            assert_eq!(up(&d), ("opus", Reason::Verdict, true));
        }
    }

    #[test]
    fn an_open_verdict_under_its_bar_moves_nothing_and_breaks_the_row() {
        let (ps, v) = (options(), open("opus", false));
        let d = decide(&cfg(), &ps, &ask(&v, "haiku", 0, None));
        assert_eq!(
            (d.reason, d.switch, d.hold),
            (Reason::Unsure, false, HoldNext::Clear)
        );
    }

    fn tc() -> TaskCheckpoints {
        TaskCheckpoints::default()
    }

    fn failing() -> Seen {
        Seen {
            failed: true,
            ..Seen::default()
        }
    }

    /// A task that fails for 12 loops asks at most three times (K = 3, M = 4:
    /// at loops 3, 7 and 11), and never while one is in flight.
    #[test]
    fn a_failing_task_asks_once_per_window() {
        let (mut t, cfg) = (Tally::default(), tc());
        let asked: Vec<u32> = (1..=12)
            .filter(|_| t.observe(&cfg, &failing(), false).is_some())
            .collect();
        assert_eq!(asked, [3, 7, 11]);
        let mut t = Tally::default();
        assert!((1..=12).all(|_| t.observe(&cfg, &failing(), true).is_none()));
    }

    #[test]
    fn a_quiet_run_asks_and_a_recovery_is_progress() {
        let (mut t, cfg) = (Tally::default(), tc());
        let quiet = Seen::default();
        let first: Vec<_> = (1..=8).map(|_| t.observe(&cfg, &quiet, false)).collect();
        assert_eq!(first[7], Some(Trigger::Quiet(8)));
        assert!(first[..7].iter().all(Option::is_none));
        // Two failing loops, then one clean: a recovery, so the quiet count starts over.
        let mut t = Tally::default();
        for _ in 0..5 {
            t.observe(&cfg, &quiet, false);
        }
        t.observe(&cfg, &failing(), false);
        t.observe(&cfg, &failing(), false);
        t.observe(&cfg, &quiet, false);
        assert_eq!((t.failing, t.quiet), (0, 0));
    }

    /// A phase change asks at once, a report before it, and one that comes
    /// inside the window waits for it.
    #[test]
    fn a_phase_change_and_the_report_ask_and_wait_for_the_window() {
        let (mut t, cfg) = (Tally::default(), tc());
        let phase = Seen {
            phase: Some(("plan".into(), "implement".into())),
            advanced: true,
            ..Seen::default()
        };
        assert_eq!(
            t.observe(&cfg, &phase, false),
            Some(Trigger::Phase {
                from: "plan".into(),
                to: "implement".into()
            })
        );
        let report = Seen {
            report: true,
            advanced: true,
            ..Seen::default()
        };
        assert_eq!(t.observe(&cfg, &report, false), None, "inside the window");
        let quiet = Seen {
            advanced: true,
            ..Seen::default()
        };
        assert_eq!(t.observe(&cfg, &quiet, false), None);
        assert_eq!(t.observe(&cfg, &quiet, false), None);
        assert_eq!(t.observe(&cfg, &quiet, false), Some(Trigger::Report));
    }

    /// The text is bounded whatever the task wrote, drops the oldest loops
    /// first and keeps the trigger.
    #[test]
    fn the_text_is_bounded_and_keeps_its_trigger() {
        let long = "word ".repeat(400);
        let plan: Vec<(String, &str)> = (0..30)
            .map(|n| (format!("step {n} {long}"), "todo"))
            .collect();
        let loops: Vec<LoopLine> = (0..40)
            .map(|index| LoopLine {
                index,
                say: Some(long.clone()),
                failed: Some(long.clone()),
                ..LoopLine::default()
            })
            .collect();
        let trigger = Trigger::Failing(3);
        let s = text(&long.repeat(3), &plan, &loops, &trigger);
        assert!(tokens(&s) <= MAX_TOKENS, "{} tokens", tokens(&s));
        assert!(s.ends_with(&trigger.line()), "{s}");
        assert!(s.contains("loop 39"), "the newest loop is kept");
        assert!(!s.contains("loop 0:"), "the oldest goes first");
        // A small task shows everything, in order.
        let s = text(
            "Fix the quay notice.",
            &[("find it".into(), "done"), ("fix it".into(), "doing")],
            &[LoopLine {
                index: 1,
                say: Some("Running the tests".into()),
                failed: Some("error: boom".into()),
                ..LoopLine::default()
            }],
            &Trigger::Report,
        );
        assert_eq!(
            s,
            "Task: Fix the quay notice.\nPlan:\n- [done] find it\n- [doing] fix it\nRecent loops:\n- loop 1: Running the tests; failed: error: boom\nNow: before the report"
        );
    }

    /// Over a bound the text gives up the oldest loops first, then the plan's last
    /// steps, then the brief's tail, and never its trigger line.
    #[test]
    fn a_tight_bound_cuts_the_oldest_loops_then_the_plan_then_the_brief() {
        let plan: Vec<(String, &str)> = (1..=4).map(|n| (format!("step {n}"), "todo")).collect();
        let loops: Vec<LoopLine> = (1..=6)
            .map(|index| LoopLine {
                index,
                say: Some(format!("words of loop {index}")),
                ..LoopLine::default()
            })
            .collect();
        let trigger = Trigger::Quiet(8);
        let whole = text_within("Fix the quay notice.", &plan, &loops, &trigger, 10_000);
        assert!(whole.contains("loop 1:") && whole.contains("step 4"));
        let at = |max| text_within("Fix the quay notice.", &plan, &loops, &trigger, max);
        let loops_cut = at(whole.chars().count() - 1);
        assert!(
            !loops_cut.contains("loop 1:") && loops_cut.contains("loop 2:"),
            "{loops_cut}"
        );
        let tight = at(110);
        assert!(
            !tight.contains("- loop") && !tight.contains("- ["),
            "{tight}"
        );
        assert!(
            tight.ends_with("since a plan step was done or a new word said"),
            "{tight}"
        );
        assert!(tight.chars().count() <= 110);
        assert!(at(1).chars().count() <= 1, "never over, whatever the bound");
    }

    fn raised_twice() -> Evidence {
        Evidence {
            effort: Some(Effort::Xhigh),
            raised: Some((Effort::High, 4)),
            checkpoints: 3,
            failing: 2,
            ..Evidence::default()
        }
    }

    /// The text says the effort the loops ran at, that a checkpoint raised
    /// it, and how many checkpoints found the work failing in a row
    /// (theseus-ujzuh); a first checkpoint says one; a turn whose effort is
    /// unknown leaves that line out; a text without evidence is unchanged.
    #[test]
    fn the_text_carries_the_works_effort_evidence() {
        let loops = [LoopLine {
            index: 5,
            say: Some("ran the checks".into()),
            failed: Some("check failed".into()),
            ..LoopLine::default()
        }];
        let t = Trigger::Failing(3);
        let s = text_with("Fix the build.", &[], &loops, &t, &raised_twice());
        assert!(
            s.contains("Effort: xhigh, raised from high at loop 4\n"),
            "{s}"
        );
        assert!(
            s.contains("Checkpoints this turn: 3, failing 2 in a row\n"),
            "{s}"
        );
        assert!(s.ends_with("Now: failing: 3 failed loops in a row"), "{s}");
        let first = Evidence {
            effort: Some(Effort::High),
            checkpoints: 1,
            failing: 1,
            ..Evidence::default()
        };
        let s = text_with("Fix the build.", &[], &loops, &t, &first);
        assert!(s.contains("Effort: high\nCheckpoints this turn: 1, failing 1 in a row"));
        assert!(!s.contains("raised"));
        let s = text_with("Fix the build.", &[], &loops, &t, &Evidence::default());
        assert!(!s.contains("Effort:") && s.contains("Checkpoints this turn: 0"));
        assert_eq!(
            text("Fix the build.", &[], &loops, &t),
            text_within(
                "Fix the build.",
                &[],
                &loops,
                &t,
                MAX_TOKENS * CHARS_PER_TOKEN
            ),
            "no evidence, no lines"
        );
    }

    /// A long brief and many loops are cut, never the evidence lines.
    #[test]
    fn the_evidence_survives_the_cut() {
        let long = "word ".repeat(400);
        let plan: Vec<(String, &str)> = (0..30)
            .map(|n| (format!("step {n} {long}"), "todo"))
            .collect();
        let loops: Vec<LoopLine> = (0..40)
            .map(|index| LoopLine {
                index,
                say: Some(long.clone()),
                failed: Some(long.clone()),
                ..LoopLine::default()
            })
            .collect();
        let s = text_with(
            &long.repeat(3),
            &plan,
            &loops,
            &Trigger::Report,
            &raised_twice(),
        );
        assert!(tokens(&s) <= MAX_TOKENS, "{}", tokens(&s));
        assert!(
            s.contains("Effort: xhigh, raised from high at loop 4"),
            "{s}"
        );
        assert!(s.contains("Checkpoints this turn: 3, failing 2 in a row"));
        assert!(s.ends_with("Now: before the report"));
    }

    /// A raise ends when the work comes back down to where it started: high,
    /// xhigh, high says no raise (and the text says none).
    #[test]
    fn a_raise_ends_when_the_effort_falls_back_to_its_start() {
        let mut ev = Evidence::default();
        ev.note(Effort::High, 1);
        ev.note(Effort::Xhigh, 4);
        assert_eq!(ev.raised, Some((Effort::High, 4)));
        ev.note(Effort::High, 6);
        assert_eq!((ev.effort, ev.raised), (Some(Effort::High), None));
        assert!(!ev.lines().contains("raised"), "{}", ev.lines());
        ev.note(Effort::Xhigh, 7);
        ev.note(Effort::Medium, 9);
        assert_eq!((ev.effort, ev.raised), (Some(Effort::Medium), None));
    }

    /// A silent loop says what it called and how that ended, and the text which model ran them (build 324): "(no words)"
    /// alone read as a stall, and a stall on Opus as Fable's work.
    #[test]
    fn a_silent_loop_says_what_it_did() {
        let silent = LoopLine {
            index: 7,
            calls: LoopLine::count(["fs_read", "proc_run", "fs_read"].into_iter()),
            last: Some("12 passed".into()),
            ..LoopLine::default()
        };
        let broke = LoopLine {
            index: 8,
            calls: LoopLine::count(["proc_run", "proc_run"].into_iter()),
            errors: 1,
            failed: Some("the disk is full".into()),
            last: Some("ok".into()),
            ..LoopLine::default()
        };
        let mut ran = Vec::new();
        for (model, failed) in [("Sonnet", false), ("Opus", false), ("Opus", true)] {
            note_ran(&mut ran, model, failed);
        }
        let ev = Evidence {
            ran,
            ..Evidence::default()
        };
        let s = text_with("Count.", &[], &[silent, broke], &Trigger::Quiet(8), &ev);
        for said in [
            "- loop 7: (no words) — called fs_read ×2, proc_run: all ok; last line: 12 passed\n",
            "- loop 8: (no words) — called proc_run ×2: 1 of 2 failed; failed: the disk is full\n",
            "Ran by: Sonnet for 1 loops (none with a failed call), then Opus for 2 loops (1 with a failed call)\n",
            "Now: a routine look: 8 loops since a plan step was done or a new word said",
        ] {
            assert!(s.contains(said), "{said:?} in {s}");
        }
    }

    #[test]
    fn a_long_brief_keeps_its_start_and_more_of_its_end() {
        let brief = format!("How it is checked. {} Find the race.", "word ".repeat(600));
        let s = text(&brief, &[], &[], &Trigger::Report);
        assert!(s.starts_with("Task: How it is checked.") && s.contains("Find the race."));
        assert!(
            s.chars().count() < BRIEF_CHARS + 60,
            "{}",
            s.chars().count()
        );
    }

    #[test]
    fn a_results_last_line_is_its_own_and_not_the_harnesss_note() {
        assert_eq!(
            last_line("a\n12 passed\n[ran at once with 2 others]\n"),
            Some("12 passed")
        );
        assert_eq!(last_line("[exit code 1]\n"), Some("[exit code 1]"));
        assert_eq!(last_line(" \n"), None);
    }
}

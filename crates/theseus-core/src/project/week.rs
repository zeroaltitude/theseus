//! The week of a project, from its records alone (issue 157): what moved, what did not, what it cost, and what comes next. No
//! model is asked. `project.week` answers with it, and the weekly review is it, posted (`review.rs`).

use theseus_protocol::next::{NextResult, WeekResult, WeekRow};
use theseus_protocol::projects::ProjectTask;
use theseus_protocol::stage::{Stage, TaskStage};
use theseus_protocol::tasks::{TaskKind, TaskRecord};

use super::kept::ended;
use super::next::late;
use super::planned::planned;
use super::stage::day;
use crate::task_graph::subtree;

pub const DAY_MS: u64 = 86_400_000;
/// The days a week has where nobody says another number, and the most there are.
pub const DAYS: u32 = 7;
pub const DAYS_MOST: u32 = 92;
/// How many of what comes next are proposed.
pub const PROPOSED: u32 = 5;
/// The most lines of a list in the text: the rest are counted.
const LINES: usize = 12;

/// What is read beside the records.
pub struct Read<'a> {
    pub now_ms: u64,
    pub days: u32,
    pub stage: &'a dyn Fn(&str) -> Option<TaskStage>,
    /// Whether what was spent could be read.
    pub cost_known: bool,
    /// The runs involved in the project, and what each has spent in these days; none for one that was not at work in them.
    pub runs: &'a [(ProjectTask, Option<u64>)],
    pub next: &'a NextResult,
}

/// What became of `t` since `since`, in a few words; none where nothing did.
fn moved(
    t: &TaskRecord,
    since: u64,
    runs: &[(ProjectTask, Option<u64>)],
    all: &[TaskRecord],
) -> Option<String> {
    if t.state.is_closed() {
        let why = || {
            let note = t.evidence.iter().rev().find_map(|e| e.note.clone());
            note.map(|n| crate::scrub::safe::head(n.trim(), 120).0.replace('\n', " "))
        };
        return (t.updated_at_ms >= since).then(|| match Stage::ended(t.state) {
            Some(Stage::Failed) => why().map_or("failed".into(), |w| format!("failed: {w}")),
            _ => ended(t.state).to_string(),
        });
    }
    if t.created_at_ms >= since {
        return Some("added".into());
    }
    // Work on it is a run under it that was at work in these days.
    let worked = runs.iter().any(|(r, spent)| {
        let rec = all
            .iter()
            .find(|x| x.session.as_deref() == Some(r.task_id.as_str()));
        rec.is_some_and(|x| x.parent.as_deref() == Some(&t.id))
            && (spent.is_some() || r.ended_at_ms.is_some_and(|e| e >= since))
    });
    match () {
        () if worked => Some("worked on".into()),
        () if t.updated_at_ms >= since => Some("changed".into()),
        () => None,
    }
}

/// The week of the project `p`.
pub fn week(all: &[TaskRecord], p: &TaskRecord, r: &Read<'_>) -> WeekResult {
    let since = r.now_ms.saturating_sub(u64::from(r.days) * DAY_MS);
    let row = |t: &TaskRecord, what: String| WeekRow {
        id: t.id.clone(),
        title: t.title.clone(),
        what,
    };
    let mut out = WeekResult {
        title: p.title.clone(),
        since_ms: since,
        ..WeekResult::default()
    };
    let mut still: Vec<(bool, WeekRow)> = Vec::new();
    for t in subtree(all, &p.id) {
        if t.id == p.id || t.session.is_some() || !planned(all, t) {
            continue;
        }
        if let Some(what) = moved(t, since, r.runs, all) {
            out.moved.push(row(t, what));
        } else if !t.state.is_closed() {
            let is_late = late(t, r.now_ms);
            let what = match (is_late, t.due_at_ms, (r.stage)(&t.id)) {
                (true, Some(d), _) => format!("late, due {}", day(d, r.now_ms)),
                (_, _, Some(s)) => s.line,
                (_, Some(d), None) => format!("due {}", day(d, r.now_ms)),
                _ if t.kind == TaskKind::Milestone => "no date".into(),
                _ => "open".into(),
            };
            still.push((is_late, row(t, what)));
        }
    }
    // What is late first, the rest as it stands in the project.
    still.sort_by_key(|(is_late, _)| !is_late);
    out.still = still.into_iter().map(|(_, r)| r).collect();
    out.cost_unknown = !r.cost_known;
    for spent in r.runs.iter().filter_map(|(_, spent)| *spent) {
        out.runs += 1;
        out.cost_micros += spent;
    }
    out.next = (r.next.rows.iter())
        .map(|n| WeekRow {
            id: n.id.clone(),
            title: n.title.clone(),
            what: n.stage.line.clone(),
        })
        .collect();
    out.text = text(&out, r.now_ms);
    out
}

/// Whether one message holds it: Discord takes 2,000 characters.
pub(super) fn fits(text: &str) -> bool {
    text.encode_utf16().count() <= 1_900
}

/// `- “Chart the moorings”: done`, each part no longer than a line of a list needs.
pub(super) fn line(title: &str, what: &str) -> String {
    let short = crate::scrub::safe::head_marked;
    format!(
        "- \u{201c}{}\u{201d}: {}",
        short(title, 80),
        short(what, 120)
    )
}

/// A line each, and the rest counted.
fn list(out: &mut String, head: &str, rows: &[WeekRow], most: usize) {
    out.push_str(&format!("\n\n**{head}**"));
    for r in rows.iter().take(most) {
        out.push('\n');
        out.push_str(&line(&r.title, &r.what));
    }
    if rows.len() > most {
        out.push_str(&format!("\n- and {} more", rows.len() - most));
    }
}

/// All of it as it is posted: as many lines of each list as one message holds.
fn text(w: &WeekResult, now_ms: u64) -> String {
    let of = |most: usize| lines(w, now_ms, most);
    let whole = (1..=LINES).rev().map(of).find(|t| fits(t));
    whole.unwrap_or_else(|| of(1))
}

fn lines(w: &WeekResult, now_ms: u64, most: usize) -> String {
    let mut out = format!(
        "**{}**, {} to {}",
        crate::scrub::safe::head_marked(&w.title, 120),
        day(w.since_ms, now_ms),
        day(now_ms, now_ms)
    );
    match w.moved.is_empty() {
        true => out.push_str("\n\nNothing moved."),
        false => list(&mut out, "Moved", &w.moved, most),
    }
    if !w.still.is_empty() {
        list(&mut out, "Did not move", &w.still, most);
    }
    out.push_str(&match w.runs {
        _ if w.cost_unknown => "\n\nWhat it cost cannot be read just now.".to_string(),
        0 => "\n\nIt cost nothing.".to_string(),
        n => format!(
            "\n\nIt cost ${:.2}: {n} {} of Theseus's {} at work in it.",
            theseus_kernel::micros_to_usd(w.cost_micros),
            if n == 1 { "run" } else { "runs" },
            if n == 1 { "was" } else { "were" },
        ),
    });
    match w.next.is_empty() {
        true => out.push_str("\n\nNothing in it can be begun now."),
        false => list(&mut out, "Next, as proposed", &w.next, most),
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use theseus_protocol::next::{NextAsk, NextRow};
    use theseus_protocol::plan::PlanPlace;
    use theseus_protocol::stage::Why;
    use theseus_protocol::tasks::{TaskEvidence, TaskState};

    const NOW: u64 = 1_790_000_000_000;

    fn task(id: &str, state: TaskState, made: u64, changed: u64) -> TaskRecord {
        TaskRecord {
            id: format!("tsk_{id}"),
            title: id.into(),
            parent: Some("tsk_harbour".into()),
            state,
            created_at_ms: NOW - made * DAY_MS,
            updated_at_ms: NOW - changed * DAY_MS,
            ..Default::default()
        }
    }

    /// KEY: what moved, what did not with the late ones first, what the runs of these days cost, and what comes next; from the
    /// records and nothing else.
    #[test]
    fn a_week_is_what_the_records_say() {
        let mut harbour = task("harbour", TaskState::Accepted, 90, 90);
        (harbour.kind, harbour.parent) = (TaskKind::Project, None);
        let mut late = task("late", TaskState::Accepted, 30, 30);
        late.due_at_ms = Some(NOW - 3 * DAY_MS);
        let mut failed = task("failed", TaskState::Failed, 30, 1);
        failed.evidence.push(TaskEvidence {
            note: Some("no boat".into()),
            ..Default::default()
        });
        let mut run = task("run", TaskState::Done, 2, 1);
        run.session = Some("ses_run".into());
        run.parent = Some("tsk_carried".into());
        let all = [
            harbour,
            task("quiet", TaskState::Accepted, 30, 30),
            late,
            task("done", TaskState::Done, 30, 2),
            task("old", TaskState::Done, 60, 40),
            failed,
            task("carried", TaskState::Accepted, 30, 30),
            run,
            task("new", TaskState::Accepted, 1, 1),
        ];
        let of = |session: &str, ended: Option<u64>| ProjectTask {
            task_id: session.into(),
            ended_at_ms: ended.map(|d| NOW - d * DAY_MS),
            ..Default::default()
        };
        let runs = [
            (of("ses_run", Some(1)), Some(1_200_000)),
            (of("ses_old", Some(20)), None),
        ];
        let next = NextResult {
            ask: NextAsk::Next,
            project: None,
            rows: vec![NextRow {
                id: "tsk_quiet".into(),
                title: "quiet".into(),
                version: 1,
                place: PlanPlace::default(),
                stage: Why::His.view(),
                priority: None,
                due_at_ms: None,
                due: None,
                late: false,
                nobodys: false,
            }],
            more: 0,
        };
        let w = week(
            &all,
            &all[0],
            &Read {
                now_ms: NOW,
                days: 7,
                cost_known: true,
                stage: &|_| Some(Why::His.view()),
                runs: &runs,
                next: &next,
            },
        );
        let said = |v: &[WeekRow]| -> Vec<String> {
            v.iter()
                .map(|r| format!("{}: {}", r.title, r.what))
                .collect()
        };
        assert_eq!(
            said(&w.moved),
            [
                "done: done",
                "failed: failed: no boat",
                "carried: worked on",
                "new: added"
            ]
        );
        assert!(w.still[0].title == "late" && w.still[0].what.starts_with("late, due "));
        assert_eq!(said(&w.still[1..]), ["quiet: Yours"]);
        assert_eq!((w.runs, w.cost_micros), (1, 1_200_000));
        assert_eq!(said(&w.next), ["quiet: Yours"]);
        assert!(
            w.text
                .contains("It cost $1.20: 1 run of Theseus's was at work in it."),
            "{}",
            w.text
        );
        assert!(
            w.text.contains("**Next, as proposed**\n- “quiet”: Yours"),
            "{}",
            w.text
        );
    }

    /// A week in which nothing was done says so, in as few lines.
    #[test]
    fn a_quiet_week_says_so() {
        let mut p = task("harbour", TaskState::Accepted, 90, 90);
        (p.kind, p.parent) = (TaskKind::Project, None);
        let all = [p];
        let next = NextResult::default();
        let r = Read {
            now_ms: NOW,
            days: 7,
            cost_known: true,
            stage: &|_| None,
            runs: &[],
            next: &next,
        };
        let w = week(&all, &all[0], &r);
        assert!(w.moved.is_empty() && w.still.is_empty());
        assert!(w.text.contains("Nothing moved.") && w.text.contains("It cost nothing"));
    }
}

//! The project's slice in an attached conversation (theseus-n5ui2): the goal,
//! the open milestones with their dates, and the next steps, in the request's
//! tail beside the task view's block and the commitments' (`task_graph::view`,
//! `commitments`): the same last message, after the cached prefix, with no
//! breakpoint of its own. It is built from the records every loop, so no
//! compaction can take it, and within `MAX_TOKENS` of the view's 1,500.
//!
//! Built from memory: `render` takes the records and the clock and reads
//! nothing else. A conversation with no project attached adds nothing, so a
//! plain turn's request, its token count and its frames are unchanged.

use theseus_protocol::projects::ProjectSliceSummary;
use theseus_protocol::tasks::{TaskKind, TaskRecord, TaskState};

use super::progress::{milestones, progress};
use crate::task_graph::{subtree, view::BYTES_PER_TOKEN};
use crate::wake::Local;

/// How the block begins: a reader of a request (a test's stand-in model) can
/// tell it from the conversation's (`task_graph::view::is_head`).
pub const HEAD: &str = "[The project this conversation serves";
/// The slice's bound, in tokens: a fifth of the task view's.
pub const MAX_TOKENS: u64 = 300;
/// Most milestones and steps it lists.
const MAX_MILESTONES: usize = 5;
const MAX_STEPS: usize = 4;
/// A line's text, in characters, at the longest.
const TITLE_CHARS: usize = 48;
const GOAL_CHARS: usize = 160;

/// The block and what it showed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    pub text: String,
    pub summary: ProjectSliceSummary,
}

fn tokens(s: &str) -> u64 {
    (s.len() as u64).div_ceil(BYTES_PER_TOKEN)
}

fn clip(s: &str, n: usize) -> String {
    let first = s.lines().next().unwrap_or_default().trim();
    match crate::scrub::safe::head(first, n) {
        (kept, true) => format!("{}…", kept.trim_end()),
        (_, false) => first.to_string(),
    }
}

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// `Fri Oct 23`.
fn day(l: &Local) -> String {
    format!(
        "{} {} {}",
        l.weekday(),
        MONTHS[(l.month.clamp(1, 12) - 1) as usize],
        l.day
    )
}

/// One milestone's line: `⚑ Fri Oct 23 Harbour survey (a1b2c3)`, and
/// `⚑ OVERDUE …` when its date has passed.
fn milestone_line(t: &TaskRecord, now_ms: u64, at: &dyn Fn(u64) -> Local) -> String {
    let when = match t.due_at_ms {
        Some(d) if d < now_ms => format!("OVERDUE since {}", day(&at(d))),
        Some(d) => day(&at(d)),
        None => "undated".into(),
    };
    format!(
        "⚑ {when}: {} ({})",
        clip(&t.title, TITLE_CHARS),
        crate::task::short(&t.id)
    )
}

/// The block's first line: the project, its state and its counts.
fn headline(p: &TaskRecord, n: &theseus_protocol::projects::ProjectProgress) -> String {
    let mut head = format!(
        "{HEAD}: {} \"{}\" [{}], {}/{} milestones, {}/{} steps",
        p.id,
        clip(&p.title, TITLE_CHARS),
        p.state.as_str(),
        n.milestones_done,
        n.milestones_total,
        n.steps_done,
        n.steps_total
    );
    if n.overdue > 0 {
        head.push_str(&format!(", {} overdue", n.overdue));
    }
    head.push_str(&format!(
        ". Plan its steps as task_create items under {}.]",
        crate::task::short(&p.id)
    ));
    head
}

/// The slice of `project` at `now_ms`, in the zone `at` reads; None when no
/// such task is among `tasks`. `order`: its open tasks as they come next (`next.rs`).
pub fn render(
    tasks: &[TaskRecord],
    (project, order): (&str, &[String]),
    now_ms: u64,
    at: &dyn Fn(u64) -> Local,
) -> Option<Shown> {
    let p = tasks.iter().find(|t| t.id == project)?;
    let n = progress(tasks, &p.id, now_ms);
    let head = headline(p, &n);
    // Candidate lines, by priority: the goal, then the milestones, the
    // steps, and the acceptance.
    let mut cand: Vec<(u8, String)> = Vec::new();
    if !p.objective.trim().is_empty() && p.objective.trim() != p.title.trim() {
        cand.push((0, format!("Goal: {}", clip(&p.objective, GOAL_CHARS))));
    }
    let open_ms: Vec<&TaskRecord> = milestones(tasks, &p.id)
        .into_iter()
        .filter(|t| !t.state.is_closed())
        .collect();
    for t in open_ms.iter().take(MAX_MILESTONES) {
        cand.push((1, milestone_line(t, now_ms, at)));
    }
    let mut steps: Vec<&TaskRecord> = subtree(tasks, &p.id)
        .into_iter()
        .filter(|t| t.kind == TaskKind::Item && !t.state.is_closed())
        .filter(|t| super::planned::planned(tasks, t))
        // What it waits for is done, or gone. One that was dropped did not happen: the task is his to look at.
        .filter(|t| {
            let of = |d: &String| tasks.iter().find(|x| &x.id == d);
            (t.deps.iter()).all(|d| of(d).is_none_or(|x| x.state == TaskState::Done))
        })
        .collect();
    let at = |t: &TaskRecord| order.iter().position(|id| *id == t.id);
    steps.sort_by_key(|t| at(t).unwrap_or(usize::MAX));
    for t in steps.iter().take(MAX_STEPS) {
        cand.push((
            2,
            format!(
                "→ {} ({}) [{}]",
                clip(&t.title, TITLE_CHARS),
                crate::task::short(&t.id),
                t.state.as_str()
            ),
        ));
    }
    if let Some(a) = p.acceptance.first() {
        let more = match p.acceptance.len() {
            1 => String::new(),
            k => format!(" (+{} more)", k - 1),
        };
        cand.push((3, format!("Done when: {}{more}", clip(a, GOAL_CHARS))));
    }
    let listed = open_ms.len().min(MAX_MILESTONES) + steps.len().min(MAX_STEPS);
    let total = open_ms.len() + steps.len();
    // Fill the budget in priority order; a line that does not fit is left
    // out, and the closing line says how many were.
    let more = |k: usize| format!("(and {k} more: task.list shows the project's tree.)");
    let mut used = tokens(&head);
    let mut keep: Vec<bool> = vec![false; cand.len()];
    let mut order: Vec<usize> = (0..cand.len()).collect();
    order.sort_by_key(|i| (cand[*i].0, *i));
    let mut left = total - listed;
    for i in order {
        let reserve = tokens(&more(left + 1)) + 1;
        if used + tokens(&cand[i].1) + 1 + reserve <= MAX_TOKENS {
            used += tokens(&cand[i].1) + 1;
            keep[i] = true;
        } else if cand[i].0 != 0 && cand[i].0 != 3 {
            left += 1;
        }
    }
    let mut text = head;
    let mut lines = 0u32;
    for (i, (_, l)) in cand.iter().enumerate() {
        if keep[i] {
            text.push('\n');
            text.push_str(l);
            lines += 1;
        }
    }
    if left > 0 {
        text.push('\n');
        text.push_str(&more(left));
    }
    use sha2::{Digest, Sha256};
    Some(Shown {
        summary: ProjectSliceSummary {
            project: p.id.clone(),
            digest: hex::encode(Sha256::digest(text.as_bytes())),
            lines,
            left_out: left as u32,
            tokens: tokens(&text),
        },
        text,
    })
}

/// The session's project slice as the turn shows it; None for a conversation
/// with no project, or one whose project is gone.
pub fn shown(
    store: &crate::store::Store,
    kernel: &theseus_kernel::Kernel,
    session: &crate::session::SessionRecord,
) -> Option<Shown> {
    let project = session.project.as_deref()?;
    let tasks = match crate::task_graph::all_shown(store, kernel) {
        Ok(t) => t,
        Err(e) => {
            tracing::warn!(error = %format!("{e:#}"), "the project's slice was not read");
            return None;
        }
    };
    let beside = super::more::Beside::read(store).unwrap_or_default();
    let order = super::next::ordered(&tasks, &beside, Some(project));
    render(
        &tasks,
        (project, &order),
        kernel.now_ms(),
        &crate::wake::local,
    )
}

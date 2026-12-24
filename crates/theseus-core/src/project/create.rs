//! A project and its milestones as records (theseus-n5ui2): the project and
//! each milestone are TASK records written in one frame, so a project is never
//! seen half made. `acts.rs` makes one, whoever asks.
//!
//! A milestone's id is the project's and `m<n>`, so a call run again finds
//! what it made.

use theseus_protocol::projects::MilestoneSpec;
use theseus_protocol::tasks::{TaskKind, TaskOrigin, TaskRecord, TaskState};

use crate::task_graph::NewTask;
use crate::wake_when::parse_when;

/// What a project asks for.
pub struct NewProject<'a> {
    pub id: String,
    pub title: &'a str,
    pub objective: Option<&'a str>,
    pub acceptance: &'a [String],
    pub milestones: &'a [MilestoneSpec],
    pub due_at_ms: Option<u64>,
    pub origin: TaskOrigin,
    pub review: Option<String>,
}

/// A milestone's id.
pub fn milestone_id(project: &str, n: usize) -> String {
    format!("{project}m{n}")
}

/// Read a milestone's date: `when` words, in the daemon's zone.
pub fn due_of(kernel: &theseus_kernel::Kernel, when: &str, what: &str) -> Result<u64, String> {
    let kc = kernel.config();
    parse_when(when, kernel.now_ms(), &kc.zone, kc.wakes.max_ahead_ms)
        .map_err(|e| format!("{what}: {e}"))
}

/// The records: the project first, then its milestones, in the order given.
/// `due` holds each milestone's date, in step with `milestones`.
pub fn records(p: &NewProject<'_>, due: &[Option<u64>], now_ms: u64) -> Vec<TaskRecord> {
    let objective = p
        .objective
        .map(str::trim)
        .filter(|o| !o.is_empty())
        .unwrap_or(p.title)
        .to_string();
    let mut project = NewTask {
        id: p.id.clone(),
        title: p.title,
        objective,
        acceptance: p.acceptance.to_vec(),
        parent: None,
        deps: vec![],
        session: None,
        origin: p.origin.clone(),
        state: TaskState::Accepted,
    }
    .build(now_ms);
    project.kind = TaskKind::Project;
    project.due_at_ms = p.due_at_ms;
    project.review.clone_from(&p.review);
    let mut out = vec![project];
    for (i, m) in p.milestones.iter().enumerate() {
        let mut rec = NewTask {
            id: milestone_id(&p.id, i + 1),
            title: m.title.trim(),
            objective: m.title.trim().to_string(),
            acceptance: vec![],
            parent: Some(p.id.clone()),
            deps: vec![],
            session: None,
            origin: p.origin.clone(),
            state: TaskState::Accepted,
        }
        .build(now_ms);
        rec.kind = TaskKind::Milestone;
        rec.due_at_ms = due.get(i).copied().flatten();
        out.push(rec);
    }
    out
}

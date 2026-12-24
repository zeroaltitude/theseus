//! A run that would report with steps of its own still open is told once (issue 164): it closes them, or its report says
//! what was not done, which is the "left" of its card. Whatever is open after that ends with the run
//! (`task_graph::steps`).
//!
//! The run of a task that is Theseus's (`project/drive.rs`) is told so too where it has not said how that task stands.

use theseus_kernel::SessionKind;
use theseus_store::{kinds, NewRecord};

use super::{nudge_step, Turn, TurnRunner};
use crate::node::{Node, Origin};
use crate::task_graph::steps;

/// The author of the harness's line, which no reader takes for a person's.
pub const OPEN_STEPS_AUTHOR: &str = "open-steps";

/// The steps the line names; the rest are counted.
const NAMED: usize = 8;

fn told_key(session: &str) -> String {
    format!("task.steps_told.{session}")
}

fn text(open: &[&crate::task_graph::TaskRecord]) -> String {
    let named: Vec<String> = (open.iter().take(NAMED))
        .map(|t| format!("\"{}\" ({})", t.title, t.id))
        .collect();
    let more = match open.len().saturating_sub(NAMED) {
        0 => String::new(),
        n => format!(" and {n} more"),
    };
    format!(
        "[The harness: this task would end here, and steps you listed for it are still open: {}{more}. Close each one you \
         did with task_close. For one you did not do, say so in your report on a line that starts with `Not done:`. Then give \
         the report whole, as if this line had not come; a step still open after it ends with the task. {}]",
        named.join(", "),
        crate::content::not_for_the_person!(),
    )
}

fn word(task: &str) -> String {
    format!(
        "[The harness: this run would end here, and it has not said how its task {task} stands. Say it with one call: \
         task_close as `done` with what shows it, or as `failed` with why, or task_update with `needs` for what only the \
         owner can give. Then give the report whole, as if this line had not come. {}]",
        crate::content::not_for_the_person!(),
    )
}

impl TurnRunner {
    /// After a loop the Advancer ended: true when the task goes on once more, told of its open steps.
    pub(super) fn open_steps(&self, t: &mut Turn<'_>) -> anyhow::Result<bool> {
        let sid = t.tc.session_id;
        if t.stop_reason != "no_tool_calls" {
            return Ok(false);
        }
        // A task that waits for something reports later, and is told then.
        let ends = |e: theseus_kernel::Execution| {
            e.kind == SessionKind::Task && e.outstanding.is_empty() && e.wakes.is_empty()
        };
        let e = t.tc.kernel.execution(t.tc.execution_id)?;
        if !e.is_some_and(ends) || t.tc.store.get_meta::<bool>(&told_key(sid))?.is_some() {
            return Ok(false);
        }
        let all = crate::task_graph::all(t.tc.store)?;
        let open = steps::open_of(&all, sid);
        let owes = crate::project::drive::owes_word(&all, t.tc.store, sid);
        if (open.is_empty() && owes.is_none()) || !self.may_continue(t)? {
            return Ok(false);
        }
        let turn = Some(t.tc.turn_id);
        let said = match (&owes, open.is_empty()) {
            (Some(task), true) => word(task),
            (Some(task), false) => format!("{}\n\n{}", text(&open), word(task)),
            (None, _) => text(&open),
        };
        let node = Node::relayed(sid, turn, Origin::Harness, OPEN_STEPS_AUTHOR, &said);
        let told = NewRecord::json(kinds::META, Some(&told_key(sid)), &true)?;
        t.tc.store.append(&[node.record()?, told])?;
        nudge_step::relayed(t, &node);
        t.stop_reason.clear();
        Ok(true)
    }
}

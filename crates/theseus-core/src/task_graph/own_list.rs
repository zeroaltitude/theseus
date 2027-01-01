//! The list that Theseus once kept of his own faults, apart from the owner's tasks (build 326). Work on himself is work like any other,
//! so nothing keeps that list apart any more, and what stood on it would read as open tasks of the owner's. Once for a store
//! (`once.rs`) each of them is closed, with a note of why. Nothing is deleted.

use theseus_protocol::tasks::{TaskEvidence, TaskState};

/// Where the loop kept what it knew of its list; `parent` is the record that every item hangs under.
const KEPT: &str = "self.backlog";
const WHY: &str = "Theseus keeps no list of his own any more. What he finds to mend in himself is a task like any other.";

pub(crate) fn end(take: &crate::once::Take) -> anyhow::Result<serde_json::Value> {
    let core = take.core()?;
    let kept = core.store.get_meta::<serde_json::Value>(KEPT)?;
    let parent = kept.and_then(|k| k["parent"].as_str().map(str::to_string));
    let Some(parent) = parent else {
        return Ok(serde_json::json!({"outcome": "none"}));
    };
    let now = core.kernel.now_ms();
    let all = super::all(&core.store)?;
    let mut records = vec![];
    // A failed one asks the owner for a word; those that are done or given up stay as they are.
    for t in super::subtree(&all, &parent) {
        if matches!(t.state, TaskState::Done | TaskState::Abandoned) {
            continue;
        }
        let mut t = t.clone();
        (t.state, t.version, t.updated_at_ms) = (TaskState::Abandoned, t.version + 1, now);
        t.evidence.push(TaskEvidence {
            node: None,
            identity: "ended:own-list".into(),
            note: Some(WHY.into()),
            by: "theseus".into(),
            at_ms: now,
        });
        records.push(super::record(&t)?);
    }
    core.store.append(&records)?;
    Ok(serde_json::json!({"outcome": "closed", "tasks": records.len()}))
}

#[cfg(test)]
mod tests {
    use theseus_protocol::tasks::TaskRecord;
    use theseus_store::{kinds, NewRecord};

    use super::*;
    use crate::tests_task_graph::rig;

    /// What stood open on that list is closed with a note, what was over stays as it was, and a task of the owner's is not touched.
    #[test]
    fn what_was_open_on_the_old_list_is_closed_with_a_note() {
        let r = rig();
        let of = |id: &str, parent: Option<&str>, state| TaskRecord {
            id: id.into(),
            version: 1,
            title: id.into(),
            parent: parent.map(str::to_string),
            state,
            ..TaskRecord::default()
        };
        let list = Some("tsk_list");
        let all = [
            of("tsk_list", None, TaskState::Accepted),
            of("tsk_asks", list, TaskState::Proposed),
            of("tsk_done", list, TaskState::Done),
            of("tsk_his", None, TaskState::Proposed),
        ];
        let kept = serde_json::json!({"parent": "tsk_list"});
        let mut records: Vec<_> = all
            .iter()
            .map(|t| super::super::record(t).unwrap())
            .collect();
        records.push(NewRecord::json(kinds::META, Some(KEPT), &kept).unwrap());
        r.core.store.append(&records).unwrap();
        crate::once::run_all(&r.core).unwrap();
        let states = || ["tsk_list", "tsk_asks", "tsk_done", "tsk_his"].map(|id| r.task(id).state);
        let want = [
            TaskState::Abandoned,
            TaskState::Abandoned,
            TaskState::Done,
            TaskState::Proposed,
        ];
        assert_eq!(states(), want);
        assert_eq!(r.task("tsk_asks").evidence[0].note.as_deref(), Some(WHY));
        // Once: what is opened again by hand stays open.
        r.core
            .store
            .append(&[super::super::record(&all[1]).unwrap()])
            .unwrap();
        crate::once::run_all(&r.core).unwrap();
        assert_eq!(r.task("tsk_asks").state, TaskState::Proposed);
    }
}

//! The list that Theseus once kept of his own faults, apart from the owner's tasks (build 326). Work on himself is work like any other,
//! so nothing keeps that list apart any more, and what stood on it would read as open tasks of the owner's. Once for a store
//! (`once.rs`) each of them is closed, with a note of why. What was at work on them is ended before ([`runs_ended`]). Nothing is
//! deleted.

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
        records.push(super::written(&core.store, &t)?);
    }
    core.store.append(&records)?;
    Ok(serde_json::json!({"outcome": "closed", "tasks": records.len()}))
}

/// The mark that [`runs_ended`] is through.
const ENDED: &str = "once.own_runs_ended";
/// The questions that only the loop asked, which no page shows and no answer reaches any more.
const CARDS: [&str; 3] = [
    "self.contribute.ack",
    "self.publish.ack",
    "self.install.ack",
];

/// End the runs the loop had open and the cards it had out: at a start, before the driver lets a run take another step. Once for a
/// store. A conversation that the owner forked from one of them is his, and goes on.
pub(crate) async fn runs_ended(core: &std::sync::Arc<crate::Core>) -> anyhow::Result<()> {
    if core.store.get_meta::<serde_json::Value>(ENDED)?.is_some() {
        return Ok(());
    }
    let by = "theseus";
    let (mut runs, mut cards, mut left) = (0, 0, None);
    for e in core.kernel.open_executions()? {
        if e.authority.principal == "self" && !his_fork(core, &e) {
            // One that cannot be ended leaves no other at work.
            match core.cancel_execution(&e.id, by).await {
                Ok(_) => runs += 1,
                Err(e) => left = Some(e),
            }
        }
    }
    for a in core.kernel.pending_confirms()? {
        if CARDS.contains(&a.tool.as_str()) {
            match core.kernel.decline_action(&a.correlation_id, by, WHY) {
                Ok(_) => cards += 1,
                Err(e) => left = Some(e),
            }
            let how = crate::outbox::Closed::new("withdrawn", None);
            core.outbox.closed(&a.correlation_id, how)?;
            core.wait_over(&a.correlation_id);
        }
    }
    if let Some(e) = left {
        return Err(e);
    }
    let said = serde_json::json!({"runs": runs, "cards": cards});
    let mark = theseus_store::NewRecord::json(theseus_store::kinds::META, Some(ENDED), &said)?;
    core.store.append(&[mark])?;
    Ok(())
}

/// Whether `e` is a conversation that the owner forked from one of them, or hangs under one.
fn his_fork(core: &crate::Core, e: &theseus_kernel::Execution) -> bool {
    let mut at = Some(e.clone());
    while let Some(e) = at {
        if crate::started::is_fork(&core.store, &e.session_id) {
            return true;
        }
        at = (e.parent.as_deref()).and_then(|id| core.kernel.execution(id).ok().flatten());
    }
    false
}

#[cfg(test)]
mod tests {
    use theseus_protocol::tasks::TaskRecord;
    use theseus_store::{kinds, NewRecord};

    use super::*;
    use crate::tests_task_graph::rig;

    /// What stood open on that list is closed with a note, what was over stays as it was, and a task of the owner's is not touched.
    #[tokio::test]
    async fn what_was_open_on_the_old_list_is_closed_with_a_note() {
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
    /// What the loop had at work ends before anything goes on, and its card waits for nobody; the owner's own goes on.
    #[tokio::test]
    async fn what_the_loop_left_at_work_is_ended_once() {
        use theseus_kernel::{Authority, Proposal, RetryClass, SessionKind};
        let r = rig();
        let k = &r.core.kernel;
        let opened = |session: &str, principal: &str| {
            let who = Authority {
                principal: principal.into(),
                ..Authority::default()
            };
            let kind = SessionKind::Conversation;
            k.open_execution(session, kind, who, None, None).unwrap().id
        };
        let (own, his) = (
            opened("ses_own", "self"),
            opened("ses_his", crate::turn::OPERATOR),
        );
        let guard = k.admit_input(&his).unwrap();
        let card = Proposal {
            tool: CARDS[0].into(),
            args: serde_json::Value::Null,
            resource: None,
            policy_context: serde_json::Value::Null,
        };
        let once = RetryClass::NonRepeatable;
        k.plan_confirm(&guard, &card, once, None).unwrap();
        runs_ended(&r.core).await.unwrap();
        let over = |id: &str| k.execution(id).unwrap().unwrap().state.is_terminal();
        assert_eq!((over(&own), over(&his)), (true, false));
        assert!(k.pending_confirms().unwrap().is_empty());
        let later = opened("ses_later", "self");
        runs_ended(&r.core).await.unwrap();
        assert!(!over(&later), "once for a store");
    }
}

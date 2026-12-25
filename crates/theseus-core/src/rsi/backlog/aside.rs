//! Setting one item aside (issue 6, the loop's failure handling, condition 6).
//!
//! The owner's ruling: dropping an item must not be the only stop short of the kill switch,
//! because a drop also forbids its whole cause for good. A **set-aside** stops one item and
//! forbids nothing: the pipeline starts nothing for it (it waits for the owner), the night still files evidence against it, and the owner's `theseus self
//! bring-back` (which is `self.retry`) puts it back in the order. Nothing is dropped from the
//! record and no cause is remembered as dropped.
//!
//! It is a task state the record already has (`waiting_human`) and one evidence entry, so no
//! stored record gains a field.

use anyhow::Result;
use theseus_protocol::tasks::{TaskEvidence, TaskRecord, TaskState};

use super::word::BadItem;
use super::Work;

/// The evidence a set-aside leaves.
pub(crate) const SET_ASIDE: &str = "set-aside:owner";
/// The evidence a retry leaves.
const RETRIED: &str = "retried:owner";

/// Whether the owner set this item aside and has not brought it back.
pub(crate) fn is_set_aside(t: &TaskRecord) -> bool {
    t.state == TaskState::WaitingHuman
        && t.evidence
            .iter()
            .rev()
            .find(|e| e.identity == SET_ASIDE || e.identity == RETRIED)
            .is_some_and(|e| e.identity == SET_ASIDE)
}

impl Work {
    /// Set `id` aside. False when it already is. An item that is closed cannot be. An item
    /// with a keel mark can, as any other (issue 111: the mark holds nothing; the owner's yes is
    /// the publish card).
    pub(super) fn set_aside_item(&mut self, id: &str, by: &str, why: Option<&str>) -> Result<bool> {
        let Some(t) = self.tasks.get_mut(id) else {
            return Err(BadItem(format!("{id} is not on the backlog")).into());
        };
        if is_set_aside(t) {
            return Ok(false);
        }
        if !matches!(
            t.state,
            TaskState::Proposed | TaskState::InProgress | TaskState::WaitingHuman
        ) {
            return Err(BadItem(format!(
                "{id} is {}: only an open item can be set aside",
                t.state.as_str()
            ))
            .into());
        }
        let note = why
            .map(str::trim)
            .filter(|w| !w.is_empty())
            .unwrap_or("set aside by the owner");
        t.state = TaskState::WaitingHuman;
        t.version += 1;
        t.updated_at_ms = self.now;
        t.evidence.push(TaskEvidence {
            node: None,
            identity: SET_ASIDE.into(),
            note: Some(note.into()),
            by: by.into(),
            at_ms: self.now,
        });
        if let Some(m) = self.st.items.get_mut(id) {
            m.rank = 0;
        }
        self.touch(id);
        Ok(true)
    }
}

/// The evidence of an item that is set aside because the root has a fix of it, or was offered one: where that is (issue 160).
pub(crate) const AT_ROOT: &str = "at-root:";

impl crate::rpc::Core {
    /// Set `item` aside because the root has it at `address`, which `note` says, with what he is `told` of it in the same frame: it stands as one the owner set aside, so his
    /// `self retry` brings it back, and it is built then. False when it is not waiting for its build any more.
    pub(crate) fn self_at_root(
        &self,
        item: &str,
        address: &str,
        note: &str,
        told: Vec<theseus_store::NewRecord>,
    ) -> Result<bool> {
        let _one = (self.rsi.backlog.lock()).unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut w = self.backlog_work()?;
        let now = w.now;
        let Some(t) = w
            .tasks
            .get_mut(item)
            .filter(|t| t.state == TaskState::Proposed)
        else {
            return Ok(false);
        };
        t.evidence.push(TaskEvidence {
            node: None,
            identity: format!("{AT_ROOT}{address}"),
            note: Some(note.into()),
            by: "self-pipeline".into(),
            at_ms: now,
        });
        w.set_aside_item(item, "self-pipeline", Some(note))?;
        self.backlog_write_with(&mut w, told)?;
        Ok(true)
    }
}

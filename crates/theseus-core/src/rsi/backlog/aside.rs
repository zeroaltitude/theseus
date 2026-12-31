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
use theseus_protocol::needs_reason::ROOT_DECLINED;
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
/// The evidence of one that was set aside for a pull request that Theseus had closed itself, and is in the order again: what was
/// seen of it at the root before counts no more (build 318).
pub(crate) const LOOK_AGAIN: &str = "look-again:self-pipeline";
/// Whether he was told that the root has something about this, or was asked, and it goes on all the same.
pub(crate) fn root_was_told(t: &TaskRecord) -> bool {
    (t.evidence.iter().rev())
        .take_while(|e| e.identity != LOOK_AGAIN)
        .any(|e| e.identity.starts_with(AT_ROOT))
}

/// Once at the update (`crate::once`): what was set aside by itself for a closed pull request is in the order again, and the look
/// at the root decides anew who closed that. Nothing is built at once: the pipeline's own places are what paces them.
pub(crate) fn look_again(take: &crate::once::Take) -> Result<serde_json::Value> {
    let core = take.core()?;
    let _one = (core.rsi.backlog.lock()).unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut w = core.backlog_work()?;
    let now = w.now;
    let by_itself = |t: &TaskRecord| {
        let last = t.evidence.iter().rev().find(|e| e.identity == SET_ASIDE);
        is_set_aside(t)
            && last.is_some_and(|e| {
                e.by == "self-pipeline"
                    && (e.note.as_deref())
                        .is_some_and(theseus_protocol::needs_reason::says_declined)
            })
    };
    let ids: Vec<String> = (w.tasks.values())
        .filter(|t| by_itself(t))
        .map(|t| t.id.clone())
        .collect();
    for id in &ids {
        if let Some(t) = w.tasks.get_mut(id) {
            t.state = TaskState::Proposed;
            t.version += 1;
            t.updated_at_ms = now;
            t.evidence.push(TaskEvidence {
                node: None,
                identity: LOOK_AGAIN.into(),
                note: Some(
                    "back in the order: who closed that pull request is looked at again".into(),
                ),
                by: "self-pipeline".into(),
                at_ms: now,
            });
        }
        w.touch(id);
    }
    if !ids.is_empty() {
        core.backlog_write(&mut w)?;
        core.rsi.pipeline.kick();
    }
    Ok(serde_json::json!({ "again": ids.len() }))
}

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

    /// His answer to the question whether `item` is built all the same, on its record: yes, and it is built; or no, and it leaves
    /// the backlog as anything he drops does. False when it is not waiting for its build any more.
    pub(crate) fn self_root_answered(
        &self,
        item: &str,
        address: &str,
        build: bool,
    ) -> Result<bool> {
        let _one = (self.rsi.backlog.lock()).unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut w = self.backlog_work()?;
        let now = w.now;
        let Some(t) = (w.tasks.get_mut(item)).filter(|t| t.state == TaskState::Proposed) else {
            return Ok(false);
        };
        t.version += 1;
        t.updated_at_ms = now;
        t.evidence.push(TaskEvidence {
            node: None,
            identity: format!("{AT_ROOT}{address}"),
            note: Some(match build {
                true => format!("{ROOT_DECLINED}: {address}; the owner has it built all the same"),
                false => format!("{ROOT_DECLINED}: {address}; the owner drops it"),
            }),
            by: "owner".into(),
            at_ms: now,
        });
        w.touch(item);
        if !build {
            w.drop_item(item, "owner", "dropped by the owner's answer", true);
        }
        self.backlog_write(&mut w)?;
        Ok(true)
    }
}
